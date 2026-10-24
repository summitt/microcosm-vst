//! Firmware oracle for the mc-dsp ports (test-only; see the port protocol in the Plan 3 docs).
//!
//! - [`fixture`] builds (once, then from a disk cache) a machine with a preset loaded and warmed
//!   up;
//! - [`capture_calls`] records real calls of a firmware function during audio blocks: its
//!   arguments and the memory it reads and writes, before and after the call
//!   ([`capture_calls_with`] can choose the memory from the machine state at the call);
//! - [`capture_section`] does the same for a stretch of inline code between two addresses
//!   ([`capture_section_with`] can also change the machine there, e.g. to inject input);
//! - [`assert_words_eq`], [`read_i32s`] and [`region`] compare and decode what was captured;
//! - [`decode`] holds the shared decoders from captured bytes to mc-dsp structs.

pub mod decode;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{bail, ensure, Context};
use bfin_emu::audio::{self, BLOCK_BUDGET, FRAMES};
use bfin_emu::{boot, midi, DefaultMmr, Machine, MmrHandler, Reg};
use sha2::{Digest, Sha256};

/// Return address of the audio callback in the `Audio_Process` task (RETS at the callback's
/// entry, re/findings/emulator-selfcheck.md): reaching it ends the callback of a block.
pub const CALLBACK_RETURN: u32 = 0x080E_0AB6;

/// Silent pre-roll blocks allowed for the preset load and the gain ramps to finish.
const PREROLL_CAP: usize = 9_000;
/// Seed of the warm-up noise.
const WARMUP_SEED: u64 = 0x5EED_F1C7;
/// Files a fixture directory holds besides the machine snapshot.
const PARAMS_FILE: &str = "fixture.txt";
const MMR_FILE: &str = "mmr_writes.bin";
/// One MMR write record: address (u32), size (u8), value (u32), little-endian.
const MMR_RECORD: usize = 9;

/// The firmware ELF (`re/build/mc_app.elf`).
pub fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

/// Control Changes (`(number, value)`) sent after the preset load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Knobs(pub Vec<(u8, u8)>);

/// First 16 hex digits of the SHA-256 over the emulator sources and this crate's `lib.rs` (the
/// code that produces fixtures), computed by `build.rs`.
pub const EMU_HASH: &str = env!("MC_DIFF_EMU_HASH");

/// The cache directory of fixture `name`:
/// `target/mc-diff/fixtures/<name>-<elf sha256 prefix>-<EMU_HASH>/` under the workspace root.
pub fn fixture_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/mc-diff/fixtures")
        .join(format!("{name}-{}-{EMU_HASH}", elf_hash_prefix()))
}

/// First 12 hex digits of the ELF's SHA-256, so a rebuilt firmware never reuses a fixture.
fn elf_hash_prefix() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        let bytes = std::fs::read(elf()).expect("reading the firmware ELF");
        let digest = Sha256::digest(&bytes);
        digest[..6].iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// A machine with preset `program` loaded, the `knobs` sent and `warmup_blocks` blocks of
/// [`noise_block`] processed (seeded the same way every time):
/// 1. boot, engage (CC 102 = 127), MIDI `pc:program`;
/// 2. silent blocks until the preset load has completed and every gain ramp has settled (at
///    most 9 000);
/// 3. the knobs, then the warm-up blocks.
///
/// The result is saved to [`fixture_dir`]`(name)`; when that directory exists it is loaded
/// instead (10x faster or more than building). A fixture name must always be used with the
/// same parameters (checked). The cache is keyed by name, firmware and emulator sources
/// ([`EMU_HASH`]); the parameters are checked. Panics on any emulator
/// error.
pub fn fixture(name: &str, program: u8, knobs: &Knobs, warmup_blocks: usize) -> Machine {
    let dir = fixture_dir(name);
    let params = format!(
        "program {program}\nknobs {:?}\nwarmup_blocks {warmup_blocks}\n",
        knobs.0
    );
    // One builder per fixture in this process: parallel tests wait for it instead of booting too.
    let lock = build_lock(name);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if dir.is_dir() {
        let saved = std::fs::read_to_string(dir.join(PARAMS_FILE)).unwrap_or_default();
        assert_eq!(
            saved,
            params,
            "fixture {name:?} ({}) was built with other parameters",
            dir.display()
        );
        return load_fixture(&dir).unwrap_or_else(|e| panic!("loading fixture {name:?}: {e:#}"));
    }
    let mut m = build_fixture(program, knobs, warmup_blocks)
        .unwrap_or_else(|e| panic!("building fixture {name:?}: {e:#}"));
    save_fixture(&mut m, &dir, &params)
        .unwrap_or_else(|e| panic!("saving fixture {name:?}: {e:#}"));
    m
}

/// The shared port-test fixture `mosaic-a` (Plan 3): MOSAIC A (program 20), Mix fully dry
/// (CC 9 = 0), 32 warm-up blocks. Every test that names `mosaic-a` builds it through here so
/// the cached snapshot's parameters always agree.
pub fn mosaic_a() -> Machine {
    fixture("mosaic-a", 20, &Knobs(vec![(9, 0)]), 32)
}

fn build_lock(name: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    locks.entry(name.to_owned()).or_default().clone()
}

fn build_fixture(program: u8, knobs: &Knobs, warmup_blocks: usize) -> anyhow::Result<Machine> {
    let mut m = boot::boot(&elf())?;
    midi::cc(&mut m, 102, 127)?;
    midi::pc(&mut m, program)?;
    let silence = [[0; 2]; FRAMES];
    let mut preroll = 0;
    while midi::preset_load_pending(&m)? || !audio::gains_settled(&m)? {
        ensure!(
            preroll < PREROLL_CAP,
            "preset {program} not settled after {PREROLL_CAP} blocks"
        );
        audio::process_block(&mut m, &silence)?;
        preroll += 1;
    }
    ensure!(
        midi::loaded_preset(&m)? == program,
        "preset {program} not loaded"
    );
    for &(num, val) in &knobs.0 {
        midi::cc(&mut m, num, val)?;
    }
    let mut seed = WARMUP_SEED;
    for _ in 0..warmup_blocks {
        audio::process_block(&mut m, &noise_block(&mut seed))?;
    }
    Ok(m)
}

/// Writes the snapshot, the MMR handler's write log (from which its state is rebuilt) and the
/// parameters to a temporary directory, then renames it to `dir`, so that `dir` exists only when
/// complete (tests run in parallel; if another one saved first, its copy is kept).
fn save_fixture(m: &mut Machine, dir: &Path, params: &str) -> anyhow::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let tmp = PathBuf::from(format!(
        "{}.tmp-{}-{}",
        dir.display(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    m.save_snapshot(&tmp)?;
    let mmr = m
        .mmr_handler::<DefaultMmr>()
        .context("fixture machine has no DefaultMmr handler")?;
    let log: Vec<u8> = mmr
        .writes()
        .iter()
        .flat_map(|&(addr, size, value)| {
            let mut r = addr.to_le_bytes().to_vec();
            r.push(size);
            r.extend_from_slice(&value.to_le_bytes());
            r
        })
        .collect();
    std::fs::write(tmp.join(MMR_FILE), log)?;
    std::fs::write(tmp.join(PARAMS_FILE), params)?;
    if std::fs::rename(&tmp, dir).is_err() {
        std::fs::remove_dir_all(&tmp)?;
        ensure!(dir.is_dir(), "could not create {}", dir.display());
    }
    Ok(())
}

fn load_fixture(dir: &Path) -> anyhow::Result<Machine> {
    let log = std::fs::read(dir.join(MMR_FILE)).context("reading the MMR write log")?;
    if log.len() % MMR_RECORD != 0 {
        bail!("{MMR_FILE}: truncated");
    }
    let mut mmr = boot::boot_mmr();
    for r in log.chunks(MMR_RECORD) {
        let addr = u32::from_le_bytes(r[0..4].try_into().unwrap());
        let value = u32::from_le_bytes(r[5..9].try_into().unwrap());
        mmr.write(addr, r[4], value);
    }
    boot::restore(&elf(), dir, Box::new(mmr))
}

/// One block (16 L/R frames) of deterministic white noise at about -6 dBFS (uniform, peak
/// 2^30) in 1.31, quantised to the codec's 24 bits (low 8 bits zero). `seed` advances.
pub fn noise_block(seed: &mut u64) -> [[i32; 2]; 16] {
    let mut b = [[0; 2]; 16];
    for s in b.iter_mut().flatten() {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *s = ((*seed >> 32) as i32 >> 1) & !0xFF;
    }
    b
}

/// One captured call: its arguments and the requested memory regions as `(address, bytes)`,
/// at entry and after it returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    pub args: Vec<u32>,
    pub before: Vec<(u32, Vec<u8>)>,
    pub after: Vec<(u32, Vec<u8>)>,
}

/// Runs `blocks` audio blocks (input from `input`) and records every call of `func` made inside
/// the audio callback, up to `max_calls` (the block in progress is then finished and capture
/// stops). For each call: `nargs` arguments (R0-R2, then the stack at `SP + 12 + 4i` on entry),
/// and the `(address, length)` regions `regions(args)` names, dumped at entry and again once the
/// call has returned to its caller (RETS). Calls outside the callback (control-layer ticks
/// between blocks) are not captured.
pub fn capture_calls(
    m: &mut Machine,
    func: u32,
    nargs: usize,
    regions: impl Fn(&[u32]) -> Vec<(u32, u32)>,
    blocks: usize,
    input: impl FnMut() -> [[i32; 2]; 16],
    max_calls: usize,
) -> anyhow::Result<Vec<CallRecord>> {
    capture_calls_with(
        m,
        func,
        nargs,
        |_, args| regions(args),
        blocks,
        input,
        max_calls,
    )
}

/// [`capture_calls`] with regions that may also depend on the machine state at the call's
/// entry (`regions(m, args)`), e.g. the part of a large buffer a call will read, found from the
/// state it is called with.
pub fn capture_calls_with(
    m: &mut Machine,
    func: u32,
    nargs: usize,
    regions: impl Fn(&Machine, &[u32]) -> Vec<(u32, u32)>,
    blocks: usize,
    mut input: impl FnMut() -> [[i32; 2]; 16],
    max_calls: usize,
) -> anyhow::Result<Vec<CallRecord>> {
    let mut records = Vec::new();
    for b in 0..blocks {
        if records.len() >= max_calls {
            break;
        }
        let block = audio::begin_block(m, &input())?;
        if block.at_callback() {
            let rets = m.reg(Reg::RETS);
            ensure!(
                rets == CALLBACK_RETURN,
                "block {b}: callback returns to {rets:#010x}, not {CALLBACK_RETURN:#010x}"
            );
            while records.len() < max_calls {
                if m.run_until_any(&[func, CALLBACK_RETURN], BLOCK_BUDGET)? == CALLBACK_RETURN {
                    break;
                }
                let args = (0..nargs as u32)
                    .map(|i| match i {
                        0..=2 => Ok(m.reg(Reg::R(i as u8))),
                        _ => m.try_read_u32(m.reg(Reg::SP) + 12 + 4 * (i - 3)),
                    })
                    .collect::<Result<Vec<u32>, _>>()?;
                let rs = regions(m, &args);
                let before = dump(m, &rs)?;
                let ret = m.reg(Reg::RETS);
                m.run_until(ret, BLOCK_BUDGET)
                    .with_context(|| format!("block {b}: running {func:#010x} to {ret:#010x}"))?;
                let after = dump(m, &rs)?;
                records.push(CallRecord {
                    args,
                    before,
                    after,
                });
            }
        }
        audio::finish_block(m, block)?;
    }
    Ok(records)
}

/// One pass through an inline code section (see [`capture_section`]): the block it ran in and
/// the requested memory regions as `(address, bytes)` when execution reached the section's start
/// and when it then reached its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionRecord {
    pub block: usize,
    pub before: Vec<(u32, Vec<u8>)>,
    pub after: Vec<(u32, Vec<u8>)>,
}

/// [`capture_calls`] for code that is not a function of its own, such as a stage written inline
/// in the main process: runs `blocks` audio blocks (input from `input`) and, each time execution
/// inside the audio callback reaches `start`, dumps the regions `regions(m)` names (evaluated
/// there, so they may depend on machine state such as a ring index), runs on to `end` and dumps
/// the same regions again. `end` must be reached from `start` before the callback returns
/// (an error otherwise). Up to `max_records` passes are recorded (the block in progress is then
/// finished and capture stops).
pub fn capture_section(
    m: &mut Machine,
    start: u32,
    end: u32,
    regions: impl Fn(&Machine) -> Vec<(u32, u32)>,
    blocks: usize,
    input: impl FnMut() -> [[i32; 2]; 16],
    max_records: usize,
) -> anyhow::Result<Vec<SectionRecord>> {
    capture_section_with(m, start, end, regions, blocks, input, max_records, |_| {
        Ok(())
    })
}

/// [`capture_section`] with a hook: each time execution reaches `start`, `at_start(m)` runs
/// before the regions are evaluated and dumped. It may change machine state, for example to
/// write test input into a buffer the section reads (a stage whose input is silent in the
/// fixture).
#[allow(clippy::too_many_arguments)]
pub fn capture_section_with(
    m: &mut Machine,
    start: u32,
    end: u32,
    regions: impl Fn(&Machine) -> Vec<(u32, u32)>,
    blocks: usize,
    mut input: impl FnMut() -> [[i32; 2]; 16],
    max_records: usize,
    mut at_start: impl FnMut(&mut Machine) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<SectionRecord>> {
    ensure!(start != end, "section start and end are both {start:#010x}");
    let mut records = Vec::new();
    for b in 0..blocks {
        if records.len() >= max_records {
            break;
        }
        let block = audio::begin_block(m, &input())?;
        if block.at_callback() {
            while records.len() < max_records {
                if m.run_until_any(&[start, CALLBACK_RETURN], BLOCK_BUDGET)? == CALLBACK_RETURN {
                    break;
                }
                at_start(m)?;
                let rs = regions(m);
                let before = dump(m, &rs)?;
                let stop = m
                    .run_until_any(&[end, CALLBACK_RETURN], BLOCK_BUDGET)
                    .with_context(|| format!("block {b}: running {start:#010x} to {end:#010x}"))?;
                ensure!(
                    stop == end,
                    "block {b}: the callback returned between {start:#010x} and {end:#010x}"
                );
                let after = dump(m, &rs)?;
                records.push(SectionRecord {
                    block: b,
                    before,
                    after,
                });
            }
        }
        audio::finish_block(m, block)?;
    }
    Ok(records)
}

fn dump(m: &Machine, regions: &[(u32, u32)]) -> anyhow::Result<Vec<(u32, Vec<u8>)>> {
    regions
        .iter()
        .map(|&(at, len)| Ok((at, m.try_read_bytes(at, len as usize)?)))
        .collect()
}

/// Panics unless `expected == actual`, naming `what`, the call index, the first mismatching
/// word and both values in hex.
#[track_caller]
pub fn assert_words_eq(what: &str, call: usize, expected: &[i32], actual: &[i32]) {
    if let Some(i) = expected.iter().zip(actual).position(|(e, a)| e != a) {
        panic!(
            "{what}, call {call}: word {i}: expected {:#010x}, got {:#010x}",
            expected[i], actual[i]
        );
    }
    assert_eq!(
        expected.len(),
        actual.len(),
        "{what}, call {call}: expected {} words, got {}",
        expected.len(),
        actual.len()
    );
}

/// Little-endian `i32` words of `bytes` (a trailing partial word is ignored).
pub fn read_i32s(bytes: &[u8]) -> Vec<i32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| i32::from_le_bytes(*c))
        .collect()
}

/// The `len` bytes at `addr` from captured regions (`CallRecord::before` / `after`). Panics if
/// no region holds all of them.
#[track_caller]
pub fn region(r: &[(u32, Vec<u8>)], addr: u32, len: usize) -> &[u8] {
    let found = r.iter().find_map(|(start, bytes)| {
        let off = addr.checked_sub(*start)? as usize;
        bytes.get(off..off.checked_add(len)?)
    });
    match found {
        Some(bytes) => bytes,
        None => panic!("no captured region holds {addr:#010x}+{len:#x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_dir_changes_with_the_emulator() {
        let dir = fixture_dir("x");
        assert!(dir.to_string_lossy().ends_with(&format!("-{EMU_HASH}")));
        assert_eq!(EMU_HASH.len(), 16);
        assert!(EMU_HASH.chars().all(|c| c.is_ascii_hexdigit()));
    }
}

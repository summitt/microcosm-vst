//! Differential self-check of bfin-emu against Ghidra's p-code emulator (re/findings/
//! emulator-selfcheck.md): one audio block's callback runs in both from the same snapshot, with
//! the same SLEIGH spec and the same HLE ROM routines; every written memory page and every
//! register must come out identical.
//!
//! The Ghidra half needs a Ghidra install and is `#[ignore]`d; run it with
//! `cargo test -p bfin-emu --test differential -- --ignored --nocapture`.
//! `GHIDRA_INSTALL_DIR` (default below) and `JAVA_HOME` select the tools.
//!
//! The snapshot tests below it need no Ghidra and run with the normal suite.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use bfin_emu::audio::{self, process_block, FRAMES};
use bfin_emu::{boot, midi, rom, Machine, Reg, Snapshot};

const DEFAULT_GHIDRA: &str = "/Volumes/extended/Code/ghidra_12.1.4_PUBLIC";
const DEFAULT_JAVA_HOME: &str = "/Library/Java/JavaVirtualMachines/openjdk.jdk/Contents/Home";
/// Language id of the temporary Ghidra language built from `sleigh/` (distinct from the installed
/// Blackfin extension's `Blackfin:LE:32:default`).
const TEMP_LANGUAGE: &str = "BlackfinEmu:LE:32:default";
/// The callback runs ~31 600 instructions.
const CALLBACK_BUDGET: u64 = 5_000_000;

fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Deterministic white noise at about -6 dBFS (LCG), different for every block.
fn noise(block: u32) -> [[i32; 2]; FRAMES] {
    let mut x = 0x1234_5678u32.wrapping_add(block.wrapping_mul(16));
    let mut b = [[0; 2]; FRAMES];
    for s in b.iter_mut().flatten() {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *s = (x as i32) >> 1;
    }
    b
}

/// Boot, engage (CC 102 = 127, as mc-ref does), MIDI `pc:20`, the silent pre-roll until the
/// preset load completes (as mc-ref does for a pc event), then 32 warm-up blocks of noise, then
/// the next block up to the entry of the audio callback 0x11A03D20.
fn machine_at_callback() -> Machine {
    machine_at_effect_callback(20, &[], 32)
}

/// [`machine_at_callback`] for any preset: boot, engage, MIDI `pc:<program>` followed by the
/// Control Changes `ccs` (all before the pre-roll, as mc-ref sends the events at time 0), the
/// silent pre-roll until the preset load completes, `warmup` blocks of noise, then the next noise
/// block up to the entry of the audio callback.
fn machine_at_effect_callback(program: u8, ccs: &[(u8, u8)], warmup: u32) -> Machine {
    let mut m = boot::boot(&elf()).unwrap();
    midi::cc(&mut m, 102, 127).unwrap();
    midi::pc(&mut m, program).unwrap();
    for &(num, val) in ccs {
        midi::cc(&mut m, num, val).unwrap();
    }
    let mut preroll = 0;
    while midi::preset_load_pending(&m).unwrap() {
        process_block(&mut m, &[[0; 2]; FRAMES]).unwrap();
        preroll += 1;
        assert!(preroll < 9_000, "preset {program} never loaded");
    }
    assert_eq!(midi::loaded_preset(&m).unwrap(), program);
    for i in 0..warmup {
        process_block(&mut m, &noise(i)).unwrap();
    }
    let block = audio::begin_block(&mut m, &noise(warmup)).unwrap();
    assert!(block.at_callback(), "audio callback not reached");
    assert_eq!(m.pc(), audio::CALLBACK);
    let _ = block; // the test stops at the callback's return instead of finishing it
    m
}

fn work_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if d.exists() {
        std::fs::remove_dir_all(&d).unwrap();
    }
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Byte-level differences between two snapshots: register values by name, then memory per page
/// (a page missing from one side reads as zero there). Returns human-readable lines.
fn diff(a: &Snapshot, b: &Snapshot, a_name: &str, b_name: &str) -> Vec<String> {
    let mut out = Vec::new();
    if a.pc != b.pc {
        out.push(format!("PC: {a_name} {:#x}, {b_name} {:#x}", a.pc, b.pc));
    }
    for ra in &a.registers {
        match b.registers.iter().find(|rb| rb.name == ra.name) {
            None => out.push(format!("register {} missing from {b_name}", ra.name)),
            Some(rb) if rb.value != ra.value => out.push(format!(
                "register {}: {a_name} {:#x}, {b_name} {:#x}",
                ra.name, ra.value, rb.value
            )),
            Some(_) => {}
        }
    }
    assert_eq!(a.page_size, b.page_size);
    let zero = vec![0u8; a.page_size as usize];
    let pages: BTreeSet<u32> = a.pages().into_iter().chain(b.pages()).collect();
    for p in pages {
        let (pa, pb) = (a.page(p), b.page(p));
        let pa = pa.as_deref().unwrap_or(&zero);
        let pb = pb.as_deref().unwrap_or(&zero);
        if pa == pb {
            continue;
        }
        // Coalesce differing bytes into runs.
        let mut i = 0;
        while i < pa.len() {
            if pa[i] == pb[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < pa.len() && pa[i] != pb[i] {
                i += 1;
            }
            out.push(format!(
                "memory {:#010x}..{:#010x}: {a_name} {:02x?} {b_name} {:02x?}",
                p as usize + start,
                p as usize + i,
                &pa[start..i.min(start + 16)],
                &pb[start..i.min(start + 16)]
            ));
        }
    }
    out
}

#[test]
fn diff_reports_register_and_memory_differences() {
    let reg = |v| bfin_emu::RegisterValue {
        name: "R0".into(),
        offset: 0,
        size: 4,
        value: v,
    };
    let snap = |r0, regions| Snapshot {
        pc: 0x100,
        registers: vec![reg(r0)],
        page_size: 0x1000,
        regions,
    };
    let a = snap(
        1,
        vec![(0x2000, vec![1, 2, 3, 4]), (0x5000, vec![0; 0x1000])],
    );
    assert!(diff(&a, &a.clone(), "a", "b").is_empty());
    // A page missing on one side reads as zero there, so dumping zeros is not a difference.
    let b = snap(2, vec![(0x2000, vec![1, 9, 9, 4])]);
    let d = diff(&a, &b, "a", "b");
    assert_eq!(d.len(), 2, "{d:?}");
    assert!(d[0].starts_with("register R0"));
    assert!(
        d[1].starts_with("memory 0x00002001..0x00002003"),
        "{}",
        d[1]
    );
}

// ---- snapshots (no Ghidra needed) -------------------------------------------------------------

/// A snapshot taken at the callback entry, loaded into a fresh machine, runs the callback to the
/// same registers and memory as the original machine.
#[test]
fn snapshot_round_trip_reproduces_a_block() {
    let mut m = boot::boot(&elf()).unwrap();
    midi::cc(&mut m, 102, 127).unwrap();
    for i in 0..4 {
        process_block(&mut m, &noise(i)).unwrap();
    }
    let block = audio::begin_block(&mut m, &noise(4)).unwrap();
    assert!(block.at_callback());
    let dir = work_dir("snapshot_round_trip");
    m.save_snapshot(&dir.join("start")).unwrap();

    let mut loaded = Machine::load_snapshot(&elf(), &dir.join("start")).unwrap();
    rom::install_all(&mut loaded);
    assert_eq!(loaded.pc(), audio::CALLBACK);
    assert_eq!(loaded.registers(), m.registers());

    let ret = m.reg(Reg::RETS);
    m.run_until(ret, CALLBACK_BUDGET).unwrap();
    loaded.run_until(ret, CALLBACK_BUDGET).unwrap();
    m.save_snapshot(&dir.join("original")).unwrap();
    loaded.save_snapshot(&dir.join("loaded")).unwrap();
    let a = Snapshot::read(&dir.join("original")).unwrap();
    let b = Snapshot::read(&dir.join("loaded")).unwrap();
    let d = diff(&a, &b, "original", "loaded");
    assert!(d.is_empty(), "{}", d.join("\n"));
    // The callback did work: it wrote the output slot.
    assert!(!a.regions.is_empty());
    let _ = audio::finish_block(&mut m, block).unwrap();
}

#[test]
fn snapshot_files_describe_registers_and_written_pages() {
    let m = Machine::load_elf(&elf()).unwrap();
    let dir = work_dir("snapshot_files");
    m.save_snapshot(&dir).unwrap();
    let s = Snapshot::read(&dir).unwrap();
    assert_eq!(s.pc, m.pc());
    // Every spec register except the decode context, with spec offsets.
    let names: Vec<&str> = s.registers.iter().map(|r| r.name.as_str()).collect();
    for want in [
        "R0", "P5", "SP", "A0", "LC0", "LT1", "LB1", "RETS", "CC", "PC",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    assert!(!names.contains(&"contextreg") && !names.contains(&"NEXT_PC"));
    let a0 = s.registers.iter().find(|r| r.name == "A0").unwrap();
    assert_eq!((a0.offset, a0.size), (0x80, 8));
    // Only written pages: the loaded ELF image, not the multi-GiB zero-fill segments.
    let total: usize = s.regions.iter().map(|(_, b)| b.len()).sum();
    assert!(total > 0 && total < 64 << 20, "{total} bytes dumped");
    let entry_page = m.pc() & !(s.page_size - 1);
    assert_eq!(
        s.page(entry_page).unwrap()[(m.pc() - entry_page) as usize..][..4],
        m.read_bytes(m.pc(), 4)[..]
    );
    // A page the ELF maps only in part is dumped without its unmapped bytes, and loads back.
    let loaded = Machine::load_snapshot(&elf(), &dir).unwrap();
    assert_eq!(loaded.written_regions(), m.written_regions());
}

// ---- the differential run --------------------------------------------------------------------

/// Text substitutions that let Ghidra's SLEIGH compiler build the emulator's spec, each
/// semantically neutral (re/findings/emulator-selfcheck.md §2): `(x >> 16):2` is the high half
/// of a 4-byte `x`, which Ghidra spells `x(2)`; and the MAC0/MUL0 constructors take their
/// first-word subtables inside the sequence group again (the order icicle's matcher needs is
/// rejected by Ghidra as "mismatched pattern sizes"; the constraint set is the same).
const SPEC_REWRITES: &[(&str, &str, &str)] = &[
    (
        "bfin_dsp.sinc",
        "is (op; x13=1 & x11_12=3) & ACCR0 & EXT0 & D0 {",
        "is (ACCR0 & EXT0; x13=1 & x11_12=3) & D0 {",
    ),
    (
        "bfin_dsp.sinc",
        "is (op; x13=1 & x11_12!=3 & OP0 & M0A & M0B) & ACCR0 & PROD0 & SAT0 & EXT0 & D0 {",
        "is (ACCR0 & PROD0 & SAT0 & EXT0; x13=1 & x11_12!=3 & OP0 & M0A & M0B) & D0 {",
    ),
    (
        "bfin_dsp.sinc",
        "is (op; x13=0 & x11_12!=3 & OP0 & M0A & M0B) & ACCR0 & PROD0 & SAT0 {",
        "is (ACCR0 & PROD0 & SAT0; x13=0 & x11_12!=3 & OP0 & M0A & M0B) {",
    ),
    (
        "bfin_dsp.sinc",
        "is (op; x13=1 & M0A & M0B) & PROD0 & EXT0 & D0 {",
        "is (PROD0 & EXT0; x13=1 & M0A & M0B) & D0 {",
    ),
];

fn ghidra_dir() -> PathBuf {
    std::env::var_os("GHIDRA_INSTALL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_GHIDRA))
}

fn java_home() -> PathBuf {
    std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_JAVA_HOME))
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{cmd:?} failed:\n{text}");
    text
}

/// Ghidra's user-settings directory name for this install (`ghidra_<version>_<release>`).
fn settings_name(ghidra: &Path) -> String {
    let props = std::fs::read_to_string(ghidra.join("Ghidra/application.properties")).unwrap();
    let get = |k: &str| {
        props
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .unwrap_or_else(|| panic!("{k} missing from application.properties"))
            .trim()
            .to_owned()
    };
    format!(
        "{}_{}_{}",
        get("application.name").to_lowercase(),
        get("application.version"),
        get("application.release.name")
    )
}

/// Builds the emulator's spec as the Ghidra language [`TEMP_LANGUAGE`] in an extension under a
/// private Ghidra user-settings root (`XDG_CONFIG_HOME`), so the run sees this language and not
/// the installed Blackfin extension, which is left untouched. Returns the root.
fn build_temp_language(work: &Path, ghidra: &Path) -> PathBuf {
    let staging = work.join("lang");
    std::fs::create_dir_all(&staging).unwrap();
    let sleigh = Path::new(env!("CARGO_MANIFEST_DIR")).join("sleigh");
    for e in std::fs::read_dir(&sleigh).unwrap() {
        let p = e.unwrap().path();
        std::fs::copy(&p, staging.join(p.file_name().unwrap())).unwrap();
    }
    let ldefs = staging.join("blackfin.ldefs");
    let text = std::fs::read_to_string(&ldefs).unwrap();
    let from = "id=\"Blackfin:LE:32:default\"";
    assert_eq!(text.matches(from).count(), 1);
    std::fs::write(
        &ldefs,
        text.replace(from, &format!("id=\"{TEMP_LANGUAGE}\"")),
    )
    .unwrap();
    // `(x >> 16):2` -> `x(2)`
    for e in std::fs::read_dir(&staging).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "sinc") {
            let t = std::fs::read_to_string(&p).unwrap();
            let fixed = rewrite_high_half(&t);
            if fixed != t {
                std::fs::write(&p, fixed).unwrap();
            }
        }
    }
    for (file, from, to) in SPEC_REWRITES {
        let p = staging.join(file);
        let t = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            t.matches(from).count(),
            1,
            "spec rewrite no longer applies: {from}"
        );
        std::fs::write(&p, t.replace(from, to)).unwrap();
    }
    run(Command::new(ghidra.join("support/sleigh"))
        .env("JAVA_HOME", java_home())
        .arg(staging.join("blackfin.slaspec")));
    assert!(staging.join("blackfin.sla").exists());

    // Ghidra names the settings directory `ghidra` inside the user's home and `<user>-ghidra`
    // outside it; install the extension under both.
    let root = work.join("settings");
    let version = settings_name(ghidra);
    let user = std::env::var("USER").unwrap_or_default();
    let props = std::fs::read_to_string(ghidra.join("Ghidra/application.properties")).unwrap();
    let ghidra_version = props
        .lines()
        .find_map(|l| l.strip_prefix("application.version="))
        .unwrap()
        .trim()
        .to_owned();
    for app in ["ghidra".to_owned(), format!("{user}-ghidra")] {
        let ext = root.join(app).join(&version).join("Extensions/BlackfinEmu");
        let langs = ext.join("data/languages");
        std::fs::create_dir_all(&langs).unwrap();
        for e in std::fs::read_dir(&staging).unwrap() {
            let p = e.unwrap().path();
            std::fs::copy(&p, langs.join(p.file_name().unwrap())).unwrap();
        }
        std::fs::write(ext.join("Module.manifest"), "").unwrap();
        std::fs::write(
            ext.join("extension.properties"),
            format!(
                "name=BlackfinEmu\ndescription=bfin-emu SLEIGH spec (temporary, differential \
                 test)\nauthor=bfin-emu\ncreatedOn=2026-10-23\nversion={ghidra_version}\n"
            ),
        )
        .unwrap();
    }
    root
}

/// `(NAME >> 16):2` -> `NAME(2)` (icicle cannot parse the latter, Ghidra not the former).
fn rewrite_high_half(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('(') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let name_len = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(0);
        let (name, after) = tail.split_at(name_len);
        if name_len > 0 {
            if let Some(after) = after.strip_prefix(" >> 16):2") {
                out.push_str(name);
                out.push_str("(2)");
                rest = after;
                continue;
            }
        }
        out.push('(');
        rest = tail;
    }
    out.push_str(rest);
    out
}

#[test]
fn high_half_rewrite() {
    assert_eq!(
        rewrite_high_half("add16((xdr3 >> 16):2, (xdr0 >> 16):2, x13); f(a:2) (b >> 8):2"),
        "add16(xdr3(2), xdr0(2), x13); f(a:2) (b >> 8):2"
    );
}

/// Runs `RunBlockPcodeEmu.java` on `snapshot` in a throw-away project; the result goes to `out`.
fn run_ghidra(work: &Path, settings: &Path, snapshot: &Path, out: &Path) -> String {
    let ghidra = ghidra_dir();
    let host = work.join("host.bin"); // the program only hosts the script
    std::fs::write(&host, [0u8; 16]).unwrap();
    let project = work.join("project");
    std::fs::create_dir_all(&project).unwrap();
    run(Command::new(ghidra.join("support/analyzeHeadless"))
        .env("JAVA_HOME", java_home())
        .env("XDG_CONFIG_HOME", settings)
        .arg(&project)
        .arg("differential")
        .args(["-import"])
        .arg(&host)
        .args(["-loader", "BinaryLoader", "-processor", TEMP_LANGUAGE])
        .args(["-noanalysis", "-deleteProject", "-scriptPath"])
        .arg(repo().join("re/ghidra_scripts"))
        .args(["-postScript", "RunBlockPcodeEmu.java"])
        .arg(snapshot)
        .arg(out))
}

/// One callback compared between the two emulators.
struct CallbackRun {
    /// Instructions bfin-emu ran from the callback entry to its return.
    instructions: u64,
    /// Ghidra's `stats.json`: `instructions` and `hle_calls` (routine name -> calls).
    ghidra_stats: serde_json::Value,
    /// Pages whose content the callback changed (bfin-emu side).
    pages_changed: usize,
    /// Differences between the two result snapshots (empty = identical).
    differences: Vec<String>,
}

impl CallbackRun {
    fn ghidra_instructions(&self) -> Option<u64> {
        self.ghidra_stats["instructions"].as_u64()
    }

    /// HLE ROM calls as `name=count` pairs, sorted by name.
    fn hle_calls(&self) -> String {
        self.ghidra_stats["hle_calls"]
            .as_object()
            .map(|o| {
                let mut v: Vec<String> = o.iter().map(|(k, n)| format!("{k}={n}")).collect();
                v.sort();
                v.join(", ")
            })
            .unwrap_or_default()
    }
}

/// Snapshots `m` (stopped at the callback entry) in `work`, runs the callback to its return in
/// bfin-emu and in Ghidra's p-code emulator, and compares the two results.
fn compare_callback(m: &mut Machine, work: &Path, settings: &Path) -> CallbackRun {
    let start = work.join("start");
    m.save_snapshot(&start).unwrap();
    let ret = m.reg(Reg::RETS);
    let c0 = m.insn_count();
    m.run_until(ret, CALLBACK_BUDGET).unwrap();
    let instructions = m.insn_count() - c0;
    eprintln!("bfin-emu: {instructions} instructions");
    m.save_snapshot(&work.join("emu")).unwrap();

    let log = run_ghidra(work, settings, &start, &work.join("ghidra"));
    for l in log.lines().filter(|l| l.contains("RunBlockPcodeEmu")) {
        eprintln!("{l}");
    }
    // analyzeHeadless exits 0 when the script throws (e.g. an unported ROM routine).
    assert!(
        work.join("ghidra/stats.json").exists(),
        "RunBlockPcodeEmu produced no result:\n{}",
        log.lines()
            .filter(|l| l.contains("ERROR"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let emu = Snapshot::read(&work.join("emu")).unwrap();
    let gh = Snapshot::read(&work.join("ghidra")).unwrap();
    let start = Snapshot::read(&start).unwrap();
    let pages_changed = emu
        .pages()
        .into_iter()
        .filter(|&p| emu.page(p) != start.page(p))
        .count();
    eprintln!("pages changed by the block (bfin-emu): {pages_changed}");
    let ghidra_stats: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(work.join("ghidra/stats.json")).unwrap())
            .unwrap();
    eprintln!("ghidra: {ghidra_stats}");
    CallbackRun {
        instructions,
        ghidra_stats,
        pages_changed,
        differences: diff(&emu, &gh, "bfin-emu", "ghidra"),
    }
}

fn require_ghidra() -> PathBuf {
    let ghidra = ghidra_dir();
    assert!(
        ghidra.join("support/analyzeHeadless").exists(),
        "Ghidra not found at {} (set GHIDRA_INSTALL_DIR)",
        ghidra.display()
    );
    ghidra
}

#[test]
#[ignore = "needs Ghidra (GHIDRA_INSTALL_DIR); run with --ignored"]
fn callback_matches_ghidra_pcode_emulator() {
    let ghidra = require_ghidra();
    let work = work_dir("differential");
    let settings = build_temp_language(&work, &ghidra);

    let mut m = machine_at_callback();
    let r = compare_callback(&mut m, &work, &settings);
    assert!(
        r.pages_changed > 0,
        "the block changed no memory: nothing was compared"
    );
    assert_eq!(r.ghidra_instructions(), Some(r.instructions));
    let d = r.differences;
    assert!(
        d.is_empty(),
        "{} differences:\n{}",
        d.len(),
        d.iter().take(60).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// Variant A of each of the 11 effects (MIDI program = 4 x effect index).
const EFFECT_PROGRAMS: [u8; 11] = [0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40];
/// Activity (CC 6), Shape (CC 7), Repeats (CC 11) and Mix (CC 9) at mid travel.
const EFFECT_CCS: [(u8, u8); 4] = [(6, 64), (7, 64), (11, 64), (9, 64)];
/// 32 noise warm-up blocks plus 1 024 more so the step patterns are running.
const EFFECT_WARMUP_BLOCKS: u32 = 32 + 1_024;

/// Plan 1 Ruling 18: the MOSAIC A check above, for variant A of every effect, with the knobs at
/// mid travel. Every case runs (each prints its result) before the test fails on any mismatch.
#[test]
#[ignore = "needs Ghidra (GHIDRA_INSTALL_DIR); run with --ignored"]
fn callback_matches_ghidra_for_each_effect() {
    let ghidra = require_ghidra();
    let lang = work_dir("differential_effects");
    let settings = build_temp_language(&lang, &ghidra);

    let mut failures = Vec::new();
    let mut table = vec![
        "| Program | Instructions | Pages changed | HLE calls | Result |".to_owned(),
        "|---|---|---|---|---|".to_owned(),
    ];
    for program in EFFECT_PROGRAMS {
        eprintln!("---- pc:{program}");
        let work = work_dir(&format!("differential_effects/pc{program}"));
        let mut m = machine_at_effect_callback(program, &EFFECT_CCS, EFFECT_WARMUP_BLOCKS);
        let r = compare_callback(&mut m, &work, &settings);
        let mut problems = Vec::new();
        if r.pages_changed == 0 {
            problems.push("the block changed no memory: nothing was compared".to_owned());
        }
        if r.ghidra_instructions() != Some(r.instructions) {
            problems.push(format!(
                "instruction count: bfin-emu {}, ghidra {:?}",
                r.instructions,
                r.ghidra_instructions()
            ));
        }
        if !r.differences.is_empty() {
            problems.push(format!(
                "{} differences:\n{}",
                r.differences.len(),
                r.differences
                    .iter()
                    .take(60)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        table.push(format!(
            "| {program} | {} | {} | {} | {} |",
            r.instructions,
            r.pages_changed,
            r.hle_calls(),
            if problems.is_empty() {
                "identical"
            } else {
                "DIFFERENT"
            }
        ));
        if !problems.is_empty() {
            failures.push(format!("pc:{program}: {}", problems.join("\n")));
        }
    }
    eprintln!("{}", table.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

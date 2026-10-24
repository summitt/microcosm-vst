//! `MicrocosmEngine` (`mc_dsp::microcosm`, re/findings/engine.md) against the firmware's whole
//! block: the main process FUN_11A02F48 with the control tick around it.
//!
//! - `engine_blocks_match_firmware_from_snapshot`: every module's state decoded from the
//!   `mosaic-a` fixture ([`decode_engine`]), then 3000 blocks of noise in both, the knobs
//!   (CC 6, 7, 8, 9, 11, 12) moved to fresh seeded values every 500 blocks (as MIDI on the
//!   firmware, as `ControlState` values `v / 127` in Rust): the output words are bit-exact.
//! - `engine_cold_start_matches_mc_ref`: `MicrocosmEngine::new()` against the firmware from
//!   its boot, the same silent pre-roll and 10 s of test signal in both: bit-exact.
//!
//! Both feed the Rust engine through `Engine::process_block` (f32 in and out: a codec word `w`
//! is `w / 2^23`), with the DAW's left channel on the firmware's second codec word.
//!
//! Debugging aid: `ENGINE_DEEP=<n>` compares, after every block from the `n`-th block the test
//! runs on (slow), the state of: the gains, the three band filters, the envelope follower, the
//! resonant filter, the global pitch modulation (not its line), every grain-engine field (not
//! the record buffer or the delay lines), the control clock, the preset control state, the
//! program layer's fields, the MOSAIC state, the input stage (FIR states) and the reverb (with
//! its lines); it names the first that differs. Not compared: the knob targets and the
//! engine-level fields of `MicrocosmEngine` (routing, relay, sample counter).

use bfin_emu::audio::{self, FRAMES};
use bfin_emu::{midi, Machine};
use mc_diff::decode::{
    decode_band_filter, decode_control_clock, decode_engine, decode_engine_globals,
    decode_envelope_follower, decode_gains, decode_grain_engine_into, decode_input_stage,
    decode_pitch_mod, decode_program_layer, decode_resonant_filter, decode_reverb,
    grain_engine_field_bits, AUDIO_OBJ, BAND_FILTER_LEN, ENGINE, ENGINE_LEN, GAINS_LEN,
    PITCH_MOD_DELAY_LEN, PITCH_MOD_LEN, RESONANT_FILTER_LEN, REVERB_LINES_LEN, RNG_STATE,
    RNG_STATE_LEN,
};
use mc_diff::{elf, mosaic_a, noise_block};
use mc_dsp::chain::input::{f32_to_word, word_to_f32};
use mc_dsp::control::knobs::{KnobLayer, KnobTargets};
use mc_dsp::voice::GrainEngine;
use mc_dsp::{Actions, BlockContext, ControlState, Engine, MicrocosmEngine, BLOCK};

/// The host context of the parity runs: the firmware's default tempo, transport stopped.
const CTX: BlockContext = BlockContext {
    tempo_bpm: 120.0,
    beat: 0.0,
    playing: false,
    jumped: false,
};
/// The looper module (its output block at +0x80 / +0xC0 must stay silent: the looper is not
/// ported, and stopped it outputs nothing).
const LOOPER: u32 = 0x0800_C480;

/// The input FIR states (both channels) and the reverb's last all-pass words.
const INPUT_FIR_STATES: u32 = 0x1190_2DC8;
const ALLPASS_BACK: u32 = 0x1190_32B4;

/// Blocks [`run_block`] has run in this process (for `ENGINE_DEEP`).
static BLOCKS_RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A deterministic generator for the knob values and the test signal.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn unit(&mut self) -> f64 {
        f64::from(self.next()) / f64::from(1u32 << 31)
    }
}

/// Sets knob CC `cc` to `v` on the firmware (MIDI) and in `c` (`v / 127`). A value equal to
/// the knob's current one is not sent: the firmware's CC handler re-runs the knob's setter even
/// then (the Mix and Space laws restart their glides), while for `ControlState` (and a pot) an
/// unchanged value is no change.
fn set_knob(m: &mut Machine, c: &mut ControlState, cc: u8, v: u8) {
    let x = f32::from(v) / 127.0;
    let knob = match cc {
        6 => &mut c.activity,
        7 => &mut c.shape,
        8 => &mut c.filter,
        9 => &mut c.mix,
        11 => &mut c.repeats,
        12 => &mut c.space,
        _ => panic!("CC {cc} not mirrored"),
    };
    if *knob == x {
        return;
    }
    *knob = x;
    midi::cc(m, cc, v).unwrap();
}

/// Runs one block on both sides and asserts that the outputs are bit-exact. `input` is the
/// emulator's 1.31 block (`[first word, second word]` per frame, low 8 bits zero). Returns the
/// firmware's output words.
#[track_caller]
fn run_block(
    m: &mut Machine,
    e: &mut MicrocosmEngine,
    c: &ControlState,
    input: &[[i32; 2]; FRAMES],
    at: &str,
) -> [[i32; 2]; FRAMES] {
    let fw = audio::process_block(m, input).unwrap();
    let mut io: [[f32; 2]; BLOCK] =
        std::array::from_fn(|i| [word_to_f32(input[i][1] >> 8), word_to_f32(input[i][0] >> 8)]);
    e.process_block(&mut io, &CTX, c, Actions::empty());
    let fw_words: Vec<[i32; 2]> = fw.iter().map(|f| [f[0] >> 8, f[1] >> 8]).collect();
    let rust_words: Vec<[i32; 2]> = io
        .iter()
        .map(|f| [f32_to_word(f[1]), f32_to_word(f[0])])
        .collect();
    if rust_words != fw_words && std::env::var_os("ENGINE_DUMP").is_some() {
        eprintln!(
            "{at}: input {:?}",
            input.iter().map(|f| f[1] >> 8).collect::<Vec<_>>()
        );
        eprintln!("{at}: rust {rust_words:?}\n{at}: firmware {fw_words:?}");
        let rec = m.read_u32(ENGINE + mc_diff::decode::ENGINE_RECORD_PTR as u32);
        let n = mc_dsp::voice::voice::RECORD_LEN as usize;
        let fw = mc_diff::read_i32s(&m.read_bytes(rec, 8 * n));
        let diffs: Vec<usize> = (0..n)
            .filter(|&i| e.grain.record.read(i as i32) != (fw[i], fw[n + i]))
            .collect();
        eprintln!(
            "{at}: record buffer: {} words differ, first {:?}, write_pos {}",
            diffs.len(),
            diffs
                .iter()
                .take(5)
                .map(|&i| (i, e.grain.record.read(i as i32), (fw[i], fw[n + i])))
                .collect::<Vec<_>>(),
            e.grain.write_pos
        );
        for (k, v) in e
            .grain
            .voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.active != 0)
        {
            eprintln!("voice {k}: {v:?}");
        }
    }
    for (i, (r, f)) in rust_words.iter().zip(&fw_words).enumerate() {
        assert!(
            r == f,
            "{at}: frame {i}: rust [{:#08x}, {:#08x}], firmware [{:#08x}, {:#08x}]",
            r[0] & 0xFF_FFFF,
            r[1] & 0xFF_FFFF,
            f[0] & 0xFF_FFFF,
            f[1] & 0xFF_FFFF
        );
    }
    let looper = mc_diff::read_i32s(&m.read_bytes(LOOPER + 0x80, 0x80));
    assert!(
        looper.iter().all(|&x| x == 0),
        "{at}: the looper's output is not silent"
    );
    let n = BLOCKS_RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if std::env::var("ENGINE_DEEP").is_ok_and(|v| v.parse().is_ok_and(|from: usize| n >= from)) {
        check_modules(m, e, at);
    }
    std::array::from_fn(|i| fw_words[i])
}

/// Every module's state against the firmware's, naming the first that differs.
#[track_caller]
fn check_modules(m: &Machine, e: &mut MicrocosmEngine, at: &str) {
    let obj = m.read_bytes(AUDIO_OBJ, GAINS_LEN);
    let same = |what: &str, a: String, b: String| {
        if a != b {
            let p = a
                .bytes()
                .zip(b.bytes())
                .position(|(x, y)| x != y)
                .unwrap_or(0);
            let s = p.saturating_sub(100);
            panic!(
                "{at}: {what} differs\n  rust:     ...{}\n  firmware: ...{}",
                a.get(s..(p + 100).min(a.len())).unwrap_or(""),
                b.get(s..(p + 100).min(b.len())).unwrap_or("")
            );
        }
    };
    same(
        "gains",
        format!("{:?}", e.gains),
        format!("{:?}", decode_gains(&obj)),
    );
    for (name, off, f) in [
        ("input filter", 0x164C, &e.input_filter),
        ("engine filter", 0x1700, &e.engine_filter),
        ("post filter", 0x173C, &e.post_filter),
    ] {
        same(
            name,
            format!("{f:?}"),
            format!("{:?}", decode_band_filter(&obj[off..off + BAND_FILTER_LEN])),
        );
    }
    same(
        "envelope",
        format!("{:?}", e.envelope),
        format!("{:?}", decode_envelope_follower(&obj)),
    );
    let f = 0x1190;
    same(
        "filter",
        format!("{:?}", e.filter),
        format!(
            "{:?}",
            decode_resonant_filter(&obj[f..f + RESONANT_FILTER_LEN])
        ),
    );
    let mut pm = decode_pitch_mod(
        &obj[0x238..0x238 + PITCH_MOD_LEN],
        &[0; PITCH_MOD_DELAY_LEN],
    );
    pm.delay = e.pitch_mod.delay.clone();
    same("pitch mod", format!("{:?}", e.pitch_mod), format!("{pm:?}"));
    let mut scratch = GrainEngine::new();
    decode_grain_engine_into(
        &mut scratch,
        &m.read_bytes(ENGINE, ENGINE_LEN),
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(|a, n| m.read_bytes(a, n)),
    );
    let (a, b) = (
        grain_engine_field_bits(&e.grain),
        grain_engine_field_bits(&scratch),
    );
    if let Some(((name, x), (_, y))) = a.iter().zip(&b).find(|((_, x), (_, y))| x != y) {
        panic!("{at}: engine field {name}: rust {x:#x}, firmware {y:#x}");
    }
    let mut c = decode_control_clock(|a, n| m.read_bytes(a, n));
    c.clock.host_driven = true;
    c.set_reported_step(e.clock.clock.step);
    same("control clock", format!("{:?}", e.clock), format!("{c:?}"));
    let mut fl = decode_program_layer(|a, n| m.read_bytes(a, n));
    same(
        "preset control",
        format!("{:?}", e.layer.control),
        format!("{:?}", fl.control),
    );
    let l = &e.layer;
    same(
        "program layer",
        format!(
            "{:?}",
            (
                l.loaded,
                l.selected,
                l.apply_pending,
                l.callback,
                l.change_pending,
                l.pending,
                l.requested,
                l.request_time,
                l.reload,
                l.enabled,
                l.normal_mode_ready
            )
        ),
        format!(
            "{:?}",
            (
                fl.loaded,
                fl.selected,
                fl.apply_pending,
                fl.callback,
                fl.change_pending,
                fl.pending,
                fl.requested,
                fl.request_time,
                fl.reload,
                fl.enabled,
                fl.normal_mode_ready
            )
        ),
    );
    let rust_mosaic = format!("{:?}", e.layer.mosaic_mut());
    same(
        "MOSAIC state",
        rust_mosaic,
        format!("{:?}", fl.mosaic_mut()),
    );
    same(
        "input stage",
        format!("{:?}", e.input),
        format!(
            "{:?}",
            decode_input_stage(&m.read_bytes(INPUT_FIR_STATES, 0x140), &obj)
        ),
    );
    let lines = m.read_bytes(m.read_u32(AUDIO_OBJ + 0x1118), REVERB_LINES_LEN);
    let fr = decode_reverb(&obj, &lines, &m.read_bytes(ALLPASS_BACK, 8));
    if *e.reverb != fr {
        let r = &e.reverb;
        let part = if r.tank != fr.tank {
            "tank"
        } else if r.pitch_mod != fr.pitch_mod {
            "pitch modulation"
        } else if r.filters != fr.filters {
            "filters"
        } else if r.diffusers != fr.diffusers {
            "diffusers"
        } else if r.allpasses != fr.allpasses {
            "all-passes"
        } else {
            "fades or flags"
        };
        panic!("{at}: reverb differs ({part})");
    }
}

#[test]
fn engine_blocks_match_firmware_from_snapshot() {
    let mut m = mosaic_a();
    let mut e = decode_engine(|a, n| m.read_bytes(a, n));
    let mut c = e.controls;
    let mut g = Lcg(0xB10C_5EED);
    let mut seed = 0x0E1D_B10C;
    let (mut wet_blocks, mut voiced_blocks, mut grains) = (0, 0, 0);
    let mut starts: Vec<u32> = e.grain.voices.iter().map(|v| v.trigger_time).collect();
    for b in 0..3000 {
        if b % 500 == 0 {
            for cc in [6, 7, 8, 9, 11, 12] {
                set_knob(&mut m, &mut c, cc, g.below(128) as u8);
            }
        }
        // Noise in bursts of 300 blocks with gaps of 300 (the gaps re-arm the onset trigger).
        let input = if b % 600 < 300 {
            noise_block(&mut seed)
        } else {
            [[0; 2]; FRAMES]
        };
        run_block(&mut m, &mut e, &c, &input, &format!("block {b}"));
        if e.grain.out_l.iter().any(|&x| x != 0) {
            wet_blocks += 1;
        }
        voiced_blocks += usize::from(e.grain.active_voices() > 0);
        for (t, v) in starts.iter_mut().zip(&e.grain.voices) {
            grains += usize::from(*t != v.trigger_time);
            *t = v.trigger_time;
        }
    }
    eprintln!(
        "blocks with effect output: {wet_blocks}, with voices playing: {voiced_blocks}, grains \
         started: {grains}"
    );
    // MOSAIC A at the fixture's 1/4 subdivision starts a grain per step (about 2 s).
    assert!(
        wet_blocks > 1000 && voiced_blocks > 1000 && grains >= 5,
        "{wet_blocks} / {voiced_blocks} / {grains}"
    );
}

/// Blocks each preset is held in [`engine_program_changes_match_firmware`].
const HOLD: usize = 1600;

/// MOSAIC B, C, D and back to A by Program Change from the `mosaic-a` snapshot (Time at 8X):
/// MIDI PC on the firmware, `ControlState::preset` in Rust (the plugin's path: `apply_controls` →
/// `select_preset` → the change, the load with its chain-filter step, the apply), with knob
/// changes and noise bursts. The output words are bit-exact every block, and so is the grain
/// engine's random generator (which every draw of the programs advances).
#[test]
fn engine_program_changes_match_firmware() {
    let mut m = mosaic_a();
    let mut e = decode_engine(|a, n| m.read_bytes(a, n));
    let mut c = e.controls;
    let mut g = Lcg(0x9C0D_E5ED);
    let mut seed = 0x0B0B_1E5E;
    let mut voiced = [0usize; 4];
    // Time to 8X (CC 10 = 126, zone 5), so the programs step every 62.5 ms.
    // Its own block: within one block the engine applies a preset change before the
    // subdivision (as a PC followed by a CC; re/findings/engine.md §1).
    midi::cc(&mut m, 10, 126).unwrap();
    c.subdivision = mc_dsp::Subdivision::Octuple;
    run_block(&mut m, &mut e, &c, &[[0; 2]; FRAMES], "Time to 8X");
    for (k, preset) in [21u8, 22, 23, 20].into_iter().enumerate() {
        midi::pc(&mut m, preset).unwrap();
        c.preset = mc_dsp::PresetId(preset);
        for b in 0..HOLD {
            if b % 250 == 100 {
                for cc in [6, 7, 8, 9, 11, 12] {
                    set_knob(&mut m, &mut c, cc, g.below(128) as u8);
                }
            }
            let input = if b % 200 < 100 {
                noise_block(&mut seed)
            } else {
                [[0; 2]; FRAMES]
            };
            let at = format!("preset {preset}, block {b}");
            run_block(&mut m, &mut e, &c, &input, &at);
            let rng = mc_diff::decode::decode_rng(&m.read_bytes(RNG_STATE, RNG_STATE_LEN));
            assert!(e.grain.rng == rng, "{at}: the random generator differs");
            if e.layer.callback == Some(mc_dsp::PresetId(preset)) {
                voiced[k] += usize::from(e.grain.active_voices() > 0);
            }
        }
        assert_eq!(
            e.layer.loaded,
            u32::from(preset),
            "preset {preset} not loaded"
        );
        assert_eq!(
            e.layer.callback,
            Some(mc_dsp::PresetId(preset)),
            "preset {preset}'s program not running"
        );
    }
    eprintln!("blocks with voices under B, C, D, A: {voiced:?}");
    assert!(voiced.iter().all(|&n| n > 300), "{voiced:?}");
}

/// Blocks each preset is held in [`knobs_and_program_change_in_one_block_match_firmware`].
const ONE_GAP_HOLD: usize = 1200;

/// The knob CCs 6, 7, 8, 9, 11 and 12 and a Program Change in the same gap between two blocks
/// (the plugin's USER-preset recall: `apply_controls` runs the knob setters, then the preset
/// change, in one block), in both MIDI orders on the firmware: knobs then PC, and PC then knobs.
/// MOSAIC B, C, D and back to A from the `mosaic-a` snapshot. The output words and the random
/// generator are bit-exact every block, and every module's state at each change and at the end
/// of each preset.
#[test]
fn knobs_and_program_change_in_one_block_match_firmware() {
    let mut m = mosaic_a();
    let mut e = decode_engine(|a, n| m.read_bytes(a, n));
    let mut c = e.controls;
    let mut g = Lcg(0x0AE6_0DE5);
    let mut seed = 0x1B10_C0DE;
    let mut orders = [0usize; 2];
    for (k, preset) in [21u8, 22, 23, 20].into_iter().enumerate() {
        let knobs_first = k % 2 == 0;
        // Fresh values that differ from the current ones, so every CC is sent.
        let mut send_knobs = |m: &mut Machine, c: &mut ControlState| {
            for cc in [6, 7, 8, 9, 11, 12] {
                let v = loop {
                    let v = g.below(128) as u8;
                    let cur = match cc {
                        6 => c.activity,
                        7 => c.shape,
                        8 => c.filter,
                        9 => c.mix,
                        11 => c.repeats,
                        _ => c.space,
                    };
                    if f32::from(v) / 127.0 != cur {
                        break v;
                    }
                };
                set_knob(m, c, cc, v);
            }
        };
        if knobs_first {
            send_knobs(&mut m, &mut c);
            midi::pc(&mut m, preset).unwrap();
        } else {
            midi::pc(&mut m, preset).unwrap();
            send_knobs(&mut m, &mut c);
        }
        c.preset = mc_dsp::PresetId(preset);
        orders[usize::from(!knobs_first)] += 1;
        let order = if knobs_first {
            "knobs, PC"
        } else {
            "PC, knobs"
        };
        for b in 0..ONE_GAP_HOLD {
            let input = if b % 200 < 100 {
                noise_block(&mut seed)
            } else {
                [[0; 2]; FRAMES]
            };
            let at = format!("preset {preset} ({order}), block {b}");
            run_block(&mut m, &mut e, &c, &input, &at);
            let rng = mc_diff::decode::decode_rng(&m.read_bytes(RNG_STATE, RNG_STATE_LEN));
            assert!(e.grain.rng == rng, "{at}: the random generator differs");
            if b == 0 || b == ONE_GAP_HOLD - 1 {
                check_modules(&m, &mut e, &at);
            }
        }
        assert_eq!(
            e.layer.callback,
            Some(mc_dsp::PresetId(preset)),
            "preset {preset} ({order}): its program is not running"
        );
    }
    assert_eq!(orders, [2, 2], "both MIDI orders");
}

/// Seconds of test signal after the pre-roll.
const SIGNAL_SECS: usize = 10;

/// The cold-start test signal, as 1.31 frames on the second (mono) word: seeded noise bursts,
/// a sine sweep and decaying plucks.
fn test_signal() -> Vec<i32> {
    let n = SIGNAL_SECS * 48_000;
    let mut g = Lcg(0xC01D_57A7);
    let mut x = vec![0.0f64; n];
    // 0-3 s: noise bursts of 100-300 ms with gaps.
    let mut t = 0;
    while t < 3 * 48_000 {
        let len = 4800 + g.below(9600) as usize;
        for s in x.iter_mut().skip(t).take(len.min(3 * 48_000 - t)) {
            *s = 0.5 * (2.0 * g.unit() - 1.0);
        }
        t += len + 4800 + g.below(14_400) as usize;
    }
    // 3-6 s: a sine sweep, 50 Hz to 8 kHz.
    let (f0, f1, len) = (50.0f64, 8000.0f64, 3.0 * 48_000.0);
    let mut phase = 0.0f64;
    for (i, s) in x.iter_mut().skip(3 * 48_000).take(len as usize).enumerate() {
        let f = f0 * (f1 / f0).powf(i as f64 / len);
        phase += 2.0 * std::f64::consts::PI * f / 48_000.0;
        *s = 0.4 * phase.sin();
    }
    // 6-10 s: decaying plucks every 250 ms.
    for k in 0..16 {
        let at = 6 * 48_000 + k * 12_000;
        let f = 110.0 * 2f64.powf(f64::from(g.below(24)) / 12.0);
        for i in 0..12_000 {
            let tt = i as f64 / 48_000.0;
            x[at + i] += 0.6 * (2.0 * std::f64::consts::PI * f * tt).sin() * (-tt * 12.0).exp();
        }
    }
    x.iter()
        .map(|&s| ((s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32) << 8)
        .collect()
}

#[test]
fn engine_cold_start_matches_mc_ref() {
    // The firmware: `boot::boot` (power-up, first tick, silent blocks to the first pot scan),
    // engaged with CC 102 = 127, as mc-ref and the fixtures do. Rust: the same blocks.
    let mut m = bfin_emu::boot::boot(&elf()).unwrap();
    let boot_blocks = (m.read_u32(0x11B0_0968) / 16) as usize;
    let mut e = MicrocosmEngine::new();
    // The pots read 0 in the emulator: every knob fully counter-clockwise (Time: 1/4). The
    // Shift layer is `ControlState::default()`, the firmware's power-on values.
    let mut c = ControlState {
        activity: 0.0,
        shape: 0.0,
        filter: 0.0,
        mix: 0.0,
        repeats: 0.0,
        space: 0.0,
        loop_level: 0.0,
        subdivision: mc_dsp::Subdivision::Quarter,
        ..ControlState::default()
    };
    let silence = [[0; 2]; FRAMES];
    let e_boot = |e: &mut MicrocosmEngine, c: &ControlState| {
        let mut io = [[0.0f32; 2]; BLOCK];
        e.process_block(&mut io, &CTX, c, Actions::empty());
        assert!(
            io.iter().flatten().all(|&x| x == 0.0),
            "output during the boot"
        );
    };
    for _ in 0..boot_blocks {
        e_boot(&mut e, &c);
    }
    midi::cc(&mut m, 102, 127).unwrap();
    // A wet mix with the effect's knobs mid-way, on both sides.
    for (cc, v) in [(9, 80), (6, 64), (11, 70), (12, 50), (8, 100)] {
        set_knob(&mut m, &mut c, cc, v);
    }
    // Silent pre-roll until the power-up preset load has completed and the gains settled.
    let mut pre = 0;
    while midi::preset_load_pending(&m).unwrap() || !audio::gains_settled(&m).unwrap() {
        run_block(
            &mut m,
            &mut e,
            &c,
            &silence,
            &format!("pre-roll block {pre}"),
        );
        pre += 1;
        assert!(pre < 9000, "pre-roll did not end");
    }
    assert_eq!(midi::loaded_preset(&m).unwrap(), 20);
    eprintln!("boot {boot_blocks} blocks, pre-roll {pre} blocks");
    let x = test_signal();
    let (mut wet_blocks, mut voiced_blocks) = (0, 0);
    for (b, chunk) in x.chunks(FRAMES).enumerate() {
        let input: [[i32; 2]; FRAMES] = std::array::from_fn(|i| [chunk[i], chunk[i]]);
        run_block(&mut m, &mut e, &c, &input, &format!("signal block {b}"));
        wet_blocks += usize::from(e.grain.out_l.iter().any(|&x| x != 0));
        voiced_blocks += usize::from(e.grain.active_voices() > 0);
    }
    eprintln!("signal: {wet_blocks} blocks with effect output, {voiced_blocks} with voices");
    assert!(
        wet_blocks > 10_000 && voiced_blocks > 5000,
        "{wet_blocks} / {voiced_blocks}"
    );
}

/// `ControlState::default()` carries the firmware's power-on values where the firmware has a
/// constant (the application constructor FUN_080DB666): effect volume 1.0, mod rate 0, reverb
/// mode request 2. The knob targets they map to equal the booted firmware's, and the engine
/// at power-on makes no change for them in its first block.
#[test]
fn defaults_match_firmware_power_on() {
    let m = bfin_emu::boot::boot(&elf()).unwrap();
    let app_float = |off: u32| f32::from_bits(m.read_u32(mc_diff::decode::APP + off));
    // The firmware, after boot: app+0x4B28 mod rate, +0x4B34 effect volume, +0x4B1C reverb
    // request (a float).
    let (fw_mod_rate, fw_fx_volume, fw_reverb) =
        (app_float(0x4B28), app_float(0x4B34), app_float(0x4B1C));
    assert_eq!(fw_mod_rate, 0.0);
    assert_eq!(fw_fx_volume, 1.0);
    assert_eq!(fw_reverb, 2.0);

    // The defaults through the knob layer reach the same targets.
    let c = ControlState::default();
    let mut t = KnobTargets::default();
    KnobLayer::new().apply_all(&c, &mut t);
    assert_eq!(t.mod_rate.to_bits(), fw_mod_rate.to_bits());
    assert_eq!(t.fx_volume.to_bits(), fw_fx_volume.to_bits());
    assert_eq!(f32::from(t.reverb_mode).to_bits(), fw_reverb.to_bits());
    assert_eq!(c.reverb_mode, mc_dsp::ReverbMode::LargeHall);

    // The engine at power-on: the default Shift layer is no change, so the first block starts
    // no glide and no reverb mode sequence.
    let mut e = MicrocosmEngine::new();
    let mut probe = KnobTargets::default();
    KnobLayer::new().apply(&c, &e.controls, &mut probe);
    assert!(
        !probe.changed.mod_rate && !probe.changed.fx_volume && !probe.changed.reverb_mode,
        "{:?}",
        probe.changed
    );
    let (gains, clock, pitch_mod, knobs) =
        (e.gains, e.clock.clone(), e.pitch_mod.clone(), e.knobs);
    e.apply_controls(&c);
    assert_eq!(e.gains, gains, "gains changed (a glide started)");
    assert_eq!(e.clock, clock, "reverb sequence or clock changed");
    assert_eq!(e.pitch_mod, pitch_mod, "mod rate changed");
    assert_eq!(e.knobs, knobs, "knob targets changed");
}

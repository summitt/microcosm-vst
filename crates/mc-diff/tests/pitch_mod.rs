//! The pitch modulation (`mc_dsp::chain::pitch_mod`) against the firmware
//! (re/findings/chain-pitch-mod.md): the global instance's per-sample process FUN_11a08298 as the
//! main process's loop runs it over a block (0x11A03500-0x11A03560), its setter FUN_11a07b4a
//! (modes 0 depth, 1 linear rate, 2 Mod rate knob), FUN_11a0853a (LFO level), the constructor
//! FUN_11a07dfc and the control-tick step that applies the Mod depth target (inline in
//! FUN_080ded5c, 0x080DEF96-0x080DEFE2).
//!
//! The effect buffer the stage runs on is silent in the MOSAIC A fixture, so the process test
//! writes noise into it each time execution reaches the loop, then replays the block in Rust from
//! the decoded before-state: the buffer, the whole struct and the whole delay line must match bit
//! for bit. Mod depth (CC 19) and Mod freq (CC 14) are set through MIDI and reach the stage
//! through the firmware's own paths (the depth through the control tick).

use bfin_emu::{audio, midi, Machine, Reg};
use mc_diff::decode::{decode_pitch_mod, PITCH_MOD_DELAY_LEN, PITCH_MOD_FIELDS, PITCH_MOD_LEN};
use mc_diff::{assert_words_eq, capture_section_with, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::pitch_mod::{DepthControl, PitchMod};
use mc_dsp::fixed::Fr32;

const LOOP_START: u32 = 0x11A0_3500;
const LOOP_END: u32 = 0x11A0_3560;
const SETTER: u32 = 0x11A0_7B4A;
const LFO_LEVEL: u32 = 0x11A0_853A;
const CONSTRUCT: u32 = 0x11A0_7DFC;
/// The depth step inside the control tick FUN_080ded5c: from the target's load to the code both
/// of its outcomes continue at.
const DEPTH_STEP_START: u32 = 0x080D_EF96;
const DEPTH_STEP_END: u32 = 0x080D_EFE2;
const AUDIO_OBJ: u32 = 0x0800_4780;
/// The global pitch modulation, audio obj+0x238.
const PITCH_MOD: u32 = AUDIO_OBJ + 0x238;
/// The effect-buffer pointer the loop processes (audio obj+0xFD4).
const BUFFER_PTR: u32 = AUDIO_OBJ + 0xFD4;
/// The delay line is at `*(audio obj+0x1118) + 0x140000`.
const DELAY_BASE_PTR: u32 = AUDIO_OBJ + 0x1118;
const DELAY_OFFSET: u32 = 0x14_0000;
/// The mix fade step the process reads (global, written by FUN_11a08556).
const MIX_STEP_GLOBAL: u32 = 0x1190_3314;
const APP: u32 = 0x0800_CDBC;
/// Mod depth target (app+0x476C), the depth last applied (app+0x4B24), the control tick's
/// counter for it and its start-up flag.
const DEPTH_TARGET: u32 = APP + 0x476C;
const DEPTH_APPLIED: u32 = APP + 0x4B24;
const DEPTH_TICKS: u32 = 0x1180_2DB0;
const STARTUP_FLAG: u32 = 0x0800_D0F2;
/// The grain engine's active voices and voice budget (engine 0x08006450 +0x5FD4, +0x190).
const ENGINE: u32 = 0x0800_6450;
const ACTIVE_VOICES: u32 = ENGINE + 0x5FD4;
const VOICE_BUDGET: u32 = ENGINE + 0x190;
const CC_MOD_FREQ: u8 = 14;
const CC_MOD_DEPTH: u8 = 19;
/// One buffer: 16 words of the left channel, then 16 of the right.
const BUF: u32 = 0x80;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const SETTER_BUDGET: u64 = 400_000;

fn halves(b: &[u8]) -> ([Fr32; 16], [Fr32; 16]) {
    let w = read_i32s(b);
    (
        std::array::from_fn(|i| w[i]),
        std::array::from_fn(|i| w[16 + i]),
    )
}

/// Every decoded struct field as raw bits (floats by their bit patterns, so NaN and -0 compare).
fn bits(p: &PitchMod) -> Vec<u32> {
    vec![
        p.depth_fr as u32,
        p.read_pos as u32,
        p.rate_now as u32,
        p.depth_target as u32,
        p.rate as u32,
        p.phase_copy as u32,
        p.write as u32,
        p.frac as u32,
        p.offset as u32,
        p.offset_sign as u32,
        p.depth_now as u32,
        p.center as u32,
        p.mix as u32,
        p.prev_sine as u32,
        p.depth.to_bits(),
        p.rate_hz.to_bits(),
        p.sine as u32,
        p.phase as u32,
        p.rate_alt as u32,
        p.lfo_level.to_bits(),
        p.depth_x128.to_bits(),
        p.depth_x64.to_bits(),
        p.out_l as u32,
        p.out_r as u32,
    ]
}

/// Asserts that the firmware's struct `fw` decodes to `port` (the delay line too, when `delay`
/// is given), and that the bytes the decoder does not read are the same in `fw` and `untouched`
/// (from +0x04 on: the vtable word is not compared).
#[track_caller]
fn assert_pitch_mod_eq(
    what: &str,
    call: usize,
    fw: &[u8],
    delay: Option<&[u8]>,
    port: &PitchMod,
    untouched: &[u8],
) {
    let expected = decode_pitch_mod(fw, delay.unwrap_or(&[0; PITCH_MOD_DELAY_LEN]));
    assert_eq!(
        bits(&expected),
        bits(port),
        "{what}, call {call}: {expected:?} vs {port:?}"
    );
    if delay.is_some() {
        for c in 0..2 {
            assert_words_eq(
                &format!("{what}: delay line {c}"),
                call,
                &expected.delay[c],
                &port.delay[c],
            );
        }
    }
    for i in 4..PITCH_MOD_LEN {
        if !PITCH_MOD_FIELDS.iter().any(|&(a, b)| (a..b).contains(&i)) {
            assert_eq!(
                fw[i], untouched[i],
                "{what}, call {call}: unmodelled byte +{i:#x} changed"
            );
        }
    }
}

/// Captures `blocks` passes through the loop with noise written into the effect buffer
/// (`extreme` adds full-scale words), replays each block in Rust and checks it; returns the
/// number of FUN_11a08298 calls checked (16 per block).
fn check(m: &mut Machine, what: &str, blocks: usize, seed: &mut u64, extreme: bool) -> usize {
    let mut in_seed = *seed ^ 0xA5A5;
    let records = capture_section_with(
        m,
        LOOP_START,
        LOOP_END,
        |m| {
            vec![
                (m.read_u32(BUFFER_PTR), BUF),
                (PITCH_MOD, PITCH_MOD_LEN as u32),
                (
                    m.read_u32(DELAY_BASE_PTR) + DELAY_OFFSET,
                    PITCH_MOD_DELAY_LEN as u32,
                ),
                (MIX_STEP_GLOBAL, 4),
            ]
        },
        blocks,
        || noise_block(seed),
        usize::MAX,
        |m| {
            let mut words: Vec<u8> = Vec::with_capacity(BUF as usize);
            for (k, pair) in noise_block(&mut in_seed).iter().enumerate() {
                for (c, &s) in pair.iter().enumerate() {
                    let s = match (extreme, (k + c) % 4) {
                        (true, 0) => i32::MIN,
                        (true, 1) => i32::MAX,
                        _ => s,
                    };
                    words.extend_from_slice(&s.to_le_bytes());
                }
            }
            let at = m.read_u32(BUFFER_PTR);
            m.try_write_bytes(at, &words)?;
            Ok(())
        },
    )
    .expect("capturing the pitch-modulation loop");
    assert_eq!(records.len(), blocks, "{what}: one pass per block");
    for (i, r) in records.iter().enumerate() {
        let buf = r.before[0].0;
        let delay_at = r.before[2].0;
        assert_eq!(
            region(&r.before, MIX_STEP_GLOBAL, 4),
            0x53E2u32.to_le_bytes(),
            "{what}: the mix step"
        );
        let before = region(&r.before, PITCH_MOD, PITCH_MOD_LEN);
        let delay_before = region(&r.before, delay_at, PITCH_MOD_DELAY_LEN);
        let mut p = decode_pitch_mod(before, delay_before);
        let (mut l, mut rr) = halves(region(&r.before, buf, BUF as usize));
        p.process(&mut l, &mut rr);
        let (el, er) = halves(region(&r.after, buf, BUF as usize));
        assert_words_eq(&format!("{what}: left"), i, &el, &l);
        assert_words_eq(&format!("{what}: right"), i, &er, &rr);
        assert_pitch_mod_eq(
            what,
            i,
            region(&r.after, PITCH_MOD, PITCH_MOD_LEN),
            Some(region(&r.after, delay_at, PITCH_MOD_DELAY_LEN)),
            &p,
            before,
        );
    }
    16 * blocks
}

fn pitch_mod_state(m: &Machine) -> PitchMod {
    decode_pitch_mod(
        &m.read_bytes(PITCH_MOD, PITCH_MOD_LEN),
        &[0; PITCH_MOD_DELAY_LEN],
    )
}

/// Mod depth (CC 19) at 0, 64, 127 and Mod freq (CC 14) at 0, 64, 127, through MIDI. For each:
/// the blocks right after the depth is applied (mix fading), then, with the slow fades moved
/// near their ends by writing the struct, the depth winding up to its target (or down to 0 and
/// the mix out) and running modulated.
#[test]
fn pitch_mod_matches_firmware_over_the_knob_grid() {
    let mut m = mosaic_a();
    assert_eq!(m.read_u8(STARTUP_FLAG), 0, "start-up flag cleared");
    let mut seed = 0x0B1E_C7ED_u64;
    let mut calls = 0;
    for dcc in [0u8, 64, 127] {
        for fcc in [0u8, 64, 127] {
            let what = format!("depth CC {dcc}, freq CC {fcc}");
            midi::cc(&mut m, CC_MOD_DEPTH, dcc).unwrap();
            midi::cc(&mut m, CC_MOD_FREQ, fcc).unwrap();
            let depth = dcc as f32 / 127.0;
            // The control tick applies the depth after 10 counted ticks.
            let mut waited = 0;
            while m.read_u32(DEPTH_APPLIED) != depth.to_bits() {
                assert!(waited < 400, "{what}: depth not applied");
                audio::process_block(&mut m, &noise_block(&mut seed)).unwrap();
                waited += 1;
            }
            let p = pitch_mod_state(&m);
            assert_eq!(p.depth.to_bits(), depth.to_bits(), "{what}: depth applied");
            let mut want = PitchMod::new();
            want.set_rate(fcc as f32 / 127.0);
            assert_eq!(
                (p.rate_hz.to_bits(), p.rate),
                (want.rate_hz.to_bits(), want.rate),
                "{what}: rate applied"
            );
            calls += check(&mut m, &format!("{what}, applying"), 3, &mut seed, false);
            let p = pitch_mod_state(&m);
            if p.depth_target > 0x100 {
                // Mix almost in; the depth 24 short of its target.
                m.write_u32(PITCH_MOD + 0x64, (i32::MAX - 3 * 0x53E2) as u32);
                m.write_u32(PITCH_MOD + 0x58, (p.depth_target - 24) as u32);
            } else {
                // Winding down: 20 samples of depth left, then the mix fades out.
                m.write_u32(PITCH_MOD + 0x64, (20 * 0x53E2) as u32);
                m.write_u32(PITCH_MOD + 0x58, 20);
            }
            calls += check(&mut m, &format!("{what}, settling"), 6, &mut seed, false);
            calls += check(&mut m, &format!("{what}, full scale"), 2, &mut seed, true);
            let p = pitch_mod_state(&m);
            if p.depth_target > 0x100 {
                assert_eq!(
                    (p.mix, p.depth_now),
                    (i32::MAX, p.depth_target),
                    "{what}: settled"
                );
            } else {
                assert_eq!((p.mix, p.depth_now), (0, 0), "{what}: wound down");
            }
        }
    }
    assert!(calls >= 64, "{calls} calls");
}

/// Depths beyond the knob range (target and depth set to 0x5000 and 0x6000 in the struct): the
/// read point reaches 0 and below, which takes the uninterpolated branch and wraps the read index
/// the other way; plus a stopped LFO at its most negative sine.
#[test]
fn pitch_mod_matches_firmware_beyond_the_knob_range() {
    let mut m = mosaic_a();
    let mut seed = 0xDEE9_u64;
    for depth in [0x5000, 0x6000, 0x4000] {
        m.write_u32(PITCH_MOD + 0x34, depth);
        m.write_u32(PITCH_MOD + 0x58, depth);
        m.write_u32(PITCH_MOD + 0x64, i32::MAX as u32);
        // A fast LFO so a few blocks cover a period.
        m.write_u32(PITCH_MOD + 0x38, 0x0100_0000);
        // Keep the control tick from re-applying the knob depth over the struct.
        let applied = m.read_u32(DEPTH_APPLIED);
        m.write_u32(DEPTH_TARGET, applied);
        let what = format!("depth {depth:#x}");
        check(&mut m, &what, 12, &mut seed, false);
        check(&mut m, &format!("{what}, full scale"), 2, &mut seed, true);
    }
    // LFO stopped near phase 3/4 (sine about -1): the read point near CENTER - depth.
    m.write_u32(PITCH_MOD + 0x38, 0);
    m.write_u32(PITCH_MOD + 0xAC, 0x5FFF_FFFF);
    m.write_u32(PITCH_MOD + 0x98, 0x8000_0001);
    check(&mut m, "stopped LFO", 3, &mut seed, false);
}

/// A fixture machine with scratch RAM for the setters' stack.
fn setter_machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The port protocol's setter sweep: all 128 CC values `i / 127` plus 0.25, 0.5 and 0.75, then
/// the edges: the rate knob's band limits, out-of-range values, signed zero, infinities and NaN.
fn sweep() -> Vec<f32> {
    (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .chain([
            0.051_282_05,
            0.051_282_06,
            0.371_794_9,
            0.375,
            0.6,
            0.635_714_3,
            0.032_051_28,
            0.243_589_7,
            -0.0,
            -0.5,
            1.5,
            2.0,
            1e-30,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ])
        .collect()
}

/// Calls FUN_11a07b4a(pitch mod, `mode`, `x`) on the global instance and the matching Rust
/// setter on its decoded copy, then compares the whole struct.
fn check_setter(m: &mut Machine, mode: u32, x: f32) {
    let before = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
    let mut p = decode_pitch_mod(&before, &[0; PITCH_MOD_DELAY_LEN]);
    m.call(SETTER, &[PITCH_MOD, mode, x.to_bits()], SETTER_BUDGET)
        .unwrap();
    match mode {
        0 => p.set_depth(x),
        1 => p.set_rate_linear(x),
        2 => p.set_rate(x),
        _ => unreachable!(),
    }
    let after = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
    assert_pitch_mod_eq(
        &format!("mode {mode}, x {x:?}"),
        0,
        &after,
        None,
        &p,
        &before,
    );
}

#[test]
fn depth_setter_matches_firmware() {
    let mut m = setter_machine();
    for x in sweep() {
        check_setter(&mut m, 0, x);
        // The rate tail too, with a rate in place.
        check_setter(&mut m, 2, 0.8);
        check_setter(&mut m, 0, x);
    }
}

#[test]
fn rate_setters_match_firmware() {
    let mut m = setter_machine();
    for depth in [0.0f32, 0.6, 1.0] {
        check_setter(&mut m, 0, depth);
        for x in sweep() {
            check_setter(&mut m, 1, x);
            check_setter(&mut m, 2, x);
        }
    }
}

/// FUN_11a0853a: the LFO level from the struct's sine.
#[test]
fn lfo_level_matches_firmware() {
    let mut m = setter_machine();
    for s in [0, 1, -1, 0x1234_5678, i32::MAX, i32::MIN, -0x4000_0001] {
        m.write_u32(PITCH_MOD + 0x98, s as u32);
        let before = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
        let mut p = decode_pitch_mod(&before, &[0; PITCH_MOD_DELAY_LEN]);
        let fw = m.call(LFO_LEVEL, &[PITCH_MOD], SETTER_BUDGET).unwrap();
        assert_eq!(fw, p.lfo_level().to_bits(), "sine {s:#x}: returned level");
        let after = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
        assert_pitch_mod_eq(&format!("sine {s:#x}"), 0, &after, None, &p, &before);
    }
}

/// FUN_11a07dfc on a zeroed struct gives `PitchMod::new()`; the depth step's counter and applied
/// depth start at 0 in the firmware image.
#[test]
fn new_matches_constructor() {
    let mut m = setter_machine();
    let obj = SCRATCH;
    let zero = vec![0u8; PITCH_MOD_LEN];
    m.write_bytes(obj, &zero);
    m.call(CONSTRUCT, &[obj], SETTER_BUDGET).unwrap();
    let fw = m.read_bytes(obj, PITCH_MOD_LEN);
    assert_pitch_mod_eq("constructor", 0, &fw, None, &PitchMod::new(), &zero);
    let image = Machine::load_elf(&mc_diff::elf()).unwrap();
    let c = DepthControl::new();
    assert_eq!(image.read_u32(DEPTH_TICKS) as i32, c.ticks);
    assert_eq!(image.read_u32(DEPTH_APPLIED), c.applied.to_bits());
}

/// The control tick's depth step (0x080DEF96 up to 0x080DEFE2, which both outcomes reach), run in
/// place with the registers the tick holds there, against `DepthControl::tick`: every sweep target
/// against several applied depths and counter values, with the engine under and at its voice
/// budget.
#[test]
fn depth_control_matches_firmware() {
    let mut m = setter_machine();
    assert_eq!(m.read_u8(STARTUP_FLAG), 0, "start-up flag cleared");
    let frame = SCRATCH + 0x8000;
    m.write_u32(frame + 0x10, AUDIO_OBJ);
    let mut n = 0;
    let mut applied_n = 0;
    for t in sweep() {
        for a in [0.0f32, 0.5, t, 1.0] {
            for ticks in [0i32, 5, 8, 9, 10, 14] {
                for (active, budget) in [(1u32, 11u32), (11, 11), (12, 11)] {
                    m.write_u32(DEPTH_TARGET, t.to_bits());
                    m.write_u32(DEPTH_APPLIED, a.to_bits());
                    m.write_u32(DEPTH_TICKS, ticks as u32);
                    m.write_u32(ACTIVE_VOICES, active);
                    m.write_u32(VOICE_BUDGET, budget);
                    let before = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
                    let mut p = decode_pitch_mod(&before, &[0; PITCH_MOD_DELAY_LEN]);
                    let mut c = DepthControl { applied: a, ticks };
                    let mut target = t;
                    c.tick(&mut target, active < budget, &mut p);

                    m.set_reg(Reg::P(5), APP);
                    m.set_reg(Reg::P(4), ENGINE);
                    m.set_reg(Reg::R(5), 0);
                    m.set_reg(Reg::FP, frame);
                    m.set_reg(Reg::SP, frame - 0x100);
                    m.set_pc(DEPTH_STEP_START);
                    m.run_until(DEPTH_STEP_END, SETTER_BUDGET).unwrap();

                    let what = format!(
                        "target {t:?}, applied {a:?}, ticks {ticks}, voices {active}/{budget}"
                    );
                    assert_eq!(
                        (
                            m.read_u32(DEPTH_TARGET),
                            m.read_u32(DEPTH_APPLIED),
                            m.read_u32(DEPTH_TICKS) as i32
                        ),
                        (target.to_bits(), c.applied.to_bits(), c.ticks),
                        "{what}: (target, applied, ticks)"
                    );
                    let after = m.read_bytes(PITCH_MOD, PITCH_MOD_LEN);
                    assert_pitch_mod_eq(&what, 0, &after, None, &p, &before);
                    applied_n += usize::from(after != before);
                    n += 1;
                }
            }
        }
    }
    assert!(
        n > 5000 && applied_n > 100,
        "{n} steps, {applied_n} applied"
    );
}

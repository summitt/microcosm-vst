//! The resonant low-pass filter (`mc_dsp::chain::lowpass`) against the firmware
//! (re/findings/chain-lowpass.md): the global filter's block process inline in the main process
//! (0x11A0366E-0x11A037DE), its setters FUN_11a078a8 (cutoff), FUN_11a077fe (resonance),
//! FUN_11a06b9c (mode), the constructor FUN_11a07a40 and the control-tick cutoff glide
//! FUN_080db28e.
//!
//! The effect buffer the filter runs on is silent in the MOSAIC A fixture, so the process test
//! writes noise into it each time execution reaches the section, then replays the section in
//! Rust from the decoded before-state: the buffer and the after-state must match bit for bit.
//! The Filter (CC 8) and Resonance (CC 15) knobs are set through MIDI and reach the filter
//! through the firmware's own paths (the knob curve, the glide on the control tick).

use bfin_emu::{midi, Machine, Reg};
use mc_diff::decode::{decode_resonant_filter, RESONANT_FILTER_FIELDS, RESONANT_FILTER_LEN};
use mc_diff::{assert_words_eq, capture_section_with, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::lowpass::{CutoffGlide, ResonantFilter};
use mc_dsp::fixed::Fr32;

const SECTION_START: u32 = 0x11A0_366E;
const SECTION_END: u32 = 0x11A0_37DE;
const SET_CUTOFF: u32 = 0x11A0_78A8;
const SET_RESONANCE: u32 = 0x11A0_77FE;
const SET_MODE: u32 = 0x11A0_6B9C;
const CONSTRUCT: u32 = 0x11A0_7A40;
const GLIDE: u32 = 0x080D_B28E;
const AUDIO_OBJ: u32 = 0x0800_4780;
/// The global filter, audio obj+0x1190.
const FILTER: u32 = AUDIO_OBJ + 0x1190;
/// The effect-buffer pointer the section filters (audio obj+0xFD8).
const BUFFER_PTR: u32 = AUDIO_OBJ + 0xFD8;
const APP: u32 = 0x0800_CDBC;
/// The glide's value (app+0x475C) and the Filter knob's target (app+0x4760).
const GLIDE_VALUE: u32 = APP + 0x475C;
const CUTOFF_TARGET: u32 = APP + 0x4760;
/// The glide's tick counter.
const GLIDE_TICKS: u32 = 0x0801_20A8;
const CC_FILTER: u8 = 8;
const CC_RESONANCE: u8 = 15;
/// One buffer: 16 words of the left channel, then 16 of the right.
const BUF: u32 = 0x80;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const SETTER_BUDGET: u64 = 200_000;

fn halves(b: &[u8]) -> ([Fr32; 16], [Fr32; 16]) {
    let w = read_i32s(b);
    (
        std::array::from_fn(|i| w[i]),
        std::array::from_fn(|i| w[16 + i]),
    )
}

/// Every decoded field as raw bits (floats by their bit patterns, so NaN and -0 compare).
fn bits(f: &ResonantFilter) -> Vec<u64> {
    let mut v = vec![
        f.step as u32 as u64,
        f.step_now as u32 as u64,
        f.q as u32 as u64,
        f.q_copy as u32 as u64,
        f.fb_lo as u32 as u64,
        f.fb_hi as u32 as u64,
        f.fb as u64,
        f.mode as u64,
        f.mode_flag as u64,
        f.bypass as u64,
        f.resonance.to_bits() as u64,
        f.coef as u32 as u64,
        f.coef_set as u32 as u64,
        f.coef_target as u32 as u64,
        f.coef_level.to_bits() as u64,
        f.cutoff.to_bits() as u64,
    ];
    v.extend(f.left.iter().chain(&f.right).map(|&s| s as u32 as u64));
    v
}

/// Asserts that the firmware's struct `fw` decodes to `port`, and that the bytes the decoder
/// does not read are the same in `fw` and `untouched` (from `skip` on).
#[track_caller]
fn assert_filter_eq(what: &str, fw: &[u8], port: &ResonantFilter, untouched: &[u8], skip: usize) {
    let expected = decode_resonant_filter(fw);
    assert_words_eq(&format!("{what}: left"), 0, &expected.left, &port.left);
    assert_words_eq(&format!("{what}: right"), 0, &expected.right, &port.right);
    assert_eq!(
        bits(&expected),
        bits(port),
        "{what}: {expected:?} vs {port:?}"
    );
    for i in skip..RESONANT_FILTER_LEN {
        if !RESONANT_FILTER_FIELDS
            .iter()
            .any(|&(a, b)| (a..b).contains(&i))
        {
            assert_eq!(
                fw[i], untouched[i],
                "{what}: unmodelled byte +{i:#x} changed"
            );
        }
    }
}

/// Captures `blocks` passes through the filter section with noise written into its buffer
/// (`extreme` adds full-scale words), replays each in Rust and checks it; returns the number of
/// passes.
fn check(m: &mut Machine, what: &str, blocks: usize, seed: &mut u64, extreme: bool) -> usize {
    let mut in_seed = *seed ^ 0x5A5A;
    let records = capture_section_with(
        m,
        SECTION_START,
        SECTION_END,
        |m| {
            vec![
                (m.read_u32(BUFFER_PTR), BUF),
                (FILTER, RESONANT_FILTER_LEN as u32),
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
    .expect("capturing the filter section");
    assert_eq!(records.len(), blocks, "{what}: one pass per block");
    for (i, r) in records.iter().enumerate() {
        let buf = r.before[0].0;
        let before = region(&r.before, FILTER, RESONANT_FILTER_LEN);
        let after = region(&r.after, FILTER, RESONANT_FILTER_LEN);
        let mut f = decode_resonant_filter(before);
        let (mut l, mut rr) = halves(region(&r.before, buf, BUF as usize));
        f.process(&mut l, &mut rr);
        let (el, er) = halves(region(&r.after, buf, BUF as usize));
        assert_words_eq(&format!("{what}: out L"), i, &el, &l);
        assert_words_eq(&format!("{what}: out R"), i, &er, &rr);
        assert_filter_eq(&format!("{what}, call {i}"), after, &f, before, 0);
    }
    records.len()
}

fn read_f32(m: &Machine, at: u32) -> f32 {
    f32::from_bits(m.read_u32(at))
}

/// Port protocol capture: the Filter knob at CC 0, 32, 64, 96, 127 by the Resonance at 0, 64,
/// 127. For each: two blocks right after the CCs (the glide just started), then the glide
/// settled on the knob's target (app+0x475C = app+0x4760; the next control ticks hand it to the
/// filter) and six more blocks.
#[test]
fn filter_matches_firmware_over_the_knob_grid() {
    let mut m = mosaic_a();
    let mut seed = 0x010E_F117_u64;
    let mut calls = 0;
    for fcc in [0u8, 32, 64, 96, 127] {
        for rcc in [0u8, 64, 127] {
            let what = format!("Filter CC {fcc}, Resonance CC {rcc}");
            midi::cc(&mut m, CC_FILTER, fcc).unwrap();
            midi::cc(&mut m, CC_RESONANCE, rcc).unwrap();
            let target = read_f32(&m, CUTOFF_TARGET);
            assert_eq!(
                target.to_bits(),
                mc_dsp::control::knobs::filter_cutoff(fcc as f32 / 127.0).to_bits(),
                "{what}: knob target"
            );
            calls += check(&mut m, &format!("{what}, gliding"), 2, &mut seed, false);
            m.write_u32(GLIDE_VALUE, target.to_bits());
            calls += check(&mut m, &format!("{what}, settled"), 6, &mut seed, false);
            let f = decode_resonant_filter(&m.read_bytes(FILTER, RESONANT_FILTER_LEN));
            assert_eq!(
                f.cutoff.to_bits(),
                target.to_bits(),
                "{what}: cutoff applied"
            );
            assert_eq!(
                f.resonance.to_bits(),
                mc_dsp::control::knobs::resonance(rcc as f32 / 127.0).to_bits(),
                "{what}: resonance applied"
            );
        }
    }
    assert!(calls >= 64, "{calls} calls");
}

/// Full-scale input at the most resonant settings (feedback above unity in both words), and a
/// bypassed pass.
#[test]
fn filter_matches_firmware_at_full_scale_and_bypassed() {
    let mut m = setter_machine();
    let mut seed = 0xF011_5CA1_u64;
    for (c, r) in [(1.0f32, 0.9f32), (0.74, 0.9), (0.2, 0.9), (1.0, 0.0)] {
        m.call(SET_CUTOFF, &[FILTER, c.to_bits()], SETTER_BUDGET)
            .unwrap();
        m.call(SET_RESONANCE, &[FILTER, r.to_bits()], SETTER_BUDGET)
            .unwrap();
        // Keep the control tick from moving the cutoff back to the knob.
        m.write_u32(GLIDE_VALUE, c.to_bits());
        m.write_u32(CUTOFF_TARGET, c.to_bits());
        check(
            &mut m,
            &format!("cutoff {c}, resonance {r}"),
            4,
            &mut seed,
            true,
        );
        check(
            &mut m,
            &format!("cutoff {c}, resonance {r}, noise"),
            4,
            &mut seed,
            false,
        );
    }
    m.write_bytes(FILTER + 0x9D, &[1]);
    m.call(SET_CUTOFF, &[FILTER, 0.3f32.to_bits()], SETTER_BUDGET)
        .unwrap();
    check(&mut m, "bypassed", 2, &mut seed, false);
}

/// A fixture machine with scratch RAM for the setters' stack.
fn setter_machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The port protocol's setter sweep: all 128 CC values `i / 127` plus 0.25, 0.5 and 0.75.
fn sweep() -> Vec<f32> {
    (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .collect()
}

/// Calls a firmware setter on the global filter and the Rust setter on its decoded copy, then
/// compares the whole struct (all but the clock word +0x00, which only the cutoff setter writes).
fn check_setter(
    m: &mut Machine,
    name: &str,
    func: u32,
    arg: u32,
    rust: impl Fn(&mut ResonantFilter),
) {
    let before = m.read_bytes(FILTER, RESONANT_FILTER_LEN);
    let mut f = decode_resonant_filter(&before);
    m.call(func, &[FILTER, arg], SETTER_BUDGET).unwrap();
    rust(&mut f);
    let after = m.read_bytes(FILTER, RESONANT_FILTER_LEN);
    assert_filter_eq(&format!("{name}({arg:#x})"), &after, &f, &before, 4);
}

#[test]
fn cutoff_setter_matches_firmware() {
    let mut m = setter_machine();
    let mut values = sweep();
    values.extend([1.0, 1.0, 0.0, -0.0, 1.5, -0.5, f32::NAN, f32::NAN, 0.37]);
    // Ramp values the step is measured from: settled, mid-ramp, extremes.
    let coefs = [
        None,
        Some(0x1234_5678),
        Some(i32::MIN),
        Some(i32::MAX),
        Some(-5),
    ];
    for (i, &c) in values.iter().enumerate() {
        if let Some(k) = coefs[i % coefs.len()] {
            m.write_u32(FILTER + 0xB4, k as u32);
        }
        check_setter(&mut m, "set_cutoff", SET_CUTOFF, c.to_bits(), |f| {
            f.set_cutoff(c)
        });
    }
}

#[test]
fn resonance_setter_matches_firmware() {
    let mut m = setter_machine();
    let mut values = sweep();
    values.extend([0.9, 0.0, -0.0, -0.3, 1.0, 1.5, 3.0, f32::NAN]);
    for c in [0.0f32, 0.5, 0.74, 0.97, 1.0] {
        m.call(SET_CUTOFF, &[FILTER, c.to_bits()], SETTER_BUDGET)
            .unwrap();
        for &r in &values {
            m.write_bytes(FILTER + 0x54, &[1]);
            check_setter(
                &mut m,
                &format!("cutoff {c}: set_resonance"),
                SET_RESONANCE,
                r.to_bits(),
                |f| f.set_resonance(r),
            );
        }
        // The cutoff setter recomputes the feedback from the stored resonance.
        for &k in &sweep() {
            check_setter(
                &mut m,
                "set_cutoff at resonance",
                SET_CUTOFF,
                k.to_bits(),
                |f| f.set_cutoff(k),
            );
        }
    }
}

#[test]
fn mode_setter_matches_firmware() {
    let mut m = setter_machine();
    for mode in [0u8, 1, 2, 3, 0, 255] {
        m.write_bytes(FILTER + 0x54, &[1]);
        check_setter(&mut m, "set_mode", SET_MODE, mode.into(), |f| {
            f.set_mode(mode)
        });
    }
}

/// FUN_11a07a40 on a zeroed struct gives `ResonantFilter::new()`; the glide counter starts at 0
/// in the firmware image.
#[test]
fn new_matches_constructor() {
    let mut m = setter_machine();
    let obj = SCRATCH;
    let zero = vec![0u8; RESONANT_FILTER_LEN];
    m.write_bytes(obj, &zero);
    m.call(CONSTRUCT, &[obj], SETTER_BUDGET).unwrap();
    let fw = m.read_bytes(obj, RESONANT_FILTER_LEN);
    assert_eq!(
        bits(&decode_resonant_filter(&fw)),
        bits(&ResonantFilter::new())
    );
    let image = Machine::load_elf(&mc_diff::elf()).unwrap();
    assert_eq!(image.read_u32(GLIDE_TICKS), CutoffGlide::new().ticks);
}

/// The control-tick glide FUN_080db28e(app) against `CutoffGlide::tick`: every sweep target from
/// several starting values (below, above, equal, within a step) and both counter phases.
#[test]
fn cutoff_glide_matches_firmware() {
    let mut m = setter_machine();
    let mut n = 0;
    for &t in &sweep() {
        for v in [0.0f32, 0.3, t, 1.2, t + 1e-6, t - 1e-6, t * 0.999, f32::NAN] {
            for ticks in [0u32, 1] {
                m.write_u32(GLIDE_VALUE, v.to_bits());
                m.write_u32(CUTOFF_TARGET, t.to_bits());
                m.write_u32(GLIDE_TICKS, ticks);
                let before = m.read_bytes(FILTER, RESONANT_FILTER_LEN);
                let mut f = decode_resonant_filter(&before);
                let mut g = CutoffGlide { value: v, ticks };
                m.call(GLIDE, &[APP], SETTER_BUDGET).unwrap();
                g.tick(t, &mut f);
                let what = format!("glide v {v} t {t} ticks {ticks}");
                assert_eq!(
                    (m.read_u32(GLIDE_VALUE), m.read_u32(GLIDE_TICKS)),
                    (g.value.to_bits(), g.ticks),
                    "{what}: (value, ticks)"
                );
                let after = m.read_bytes(FILTER, RESONANT_FILTER_LEN);
                assert_filter_eq(&what, &after, &f, &before, 4);
                n += 1;
            }
        }
    }
    assert!(n > 2000);
}

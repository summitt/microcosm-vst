//! The envelope follower (`mc_dsp::chain::envelope`) against the firmware's inline envelope
//! stage of the main process FUN_11a02f48 (re/findings/chain-filters.md §3): from 0x11A03280
//! (the return of the input band filter, where both of its call sites join) to 0x11A033B2 (after
//! the onset level is stored at obj+0x758). Plus the detector setters FUN_080c0be8 (attack) and
//! FUN_080c0c28 (release) by direct calls.
//!
//! Each captured pass is replayed in Rust from the decoded before-state and the band filter's
//! output (obj+0xA4C L, obj+0xA8C R); the returned level, the buffers and the after-state must
//! match bit for bit.

use bfin_emu::{Machine, Reg};
use mc_diff::decode::{decode_detector, decode_envelope_follower, DETECTOR_LEN};
use mc_diff::{assert_words_eq, capture_section, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::envelope::{Detector, EnvelopeFollower};
use mc_dsp::fixed::Fr32;

const AUDIO_OBJ: u32 = 0x0800_4780;
/// Audio-object bytes the stage reads and writes (up to the end of the envelope buffer).
const AUDIO_OBJ_LEN: u32 = 0xB8C;
/// The band filter's output, the stage's input.
const IN_L: u32 = AUDIO_OBJ + 0xA4C;
const IN_R: u32 = AUDIO_OBJ + 0xA8C;
const SECTION_START: u32 = 0x11A0_3280;
const SECTION_END: u32 = 0x11A0_33B2;
const SET_ATTACK: u32 = 0x080C_0BE8;
const SET_RELEASE: u32 = 0x080C_0C28;
const STAGE1: u32 = AUDIO_OBJ + 0x6F8;
const STAGE2: u32 = AUDIO_OBJ + 0x728;
/// The input band filter's bypass byte (obj+0x164C + 0x28).
const INPUT_FILTER_BYPASS: u32 = AUDIO_OBJ + 0x164C + 0x28;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const SETTER_BUDGET: u64 = 50_000;

fn words16(b: &[u8]) -> [Fr32; 16] {
    let w = read_i32s(b);
    std::array::from_fn(|i| w[i])
}

fn check(m: &mut Machine, what: &str, blocks: usize, input: impl FnMut() -> [[i32; 2]; 16]) {
    let records = capture_section(
        m,
        SECTION_START,
        SECTION_END,
        |_| vec![(AUDIO_OBJ, AUDIO_OBJ_LEN)],
        blocks,
        input,
        blocks,
    )
    .expect("capturing the envelope stage");
    assert_eq!(records.len(), blocks, "{what}: one pass per block");
    for (i, r) in records.iter().enumerate() {
        let before = region(&r.before, AUDIO_OBJ, AUDIO_OBJ_LEN as usize);
        let after = region(&r.after, AUDIO_OBJ, AUDIO_OBJ_LEN as usize);
        let l = words16(region(&r.before, IN_L, 64));
        let rr = words16(region(&r.before, IN_R, 64));
        let mut e = decode_envelope_follower(before);
        let level = e.process(&l, &rr);

        let expected = decode_envelope_follower(after);
        assert_words_eq(
            &format!("{what}: |L| (obj+0xACC)"),
            i,
            &expected.abs_l,
            &e.abs_l,
        );
        assert_words_eq(
            &format!("{what}: |R| (obj+0xB0C)"),
            i,
            &expected.abs_r,
            &e.abs_r,
        );
        assert_words_eq(
            &format!("{what}: envelope (obj+0xB4C)"),
            i,
            &expected.envelope,
            &e.envelope,
        );
        assert_words_eq(
            &format!("{what}: level, stage 1 out (obj+0x758, +0x75C)"),
            i,
            &[expected.level, expected.stage1_out],
            &[level, e.stage1_out],
        );
        assert_eq!(expected, e, "{what}, call {i}: after-state");
        // The rest of both detectors (float fields) is not written.
        for d in [0x6F8usize, 0x728] {
            for off in [0x00, 0x14, 0x2C] {
                assert_eq!(
                    before[d + off..d + off + 4],
                    after[d + off..d + off + 4],
                    "{what}, call {i}: detector +{d:#x} field +{off:#x} changed"
                );
            }
        }
    }
}

/// Port protocol capture: 64 blocks of noise on MOSAIC A.
#[test]
fn envelope_stage_matches_firmware() {
    let mut m = mosaic_a();
    let fw = decode_envelope_follower(&m.read_bytes(AUDIO_OBJ, AUDIO_OBJ_LEN as usize));
    let new = EnvelopeFollower::new();
    for (name, f, n) in [
        ("stage 1", &fw.stage1, &new.stage1),
        ("stage 2", &fw.stage2, &new.stage2),
    ] {
        let settings = |d: &Detector| {
            (
                d.attack.to_bits(),
                d.release.to_bits(),
                d.attack_gain.to_bits(),
                d.release_gain.to_bits(),
                d.attack_coef,
                d.release_coef,
            )
        };
        assert_eq!(settings(f), settings(n), "{name}: power-on settings");
    }
    let mut seed = 0xE4E1_0FE5_u64;
    check(&mut m, "mosaic-a noise", 64, || noise_block(&mut seed));
}

/// Bursts and 128-sample silences (onsets and full releases) at high level, the input filter bypassed so the
/// stage sees near-full-scale samples; and other attack/release times, set by the firmware's
/// setters.
#[test]
fn envelope_stage_matches_firmware_on_bursts_and_other_times() {
    let mut m = setter_machine();
    m.write_bytes(INPUT_FILTER_BYPASS, &[1]);
    let mut seed = 0xB0_u64;
    let mut b = 0;
    let mut bursts = move || {
        b += 1;
        let mut x = noise_block(&mut seed);
        if b % 12 >= 4 {
            // Long enough for the envelope to decay to exactly zero (input == envelope).
            x = [[0; 2]; 16];
        } else if b % 12 == 1 {
            for s in x.iter_mut().flatten() {
                *s = s.wrapping_mul(2) & !0xFF;
            }
        }
        x
    };
    check(&mut m, "bursts", 48, &mut bursts);
    for (stage, at, rel) in [(STAGE1, 30.0f32, 5000.0f32), (STAGE2, 1.0, 200.0)] {
        m.call(SET_ATTACK, &[stage, at.to_bits()], SETTER_BUDGET)
            .unwrap();
        m.call(SET_RELEASE, &[stage, rel.to_bits()], SETTER_BUDGET)
            .unwrap();
    }
    check(&mut m, "bursts, slow times", 48, &mut bursts);
}

fn setter_machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The port protocol's sweep (128 CC values and 0.25 / 0.5 / 0.75) plus the times the firmware
/// passes (0, 0.48, 0.7, 2.36, 5, 20, 30, 100, 200, 250, 360, 25 000, 250 000, 1 000 000) and
/// negative, infinite and NaN times.
fn times() -> Vec<f32> {
    (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .chain([
            0.48,
            0.7,
            2.36,
            5.0,
            20.0,
            30.0,
            100.0,
            200.0,
            250.0,
            360.0,
            25_000.0,
            250_000.0,
            1e6,
            -1.0,
            -0.0,
            f32::INFINITY,
            f32::NAN,
        ])
        .collect()
}

fn check_setter(name: &str, func: u32, rust: impl Fn(&mut Detector, f32)) {
    let mut m = setter_machine();
    for stage in [STAGE1, STAGE2] {
        for t in times() {
            let mut d = decode_detector(&m.read_bytes(stage, DETECTOR_LEN));
            m.call(func, &[stage, t.to_bits()], SETTER_BUDGET).unwrap();
            rust(&mut d, t);
            let fw = decode_detector(&m.read_bytes(stage, DETECTOR_LEN));
            assert_eq!(
                (
                    fw.attack_gain.to_bits(),
                    fw.release_gain.to_bits(),
                    fw.attack_coef,
                    fw.release_coef
                ),
                (
                    d.attack_gain.to_bits(),
                    d.release_gain.to_bits(),
                    d.attack_coef,
                    d.release_coef
                ),
                "{name}({t:?}) at {stage:#010x}: gains and coefficients"
            );
            assert_eq!(
                (fw.attack.to_bits(), fw.release.to_bits()),
                (d.attack.to_bits(), d.release.to_bits()),
                "{name}({t:?}) at {stage:#010x}: times"
            );
            assert_eq!(
                (fw.state, fw.out, fw.rising),
                (d.state, d.out, d.rising),
                "{name}({t:?}) at {stage:#010x}: other fields"
            );
        }
    }
}

#[test]
fn set_attack_matches_firmware() {
    check_setter("set_attack", SET_ATTACK, Detector::set_attack);
}

#[test]
fn set_release_matches_firmware() {
    check_setter("set_release", SET_RELEASE, Detector::set_release);
}

//! The input stage (`mc_dsp::chain::input`) against the firmware's inline input section of the
//! main process FUN_11a02f48 (re/findings/chain-input.md): from 0x11A0302C (after the call to
//! FUN_11a027f0, before the ring slot is read) to 0x11A030D8 (after the input-mode branch, where
//! the two channel buffers obj+0x9CC / obj+0xA0C are handed on to obj+0xF54 / obj+0xF94).
//!
//! Each captured pass is replayed in Rust from the captured ring slot and the decoded state, and
//! the channel buffers and the after-state must match bit for bit.

use bfin_emu::{Machine, Reg};
use mc_diff::decode::decode_input_stage;
use mc_diff::{assert_words_eq, capture_section, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::input::{InputStage, INPUT_MODE_MONO, TAPS};
use mc_dsp::fixed::Fr32;

/// The audio object FUN_11a02f48 runs on.
const AUDIO_OBJ: u32 = 0x0800_4780;
/// Audio-object bytes the decoder and the comparison need (up to the end of obj+0xA0C's 16 words).
const AUDIO_OBJ_LEN: u32 = 0xA4C;
const INPUT_MODE: u32 = AUDIO_OBJ + 0x50;
/// Channel buffer of the second codec word (out_l) and of the first (out_r).
const CH_L: u32 = AUDIO_OBJ + 0x9CC;
const CH_R: u32 = AUDIO_OBJ + 0xA0C;
/// The two `fir_fr32` states (second-word channel, then first-word channel) and the shared taps.
const FIR_STATES: u32 = 0x1190_2DC8;
const FIR_STATES_LEN: u32 = 0x140;
const FIR_TAPS: u32 = 0x1190_2F08;
/// The input ring (16 slots of 16 frames) and the byte index of the slot the callback reads.
const RING: u32 = 0x1180_0590;
const RING_INDEX: u32 = 0x1190_2B80;
const SLOT_BYTES: u32 = 0x80;
/// The input section.
const SECTION_START: u32 = 0x11A0_302C;
const SECTION_END: u32 = 0x11A0_30D8;

fn regions(m: &Machine) -> Vec<(u32, u32)> {
    let idx = u32::from(m.read_u8(RING_INDEX) % 16);
    vec![
        (RING + idx * SLOT_BYTES, SLOT_BYTES),
        (AUDIO_OBJ, AUDIO_OBJ_LEN),
        (FIR_STATES, FIR_STATES_LEN + 4 * TAPS.len() as u32),
    ]
}

/// Captures `blocks` passes through the input section and replays each one in Rust.
fn check(m: &mut Machine, what: &str, blocks: usize, input: impl FnMut() -> [[i32; 2]; 16]) {
    let records = capture_section(
        m,
        SECTION_START,
        SECTION_END,
        regions,
        blocks,
        input,
        blocks,
    )
    .expect("capturing the input section");
    assert_eq!(records.len(), blocks, "{what}: one pass per block");
    for (i, r) in records.iter().enumerate() {
        let taps = read_i32s(region(&r.before, FIR_TAPS, 4 * TAPS.len()));
        assert_words_eq(&format!("{what}: FIR taps"), i, &taps, &TAPS);

        // The slot the firmware reads is the first region (named by the ring index at the start).
        let (_, slot) = &r.before[0];
        let flat = read_i32s(slot);
        let mut words = [[0; 2]; 16];
        for (w, pair) in words.iter_mut().zip(flat.chunks(2)) {
            *w = [pair[0], pair[1]];
        }

        let before = |addr, len| region(&r.before, addr, len);
        let after = |addr, len| region(&r.after, addr, len);
        let mut stage = decode_input_stage(
            before(FIR_STATES, FIR_STATES_LEN as usize),
            before(AUDIO_OBJ, AUDIO_OBJ_LEN as usize),
        );
        let (mut l, mut rr): ([Fr32; 16], [Fr32; 16]) = ([0; 16], [0; 16]);
        stage.process(&words, &mut l, &mut rr);

        assert_words_eq(
            &format!("{what}: out_l (obj+0x9CC)"),
            i,
            &read_i32s(after(CH_L, 64)),
            &l,
        );
        assert_words_eq(
            &format!("{what}: out_r (obj+0xA0C)"),
            i,
            &read_i32s(after(CH_R, 64)),
            &rr,
        );
        let expected = decode_input_stage(
            after(FIR_STATES, FIR_STATES_LEN as usize),
            after(AUDIO_OBJ, AUDIO_OBJ_LEN as usize),
        );
        assert_words_eq(
            &format!("{what}: delay L"),
            i,
            &expected.fir_l.delay,
            &stage.fir_l.delay,
        );
        assert_words_eq(
            &format!("{what}: delay R"),
            i,
            &expected.fir_r.delay,
            &stage.fir_r.delay,
        );
        assert_eq!(expected, stage, "{what}, call {i}: after-state");
    }
}

/// Port protocol capture: 64 blocks of noise in the fixture's own (power-on) input mode.
#[test]
fn input_section_matches_firmware() {
    let mut m = mosaic_a();
    let fw = decode_input_stage(
        &m.read_bytes(FIR_STATES, FIR_STATES_LEN as usize),
        &m.read_bytes(AUDIO_OBJ, AUDIO_OBJ_LEN as usize),
    );
    let new = InputStage::new();
    assert_eq!(fw.mode, INPUT_MODE_MONO, "fixture input mode");
    assert_eq!(
        (fw.mode, fw.clamp),
        (new.mode, new.clamp),
        "power-on mode and clamp"
    );
    let mut seed = 0x0123_4567_89AB_CDEF;
    check(&mut m, "mosaic-a noise", 64, || noise_block(&mut seed));
}

/// Inputs beyond the clamp (±obj+0xD0 = 0.966 FS): full-scale random words with the extremes.
#[test]
fn input_section_clamps_like_firmware() {
    let mut m = mosaic_a();
    let mut seed = 0xC1A3_9000_u64;
    let mut n = 0;
    check(&mut m, "full scale", 16, || {
        let mut b = noise_block(&mut seed);
        for s in b.iter_mut().flatten() {
            n += 1;
            *s = match n % 7 {
                0 => i32::MIN,
                1 => 0x7FFF_FF00,
                _ => s.wrapping_mul(2) & !0xFF,
            };
        }
        b
    });
}

/// The other input modes (set in obj+0x50 the way FUN_11a019be does): 3 zeroes the first-word
/// channel; 1, 4 and 5 (4 and 5 are written by FUN_080d95ca) leave both channels as they are.
#[test]
fn input_section_matches_firmware_in_every_mode() {
    let mut m = mosaic_a();
    for mode in [3, 4, 5, 1, 0] {
        m.write_u32(INPUT_MODE, mode);
        let mut seed = 0xBEEF_0000 + u64::from(mode);
        check(&mut m, &format!("mode {mode}"), 8, || {
            noise_block(&mut seed)
        });
    }
}

/// The firmware's input negation `R0 = -R0` (0x11A03068) at the one value where wrapping and
/// saturating negation differ, against `InputStage`'s negation.
#[test]
fn negation_matches_emulator_at_most_negative_word() {
    let mut m = mosaic_a();
    assert_eq!(m.disasm(0x11A0_3068).unwrap().0, "R0 = -R0");
    for v in [i32::MIN, i32::MIN + 1, -1, 0, 1, 0x7B_876B, i32::MAX] {
        m.set_reg(Reg::R(0), v as u32);
        m.set_pc(0x11A0_3068);
        m.step().unwrap();
        let fw = m.reg(Reg::R(0)) as i32;
        assert_eq!(fw, mc_dsp::chain::input::negate(v), "-({v:#x})");
    }
}

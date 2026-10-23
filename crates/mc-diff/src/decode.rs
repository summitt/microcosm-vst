//! Decoders from captured firmware memory (`CallRecord::before` / `after` regions) to the mc-dsp
//! structs of each port: one `pub fn decode_<type>(bytes: &[u8]) -> <Type>` per ported state
//! struct, added by the port that introduces the struct and reused by later tasks.

use mc_dsp::chain::band_filter::BandFilter;
use mc_dsp::chain::envelope::{Detector, EnvelopeFollower};
use mc_dsp::chain::gains::{Gains, Ramp, Smoother, STEP_FAST, STEP_SLOW};
use mc_dsp::chain::input::{FirState, InputStage, FIR_LEN};

/// Address of the first `fir_fr32` state of the input stage (the second codec word's channel);
/// the first word's state follows at +0xA0. Each is `{h, d, p, k, l}` (5 words) followed by its
/// 35-word delay line, so `d = state + 0x14`.
const INPUT_FIR_STATES: u32 = 0x1190_2DC8;
const INPUT_FIR_STATE_LEN: usize = 0xA0;
/// The input FIR's taps, shared by both states.
const INPUT_FIR_TAPS: u32 = 0x1190_2F08;

/// The input stage (re/findings/chain-input.md) from `fir_states`, the 0x140 bytes at 0x11902DC8
/// (both `fir_fr32` states), and `audio_obj`, the audio object's bytes from 0x08004780 (at least
/// up to obj+0xD4: the input mode at +0x50 and the clamp at +0xD0). Panics if a state does not
/// have the layout the constructor FUN_11a03d6a gives it (taps 0x11902F08, its own delay line,
/// 35 taps, `p` inside the line).
pub fn decode_input_stage(fir_states: &[u8], audio_obj: &[u8]) -> InputStage {
    let word = |b: &[u8], off: usize| i32::from_le_bytes(b[off..off + 4].try_into().unwrap());
    let fir = |i: usize| {
        let at = INPUT_FIR_STATES + (i * INPUT_FIR_STATE_LEN) as u32;
        let s = &fir_states[i * INPUT_FIR_STATE_LEN..(i + 1) * INPUT_FIR_STATE_LEN];
        let (h, d, p, k) = (
            word(s, 0) as u32,
            word(s, 4) as u32,
            word(s, 8) as u32,
            word(s, 12),
        );
        assert_eq!(h, INPUT_FIR_TAPS, "input FIR {i}: taps pointer");
        assert_eq!(d, at + 0x14, "input FIR {i}: delay-line pointer");
        assert_eq!(k, FIR_LEN as i32, "input FIR {i}: tap count");
        let pos = p.wrapping_sub(d) / 4;
        assert!(
            p >= d && (p - d) % 4 == 0 && (pos as usize) < FIR_LEN,
            "input FIR {i}: position pointer {p:#010x} outside the delay line"
        );
        let mut delay = [0; FIR_LEN];
        for (j, v) in delay.iter_mut().enumerate() {
            *v = word(s, 0x14 + 4 * j);
        }
        FirState {
            delay,
            pos: pos as usize,
        }
    };
    InputStage {
        mode: word(audio_obj, 0x50),
        clamp: word(audio_obj, 0xD0),
        fir_l: fir(0),
        fir_r: fir(1),
    }
}

fn word(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn float(b: &[u8], off: usize) -> f32 {
    f32::from_bits(word(b, off) as u32)
}

fn words16(b: &[u8], off: usize) -> [i32; 16] {
    std::array::from_fn(|i| word(b, off + 4 * i))
}

/// Size of the band filter struct (re/findings/chain-filters.md §1).
pub const BAND_FILTER_LEN: usize = 0x3C;

/// A band filter (FUN_11A06D34's state, re/findings/chain-filters.md §1) from its 0x3C bytes.
pub fn decode_band_filter(bytes: &[u8]) -> BandFilter {
    BandFilter {
        state: std::array::from_fn(|i| word(bytes, 4 * i)),
        highpass_coef: word(bytes, 0x20),
        lowpass_coef: word(bytes, 0x24),
        bypass: bytes[0x28] != 0,
        lowpass: float(bytes, 0x34),
        highpass: float(bytes, 0x38),
    }
}

/// Size of the detector struct (re/findings/chain-filters.md §3).
pub const DETECTOR_LEN: usize = 0x30;

/// A detector (the type of the envelope stages and of 0x0800D078, re/findings/chain-filters.md
/// §3) from its 0x30 bytes. The fields only the float detector routines use (+0x00, +0x14,
/// +0x2C) are not decoded.
pub fn decode_detector(bytes: &[u8]) -> Detector {
    Detector {
        attack_gain: float(bytes, 0x04),
        release_gain: float(bytes, 0x08),
        attack: float(bytes, 0x0C),
        release: float(bytes, 0x10),
        state: word(bytes, 0x18),
        attack_coef: word(bytes, 0x1C),
        release_coef: word(bytes, 0x20),
        out: word(bytes, 0x24),
        rising: bytes[0x28] != 0,
    }
}

/// The main process's envelope stage (re/findings/chain-filters.md §3) from `audio_obj`, the
/// audio object's bytes from 0x08004780 up to at least obj+0xB8C: the detectors at +0x6F8 and
/// +0x728, the level at +0x758, the first stage's copy at +0x75C and the buffers at +0xACC
/// (|L|), +0xB0C (|R|) and +0xB4C (envelope).
pub fn decode_envelope_follower(audio_obj: &[u8]) -> EnvelopeFollower {
    EnvelopeFollower {
        stage1: decode_detector(&audio_obj[0x6F8..0x6F8 + DETECTOR_LEN]),
        stage2: decode_detector(&audio_obj[0x728..0x728 + DETECTOR_LEN]),
        abs_l: words16(audio_obj, 0xACC),
        abs_r: words16(audio_obj, 0xB0C),
        envelope: words16(audio_obj, 0xB4C),
        level: word(audio_obj, 0x758),
        stage1_out: word(audio_obj, 0x75C),
    }
}

/// Audio-object bytes [`decode_gains`] needs: up to the end of the Space target obj+0x1CC0.
pub const GAINS_LEN: usize = 0x1CC4;

/// The gain stages (re/findings/chain-gains.md §2) from `audio_obj`, the audio object's bytes
/// from 0x08004780, at least [`GAINS_LEN`] of them. Ramps with a fixed step in FUN_11A027F0 get
/// that step. Panics if a flag byte is not 0 or 1 or the reverb mode is above 3.
pub fn decode_gains(audio_obj: &[u8]) -> Gains {
    let b = audio_obj;
    let flag = |off: usize| match b[off] {
        0 => false,
        1 => true,
        v => panic!("gains: byte obj+{off:#x} is {v}, not a flag"),
    };
    let ramp = |value: usize, target: usize, step: usize| Ramp {
        value: word(b, value),
        target: word(b, target),
        step: word(b, step),
    };
    let fixed = |value: usize, target: usize, step: i32| Ramp {
        value: word(b, value),
        target: word(b, target),
        step,
    };
    let smoother = |value: usize| Smoother {
        value: word(b, value),
        target: word(b, value + 4),
    };
    let reverb_mode = word(b, 0x22C);
    assert!(
        (0..=3).contains(&reverb_mode),
        "gains: reverb mode obj+0x22c is {reverb_mode}"
    );
    Gains {
        wet_scale: float(b, 0x00),
        dry_scale: float(b, 0x04),
        mix: float(b, 0x10),
        wet: ramp(0x18C, 0x190, 0x194),
        dry: ramp(0x1D8, 0x21C, 0x220),
        space: float(b, 0x118C),
        space_reverb: fixed(0x1BF4, 0x1CBC, STEP_SLOW),
        space_dry: fixed(0x1BF8, 0x1CC0, STEP_SLOW),
        reverb_send: fixed(0x14, 0x18, STEP_SLOW),
        reverb_ready: flag(0x228),
        reverb_mode: reverb_mode as u8,
        reverb_size: float(b, 0x9C),
        reverb_size_applied: float(b, 0x98),
        reverb_params: [smoother(0x1600), smoother(0x1608)],
        effect_send: fixed(0xC4, 0xC8, STEP_SLOW),
        fx_out: ramp(0x124, 0x128, 0x12C),
        engine_out: ramp(0x170, 0x174, 0x178),
        engine_in: ramp(0x17C, 0x180, 0x184),
        loop_level: fixed(0x1144, 0x1148, STEP_FAST),
        engaged: flag(0x10F5),
        engaged_out: flag(0x10F4),
        relay_pending: flag(0x10ED),
        bypass_mode: word(b, 0x1100),
        relay_fade_state: word(b, 0x10F8),
        relay_fade: word(b, 0x10FC),
        mute_request: flag(0x90),
        muted: flag(0x91),
        mute: word(b, 0x94),
    }
}

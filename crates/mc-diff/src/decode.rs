//! Decoders from captured firmware memory (`CallRecord::before` / `after` regions) to the mc-dsp
//! structs of each port: one `pub fn decode_<type>(bytes: &[u8]) -> <Type>` per ported state
//! struct, added by the port that introduces the struct and reused by later tasks.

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

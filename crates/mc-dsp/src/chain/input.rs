//! Input stage of the main block process (spec: `re/findings/chain-input.md`): codec words →
//! negated, clamped, 35-tap low-pass FIR (the dry path's 17-sample delay), input mode applied.
//! Plus the plugin-boundary conversions between `f32` audio and 24-bit codec words.
//!
//! Channel naming follows the firmware notes: `L` is the channel of the **second** word of each
//! codec frame (obj+0x9CC, the one the firmware processes first and that input mode 0 keeps), `R`
//! the channel of the **first** word (obj+0xA0C, the one input mode 3 zeroes).

use crate::fixed::Fr32;
use crate::rom::fir_fr32;

/// Dry-path delay in samples: the centre tap of the symmetric 35-tap FIR.
pub const DRY_LATENCY: u32 = 17;

/// Number of FIR taps.
pub const FIR_LEN: usize = 35;

/// Taps 0..=17 of the input FIR (fract32); the filter is symmetric, `h[34 - i] = h[i]`, with its
/// centre at tap 17. An equiripple (Parks–McClellan) low-pass: 0–20 kHz pass band, 22–24 kHz stop
/// band, weights for 1 dB peak-to-peak ripple and 40 dB attenuation (chain-input.md §3).
const HALF_TAPS: [Fr32; 18] = [
    61_648_112,
    -1_584_236,
    -5_472_216,
    16_240_279,
    -28_711_772,
    39_982_680,
    -47_004_956,
    46_442_656,
    -35_814_740,
    13_678_585,
    19_896_190,
    -63_078_644,
    112_506_912,
    -163_511_424,
    210_797_184,
    -249_134_272,
    274_102_624,
    1_864_710_400,
];

/// The 35 FIR taps, `h[0]..h[34]`, expanded from [`HALF_TAPS`].
pub const TAPS: [Fr32; FIR_LEN] = {
    let mut h = [0; FIR_LEN];
    let mut i = 0;
    while i < FIR_LEN {
        h[i] = HALF_TAPS[if i <= 17 { i } else { FIR_LEN - 1 - i }];
        i += 1;
    }
    h
};

/// Input mode (obj+0x50) 0, the power-on value: both channels carry the second word's signal.
pub const INPUT_MODE_MONO: i32 = 0;
/// Input mode 3: the first word's channel (`R`) is silenced. Every other value (1, 4, 5 are
/// written by the firmware) leaves the two channels independent.
pub const INPUT_MODE_R_OFF: i32 = 3;

/// The input clamp at power-on (obj+0xD0): 0.966 of codec full scale (−0.3 dBFS).
pub const INPUT_CLAMP: i32 = 0x007B_876B;

/// Codec full scale: a 24-bit word is `x · 2^23`.
const WORD_SCALE: f64 = 8_388_608.0;

/// One `fir_fr32` state: the 35-word circular delay line of past inputs and the index the next
/// input is written to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirState {
    pub delay: [Fr32; FIR_LEN],
    pub pos: usize,
}

impl FirState {
    /// The power-on state: an all-zero delay line, writing at index 0.
    pub const fn new() -> Self {
        Self {
            delay: [0; FIR_LEN],
            pos: 0,
        }
    }

    fn run(&mut self, buf: &mut [Fr32; 16]) {
        let x = *buf;
        fir_fr32(&x, buf, &TAPS, &mut self.delay, &mut self.pos);
    }
}

impl Default for FirState {
    fn default() -> Self {
        Self::new()
    }
}

/// The input stage's state, as the firmware holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputStage {
    /// Input mode (obj+0x50): [`INPUT_MODE_MONO`], [`INPUT_MODE_R_OFF`] or another value
    /// (independent channels).
    pub mode: i32,
    /// Symmetric clamp applied after negation (obj+0xD0).
    pub clamp: i32,
    /// FIR state of `L`, the second word's channel (0x11902DC8).
    pub fir_l: FirState,
    /// FIR state of `R`, the first word's channel (0x11902E68).
    pub fir_r: FirState,
}

impl InputStage {
    /// The power-on state: mono input mode, the −0.3 dBFS clamp, zeroed FIR delay lines.
    pub const fn new() -> Self {
        Self {
            mode: INPUT_MODE_MONO,
            clamp: INPUT_CLAMP,
            fir_l: FirState::new(),
            fir_r: FirState::new(),
        }
    }

    /// One block: `words[i] = [first, second]` codec words (24-bit, right-justified) of frame
    /// `i` → the after-FIR channels the main process hands on.
    pub fn process(
        &mut self,
        words: &[[i32; 2]; 16],
        out_l: &mut [Fr32; 16],
        out_r: &mut [Fr32; 16],
    ) {
        let (hi, lo) = (self.clamp, self.clamp.wrapping_neg());
        for ((w, l), r) in words.iter().zip(out_l.iter_mut()).zip(out_r.iter_mut()) {
            *r = negate(w[0]).min(hi).max(lo);
            *l = negate(w[1]).min(hi).max(lo);
        }
        self.fir_l.run(out_l);
        self.fir_r.run(out_r);
        match self.mode {
            INPUT_MODE_MONO => *out_r = *out_l,
            INPUT_MODE_R_OFF => out_r.fill(0),
            _ => {}
        }
    }
}

impl Default for InputStage {
    fn default() -> Self {
        Self::new()
    }
}

/// The firmware's input negation (`R0 = -R0`, 0x11A03068).
pub fn negate(x: i32) -> i32 {
    x.wrapping_neg()
}

/// `x` (1.0 = converter full scale) → a 24-bit codec word: `x · 2^23` rounded to nearest and
/// saturated to `[-0x800000, 0x7FFFFF]`; NaN → 0.
pub fn f32_to_word(x: f32) -> i32 {
    // `as` maps NaN to 0; the clamp passes NaN through.
    (f64::from(x) * WORD_SCALE)
        .round()
        .clamp(-WORD_SCALE, WORD_SCALE - 1.0) as i32
}

/// A codec word → `f32` (1.0 = full scale). Only the low 24 bits are used, sign-extended: the
/// codec interface transmits 24 bits of each output word.
pub fn word_to_f32(w: i32) -> f32 {
    (((w << 8) >> 8) as f64 / WORD_SCALE) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_saturates_beyond_full_scale() {
        assert_eq!(f32_to_word(2.0), 0x7F_FFFF);
        assert_eq!(f32_to_word(-2.0), -0x80_0000);
        assert_eq!(f32_to_word(f32::NAN), 0);
        assert_eq!(f32_to_word(f32::INFINITY), 0x7F_FFFF);
        assert_eq!(f32_to_word(1.0), 0x7F_FFFF);
        assert_eq!(f32_to_word(-1.0), -0x80_0000);
        assert_eq!(f32_to_word(0.5), 0x40_0000);
    }

    #[test]
    fn word_round_trip_and_24_bit_wrap() {
        for w in [0, 1, -1, 0x40_0000, -0x80_0000, 0x7F_FFFF, 12_345, -54_321] {
            assert_eq!(f32_to_word(word_to_f32(w)), w);
        }
        assert_eq!(word_to_f32(0x80_0000), -1.0, "bit 23 is the sign");
        assert_eq!(
            word_to_f32(0x0100_0001),
            word_to_f32(1),
            "bits above 23 are dropped"
        );
    }

    #[test]
    fn taps_are_symmetric_with_the_documented_centre() {
        assert_eq!(TAPS[17], 0x6F25_3900);
        assert_eq!(TAPS[0], 0x03AC_ACF0);
        for i in 0..FIR_LEN {
            assert_eq!(TAPS[i], TAPS[FIR_LEN - 1 - i]);
        }
    }

    #[test]
    fn dry_impulse_delay_is_17() {
        let mut s = InputStage::new();
        let (mut l, mut r) = ([[0; 16]; 2], [[0; 16]; 2]);
        let mut words = [[0; 2]; 16];
        words[0] = [0x40_0001; 2];
        s.process(&words, &mut l[0], &mut r[0]);
        s.process(&[[0; 2]; 16], &mut l[1], &mut r[1]);
        for out in [l, r] {
            let out: Vec<Fr32> = out.concat();
            let peak = (0..out.len())
                .max_by_key(|&i| out[i].unsigned_abs())
                .unwrap();
            assert_eq!(peak as u32, DRY_LATENCY);
            // Negated on input; the FIR rounds the exact product to nearest (no tie here).
            let expected = ((-0x40_0001_i64 * TAPS[17] as i64) as f64 / 2f64.powi(31)).round();
            assert_eq!(out[17], expected as i32);
        }
    }

    #[test]
    fn input_modes() {
        let mut words = [[0; 2]; 16];
        words[3] = [0x10_0000, -0x20_0000];
        let run = |mode| {
            let mut s = InputStage {
                mode,
                ..InputStage::new()
            };
            let (mut l, mut r) = ([0; 16], [0; 16]);
            s.process(&words, &mut l, &mut r);
            (l, r)
        };
        let (l0, r0) = run(INPUT_MODE_MONO);
        assert_eq!(l0, r0, "mode 0: R is a copy of L");
        assert!(l0[3] > 0, "L is the negated second word");
        let (l3, r3) = run(INPUT_MODE_R_OFF);
        assert_eq!((l3, r3), (l0, [0; 16]), "mode 3: R is silent");
        let (l4, r4) = run(4);
        assert_eq!(l4, l0);
        assert!(r4[3] < 0, "mode 4: R is the negated first word");
    }

    #[test]
    fn input_is_clamped_after_negation() {
        let mut s = InputStage::new();
        let mut words = [[0; 2]; 16];
        words[0] = [i32::MIN + 1, -0x80_0000];
        let (mut l, mut r) = ([0; 16], [0; 16]);
        s.mode = 1;
        s.process(&words, &mut l, &mut r);
        let fir = |x: i64| ((x * TAPS[0] as i64) as f64 / 2f64.powi(31)).round() as i32;
        assert_eq!(l[0], fir(INPUT_CLAMP as i64));
        assert_eq!(r[0], fir(INPUT_CLAMP as i64));
    }
}

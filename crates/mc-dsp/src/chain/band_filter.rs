//! The band filter FUN_11A06D34 and its setters (spec: `re/findings/chain-filters.md` §1–2): a
//! second-order high-pass made by subtracting a two-pole low-pass, followed by a two-pole
//! low-pass, per channel, in saturating 1.31 arithmetic. The main process runs five instances:
//! the input filter (obj+0x164C), the granular engine's input (obj+0x1700), the granular
//! output (obj+0x173C) and two inside the reverb stage FUN_11A02C94 (obj+0x154C, obj+0x1588).

use crate::fixed::{add_sat, mul_fr_t, sub_sat, Fr32};
use crate::rom::{f_to_fr32, negative_bits, powf};

/// One band filter (the firmware struct, 0x3C bytes; +0x2C/+0x30 are not used by it).
#[derive(Debug, Clone, PartialEq)]
pub struct BandFilter {
    /// The eight one-pole states (+0x00..+0x1C): `[0]`, `[1]` the left low-pass that the
    /// high-pass subtracts, `[2]`, `[3]` the same for the right channel, `[4]`, `[5]` the left
    /// output low-pass, `[6]`, `[7]` the right one.
    pub state: [Fr32; 8],
    /// One-pole coefficient of the high-pass's low-pass (+0x20).
    pub highpass_coef: Fr32,
    /// One-pole coefficient of the output low-pass (+0x24).
    pub lowpass_coef: Fr32,
    /// Pass the input through unchanged (byte +0x28, non-zero).
    pub bypass: bool,
    /// The low-pass setting last given to a setter, 0..=1 (+0x34).
    pub lowpass: f32,
    /// The high-pass setting last given to a setter, 0..=1 (+0x38).
    pub highpass: f32,
}

impl Default for BandFilter {
    fn default() -> Self {
        Self::new()
    }
}

/// One one-pole step: `s + (x - s) * c`, saturating.
#[inline]
fn one_pole(s: Fr32, x: Fr32, c: Fr32) -> Fr32 {
    add_sat(s, mul_fr_t(sub_sat(x, s), c))
}

/// The coefficient of a setting `k` (0..=1): `0.5^(8 (1 - k))`, from 2^-8 (k = 0, about 30 Hz
/// at 48 kHz) to 1 (k = 1: the one-pole follows its input).
fn coef(k: f32) -> Fr32 {
    f_to_fr32(powf(0.5, (1.0 - k) * 8.0))
}

impl BandFilter {
    /// Zeroed states, not bypassed, full band: the coefficients [`Self::set_highpass`]`(0.0)`
    /// and [`Self::set_lowpass`]`(1.0)` give (the firmware's constructor is empty; the audio
    /// object's memory starts zeroed and its setup calls the setters).
    pub const fn new() -> Self {
        Self {
            state: [0; 8],
            highpass_coef: 0x0080_0000,
            lowpass_coef: 0x7FFF_FFFF,
            bypass: false,
            lowpass: 1.0,
            highpass: 0.0,
        }
    }

    /// Filters one block in place: `l` and `r` are the two channels (the firmware's buffer
    /// words 0..16 and 16..32). Bypassed, it leaves them unchanged.
    pub fn process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16]) {
        if self.bypass {
            return;
        }
        let (c1, c2) = (self.highpass_coef, self.lowpass_coef);
        let s = &mut self.state;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            s[0] = one_pole(s[0], *xl, c1);
            s[1] = one_pole(s[1], s[0], c1);
            s[2] = one_pole(s[2], *xr, c1);
            s[3] = one_pole(s[3], s[2], c1);
            s[4] = one_pole(s[4], sub_sat(*xl, s[1]), c2);
            s[5] = one_pole(s[5], s[4], c2);
            s[6] = one_pole(s[6], sub_sat(*xr, s[3]), c2);
            s[7] = one_pole(s[7], s[6], c2);
            *xl = s[5];
            *xr = s[7];
        }
    }

    /// One sample pair through the filter: FUN_080B8544, and the same steps inline in the grain
    /// engine's delay FUN_11A064A2 (spec: `re/findings/grain-engine.md` §4). The arithmetic is
    /// [`Self::process`]'s for one sample; bypassed, the pair passes unchanged. The firmware
    /// stores the result at +0x2C/+0x30, which the caller keeps.
    pub fn process_sample(&mut self, l: Fr32, r: Fr32) -> (Fr32, Fr32) {
        if self.bypass {
            return (l, r);
        }
        let (c1, c2) = (self.highpass_coef, self.lowpass_coef);
        let s = &mut self.state;
        s[0] = one_pole(s[0], l, c1);
        s[1] = one_pole(s[1], s[0], c1);
        s[2] = one_pole(s[2], r, c1);
        s[3] = one_pole(s[3], s[2], c1);
        s[4] = one_pole(s[4], sub_sat(l, s[1]), c2);
        s[5] = one_pole(s[5], s[4], c2);
        s[6] = one_pole(s[6], sub_sat(r, s[3]), c2);
        s[7] = one_pole(s[7], s[6], c2);
        (s[5], s[7])
    }

    /// FUN_11A06E9A: the high-pass setting `k` (0..=1, 0 lowest).
    pub fn set_highpass(&mut self, k: f32) {
        self.highpass = k;
        self.highpass_coef = coef(k);
    }

    /// FUN_11A06EE4: the low-pass setting `k` (0..=1, 1 highest: no low-pass).
    pub fn set_lowpass(&mut self, k: f32) {
        self.lowpass = k;
        self.lowpass_coef = coef(k);
    }

    /// FUN_11A06E12: both settings at once (high-pass first).
    pub fn set_cutoffs(&mut self, highpass: f32, lowpass: f32) {
        self.set_highpass(highpass);
        self.set_lowpass(lowpass);
    }

    /// FUN_11A06F2E: a band of width `w` centred on 0.5: high-pass `max(0.5 - h, 0)` and low-pass
    /// `min(0.5 + h, 1)` with `h = max(w / 2, 0.005)`. A negative `0.5 - h` (sign bit set, not
    /// NaN) becomes `+0.0`.
    pub fn set_bandwidth(&mut self, w: f32) {
        let half = 0.5 * w;
        let h = if 0.005 < half { half } else { 0.005 };
        let mut hp = 0.5 - h;
        if negative_bits(hp) {
            hp = 0.0;
        }
        let mut lp = 0.5 + h;
        if 1.0 < lp {
            lp = 1.0;
        }
        self.set_cutoffs(hp, lp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_is_full_band() {
        let mut f = BandFilter::new();
        f.set_highpass(0.0);
        f.set_lowpass(1.0);
        assert_eq!(f, BandFilter::new());
    }

    #[test]
    fn bypass_passes_through() {
        let mut f = BandFilter::new();
        f.bypass = true;
        let (mut l, mut r) = ([1234; 16], [-77; 16]);
        f.process(&mut l, &mut r);
        assert_eq!((l, r), ([1234; 16], [-77; 16]));
        assert_eq!(f.state, [0; 8]);
    }

    #[test]
    fn blocks_dc_and_passes_mid_band() {
        let mut f = BandFilter::new();
        f.set_cutoffs(0.3, 0.9);
        // DC: the high-pass removes it once settled.
        let mut out = 0;
        for _ in 0..2000 {
            let (mut l, mut r) = ([0x2000_0000; 16], [0; 16]);
            f.process(&mut l, &mut r);
            out = l[15];
        }
        assert!(out.abs() < 0x0010_0000, "DC residue {out:#x}");
        // 3 kHz (period 16): passes with most of its amplitude.
        let mut f = BandFilter::new();
        f.set_cutoffs(0.3, 0.9);
        let mut peak = 0;
        for b in 0..200 {
            let mut l = [0; 16];
            for (i, x) in l.iter_mut().enumerate() {
                *x = (((i as f64) * std::f64::consts::TAU / 16.0).sin() * 1e9) as i32;
            }
            let mut r = l;
            f.process(&mut l, &mut r);
            if b > 100 {
                peak = peak.max(l.iter().map(|x| x.abs()).max().unwrap());
            }
        }
        assert!(peak > 500_000_000, "3 kHz peak {peak}");
    }

    #[test]
    fn bandwidth_is_centred() {
        let mut f = BandFilter::new();
        f.set_bandwidth(0.0);
        assert_eq!((f.highpass, f.lowpass), (0.495, 0.505));
        f.set_bandwidth(1.0);
        assert_eq!((f.highpass, f.lowpass), (0.0, 1.0));
        f.set_bandwidth(3.0);
        assert_eq!((f.highpass.to_bits(), f.lowpass), (0, 1.0));
    }
}

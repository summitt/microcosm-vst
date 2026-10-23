//! The resonant low-pass filter behind the Filter and Resonance controls (spec:
//! `re/findings/chain-lowpass.md`): four cascaded one-pole low-passes per channel with feedback
//! from the difference of the first two, in saturating 1.31 arithmetic. The main process runs
//! the global instance (audio obj+0x1190) on the effect signal after the reverb; each voice has
//! one more (voice+0x4EC, Task 11). [`CutoffGlide`] is the control-tick glide that drives the
//! global instance's cutoff from the Filter knob's target.

use crate::chain::gains::step_toward;
use crate::fixed::{abs_sat, add_sat, mul_fr_t, sub_sat, Fr32};
use crate::rom::{accum_div, f_to_fr32, fr32_to_f, powf, Accum};

/// 1.0 in the 9.31 accumulator format.
const ACCUM_ONE: Accum = 1 << 31;
const ACCUM_MAX: Accum = (1 << 39) - 1;
const ACCUM_MIN: Accum = -(1 << 39);

/// The firmware's filter struct (0xEC bytes); fields the global block process and the setters do
/// not use are not modelled (re/findings/chain-lowpass.md §4).
#[derive(Debug, Clone, PartialEq)]
pub struct ResonantFilter {
    /// Coefficient ramp step, set by [`Self::set_cutoff`] (+0x28).
    pub step: Fr32,
    /// The step the current block ramps with: a copy of `step` taken at the block start (+0x2C).
    pub step_now: Fr32,
    /// Resonance in 1.31 (+0x34).
    pub q: Fr32,
    /// Second copy of `q` written by the resonance setter (+0x38; not read by this code).
    pub q_copy: Fr32,
    /// The feedback gain as two words whose sum is the gain: `fb_lo` saturates at unity and
    /// `fb_hi` holds the excess (+0x3C, +0x40).
    pub fb_lo: Fr32,
    pub fb_hi: Fr32,
    /// The feedback gain as a 40-bit accumulator (+0x44 low word, +0x48 bits 32..39).
    pub fb: Accum,
    /// Filter mode (+0x50); the global block process always outputs the low-pass.
    pub mode: u32,
    /// Byte +0x54: cleared by the mode setter (mode != 0) and the resonance setter (q > 0).
    pub mode_flag: u8,
    /// The four poles of the left channel (+0x58..+0x64) and of the right (+0x70..+0x7C).
    pub left: [Fr32; 4],
    pub right: [Fr32; 4],
    /// Leave the signal and the poles unchanged (byte +0x9D, non-zero).
    pub bypass: bool,
    /// The resonance last given to [`Self::set_resonance`] (+0xA0).
    pub resonance: f32,
    /// One-pole coefficient: the ramp's value (+0xB4), its target (+0xBC), and +0xB8, which the
    /// setters write with the target.
    pub coef: Fr32,
    pub coef_set: Fr32,
    pub coef_target: Fr32,
    /// `fr32_to_f(coef_set)`, written by [`CutoffGlide::tick`] (+0xCC).
    pub coef_level: f32,
    /// The cutoff last given to [`Self::set_cutoff`] (+0xD4).
    pub cutoff: f32,
}

impl Default for ResonantFilter {
    fn default() -> Self {
        Self::new()
    }
}

/// One one-pole step: `s + g * (x - s)`, saturating.
#[inline]
fn pole(s: Fr32, x: Fr32, g: Fr32) -> Fr32 {
    add_sat(s, mul_fr_t(g, sub_sat(x, s)))
}

/// One channel, one sample: the four poles `s` with feedback gain `fb_lo + fb_hi` and
/// coefficient `g`; returns the fourth pole.
#[inline]
fn channel(s: &mut [Fr32; 4], x: Fr32, fb_lo: Fr32, fb_hi: Fr32, g: Fr32) -> Fr32 {
    let d = sub_sat(s[0], s[1]);
    let f = add_sat(mul_fr_t(d, fb_lo), mul_fr_t(d, fb_hi));
    s[0] = add_sat(s[0], mul_fr_t(add_sat(f, sub_sat(x, s[0])), g));
    s[1] = pole(s[1], s[0], g);
    s[2] = pole(s[2], s[1], g);
    s[3] = pole(s[3], s[2], g);
    s[3]
}

/// The accumulator extraction `Rn = A0`: saturate the 40-bit value to 32 bits.
fn sat32(a: Accum) -> Fr32 {
    a.clamp(i32::MIN.into(), i32::MAX.into()) as Fr32
}

impl ResonantFilter {
    /// The state the constructor FUN_11A07A40 leaves (its last step is the coefficient setter
    /// with 1.0); fields it does not write are zero in the firmware image.
    pub const fn new() -> Self {
        Self {
            step: 0,
            step_now: 0,
            q: 0,
            q_copy: 0,
            fb_lo: 0,
            fb_hi: 0,
            fb: 0,
            mode: 0,
            mode_flag: 0,
            left: [0; 4],
            right: [0; 4],
            bypass: false,
            resonance: 0.0,
            coef: 0x7FDF_3B64,
            coef_set: i32::MAX,
            coef_target: i32::MAX,
            coef_level: 0.0,
            cutoff: 0.0,
        }
    }

    /// Filters one block in place (the main process, 0x11A0366E-0x11A037DE). The coefficient
    /// ramps toward its target during the block and is set to the target after it. Bypassed,
    /// only the block's step copy is taken.
    pub fn process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16]) {
        self.step_now = self.step;
        if self.bypass {
            return;
        }
        let (fb_lo, fb_hi) = (self.fb_lo, self.fb_hi);
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            self.coef = step_toward(self.coef, self.coef_target, self.step_now);
            let g = self.coef;
            *xl = channel(&mut self.left, *xl, fb_lo, fb_hi, g);
            *xr = channel(&mut self.right, *xr, fb_lo, fb_hi, g);
        }
        self.coef = self.coef_target;
    }

    /// FUN_11A078A8: the cutoff `c` (0..=1): coefficient `0.5^(8 (1 - c))`, from 2^-8 to 1,
    /// reached by a ramp (one block of it, then a jump; [`Self::process`]). The same value again
    /// changes nothing.
    pub fn set_cutoff(&mut self, c: f32) {
        if c == self.cutoff {
            return;
        }
        let k = f_to_fr32(powf(0.5, (1.0 - c) * 8.0));
        self.cutoff = c;
        self.step = abs_sat(sub_sat(k, self.coef)) >> 8;
        self.coef_target = k;
        self.coef_set = k;
        self.update_feedback();
    }

    /// FUN_11A077FE: the resonance `r` (0..=0.9 from the knob).
    pub fn set_resonance(&mut self, r: f32) {
        let q = f_to_fr32(r);
        self.resonance = r;
        self.q = q;
        self.q_copy = q;
        self.update_feedback();
        if q > 0 {
            self.mode_flag = 0;
        }
    }

    /// FUN_11A06B9C: the filter mode (0 low-pass; the global block process ignores it).
    pub fn set_mode(&mut self, mode: u8) {
        self.mode = mode.into();
        if mode != 0 {
            self.mode_flag = 0;
        }
    }

    /// The setters' shared tail: `fb = q + q / (1 - coef_target)` in 9.31, split into a word
    /// saturated at unity and the excess (re/findings/chain-lowpass.md §3).
    fn update_feedback(&mut self) {
        let q = Accum::from(self.q);
        let b = ACCUM_ONE - Accum::from(self.coef_target);
        let fb = (accum_div(q, b) + q).clamp(ACCUM_MIN, ACCUM_MAX);
        self.fb = fb;
        if fb > ACCUM_ONE {
            self.fb_lo = i32::MAX;
            self.fb_hi = sat32(fb - ACCUM_ONE);
        } else {
            self.fb_lo = sat32(fb);
            self.fb_hi = 0;
        }
    }
}

/// The control-tick cutoff glide FUN_080DB28E: moves the cutoff toward the Filter knob's target
/// (app+0x4760, `KnobTargets::filter_cutoff`) once per control tick (48 samples), exponentially
/// with a small linear term, and hands it to the filter every second tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutoffGlide {
    /// The gliding cutoff (app+0x475C).
    pub value: f32,
    /// Ticks since the filter was last updated (0x080120A8).
    pub ticks: u32,
}

impl Default for CutoffGlide {
    fn default() -> Self {
        Self::new()
    }
}

impl CutoffGlide {
    /// The power-up state: the mode enter FUN_080DE74E sets the value to 1.2, so the cutoff
    /// glides down to the knob.
    pub const fn new() -> Self {
        Self {
            value: 1.2,
            ticks: 0,
        }
    }

    /// One control tick toward `target`; every second tick it sets `filter`'s cutoff.
    pub fn tick(&mut self, target: f32, filter: &mut ResonantFilter) {
        let v = self.value;
        self.value = if v < target {
            let up = 1.002 * v + 0.0001;
            if target < up {
                target
            } else {
                up
            }
        } else if target < v {
            let down = v * 0.998 - 0.0001;
            if down < target {
                target
            } else {
                down
            }
        } else {
            v
        };
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks == 2 {
            filter.set_cutoff(self.value);
            filter.coef_level = fr32_to_f(filter.coef_set);
            self.ticks = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u32) -> Fr32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed as i32) >> 2
    }

    #[test]
    fn cutoff_spans_the_coefficient_range() {
        let mut f = ResonantFilter::new();
        f.set_cutoff(1.0);
        assert_eq!(f.coef_target, i32::MAX);
        f.set_cutoff(0.0);
        assert_eq!(f.coef_target, 0x0080_0000);
        assert_eq!(f.step, (0x7FDF_3B64 - 0x0080_0000) >> 8);
    }

    #[test]
    fn feedback_is_q_plus_q_over_one_minus_g() {
        let mut f = ResonantFilter::new();
        f.set_cutoff(0.5); // g = 2^-4
        f.set_resonance(0.5);
        let expect = 0.5 + 0.5 / (1.0 - 1.0 / 16.0);
        let got = (f.fb_lo as f64 + f.fb_hi as f64) / 2f64.powi(31);
        assert!((got - expect).abs() < 1e-6, "{got} vs {expect}");
        assert_eq!(f.fb_lo, i32::MAX);
        f.set_resonance(0.0);
        assert_eq!((f.fb, f.fb_lo, f.fb_hi), (0, 0, 0));
    }

    #[test]
    fn bypass_passes_through() {
        let mut f = ResonantFilter::new();
        f.bypass = true;
        f.step = 7;
        let (mut l, mut r) = ([1234; 16], [-77; 16]);
        f.process(&mut l, &mut r);
        assert_eq!((l, r), ([1234; 16], [-77; 16]));
        assert_eq!(f.step_now, 7);
        assert_eq!((f.left, f.right), ([0; 4], [0; 4]));
    }

    #[test]
    fn low_cutoff_attenuates_noise_and_passes_dc() {
        let mut f = ResonantFilter::new();
        f.set_cutoff(0.2);
        let mut seed = 1;
        let (mut e_in, mut e_out) = (0f64, 0f64);
        for _ in 0..200 {
            let mut l: [Fr32; 16] = std::array::from_fn(|_| noise(&mut seed));
            let mut r = [0x2000_0000; 16];
            e_in += l.iter().map(|&x| (x as f64).powi(2)).sum::<f64>();
            f.process(&mut l, &mut r);
            e_out += l.iter().map(|&x| (x as f64).powi(2)).sum::<f64>();
            assert!(r.iter().all(|&x| x <= 0x2000_0000));
        }
        assert!(e_out < e_in / 100.0, "{e_out} vs {e_in}");
        let mut l = [0; 16];
        let mut r = [0x2000_0000; 16];
        f.process(&mut l, &mut r);
        assert!((r[15] - 0x2000_0000).abs() < 0x1000, "{:#x}", r[15]);
    }

    #[test]
    fn glide_reaches_the_target_and_updates_every_second_tick() {
        let mut g = CutoffGlide::new();
        let mut f = ResonantFilter::new();
        g.tick(0.5, &mut f);
        assert_eq!(f.cutoff, 0.0);
        g.tick(0.5, &mut f);
        assert_eq!(f.cutoff, g.value);
        assert_eq!(f.coef_level, fr32_to_f(f.coef_set));
        for _ in 0..10_000 {
            g.tick(0.5, &mut f);
        }
        assert_eq!(g.value, 0.5);
        for _ in 0..10_000 {
            g.tick(0.9, &mut f);
        }
        assert_eq!((g.value, f.cutoff), (0.9, 0.9));
    }
}

//! The pitch modulation behind the Mod depth and Mod rate controls (spec:
//! `re/findings/chain-pitch-mod.md`): a stereo delay line of 512 samples read 64 samples behind
//! the write point, plus or minus a sine LFO times the depth, with linear interpolation, and
//! crossfaded against the dry signal. The main process runs the global instance (audio
//! obj+0x238) on the effect signal after the grain engine; the reverb runs a second instance
//! (obj+0x42C, Task 9). [`DepthControl`] is the control-tick step that hands the Mod depth
//! target to the global instance.

use crate::fixed::{add_sat, mul_fr_t, Fr32};
use crate::rom::{f2i, f_to_fr32, fr32_to_f, sin_fr32};

/// Samples per channel in the delay line.
pub const DELAY_LEN: usize = 0x200;
/// The read point with no modulation: 64 samples behind the write point, in 1/256 samples.
const CENTER: i32 = 0x4000;
/// The mix fades by this much per sample (global 0x11903314, written by FUN_11A08556).
const MIX_STEP: Fr32 = 0x53E2;
/// The depth target at or below which the stage winds down (1/256 sample units).
const DEPTH_IDLE: i32 = 0x100;
/// LFO phase 1/4 of a period.
const QUARTER: Fr32 = 0x2000_0000;
/// LFO phase 3/4 of a period.
const THREE_QUARTERS: Fr32 = 0x6000_0000;
/// Sample rate the rate setters divide by.
const SAMPLE_RATE: f32 = 48_000.0;
/// Control ticks a changed Mod depth must wait before it is applied.
const DEPTH_TICKS: i32 = 10;

/// The firmware's pitch-modulation struct (0x1F4 bytes) and its delay line (0x1000 bytes at
/// `*(audio obj+0x1118) + 0x140000` for the global instance). Fields only another process
/// variant reads (FUN_11A07E40, no static caller) are not modelled (chain-pitch-mod.md §4).
#[derive(Debug, Clone, PartialEq)]
pub struct PitchMod {
    /// `f_to_fr32(depth)`, written by [`Self::set_depth`] (+0x04; not read by this code).
    pub depth_fr: Fr32,
    /// The read point of the last sample, `CENTER + offset`, in 1/256 samples (+0x1C).
    pub read_pos: i32,
    /// The LFO phase increment of the current sample: a copy of `rate` (+0x2C).
    pub rate_now: Fr32,
    /// Depth target in 1/256 samples: `f2i(64 depth) << 8` (+0x34).
    pub depth_target: i32,
    /// LFO phase increment per sample in 1.31 (a full period is 2^31): `rate_hz / 48000`
    /// (+0x38).
    pub rate: Fr32,
    /// Copy of `phase` (+0x40).
    pub phase_copy: Fr32,
    /// Write index into the delay line, 0..512 (+0x44).
    pub write: i32,
    /// Interpolation fraction of the last read point in 1.31 (+0x48).
    pub frac: Fr32,
    /// Modulation offset of the last sample in 1/256 samples (+0x50) and its sign mask (+0x54).
    pub offset: i32,
    pub offset_sign: i32,
    /// The depth in use, stepping by 1 per sample toward `depth_target` (+0x58).
    pub depth_now: i32,
    /// The unmodulated read point, set to `CENTER` every sample (+0x60).
    pub center: i32,
    /// Wet share of the output (1.31), fading by [`MIX_STEP`] per sample (+0x64).
    pub mix: Fr32,
    /// The LFO sine of the previous sample (+0x6C).
    pub prev_sine: Fr32,
    /// The depth last given to [`Self::set_depth`] (+0x70).
    pub depth: f32,
    /// The LFO rate in Hz from the rate setters (+0x74).
    pub rate_hz: f32,
    /// The LFO sine of the last sample (+0x98).
    pub sine: Fr32,
    /// LFO phase, 0..2^31 for one period (+0xAC).
    pub phase: Fr32,
    /// `f_to_fr32(1 / (48000 / rate_hz))`, written by every setter call (+0xBC).
    pub rate_alt: Fr32,
    /// `fr32_to_f(sine)` as [`Self::lfo_level`] last read it (+0xC4).
    pub lfo_level: f32,
    /// `128 depth` and `64 depth`, written by every setter call (+0xD0, +0xD8).
    pub depth_x128: f32,
    pub depth_x64: f32,
    /// The last output sample of each channel (+0x1EC, +0x1F0).
    pub out_l: Fr32,
    pub out_r: Fr32,
    /// The delay line: `delay[0]` the left channel, `delay[1]` the right.
    pub delay: Box<[[Fr32; DELAY_LEN]; 2]>,
}

impl Default for PitchMod {
    fn default() -> Self {
        Self::new()
    }
}

/// The firmware's single wrap of a delay-line index: one period added or subtracted.
#[inline]
fn wrap(i: i32) -> i32 {
    if i < 0 {
        i + DELAY_LEN as i32
    } else if i >= DELAY_LEN as i32 {
        i - DELAY_LEN as i32
    } else {
        i
    }
}

/// A wrapped index as a slice index. The firmware indexes without a bound; from a valid state
/// the index is already 0..512 and the mask changes nothing, it only keeps a corrupt state in
/// bounds.
#[inline]
fn slot(i: i32) -> usize {
    i as usize & (DELAY_LEN - 1)
}

/// The LFO's sine of `phase` (0..2^31 a period), folded from `sin_fr32` (a quarter wave).
fn sine(phase: Fr32) -> Fr32 {
    let p4 = phase.wrapping_shl(2);
    if phase < QUARTER {
        sin_fr32(p4)
    } else if phase == QUARTER {
        i32::MAX
    } else if phase < THREE_QUARTERS {
        sin_fr32(p4).wrapping_neg()
    } else {
        sin_fr32(p4)
    }
}

/// `(|a| * |b|) >> 31` as a 64-bit unsigned product, low 32 bits, with the sign of `a ^ b`
/// (wrapping negation).
fn mul_mag(a: i32, b: i32) -> i32 {
    let ma = a.wrapping_neg().max(a) as u32;
    let mb = b.wrapping_neg().max(b) as u32;
    let p = ((ma as u64 * mb as u64) >> 31) as u32 as i32;
    if (a ^ b) < 0 {
        p.wrapping_neg()
    } else {
        p
    }
}

impl PitchMod {
    /// The state the constructor FUN_11A07DFC leaves: [`Self::set_rate_linear`]`(0.05)`, then
    /// [`Self::set_depth`]`(0)`; fields it does not write are zero in the firmware image. The
    /// delay line is allocated here.
    pub fn new() -> Self {
        let mut s = Self {
            depth_fr: 0,
            read_pos: 0,
            rate_now: 0,
            depth_target: 0,
            rate: 0,
            phase_copy: 0,
            write: 0,
            frac: 0,
            offset: 0,
            offset_sign: 0,
            depth_now: 0,
            center: 0,
            mix: 0,
            prev_sine: 0,
            depth: 0.0,
            rate_hz: 0.0,
            sine: 0,
            phase: 0,
            rate_alt: 0,
            lfo_level: 0.0,
            depth_x128: 0.0,
            depth_x64: 0.0,
            out_l: 0,
            out_r: 0,
            delay: Box::new([[0; DELAY_LEN]; 2]),
        };
        s.set_rate_linear(0.05);
        s.set_depth(0.0);
        s
    }

    /// Processes one block in place (the main process's loop 0x11A03500-0x11A03560 calls
    /// FUN_11A08298 once per sample and takes back +0x1EC/+0x1F0).
    pub fn process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16]) {
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            self.sample(*xl, *xr);
            *xl = self.out_l;
            *xr = self.out_r;
        }
    }

    /// FUN_11A08298: one stereo sample.
    fn sample(&mut self, in_l: Fr32, in_r: Fr32) {
        self.rate_now = self.rate;
        self.center = CENTER;
        // Depth and mix: wind up (mix first, then the depth), or wind down (depth first).
        let target = self.depth_target;
        if target <= DEPTH_IDLE {
            self.depth_now += (self.depth_now < target) as i32 - (target < self.depth_now) as i32;
            if self.depth_now < 0 {
                self.depth_now = 0;
            }
            if self.depth_now == 0 {
                self.mix = add_sat(self.mix, MIX_STEP.wrapping_neg()).max(0);
            }
        } else {
            self.mix = add_sat(self.mix, MIX_STEP);
            if self.mix == i32::MAX {
                self.depth_now +=
                    (self.depth_now < target) as i32 - (target < self.depth_now) as i32;
            }
        }
        let w = slot(self.write);
        self.delay[0][w] = in_l;
        self.delay[1][w] = in_r;

        // LFO: the average of this and the previous sine.
        self.prev_sine = self.sine;
        let mut phase = add_sat(self.phase, self.rate_now);
        if phase == i32::MAX {
            phase = 0;
        }
        self.phase = phase;
        let s = sine(phase);
        self.phase_copy = phase;
        let lfo = add_sat(
            mul_fr_t(self.prev_sine, 0x4000_0000),
            mul_fr_t(s, 0x3FFF_FFFF),
        );
        let offset = mul_mag(self.depth_now, lfo);
        self.offset = offset;
        let pos = offset.wrapping_add(self.center);
        self.read_pos = pos;
        self.sine = s;
        self.offset_sign = offset >> 31;

        // Read `pos / 256` samples back, interpolating between the two neighbours.
        let back = self.write.wrapping_sub(pos >> 8);
        let (i0, i1) = (slot(wrap(back)), slot(wrap(back.wrapping_sub(1))));
        let frac = (pos & 0xFF) << 23;
        self.frac = frac;
        let (wet_l, wet_r) = if pos <= 0 {
            (self.delay[0][i0], self.delay[1][i0])
        } else {
            let near = add_sat(frac.wrapping_neg(), i32::MAX);
            let lerp =
                |d: &[Fr32; DELAY_LEN]| add_sat(mul_fr_t(d[i1], frac), mul_fr_t(d[i0], near));
            (lerp(&self.delay[0]), lerp(&self.delay[1]))
        };

        // Crossfade with the dry input.
        let dry = add_sat(self.mix.wrapping_neg(), i32::MAX);
        self.out_r = add_sat(mul_fr_t(wet_r, self.mix), mul_fr_t(in_r, dry));
        self.out_l = add_sat(mul_fr_t(wet_l, self.mix), mul_fr_t(in_l, dry));
        self.write = wrap(self.write.wrapping_add(1));
    }

    /// FUN_11A07B4A mode 0: the depth `d` (0..=1): up to 64 samples either side of the centre.
    pub fn set_depth(&mut self, d: f32) {
        self.depth = d;
        self.depth_fr = f_to_fr32(d);
        self.depth_target = f2i(64.0 * d).wrapping_shl(8);
        self.finish_set();
    }

    /// FUN_11A07B4A mode 1: the rate as a straight line, `7.5 x + 0.05 (1 - x)` Hz (the
    /// constructors and the reverb's modes use it).
    pub fn set_rate_linear(&mut self, x: f32) {
        let hz = x * 7.5 + (1.0 - x) * 0.05;
        self.rate_hz = hz;
        self.rate = f_to_fr32(1.0 / (SAMPLE_RATE / hz));
        self.finish_set();
    }

    /// FUN_11A07B4A mode 2, the Mod rate knob `x` (0..=1): 0.1..4 Hz over the lower half,
    /// 4..7.5 Hz over the upper half, with values near 3, 4 and 6.25 Hz snapped to them, the
    /// band (0.75, 2) snapped to 0.75 Hz, and 0.5 Hz or less turned into a stopped LFO.
    pub fn set_rate(&mut self, x: f32) {
        let hz = if x < 0.5 {
            3.9 * x / 0.5 + 0.1
        } else {
            (x - 0.5) * 3.5 / 0.5 + 4.0
        };
        self.rate_hz = hz;
        if 3.0 < hz {
            self.rate_hz = if hz < 3.25 { 3.0 } else { hz };
        }
        for (lo, hi, to) in [(4.0, 4.25, 4.0), (6.25, 6.5, 6.25), (0.75, 2.0, 0.75)] {
            if lo < self.rate_hz && self.rate_hz < hi {
                self.rate_hz = to;
            }
        }
        if 0.5 >= self.rate_hz {
            self.rate_hz = 0.0;
            self.rate = 0;
        } else {
            self.rate = f_to_fr32(1.0 / (SAMPLE_RATE / self.rate_hz));
        }
        self.finish_set();
    }

    /// The tail every FUN_11A07B4A call runs, whatever the mode.
    fn finish_set(&mut self) {
        self.rate_alt = f_to_fr32(1.0 / (SAMPLE_RATE / self.rate_hz));
        self.depth_x128 = 128.0 * self.depth;
        self.depth_x64 = self.depth * 64.0;
    }

    /// FUN_11A0853A: the last LFO sine as a float (-1..1), also kept in `lfo_level`; the
    /// control layer scales it for the Mod LED.
    pub fn lfo_level(&mut self) -> f32 {
        self.lfo_level = fr32_to_f(self.sine);
        self.lfo_level
    }
}

/// The control-tick step that hands the Mod depth target (app+0x476C) to the global
/// pitch modulation (inline in FUN_080DED5C, 0x080DEF96-0x080DEFE2 with 0x080DF1CC-0x080DF270):
/// a changed target waits for 10 ticks on which the grain engine is under its voice budget,
/// then is clamped to 0..1 and applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthControl {
    /// The depth last applied (app+0x4B24).
    pub applied: f32,
    /// Ticks counted since the last apply (0x11802DB0).
    pub ticks: i32,
}

impl Default for DepthControl {
    fn default() -> Self {
        Self::new()
    }
}

impl DepthControl {
    /// Power-on state (both zero in the firmware image).
    pub const fn new() -> Self {
        Self {
            applied: 0.0,
            ticks: 0,
        }
    }

    /// One control tick. `target` is the Mod depth target (app+0x476C); applying clamps it in
    /// place, as the firmware does. `under_budget` is the grain engine's test
    /// `engine+0x5FD4 < engine+0x190` (active voices below the voice budget).
    pub fn tick(&mut self, target: &mut f32, under_budget: bool, pm: &mut PitchMod) {
        if self.applied == *target {
            return;
        }
        self.step(target, under_budget, pm);
    }

    /// [`Self::tick`] without the "already applied" test: the firmware's start-up phase runs
    /// the step every call (re/findings/engine.md §3).
    pub fn step(&mut self, target: &mut f32, under_budget: bool, pm: &mut PitchMod) {
        if !under_budget {
            return;
        }
        self.ticks += 1;
        if self.ticks < DEPTH_TICKS {
            return;
        }
        let b = target.to_bits() as i32;
        let v = if b <= 0xFF80_0000_u32 as i32 && b != i32::MIN {
            0.0
        } else if 1.0 < *target {
            1.0
        } else {
            *target
        };
        self.applied = v;
        *target = v;
        pm.set_depth(v);
        pm.lfo_level();
        self.ticks = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u64) -> Fr32 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((*seed >> 32) as i32) >> 1
    }

    #[test]
    fn idle_stage_passes_the_dry_signal() {
        let mut p = PitchMod::new();
        let mut seed = 3;
        let mut l: [Fr32; 16] = std::array::from_fn(|_| noise(&mut seed));
        let mut r = l;
        let x = l;
        p.process(&mut l, &mut r);
        for i in 0..16 {
            assert_eq!(l[i], mul_fr_t(x[i], i32::MAX));
            assert_eq!(r[i], l[i]);
        }
        assert_eq!(p.write, 16);
    }

    #[test]
    fn full_mix_without_depth_is_a_64_sample_delay() {
        let mut p = PitchMod::new();
        p.mix = i32::MAX;
        p.depth_target = 0;
        let mut input = Vec::new();
        let mut output = Vec::new();
        let mut seed = 9;
        for _ in 0..20 {
            let mut l: [Fr32; 16] = std::array::from_fn(|_| noise(&mut seed));
            let mut r = [0; 16];
            input.extend_from_slice(&l);
            // Keep the mix up: with depth 0 it would fade.
            p.mix = i32::MAX;
            p.process(&mut l, &mut r);
            output.extend_from_slice(&l);
        }
        // The first sample of each block: the mix has faded by one step (depth 0).
        for b in 5..20 {
            let i = b * 16;
            let wet = mul_fr_t(input[i - 64], i32::MAX);
            let want = add_sat(
                mul_fr_t(wet, i32::MAX - MIX_STEP),
                mul_fr_t(input[i], MIX_STEP),
            );
            assert_eq!(output[i], want, "{i}");
        }
    }

    #[test]
    fn depth_winds_up_after_the_mix_and_down_before_it() {
        let mut p = PitchMod::new();
        p.set_depth(1.0);
        assert_eq!(p.depth_target, 0x4000);
        let (mut l, mut r) = ([0; 16], [0; 16]);
        p.process(&mut l, &mut r);
        assert_eq!((p.mix, p.depth_now), (16 * MIX_STEP, 0));
        p.mix = i32::MAX - 1;
        p.process(&mut l, &mut r);
        assert_eq!((p.mix, p.depth_now), (i32::MAX, 16));
        p.set_depth(0.0);
        p.process(&mut l, &mut r);
        // The depth reaches 0 on the last sample, where the mix starts to fade.
        assert_eq!((p.mix, p.depth_now), (i32::MAX - MIX_STEP, 0));
        p.process(&mut l, &mut r);
        assert_eq!(p.mix, i32::MAX - 17 * MIX_STEP);
    }

    #[test]
    fn lfo_runs_one_period_at_the_set_rate() {
        let mut p = PitchMod::new();
        p.set_rate(1.0); // 7.5 Hz
        assert_eq!(p.rate_hz, 7.5);
        let mut wraps = 0;
        let (mut l, mut r) = ([0; 16], [0; 16]);
        let mut last = p.phase;
        for _ in 0..48_000 / 16 {
            p.process(&mut l, &mut r);
            if p.phase < last {
                wraps += 1;
            }
            last = p.phase;
        }
        assert_eq!(wraps, 7);
        assert_eq!(sine(QUARTER), i32::MAX);
        assert!(sine(3 * (QUARTER / 2)) > 0x5000_0000);
        assert!(sine(5 * (QUARTER / 2)) < -0x5000_0000);
    }

    #[test]
    fn rate_knob_snaps_and_stops() {
        let mut p = PitchMod::new();
        for (x, hz) in [
            (0.0, 0.0),
            (0.05, 0.0),
            (0.2, 0.75),
            (0.39, 3.0),
            (0.5, 4.0),
        ] {
            p.set_rate(x);
            assert_eq!(p.rate_hz, hz, "{x}");
        }
        p.set_rate(0.0);
        assert_eq!(p.rate, 0);
    }

    #[test]
    fn depth_control_waits_ten_ticks_and_clamps() {
        let mut c = DepthControl::new();
        let mut p = PitchMod::new();
        let mut target = 1.5;
        for _ in 0..9 {
            c.tick(&mut target, true, &mut p);
        }
        c.tick(&mut target, false, &mut p);
        assert_eq!((c.ticks, p.depth), (9, 0.0));
        c.tick(&mut target, true, &mut p);
        assert_eq!((c.applied, target, p.depth, c.ticks), (1.0, 1.0, 1.0, 0));
        c.tick(&mut target, true, &mut p);
        assert_eq!(c.ticks, 0);
        target = -0.5;
        for _ in 0..10 {
            c.tick(&mut target, true, &mut p);
        }
        assert_eq!((c.applied, target, p.depth_target), (0.0, 0.0, 0));
    }
}

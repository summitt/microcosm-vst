//! The control layer's per-tick preset machinery (re/findings/preset-mosaic.md §3): the input
//! level tracking and onset trigger of FUN_080D6C96, the envelope and LFO generators it runs,
//! the float onset detector, and the helpers the preset step code shares with other effects
//! (the step counter FUN_080D7490, the level glide FUN_080D634E, the timed onset FUN_080D6308).
//! All of it is the application object's state (app = 0x0800CDBC); offsets are given as
//! app+offset.

use crate::chain::envelope::Detector;
use crate::control::tick::{Clock, LooperFlags, CLOCK_WRAP};
use crate::fixed::Fr32;
use crate::rom::{f2u, f_to_fr32, fr32_to_f, i2f, sinf, u2f};
use crate::voice::{GrainEngine, Rng};

/// Generator modes (FUN_080C06D0's jump table).
const ENV_CONSTANT: u32 = 0;
const ENV_FALL: u32 = 1;
const ENV_TRIANGLE: u32 = 2;
const ENV_RISE: u32 = 3;
const ENV_TRAPEZOID: u32 = 10;
const ENV_SEGMENTS: u32 = 12;
/// LFO modes (FUN_080C0F58's jump table).
const LFO_CONSTANT: u32 = 0;
const LFO_FALL: u32 = 1;
const LFO_TRIANGLE: u32 = 2;
const LFO_RISE: u32 = 3;
const LFO_SINE: u32 = 4;
const LFO_RANDOM: u32 = 11;
/// The random LFO glides toward its target: up `v * 1.15 + 0.0001`, down `0.85 v - 0.0001`.
const LFO_UP: f32 = 1.15;
const LFO_DOWN: f32 = 0.85;
/// The firmware's glide offset, 0.0001 (0x38D1B717), shared by every glide here.
pub const GLIDE_OFFSET: f32 = 0.0001;
/// Samples per 1 ms (the hold-off length's unit).
const SAMPLES_PER_MS: u32 = 48;
/// A smoothed level below this is 0 (0x342FE333).
const LEVEL_FLOOR: f32 = 1.638_08e-7;
/// The detector's decay to 0 below this (0x350637BD).
const DETECTOR_FLOOR: f32 = 5e-7;
/// Level history: 12 ticks; its mean is scaled by 0.999 (0x3F7FBE77).
const HISTORY: usize = 12;
const HISTORY_DECAY: f32 = 0.999;
/// The constructor's values (FUN_080DB666): the running maximum (0x38A0E64B), the level
/// smoothing (0x3DAC0831), the detector times, the trigger constants, and the envelope
/// segment lengths (FUN_080C065E).
const CTOR_LEVEL_MAX: u32 = 0x38A0_E64B;
const CTOR_SMOOTHING: f32 = 0.084;
const CTOR_DETECTOR: f32 = 100.0;
const CTOR_THRESHOLD_FACTOR: f32 = 0.66;
const CTOR_TRIGGER_LEVEL: f32 = 0.3;
const CTOR_HOLDOFF_MS: f32 = 150.0;
const CTOR_SEGMENT: u32 = 100;
/// The level glide (FUN_080D634E): up `1.096 v + 0.0001`, down `0.904 v - 0.0001`.
const LEVEL_UP: f32 = 1.096;
const LEVEL_DOWN: f32 = 0.904;

/// The envelope generator object (0x4C bytes, FUN_080C06D0; started by FUN_080C0632, mode set
/// by FUN_080C0650).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Envelope {
    /// Shape [+0x00].
    pub mode: u32,
    /// Running [byte +0x04].
    pub active: bool,
    /// Sample clock at the start [+0x08] and length in samples [+0x0C].
    pub start: u32,
    pub len: u32,
    /// Samples since the start [+0x10] and that as a fraction of `len` [+0x14].
    pub elapsed: u32,
    pub frac: f32,
    /// Segment lengths of mode 12 (rise, fall to `level`, hold, release) [+0x18..+0x24].
    pub segments: [u32; 4],
    /// The level mode 12 holds [+0x28].
    pub level: f32,
    /// Output [+0x40] and in 1.31 [+0x44].
    pub value: f32,
    pub value_fr: Fr32,
    /// Keep the output when idle (else it drops to 0) [byte +0x48].
    pub keep: bool,
}

impl Envelope {
    /// FUN_080C0632: starts shape `mode` at `clock`, `ms` milliseconds long.
    pub fn start(&mut self, mode: u32, clock: u32, ms: u32) {
        self.len = ms.wrapping_mul(SAMPLES_PER_MS);
        self.start = clock;
        self.mode = mode;
        self.active = true;
    }

    /// FUN_080C0428: idle.
    pub fn idle(&self) -> bool {
        !self.active
    }

    /// FUN_080C06D0: one tick at `clock`.
    pub fn tick(&mut self, clock: u32) {
        if !self.active {
            if !self.keep {
                self.value = 0.0;
            }
            self.elapsed = 0;
        } else {
            let d = clock.wrapping_sub(self.start);
            let x = u2f(d);
            self.elapsed = d;
            let f = x / u2f(self.len);
            self.frac = f;
            match self.mode {
                ENV_CONSTANT => self.value = 1.0,
                ENV_FALL => self.value = 1.0 - f,
                ENV_TRIANGLE => {
                    let t = f * 2.0;
                    self.value = if f >= 0.5 { (1.0 - t) + 1.0 } else { t };
                }
                ENV_RISE => self.value = f,
                ENV_TRAPEZOID => {
                    self.value = if 0.125 >= f {
                        f * 8.0
                    } else if f >= 0.875 {
                        1.0 - (f - 0.875) * 8.0
                    } else {
                        1.0
                    };
                }
                ENV_SEGMENTS => self.value = self.segment_value(d, x),
                _ => {}
            }
            if self.len.wrapping_sub(1) <= self.elapsed {
                self.active = false;
            }
        }
        self.value_fr = f_to_fr32(self.value);
    }

    /// Mode 12: a quarter-sine rise, a quarter-sine fall to `level`, a hold, a quarter-sine
    /// release to 0.
    fn segment_value(&self, d: u32, x: f32) -> f32 {
        const QUARTER: f32 = std::f32::consts::FRAC_PI_2;
        let [s0, s1, s2, s3] = self.segments;
        let e1 = s0.wrapping_add(s1);
        let e2 = e1.wrapping_add(s2);
        if d < s0 {
            sinf(x / u2f(s0) * QUARTER)
        } else if d < e1 {
            let s = sinf((x - u2f(s0)) / u2f(s1) * QUARTER);
            self.level * s + (1.0 - s)
        } else if d < e2 {
            self.level
        } else if d < e2.wrapping_add(s3) {
            let start = u2f(s2) + (u2f(s1) + u2f(s0));
            let s = sinf((x - start) / u2f(s3) * QUARTER);
            s * 0.0 + (1.0 - s) * self.level
        } else {
            0.0
        }
    }
}

/// The LFO object (0x2C bytes, FUN_080C0F58; mode FUN_080C0EEE, depth FUN_080C0DEE, rate
/// FUN_080C0E18).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Lfo {
    /// Shape [+0x00].
    pub mode: u32,
    /// Phase step per tick [+0x08] and phase 0..1 [+0x0C].
    pub rate: f32,
    pub phase: f32,
    /// Shape value [+0x10], depth [+0x14] and output `value * depth` [+0x1C].
    pub value: f32,
    pub depth: f32,
    pub out: f32,
}

impl Lfo {
    /// FUN_080C0E48: a period of `samples / beats` samples (the rate per 1 ms tick is its
    /// inverse in ticks), restarting the phase. (Its +0x04 and +0x28 words are not read by
    /// the tick: not modelled.)
    pub fn set_period(&mut self, beats: f32, samples: u32) {
        self.rate = 1.0 / ((u2f(samples) / beats) / 48.0);
        self.phase = 0.0;
    }

    /// FUN_080C0F58: one tick. Mode 11 draws from `rng` and moves the shared random target
    /// `target` (0x119036CC).
    pub fn tick(&mut self, target: &mut f32, rng: &mut Rng) {
        let rate = self.rate;
        let phase = rate + self.phase;
        self.phase = phase;
        match self.mode {
            LFO_CONSTANT => self.value = 1.0,
            LFO_FALL => self.value = 1.0 - phase,
            LFO_TRIANGLE => {
                let t = phase * 2.0;
                self.value = if phase >= 0.5 { (1.0 - t) + 1.0 } else { t };
            }
            LFO_RISE => self.value = phase,
            LFO_SINE => self.value = sinf(phase * std::f32::consts::PI),
            LFO_RANDOM => {
                if rate >= phase {
                    *target = i2f(rng.range(0, 100)) / 100.0;
                }
                self.value = glide(self.value, *target, LFO_UP, LFO_DOWN);
            }
            _ => {}
        }
        if self.phase >= 1.0 {
            self.phase = 0.0;
        }
        self.out = self.value * self.depth;
    }
}

/// The firmware's multiplicative glide of `v` toward `target`: up `v * up + 0.0001`, down
/// `down * v - 0.0001`, clamped at the target.
pub fn glide(v: f32, target: f32, up: f32, down: f32) -> f32 {
    if v < target {
        let n = v * up + GLIDE_OFFSET;
        if target < n {
            target
        } else {
            n
        }
    } else if target < v {
        let n = down * v - GLIDE_OFFSET;
        if n < target {
            target
        } else {
            n
        }
    } else {
        v
    }
}

/// The detector at app+0x2BC (0x0800D078) as FUN_080C0C68 runs it: the float follower of the
/// normalised level. Its setters are the envelope stage's ([`Detector::set_attack`],
/// [`Detector::set_release`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FloatDetector {
    /// Times, gains and coefficients [+0x04..+0x20]; its 1.31 state is unused here.
    pub coefs: Detector,
    /// The follower [+0x00].
    pub value: f32,
    /// Cleared when the input rises above the follower [byte +0x14]. (Whether the input was
    /// above it is `coefs.rising`, byte +0x28.)
    pub flag: bool,
    /// Copy of the output [+0x2C].
    pub out: f32,
}

impl FloatDetector {
    /// FUN_080C0C68: one step toward `x` (clamped to 1): the attack gain while rising, the
    /// release gain (and 0 below 5e-7) while falling. Returns the follower.
    pub fn step(&mut self, x: f32) -> f32 {
        let x = if 1.0 < x { 1.0 } else { x };
        let v = self.value;
        self.coefs.rising = v < x;
        if self.coefs.rising {
            self.flag = false;
            self.value = (v - x) * self.coefs.attack_gain + x;
        } else {
            let n = v * self.coefs.release_gain;
            self.value = if n < DETECTOR_FLOOR { 0.0 } else { n };
        }
        self.out = self.value;
        self.value
    }
}

/// The step counter FUN_080D7490 the preset step code uses: on the internal clock it advances
/// every `scaled period × mult` samples or on an onset trigger, modulo the code's own count.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StepCounter {
    /// The clock of the next advance [app+0x2A0] and of the last [app+0x2A4].
    pub next: u32,
    pub last: u32,
    /// The step [0x080119B0], the clock of the last advance [0x080119AC], a word cleared on
    /// each advance [0x080119A8].
    pub step: i32,
    pub time: u32,
    pub cleared: u32,
}

/// The looper state FUN_080D634E's target reads (Plan 6 drives it; all clear while the looper
/// is off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LooperLevel {
    /// The looper has content (looper+0x320, byte).
    pub has_loop: bool,
    /// Looper byte +0x110 (0x0800C590).
    pub b110: bool,
    /// app+0x68C.
    pub app_68c: i32,
}

/// The application-object state of the per-tick preset callback FUN_080D6C96 and of the
/// helpers the preset step code calls.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetControl {
    /// The input level of the last tick (`fr32_to_f` of the audio side's onset level,
    /// 0x08004ED8) [app+0x7C].
    pub level: f32,
    /// The two-pole level smoother's states [app+0x74, +0x78] and its coefficient [app+0x1F4].
    pub smooth: [f32; 2],
    pub smoothing: f32,
    /// The smoothed level [app+0x2AC].
    pub level_out: f32,
    /// Running maximum [app+0xE0] and minimum [app+0xE4], the 12-tick mean [app+0xE8], the
    /// history the mean is taken over [app+0xEC..+0x118] and the mid level [app+0x1E8].
    pub level_max: f32,
    pub level_min: f32,
    pub level_avg: f32,
    pub history: [f32; HISTORY],
    pub level_mid: f32,
    /// `min(level_out / level_avg, 1)` [app+0x2B4].
    pub level_norm: f32,
    /// The onset detector [app+0x2BC] and its output [app+0x2B8].
    pub detector: FloatDetector,
    pub detector_out: f32,
    /// Onset threshold [app+0x1EC], re-armed below it [byte app+0x1F0], the threshold factor
    /// after a trigger [app+0x1F8], the trigger level [app+0x1FC], the hold-off in ms
    /// [app+0x200].
    pub threshold: f32,
    pub rearmed: bool,
    pub threshold_factor: f32,
    pub trigger_level: f32,
    pub holdoff_ms: f32,
    /// Above the threshold this tick, outside the hold-off, not re-armed [byte app+0xA5].
    pub onset: bool,
    /// The smoothed level [app+0xA8] and clock [app+0xA0] of the last trigger.
    pub trigger_value: f32,
    pub trigger_time: u32,
    /// Onset recording is blocked [byte app+0x336] / enabled [byte app+0x66C].
    pub onsets_blocked: bool,
    pub onsets_enabled: bool,
    /// The trigger hold-off [app+0x4D8] and the four other envelopes [app+0x3A8, +0x3F4,
    /// +0x440, +0x48C].
    pub holdoff: Envelope,
    pub envelopes: [Envelope; 4],
    /// The LFOs [app+0x614, +0x640] and their shared random target [0x119036CC].
    pub lfos: [Lfo; 2],
    pub lfo_target: f32,
    /// FUN_080D7490's state.
    pub step_counter: StepCounter,
    /// The step counter follows the clock's step while the looper records [byte app+0x237].
    pub looper_sync: bool,
    /// The clock source is internal [app+0x3A4 = 1]: the plugin has no other.
    pub internal_clock: bool,
    /// Step period multiplier (FUN_080D54EE) [app+0x4B40].
    pub step_mult: f32,
    /// The level glide [app+0x218] and its target [app+0x21C], with the looper inputs.
    pub level_glide: f32,
    pub level_glide_target: f32,
    pub looper_level: LooperLevel,
    /// Reverse is on [byte app+0x47D0].
    pub reverse: bool,
    /// A footswitch-menu flag the step code tests [app+0x4B3C] (0 in play).
    pub menu_flag: i32,
}

impl Default for PresetControl {
    fn default() -> Self {
        Self::new()
    }
}

impl PresetControl {
    /// The application object's constructor state (FUN_080DB666) for these fields: zero
    /// levels with the running maximum at 7.67e-5, threshold 1.0 and re-armed, the trigger
    /// constants (factor 0.66, level 0.3, hold-off 150 ms, smoothing 0.084), the detector at
    /// 100 / 100 samples, the envelopes idle in mode 1 (FUN_080C065E: segments 100), the LFOs
    /// in mode 4 with depth 1 (FUN_080C0EFC), the internal clock, step multiplier 1. The boot
    /// then loads MOSAIC A (Task 15).
    pub fn new() -> Self {
        let envelope = Envelope {
            mode: ENV_FALL,
            segments: [CTOR_SEGMENT; 4],
            ..Envelope::default()
        };
        let lfo = Lfo {
            mode: LFO_SINE,
            depth: 1.0,
            ..Lfo::default()
        };
        Self {
            level: 0.0,
            smooth: [0.0; 2],
            smoothing: CTOR_SMOOTHING,
            level_out: 0.0,
            level_max: f32::from_bits(CTOR_LEVEL_MAX),
            level_min: 0.0,
            level_avg: 0.0,
            history: [0.0; HISTORY],
            level_mid: 0.0,
            level_norm: 0.0,
            detector: FloatDetector {
                coefs: Detector::new(CTOR_DETECTOR, CTOR_DETECTOR),
                value: 0.0,
                flag: false,
                out: 0.0,
            },
            detector_out: 0.0,
            threshold: 1.0,
            rearmed: true,
            threshold_factor: CTOR_THRESHOLD_FACTOR,
            trigger_level: CTOR_TRIGGER_LEVEL,
            holdoff_ms: CTOR_HOLDOFF_MS,
            onset: false,
            trigger_value: 0.0,
            trigger_time: 0,
            onsets_blocked: false,
            onsets_enabled: true,
            holdoff: envelope,
            envelopes: [envelope; 4],
            lfos: [lfo; 2],
            lfo_target: 0.0,
            step_counter: StepCounter::default(),
            looper_sync: false,
            internal_clock: true,
            step_mult: 1.0,
            level_glide: 0.0,
            level_glide_target: 0.0,
            looper_level: LooperLevel::default(),
            reverse: false,
            menu_flag: 0,
        }
    }

    /// The part of FUN_080D6C96 before the preset's callback: the generators, the level
    /// tracking with the detector, and the onset trigger. `level` is the audio side's onset
    /// level (0x08004ED8, `EnvelopeFollower` output). Returns the trigger the callback gets.
    pub fn track(&mut self, level: Fr32, clock: u32, e: &mut GrainEngine) -> bool {
        for env in &mut self.envelopes {
            env.tick(clock);
        }
        self.holdoff.tick(clock);
        for lfo in &mut self.lfos {
            lfo.tick(&mut self.lfo_target, &mut e.rng);
        }
        let x = fr32_to_f(level);
        let c = self.smoothing;
        self.level = x;
        let oc = 1.0 - c;
        let [s1, s2] = self.smooth;
        let a = x * c + (oc * s1 - c * s2);
        let w = s2 * oc;
        self.smooth[0] = a;
        let mut v = c * a + w;
        if v < LEVEL_FLOOR {
            v = 0.0;
        }
        self.smooth[1] = v;
        self.level_out = v;
        if self.level_max < v {
            self.level_max = v;
        }
        if self.level_out < self.level_min {
            self.level_min = self.level_out;
        }
        let avg = self.level_avg;
        let min = self.level_min;
        self.level_mid = (avg - min) / 2.0 + min;
        let q = self.level_out / avg;
        self.level_norm = if 1.0 < q { 1.0 } else { q };
        self.detector_out = self.detector.step(self.level_norm);
        if self.level_norm < self.threshold {
            self.rearmed = true;
        }
        self.onset = self.threshold < self.level_norm && self.holdoff.idle() && !self.rearmed;
        let mut trigger = false;
        if self.trigger_level < self.level_norm
            && self.holdoff.idle()
            && self.rearmed
            && !self.onsets_blocked
            && self.onsets_enabled
            && e.record_onset(clock)
        {
            let ms = f2u(self.holdoff_ms);
            self.trigger_value = self.smooth[1];
            self.holdoff.start(ENV_FALL, clock, ms.wrapping_add(1));
            self.rearmed = false;
            self.threshold = self.level_norm * self.threshold_factor;
            self.trigger_time = clock;
            trigger = true;
        }
        trigger
    }

    /// The tail of FUN_080D6C96 after the callback: the level history moves on by one tick and
    /// its mean (with the running maximum, scaled by 0.999) restarts the maximum.
    pub fn update_history(&mut self) {
        let mut sum = 0.0f32;
        for k in 0..HISTORY - 1 {
            let v = self.history[k + 1];
            self.history[k] = v;
            sum += v;
        }
        self.history[HISTORY - 1] = self.level_max;
        let avg = (sum + self.level_max) / 12.0 * HISTORY_DECAY;
        self.level_avg = avg;
        self.level_max = avg;
    }

    /// FUN_080D6308: records an onset when onsets are enabled and not blocked; on success
    /// notes the clock. Returns whether it recorded one.
    pub fn timed_onset(&mut self, clock: u32, e: &mut GrainEngine) -> bool {
        if self.onsets_blocked || !self.onsets_enabled || !e.record_onset(clock) {
            return false;
        }
        self.trigger_time = clock;
        true
    }

    /// FUN_080D7490(app, trigger, n, mult): the step, advanced (modulo `n`) when the clock has
    /// reached the next step time or on `trigger`, the next time then `scaled period × mult`
    /// later. While the looper records with looper sync on, or on an external clock, it is the
    /// clock's step instead.
    pub fn next_step(
        &mut self,
        trigger: bool,
        n: i32,
        mult: f32,
        clock: &Clock,
        looper: &LooperFlags,
    ) -> i32 {
        let s = &mut self.step_counter;
        if (self.looper_sync && looper.flags[0]) || !self.internal_clock {
            s.step = clock.step;
            return s.step;
        }
        let now = clock.sample_clock;
        if now < s.next && !trigger {
            return s.step;
        }
        s.time = now;
        s.next = now.wrapping_add(f2u(clock.scaled_period * mult));
        let r = s.step.wrapping_add(1);
        s.cleared = 0;
        s.step = if n == 0 {
            0
        } else if r < 0 {
            n + r
        } else if n <= r {
            r - n
        } else {
            r
        };
        s.last = now;
        s.step
    }

    /// FUN_080DBDD6: the step period in samples, `scaled period` (multiplier below 0.5) or
    /// `period × multiplier`.
    pub fn step_period(&self, clock: &Clock) -> u32 {
        let m = self.step_mult;
        f2u(if m < 0.5 {
            clock.scaled_period
        } else {
            u2f(clock.period) * m
        })
    }

    /// FUN_080D634E: the voice level factor gliding toward 1.0, or toward a lower level while
    /// the looper plays or overdubs a loop. Returns the new value.
    pub fn level_glide(&mut self, looper: &LooperFlags) -> f32 {
        let l = &self.looper_level;
        let looping = !(looper.mode == 2 && looper.flags[0])
            && ((l.has_loop && looper.flags[0]) || looper.flags[2]);
        self.level_glide_target = if !looping {
            1.0
        } else {
            match (l.b110, l.app_68c != 0) {
                (false, false) => 0.95,
                (false, true) | (true, false) => 0.9,
                (true, true) => 0.6,
            }
        };
        self.level_glide = glide(
            self.level_glide,
            self.level_glide_target,
            LEVEL_UP,
            LEVEL_DOWN,
        );
        self.level_glide
    }
}

/// `clock - t` wrapped into the clock's range once (the firmware's elapsed-time idiom).
pub fn elapsed(clock: u32, t: u32) -> u32 {
    let d = clock.wrapping_sub(t) as i32;
    if d < 0 {
        d.wrapping_add(CLOCK_WRAP as i32) as u32
    } else if d > CLOCK_WRAP as i32 - 1 {
        d.wrapping_sub(CLOCK_WRAP as i32) as u32
    } else {
        d as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_fall_ends_at_its_length() {
        let mut e = Envelope::default();
        e.start(ENV_FALL, 1000, 2);
        assert_eq!(e.len, 96);
        e.tick(1048);
        assert_eq!(e.value, 0.5);
        assert!(e.active);
        e.tick(1095);
        assert!(!e.active, "ends at len - 1");
        e.tick(2000);
        assert_eq!(e.value, 0.0, "idle without keep drops to 0");
    }

    #[test]
    fn glide_clamps_at_the_target() {
        assert_eq!(glide(0.5, 0.52, 1.1, 0.9), 0.52);
        assert_eq!(glide(0.5, 1.0, 1.1, 0.9), 0.5 * 1.1 + GLIDE_OFFSET);
        assert_eq!(glide(0.5, 0.0, 1.1, 0.9), 0.9 * 0.5 - GLIDE_OFFSET);
        assert_eq!(glide(0.5, 0.5, 1.1, 0.9), 0.5);
    }

    #[test]
    fn step_counter_wraps_and_waits() {
        let mut p = PresetControl::new();
        let mut c = Clock::new();
        c.sample_clock = 100;
        c.scaled_period = 1000.0;
        let l = LooperFlags::default();
        assert_eq!(p.next_step(false, 4, 1.0, &c, &l), 1);
        assert_eq!(p.step_counter.next, 1100);
        c.sample_clock = 200;
        assert_eq!(p.next_step(false, 4, 1.0, &c, &l), 1, "waits");
        assert_eq!(p.next_step(true, 4, 1.0, &c, &l), 2, "a trigger advances");
        for _ in 0..2 {
            p.next_step(true, 4, 1.0, &c, &l);
        }
        assert_eq!(p.step_counter.step, 0);
    }
}

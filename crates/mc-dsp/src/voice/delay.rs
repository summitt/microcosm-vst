//! The grain engine's delay (spec: `re/findings/grain-engine.md` §4): the object at
//! engine+0x5E78 processed by FUN_11A064A2 after the voices are summed, with its two
//! 0x8000-sample lines (DDR 0x8C00098C left, 0x8C02098C right) and the band filter at
//! engine+0x5F98 in its feedback path. MOSAIC switches it on.
//!
//! Per sample it is an all-pass-style loop: the delayed sample `y` (cross-faded between the old
//! and the new delay time for about 143 samples after a change) is scaled by `gain`, filtered,
//! added to the input and written to the line (`d`); the output is `y - gain * d`, scaled by
//! the ramped `level` and added to the engine's output. A slow state machine decides when a new
//! delay time is cross-faded in.

use crate::chain::band_filter::BandFilter;
use crate::fixed::{acc_add_sat, add_sat, mul_fr_t, Fr32};
use crate::rom::{f2u, Accum};

/// Samples per delay line (a power of two; positions are masked with `LINE_LEN - 1`).
pub const LINE_LEN: usize = 0x8000;
const MASK: i32 = LINE_LEN as i32 - 1;
const BLOCK: usize = 16;
/// The level's step toward its target per block (FUN_11A064A2 immediate, 0.0025).
const LEVEL_STEP: Fr32 = 0x51_EB85;
/// 1.0 in 9.31 (the constants 0x11B00888, 98, A0, A8, B8, C0, C8, D0).
pub const ONE: Accum = 1 << 31;
/// The state-0 decrement and the state-2 increment of the settle ramp, 0.001 (0x11B00880 =
/// -0x20C49C and 0x11B00890 = 0x20C49C, 9.31).
pub const SETTLE_STEP: Accum = 0x20_C49C;
/// The cross-fade's step per sample (0x11B008B0): 1.0 in 143 samples.
pub const XFADE_STEP: Accum = 0xE5_6042;
/// Blocks the state machine waits in states 0 and 2.
const SETTLE_BLOCKS: i32 = 250;
/// Samples per millisecond: delay times are given in ms.
const SAMPLES_PER_MS: i32 = 48;
/// Longest delay in samples.
const MAX_DELAY: i32 = 0x7FF0;

/// State machine states (+0x04).
const STATE_SETTLE_DOWN: u32 = 0;
const STATE_XFADE: u32 = 1;
const STATE_SETTLE_UP: u32 = 2;
const STATE_STEADY: u32 = 3;

/// The delay (engine+0x5E78; offsets in brackets are from there).
#[derive(Clone, PartialEq)]
pub struct GrainDelay {
    /// Constructor 0x7FFFFFFF; not read [+0x00].
    pub unk_00: Fr32,
    /// 0 settle down, 1 cross-fade, 2 settle up, 3 steady [+0x04].
    pub state: u32,
    /// The settle ramp, 0..1 in 9.31; not used by the audio [+0x98, byte +0x9C].
    pub settle: Accum,
    /// Blocks counted in states 0 and 2 [+0xA0].
    pub settle_count: i32,
    /// The cross-fade from the old to the new delay time, 0..1 in 9.31 [+0xA4, byte +0xA8].
    pub xfade: Accum,
    /// Feedback gain (FUN_080BB036) [+0xB0].
    pub gain: Fr32,
    /// The level's target (FUN_080BA6F6) [+0xB4].
    pub level_target: Fr32,
    /// Clear the lines once the level is 0 [+0xC0].
    pub clear: u8,
    /// `|new - old delay| / 10000` in 1/256 samples, at least 1 (FUN_11A069E0); not read
    /// [+0xD4].
    pub xfade_len: i32,
    /// The last output pair, after the level [+0xE4, +0xE8].
    pub out_l: Fr32,
    pub out_r: Fr32,
    /// Output level, ramped toward `level_target` once per block [+0xF0].
    pub level: Fr32,
    /// Delay times in use, samples [+0xFC, +0x100].
    pub delay_l: i32,
    pub delay_r: i32,
    /// The right line's read position [+0x104].
    pub read_r: i32,
    /// Requested delay times, samples [+0x108, +0x10C].
    pub target_l: i32,
    pub target_r: i32,
    /// The left line's read position [+0x110].
    pub read_l: i32,
    /// Write position [+0x114].
    pub write: i32,
    /// Cleared by the delay-time setters; not read [+0x118].
    pub unk_118: i32,
    /// Run the delay after the voices (engine byte +0x5F94 = +0x11C here).
    pub on: u8,
    /// The feedback pair before the filter (globals 0x119032C4 / 0x119032C8).
    pub fb_l: Fr32,
    pub fb_r: Fr32,
    /// The feedback filter (engine+0x5F98) and its last output pair (+0x2C / +0x30 there).
    pub filter: BandFilter,
    pub filter_out: [Fr32; 2],
    /// The two lines (DDR 0x8C00098C and 0x8C02098C).
    pub line_l: Box<[Fr32]>,
    pub line_r: Box<[Fr32]>,
}

impl std::fmt::Debug for GrainDelay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrainDelay")
            .field("state", &self.state)
            .field("level", &self.level)
            .field("delay_l", &self.delay_l)
            .field("delay_r", &self.delay_r)
            .finish_non_exhaustive()
    }
}

impl Default for GrainDelay {
    fn default() -> Self {
        Self::new()
    }
}

impl GrainDelay {
    /// The constructor FUN_11A06A64 on zeroed memory (500-sample delays, silent lines, off), with
    /// the engine constructor's filter settings (low-pass 0.7, high-pass 0.33).
    pub fn new() -> Self {
        let mut filter = BandFilter::new();
        filter.set_lowpass(0.7);
        filter.set_highpass(0.33);
        GrainDelay {
            unk_00: 0x7FFF_FFFF,
            state: STATE_SETTLE_DOWN,
            settle: ONE,
            settle_count: 0,
            xfade: 0,
            gain: 0,
            level_target: 0,
            clear: 0,
            xfade_len: 0,
            out_l: 0,
            out_r: 0,
            level: 0,
            delay_l: 500,
            delay_r: 500,
            read_r: 0,
            target_l: 0,
            target_r: 0,
            read_l: 0,
            write: 0,
            unk_118: 0,
            on: 0,
            fb_l: 0,
            fb_r: 0,
            filter,
            filter_out: [0; 2],
            line_l: vec![0; LINE_LEN].into_boxed_slice(),
            line_r: vec![0; LINE_LEN].into_boxed_slice(),
        }
    }

    /// FUN_11A069E0: new delay times `l_ms`, `r_ms` in milliseconds (converted with the
    /// firmware's float-to-unsigned, times 48, at most 0x7FF0 samples).
    pub fn set_times(&mut self, l_ms: f32, r_ms: f32) {
        let l = (f2u(l_ms) as i32)
            .wrapping_mul(SAMPLES_PER_MS)
            .min(MAX_DELAY);
        let r = (f2u(r_ms) as i32)
            .wrapping_mul(SAMPLES_PER_MS)
            .min(MAX_DELAY);
        self.target_l = l;
        self.target_r = r;
        let d = (l << 8).wrapping_sub(self.delay_l << 8).min(0x7F_FF00);
        // The firmware divides by 10 000 with a multiply by 0x68DB8BAD and a shift by 44.
        let q = ((i64::from(d) * 0x68DB_8BAD) >> 44) as i32 - (d >> 31);
        self.xfade_len = q.wrapping_abs().max(1);
        self.unk_118 = 0;
    }

    /// The block-level steps before the sample loop: clearing, the level ramp and the state
    /// machine.
    fn begin_block(&mut self) {
        if self.clear != 0 && self.level == 0 {
            self.line_l.fill(0);
            self.line_r.fill(0);
            self.clear = 0;
        }
        if self.level < self.level_target {
            self.level = add_sat(self.level, LEVEL_STEP).min(self.level_target);
        } else if self.level_target < self.level {
            self.level = add_sat(self.level, -LEVEL_STEP).max(self.level_target);
        }
        match self.state {
            STATE_SETTLE_DOWN => {
                if self.settle >= 0 {
                    self.settle = acc_add_sat(self.settle, -SETTLE_STEP);
                    if self.settle <= 0 {
                        self.settle = 0;
                        self.xfade = 0;
                        self.settle_count += 1;
                        if self.settle_count > SETTLE_BLOCKS {
                            self.settle_count = 0;
                            self.state = STATE_XFADE;
                        }
                    }
                }
            }
            STATE_XFADE => {
                self.settle = 0;
                self.settle_count = 0;
            }
            STATE_SETTLE_UP => {
                self.settle_count += 1;
                if self.settle < ONE && SETTLE_BLOCKS <= self.settle_count {
                    self.settle_count = SETTLE_BLOCKS;
                    self.settle = acc_add_sat(self.settle, SETTLE_STEP);
                    if ONE < self.settle {
                        self.settle = ONE;
                        self.state = STATE_STEADY;
                    }
                }
            }
            STATE_STEADY => {
                self.settle = ONE;
                if self.delay_l != self.target_l || self.delay_r != self.target_r {
                    self.state = STATE_SETTLE_DOWN;
                    self.settle_count = 0;
                }
            }
            _ => {}
        }
    }

    /// FUN_11A064A2: processes one block in place on the engine's output `l`, `r` (the
    /// firmware passes engine+0x80 as both its input and its output).
    pub fn process(&mut self, l: &mut [Fr32; BLOCK], r: &mut [Fr32; BLOCK]) {
        self.begin_block();
        // Read once per block, before the sample loop.
        let (new_l, new_r) = (self.target_l, self.target_r);
        let gain = self.gain;
        for i in 0..BLOCK {
            if self.state == STATE_XFADE {
                self.xfade = acc_add_sat(self.xfade, XFADE_STEP);
                if ONE < self.xfade {
                    self.state = STATE_SETTLE_UP;
                    self.delay_l = self.target_l;
                    self.delay_r = self.target_r;
                    self.xfade = ONE;
                }
            }
            let w = (self.write + 1) & MASK;
            self.read_r = (w.wrapping_sub(self.delay_r)) & MASK;
            self.read_l = (w.wrapping_sub(self.delay_l)) & MASK;
            self.write = w;
            let mut y_l = self.line_l[self.read_l as usize];
            let mut y_r = self.line_r[self.read_r as usize];
            if self.xfade < ONE {
                let a = self.xfade as i32;
                let g = add_sat(a.wrapping_neg(), 0x7FFF_FFFF);
                let n_l = self.line_l[(w.wrapping_sub(new_l) & MASK) as usize];
                let n_r = self.line_r[(w.wrapping_sub(new_r) & MASK) as usize];
                y_l = add_sat(mul_fr_t(n_l, a), mul_fr_t(y_l, g));
                y_r = add_sat(mul_fr_t(n_r, a), mul_fr_t(y_r, g));
            }
            self.fb_l = mul_fr_t(y_l, gain);
            self.fb_r = mul_fr_t(y_r, gain);
            let (f_l, f_r) = self.filter.process_sample(self.fb_l, self.fb_r);
            self.filter_out = [f_l, f_r];
            let d_l = add_sat(l[i], f_l);
            let d_r = add_sat(r[i], f_r);
            self.line_l[w as usize] = d_l;
            self.line_r[w as usize] = d_r;
            let ng = gain.wrapping_neg();
            let o_l = mul_fr_t(add_sat(y_l, mul_fr_t(d_l, ng)), self.level);
            let o_r = mul_fr_t(add_sat(y_r, mul_fr_t(d_r, ng)), self.level);
            self.out_l = o_l;
            self.out_r = o_r;
            l[i] = add_sat(l[i], o_l);
            r[i] = add_sat(r[i], o_r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_times_are_clamped_and_in_samples() {
        let mut d = GrainDelay::new();
        d.set_times(10.0, 1000.0);
        assert_eq!((d.target_l, d.target_r), (480, MAX_DELAY));
        assert!(d.xfade_len >= 1);
    }

    #[test]
    fn steady_delay_echoes_an_impulse() {
        let mut d = GrainDelay::new();
        d.state = STATE_STEADY;
        d.target_l = 32;
        d.target_r = 32;
        d.delay_l = 32;
        d.delay_r = 32;
        d.xfade = ONE;
        d.level = 0x7FFF_FFFF;
        d.level_target = 0x7FFF_FFFF;
        let mut l = [0; BLOCK];
        let mut r = [0; BLOCK];
        l[0] = 0x4000_0000;
        d.process(&mut l, &mut r);
        let mut l2 = [0; BLOCK];
        let mut r2 = [0; BLOCK];
        d.process(&mut l2, &mut r2);
        let mut l3 = [0; BLOCK];
        let mut r3 = [0; BLOCK];
        d.process(&mut l3, &mut r3);
        // The impulse written at position 1 is read 32 samples later.
        assert!(l3[0] != 0 && l3[1..].iter().all(|&x| x == 0));
        assert!(r3.iter().all(|&x| x == 0));
    }
}

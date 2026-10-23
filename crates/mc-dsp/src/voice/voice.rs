//! One grain voice (0x748 bytes in the firmware, 12 of them at engine+0x1F0) and its trigger
//! FUN_080B8C68 (spec: `re/findings/voice-trigger.md`).
//!
//! The trigger starts a grain: it latches the requested length, direction, speed and window,
//! picks where in the record buffer the grain starts (the write point, an onset from the
//! engine's onset history, or a fixed position), derives the repeat interval and the pan, and
//! resets the per-grain counters the render (Task 11) advances.
//!
//! Only the fields the trigger reads or writes are modelled; the render adds its own.

use crate::fixed::Fr32;
use crate::rom::{cos_fr32, f2i, f2u, f_to_fr32, floorf, i2f, i_mod, sin_fr32, u2f, Accum};

use super::rng::Rng;

/// Samples in the circular record buffer.
pub const RECORD_LEN: i32 = 0x18_0000;
/// The sample clock wraps here (30 min at 48 kHz).
pub const CLOCK_WRAP: i32 = 86_400_000;
/// A grain length above [`RECORD_LEN`] is replaced by this.
const DEFAULT_LEN: u32 = 12_000;
/// Shortest randomised grain length (the low bound of the random-length draw).
const RANDOM_LEN_MIN: i32 = 1_200;
/// Grain lengths at 4x and 2x speed are doubled until they reach these.
const MIN_LEN_4X: u32 = 0x2580;
const MIN_LEN_2X: u32 = 0x12C0;
/// Start offset of a forward grain (samples behind the start position).
const START_OFFSET: i32 = 0x10;
/// Edge fades: lengths of the long and the short fade (render, Task 11).
const FADE_LONG: u32 = 400;
const FADE_SHORT: u32 = 200;
/// The repeat interval's floor (modes 5 and 6) and ceiling.
const MIN_INTERVAL: i32 = 300;
const MAX_INTERVAL: u32 = 0x17_FFF0;
/// Onset slot meaning "none" that the trigger refuses even when its flag reads valid.
const ONSET_NONE: u32 = 0x473;
/// Rate cap for rates above 1.0 (global 0x1190331C, set by FUN_080BFE14).
pub const FAST_RATE_CAP: Fr32 = 0x6000_0000;
/// Playback rates in 9.31, latched by speed modes 0-3 (table 0x11B00C98).
pub const SPEED_RATES: [Accum; 4] = [1 << 31, 1 << 32, 1 << 33, 1 << 30];
const RATE_ONE: Accum = 1 << 31;
const RATE_TWO: Accum = 1 << 32;
/// The length helper's bounds: halve above, double below.
const SYNC_LEN_MAX: f32 = 393_216.0;
const SYNC_LEN_MIN: f32 = 1_200.0;
/// Speed mode for fractional rates.
const SPEED_FRACTIONAL: u32 = 4;
/// The centre pan position.
const CENTRE: f32 = 0.5;

/// The engine's onset history (engine+0x595C..+0x5AFC): 32 slots, each the record position of
/// an onset, its age in samples, the clock when it happened and whether it is still valid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnsetHistory {
    pub pos: [i32; 32],
    pub age: [u32; 32],
    pub time: [u32; 32],
    pub valid: [u8; 32],
}

/// Engine-level values the trigger reads (the engine itself is Task 12).
#[derive(Debug, Clone, Copy)]
pub struct TriggerCtx<'a> {
    /// The record buffer's write position (the render's second argument).
    pub write_pos: i32,
    /// Restart the grain at `write_pos` (the trigger's third argument).
    pub restart: bool,
    /// The sample clock (0x11B00968), `0..CLOCK_WRAP`.
    pub clock: u32,
    /// Voices in the engine (engine+0x180), the pan spread's denominator.
    pub voice_count: i32,
    /// Upper bound of random grain lengths in samples (float, engine+0x1A0).
    pub random_len_max: f32,
    /// Until the clock passes this (engine+0x1E8, set when the Hold switch changes), the
    /// trigger re-latches the hold state.
    pub hold_settle_until: u32,
    /// Tempo-derived lengths in samples for divisions 0-11 (engine+0x5FDC, floats).
    pub tempo_lengths: &'a [f32; 12],
    pub onsets: &'a OnsetHistory,
}

impl TriggerCtx<'_> {
    /// FUN_080B7ADE: the tempo length for division `i`, 0.0 outside 0..12 (the firmware
    /// compares signed; a negative index would read before the table and is not modelled).
    fn tempo_length(&self, i: i32) -> f32 {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.tempo_lengths.get(i))
            .copied()
            .unwrap_or(0.0)
    }
}

/// The fields of a grain voice that the trigger reads or writes, named after the field map in
/// `re/findings/voice-trigger.md` §3 (voice offset in brackets).
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// Read direction per sample: 1 forward, -1 reverse [+0x000].
    pub dir_step: i32,
    /// Samples advanced per output sample: 1, 2 or 4 [+0x004].
    pub speed_step: i32,
    /// Where the grain starts relative to `start`: 16 forward, `len` at 2x/4x, `len - 1`
    /// reversed [+0x008].
    pub start_offset: i32,
    /// Grain length when the hold state was latched [+0x024].
    pub hold_len: u32,
    /// Pan mode: 0 random, 1 centre, 2 spread, 3 alternating around the centre, 4 alternating
    /// from the edges [+0x048].
    pub pan_mode: u32,
    /// Grain envelope value (render) [+0x05C].
    pub env: Fr32,
    /// First record position the grain reads [+0x0F8].
    pub read_start: i32,
    /// Window phase increment per sample: `1 / (len (lag + 1))` [+0x0FC].
    pub phase_inc: Fr32,
    /// Window phase [+0x100].
    pub phase: Fr32,
    /// Centre the pan whatever the mode (== 1) [+0x128].
    pub pan_centred: u32,
    /// Pan position 0..1 [+0x12C] and its equal-power gains `sin`, `cos` of `pi/2 pan`
    /// [+0x130, +0x134].
    pub pan: f32,
    pub gain_l: Fr32,
    pub gain_r: Fr32,
    /// Grain length in samples, latched from `len_req` [+0x138].
    pub len: u32,
    /// Render read-position words zeroed when a new length is latched [+0x13C, +0x140].
    pub frac_pos_copy: u32,
    pub unk_140: u32,
    /// Fractional part of the tempo-synced length [+0x148].
    pub len_frac: Fr32,
    /// Fractional read position (9.31, render) [+0x154, byte +0x158].
    pub frac_pos: Accum,
    /// Bit-crush hold counter (render) [+0x178].
    pub crush_count: u32,
    /// Tempo-synced length as a float [+0x17C].
    pub len_f: f32,
    /// Requested grain length [+0x184].
    pub len_req: u32,
    /// `len / 2` [+0x188].
    pub half_len: u32,
    /// Tempo division of the synced length, and the range it is drawn from [+0x190..+0x198].
    pub sync_div: u32,
    pub sync_div_min: i32,
    pub sync_div_max: i32,
    /// Copy of `start` taken by the trigger [+0x19C].
    pub start_copy: i32,
    /// Grain start position in the record buffer [+0x1A4].
    pub start: i32,
    /// Fixed start position and its clock time, onset mode 5 [+0x1A8, +0x1AC].
    pub fixed_start: i32,
    pub fixed_time: u32,
    /// Sample index within the grain (render) [+0x1B0].
    pub step_index: i32,
    /// Cleared by the trigger when not held (render) [+0x1C0].
    pub unk_1c0: u32,
    /// Repeat interval in samples and its maximum [+0x1C8, +0x1CC].
    pub interval: u32,
    pub interval_max: u32,
    /// Tempo division and multiplier of the clocked interval modes [+0x1D0, +0x1D4].
    pub clock_div: i32,
    pub clock_mult: i32,
    /// Interval mode: 3 random, 5 clocked, 6 clocked x random; others keep the maximum
    /// [+0x1D8].
    pub interval_mode: u32,
    /// Hold state latched / requested [+0x1DC, +0x1DD].
    pub hold: u8,
    pub hold_req: u8,
    /// Write position, counter and start position latched with the hold state
    /// [+0x1E0, +0x1E4, +0x1E8].
    pub hold_pos: i32,
    pub hold_count: u32,
    pub hold_start: i32,
    /// Draw the onset lag at random (== 1) [+0x1EC]; lag in use [+0x1ED]; requested
    /// [+0x1EE].
    pub random_lag: u8,
    pub lag: u8,
    pub lag_req: u8,
    /// Grain repeats so far (render); the trigger seeds it from the lag [+0x1F0].
    pub repeat_count: u32,
    /// Random length 1200..`random_len_max` (== 1) [+0x1F8]; tempo-synced length (== 1)
    /// [+0x1F9].
    pub random_len: u8,
    pub sync_len: u8,
    /// Trigger mode 0-3 [+0x204].
    pub trigger_mode: u32,
    /// Voice state: 0 trigger pending, 1 playing, 3 one-shot, 4 done [+0x274].
    pub state: u32,
    /// Force the flat window (== 1) [+0x278].
    pub no_window: u8,
    /// Voice index 0-11 [+0x27A].
    pub index: u8,
    /// Clock at the last trigger [+0x27C].
    pub trigger_time: u32,
    /// Edge-fade lengths and the positions their fade-outs start [+0x310..+0x31C].
    pub fade_long: u32,
    pub fade_long_end: u32,
    pub fade_short: u32,
    pub fade_short_end: u32,
    /// Start grains at onsets (== 1) [+0x32C]; how (5 = the fixed position) [+0x334].
    pub onset_follow: u8,
    pub onset_mode: u32,
    /// The onset slot the last grain started at [+0x338].
    pub onset_used: u32,
    /// Playing (render) [+0x34D].
    pub active: u8,
    /// Random length in `len_min..=len_max` (== 1) [+0x34E, +0x350, +0x354].
    pub random_len_range: u8,
    pub len_min: i32,
    pub len_max: i32,
    /// Direction requested / latched: 0 forward, 1 reverse [+0x370, +0x374].
    pub dir_req: u32,
    pub dir: u32,
    /// Speed mode requested / latched: 0 1x, 1 2x, 2 4x, 3 half, 4 fractional [+0x37C,
    /// +0x380].
    pub speed_req: u32,
    pub speed: u32,
    /// The window phase as a float (render) [+0x390].
    pub phase_f: f32,
    /// Set by the trigger [+0x398].
    pub started: u8,
    /// Samples played in the grain (render) [+0x39C].
    pub grain_samples: u32,
    /// Window shape latched / requested (see `window::WindowShape`) [+0x424, +0x428].
    pub window: u32,
    pub window_req: u32,
    /// Releasing (render) [+0x434].
    pub releasing: u8,
    /// The grain started at a valid onset [+0x435].
    pub onset_hit: u8,
    /// Onset slot to start from and that onset's clock time [+0x438, +0x43C].
    pub onset_slot: u32,
    pub onset_time: u32,
    /// Playback rate (9.31) [+0x450, byte +0x454].
    pub rate: Accum,
    /// Per-voice filter on [+0x4DC]; fractional rate on [+0x4DD].
    pub filter_on: u8,
    pub frac_rate: u8,
    /// Rate cap (render) [+0x5B4].
    pub rate_cap: Fr32,
}

/// `x` wrapped once into `0..m` (the firmware's single add or subtract).
fn wrap(x: i32, m: i32) -> i32 {
    if x < 0 {
        x.wrapping_add(m)
    } else if x >= m {
        x.wrapping_sub(m)
    } else {
        x
    }
}

impl Voice {
    /// The power-on state of voice `index` (BSS zero, then the constructor FUN_080B88D6, then
    /// the engine's index assignment).
    pub fn new(index: u8) -> Self {
        let mut v = Voice {
            dir_step: 0,
            speed_step: 0,
            start_offset: 0,
            hold_len: 0,
            pan_mode: 1,
            env: 0,
            read_start: 0,
            phase_inc: 0,
            phase: 0,
            pan_centred: 0,
            pan: 0.0,
            gain_l: 0,
            gain_r: 0,
            len: 0,
            frac_pos_copy: 0,
            unk_140: 0,
            len_frac: 0,
            frac_pos: 0,
            crush_count: 0,
            len_f: 0.0,
            len_req: 0,
            half_len: 0,
            sync_div: 0,
            sync_div_min: 3,
            sync_div_max: 2,
            start_copy: 0,
            start: 0,
            fixed_start: 0,
            fixed_time: 0,
            step_index: 0,
            unk_1c0: 0,
            interval: 0,
            interval_max: 0,
            clock_div: 5,
            clock_mult: 1,
            interval_mode: 0,
            hold: 0,
            hold_req: 0,
            hold_pos: 0,
            hold_count: 0,
            hold_start: 0,
            random_lag: 0,
            lag: 0,
            lag_req: 0,
            repeat_count: 0,
            random_len: 0,
            sync_len: 0,
            trigger_mode: 1,
            state: 0,
            no_window: 0,
            index,
            trigger_time: 0,
            fade_long: 0,
            fade_long_end: 0,
            fade_short: 0,
            fade_short_end: 0,
            onset_follow: 0,
            onset_mode: 0,
            onset_used: 0x472,
            active: 0,
            random_len_range: 0,
            len_min: 0,
            len_max: 0,
            dir_req: 0,
            dir: 0,
            speed_req: 0,
            speed: 0,
            phase_f: 0.0,
            started: 0,
            grain_samples: 0,
            window: 0,
            window_req: 0,
            releasing: 0,
            onset_hit: 0,
            onset_slot: 0,
            onset_time: 0,
            rate: 0,
            filter_on: 0,
            frac_rate: 0,
            rate_cap: 0,
        };
        v.set_pan(CENTRE);
        v
    }

    /// FUN_080B8898: the pan position and its equal-power gains.
    pub fn set_pan(&mut self, pan: f32) {
        self.pan = pan;
        let g = f_to_fr32(pan);
        self.gain_l = sin_fr32(g);
        self.gain_r = cos_fr32(g);
    }

    /// FUN_080B8616: a grain length in samples from a float length, halved while above 393 216
    /// or doubled while below 1 200 (0 gives 1 200); the integer part goes to `len_req`, the
    /// fraction to `len_frac`. The firmware never returns for an infinite length (halving) or
    /// a negative one (doubling); here those loops stop.
    pub fn set_length_samples(&mut self, x: f32) {
        let mut p = x;
        if SYNC_LEN_MAX < x {
            while p.is_finite() {
                p /= 2.0;
                if p <= SYNC_LEN_MAX || p.is_nan() {
                    break;
                }
            }
        } else if x < SYNC_LEN_MIN {
            if x == 0.0 {
                p = SYNC_LEN_MIN;
            } else {
                while p > 0.0 {
                    p *= 2.0;
                    if p >= SYNC_LEN_MIN || p.is_nan() {
                        break;
                    }
                }
            }
        }
        let n = f2i(floorf(p));
        self.len_req = n as u32;
        self.len_frac = f_to_fr32(p - u2f(n as u32));
        self.len_f = p;
    }

    /// FUN_080B875E: a tempo-synced length from a random division in
    /// `sync_div_min..=sync_div_max`.
    fn set_sync_length(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        let div = rng.range(self.sync_div_min, self.sync_div_max) as u8;
        self.sync_div = div as u32;
        self.set_length_samples(ctx.tempo_length(div as i32));
    }

    /// FUN_080B8ADE: the pan for this grain from the pan mode.
    fn choose_pan(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        if self.pan_centred == 1 {
            return self.set_pan(CENTRE);
        }
        let idx = u2f(self.index as u32);
        let count = i2f(ctx.voice_count);
        let odd = self.index & 1 == 1;
        match self.pan_mode {
            0 => {
                let r = i_mod(rng.next() as i32, 100);
                self.set_pan(i2f(r) / 100.0);
            }
            1 => self.set_pan(CENTRE),
            2 => self.set_pan(idx / count),
            3 => {
                let pan = if ctx.voice_count == 0 {
                    CENTRE
                } else {
                    let f = idx / count / 2.0;
                    if odd {
                        f + CENTRE
                    } else {
                        CENTRE - f
                    }
                };
                self.set_pan(pan);
            }
            4 if ctx.voice_count > 1 => {
                let f = idx / count / 2.0;
                self.set_pan(if odd { f } else { 1.0 - f });
            }
            _ => {}
        }
    }

    /// FUN_080B8C68: start a grain.
    pub fn trigger(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        self.phase_f = 0.0;
        if self.len_req > RECORD_LEN as u32 || self.len > RECORD_LEN as u32 {
            self.len_req = DEFAULT_LEN;
            self.len = DEFAULT_LEN;
        }
        self.releasing = 0;
        self.crush_count = 0;
        if self.random_len == 1 && self.hold == 0 {
            self.len_req = rng.range(RANDOM_LEN_MIN, f2i(ctx.random_len_max)) as u32;
        }
        if self.random_len_range == 1 && self.hold == 0 {
            self.len_req = rng.range(self.len_min, self.len_max) as u32;
        }
        if self.sync_len == 1 && self.hold == 0 {
            self.set_sync_length(ctx, rng);
        }
        self.dir = self.dir_req;
        self.lag = self.lag_req;
        self.window = if self.no_window == 1 {
            0
        } else {
            self.window_req
        };

        // Speed: latch the mode and its rate; 2x and 4x grains are at least 4 800 / 9 600
        // samples (doubled until they are).
        self.speed = self.speed_req;
        if self.frac_rate != 0 {
            self.speed = SPEED_FRACTIONAL;
        } else if let Some(&r) = SPEED_RATES.get(self.speed as usize) {
            self.rate = r;
        }
        let min_len = match self.speed {
            2 => Some(MIN_LEN_4X),
            1 => Some(MIN_LEN_2X),
            _ => None,
        };
        if let Some(min) = min_len {
            if self.len_req < min && self.len_req != 0 {
                let mut l = self.len_req;
                while l < min {
                    l <<= 1;
                }
                self.len_req = l;
            }
        }
        if self.filter_on == 0 {
            self.rate_cap = Fr32::MAX;
        }
        if self.rate > RATE_ONE {
            self.rate_cap = FAST_RATE_CAP;
        } else if self.rate < RATE_ONE {
            self.rate_cap = self.rate as u32 as Fr32;
        }

        // A new length restarts the grain's counters and edge fades.
        if self.len_req == self.len {
            if ctx.restart {
                self.repeat_count = 0;
                self.frac_pos = 0;
                self.frac_pos_copy = 0;
                self.unk_140 = 0;
            }
        } else {
            let len = self.len_req;
            self.len = len;
            self.frac_pos_copy = 0;
            self.unk_140 = 0;
            self.frac_pos = 0;
            self.fade_long_end = len.wrapping_sub(FADE_LONG);
            self.fade_short_end = len.wrapping_sub(FADE_SHORT);
            self.half_len = len >> 1;
            self.fade_long = FADE_LONG;
            self.fade_short = FADE_SHORT;
            if self.trigger_mode == 0 {
                self.repeat_count = match self.lag {
                    0 => 0,
                    lag if lag <= self.index => (self.index - lag) as u32,
                    _ => self.index as u32,
                };
            }
            self.grain_samples = 0;
        }
        if self.random_lag == 1 {
            self.lag = rng.range(0, self.lag_req as i32) as u8;
        }

        // Repeat interval.
        if self.interval_max != self.interval {
            self.interval = self.interval_max;
        }
        match self.interval_mode {
            3 => self.interval = rng.range(MIN_INTERVAL, self.interval_max as i32) as u32,
            5 => {
                let n = f2u(ctx.tempo_length(self.clock_div)) as i32;
                self.interval = n.wrapping_mul(self.clock_mult).max(MIN_INTERVAL) as u32;
            }
            6 => {
                let len = ctx.tempo_length(self.clock_div);
                let k = rng.range(0, self.clock_mult);
                self.interval = (f2u(len) as i32).wrapping_mul(k).max(MIN_INTERVAL) as u32;
            }
            _ => {}
        }

        // Hold: (re)latch while the switch is changing.
        if self.hold_req != self.hold || ctx.clock < ctx.hold_settle_until {
            self.hold = self.hold_req;
            self.hold_pos = ctx.write_pos;
            self.hold_count = 0;
            self.hold_len = self.len;
            self.hold_start = self.start;
        }
        self.env = 0;
        self.grain_samples = 0;
        self.choose_pan(ctx, rng);

        if self.trigger_mode < 4 {
            self.active = 1;
        }
        if self.trigger_mode == 3 {
            self.state = 3;
        } else {
            self.state = 1;
            if self.hold == 0 {
                self.unk_1c0 = 0;
            }
        }
        self.step_index = 0;
        self.start_offset = START_OFFSET;
        let len = self.len as i32;
        match self.speed {
            0 | 3 => self.speed_step = 1,
            1 => (self.start_offset, self.speed_step) = (len, 2),
            2 => (self.start_offset, self.speed_step) = (len, 4),
            4 => {
                if self.rate <= RATE_ONE {
                    self.speed_step = 1;
                } else if self.rate <= RATE_TWO {
                    (self.start_offset, self.speed_step) = (len, 2);
                } else {
                    (self.start_offset, self.speed_step) = (len, SPEED_FRACTIONAL as i32);
                }
            }
            _ => {}
        }
        match self.dir {
            0 => self.dir_step = 1,
            1 => (self.start_offset, self.dir_step) = (len.wrapping_sub(1), -1),
            _ => {}
        }
        self.onset_hit = 0;
        self.started = 1;

        // Start position.
        if self.onset_follow == 1 {
            if self.onset_mode == 5 {
                self.start = self.fixed_start;
                if self.dir == 1 {
                    self.reverse_from(self.fixed_time, ctx);
                }
            } else {
                let slot = self.onset_slot;
                let valid = ctx.onsets.valid.get(slot as usize).copied().unwrap_or(0);
                if valid == 1 && slot != ONSET_NONE {
                    let s = slot as usize;
                    self.onset_hit = 1;
                    self.start = ctx.onsets.pos[s];
                    self.onset_time = ctx.onsets.time[s];
                    let age = ctx.onsets.age[s];
                    if (self.start_offset as u32) <= age {
                        self.start_offset = START_OFFSET;
                    } else {
                        let back = (self.start_offset as u32).wrapping_sub(age) as i32;
                        self.start = wrap(self.start.wrapping_sub(back), RECORD_LEN);
                    }
                    if self.dir == 1 {
                        self.reverse_from(self.onset_time, ctx);
                    }
                    self.onset_used = slot;
                } else {
                    self.start = ctx.write_pos;
                    self.start_offset = START_OFFSET;
                    self.interval = self.len.wrapping_add(self.interval);
                }
            }
        } else if ctx.restart {
            self.start = ctx.write_pos;
            self.start_offset = START_OFFSET;
        }
        self.start_copy = self.start;
        if self.hold == 1 {
            if ctx.clock < ctx.hold_settle_until {
                self.hold_start = self.start;
            } else if self.onset_hit == 0 || self.onset_follow == 0 {
                self.start = self.hold_start;
                self.start_copy = self.hold_start;
            }
        }

        if self.interval > MAX_INTERVAL {
            self.interval = MAX_INTERVAL;
        }
        self.read_start = wrap(
            self.start
                .wrapping_sub(self.start_offset)
                .wrapping_sub(self.interval as i32),
            RECORD_LEN,
        );
        self.phase_inc = f_to_fr32(1.0 / (i2f(self.lag as i32 + 1) * u2f(self.len)));
        self.phase = 0;
        self.trigger_time = ctx.clock;
    }

    /// A reversed grain starting at an onset that happened at clock `time`: when the onset is
    /// younger than the grain's offset (or half its length), the grain plays back from
    /// `len - 1`; otherwise it starts `len - 1` samples after the onset.
    fn reverse_from(&mut self, time: u32, ctx: &TriggerCtx) {
        let age = wrap((ctx.clock as i32).wrapping_sub(time as i32), CLOCK_WRAP);
        let last = (self.len as i32).wrapping_sub(1);
        if age < self.start_offset.max(self.half_len as i32) {
            self.start_offset = last;
        } else {
            self.start = wrap(last.wrapping_add(self.start), RECORD_LEN);
        }
    }
}

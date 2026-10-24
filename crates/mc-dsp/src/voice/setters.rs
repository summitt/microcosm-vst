//! The grain engine's setters (spec: `re/findings/grain-engine.md` §6): the reset FUN_080BF916
//! and every engine setter the MOSAIC apply callbacks (0x8C048D94, 0x8C048F40, 0x8C048FE4,
//! 0x8C049088, and their shared 0x8C049134) and the MOSAIC step function 0x8C0498B0 call, with
//! the voice setters beneath them. Setters that take a voice index `i` and check it against 12
//! in the firmware ignore larger ones; the others index unchecked in the firmware (the callers
//! pass voice numbers) and panic here on a bad index.

use crate::fixed::{mul_fr_t, Fr32};
use crate::rom::{f2i, f2u, f_to_accum, f_to_fr32, i2f, u2f};

use super::engine::{GrainEngine, Launcher, NO_VOICE, SCRATCH_LEN, VOICES};
use super::voice::Voice;

/// The trigger modes' voice states (FUN_080B81E2): mode 0 retriggers (state 0), 1 and 3 stop
/// (state 4), 2 starts once (state 0).
const STATE_PENDING: u32 = 0;
const STATE_DONE: u32 = 4;
/// Interval floor and cap (FUN_080B8784).
const MIN_INTERVAL: i32 = 300;
const INTERVAL_CAP: i32 = 0x17_FFF0;
const INTERVAL_LIMIT: i32 = 0x18_0000;
/// The level setter's scale: a level of x plays at 0.75 x (FUN_080BA43A).
const LEVEL_SCALE: f32 = 0.75;
/// The largest feedback amount (FUN_080BF892).
const FEEDBACK_MAX: f32 = 0.85;
/// Release time units: `step = 1 / (48 t)` with `t` in ms (FUN_080BA582: 0.020833334 / t).
const RELEASE_PER_MS: f32 = 1.0 / 48.0;
/// The reset's release step (0.0025: 400 samples).
const RESET_RELEASE_STEP: i32 = 0x51_EB85;
/// The tempo-length setter halves its argument while it is at least this (8.192 s;
/// FUN_080BF0A8).
const TEMPO_LENGTH_LIMIT: f32 = 393_216.0;
/// The launcher's voice cap: no launch while 9 or more voices play (FUN_080BE45E).
const LAUNCH_VOICE_CAP: i32 = 9;
/// The Hold setter's deadlines: the hold re-latches for 12 000 samples, recording continues for
/// 0x60000 samples.
const HOLD_SETTLE: i32 = 12_000;
const HOLD_RECORD: i32 = 0x6_0000;

impl Voice {
    /// FUN_080B81E2: trigger mode `m` (+0x204) and the state it starts the voice in.
    pub fn set_trigger_mode(&mut self, m: u32) {
        self.trigger_mode = m;
        match m {
            0 => {
                self.state = STATE_PENDING;
                self.retrigger = 1;
                self.active = 1;
            }
            1 | 3 => {
                self.retrigger = 0;
                self.active = 0;
                self.state = STATE_DONE;
            }
            2 => {
                self.retrigger = 1;
                self.active = 1;
                self.state = STATE_PENDING;
            }
            _ => {}
        }
    }

    /// FUN_080BA43A: the level setting `x` (1.0 is full scale exactly, else 0.75 x).
    pub fn set_level(&mut self, x: f32) {
        self.level = if x == 1.0 {
            0x7FFF_FFFF
        } else {
            f_to_fr32(LEVEL_SCALE * x)
        };
        self.gain_level = mul_fr_t(self.level, self.gain);
    }

    /// FUN_080BA2CA: the voice gain `x`.
    pub fn set_gain(&mut self, x: f32) {
        self.gain = f_to_fr32(x);
        self.gain_level = mul_fr_t(self.level, self.gain);
    }

    /// FUN_080BA326: the per-voice filter switch; switching it off opens the filter (cutoff 1,
    /// resonance 0).
    pub fn set_filter_on(&mut self, on: u8) {
        self.filter_on = on;
        if on == 0 {
            self.filter.set_cutoff(1.0);
            self.filter.set_resonance(0.0);
        }
    }

    /// FUN_080B7FF0: the fractional-rate switch (also resets +0x4E0 to 1.0).
    pub fn set_frac_rate(&mut self, on: u8) {
        self.rate_init = 1 << 31;
        self.frac_rate = on;
    }

    /// FUN_080B8068: the playback rate (9.31, used in speed mode 4).
    pub fn set_rate(&mut self, x: f32) {
        self.rate = f_to_accum(x);
    }

    /// FUN_080BA40A: the bit-crusher's clip level `x` (and shift 4).
    pub fn set_crush_limit(&mut self, x: f32) {
        self.crush_limit = mul_fr_t(f_to_fr32(x), 0x7FFF_FFFF);
        self.crush_shift = 4;
    }

    /// FUN_080B7E8A: the live path switch (`no_window`); switching it on starts the voice.
    pub fn set_live(&mut self, on: u8) {
        self.no_window = on;
        if on == 1 {
            self.active = 1;
            self.state = 1;
        }
    }

    /// FUN_080B7DE6: the fixed start position (onset mode 5); a new one also records the clock.
    pub fn set_fixed_start(&mut self, pos: i32, clock: u32) {
        if pos != self.fixed_start {
            self.fixed_time = clock;
        }
        self.fixed_start = pos;
    }
}

/// Arguments of the grain launcher FUN_080BE45E (its 19 firmware arguments without the
/// engine, the launcher state and the three it does not read: the 4th, 13th and 15th).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchArgs {
    /// Interval scale: the interval is `rand(0, 1) * interval_scale` (or `f2i` of it when
    /// `forced`) (2nd).
    pub interval_scale: f32,
    /// An alternative length for the random length variants (3rd).
    pub len_alt: f32,
    /// Window shape for the grain (5th).
    pub window: u32,
    /// Voices searched: `first_voice..end_voice` (6th, 7th); `end_voice` is also the launcher's
    /// reload count.
    pub first_voice: i32,
    pub end_voice: i32,
    /// Grain length, samples (8th).
    pub len: f32,
    /// 1: start at the newest onset (onset mode 0, offset 1); else a fixed start position
    /// (onset mode 5) (9th).
    pub onset: i32,
    /// The launcher's interval is `len * interval_mult` (10th).
    pub interval_mult: f32,
    /// Voice gain, applied when below 1.0 (11th).
    pub gain: f32,
    /// 0: the grain does not follow onsets (14th).
    pub follow_onsets: i32,
    /// Onset lag (16th, as a byte).
    pub lag: u32,
    /// Above 0.4, the length is drawn from six variants (17th).
    pub random_len: f32,
    /// Above 0.1 (and `forced`), a 1x grain takes voice 0's speed (18th).
    pub copy_speed: f32,
    /// Launch even without a length change, and use the interval scale as is (19th).
    pub forced: i32,
}

impl GrainEngine {
    fn voice_mut(&mut self, i: i32) -> Option<&mut Voice> {
        if i < VOICES as i32 {
            Some(&mut self.voices[i as usize])
        } else {
            None
        }
    }

    /// FUN_080B7ADE: the tempo length of division `i` ([`GrainEngine::tempo_table`]), 0.0
    /// for `i >= 12` (a negative `i` reads before the table in the firmware: not modelled,
    /// 0.0).
    pub fn tempo_length(&self, i: i32) -> f32 {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.tempo_table().get(i).copied())
            .unwrap_or(0.0)
    }

    /// FUN_080BF0A8: the tempo lengths from one step period `x` (samples; the control clock's
    /// tempo sync FUN_080E087C passes `pulse × 24 × multiplier`). `x` at or above 393216 is
    /// halved until below; then the eight tempo lengths are `x/32 ... x/2, x, 2x, 4x`, the
    /// longest random length is `x`, and the tempo resync [`Self::resync_lengths`] runs.
    pub fn set_tempo_length(&mut self, x: f32) {
        let x = halve_tempo_length(x);
        self.tempo_lengths = [
            x / 32.0,
            x / 16.0,
            x / 8.0,
            x / 4.0,
            x / 2.0,
            x,
            x * 2.0,
            x * 4.0,
        ];
        self.random_len_max = x;
        self.resync_lengths();
    }

    /// FUN_080BF916: the engine reset every preset apply starts with. `clock` is the sample
    /// clock (the onset-window setter records it).
    pub fn reset_defaults(&mut self, clock: u32) {
        self.release_step = RESET_RELEASE_STEP;
        self.set_trigger_mode_all(1);
        self.unk_104 = 0;
        self.unk_110 = 0;
        self.scale_length(1.0);
        self.set_onset_window(super::voice::RECORD_LEN as u32, clock);
        self.set_tempo_free_all(0);
        for k in 0..VOICES {
            self.reset_voice(k);
            let v = &mut self.voices[k];
            v.filter.set_mode(0);
            v.filter.set_resonance(0.0);
            v.filter.set_cutoff(1.0);
            v.filter.mode_flag = 1;
            v.set_crush_limit(0.0);
            v.crush_period_req = 0;
            v.set_live(0);
            v.unk_5d8 = 0;
            v.set_level(1.0);
            v.unk_2b0 = 1.0;
            v.read_offset = 0;
        }
        for v in &mut self.voices {
            v.crush_on = 0;
        }
        self.delay.filter.set_bandwidth(1.0);
        self.set_delay_level(0.0, clock);
        self.set_delay_feedback(0.0, clock);
        self.delay.on = 0;
        self.set_feedback(0.0);
        for v in &mut self.voices {
            v.onset_follow = 0;
            v.onset_mode = 0;
            v.set_gain(1.0);
        }
        self.set_filter_on_all(0);
        self.set_frac_rate_all(0);
        self.set_rate_all(1.0);
        self.set_onset_lag(0);
        self.set_direction_all(0);
        self.set_speed_mode_all(0);
        self.set_trigger_mode_all(1);
        for v in &mut self.voices {
            v.window_req = 0;
            v.random_lag = 0;
        }
        self.set_sync_division_all(5);
        self.set_pan_centred_all(0);
        for v in &mut self.voices {
            v.pan_mode = 3;
        }
        self.set_interval_mode_all(4);
        self.set_interval_all(0);
        for k in 0..VOICES {
            self.set_random_len(k, 0);
        }
        for v in &mut self.voices {
            v.len_min = 0;
            v.len_max = 0;
            v.random_len_range = 0;
            v.sync_len = 0;
        }
        self.scratch = [0; SCRATCH_LEN];
        for l in &mut self.launchers {
            l.clear();
        }
    }

    /// FUN_080BF8CC: `length_scaled = len_req of voice length_voice, times x`.
    fn scale_length(&mut self, x: f32) {
        // Unchecked in the firmware; a voice index past the 12 leaves the length unchanged.
        if let Some(v) = usize::try_from(self.length_voice)
            .ok()
            .and_then(|i| self.voices.get(i))
        {
            self.length_scaled = f2u(u2f(v.len_req) * x);
        }
    }

    /// FUN_080BF22C: one voice's defaults (forward, synced length of division 5, 1x, open
    /// filter, rate 1.0, the preset scratch flags, no random length or lag, no crusher, onset
    /// offset 1).
    fn reset_voice(&mut self, k: usize) {
        let v = &mut self.voices[k];
        v.dir_req = 0;
        v.unk_284 = 0;
        let index = i32::from(v.index);
        // FUN_080BF1F4: the voice the index byte names (its own) gets division 5.
        if index < VOICES as i32 {
            self.set_sync_division(index as usize, 5);
        }
        // FUN_080BF024: that voice takes its division's tempo length again (unchecked in the
        // firmware; an index byte past the 12 voices, which the first process never assigns,
        // is skipped here instead of indexing out of bounds).
        let i = index as usize;
        if i < VOICES {
            let x = self.tempo_word(self.voices[i].sync_div);
            self.voices[i].set_length_samples(x);
        }
        let v = &mut self.voices[k];
        v.speed_req = 0;
        v.filter.set_cutoff(1.0);
        v.filter.set_resonance(0.0);
        v.set_rate(1.0);
        for off in [
            0x10, 0x21, 0x20, 0x1F, 0x1E, 0x1C, 0x1D, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D,
        ] {
            self.scratch[off] = 0;
        }
        for off in [0x88, 0x8C, 0x90] {
            self.scratch[off..off + 4].fill(0);
        }
        self.set_random_len(k, 0);
        let v = &mut self.voices[k];
        v.lag_req = 0;
        v.crush_period_req = 0;
        v.onset_offset = 1;
        v.crush_on = 0;
    }

    /// FUN_080B885A: the random-length switch of voice `k`; switching it off while on sets the
    /// length to the engine's longest random length.
    fn set_random_len(&mut self, k: usize, on: u8) {
        if on == 0 && self.voices[k].random_len == 1 {
            let x = self.random_len_max;
            self.voices[k].set_length_samples(x);
        }
        self.voices[k].random_len = on;
    }

    /// FUN_080BEFDE: trigger mode `m` for every voice.
    pub fn set_trigger_mode_all(&mut self, m: u32) {
        for v in &mut self.voices {
            v.set_trigger_mode(m);
        }
    }

    /// FUN_080BCB98: trigger mode `m` for voice `i`.
    pub fn set_trigger_mode(&mut self, i: i32, m: u32) {
        if let Some(v) = self.voice_mut(i) {
            v.set_trigger_mode(m);
        }
    }

    /// FUN_080BB3E8: every voice's `tempo_free` (+0x280).
    pub fn set_tempo_free_all(&mut self, x: u32) {
        for v in &mut self.voices {
            v.tempo_free = x;
        }
    }

    /// FUN_080BC1DC: interval mode `m` for every voice.
    pub fn set_interval_mode_all(&mut self, m: u32) {
        for v in &mut self.voices {
            v.interval_mode = m;
        }
    }

    /// FUN_080BC1B8: interval mode `m` for voice `i`.
    pub fn set_interval_mode(&mut self, i: i32, m: u32) {
        if let Some(v) = self.voice_mut(i) {
            v.interval_mode = m;
        }
    }

    /// FUN_080BB440: [`Self::set_interval`] for every voice, then `interval_arg = x`.
    pub fn set_interval_all(&mut self, x: i32) {
        for k in 0..VOICES {
            self.set_interval(k, x);
        }
        self.interval_arg = x;
    }

    /// FUN_080B8784 (via FUN_080BB422 for one voice): voice `k`'s maximum repeat interval from
    /// `x` by its interval mode: 0, 3 `x`; 1 `x/2 (index + 1)`; 2 `x (index + 1)`; 4 zero; 5 the
    /// clocked interval (tempo length of `clock_div` times `clock_mult`, at least 300); 6 the
    /// same with a random multiple 4-6 of `clock_mult` as the division; others unchanged. Capped
    /// at 0x17FFF0.
    pub fn set_interval(&mut self, k: usize, x: i32) {
        let v = &self.voices[k];
        let idx = i32::from(v.index);
        let max = match v.interval_mode {
            0 | 3 => Some(x),
            1 => {
                let h = x / 2;
                Some(h.wrapping_add(idx.wrapping_mul(h)))
            }
            2 => Some(x.wrapping_add(idx.wrapping_mul(x))),
            4 => Some(0),
            5 => {
                let n = f2u(self.tempo_length(v.clock_div)) as i32;
                Some(v.clock_mult.wrapping_mul(n).max(MIN_INTERVAL))
            }
            6 => {
                let r = self.rng.range(4, 6);
                let mult = self.voices[k].clock_mult;
                let div = mult.wrapping_mul(r);
                Some((f2u(self.tempo_length(div)) as i32).max(MIN_INTERVAL))
            }
            _ => None,
        };
        let v = &mut self.voices[k];
        if let Some(m) = max {
            v.interval_max = m as u32;
        }
        if INTERVAL_LIMIT <= v.interval_max as i32 {
            v.interval_max = INTERVAL_CAP as u32;
        }
    }

    /// FUN_080BB86E: the per-voice filter switch for every voice.
    pub fn set_filter_on_all(&mut self, on: u8) {
        for v in &mut self.voices {
            v.set_filter_on(on);
        }
    }

    /// FUN_080B8738: voice `k`'s synced-length division and the length it gives.
    fn set_sync_division(&mut self, k: usize, div: u8) {
        self.voices[k].sync_div = u32::from(div);
        let x = self.tempo_length(i32::from(div));
        self.voices[k].set_length_samples(x);
    }

    /// FUN_080BF6F6: synced-length division `div` for every voice, then the tempo resync
    /// FUN_080BF058 (voices with `tempo_free == 0` take their division's tempo length again).
    pub fn set_sync_division_all(&mut self, div: u8) {
        for k in 0..VOICES {
            self.set_sync_division(k, div);
        }
        self.resync_lengths();
    }

    /// FUN_080BF058: every voice with `tempo_free == 0` takes the tempo length of its
    /// division. The firmware indexes unchecked: division 12 reads the feedback amount's bits
    /// (engine+0x600C) as a float; larger ones read further on and are not modelled (0.0).
    pub fn resync_lengths(&mut self) {
        for k in 0..VOICES {
            if self.voices[k].tempo_free == 0 {
                let x = self.tempo_word(self.voices[k].sync_div);
                self.voices[k].set_length_samples(x);
            }
        }
    }

    /// The word at engine+0x5FDC + 4 `i` as a float, for an unchecked table index `i` (0-11
    /// [`GrainEngine::tempo_table`], 12 the feedback amount; beyond: not modelled, 0.0).
    fn tempo_word(&self, i: u32) -> f32 {
        match i {
            0..=11 => self.tempo_table()[i as usize],
            12 => f32::from_bits(self.feedback as u32),
            _ => 0.0,
        }
    }

    /// FUN_080BA484: `pan_centred` for the engine and every voice.
    pub fn set_pan_centred_all(&mut self, x: i32) {
        self.pan_centred = x;
        for v in &mut self.voices {
            v.pan_centred = x as u32;
        }
    }

    /// FUN_080BB338: requested speed mode `m` for every voice.
    pub fn set_speed_mode_all(&mut self, m: u32) {
        for v in &mut self.voices {
            v.speed_req = m;
        }
    }

    /// FUN_080BB31A: requested speed mode `m` for voice `i` (0 1x, 1 2x, 2 4x, 3 half, 4
    /// fractional).
    pub fn set_speed_mode(&mut self, i: usize, m: u32) {
        self.voices[i].speed_req = m;
    }

    /// FUN_080BB356: voice `i`'s latched speed mode.
    pub fn speed_mode(&self, i: usize) -> u32 {
        self.voices[i].speed
    }

    /// FUN_080BBC96: the fractional-rate switch for every voice.
    pub fn set_frac_rate_all(&mut self, on: u8) {
        for v in &mut self.voices {
            v.set_frac_rate(on);
        }
    }

    /// FUN_080BBD0E: the playback rate for every voice; a rate other than 1.0 also switches
    /// fractional rates on.
    pub fn set_rate_all(&mut self, x: f32) {
        for v in &mut self.voices {
            if x != 1.0 {
                v.set_frac_rate(1);
            }
            v.set_rate(x);
        }
    }

    /// FUN_080BC2AC: the grain window shape code (the Shape knob, app+0x60) of every voice
    /// (FUN_080B8318: voice+0x428).
    pub fn set_window_all(&mut self, code: u32) {
        for v in &mut self.voices {
            v.window_req = code;
        }
    }

    /// The module housekeeping of the main process (FUN_11A016E4, then FUN_11A01714): a
    /// disable request clears [`GrainEngine::enabled`], an enable request sets it (and
    /// [`GrainEngine::started`]).
    pub fn apply_module_requests(&mut self) {
        if self.disable_request != 0 {
            self.enabled = 0;
            self.disable_request = 0;
        }
        if self.enable_request != 0 {
            if self.started == 0 {
                self.started = 1;
            }
            self.enable_request = 0;
            self.enabled = 1;
        }
    }

    /// FUN_080BB6BA: the requested onset lag of every voice.
    pub fn set_onset_lag(&mut self, lag: u8) {
        for v in &mut self.voices {
            v.lag_req = lag;
        }
    }

    /// FUN_080BB390: the requested direction of every voice (0 forward, 1 reverse).
    pub fn set_direction_all(&mut self, dir: u32) {
        for v in &mut self.voices {
            v.dir_req = dir;
        }
    }

    /// FUN_080BC314 per voice: FUN_080BC2F0, voice `i`'s gain.
    pub fn set_voice_gain(&mut self, i: i32, x: f32) {
        if let Some(v) = self.voice_mut(i) {
            v.set_gain(x);
        }
    }

    /// FUN_080BB8C4: voice `i`'s filter cutoff.
    pub fn set_voice_cutoff(&mut self, i: usize, c: f32) {
        self.voices[i].filter.set_cutoff(c);
    }

    /// FUN_080BB036: the delay's feedback gain, forced to 0 during the first 2 s of the clock.
    pub fn set_delay_feedback(&mut self, x: f32, clock: u32) {
        self.delay.gain = if super::engine::WARM_UP < clock {
            f_to_fr32(x)
        } else {
            0
        };
    }

    /// FUN_080BF892: the amount of the voice feedback into the record buffer (at most 0.85).
    pub fn set_feedback(&mut self, x: f32) {
        self.feedback = f_to_fr32(if x < FEEDBACK_MAX { x } else { FEEDBACK_MAX });
    }

    /// FUN_080B79D2: a new onset window (samples), applied by the next process.
    pub fn set_onset_window(&mut self, x: u32, clock: u32) {
        if x != self.onset_window_req {
            self.onset_window_req = x;
            self.onset_window_changed = 1;
            self.onset_window_time = clock;
        }
    }

    /// FUN_080B7D3A: how recent voice `i`'s onset is, `1 - age / window` (0.0 for an empty
    /// or expired slot). Slots of 32 and above read outside the history in the firmware: not
    /// modelled, 0.0.
    pub fn onset_closeness(&self, i: usize) -> f32 {
        let slot = self.voices[i].onset_slot as usize;
        let Some(&age) = self.onsets.age.get(slot) else {
            return 0.0;
        };
        let window = self.onset_window;
        if age == super::engine::ONSET_EMPTY as u32 || window < age {
            return 0.0;
        }
        1.0 - u2f(age) / u2f(window)
    }

    /// FUN_080B79B0: the engine fade: `out` fades to 0 (else up to full) by `step` per block.
    pub fn set_fade(&mut self, out: bool, step: i32) {
        self.fade_out = out as u8;
        self.fade_step = step;
        self.gain_target = if out { 0 } else { 0x7FFF_FFFF };
    }

    /// FUN_080BA582: release voice `i` over `t` ms (the step is shared by all voices).
    pub fn release_voice(&mut self, i: i32, t: f32) {
        self.release_step = f_to_fr32(RELEASE_PER_MS / t);
        if let Some(v) = self.voice_mut(i) {
            v.releasing = 1;
        }
    }

    /// FUN_080BA5FC: release every voice over `t` ms.
    pub fn release_all(&mut self, t: f32) {
        self.release_step = f_to_fr32(RELEASE_PER_MS / t);
        for v in &mut self.voices {
            v.releasing = 1;
        }
    }

    /// FUN_080BC9FC: the voice spread `x`: with `s = 1 / (render_count - 1)` and `n` the
    /// whole number of steps `s` in `x`, voices `0..=n` get gain 1.0, voice `n + 1` the
    /// remainder `x - n s`, the others 0.
    pub fn set_voice_spread(&mut self, x: f32) {
        let s = 1.0 / i2f(self.render_count.wrapping_sub(1));
        let n = f2i(x / s);
        let rest = x - i2f(n) * s;
        self.voice_spread = x;
        for i in 0..VOICES as i32 {
            let g = if i <= n {
                1.0
            } else if i == n.wrapping_add(1) {
                rest
            } else {
                0.0
            };
            self.set_voice_gain(i, g);
        }
        self.voice_spread_count = n;
    }

    /// FUN_080BB59A: Hold on (frozen) or off. Records the clock when engaged, re-latches the
    /// hold for 12 000 samples and keeps recording (cross-fading) for 0x60000 samples (both
    /// deadlines wrapped into the clock's range), sets the record level (full when on, 0 when
    /// off) and every voice's hold request (FUN_080B8358).
    pub fn set_hold(&mut self, on: bool, clock: u32) {
        self.hold = u8::from(on);
        if on {
            self.hold_time = clock;
        }
        self.hold_settle_until = wrap_clock((clock as i32).wrapping_add(HOLD_SETTLE)) as u32;
        self.hold_until = wrap_clock((clock as i32).wrapping_add(HOLD_RECORD)) as u32;
        self.record_level = if on { Fr32::MAX } else { 0 };
        for v in &mut self.voices {
            v.hold_req = u8::from(on);
        }
    }

    /// FUN_080BB0CE: the first voice in `first..end` that is idle (not active, state 4), if
    /// fewer voices play than the budget; else [`NO_VOICE`].
    pub fn find_idle_voice(&self, first: i32, end: i32) -> i32 {
        if self.count_active() >= self.voice_budget || first >= end {
            return NO_VOICE;
        }
        let mut found = NO_VOICE;
        // The firmware does not check the range (a voice past the 12 reads other memory); the
        // port searches only real voices, so a bad argument cannot panic in the audio path.
        for k in first.max(0)..end.min(VOICES as i32) {
            let v = &self.voices[k as usize];
            if v.active == 0 && v.state == STATE_DONE && found == NO_VOICE {
                found = k;
            }
        }
        found
    }

    /// FUN_080BE45E: the grain launcher the MOSAIC step calls (with launcher state `l`, one of
    /// [`GrainEngine::launchers`]). When a launch is due (the launcher's interval has passed or
    /// the length changed) and an idle voice is free, it starts a one-shot grain there: trigger
    /// mode 1, interval, onset start, window, length (scaled by the voice's speed), gain and
    /// lag. Returns whether it launched. Draws from the engine's generator.
    pub fn launch_grain(&mut self, l: usize, a: &LaunchArgs, clock: u32) -> bool {
        let lr = &mut self.launchers[l];
        if lr.count == 0 {
            lr.count = a.end_voice;
            lr.start_time = clock;
        }
        let age = wrap_clock(clock.wrapping_sub(lr.last_time) as i32);
        lr.due = (lr.interval < age as u32) as u8;
        if a.forced != 0 || lr.len_arg != a.len {
            self.launchers[l].due = 1;
            let len = if 0.4 < a.random_len {
                let r = self.rng.range(0, 6);
                let (x, y) = (a.len, a.len_alt);
                match r {
                    0 => Some(if x < y * 2.0 { x } else { y * 2.0 }),
                    1 => Some(if x * 2.0 < y { x * 2.0 } else { y }),
                    2 => Some(if 2.0 * y < 0.5 * x { 0.5 * x } else { 2.0 * y }),
                    3 => Some(x),
                    4 => Some(y),
                    5 => Some(if x < y { x } else { y }),
                    _ => None,
                }
            } else {
                Some(a.len)
            };
            let lr = &mut self.launchers[l];
            if let Some(len) = len {
                lr.len = len;
            }
            lr.len_arg = a.len;
        }
        let lr = &mut self.launchers[l];
        lr.interval = f2u(lr.len * a.interval_mult);
        let v = self.find_idle_voice(a.first_voice, a.end_voice);
        if self.launchers[l].due == 0 || v == NO_VOICE {
            return false;
        }
        if self.count_active() >= LAUNCH_VOICE_CAP {
            return false;
        }
        self.set_trigger_mode(v, 1);
        self.set_interval_mode(v, 0);
        let n = if a.forced != 0 {
            f2i(a.interval_scale)
        } else {
            let r = self.rng.range(0, 1);
            f2u(i2f(r) * a.interval_scale) as i32
        };
        let k = v as usize;
        self.set_interval(k, n);
        if a.follow_onsets == 0 {
            self.voices[k].onset_follow = 0;
        } else if a.onset == 1 {
            let voice = &mut self.voices[k];
            voice.onset_follow = 1;
            voice.onset_mode = 0;
            voice.onset_offset = 1;
        } else {
            let voice = &mut self.voices[k];
            voice.onset_follow = 1;
            voice.onset_mode = 5;
            voice.set_fixed_start(a.onset, clock);
        }
        if let Some(voice) = self.voice_mut(v) {
            voice.window_req = a.window;
        }
        let mut len = self.launchers[l].len;
        match self.speed_mode(k) {
            2 => len *= 4.0,
            1 => len *= 2.0,
            _ => {}
        }
        let n = f2u(len);
        if let Some(voice) = self.voice_mut(v) {
            voice.set_length_samples(u2f(n));
        }
        if a.forced != 0 && self.speed_mode(k) == 0 && 0.1 < a.copy_speed {
            let s = self.speed_mode(0);
            self.set_speed_mode(k, s);
        }
        if a.gain < 1.0 {
            self.set_voice_gain(v, a.gain);
        }
        self.voices[k].lag_req = a.lag as u8;
        let last = self.last_onset as usize;
        if self.onsets.valid[last] == 1
            && self.cleared_time < clock
            && self.active_voices < self.voice_budget - 1
            && self.count_active() < self.voice_budget - 1
        {
            self.voices[k].state = STATE_PENDING;
        }
        let lr = &mut self.launchers[l];
        lr.last_time = clock;
        lr.voice = v;
        lr.count -= 1;
        true
    }
}

/// A clock difference wrapped once into `0..86 400 000`.
fn wrap_clock(x: i32) -> i32 {
    let m = super::engine::CLOCK_WRAP;
    if x < 0 {
        x.wrapping_add(m)
    } else if m <= x {
        x.wrapping_sub(m)
    } else {
        x
    }
}

impl Launcher {
    /// FUN_080B7C72: the reset's clear (bytes +0x12, +0x13 and +0x3D..+0x3F are not part of
    /// it; they are not modelled).
    pub fn clear(&mut self) {
        *self = Launcher::default();
    }
}

/// The halving of FUN_080BF0A8: if `x >= 393216`, `x / 2` until the magnitude is below it (a
/// NaN stops; +inf, on which the firmware would never return, stops at once).
fn halve_tempo_length(x: f32) -> f32 {
    let mut x = x;
    if x >= TEMPO_LENGTH_LIMIT {
        loop {
            x /= 2.0;
            let mag = x.to_bits() & 0x7FFF_FFFF;
            if !(TEMPO_LENGTH_LIMIT.to_bits()..0x7F80_0000).contains(&mag) {
                break;
            }
        }
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_length_halving() {
        assert_eq!(halve_tempo_length(393_215.0), 393_215.0);
        assert_eq!(halve_tempo_length(393_216.0), 196_608.0);
        assert_eq!(halve_tempo_length(576_000.0), 288_000.0);
        assert_eq!(halve_tempo_length(-1e9), -1e9);
        assert!(halve_tempo_length(f32::NAN).is_nan());
        assert_eq!(halve_tempo_length(f32::INFINITY), f32::INFINITY);
    }

    /// The float literals are the firmware's immediates (bit patterns from the instructions).
    #[test]
    fn float_constants_are_the_firmware_immediates() {
        assert_eq!(LEVEL_SCALE.to_bits(), 0x3F40_0000);
        assert_eq!(FEEDBACK_MAX.to_bits(), 0x3F59_999A);
        assert_eq!(RELEASE_PER_MS.to_bits(), 0x3CAA_AAAB);
        assert_eq!(0.4f32.to_bits(), 0x3ECC_CCCD);
        assert_eq!(0.1f32.to_bits(), 0x3DCC_CCCD);
    }

    #[test]
    fn trigger_modes_set_the_voice_state() {
        let mut v = Voice::new(0);
        v.set_trigger_mode(0);
        assert_eq!((v.state, v.active, v.retrigger), (0, 1, 1));
        v.set_trigger_mode(3);
        assert_eq!((v.state, v.active, v.retrigger), (4, 0, 0));
    }
}

//! The control layer's 1 ms tick (re/findings/control-tick.md): the sample clock, the tempo
//! clock with its 24-per-beat phase and the step clock, the voice governor (load score and
//! voice budget), the reverb's mode-change sequence, and the per-tick steps earlier tasks ported
//! ([`DepthControl`], [`CutoffGlide`], [`Reverb::follow_mod_depth`]), run in the firmware's
//! order. The host's tempo and beat position replace the pedal's tap tempo
//! ([`ControlClock::set_tempo_bpm`], [`ControlClock::align_to_beat`]).
//!
//! Per block the engine calls [`ControlClock::begin_block`] before the audio (a subdivision
//! change, then the clock advance) and [`ControlClock::block`] after it (the 1 ms tick when one
//! is due). The tick works on the modules it touches, lent through [`TickModules`]; the preset
//! layer (Task 14) runs at its places through [`PresetLayer`].

use crate::chain::gains::Gains;
use crate::chain::lowpass::{CutoffGlide, ResonantFilter};
use crate::chain::pitch_mod::{DepthControl, PitchMod};
use crate::chain::reverb::Reverb;
use crate::control::hold::{HoldControl, UI_TICKS};
use crate::control::knobs::{subdivision_index, KnobTargets};
use crate::control::reverse::ReverseControl;
use crate::rom::{f2i, i_div, i_mod, u2f};
use crate::voice::{GrainEngine, Launcher};
use crate::{Subdivision, BLOCK};

/// Samples per 1 ms timer tick.
pub const TICK_SAMPLES: u32 = 48;
/// The sample clock restarts at 0 once it passes this (30 minutes).
pub const CLOCK_WRAP: u32 = 86_400_000;
/// Clock pulses per beat (the phase's resolution, as MIDI clock).
pub const PULSES_PER_BEAT: i32 = 24;
/// The phase wraps after this many pulses (16 beats).
pub const PHASE_CYCLE: i32 = 384;
/// The power-on beat period, samples (120 BPM).
pub const DEFAULT_PERIOD: u32 = 24_000;
/// Beat periods at or above this are ignored by the tempo setter (60 s).
const PERIOD_LIMIT: u32 = 0x2B_F200;
/// The host tempo range the clock accepts, BPM (re/findings/control-tick.md §5).
pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 300.0;
/// Samples per minute: a beat period is this over the BPM.
const SAMPLES_PER_MINUTE: f64 = 2_880_000.0;
/// Subdivisions, 1/4 ... 8X.
const SUBDIVISIONS: u8 = 6;
/// The clock must have passed this before a reverb mode change starts (1 s).
const SEQUENCE_START: u32 = 48_000;
/// The voice governor: the load score's cap and the voice count it is taken from.
const LOAD_CAP: i32 = 8;
const LOAD_BASE: i32 = 13;
/// A step at most this long (samples of `scaled_period`) adds to the load.
const FAST_STEP: f32 = 1800.0;
/// The looper speed glide: up `v × 1.0025 + 0.0001`, down `0.9975 v - 0.0001`, applied every
/// second step.
const GLIDE_UP: f32 = 1.0025;
const GLIDE_DOWN: f32 = 0.9975;
const GLIDE_OFFSET: f32 = 0.0001;
const GLIDE_APPLY: i32 = 2;
/// Reverb sequence fade steps (per mode-tick call).
const FADE_SLOW: f32 = 0.01;
const FADE_FAST: f32 = 0.05;
const FADE_IN_MODE: f32 = 0.025;
/// After a mode change: samples until the fade in is armed, then until it starts.
const MODE_SETTLE: i32 = 4000;
const MODE_WAIT: i32 = 12_000;
/// The trails fade-out step (app+0x670, set by the constructor): 1/192000, a fade over 4 s.
const TRAILS_STEP: f32 = 1.0 / 192_000.0;
/// The start-up phase ends at the first mode tick at or after this sample clock.
pub const STARTUP_END: u32 = 1000;
/// The end of the start-up fades the effect path in: the engine input and output and the effect
/// output gains to unity at this step (0x83127), the engine's own fade at 0x83126 (0x118026B8).
const STARTUP_RAMP: i32 = 0x8_3127;
const STARTUP_FADE: i32 = 0x8_3126;

/// The period multiplier of subdivision `sub` (1/4 → 4, ... 8X → 0.125).
pub fn multiplier(sub: u8) -> f32 {
    4.0 / f32::from(1u8 << sub)
}

/// The step length of subdivision `sub` in clock pulses (`24 × multiplier`).
pub fn divider(sub: u8) -> i32 {
    (PULSES_PER_BEAT * 4) >> sub
}

/// The beat period in samples for a host tempo: `bpm` clamped to [`MIN_BPM`]..[`MAX_BPM`].
pub fn period_for_bpm(bpm: f64) -> u32 {
    (SAMPLES_PER_MINUTE / bpm.clamp(MIN_BPM, MAX_BPM)).round() as u32
}

/// `clock - t` wrapped into the clock's range (the firmware's elapsed-time idiom).
fn elapsed(clock: u32, t: u32) -> i32 {
    let d = (clock as i32).wrapping_sub(t as i32);
    if d < 0 {
        d.wrapping_add(CLOCK_WRAP as i32)
    } else if d > CLOCK_WRAP as i32 - 1 {
        d - CLOCK_WRAP as i32
    } else {
        d
    }
}

/// The sample clock, the tempo and the step clock (firmware fields in brackets; app =
/// 0x0800CDBC).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    /// The sample clock, +16 per block before the audio [0x11B00968].
    pub sample_clock: u32,
    /// The sample clock wrapped since the last mode tick [0x11902FF8].
    pub wrapped: bool,
    /// The sample clock at the last tempo-clock run [app+0x1C].
    pub clock_at_tick: u32,
    /// The sample clock at pulse 0 [app+0x28].
    pub origin: u32,
    /// The beat period, samples: the firmware's tempo [app+0x2F0].
    pub period: u32,
    /// `period / 24` truncated [app+0x44] and as a float [app+0x48]: samples per pulse.
    pub pulse_samples: u32,
    pub pulse: f32,
    /// Pulses since `origin`, modulo 384, at the last tick [app+0x38], and the one before
    /// [app+0x3C].
    pub phase: i32,
    pub last_phase: i32,
    /// Beat within 4 at the last phase change [app+0x40] and its copy [app+0x41].
    pub beat: u8,
    pub last_beat: u8,
    /// Timer ticks run [app+0x2EC].
    pub ticks: u32,
    /// `period × multiplier` (the step period, samples) and that over 48 [app+0x2F8, +0x2FC].
    pub scaled_period: f32,
    pub scaled_period_ms: f32,
    /// The subdivision applied, 0..=5 (1/4 ... 8X) [app+0x301]; `None` until the first.
    pub subdivision: Option<u8>,
    /// Its period multiplier [app+0x304] and step length in pulses [app+0x30C].
    pub multiplier: f32,
    pub divider: i32,
    /// The preset's step count (its descriptor's +0xC) and the step index [app+0x314].
    pub steps: i32,
    pub step: i32,
    /// The host drives the clock ([`ControlClock::follow_host`]); not a firmware field. The
    /// sample-clock wrap then keeps `clock − origin` (the firmware does not: §2.2 of the note).
    pub host_driven: bool,
    /// The start-up phase [byte 0x0800D0F2]: set by the normal-mode entry on the first tick,
    /// cleared by the first mode tick at or after [`STARTUP_END`] (re/findings/engine.md §3).
    pub startup: bool,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    /// Power-on: clock 0, 120 BPM anchored at 0, multiplier 1 (the constructor's), no
    /// subdivision applied yet, one step.
    pub const fn new() -> Self {
        Self {
            sample_clock: 0,
            wrapped: false,
            clock_at_tick: 0,
            origin: 0,
            period: DEFAULT_PERIOD,
            pulse_samples: DEFAULT_PERIOD / 24,
            pulse: DEFAULT_PERIOD as f32 / 24.0,
            phase: 0,
            last_phase: 0,
            beat: 0,
            last_beat: 0,
            ticks: 0,
            scaled_period: DEFAULT_PERIOD as f32,
            scaled_period_ms: DEFAULT_PERIOD as f32 / 48.0,
            subdivision: None,
            multiplier: 1.0,
            divider: PULSES_PER_BEAT,
            steps: 1,
            step: 0,
            host_driven: false,
            startup: false,
        }
    }

    /// The SPORT's advance before a block's audio: +16, restarting at 0 past [`CLOCK_WRAP`].
    pub fn advance(&mut self) {
        self.sample_clock += BLOCK as u32;
        if self.sample_clock > CLOCK_WRAP {
            if self.host_driven {
                self.origin = self.origin.wrapping_sub(self.sample_clock);
                self.clock_at_tick = self.clock_at_tick.wrapping_sub(self.sample_clock);
            }
            self.wrapped = true;
            self.sample_clock = 0;
        }
    }

    /// Whether the 1 ms timer runs after this block.
    pub fn tick_due(&self) -> bool {
        self.sample_clock.is_multiple_of(TICK_SAMPLES)
    }

    /// The pulse fields of FUN_080D7734 for `period` (valid: `0 < period < 0x2BF200`).
    fn set_pulse(&mut self, period: u32) {
        self.period = period;
        self.pulse = u2f(period) / 24.0;
        self.pulse_samples = period / 24;
    }

    /// FUN_080D7734 mode 2: `period`, and pulse 0 now (at `clock_at_tick`).
    pub fn restart_period(&mut self, period: u32) {
        if period == 0 || period >= PERIOD_LIMIT {
            return;
        }
        self.set_pulse(period);
        self.origin = self.clock_at_tick;
    }

    /// The phase update of FUN_080DA01E: returns (phase changed, beat changed).
    fn update_phase(&mut self) -> (bool, bool) {
        let pulses = f2i(u2f(self.clock_at_tick.wrapping_sub(self.origin)) / self.pulse);
        self.phase = i_mod(pulses, PHASE_CYCLE);
        let moved = self.phase != self.last_phase;
        let mut beat_moved = false;
        if moved {
            self.beat = i_mod(i_div(self.phase, PULSES_PER_BEAT), 4) as u8;
            beat_moved = self.beat != self.last_beat;
        }
        self.last_phase = self.phase;
        self.last_beat = self.beat;
        (moved, beat_moved)
    }

    /// The tail of FUN_080DA01E.
    fn update_scaled_period(&mut self) {
        self.scaled_period = u2f(self.period) * self.multiplier;
        self.scaled_period_ms = self.scaled_period / 48.0;
    }

    /// FUN_080E06B4 (mode-tick case 0): on a step boundary, the step index.
    fn step_clock(&mut self) {
        if i_mod(self.phase, self.divider) == 0 {
            self.step = i_mod(i_div(self.phase, self.divider), self.steps);
        }
    }

    /// FUN_080E087C, which every preset apply calls: the engine's tempo lengths from one step
    /// period (`pulse × 24 × multiplier`) and every voice's repeat interval from
    /// `period × multiplier`, after its module-enable requests (FUN_11A01742 on the looper and
    /// the engine; the main process applies them at its next block, Task 15; the looper's is
    /// not modelled, Plan 6).
    pub fn sync_engine(&self, e: &mut GrainEngine) {
        e.enable_request = 1;
        e.set_tempo_length(self.pulse * 24.0 * self.multiplier);
        e.set_interval_all(f2i(u2f(self.period) * self.multiplier));
    }
}

/// The voice governor's state (re/findings/control-tick.md §2.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Governor {
    /// The load score of the last mode tick, 0..=8 [0x0800D44C].
    pub load: i32,
    /// The preset's maximum voice index (MOSAIC 10) [0x0800D450]; the budget is at most one
    /// more.
    pub max_index: i32,
}

impl Default for Governor {
    fn default() -> Self {
        Self::new()
    }
}

impl Governor {
    pub const fn new() -> Self {
        Self {
            load: 0,
            max_index: 11,
        }
    }
}

/// The looper-speed glide inside the governor: the speed the looper is moved to, gliding toward
/// the Looper speed knob (app+0x4798), handed to the looper every second step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LooperSpeedGlide {
    /// The gliding speed [0x0800D58C].
    pub value: f32,
    /// Steps since the looper was last updated [0x11802DA8].
    pub ticks: i32,
    /// The looper's speed as it reads back (looper+0x214, a 40-bit value; exact for the
    /// knob's speeds). The looper's own update (its filter cutoff) is Plan 6's.
    pub speed: f32,
}

impl Default for LooperSpeedGlide {
    fn default() -> Self {
        Self::new()
    }
}

impl LooperSpeedGlide {
    pub const fn new() -> Self {
        Self {
            value: 1.0,
            ticks: 0,
            speed: 1.0,
        }
    }

    /// One glide step toward `target`.
    fn step(&mut self, target: f32) {
        let v = self.value;
        self.value = if v < target {
            let up = v * GLIDE_UP + GLIDE_OFFSET;
            if target < up {
                target
            } else {
                up
            }
        } else if target < v {
            let down = GLIDE_DOWN * v - GLIDE_OFFSET;
            if down < target {
                target
            } else {
                down
            }
        } else {
            v
        };
        self.ticks += 1;
        if self.ticks == GLIDE_APPLY {
            self.speed = self.value;
            self.ticks = 0;
        }
    }
}

/// The looper's state as the governor reads it (Plan 6 drives it; clear while the looper is
/// off).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LooperFlags {
    /// Looper bytes +0x32D, +0x32E, +0x32F (0x0800C7AD..AF: recording / playing states).
    pub flags: [bool; 3],
    /// The looper mode app+0x67C (2 with flag 0 adds 3 to the load).
    pub mode: i32,
}

/// The reverb's mode-change and fade sequence FUN_080D70DE (re/findings/control-tick.md §2.8).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbSequence {
    /// State 0..=6 [app+0x33C] and its copy from the last run [app+0x340].
    pub state: i32,
    pub prev: i32,
    /// Mode-change progress: 1 fading out, 2 waiting, 0 [app+0x24C].
    pub phase: i32,
    /// Sample clock of the last mode-change event [app+0x250].
    pub since: u32,
    /// The reverb mode requested, 0..=3 [app+0x4B1C, a float].
    pub requested: u8,
    /// The trails fade-out step (state 5) [app+0x670].
    pub trails_step: f32,
}

impl Default for ReverbSequence {
    fn default() -> Self {
        Self::new()
    }
}

impl ReverbSequence {
    pub const fn new() -> Self {
        Self {
            state: 0,
            prev: 0,
            phase: 0,
            since: 0,
            requested: 2,
            trails_step: TRAILS_STEP,
        }
    }

    /// FUN_080DBEB4: go to `state`.
    pub fn set_state(&mut self, state: i32, reverb: &mut Reverb) {
        if self.state != 2 && state == 2 {
            self.phase = 1;
        }
        self.state = state;
        if state != self.prev {
            reverb.faded_in = false;
        }
    }

    /// FUN_080DC3B2: reverb mode `mode` (clamped to 3) requested at sample clock `clock`; a
    /// change starts the sequence's state 2 once the clock has passed one second.
    pub fn request_mode(&mut self, mode: u8, clock: u32, reverb: &mut Reverb) {
        let mode = mode.min(3);
        if mode == self.requested {
            return;
        }
        self.requested = mode;
        if clock > SEQUENCE_START {
            self.phase = 1;
            self.set_state(2, reverb);
        }
    }

    /// FUN_080D70DE, once per mode-tick call.
    pub fn tick(&mut self, clock: u32, reverb: &mut Reverb, gains: &mut Gains) {
        self.prev = self.state;
        match self.state {
            0 => {
                if !reverb.faded_in {
                    reverb.fade_out(FADE_SLOW, gains);
                }
            }
            1 => {
                if !reverb.faded_in {
                    reverb.fade_in(FADE_FAST, gains);
                }
            }
            2 => {
                if clock <= SEQUENCE_START {
                    return;
                }
                if self.phase == 1 {
                    reverb.fading_out = true;
                } else if self.phase == 2 && elapsed(clock, self.since) > MODE_SETTLE {
                    self.phase = 0;
                    reverb.fade_in_pending = true;
                    self.since = clock;
                }
                if !reverb.fading_out {
                    if reverb.fade_in_pending && elapsed(clock, self.since) > MODE_WAIT {
                        reverb.fade_in(FADE_IN_MODE, gains);
                        if reverb.faded_in {
                            self.prev = 1;
                            self.state = 1;
                        }
                    }
                } else {
                    reverb.fade_out(FADE_SLOW, gains);
                    if !reverb.fading_out {
                        self.since = clock;
                        self.phase = 2;
                        reverb.faded_in = false;
                        reverb.set_mode(self.requested, gains);
                    }
                }
            }
            3 | 5 => {
                let step = if self.state == 3 {
                    FADE_FAST
                } else {
                    self.trails_step
                };
                reverb.fade_out(step, gains);
                if reverb.faded_in {
                    self.prev = 0;
                    self.state = 0;
                }
            }
            4 | 6 => {
                reverb.fade_in(FADE_SLOW, gains);
                if reverb.faded_in {
                    self.prev = 1;
                    self.state = 1;
                }
            }
            _ => {}
        }
    }
}

/// The modules the tick reads and writes, lent for one call.
pub struct TickModules<'a> {
    /// The grain engine: its voice budget, active-voice count, launchers and requests.
    pub engine: &'a mut GrainEngine,
    pub gains: &'a mut Gains,
    pub reverb: &'a mut Reverb,
    /// The global pitch modulation (audio obj+0x238), which the Mod depth drives.
    pub pitch_mod: &'a mut PitchMod,
    /// The global resonant filter (audio obj+0x1190), which the cutoff glide drives.
    pub filter: &'a mut ResonantFilter,
    /// The knob targets the tick follows: `filter_cutoff`, `mod_depth` (clamped in place when
    /// applied) and `looper_speed`.
    pub knobs: &'a mut KnobTargets,
}

/// The control-tick state the preset layer reads and writes, lent for one call.
pub struct LayerClock<'a> {
    pub clock: &'a mut Clock,
    /// The preset applies write the maximum voice index (0x0800D450).
    pub governor: &'a mut Governor,
    /// The Hold sampler: engaged (app+0x58, `hold.on`), and its setter for the preset load's
    /// release.
    pub hold: &'a mut HoldControl,
    pub looper: LooperFlags,
}

/// The preset layer's places in the mode tick (Task 14, `crate::presets::ProgramLayer`). Both
/// do nothing by default.
pub trait PresetLayer {
    /// The start of every mode-tick call (FUN_080DED5C's first step: the normal-mode entry on
    /// the very first call, Task 15).
    fn mode_tick_start(&mut self, _c: &mut LayerClock<'_>, _m: &mut TickModules<'_>) {}
    /// The pending preset load check (FUN_080DD626) in every mode-tick call's preamble.
    fn pending_load(&mut self, _c: &mut LayerClock<'_>, _m: &mut TickModules<'_>) {}
    /// FUN_080D6C96 in mode-tick case 2 (once per tick): the pending apply, the onset trigger
    /// and the preset's per-tick callback.
    fn control_tick(&mut self, _c: &mut LayerClock<'_>, _m: &mut TickModules<'_>) {}
    /// Mode-tick case 3 (a subdivision change): the second LFO follows the step period
    /// (FUN_080C0E48, Task 15).
    fn tempo_sync(&mut self, _c: &mut LayerClock<'_>, _m: &mut TickModules<'_>) {}
}

/// No preset layer.
impl PresetLayer for () {}

/// What one block's [`ControlClock::block`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickEvents {
    /// The 1 ms tick ran.
    pub tick: bool,
    /// The step index, when it differs from the one last reported.
    pub step: Option<u32>,
    /// The engine's voice budget after the block.
    pub budget: i32,
}

/// The control layer's clock and 1 ms tick.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlClock {
    pub clock: Clock,
    pub governor: Governor,
    pub looper_glide: LooperSpeedGlide,
    pub looper: LooperFlags,
    /// The Mod depth step (Task 8).
    pub depth: DepthControl,
    /// The Filter cutoff glide (Task 7).
    pub cutoff: CutoffGlide,
    pub reverb: ReverbSequence,
    /// The Hold sampler (app+0x58 and its setter FUN_080D7BE0): while it is engaged the clock
    /// wrap keeps the engine's onset and launcher state.
    pub hold: HoldControl,
    /// Reverse (app+0x47D0 and its setter FUN_080DB372) with its LED, whose animation takes
    /// the Hold LED's draws while it is the newer one.
    pub reverse: ReverseControl,
    /// The timer ticks since the last UI update, 0..11 [0x08012148]: the UI update (the Hold
    /// LED's steps) runs on the tick that finds it 0.
    pub ui_ticks: u32,
    /// The step index last reported in [`TickEvents::step`].
    reported_step: i32,
}

impl Default for ControlClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlClock {
    /// Power-on state (re/findings/control-tick.md §3).
    pub fn new() -> Self {
        Self {
            clock: Clock::new(),
            governor: Governor::new(),
            looper_glide: LooperSpeedGlide::new(),
            looper: LooperFlags::default(),
            depth: DepthControl::new(),
            cutoff: CutoffGlide::new(),
            reverb: ReverbSequence::new(),
            hold: HoldControl::new(),
            reverse: ReverseControl::new(),
            ui_ticks: 0,
            reported_step: 0,
        }
    }

    /// The step index last reported, so a decoded state reports only later changes.
    pub fn set_reported_step(&mut self, step: i32) {
        self.reported_step = step;
    }

    /// The preset's step count (its descriptor's), set when a preset loads.
    pub fn set_steps(&mut self, steps: u32) {
        self.clock.steps = steps.max(1) as i32;
    }

    /// The host tempo (BPM, clamped to [`MIN_BPM`]..[`MAX_BPM`]; non-finite ignored). A new
    /// beat period keeps the current pulse position, fraction included.
    pub fn set_tempo_bpm(&mut self, bpm: f64) {
        if !bpm.is_finite() {
            return;
        }
        let period = period_for_bpm(bpm);
        let c = &mut self.clock;
        if period == c.period {
            return;
        }
        let since = f64::from(c.clock_at_tick.wrapping_sub(c.origin));
        let pos = (since / f64::from(c.pulse)).rem_euclid(f64::from(PHASE_CYCLE));
        c.set_pulse(period);
        c.origin = c
            .clock_at_tick
            .wrapping_sub((pos * f64::from(c.pulse)).round() as u32);
    }

    /// Locks the phase to the host: `beat` (quarter notes) is the position of the next block's
    /// first sample. Pulse `24 × beat` (modulo 16 beats) is placed at the current sample clock,
    /// so step boundaries fall on the host's subdivision boundaries (beat 0 = step 0).
    pub fn align_to_beat(&mut self, beat: f64) {
        if !beat.is_finite() {
            return;
        }
        let c = &mut self.clock;
        let p = (beat * f64::from(PULSES_PER_BEAT)).rem_euclid(f64::from(PHASE_CYCLE));
        c.origin = c
            .sample_clock
            .wrapping_sub((p * f64::from(c.pulse)).round() as u32);
    }

    /// The host transport, once per block before [`Self::begin_block`] (`BlockContext`: the
    /// tempo, the beat at the block's first sample, playing). The tempo always follows the host
    /// ([`Self::set_tempo_bpm`]); while playing the phase is re-anchored to the host beat every
    /// block ([`Self::align_to_beat`]), so the integer beat period's rounding (up to 0.5 sample
    /// per beat) never accumulates; stopped, the clock runs on freely at the last tempo. From
    /// the first call on, the 30-minute sample-clock wrap keeps the phase.
    pub fn follow_host(&mut self, tempo_bpm: f64, beat: f64, playing: bool) {
        self.clock.host_driven = true;
        self.set_tempo_bpm(tempo_bpm);
        if playing {
            self.align_to_beat(beat);
        }
    }

    /// FUN_080DC3B2: the reverb mode the knobs ask for (`KnobTargets::reverb_mode`).
    pub fn request_reverb_mode(&mut self, mode: u8, reverb: &mut Reverb) {
        self.reverb
            .request_mode(mode, self.clock.sample_clock, reverb);
    }

    /// FUN_080DBEB4: the reverb sequence's state (the bypass/engage handlers, Task 15).
    pub fn set_reverb_state(&mut self, state: i32, reverb: &mut Reverb) {
        self.reverb.set_state(state, reverb);
    }

    /// FUN_080E087C: see [`Clock::sync_engine`].
    pub fn sync_engine(&self, e: &mut GrainEngine) {
        self.clock.sync_engine(e);
    }

    /// Before a block's audio: applies a change of subdivision (FUN_080DA472: the multiplier
    /// and step length, the phase restarted at pulse 0, with the mode ticks that runs), then
    /// advances the sample clock. Returns the sample clock the block's audio uses.
    pub fn begin_block(
        &mut self,
        sub: Subdivision,
        m: &mut TickModules<'_>,
        layer: &mut dyn PresetLayer,
    ) -> u32 {
        let s = subdivision_index(sub).min(SUBDIVISIONS - 1);
        if self.clock.subdivision != Some(s) {
            self.set_subdivision(s, m, layer);
        }
        self.clock.advance();
        self.clock.sample_clock
    }

    /// After a block's audio: the 1 ms tick when it is due (FUN_080E0BF0): the tempo clock
    /// with the mode tick, then on every 12th tick the UI update (only the Hold LED's steps
    /// reach the engine, [`crate::control::hold::HoldLed`], and the Reverse LED's animation
    /// decides when they draw, [`crate::control::reverse::ReverseLed`]).
    pub fn block(&mut self, m: &mut TickModules<'_>, layer: &mut dyn PresetLayer) -> TickEvents {
        let tick = self.clock.tick_due();
        if tick {
            self.tempo_clock(None, m, layer);
            if self.ui_ticks == 0 {
                // The UI's animation list in order: the Reverse LED (index 4) before the Hold
                // LED (index 32); the newer of the two gets the step handler.
                let clock = self.clock.sample_clock;
                let rival = self.reverse.led.ui_update(clock);
                self.hold.led.ui_update(clock, rival, m.engine);
            }
            self.ui_ticks = (self.ui_ticks + 1) % UI_TICKS;
        }
        let step = (self.clock.step != self.reported_step).then(|| {
            self.reported_step = self.clock.step;
            self.clock.step as u32
        });
        TickEvents {
            tick,
            step,
            budget: m.engine.voice_budget,
        }
    }

    /// FUN_080DA472 for a changed subdivision.
    fn set_subdivision(&mut self, s: u8, m: &mut TickModules<'_>, layer: &mut dyn PresetLayer) {
        self.clock.multiplier = multiplier(s);
        self.clock.divider = divider(s);
        let period = self.clock.period;
        self.tempo_clock(Some(period), m, layer);
        self.clock.subdivision = Some(s);
    }

    /// FUN_080DA01E on the internal clock: `restart = None` is the timer's run (kind 4),
    /// `Some(period)` the subdivision setter's (kind 2: FUN_080D7734 mode 2 first).
    fn tempo_clock(
        &mut self,
        restart: Option<u32>,
        m: &mut TickModules<'_>,
        layer: &mut dyn PresetLayer,
    ) {
        self.clock.clock_at_tick = self.clock.sample_clock;
        if let Some(period) = restart {
            self.clock.restart_period(period);
        }
        let (moved, beat_moved) = self.clock.update_phase();
        if beat_moved {
            self.mode_tick(1, m, layer);
        }
        if moved {
            self.mode_tick(0, m, layer);
        }
        if restart.is_none() {
            self.mode_tick(2, m, layer);
            self.clock.ticks = self.clock.ticks.wrapping_add(1);
        } else {
            self.mode_tick(3, m, layer);
            self.mode_tick(1, m, layer);
        }
        self.clock.update_scaled_period();
    }

    /// One call of the normal-mode tick FUN_080DED5C: the preamble, then `case`.
    fn mode_tick(&mut self, case: u8, m: &mut TickModules<'_>, layer: &mut dyn PresetLayer) {
        layer.mode_tick_start(&mut self.layer_clock(), m);
        self.reverb.tick(self.clock.sample_clock, m.reverb, m.gains);
        if self.clock.wrapped {
            if !self.hold.on {
                m.engine.request_clear_trigger_times();
                m.engine.request_clear_onsets();
                for l in &mut m.engine.launchers {
                    *l = Launcher::default();
                }
            }
            self.clock.wrapped = false;
        }
        layer.pending_load(&mut self.layer_clock(), m);
        m.reverb
            .follow_mod_depth(self.depth.applied, m.gains.reverb_mode);
        self.govern(m);
        if self.clock.startup {
            self.startup_tick(m);
            return;
        }
        match case {
            0 => self.clock.step_clock(),
            2 => {
                layer.control_tick(&mut self.layer_clock(), m);
                self.cutoff.tick(m.knobs.filter_cutoff, m.filter);
            }
            // 3: the second LFO's period (the engine delay's tempo sync is off in MOSAIC, and
            // the tap history is not modelled: re/findings/control-tick.md §2.6).
            3 => layer.tempo_sync(&mut self.layer_clock(), m),
            // 1: the looper's beat sync (Plan 6).
            _ => {}
        }
    }

    /// The start-up phase's end of the mode tick (FUN_080DED5C, after the governor), which
    /// replaces the case: every call requests the onsets cleared; the first call at or after
    /// [`STARTUP_END`] unmutes, fades the effect path in, starts the reverb sequence (state 2)
    /// and ends the phase. (Its knob reset FUN_080D5D42, which makes the next pot scan read
    /// every knob, is the engine's boot; the looper's request is Plan 6's.)
    fn startup_tick(&mut self, m: &mut TickModules<'_>) {
        m.engine.request_clear_onsets();
        if self.clock.sample_clock < STARTUP_END {
            return;
        }
        m.gains.set_muted(false);
        m.gains.engine_in.set(i32::MAX, STARTUP_RAMP);
        m.gains.engine_out.set(i32::MAX, STARTUP_RAMP);
        m.gains.fx_out.set(i32::MAX, STARTUP_RAMP);
        m.engine.set_fade(false, STARTUP_FADE);
        self.set_reverb_state(2, m.reverb);
        self.clock.startup = false;
    }

    /// What the preset layer sees of the tick's state.
    fn layer_clock(&mut self) -> LayerClock<'_> {
        LayerClock {
            clock: &mut self.clock,
            governor: &mut self.governor,
            hold: &mut self.hold,
            looper: self.looper,
        }
    }

    /// The voice governor (re/findings/control-tick.md §2.7), with the depth step inside it.
    fn govern(&mut self, m: &mut TickModules<'_>) {
        let e = &mut *m.engine;
        let mut load = 0;
        let target = m.knobs.looper_speed;
        if self.looper_glide.speed == target && !self.clock.startup {
            if self.looper_glide.speed.to_bits() != 1.0f32.to_bits()
                && self.looper.flags[0]
                && load < 4
            {
                load += 4;
            }
        } else {
            load += 4;
            if e.active_voices <= e.voice_budget {
                self.looper_glide.step(target);
            }
        }
        if self.looper.mode == 2 && self.looper.flags[0] {
            load += 3;
        }
        if FAST_STEP >= self.clock.scaled_period {
            load += 2;
        }
        if self.depth.applied != m.knobs.mod_depth || self.clock.startup {
            load += 1;
            let under = e.under_budget();
            self.depth.step(&mut m.knobs.mod_depth, under, m.pitch_mod);
        }
        load += 2;
        if self.looper.flags.iter().any(|&f| f) {
            load += 2;
        }
        load = load.min(LOAD_CAP);
        self.governor.load = load;
        e.voice_budget = (LOAD_BASE - load).min(self.governor.max_index + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdivision_tables() {
        let m: Vec<f32> = (0..6).map(multiplier).collect();
        assert_eq!(m, [4.0, 2.0, 1.0, 0.5, 0.25, 0.125]);
        let d: Vec<i32> = (0..6).map(divider).collect();
        assert_eq!(d, [96, 48, 24, 12, 6, 3]);
        assert!(d.iter().all(|&d| PHASE_CYCLE % d == 0));
    }

    #[test]
    fn host_tempo_periods() {
        assert_eq!(period_for_bpm(120.0), DEFAULT_PERIOD);
        assert_eq!(period_for_bpm(20.0), 144_000);
        assert_eq!(period_for_bpm(300.0), 9600);
        assert_eq!(period_for_bpm(5.0), 144_000);
        assert_eq!(period_for_bpm(1000.0), 9600);
    }

    #[test]
    fn elapsed_wraps() {
        assert_eq!(elapsed(100, 40), 60);
        assert_eq!(elapsed(10, CLOCK_WRAP - 6), 16);
    }

    #[test]
    fn clock_wraps_to_zero() {
        let mut c = Clock::new();
        c.sample_clock = CLOCK_WRAP;
        c.advance();
        assert_eq!(c.sample_clock, 0);
        assert!(c.wrapped);
        assert!(c.tick_due());
    }
}

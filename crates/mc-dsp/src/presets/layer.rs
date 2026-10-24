//! The program layer (re/findings/preset-mosaic.md §2): the preset change sequence and the
//! per-tick preset callback, at their places in the control tick ([`PresetLayer`]).
//!
//! A preset change runs in three parts, as in the firmware:
//! 1. [`ProgramLayer::request`] (FUN_080DF6FC → FUN_080D7058, from a Program Change or the
//!    selector): marks the change pending, fades the engine's input and output gains to 0
//!    (step 0x51EB85), releases every voice over 400 ms and fades the engine out;
//! 2. the pending-load check in every mode-tick call ([`PresetLayer::pending_load`]): once 12 000
//!    samples have passed and the fades are done (or 96 000 samples have passed),
//!    FUN_080DD626: the common preset load FUN_080DCE78 (control state reset, descriptor
//!    selected, apply pending) and the fades back in;
//! 3. the next tick's FUN_080D6C96 ([`PresetLayer::control_tick`]) runs the apply, then the
//!    onset trigger and the per-tick callback the apply registered.

use super::control::PresetControl;
use super::{program_for, Mosaic, PresetId, PresetProgram, ProgramCtx, DESCRIPTOR_STEPS};
use crate::chain::gains::Gains;
use crate::control::tick::{Clock, LayerClock, PresetLayer, TickModules};
use crate::fixed::Fr32;
use crate::idioms::elapsed;
use crate::rom::f2u;
use crate::voice::GrainEngine;
use crate::{Effect, FACTORY_COUNT, PRESET_COUNT};

/// "No preset change pending" (app+0x324).
pub const NO_CHANGE: u32 = 0x472;
/// The gain fade of a preset change: out at 0x51EB85 per sample (0.0025, 400 samples), back in
/// at 0x28F5C3 (0.00125).
const GAIN_FADE_OUT: Fr32 = 0x51_EB85;
const GAIN_FADE_IN: Fr32 = 0x28_F5C3;
const UNITY: Fr32 = 0x7FFF_FFFF;
/// The engine fade steps (0x080040E0 / 0x080040E4: 0.0025 out, 0.000625 in).
const ENGINE_FADE_OUT: Fr32 = 0x51_EB85;
const ENGINE_FADE_IN: Fr32 = 0x14_7AE1;
/// Voices release over 400 ms when a change starts.
const RELEASE_MS: f32 = 400.0;
/// The load waits at least this long after the request (samples of app+0x1C) ...
const LOAD_WAIT: u32 = 12_000;
/// ... and for the fades, at most this long (sample clock).
const LOAD_TIMEOUT: i32 = 0x1_7701;
/// FUN_080DCE78's reset values: the level smoothing (0x3DAC0831), the onset detector's times,
/// the first LFO (triangle, depth 1, 5 Hz at the 1 ms tick).
const SMOOTHING: f32 = 0.084;
const DETECTOR_TIME: f32 = 100.0;
const LFO_MODE: u32 = 2;
const LFO_HZ: f32 = 5.0;
/// An out-of-range preset index selects MOSAIC A (FUN_080DF6FC).
const DEFAULT_PRESET: u8 = 20;
/// The second LFO's beats per period in the tempo sync (app+0x668, a constant 1.0).
const LFO2_BEATS: f32 = 1.0;
const MOSAIC: u8 = 20;

/// The program layer: the preset programs (allocated here, one per effect), the preset change
/// state, and the per-tick callback's control state.
pub struct ProgramLayer {
    /// The application-object state of FUN_080D6C96 and the step code's helpers.
    pub control: PresetControl,
    /// The onset level of the last block (the audio side's 0x08004ED8, the envelope
    /// follower's level), read by the next tick. The engine sets it after each block.
    pub onset_level: Fr32,
    /// The preset whose state is loaded [app+0x240].
    pub loaded: u32,
    /// The descriptor selected [byte app+0x310] and its apply pending [byte app+0x311].
    pub selected: u8,
    pub apply_pending: bool,
    /// The preset whose per-tick callback is registered (app+0xB8C), if its program is ported.
    pub callback: Option<PresetId>,
    /// A change is in progress [byte app+0x335]: the per-tick callback is off meanwhile.
    pub change_pending: bool,
    /// The preset to load, or [`NO_CHANGE`] [app+0x324]; its copy [app+0x32C]; the
    /// app+0x1C clock of the request [app+0x330].
    pub pending: u32,
    pub requested: u32,
    pub request_time: u32,
    /// Reload even the loaded preset [byte app+0x334].
    pub reload: bool,
    /// The per-tick apply is enabled [byte app+0x322] (1 after the boot).
    pub enabled: bool,
    /// The normal mode has been initialised [byte app+0xBB5]: 0 in the application
    /// constructor, 1 from the end of the first normal-mode entry FUN_080DE74E (0x080DEA50)
    /// on, so 1 for the rest of the run (the port starts at 1). Not a saved setting. While it
    /// is set, loading a factory preset with Hold off calls the Hold setter with "off" again
    /// (FUN_080D7BE0(app, 0)).
    pub normal_mode_ready: bool,
    /// A preset load ran FUN_080DCE78's step 11 (the audio object's band filters obj+0x1700
    /// and +0x173C bypassed, bandwidth 1.0), which the engine applies before its next block
    /// (the filters are the chain's); not a firmware field.
    pub chain_filters_reset: bool,
    programs: Vec<Option<Box<dyn PresetProgram>>>,
}

impl Default for ProgramLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgramLayer {
    /// Allocates every ported program (here, not in the audio path). The change state is the
    /// application object's constructor's (nothing loaded, no callback); the boot then loads
    /// MOSAIC A (Task 15: [`ProgramLayer::request`] of preset 20).
    pub fn new() -> Self {
        let programs = (0..Effect::ALL.len() as u8)
            .map(|e| program_for(PresetId(4 * e)))
            .collect();
        Self {
            control: PresetControl::new(),
            onset_level: 0,
            loaded: 0,
            selected: 0,
            apply_pending: false,
            callback: None,
            change_pending: false,
            pending: NO_CHANGE,
            requested: 0,
            request_time: 0,
            reload: false,
            enabled: true,
            normal_mode_ready: true,
            chain_filters_reset: false,
            programs,
        }
    }

    /// The program of `preset`'s effect, if ported.
    pub fn program(&self, preset: PresetId) -> Option<&dyn PresetProgram> {
        let e = usize::from(preset.0 / 4);
        self.programs.get(e)?.as_deref()
    }

    /// The program of `preset`'s effect, if ported, to inspect or restore its state.
    pub fn program_mut(&mut self, preset: PresetId) -> Option<&mut (dyn PresetProgram + 'static)> {
        let e = usize::from(preset.0 / 4);
        self.programs.get_mut(e)?.as_deref_mut()
    }

    /// The MOSAIC program (its state is shared by presets 20–23).
    pub fn mosaic_mut(&mut self) -> &mut Mosaic {
        self.program_mut(PresetId(MOSAIC))
            .and_then(|p| p.as_any_mut().downcast_mut())
            .expect("MOSAIC is ported")
    }

    /// The preset selection FUN_080DF6FC (a Program Change, `from_midi`, or the selector):
    /// an index above 59 selects MOSAIC A; a Program Change also forces a reload of the loaded
    /// preset; unless a change is already in progress, FUN_080D7058 starts the change: marks it
    /// pending, fades the engine's input and output gains to 0, releases every voice over 400
    /// ms and fades the engine out. (The selector's list remap of indices below 24, its UI
    /// and its two lock flags app+0x320 / app+0xB9 are not modelled.)
    pub fn request(
        &mut self,
        preset: u8,
        from_midi: bool,
        clock: &Clock,
        e: &mut GrainEngine,
        g: &mut Gains,
    ) {
        if from_midi {
            self.reload = true;
        }
        let idx = u32::from(if preset >= PRESET_COUNT {
            DEFAULT_PRESET
        } else {
            preset
        });
        if !self.change_pending {
            self.change_pending = true;
            self.pending = idx;
            self.request_time = clock.clock_at_tick;
            g.engine_in.set(0, GAIN_FADE_OUT);
            g.engine_out.set(0, GAIN_FADE_OUT);
            e.release_all(RELEASE_MS);
            e.set_fade(true, ENGINE_FADE_OUT);
        }
        self.requested = idx;
    }

    /// FUN_080DD626: the load and the fades back in.
    fn load(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        self.select(self.requested, c, m.engine);
        self.pending = NO_CHANGE;
        self.change_pending = false;
        if !c.hold.on {
            m.engine.request_clear_onsets();
        }
        m.engine.set_fade(false, ENGINE_FADE_IN);
        m.gains.engine_in.set(UNITY, GAIN_FADE_IN);
        m.gains.engine_out.set(UNITY, GAIN_FADE_IN);
    }

    /// FUN_080DCE78 (the parts the engine and the control state see): a new preset (or a
    /// forced reload) resets the control state; a factory preset selects its descriptor, whose
    /// apply then runs on the next tick; a user preset runs no program.
    fn select(&mut self, idx: u32, c: &mut LayerClock<'_>, e: &mut GrainEngine) {
        if idx == self.loaded && !self.reload {
            return;
        }
        let k = &mut self.control;
        k.step_mult = 1.0;
        e.delay.clear = 1;
        self.reload = false;
        k.smoothing = SMOOTHING;
        for env in &mut k.envelopes {
            env.mode = 1;
            env.keep = false;
        }
        let lfo = &mut k.lfos[0];
        lfo.mode = LFO_MODE;
        lfo.depth = 1.0;
        lfo.rate = 1.0 / (1000.0 / LFO_HZ);
        k.detector.coefs.set_attack(DETECTOR_TIME);
        k.detector.coefs.set_release(DETECTOR_TIME);
        self.chain_filters_reset = true;
        self.loaded = idx;
        if idx < u32::from(FACTORY_COUNT) {
            if self.normal_mode_ready && !c.hold.on {
                // FUN_080D7BE0(app, 0): the engine's Hold off and the LED's stop.
                c.hold.release(e, c.clock.sample_clock);
            }
            self.selected = idx as u8;
            self.apply_pending = true;
            c.clock.steps = i32::from(DESCRIPTOR_STEPS[idx as usize]);
        } else {
            // A user preset: the firmware loads the stored preset's effect from the SD card
            // (not modelled). The port runs no program for it, so the shared chain plays with
            // the grain engine silent: neither the previous program's callback nor a factory
            // apply still deferred (a load in a subdivision change's mode ticks) may run.
            self.callback = None;
            self.apply_pending = false;
        }
    }

    /// The apply half of FUN_080D6C96 (FUN_080E0734): the selected preset's apply, if one is
    /// pending; it registers the program's per-tick callback.
    pub fn apply_pending_preset(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        if self.change_pending || !self.enabled || !self.apply_pending {
            return;
        }
        self.apply_now(PresetId(self.selected), c, m);
        self.apply_pending = false;
    }

    /// `preset`'s apply, now, outside the change sequence (the boot's normal-mode entry calls
    /// MOSAIC A's apply directly, re/findings/engine.md §3): registers its per-tick callback,
    /// or none if its program is not ported.
    pub fn apply_now(&mut self, p: PresetId, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        let e = usize::from(p.0 / 4);
        self.callback = None;
        if let Some(prog) = self.programs.get_mut(e).and_then(|p| p.as_deref_mut()) {
            let mut ctx = ProgramCtx {
                engine: &mut *m.engine,
                clock: &*c.clock,
                governor: &mut *c.governor,
                hold: c.hold.on,
                looper: &c.looper,
                knobs: &*m.knobs,
                gains: &*m.gains,
                control: &mut self.control,
            };
            prog.apply(p, &mut ctx);
            self.callback = Some(p);
        }
    }

    /// The middle of FUN_080D6C96: the generators, the level tracking and onset trigger, and
    /// the registered per-tick callback.
    pub fn run_callback(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        if self.change_pending {
            return;
        }
        let clock = c.clock.sample_clock;
        let trigger = self.control.track(self.onset_level, clock, m.engine);
        if let Some(p) = self.callback {
            let e = usize::from(p.0 / 4);
            if let Some(prog) = self.programs.get_mut(e).and_then(|p| p.as_deref_mut()) {
                let mut ctx = ProgramCtx {
                    engine: &mut *m.engine,
                    clock: &*c.clock,
                    governor: &mut *c.governor,
                    hold: c.hold.on,
                    looper: &c.looper,
                    knobs: &*m.knobs,
                    gains: &*m.gains,
                    control: &mut self.control,
                };
                prog.control_tick(trigger, &mut ctx);
            }
        }
    }

    /// The tail of FUN_080D6C96: the level history.
    pub fn finish_tick(&mut self) {
        if !self.change_pending {
            self.control.update_history();
        }
    }
}

impl PresetLayer for ProgramLayer {
    /// The pending-load check of the mode-tick preamble (FUN_080DED5C → FUN_080DD626).
    fn pending_load(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        if self.pending == NO_CHANGE
            || c.clock.clock_at_tick.wrapping_sub(self.request_time) <= LOAD_WAIT
        {
            return;
        }
        let fading = m.gains.engine_out.value != 0 || m.engine.gain != 0;
        if fading && (elapsed(c.clock.sample_clock, self.request_time) as i32) < LOAD_TIMEOUT {
            return;
        }
        self.load(c, m);
    }

    fn control_tick(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        self.apply_pending_preset(c, m);
        self.run_callback(c, m);
        self.finish_tick();
    }

    /// Mode-tick case 3: the second LFO (app+0x640) to one step period, `f2u(scaled_period)`
    /// samples over app+0x668 (1.0) beats.
    fn tempo_sync(&mut self, c: &mut LayerClock<'_>, _m: &mut TickModules<'_>) {
        self.control.lfos[1].set_period(LFO2_BEATS, f2u(c.clock.scaled_period));
    }
}

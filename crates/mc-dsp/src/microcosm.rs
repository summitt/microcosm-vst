//! The whole engine: every ported stage composed in the order of the firmware's main block
//! process FUN_11A02F48 (spec: `re/findings/engine.md`), driven by the control layer
//! ([`ControlClock`], [`ProgramLayer`], [`KnobLayer`]).
//!
//! One 16-sample block, as the firmware runs it:
//! 1. the controls that changed since the last block (the firmware's MIDI handler runs between
//!    blocks): knob curves and their setters, a preset change;
//! 2. [`ControlClock::follow_host`] and [`ControlClock::begin_block`] (subdivision, sample clock);
//! 3. the main block process: mute fade, module enable
//!    requests, relay, gain ramps, input, band filter, envelope, effect send, the grain-engine
//!    input filter, the grain engine, the engine-out gain, the pitch modulation, the post
//!    filter, the reverb with the Space levels, the resonant filter, the wet gain and clamp,
//!    the looper's places, the effect output gain, dry plus wet, the output clamp;
//! 4. the onset level to the program layer, then [`ControlClock::block`] (the 1 ms tick with
//!    the preset load and the preset's per-tick program).
//!
//! Hold and Reverse are the firmware's: `ControlState::hold` and `ControlState::reverse` reach
//! their setters ([`crate::control::hold::HoldControl`],
//! [`crate::control::reverse::ReverseControl`]) through [`MicrocosmEngine::apply_controls`].
//! The looper (Plan 6) is not ported: its controls are ignored and the engine runs its "off"
//! paths, the firmware's power-on state.
//!
//! Channels: the firmware's `L` is the channel of the second codec word (its mono input, obj+
//! 0x9CC), `R` the first word's (obj+0xA0C). The DAW's left channel is the firmware's `L`
//! (the second word) and its right channel the firmware's `R`, in and out. In the firmware's
//! power-on input mode (mono) only the DAW's left input is heard, on both outputs.

use crate::chain::band_filter::BandFilter;
use crate::chain::envelope::EnvelopeFollower;
use crate::chain::gains::Gains;
use crate::chain::input::{f32_to_word, word_to_f32, InputStage, DRY_LATENCY};
use crate::chain::lowpass::ResonantFilter;
use crate::chain::pitch_mod::PitchMod;
use crate::chain::reverb::Reverb;
use crate::control::knobs::{filter_cutoff, knob_curve, shape_code};
use crate::control::knobs::{KnobLayer, KnobTargets};
use crate::control::tick::{ControlClock, LayerClock, PresetLayer, TickModules};
use crate::controls::ControlState;
use crate::engine::{Actions, BlockContext, Engine, EngineStatus, LooperState};
use crate::fixed::{add_sat, mul_fr_t, Fr32};
use crate::presets::{PresetId, ProgramLayer, DESCRIPTOR_STEPS};
use crate::rom::{f2i, i2f, vecsmlt_fr32, vecvmlt_fr32};
use crate::voice::GrainEngine;
use crate::BLOCK;

/// Whether `preset` has a ported program (MOSAIC A–D, 20–23; the presets
/// [`crate::presets::program_for`] has a program for). Every other preset, user slots included,
/// runs the shared chain with the grain engine silent.
pub fn is_ported(preset: PresetId) -> bool {
    matches!(preset.0, 20..=23)
}

/// The sample counter obj+0x234 wraps here (the sample clock's 30 minutes).
const COUNTER_WRAP: u32 = crate::idioms::CLOCK_WRAP;
/// A relay switch settles for this many samples (obj+0x10F0 + 0x4B0).
const RELAY_SETTLE: u32 = 1200;
/// The mono-sum gain of input mode 5 (word 0x11902B60, written once at start-up): 0.5.
const MONO_SUM_GAIN: Fr32 = 0x4000_0000;
/// Input mode 5 sums the two outputs into `L` and silences `R`.
const INPUT_MODE_MONO_SUM: i32 = 5;

/// The looper routing bytes the main process reads (audio object; written by the looper
/// controls, Plan 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Routing {
    /// The looper before the effect (obj+0xFE0): its output joins the input.
    pub pre_fx_looper: bool,
    /// The looper after the effect (obj+0xFE1, 1 after the boot): it runs every block and its
    /// output, scaled by the loop level, joins the wet signal.
    pub post_fx_looper: bool,
    /// The looper's output joins the effect input (obj+0xFE4).
    pub looper_into_fx: bool,
    /// Skip the post filter obj+0x173C (obj+0xFE6); with [`Self::looper_into_fx`], also bypass
    /// the grain engine (its input goes on in place of its output).
    pub skip_post_filter: bool,
}

/// The bypass relay's settling timer (obj+0x10EC, +0x10F0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Relay {
    /// A relay switch is settling (obj+0x10EC).
    pub settling: bool,
    /// The sample counter when it switched (obj+0x10F0).
    pub since: u32,
}

/// Which buffer the effect signal after the grain engine is (the main process's pointer
/// obj+0xFD4), as far as it is state: the grain engine's output block, which the chain scales
/// and overwrites in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FxBuffer {
    /// The grain engine's output (engine+0x80, +0xC0).
    #[default]
    Engine,
    /// A copy of the input (engine bypassed) or the post filter's output: scratch.
    Scratch,
}

/// The Microcosm engine (see the module doc).
pub struct MicrocosmEngine {
    /// Input stage: codec words, negation, clamp, FIR, input mode (obj+0x50, +0xD0).
    pub input: InputStage,
    /// Band filter on the input, before the envelope follower (obj+0x164C).
    pub input_filter: BandFilter,
    /// Envelope follower; its level is the onset level of the preset's tick (obj+0x6F8..).
    pub envelope: EnvelopeFollower,
    /// Band filter on the grain engine's input (obj+0x1700).
    pub engine_filter: BandFilter,
    /// The grain engine (0x08006450).
    pub grain: Box<GrainEngine>,
    /// The global pitch modulation (obj+0x238).
    pub pitch_mod: PitchMod,
    /// Band filter after the pitch modulation (obj+0x173C).
    pub post_filter: BandFilter,
    /// The reverb (FUN_11A02C94 and its state).
    pub reverb: Box<Reverb>,
    /// The global resonant filter (obj+0x1190).
    pub filter: ResonantFilter,
    pub gains: Gains,
    /// Control tick, tempo, step clock and voice governor.
    pub clock: ControlClock,
    /// Preset change and the preset programs.
    pub layer: ProgramLayer,
    pub knob_layer: KnobLayer,
    pub knobs: KnobTargets,
    /// The controls applied (the next block applies what differs from these).
    pub controls: ControlState,
    /// The controls the host gave last (during the boot the knobs wait for the first pot scan).
    pub host: ControlState,
    pub routing: Routing,
    pub relay: Relay,
    /// Sample counter (obj+0x234; +1 per sample, wrapping at 86 400 000).
    pub sample_count: u32,
    pub fx_buffer: FxBuffer,
    /// The boot steps still to come ([`MicrocosmEngine::new`]).
    pub boot: Boot,
}

/// The firmware's start-up steps after power-on (re/findings/engine.md §3). The control tick
/// runs them: the normal-mode entry FUN_080DE74E at the first mode-tick call (the tick at clock
/// 0), the start-up phase (`Clock::startup`), the first pot scan, which reads every knob as
/// moved, and then the footswitch engage (the plugin is always engaged; the firmware boots
/// bypassed and mc-ref and the fixtures engage it with CC 102 right after the first pot scan).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Boot {
    /// The normal-mode entry is still to run.
    pub enter_mode: bool,
    /// The knobs have not been read yet: the next pot scan applies every knob.
    pub scan_pots: bool,
    /// Mode-tick case-2 calls since the last pot scan (0x11802D98; a scan when it passes 10).
    pub scan_count: u32,
    /// The engage is due before the next block.
    pub engage: bool,
}

/// The pot scan runs on the case-2 call after this many (FUN_080DED5C: every 11 ticks).
const POT_SCAN_EVERY: u32 = 10;
/// The engage handler sets the effect-path ramps only once the sample clock has passed 1 s
/// (FUN_080DBEEC).
const ENGAGE_GUARD: u32 = 48_000;
/// The engage handler's engine fade step (0x080040EC).
const ENGAGE_FADE: Fr32 = 0x8_3126;
/// The power-on beat period and pulse fields (the application object before the first tick;
/// the mode entry sets 24 000).
const POWER_ON_PERIOD: u32 = 500;
/// The power-on step length in pulses (app+0x30C, before any subdivision is applied).
const POWER_ON_DIVIDER: i32 = 6;
/// The looper mode the application constructor FUN_080DB666 sets (app+0x67C).
const POWER_ON_LOOPER_MODE: i32 = 3;
/// The power-on Shift-layer controls (the application constructor's targets): effect volume
/// 1.0 (app+0x4B34), mod rate 0 (app+0x4B28), reverb mode request 2 (app+0x4B1C).
const POWER_ON_FX_VOLUME: f32 = 1.0;

impl Default for MicrocosmEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MicrocosmEngine {
    /// The power-on state, then the firmware's first timer tick (at sample clock 0, before the
    /// first block; its normal-mode entry requests MOSAIC A, preset 20, and runs MOSAIC A's
    /// apply). The rest of the boot follows in the control tick as the blocks run: the
    /// start-up phase ends at clock 1008, the first pot scan reads the knobs at clock 1488
    /// (block 93) and the engage follows; the power-up load of preset 20 completes about 2 s
    /// in. Allocates every buffer (the record buffer, the delay lines).
    pub fn new() -> Self {
        let mut e = Self::power_on();
        let (clock, mut m, mut layer) = e.tick_parts();
        clock.block(&mut m, &mut layer);
        e
    }

    /// Every module as the firmware holds it when Init_Task has run (re/findings/engine.md
    /// §3): the constructors' states, the audio constructor's settings of the band filters,
    /// the global pitch modulation's depth 0 and rate 0.1, the application constructor's
    /// effect volume 1.0 (which re-applies the Mix law at 0), onset clear request, control
    /// targets and power-on tempo fields, the program layer disabled.
    fn power_on() -> Self {
        let mut pitch_mod = PitchMod::new();
        pitch_mod.set_depth(0.0);
        pitch_mod.set_rate_linear(0.1);
        let mut input_filter = BandFilter::new();
        input_filter.set_bandwidth(1.0);
        input_filter.set_lowpass(0.64);
        input_filter.set_highpass(0.5);
        let mut engine_filter = BandFilter::new();
        engine_filter.set_bandwidth(0.0);
        engine_filter.set_lowpass(0.0);
        engine_filter.set_highpass(0.0);
        let mut post_filter = BandFilter::new();
        post_filter.set_bandwidth(0.0);
        post_filter.set_lowpass(1.0);
        post_filter.set_highpass(0.0);
        let mut gains = Gains::new();
        gains.set_fx_volume(POWER_ON_FX_VOLUME);
        let mut grain = Box::new(GrainEngine::new());
        grain.request_clear_onsets();
        let knobs = KnobTargets {
            looper_speed: 1.0,
            fx_volume: POWER_ON_FX_VOLUME,
            reverb_mode: 2,
            ..KnobTargets::default()
        };
        let controls = ControlState {
            activity: 0.0,
            shape: 0.0,
            filter: 0.0,
            mix: 0.0,
            repeats: 0.0,
            space: 0.0,
            loop_level: 0.0,
            ..ControlState::default()
        };
        let mut clock = ControlClock::new();
        let c = &mut clock.clock;
        c.period = POWER_ON_PERIOD;
        c.pulse_samples = POWER_ON_PERIOD / 24;
        c.pulse = POWER_ON_PERIOD as f32 / 24.0;
        c.scaled_period = 0.0;
        c.scaled_period_ms = 0.0;
        c.divider = POWER_ON_DIVIDER;
        clock.looper.mode = POWER_ON_LOOPER_MODE;
        c.steps = i32::from(DESCRIPTOR_STEPS[0]);
        let mut layer = ProgramLayer::new();
        layer.enabled = false;
        layer.control.onsets_enabled = false;
        Self {
            input: InputStage::new(),
            input_filter,
            envelope: EnvelopeFollower::new(),
            engine_filter,
            grain,
            pitch_mod,
            post_filter,
            reverb: Box::new(Reverb::new()),
            filter: ResonantFilter::new(),
            gains,
            clock,
            layer,
            knob_layer: KnobLayer::new(),
            knobs,
            controls,
            host: controls,
            routing: Routing {
                post_fx_looper: true,
                ..Routing::default()
            },
            relay: Relay::default(),
            sample_count: 0,
            fx_buffer: FxBuffer::Scratch,
            boot: Boot {
                enter_mode: true,
                scan_pots: true,
                scan_count: 0,
                engage: false,
            },
        }
    }

    /// The controls that changed since the last block, through the knob curves to their
    /// setters (the firmware's knob and CC handlers), Hold (CC 48's setter FUN_080D7BE0),
    /// Reverse (CC 47's setter FUN_080DB372) and a preset change, in that order. Until the
    /// first pot scan the knobs keep their power-on values (the scan applies the host's). Only
    /// a change runs a setter: an unchanged Hold
    /// never re-arms the capture, as a repeated CC 48 = 127 would on the pedal, and an unchanged
    /// Reverse never restarts its LED (whose animation decides when the Hold LED draws). A Hold
    /// request while not engaged is dropped, as the firmware drops it ([`EngineStatus::hold`]
    /// says what is engaged); Reverse has no such gate.
    pub fn apply_controls(&mut self, c: &ControlState) {
        if self.boot.engage {
            self.boot.engage = false;
            self.engage();
        }
        self.host = *c;
        let mut c = *c;
        if self.boot.scan_pots {
            keep_knobs(&mut c, &self.controls);
        }
        if c == self.controls {
            return;
        }
        self.knob_layer.apply(&c, &self.controls, &mut self.knobs);
        self.drive_knobs();
        if c.hold != self.controls.hold {
            let engaged = self.layer.control.onsets_enabled;
            let clock = self.clock.clock.sample_clock;
            self.clock.hold.set(c.hold, engaged, &mut self.grain, clock);
        }
        if c.reverse != self.controls.reverse {
            let clock = self.clock.clock.sample_clock;
            self.clock
                .reverse
                .set(c.reverse, &mut self.grain, &mut self.layer, clock);
        }
        if c.preset != self.controls.preset {
            self.select_preset(c.preset);
        }
        self.controls = c;
    }

    /// The footswitch engage FUN_080DBEEC: onsets enabled, Hold released if it is on, the
    /// onsets cleared, engaged (FUN_11A01BCE); past the first second also the reverb sequence
    /// (state 6) and the effect path's ramps and the engine fade to unity. (The looper's
    /// request is Plan 6's.)
    pub fn engage(&mut self) {
        self.layer.control.onsets_enabled = true;
        if self.clock.hold.on {
            let clock = self.clock.clock.sample_clock;
            self.clock.hold.release(&mut self.grain, clock);
        }
        self.grain.request_clear_onsets();
        let g = &mut self.gains;
        g.relay_pending = true;
        g.engaged_out = true;
        g.engaged = true;
        if ENGAGE_GUARD < self.clock.clock.sample_clock {
            self.clock.set_reverb_state(6, &mut self.reverb);
            for r in [&mut g.engine_in, &mut g.engine_out, &mut g.fx_out] {
                r.set(i32::MAX, crate::chain::gains::STEP_FAST);
            }
            self.grain.set_fade(false, ENGAGE_FADE);
        }
    }

    /// Calls the setters of the knob targets that [`KnobLayer::apply`] marked changed.
    fn drive_knobs(&mut self) {
        let k = self.knobs;
        k.drive_gains(&mut self.gains);
        let ch = k.changed;
        if ch.shape {
            self.grain.set_window_all(u32::from(k.shape));
        }
        if ch.resonance {
            self.filter.set_resonance(k.resonance);
        }
        if ch.mod_rate {
            self.pitch_mod.set_rate(k.mod_rate);
        }
        if ch.reverb_mode {
            self.clock
                .request_reverb_mode(k.reverb_mode, &mut self.reverb);
        }
    }

    /// A preset change (a Program Change): the change sequence of the program layer. A
    /// user slot has no factory program: it runs the shared chain with the grain engine
    /// silent.
    pub fn select_preset(&mut self, preset: PresetId) {
        self.layer.request(
            preset.0,
            true,
            &self.clock.clock,
            &mut self.grain,
            &mut self.gains,
        );
        // The selection also shows the preset's variant on the UI, which the Hold LED reads.
        self.clock.hold.led.show_preset(self.layer.requested);
    }

    /// One block: controls, clock, the main block process on codec words (`[first, second]`
    /// per frame, 24-bit right-justified) and the control tick. Returns the output words.
    pub fn process_words(
        &mut self,
        words: &[[i32; 2]; BLOCK],
        ctx: &BlockContext,
        controls: &ControlState,
    ) -> [[i32; 2]; BLOCK] {
        self.apply_controls(controls);
        self.process_applied(words, ctx)
    }

    /// [`Self::process_words`] with the one-shot `actions` the engine models: after the control
    /// changes (the gap between two blocks), [`Actions::HOLD_RELEASE`] releases Hold.
    pub fn process_words_with(
        &mut self,
        words: &[[i32; 2]; BLOCK],
        ctx: &BlockContext,
        controls: &ControlState,
        actions: Actions,
    ) -> [[i32; 2]; BLOCK] {
        self.apply_controls(controls);
        if actions.contains(Actions::HOLD_RELEASE) {
            self.release_hold();
        }
        self.process_applied(words, ctx)
    }

    /// FUN_080D7BE0(app, 0) at the clock between blocks, the call the firmware's bypass
    /// FUN_080DC198 and "copy preset" FUN_080D999A make whether Hold is on or not. The last
    /// applied `ControlState::hold` is kept: Hold engages again on its next off→on edge.
    pub fn release_hold(&mut self) {
        let clock = self.clock.clock.sample_clock;
        self.clock.hold.release(&mut self.grain, clock);
    }

    /// [`Self::process_words`] once the controls are applied.
    fn process_applied(
        &mut self,
        words: &[[i32; 2]; BLOCK],
        ctx: &BlockContext,
    ) -> [[i32; 2]; BLOCK] {
        self.clock.follow_host(ctx.tempo_bpm, ctx.beat, ctx.playing);
        let clock = if self.boot.scan_pots {
            // No subdivision before the first pot scan reads the Time knob.
            self.clock.clock.advance();
            self.clock.clock.sample_clock
        } else {
            let sub = self.controls.subdivision;
            let (clock, mut m, mut layer) = self.tick_parts();
            clock.begin_block(sub, &mut m, &mut layer)
        };
        self.reset_chain_filters();
        let out = self.main_process(words, clock);
        self.layer.onset_level = self.envelope.level;
        let (clock, mut m, mut layer) = self.tick_parts();
        clock.block(&mut m, &mut layer);
        self.reset_chain_filters();
        out
    }

    /// FUN_080DCE78 step 11, when a preset load ran in the tick: the band filters on the
    /// grain engine's input (obj+0x1700) and after the pitch modulation (obj+0x173C) bypassed,
    /// bandwidth 1.0.
    fn reset_chain_filters(&mut self) {
        if std::mem::take(&mut self.layer.chain_filters_reset) {
            for f in [&mut self.engine_filter, &mut self.post_filter] {
                f.bypass = true;
                f.set_bandwidth(1.0);
            }
        }
    }

    /// The control clock, the modules its tick lends and the preset layer with the boot steps.
    fn tick_parts(&mut self) -> (&mut ControlClock, TickModules<'_>, BootLayer<'_>) {
        let Self {
            clock,
            grain,
            gains,
            reverb,
            pitch_mod,
            filter,
            knobs,
            knob_layer,
            layer,
            boot,
            controls,
            host,
            ..
        } = self;
        (
            clock,
            TickModules {
                engine: grain,
                gains,
                reverb,
                pitch_mod,
                filter,
                knobs,
            },
            BootLayer {
                layer,
                boot,
                knob_layer,
                controls,
                host,
            },
        )
    }

    /// The main block process FUN_11A02F48 on one block at sample clock `clock`.
    fn main_process(&mut self, words: &[[i32; 2]; BLOCK], clock: u32) -> [[i32; 2]; BLOCK] {
        // Mute fade (0x11A02F6A-0x11A02F8C, 0x11A03CA0-0x11A03D1E).
        if self.gains.muted != self.gains.mute_request {
            self.gains.mute_step();
        }
        // Module housekeeping (FUN_11A016E4 / FUN_11A01714): the grain engine's enable request.
        self.grain.apply_module_requests();
        self.relay_tick();
        let gb = self.gains.block();
        if let Some(size) = gb.reverb_resize {
            self.reverb.resize(size);
        }

        // Input (0x11A0302C-0x11A0310A): obj+0x9CC (L) / +0xA0C (R), copies at +0xF54/+0xF94.
        let (mut in_l, mut in_r) = ([0; BLOCK], [0; BLOCK]);
        self.input.process(words, &mut in_l, &mut in_r);
        let (mut fx_l, mut fx_r) = (in_l, in_r);

        if self.gains.muted {
            // 0x11A03112: the buffers cleared, the counter advanced, no output.
            if self.fx_buffer == FxBuffer::Engine {
                self.grain.out_l = [0; BLOCK];
                self.grain.out_r = [0; BLOCK];
            }
            for _ in 0..BLOCK {
                self.advance_counter();
            }
            return [[0; 2]; BLOCK];
        }

        // Band filter on the input (obj+0x164C) into obj+0xA4C, then the envelope follower.
        // (The pre-effect looper, obj+0xFE0, would run first and join the input: Plan 6.)
        let (mut bf_l, mut bf_r) = (in_l, in_r);
        self.input_filter.process(&mut bf_l, &mut bf_r);
        self.envelope.process(&bf_l, &bf_r);
        // (obj+0xFE4: the looper's output, times the loop level, would join the effect input
        // here: Plan 6.)

        // Effect send (0x11A03426-0x11A0346C): fx_out × engine_in × effect_send.
        let g = mul_fr_t(
            mul_fr_t(self.gains.fx_out.value, self.gains.engine_in.value),
            self.gains.effect_send.value,
        );
        let (mut send_l, mut send_r) = ([0; BLOCK], [0; BLOCK]);
        vecsmlt_fr32(&fx_l, g, &mut send_l);
        vecsmlt_fr32(&fx_r, g, &mut send_r);
        self.engine_filter.process(&mut send_l, &mut send_r);

        // The grain engine (vtbl[2] of the module list's first entry).
        let (mut e_l, mut e_r) = ([0; BLOCK], [0; BLOCK]);
        self.grain
            .process(&send_l, &send_r, clock, &mut e_l, &mut e_r);
        let bypass_engine = self.routing.skip_post_filter && self.routing.looper_into_fx;
        let (wl, wr) = if bypass_engine {
            (&mut fx_l, &mut fx_r)
        } else {
            (&mut e_l, &mut e_r)
        };
        // Engine-out gain (obj+0x170) and the pitch modulation, in place.
        let s = *wl;
        vecsmlt_fr32(&s, self.gains.engine_out.value, wl);
        let s = *wr;
        vecsmlt_fr32(&s, self.gains.engine_out.value, wr);
        self.pitch_mod.process(wl, wr);
        let (mut w_l, mut w_r) = (*wl, *wr);
        if bypass_engine {
            self.fx_buffer = FxBuffer::Scratch;
        } else {
            self.fx_buffer = FxBuffer::Engine;
            self.grain.out_l = w_l;
            self.grain.out_r = w_r;
        }
        if !self.routing.skip_post_filter {
            self.post_filter.process(&mut w_l, &mut w_r);
            self.fx_buffer = FxBuffer::Scratch;
        }

        // Reverb, then the effect signal × Space dry level plus the reverb (0x11A0356C-
        // 0x11A03668).
        let (rv_l, rv_r) = self.reverb.process(
            &w_l,
            &w_r,
            &gb.reverb_send,
            self.gains.reverb_params[0].value,
            self.gains.reverb_params[1].value,
            &gb.space_reverb,
        );
        let s = w_l;
        vecsmlt_fr32(&s, self.gains.space_dry.value, &mut w_l);
        let s = w_r;
        vecsmlt_fr32(&s, self.gains.space_dry.value, &mut w_r);
        for i in 0..BLOCK {
            w_l[i] = add_sat(w_l[i], rv_l[i]);
            w_r[i] = add_sat(w_r[i], rv_r[i]);
        }
        // The resonant filter (0x11A0366E-0x11A037DE), in place.
        self.filter.process(&mut w_l, &mut w_r);
        // Without the post filter the engine's output block is the buffer worked on in place.
        if self.fx_buffer == FxBuffer::Engine {
            self.grain.out_l = w_l;
            self.grain.out_r = w_r;
        }

        // Wet gain and clamp (0x11A037DE-0x11A03834) into obj+0x106C / +0x10AC.
        let lim = self.input.clamp;
        let (mut out_l, mut out_r) = ([0; BLOCK], [0; BLOCK]);
        for i in 0..BLOCK {
            out_l[i] = clamp(mul_fr_t(w_l[i].wrapping_shl(1), gb.wet[i]), lim);
            out_r[i] = clamp(mul_fr_t(w_r[i].wrapping_shl(1), gb.wet[i]), lim);
        }
        // (obj+0xFEC / +0x102C, dry × gain plus wet, is the looper's input; the post-effect
        // looper, obj+0xFE1, adds its output times the loop level to the wet signal: the
        // looper is not ported (Plan 6), and stopped its output is silence, which adds
        // nothing.)
        let s = out_l;
        vecvmlt_fr32(&s, &gb.fx_out, &mut out_l);
        let s = out_r;
        vecvmlt_fr32(&s, &gb.fx_out, &mut out_r);

        // Dry plus wet and the output clamp (0x11A039C6-0x11A03A50).
        let dry = self.gains.dry.value;
        for i in 0..BLOCK {
            out_l[i] = clamp(add_sat(mul_fr_t(in_l[i], dry), out_l[i]), lim);
            out_r[i] = clamp(add_sat(mul_fr_t(in_r[i], dry), out_r[i]), lim);
            if self.input.mode == INPUT_MODE_MONO_SUM {
                out_l[i] = add_sat(
                    mul_fr_t(out_l[i], MONO_SUM_GAIN),
                    mul_fr_t(out_r[i], MONO_SUM_GAIN),
                );
                out_r[i] = 0;
            }
            self.advance_counter();
        }
        // While the mute fades, the outputs follow it (0x11A03B72).
        if self.gains.muted != self.gains.mute_request {
            let s = out_l;
            vecsmlt_fr32(&s, self.gains.mute, &mut out_l);
            let s = out_r;
            vecsmlt_fr32(&s, self.gains.mute, &mut out_r);
        }
        std::array::from_fn(|i| [out_r[i], out_l[i]])
    }

    fn advance_counter(&mut self) {
        let c = self.sample_count.wrapping_add(1);
        self.sample_count = if COUNTER_WRAP < c { 0 } else { c };
    }

    /// The bypass relay at the start of the main process: the settling timer (FUN_11A01C2E
    /// when it has run out) and the switch sequencing FUN_11A01C4A when a change is pending.
    fn relay_tick(&mut self) {
        if self.relay.settling {
            let t = crate::idioms::wrap_clock(self.relay.since.wrapping_add(RELAY_SETTLE) as i32);
            if (t as u32) < self.sample_count {
                self.relay.settling = false;
            }
        }
        if !self.gains.relay_pending {
            return;
        }
        let g = &mut self.gains;
        match g.bypass_mode {
            1 => {
                if g.engaged_out {
                    g.relay_fade_state = 0;
                    g.relay_fade = 0;
                } else {
                    g.relay_fade_state = 3;
                }
                g.relay_pending = false;
                self.relay = Relay {
                    settling: true,
                    since: self.sample_count,
                };
            }
            0 => {
                if g.engaged_out {
                    g.relay_fade_state = 0;
                    g.relay_fade = 0;
                } else {
                    g.relay_fade_state = if g.relay_fade == 0 { 3 } else { 1 };
                }
                g.relay_pending = false;
            }
            _ => {}
        }
    }
}

/// `x` clamped to `±lim`.
fn clamp(x: Fr32, lim: Fr32) -> Fr32 {
    x.min(lim).max(lim.wrapping_neg())
}

/// `c` with the knob fields (the pots: the eight knobs and the Time knob's subdivision) of
/// `from`.
fn keep_knobs(c: &mut ControlState, from: &ControlState) {
    c.activity = from.activity;
    c.shape = from.shape;
    c.filter = from.filter;
    c.mix = from.mix;
    c.repeats = from.repeats;
    c.space = from.space;
    c.loop_level = from.loop_level;
    c.subdivision = from.subdivision;
}

/// The program layer with the boot steps in front of it ([`Boot`]).
struct BootLayer<'a> {
    layer: &'a mut ProgramLayer,
    boot: &'a mut Boot,
    knob_layer: &'a mut KnobLayer,
    controls: &'a mut ControlState,
    host: &'a ControlState,
}

impl BootLayer<'_> {
    /// The normal-mode entry FUN_080DE74E and the rest of FUN_080DED5C's first-call branch
    /// (re/findings/engine.md §3), on the power-on knob values: the tempo restarted at 24 000
    /// (FUN_080D7734 mode 2, twice), preset 20 requested, the engine's tempo length and repeat
    /// interval from the period, every voice's state cleared, the Filter knob's cutoff target,
    /// the Mix law, the Shape code; then the start-up phase, MOSAIC A's apply, the program
    /// layer enabled, the output muted. (UI, the looper's setters and requests, the panel
    /// remap table and the tempo-knob table are not modelled.)
    fn enter_mode(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        let period = 24_000;
        c.clock.restart_period(period);
        self.layer
            .request(PresetId::DEFAULT.0, false, c.clock, m.engine, m.gains);
        c.clock.restart_period(period);
        let len = i2f(c.clock.period as i32) * c.clock.multiplier;
        m.engine.set_tempo_length(len);
        m.engine.set_interval_all(f2i(len));
        for v in &mut m.engine.voices {
            v.state = 0;
        }
        let k = &*self.controls;
        m.knobs.filter_cutoff = filter_cutoff(k.filter);
        m.knobs.mix = 1.0 - knob_curve(k.mix);
        m.gains.set_mix(m.knobs.mix);
        m.knobs.shape = shape_code(self.knob_layer.shape_zone);
        m.engine.set_window_all(u32::from(m.knobs.shape));
        c.clock.startup = true;
        self.layer.apply_now(PresetId::DEFAULT, c, m);
        self.layer.enabled = true;
        m.gains.set_muted(true);
    }

    /// The pot scan FUN_080D93B8 that finds every knob moved: the host's knob values through
    /// the knob curves, in the scan's order (Activity, Space, Filter, Time, Repeats, Shape,
    /// Mix, Loop Level). The Time knob's subdivision is applied by the next block's
    /// `begin_block`.
    fn scan_pots(&mut self, m: &mut TickModules<'_>) {
        let mut c = *self.controls;
        let h = self.host;
        c.activity = h.activity;
        c.shape = h.shape;
        c.filter = h.filter;
        c.mix = h.mix;
        c.repeats = h.repeats;
        c.space = h.space;
        c.loop_level = h.loop_level;
        c.subdivision = h.subdivision;
        let mut moved = c;
        moved.activity = f32::NAN;
        moved.shape = f32::NAN;
        moved.filter = f32::NAN;
        moved.mix = f32::NAN;
        moved.repeats = f32::NAN;
        moved.space = f32::NAN;
        moved.loop_level = f32::NAN;
        self.knob_layer.apply(&c, &moved, m.knobs);
        let k = *m.knobs;
        m.gains.set_space(k.space);
        m.engine.set_window_all(u32::from(k.shape));
        m.gains.set_mix(k.mix);
        m.gains.set_loop_level(k.loop_level);
        *self.controls = c;
    }
}

impl PresetLayer for BootLayer<'_> {
    fn mode_tick_start(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        if self.boot.enter_mode {
            self.boot.enter_mode = false;
            self.enter_mode(c, m);
        }
        // The start-up flag is the byte the onset trigger reads as "onsets blocked" (app+0x336).
        self.layer.control.onsets_blocked = c.clock.startup;
    }

    fn tempo_sync(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        self.layer.tempo_sync(c, m);
    }

    fn pending_load(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        self.layer.pending_load(c, m);
    }

    fn control_tick(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        if self.boot.scan_pots {
            self.boot.scan_count += 1;
            if self.boot.scan_count > POT_SCAN_EVERY {
                self.boot.scan_count = 0;
                self.scan_pots(m);
                self.boot.scan_pots = false;
                self.boot.engage = true;
            }
        }
        self.layer.control_tick(c, m);
    }
}

impl Engine for MicrocosmEngine {
    /// Back to the power-on state (allocates: not for the audio thread).
    fn reset(&mut self) {
        *self = Self::new();
    }

    fn latency(&self) -> u32 {
        DRY_LATENCY
    }

    /// `io[i] = [left, right]`; 1.0 is converter full scale (beyond it saturates).
    fn process_block(
        &mut self,
        io: &mut [[f32; 2]; BLOCK],
        ctx: &BlockContext,
        controls: &ControlState,
        actions: Actions,
    ) {
        let words: [[i32; 2]; BLOCK] =
            std::array::from_fn(|i| [f32_to_word(io[i][1]), f32_to_word(io[i][0])]);
        let out = self.process_words_with(&words, ctx, controls, actions);
        for (o, w) in io.iter_mut().zip(&out) {
            *o = [word_to_f32(w[1]), word_to_f32(w[0])];
        }
    }

    fn status(&self) -> EngineStatus {
        let looper = if self.controls.looper_on {
            LooperState::Armed
        } else {
            LooperState::Off
        };
        EngineStatus {
            looper,
            loop_pos_s: 0.0,
            loop_len_s: 0.0,
            hold: self.clock.hold.on,
            reverse: self.layer.control.reverse,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::program_for;

    #[test]
    fn ported_presets_are_the_ones_with_a_program() {
        for p in 0..crate::PRESET_COUNT {
            assert_eq!(
                is_ported(PresetId(p)),
                program_for(PresetId(p)).is_some(),
                "{p}"
            );
        }
    }
}

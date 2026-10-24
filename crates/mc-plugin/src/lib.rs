//! Microcosm plugin shell: host adapter pieces that sit around `mc-dsp`, and the nih-plug
//! VST3 wrapper that wires them together.

pub mod adapter;
pub mod editor;
pub mod engine;
pub mod gestures;
pub mod params;
pub mod resample;
pub mod shared;
pub mod transport;
pub mod user_presets;

use adapter::AdapterSettings;
use engine::PluginEngine;
use gestures::PresetOpKind;
use mc_dsp::Actions;
use nih_plug::prelude::*;
use params::{MicrocosmParams, TriggerEdges};
use shared::{Shared, UiCommand};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use transport::HostTransport;
use user_presets::{PresetOps, PresetSession, SessionState};

pub struct Microcosm {
    params: Arc<MicrocosmParams>,
    shared: Arc<Shared>,
    /// The engine in its host adapter; built (and booted) in `initialize`.
    engine: Option<PluginEngine>,
    edges: TriggerEdges,
    /// User-preset loads, control resolution (`ControlResolver`) and copy/save.
    presets: PresetSession,
    /// Last `presets.state()` written to the persisted `preset_session` cell.
    published: SessionState,
    /// Mono-input layout: channel 0 is copied into channel 1 before processing.
    mono_input: bool,
    max_block: usize,
    host_rate: f64,
    /// The next `reset` follows a state load's `initialize` and keeps the engine playing.
    keep_engine_on_reset: bool,
    /// The `bypass` param at the last buffer: its rising edge releases Hold.
    bypass_seen: bool,
    /// The `hold` param at the last buffer: its rising edge while bypassed is released at once
    /// (the pedal drops a Hold request while bypassed). Seeded off, like the booted engine.
    hold_seen: bool,
}

impl Default for Microcosm {
    fn default() -> Self {
        Self::with_params(MicrocosmParams::default())
    }
}

impl Microcosm {
    /// The plugin on `params` (for tests: a session's restored values, see
    /// [`MicrocosmParams::with_values`]).
    #[doc(hidden)]
    pub fn with_params(params: MicrocosmParams) -> Self {
        let params = Arc::new(params);
        let presets = PresetSession::new(params.controls().preset);
        Self {
            params,
            shared: Arc::new(Shared::default()),
            engine: None,
            edges: TriggerEdges::default(),
            presets,
            published: SessionState::default(),
            mono_input: false,
            max_block: 0,
            host_rate: 48_000.0,
            keep_engine_on_reset: false,
            bypass_seen: false,
            hold_seen: false,
        }
    }

    /// The engine, once `initialize` has built it.
    pub fn engine(&self) -> Option<&PluginEngine> {
        self.engine.as_ref()
    }

    /// For tests: the engine `process` drives (nih-plug's `Transport` cannot be built outside
    /// nih-plug, so `process` itself cannot be called there).
    #[doc(hidden)]
    pub fn engine_mut(&mut self) -> Option<&mut PluginEngine> {
        self.engine.as_mut()
    }

    /// The params (the host and the editor set them; `process` reads them).
    pub fn plugin_params(&self) -> &Arc<MicrocosmParams> {
        &self.params
    }

    /// The state shared with the editor (its command queue and the status it shows).
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Steps 2-5 of `process`: commands, trigger edges, preset ops/loads, control resolution,
    /// from the param values `knobs` (`MicrocosmParams::controls`).
    fn resolve_controls(
        &mut self,
        knobs: &mc_dsp::ControlState,
    ) -> (mc_dsp::ControlState, Actions) {
        let mut actions = Actions::empty();
        let mut ops = PresetOps::default();
        while let Some(cmd) = self.shared.commands.pop() {
            match cmd {
                UiCommand::Actions(a) => actions.insert(a),
                UiCommand::PresetOp(PresetOpKind::Copy) => ops.copy = true,
                UiCommand::PresetOp(PresetOpKind::Save) => ops.save = true,
            }
        }
        let (a, o) = self.edges.update(&self.params);
        actions.insert(a);
        ops.copy |= o.copy;
        ops.save |= o.save;
        // The pedal's "copy preset" (FUN_080D999A) releases Hold.
        if ops.copy {
            actions.insert(Actions::HOLD_RELEASE);
        }

        let controls = self.presets.step(knobs, ops, &self.params.user_presets);
        self.shared
            .copy_pending
            .store(self.presets.copy_pending(), Ordering::Relaxed);
        // Lock-free 64-bit store; read by the host's state save.
        let state = self.presets.state();
        if state != self.published {
            self.published = state;
            self.params.preset_session.store(state);
        }
        (controls, actions)
    }

    /// `process` once the buffer and the params are read: `knobs` is
    /// `MicrocosmParams::controls()` and `bypass` the `bypass` param (a parameter for tests,
    /// which cannot set params or build nih-plug's `Transport`). The mono input copy is done.
    #[doc(hidden)]
    pub fn process_channels(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        host: &HostTransport,
        knobs: &mc_dsp::ControlState,
        bypass: bool,
    ) {
        let (controls, mut actions) = self.resolve_controls(knobs);
        // The pedal's bypass (FUN_080DC198) releases Hold; Reverse is untouched.
        if bypass && !self.bypass_seen {
            actions.insert(Actions::HOLD_RELEASE);
        }
        // While bypassed the pedal drops a Hold request (its gate app+0x66C is off). The plugin's
        // engine stays engaged, so the request's edge engages it and the release undoes it in
        // the same gap; the editor then turns the param off.
        if bypass && knobs.hold && !self.hold_seen {
            actions.insert(Actions::HOLD_RELEASE);
        }
        self.bypass_seen = bypass;
        self.hold_seen = knobs.hold;
        let (input_gain, output_gain) = self.params.trim_gains();
        let settings = AdapterSettings {
            input_gain,
            output_gain,
            bypass,
        };
        let max_block = self.max_block;
        let beats_per_frame =
            host.tempo.unwrap_or(transport::DEFAULT_TEMPO) / 60.0 / self.host_rate;
        let Some(engine) = self.engine.as_mut() else {
            return;
        };

        // A buffer over the announced maximum (a host bug) is split; later chunks get an
        // advanced beat position and no actions.
        let mut pending = actions;
        let mut chunk_host = *host;
        for (l, r) in left.chunks_mut(max_block).zip(right.chunks_mut(max_block)) {
            engine.process(l, r, &chunk_host, &controls, pending, &settings);
            pending = Actions::empty();
            chunk_host.beat = chunk_host
                .beat
                .map(|b| b + l.len() as f64 * beats_per_frame);
        }

        let adapter = engine.adapter();
        // The Hold the engine last applied: a host buffer shorter than an engine block may run
        // no block, and then the status does not reflect this buffer's `controls` yet.
        self.shared.status.store_from(
            &adapter.last_context(),
            &adapter.status(),
            adapter.latency_host_samples(),
            self.presets.overridden_mask(),
            adapter.engine().controls.hold,
        );
    }
}

impl Plugin for Microcosm {
    const NAME: &'static str = "Microcosm";
    const VENDOR: &'static str = "Panic Signals";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.mono_input = audio_io_layout.main_input_channels.map(NonZeroU32::get) == Some(1);
        self.max_block = (buffer_config.max_buffer_size as usize).max(1);
        self.host_rate = buffer_config.sample_rate as f64;
        // Boots the engine (and its spare): MOSAIC A is loaded before the first block (R28).
        // nih-plug also calls this on every state load while active, holding the plugin lock
        // (sometimes on the audio thread): with the same rate and buffer size the engine is
        // kept, nothing boots, and the restored preset loads as a normal preset change.
        let fits = self
            .engine
            .as_ref()
            .is_some_and(|e| e.fits(buffer_config.sample_rate, self.max_block));
        // A state load while the engine plays: its reset (it follows this) keeps the engine
        // playing. `initialize` cannot tell an activation from a state load while inactive
        // (nih-plug's VST3 wrapper runs it for both), so "active" is the engine having
        // played since the last `deactivate` (`PluginEngine::is_live`), not this call.
        let live = self.engine.as_ref().is_some_and(PluginEngine::is_live);
        if !fits {
            self.engine = Some(PluginEngine::new(buffer_config.sample_rate, self.max_block));
        }
        self.keep_engine_on_reset = fits && live;
        if let Some(e) = &self.engine {
            context.set_latency_samples(e.adapter().latency_host_samples());
        }
        // nih-plug also runs this after every state recall and re-activation: a trigger saved
        // high must not fire, and the loaded user preset continues with its knob overrides
        // (it reloads only if the preset param differs from the one the session applied).
        self.edges.seed_from(&self.params);
        self.bypass_seen = self.params.bypass.value();
        // Off: the engine may be (re)booted, and then sees a restored Hold as an edge.
        self.hold_seen = false;
        let knobs = self.params.controls();
        let store = self
            .params
            .user_presets
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.presets
            .restore(self.params.preset_session.load(), &knobs, &store);
        drop(store);
        self.published = self.presets.state();
        self.params.preset_session.store(self.published);
        true
    }

    fn reset(&mut self) {
        // May run on the audio thread: `PluginEngine::reset` does not allocate. After a state
        // load the engine plays on (its streams too: no gap).
        if !std::mem::take(&mut self.keep_engine_on_reset) {
            if let Some(e) = self.engine.as_mut() {
                e.reset();
            }
        }
        // Hosts reset on every processing restart: keep the loaded preset and knob overrides.
        self.edges.seed_from(&self.params);
        self.bypass_seen = self.params.bypass.value();
        // Off: the spare swapped in sees a held param as an edge.
        self.hold_seen = false;
        self.presets.reset();
    }

    fn deactivate(&mut self) {
        // Not real time (VST3 setActive(false), CLAP deactivate: main thread): boot the spare a
        // reset used, so the next activation starts on a fresh engine. The reboot stays even
        // when that activation will rebuild (a new rate): see `PluginEngine::deactivate`.
        self.keep_engine_on_reset = false;
        if let Some(e) = self.engine.as_mut() {
            e.deactivate();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let t = context.transport();
        let host = HostTransport {
            tempo: t.tempo,
            beat: t.pos_beats(),
            playing: t.playing,
        };
        if self.engine.is_none() {
            return ProcessStatus::Normal;
        }
        let knobs = self.params.controls();
        let bypass = self.params.bypass.value();
        if let [left, right, ..] = buffer.as_slice() {
            if self.mono_input {
                right.copy_from_slice(left);
            }
            self.process_channels(left, right, &host, &knobs, bypass);
        }
        ProcessStatus::KeepAlive
    }
}

impl Vst3Plugin for Microcosm {
    const VST3_CLASS_ID: [u8; 16] = *b"HologramMcosmV01";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Fx,
        Vst3SubCategory::Delay,
        Vst3SubCategory::Reverb,
    ];
}

// The vst3_com vtable macro inside `nih_export_vst3!` trips this future-compat lint.
#[allow(semicolon_in_expressions_from_non_local_macros)]
mod vst3_export {
    use super::Microcosm;
    nih_plug::nih_export_vst3!(Microcosm);
}

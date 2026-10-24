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
}

impl Default for Microcosm {
    fn default() -> Self {
        let params = Arc::new(MicrocosmParams::default());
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
        }
    }
}

impl Microcosm {
    /// The engine, once `initialize` has built it.
    pub fn engine(&self) -> Option<&PluginEngine> {
        self.engine.as_ref()
    }

    /// Steps 2-5 of `process`: commands, trigger edges, preset ops/loads, control resolution.
    fn resolve_controls(&mut self) -> (mc_dsp::ControlState, Actions) {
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

        let knobs = self.params.controls();
        let controls = self.presets.step(&knobs, ops, &self.params.user_presets);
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
        // Boots the engine (and its spare) here, off the audio thread: MOSAIC A is loaded
        // before the first block (R28).
        let engine = PluginEngine::new(buffer_config.sample_rate, self.max_block);
        context.set_latency_samples(engine.adapter().latency_host_samples());
        self.engine = Some(engine);
        // nih-plug also runs this after every state recall and re-activation: a trigger saved
        // high must not fire, and the loaded user preset continues with its knob overrides
        // (it reloads only if the preset param differs from the one the session applied).
        self.edges.seed_from(&self.params);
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
        // May run on the audio thread: `PluginEngine::reset` does not allocate.
        if let Some(e) = self.engine.as_mut() {
            e.reset();
        }
        // Hosts reset on every processing restart: keep the loaded preset and knob overrides.
        self.edges.seed_from(&self.params);
        self.presets.reset();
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
        let (controls, actions) = self.resolve_controls();
        let (input_gain, output_gain) = self.params.trim_gains();
        let settings = AdapterSettings {
            input_gain,
            output_gain,
            bypass: self.params.bypass.value(),
        };
        let mono_input = self.mono_input;
        let max_block = self.max_block;
        let beats_per_frame =
            host.tempo.unwrap_or(transport::DEFAULT_TEMPO) / 60.0 / self.host_rate;
        let Some(engine) = self.engine.as_mut() else {
            return ProcessStatus::Normal;
        };

        let channels = buffer.as_slice();
        if let [left, right, ..] = channels {
            if mono_input {
                right.copy_from_slice(left);
            }
            // A buffer over the announced maximum (a host bug) is split; later chunks get
            // an advanced beat position and no actions.
            let mut pending = actions;
            let mut chunk_host = host;
            for (l, r) in left.chunks_mut(max_block).zip(right.chunks_mut(max_block)) {
                engine.process(l, r, &chunk_host, &controls, pending, &settings);
                pending = Actions::empty();
                chunk_host.beat = chunk_host
                    .beat
                    .map(|b| b + l.len() as f64 * beats_per_frame);
            }
        }

        let adapter = engine.adapter();
        self.shared.status.store_from(
            &adapter.last_context(),
            &adapter.status(),
            adapter.latency_host_samples(),
            self.presets.overridden_mask(),
        );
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

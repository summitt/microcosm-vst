//! Microcosm plugin shell: host adapter pieces that sit around `mc-dsp`, and the nih-plug
//! VST3 wrapper that wires them together.

pub mod adapter;
pub mod editor;
pub mod gestures;
pub mod params;
pub mod resample;
pub mod shared;
pub mod transport;
pub mod user_presets;

use adapter::{AdapterSettings, HostAdapter};
use gestures::PresetOpKind;
use mc_dsp::{Actions, DryEngine, PresetId};
use nih_plug::prelude::*;
use params::{MicrocosmParams, TriggerEdges};
use shared::{Shared, UiCommand};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, TryLockError};
use transport::HostTransport;
use user_presets::{ControlResolver, PresetClipboard, PresetOps, UserPresets};

pub struct Microcosm {
    params: Arc<MicrocosmParams>,
    shared: Arc<Shared>,
    adapter: Option<HostAdapter<DryEngine>>,
    edges: TriggerEdges,
    resolver: ControlResolver,
    clipboard: PresetClipboard,
    /// Preset-param value whose load has been applied; `None` forces a (re)load.
    applied_preset: Option<PresetId>,
    /// Factory effect the engine runs (the effect of the loaded user preset, if any).
    active_effect: PresetId,
    /// A save request waiting for the user-presets lock.
    save_pending: bool,
    /// Mono-input layout: channel 0 is copied into channel 1 before processing.
    mono_input: bool,
    max_block: usize,
    host_rate: f64,
}

impl Default for Microcosm {
    fn default() -> Self {
        let params = Arc::new(MicrocosmParams::default());
        let active_effect = params.controls().preset;
        Self {
            params,
            shared: Arc::new(Shared::default()),
            adapter: None,
            edges: TriggerEdges::default(),
            resolver: ControlResolver::default(),
            clipboard: PresetClipboard::default(),
            applied_preset: None,
            active_effect,
            save_pending: false,
            mono_input: false,
            max_block: 0,
            host_rate: 48_000.0,
        }
    }
}

/// Non-blocking lock of the user presets; `None` means "busy, retry next buffer".
fn try_lock_presets(params: &MicrocosmParams) -> Option<MutexGuard<'_, UserPresets>> {
    match params.user_presets.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl Microcosm {
    /// Forget transient trigger/preset state so a recalled session neither fires triggers
    /// left high nor misses a user-preset load.
    fn rearm(&mut self) {
        self.edges.seed_from(&self.params);
        self.applied_preset = None;
        self.save_pending = false;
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
        self.save_pending |= ops.save || o.save;

        let knobs = self.params.controls();
        let selected = knobs.preset;
        if self.applied_preset != Some(selected) {
            if selected.is_user() {
                if let Some(presets) = try_lock_presets(&self.params) {
                    match presets.saved_controls(selected) {
                        Some(saved) => {
                            self.resolver.load(&saved, &knobs);
                            self.active_effect = saved.preset;
                        }
                        // Empty slot: keep running the previous factory effect.
                        None => self.resolver.clear(),
                    }
                    self.applied_preset = Some(selected);
                }
            } else {
                self.resolver.clear();
                self.active_effect = selected;
                self.applied_preset = Some(selected);
            }
        }

        let mut controls = self.resolver.resolve(&knobs);
        controls.preset = self.active_effect;

        if ops.copy {
            self.clipboard.copy(self.active_effect, &controls);
        }
        if self.save_pending {
            if let Some(mut presets) = try_lock_presets(&self.params) {
                if self.clipboard.save(selected, &mut presets) {
                    // The slot now holds exactly what is playing; treat it as loaded.
                    if let Some(saved) = presets.saved_controls(selected) {
                        self.resolver.load(&saved, &knobs);
                    }
                }
                self.save_pending = false;
            }
        }
        self.shared
            .copy_pending
            .store(self.clipboard.has_pending(), Ordering::Relaxed);
        (controls, actions)
    }
}

impl Plugin for Microcosm {
    const NAME: &'static str = "Microcosm";
    const VENDOR: &'static str = "Hologram";
    const URL: &'static str = "https://www.hologramelectronics.com";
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
        editor::create(self.params.clone())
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
        let adapter = HostAdapter::new(
            DryEngine::default(),
            buffer_config.sample_rate,
            self.max_block,
        );
        context.set_latency_samples(adapter.latency_host_samples());
        self.adapter = Some(adapter);
        self.rearm();
        true
    }

    fn reset(&mut self) {
        if let Some(a) = self.adapter.as_mut() {
            a.reset();
        }
        self.rearm();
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
        let Some(adapter) = self.adapter.as_mut() else {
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
                adapter.process(l, r, &chunk_host, &controls, pending, &settings);
                pending = Actions::empty();
                chunk_host.beat = chunk_host
                    .beat
                    .map(|b| b + l.len() as f64 * beats_per_frame);
            }
        }

        self.shared.status.store_from(
            &adapter.last_context(),
            &adapter.status(),
            adapter.latency_host_samples(),
            self.resolver.overridden_mask(),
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

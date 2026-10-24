//! The engine the plugin plays: [`MicrocosmEngine`] in the [`HostAdapter`], booted before the
//! first host block, inverted at the plugin boundary, and reset without allocating.
//!
//! - **Boot pre-roll (R28).** The firmware's boot takes about 2 s of audio before MOSAIC A is
//!   loaded (re/findings/engine.md §3). [`booted_engine`] runs it on silence, off the audio
//!   thread, so the first host block already plays the preset.
//! - **Polarity (R27).** The firmware's dry path inverts (`out = −FIR(in)`, audio-io.md); the
//!   adapter multiplies the engine's output by −1, so a dry signal leaves in phase with the
//!   DAW's input. The engine itself stays on the firmware's polarity (its parity tests).
//! - **Reset (R28).** [`MicrocosmEngine`]'s own reset allocates, and hosts may reset on the
//!   audio thread. [`PluginEngine::reset`] swaps in a spare engine booted beside the first one;
//!   with the spare used up, the engine keeps its state.

use crate::adapter::{AdapterSettings, HostAdapter};
use crate::transport::HostTransport;
use mc_dsp::presets::layer::NO_CHANGE;
use mc_dsp::{
    Actions, BlockContext, ControlState, Engine, MicrocosmEngine, PresetId, BLOCK, SAMPLE_RATE,
};

/// The boot gives up after this much audio (it completes in about 2 s).
const BOOT_LIMIT_BLOCKS: usize = 8 * SAMPLE_RATE as usize / BLOCK;

/// The boot is over: the knobs read and the engage done, the power-up preset (MOSAIC A)
/// loaded with no change pending, its program's callback registered and the effect path's
/// gain ramps at their targets.
pub fn is_booted(e: &MicrocosmEngine) -> bool {
    let g = &e.gains;
    let ramps = [
        &g.wet,
        &g.dry,
        &g.effect_send,
        &g.fx_out,
        &g.engine_out,
        &g.engine_in,
    ];
    !e.boot.scan_pots
        && !e.boot.engage
        && e.layer.loaded == u32::from(PresetId::DEFAULT.0)
        && e.layer.callback == Some(PresetId::DEFAULT)
        && !e.layer.change_pending
        && e.layer.pending == NO_CHANGE
        && ramps.iter().all(|r| r.value == r.target)
}

/// A [`MicrocosmEngine`] run on silence, with the default controls, until its boot is over
/// ([`is_booted`]). Allocates and takes about 2 s of engine time: not for the audio thread.
pub fn booted_engine() -> MicrocosmEngine {
    let mut e = MicrocosmEngine::new();
    let ctx = BlockContext {
        tempo_bpm: crate::transport::DEFAULT_TEMPO,
        beat: 0.0,
        playing: false,
        jumped: false,
    };
    let controls = ControlState::default();
    for _ in 0..BOOT_LIMIT_BLOCKS {
        if is_booted(&e) {
            break;
        }
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &ctx, &controls, Actions::empty());
    }
    debug_assert!(is_booted(&e), "the engine boot did not complete");
    e
}

/// The adapter with a booted [`MicrocosmEngine`], plus a booted spare for the next reset.
pub struct PluginEngine {
    adapter: HostAdapter<MicrocosmEngine>,
    spare: MicrocosmEngine,
    /// `spare` is booted and has not played (after a swap it holds the retired engine).
    spare_booted: bool,
    /// The adapter's engine has processed audio since it booted.
    played: bool,
}

impl PluginEngine {
    /// Boots two engines (allocates; not for the audio thread).
    pub fn new(host_rate: f32, max_block: usize) -> Self {
        let adapter = HostAdapter::new(booted_engine(), host_rate, max_block).with_negated_output();
        Self {
            adapter,
            spare: booted_engine(),
            spare_booted: true,
            played: false,
        }
    }

    pub fn adapter(&self) -> &HostAdapter<MicrocosmEngine> {
        &self.adapter
    }

    /// A booted spare is waiting for the next reset.
    pub fn has_booted_spare(&self) -> bool {
        self.spare_booted
    }

    /// [`HostAdapter::process`].
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        transport: &HostTransport,
        controls: &ControlState,
        actions: Actions,
        settings: &AdapterSettings,
    ) {
        self.played = true;
        self.adapter
            .process(left, right, transport, controls, actions, settings);
    }

    /// Real-time safe (no allocation, nothing dropped): clears the adapter's streams and, if
    /// the engine has played, swaps in the booted spare. With the spare used up the engine
    /// keeps its state (a fresh pair is booted at the next `initialize`).
    pub fn reset(&mut self) {
        if self.played && self.spare_booted {
            self.adapter.swap_engine(&mut self.spare);
            self.spare_booted = false;
            self.played = false;
        }
        self.adapter.reset_keeping_engine();
    }
}

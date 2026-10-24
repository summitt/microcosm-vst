//! Lock-free state shared between the editor and the audio thread.
//!
//! Editor -> audio: one-shot commands through a bounded queue. Audio -> editor: a status
//! snapshot in atomics. Nothing here allocates after construction.

use crate::gestures::PresetOpKind;
use crossbeam_queue::ArrayQueue;
use mc_dsp::{Actions, BlockContext, EngineStatus, LooperState};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

/// Capacity of the editor -> audio command queue.
pub const COMMAND_CAPACITY: usize = 64;

/// A one-shot request from the editor, applied on the next audio buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCommand {
    Actions(Actions),
    PresetOp(PresetOpKind),
}

pub struct Shared {
    pub commands: ArrayQueue<UiCommand>,
    pub status: StatusAtomics,
    /// A user-preset copy is waiting to be saved (mirrors the audio thread's clipboard).
    pub copy_pending: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            commands: ArrayQueue::new(COMMAND_CAPACITY),
            status: StatusAtomics::default(),
            copy_pending: AtomicBool::new(false),
        }
    }
}

/// Audio-thread status for the editor; f32 values are stored as their bits.
#[derive(Default)]
pub struct StatusAtomics {
    pub tempo_bpm: AtomicU32,
    pub beat: AtomicU32,
    pub playing: AtomicBool,
    /// `LooperState as u8`.
    pub looper: AtomicU8,
    pub loop_pos_s: AtomicU32,
    pub loop_len_s: AtomicU32,
    /// Reported latency in host samples.
    pub latency: AtomicU32,
    /// `ControlResolver::overridden_mask()`.
    pub overridden: AtomicU32,
    /// The engine's Hold sampler is engaged (`EngineStatus::hold`).
    pub hold: AtomicBool,
    /// The engine's Reverse (`EngineStatus::reverse`).
    pub reverse: AtomicBool,
    /// The `ControlState::hold` the engine was last given: the status above already reflects
    /// a `hold` param equal to it (the editor syncs the param only then).
    pub hold_sent: AtomicBool,
    /// Buffers processed (wrapping): tells the editor a new status arrived.
    pub buffers: AtomicU32,
}

/// One consistent-enough read of [`StatusAtomics`] (fields are read individually).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusSnapshot {
    pub tempo_bpm: f32,
    pub beat: f32,
    pub playing: bool,
    pub looper: LooperState,
    pub loop_pos_s: f32,
    pub loop_len_s: f32,
    pub latency: u32,
    pub overridden: u32,
    pub hold: bool,
    pub reverse: bool,
    pub hold_sent: bool,
    pub buffers: u32,
}

impl StatusSnapshot {
    /// The engine status this snapshot carries.
    pub fn engine(&self) -> EngineStatus {
        EngineStatus {
            looper: self.looper,
            loop_pos_s: self.loop_pos_s,
            loop_len_s: self.loop_len_s,
            hold: self.hold,
            reverse: self.reverse,
        }
    }
}

fn looper_from_u8(v: u8) -> LooperState {
    match v {
        1 => LooperState::Armed,
        2 => LooperState::Recording,
        3 => LooperState::Playing,
        4 => LooperState::Overdubbing,
        5 => LooperState::Stopped,
        _ => LooperState::Off,
    }
}

fn store_f32(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

impl StatusAtomics {
    pub fn store_from(
        &self,
        ctx: &BlockContext,
        status: &EngineStatus,
        latency: u32,
        overridden: u32,
        hold_sent: bool,
    ) {
        store_f32(&self.tempo_bpm, ctx.tempo_bpm as f32);
        store_f32(&self.beat, ctx.beat as f32);
        self.playing.store(ctx.playing, Ordering::Relaxed);
        self.looper.store(status.looper as u8, Ordering::Relaxed);
        store_f32(&self.loop_pos_s, status.loop_pos_s);
        store_f32(&self.loop_len_s, status.loop_len_s);
        self.latency.store(latency, Ordering::Relaxed);
        self.overridden.store(overridden, Ordering::Relaxed);
        self.hold.store(status.hold, Ordering::Relaxed);
        self.reverse.store(status.reverse, Ordering::Relaxed);
        self.hold_sent.store(hold_sent, Ordering::Relaxed);
        self.buffers.fetch_add(1, Ordering::Relaxed);
    }

    pub fn load(&self) -> StatusSnapshot {
        StatusSnapshot {
            tempo_bpm: load_f32(&self.tempo_bpm),
            beat: load_f32(&self.beat),
            playing: self.playing.load(Ordering::Relaxed),
            looper: looper_from_u8(self.looper.load(Ordering::Relaxed)),
            loop_pos_s: load_f32(&self.loop_pos_s),
            loop_len_s: load_f32(&self.loop_len_s),
            latency: self.latency.load(Ordering::Relaxed),
            overridden: self.overridden.load(Ordering::Relaxed),
            hold: self.hold.load(Ordering::Relaxed),
            reverse: self.reverse.load(Ordering::Relaxed),
            hold_sent: self.hold_sent.load(Ordering::Relaxed),
            buffers: self.buffers.load(Ordering::Relaxed),
        }
    }
}

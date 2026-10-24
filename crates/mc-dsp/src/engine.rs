//! The engine trait and its per-block inputs/outputs.

use crate::controls::ControlState;
use crate::BLOCK;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockContext {
    pub tempo_bpm: f64,
    /// Quarter-note beats at the block's first sample.
    pub beat: f64,
    pub playing: bool,
    pub jumped: bool,
}

/// Bitset of one-shot actions delivered with a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actions(u16);

impl Actions {
    pub const TAP: Actions = Actions(1 << 0);
    pub const REC_PLAY_DUB: Actions = Actions(1 << 1);
    pub const RECORD: Actions = Actions(1 << 2);
    pub const PLAY: Actions = Actions(1 << 3);
    pub const OVERDUB: Actions = Actions(1 << 4);
    pub const STOP: Actions = Actions(1 << 5);
    pub const ERASE: Actions = Actions(1 << 6);
    pub const UNDO: Actions = Actions(1 << 7);
    pub const BURST_PRESS: Actions = Actions(1 << 8);
    pub const BURST_RELEASE: Actions = Actions(1 << 9);
    /// Release the Hold sampler (FUN_080D7BE0(app, 0), as the firmware's bypass FUN_080DC198 and
    /// "copy preset" FUN_080D999A call it), after the block's control changes. Always runs,
    /// Hold on or off. `ControlState::hold` keeps its last value: Hold engages again only on
    /// its next false→true edge.
    pub const HOLD_RELEASE: Actions = Actions(1 << 10);

    pub fn empty() -> Actions {
        Actions(0)
    }
    pub fn insert(&mut self, other: Actions) {
        self.0 |= other.0;
    }
    pub fn contains(self, other: Actions) -> bool {
        self.0 & other.0 == other.0
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooperState {
    Off,
    Armed,
    Recording,
    Playing,
    Overdubbing,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineStatus {
    pub looper: LooperState,
    pub loop_pos_s: f32,
    pub loop_len_s: f32,
    /// The Hold sampler is engaged (the firmware's app+0x58). It can differ from
    /// `ControlState::hold`: a request while the pedal is not engaged is dropped.
    pub hold: bool,
    /// Reverse is on (the firmware's app+0x47D0): new grains play backwards.
    pub reverse: bool,
}

pub trait Engine: Send {
    /// Back to the power-on state. Not required to be real-time safe: `MicrocosmEngine`'s
    /// reset re-creates the engine and allocates, so it must not run on the audio thread (the
    /// plugin swaps in a spare engine instead, `HostAdapter::reset_keeping_engine`).
    fn reset(&mut self);
    /// Extra delay the engine adds, in 48 kHz samples (constant).
    fn latency(&self) -> u32;
    fn process_block(
        &mut self,
        io: &mut [[f32; 2]; BLOCK],
        ctx: &BlockContext,
        controls: &ControlState,
        actions: Actions,
    );
    fn status(&self) -> EngineStatus;
}

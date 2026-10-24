//! Pass-through engine used until real DSP lands.

use crate::controls::ControlState;
use crate::engine::*;
use crate::BLOCK;

#[derive(Default)]
pub struct DryEngine {
    looper_on: bool,
}

impl Engine for DryEngine {
    fn reset(&mut self) {
        self.looper_on = false;
    }
    fn latency(&self) -> u32 {
        0
    }
    fn process_block(
        &mut self,
        _io: &mut [[f32; 2]; BLOCK],
        _ctx: &BlockContext,
        controls: &ControlState,
        _actions: Actions,
    ) {
        self.looper_on = controls.looper_on;
    }
    fn status(&self) -> EngineStatus {
        let looper = if self.looper_on {
            LooperState::Armed
        } else {
            LooperState::Off
        };
        EngineStatus {
            looper,
            loop_pos_s: 0.0,
            loop_len_s: 0.0,
            hold: false,
            reverse: false,
        }
    }
}

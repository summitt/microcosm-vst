//! Editor-side host gesture bookkeeping (no window needed).

use mc_plugin::editor::host_gestures::{param_ptr, OpenGestures};
use mc_plugin::params::MicrocosmParams;
use nih_plug::prelude::*;
use std::sync::Mutex;

#[derive(Default)]
struct MockContext {
    ended: Mutex<Vec<ParamPtr>>,
}

impl GuiContext for MockContext {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Vst3
    }
    fn request_resize(&self) -> bool {
        false
    }
    unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}
    unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, _normalized: f32) {}
    unsafe fn raw_end_set_parameter(&self, param: ParamPtr) {
        self.ended.lock().unwrap().push(param);
    }
    fn get_state(&self) -> PluginState {
        unimplemented!()
    }
    fn set_state(&self, _state: PluginState) {}
}

#[test]
fn closing_mid_drag_ends_open_gestures() {
    let params = MicrocosmParams::default();
    let open = OpenGestures::default();
    open.begin("mix");
    open.begin("preset");
    open.begin("shape");
    open.end("shape");
    assert_eq!(open.open(), vec!["mix", "preset"]);

    let ctx = MockContext::default();
    open.end_all(&ctx, &params);
    let ended = ctx.ended.lock().unwrap().clone();
    assert_eq!(
        ended,
        vec![param_ptr(&params, "mix").unwrap(), param_ptr(&params, "preset").unwrap()]
    );
    assert!(open.open().is_empty());
    // Nothing open: nothing sent.
    open.end_all(&ctx, &params);
    assert_eq!(ctx.ended.lock().unwrap().len(), 2);
}

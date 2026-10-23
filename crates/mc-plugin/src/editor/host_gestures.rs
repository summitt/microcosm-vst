//! Host parameter gestures begun by the editor, so none is left open when the window closes
//! mid-drag (the host would otherwise keep the parameter "touched" forever).
//!
//! The egui user state outlives the window (nih_plug_egui keeps it between openings), so the
//! clean-up lives in the window handle's `Drop` ([`GestureClosingEditor`]), not in the knob
//! state's.

use crate::params::MicrocosmParams;
use nih_plug::prelude::{Editor, GuiContext, ParamPtr, ParentWindowHandle, Params};
use std::any::Any;
use std::sync::{Arc, Mutex};

/// Param IDs with a `begin_set_parameter` not yet matched by an end. Editor thread only.
#[derive(Debug, Default)]
pub struct OpenGestures(Mutex<Vec<&'static str>>);

impl OpenGestures {
    fn ids(&self) -> std::sync::MutexGuard<'_, Vec<&'static str>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn begin(&self, id: &'static str) {
        self.ids().push(id);
    }

    pub fn end(&self, id: &'static str) {
        let mut ids = self.ids();
        if let Some(i) = ids.iter().position(|x| *x == id) {
            ids.remove(i);
        }
    }

    pub fn open(&self) -> Vec<&'static str> {
        self.ids().clone()
    }

    /// Sends `end_set_parameter` for every open gesture and forgets them.
    pub fn end_all(&self, context: &dyn GuiContext, params: &MicrocosmParams) {
        let ids = std::mem::take(&mut *self.ids());
        if ids.is_empty() {
            return;
        }
        let map = params.param_map();
        for id in ids {
            if let Some((_, ptr, _)) = map.iter().find(|(pid, _, _)| pid == id) {
                // SAFETY: the pointer comes from the live `params` borrowed here.
                unsafe { context.raw_end_set_parameter(*ptr) };
            }
        }
    }
}

/// Wraps the egui editor; its window handle ends open gestures when the window closes.
pub struct GestureClosingEditor {
    pub inner: Box<dyn Editor>,
    pub open: Arc<OpenGestures>,
    pub params: Arc<MicrocosmParams>,
}

struct Handle {
    /// Dropped (window closed) after the gestures are ended.
    _inner: Box<dyn Any + Send>,
    context: Arc<dyn GuiContext>,
    open: Arc<OpenGestures>,
    params: Arc<MicrocosmParams>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.open.end_all(self.context.as_ref(), &self.params);
    }
}

impl Editor for GestureClosingEditor {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn Any + Send> {
        let inner = self.inner.spawn(parent, context.clone());
        Box::new(Handle {
            _inner: inner,
            context,
            open: self.open.clone(),
            params: self.params.clone(),
        })
    }

    fn size(&self) -> (u32, u32) {
        self.inner.size()
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.inner.set_scale_factor(factor)
    }

    fn param_value_changed(&self, id: &str, normalized_value: f32) {
        self.inner.param_value_changed(id, normalized_value)
    }

    fn param_modulation_changed(&self, id: &str, modulation_offset: f32) {
        self.inner.param_modulation_changed(id, modulation_offset)
    }

    fn param_values_changed(&self) {
        self.inner.param_values_changed()
    }
}

/// `ParamPtr` lookups for tests and callers that only have an ID.
pub fn param_ptr(params: &MicrocosmParams, id: &str) -> Option<ParamPtr> {
    params
        .param_map()
        .into_iter()
        .find(|(pid, _, _)| pid == id)
        .map(|(_, p, _)| p)
}

//! Editor (stub): an empty 900x660 window filled with the panel background colour.

use crate::params::MicrocosmParams;
use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{self, Color32};
use nih_plug_egui::{create_egui_editor, EguiState};
use std::sync::Arc;

pub const WINDOW_W: u32 = 900;
pub const WINDOW_H: u32 = 660;
/// Panel background (top of the mockup's panel gradient).
const BACKGROUND: Color32 = Color32::from_rgb(0xe9, 0xed, 0xf2);

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(WINDOW_W, WINDOW_H)
}

pub fn create(params: Arc<MicrocosmParams>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        (),
        |_, _| {},
        |ctx, _setter, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BACKGROUND))
                .show(ctx, |_| {});
        },
    )
}

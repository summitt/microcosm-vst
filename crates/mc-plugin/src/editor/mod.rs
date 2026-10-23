//! Editor: branded 900x660 egui window: static frame here, knobs in `knob`, everything else
//! interactive in `panel`.

pub mod assets;
pub mod format;
pub mod host_gestures;
pub mod knob;
pub mod layout;
pub mod panel;
pub mod theme;

use crate::gestures::Shift;
use crate::params::MicrocosmParams;
use crate::shared::Shared;
use layout::Control;
use mc_dsp::{Category, Effect};
use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{
    self, epaint::Vertex, Align2, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(theme::WINDOW_W as u32, theme::WINDOW_H as u32)
}

struct Ui {
    logos: Option<assets::Logos>,
    knobs: knob::Knobs,
    panel: panel::Panel,
    shift: Shift,
    /// Dev-only (debug builds): `MC_UI_FORCE_SHIFT=1` shows the Shift layer without holding a
    /// key, for screenshots. Always false in release builds.
    force_shift: bool,
}

pub fn create(params: Arc<MicrocosmParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    use nih_plug::prelude::Params;
    let open = Arc::new(host_gestures::OpenGestures::default());
    let state = Ui {
        logos: None,
        knobs: knob::Knobs::new(params.param_map(), open.clone()),
        panel: panel::Panel::default(),
        shift: Shift::default(),
        force_shift: force_shift_from_env(),
    };
    let params_for_close = params.clone();
    let inner = create_egui_editor(
        params.editor_state.clone(),
        state,
        |ctx, st| {
            st.logos = assets::Logos::load(ctx);
            // A new window: drags from a previous window ended when it closed.
            st.knobs.cancel_drag();
            st.panel.cancel_drag();
        },
        move |ctx, setter, st| {
            let _keep_params_alive = &params;
            let shift = st.shift.active(ctx.input(|i| i.modifiers.shift) || st.force_shift);
            let overridden = shared.status.overridden.load(Ordering::Relaxed);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::PANEL_TOP))
                .show(ctx, |ui| {
                    paint_frame(ui.painter(), st.logos.as_ref());
                    st.knobs.show(ui, setter, shift, overridden);
                    st.panel.show(ui, setter, &st.knobs, &params, &shared, &mut st.shift);
                });
            // Animate the status strip and LEDs while the editor is open.
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        },
    )?;
    Some(Box::new(host_gestures::GestureClosingEditor {
        inner,
        open,
        params: params_for_close,
    }))
}

#[cfg(debug_assertions)]
fn force_shift_from_env() -> bool {
    std::env::var_os("MC_UI_FORCE_SHIFT").is_some_and(|v| v == "1")
}

#[cfg(not(debug_assertions))]
fn force_shift_from_env() -> bool {
    false
}

fn paint_frame(p: &Painter, logos: Option<&assets::Logos>) {
    let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(theme::WINDOW_W, theme::WINDOW_H));
    p.add(Shape::mesh(gradient(full)));

    p.rect_filled(layout::rect(Control::Strip), 0.0, theme::STRIP_BG);

    if let Some(l) = logos {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let m = Rect::from_min_size(Pos2::new(24.0, 46.0), egui::vec2(88.0, 59.0));
        p.rect_filled(m.expand(4.0), 6.0_f32, theme::LOGO_PLATE);
        p.image(l.microcosm.id(), m, uv, egui::Color32::WHITE);
        let h = Rect::from_min_size(Pos2::new(700.0, 62.0), egui::vec2(170.0, 20.0));
        p.rect_filled(h.expand(5.0), 5.0_f32, theme::LOGO_PLATE);
        p.image(l.hologram.id(), h, uv, egui::Color32::WHITE);
    }

    for cat in [Category::MicroLoop, Category::Granules, Category::Glitch, Category::Multidelay] {
        paint_bank(p, cat);
    }
}

fn paint_bank(p: &Painter, cat: Category) {
    let b = layout::bank_box(cat);
    p.rect_stroke(b, 6.0_f32, Stroke::new(1.5_f32, theme::BANK_OUTLINE), StrokeKind::Inside);
    p.text(
        b.min + egui::vec2(8.0, 4.0),
        Align2::LEFT_TOP,
        cat.name(),
        FontId::proportional(11.0),
        theme::INK,
    );
    let mut rows: Vec<(Control, &str)> = Effect::ALL
        .iter()
        .filter(|e| e.category() == cat)
        .map(|e| (Control::BankLed(*e), e.name()))
        .collect();
    if cat == Category::Multidelay {
        rows.push((Control::UserLed, "USER"));
    }
    // Mockup order within a bank (the layout owns the slot of each effect).
    rows.sort_by(|a, b| {
        let (ra, rb) = (layout::rect(a.0).min.y, layout::rect(b.0).min.y);
        ra.partial_cmp(&rb).unwrap()
    });
    for (c, label) in rows {
        let r = layout::rect(c);
        p.circle_filled(r.left_center() + egui::vec2(6.0, 0.0), 4.0, theme::LED_OFF);
        p.text(
            r.left_center() + egui::vec2(18.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(10.0),
            theme::INK,
        );
    }
}

/// Diagonal (top-left to bottom-right) two-colour gradient over `r`.
fn gradient(r: Rect) -> Mesh {
    let mut m = Mesh::default();
    let uv = egui::epaint::WHITE_UV;
    let c = [theme::PANEL_TOP, theme::PANEL_TOP.lerp_to_gamma(theme::PANEL_BOTTOM, 0.5_f32), theme::PANEL_TOP.lerp_to_gamma(theme::PANEL_BOTTOM, 0.5_f32), theme::PANEL_BOTTOM];
    let pts = [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()];
    for (pos, color) in pts.iter().zip(c) {
        m.vertices.push(Vertex { pos: *pos, uv, color });
    }
    m.indices.extend([0, 1, 2, 1, 2, 3]);
    m
}

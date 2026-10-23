//! Knob maths (pure) and the egui knob widget.

use super::format::{hover_text, knob_label};
use super::host_gestures::OpenGestures;
use super::layout::{self, Control, KnobId};
use super::theme;
use nih_plug::prelude::{ParamPtr, ParamSetter};
use nih_plug_egui::egui::{self, Align2, Color32, FontId, Painter, Pos2, Sense, Stroke};
use std::collections::HashMap;
use std::sync::Arc;

/// Total pointer sweep in degrees: min at -135, max at +135, 0 = straight up.
pub const SWEEP_DEG: f32 = 270.0;

const DRAG_PX: f32 = 200.0;
const DRAG_PX_FINE: f32 = 1000.0;
const SCROLL_STEP: f32 = 0.01;
/// Scroll pixels that count as one wheel notch.
const SCROLL_PX_PER_NOTCH: f32 = 40.0;

pub fn angle_for(value: f32) -> f32 {
    (value.clamp(0.0, 1.0) - 0.5) * SWEEP_DEG
}

/// New normalised value after dragging `dy_px` screen pixels (positive = down) from `start`.
pub fn drag_value(start: f32, dy_px: f32, fine: bool) -> f32 {
    let full = if fine { DRAG_PX_FINE } else { DRAG_PX };
    (start - dy_px / full).clamp(0.0, 1.0)
}

/// Snaps `v` to the nearest step centre of a stepped (enum) param; continuous params pass through.
pub fn snap_normalized(v: f32, step_count: Option<usize>) -> f32 {
    match step_count {
        Some(n) if n > 0 => ((v.clamp(0.0, 1.0) * n as f32).round() / n as f32).clamp(0.0, 1.0),
        _ => v.clamp(0.0, 1.0),
    }
}

/// Value after scrolling `notches` wheel notches. Continuous params move 1/100 per notch;
/// stepped params move `notches.round()` whole steps from their current step.
pub fn scroll_value(cur: f32, notches: f32, step_count: Option<usize>) -> f32 {
    match step_count {
        Some(n) if n > 0 => {
            let idx = (cur.clamp(0.0, 1.0) * n as f32).round() + notches.round();
            (idx.clamp(0.0, n as f32)) / n as f32
        }
        _ => (cur + notches * SCROLL_STEP).clamp(0.0, 1.0),
    }
}

/// Param ID driven by a knob (`shift` selects the Shift-layer function).
pub fn knob_param(k: KnobId, shift: bool) -> &'static str {
    use KnobId::*;
    match (k, shift) {
        (Activity, _) => "activity",
        (Shape, false) => "shape",
        (Shape, true) => "mod_rate",
        (Filter, false) => "filter",
        (Filter, true) => "resonance",
        (Mix, false) => "mix",
        (Mix, true) => "fx_volume",
        (Time, false) => "subdivision",
        (Time, true) => "looper_speed",
        (Repeats, false) => "repeats",
        (Repeats, true) => "mod_depth",
        (Space, false) => "space",
        (Space, true) => "reverb_mode",
        (LoopLevel, false) => "loop_level",
        (LoopLevel, true) => "loop_fade",
    }
}

/// Bit of `ControlResolver::overridden_mask` for a knob param ID (0 if it has none).
fn override_bit(id: &str) -> u32 {
    let order = [
        "activity", "shape", "filter", "mix", "repeats", "space", "loop_level", "subdivision",
        "mod_rate", "resonance", "fx_volume", "mod_depth", "loop_fade", "looper_speed",
        "reverb_mode",
    ];
    order.iter().position(|x| *x == id).map_or(0, |i| 1 << i)
}

/// Editor-side knob state: param handles plus the drag in progress.
pub struct Knobs {
    params: HashMap<String, ParamPtr>,
    drag: Option<Drag>,
    scroll_acc: f32,
    /// Gestures begun and not yet ended, closed by the window handle if the editor shuts.
    open: Arc<OpenGestures>,
}

#[derive(Clone, Copy)]
struct Drag {
    knob: KnobId,
    param: &'static str,
    start: f32,
    dy: f32,
    fine: bool,
}

impl Knobs {
    /// `params` must stay alive as long as this value (the editor holds the `Arc`).
    pub fn new(map: Vec<(String, ParamPtr, String)>, open: Arc<OpenGestures>) -> Self {
        Self {
            params: map.into_iter().map(|(id, p, _)| (id, p)).collect(),
            drag: None,
            scroll_acc: 0.0,
            open,
        }
    }

    /// Forget a drag cut short by the window closing (its gesture was already ended).
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    fn ptr(&self, id: &str) -> Option<ParamPtr> {
        self.params.get(id).copied()
    }

    fn steps(&self, id: &str) -> Option<usize> {
        // SAFETY: see `value`.
        self.ptr(id).and_then(|p| unsafe { p.step_count() })
    }

    fn value(&self, id: &str) -> f32 {
        // SAFETY: the pointers come from the live `Arc<MicrocosmParams>` held by the editor.
        self.ptr(id).map_or(0.0, |p| unsafe { p.unmodulated_normalized_value() })
    }

    fn display(&self, id: &str) -> String {
        self.ptr(id)
            .map(|p| unsafe { p.normalized_value_to_string(p.unmodulated_normalized_value(), true) })
            .unwrap_or_default()
    }

    pub(super) fn set(&self, setter: &ParamSetter, id: &str, v: f32) {
        if let Some(p) = self.ptr(id) {
            // SAFETY: see `value`.
            unsafe { setter.raw_context.raw_set_parameter_normalized(p, v) };
        }
    }

    /// One complete gesture (begin, set, end) for discrete controls.
    pub(super) fn set_once(&self, setter: &ParamSetter, id: &'static str, v: f32) {
        self.begin(setter, id);
        self.set(setter, id, v);
        self.end(setter, id);
    }

    pub(super) fn begin(&self, setter: &ParamSetter, id: &'static str) {
        if let Some(p) = self.ptr(id) {
            self.open.begin(id);
            unsafe { setter.raw_context.raw_begin_set_parameter(p) };
        }
    }

    pub(super) fn end(&self, setter: &ParamSetter, id: &'static str) {
        if let Some(p) = self.ptr(id) {
            self.open.end(id);
            unsafe { setter.raw_context.raw_end_set_parameter(p) };
        }
    }

    /// Draws and handles all eight knobs. `overridden` is the status mask.
    pub fn show(&mut self, ui: &mut egui::Ui, setter: &ParamSetter, shift: bool, overridden: u32) {
        let (fine, scroll) = ui.input(|i| (i.modifiers.command, i.raw_scroll_delta.y));
        for k in KnobId::GRID {
            let rect = layout::rect(Control::Knob(k));
            let resp = ui.interact(rect, egui::Id::new(("knob", k)), Sense::click_and_drag());
            let id = knob_param(k, shift);

            if resp.double_clicked() {
                if let Some(p) = self.ptr(id) {
                    self.begin(setter, id);
                    self.set(setter, id, unsafe { p.default_normalized_value() });
                    self.end(setter, id);
                }
            } else if resp.drag_started() {
                self.drag = Some(Drag { knob: k, param: id, start: self.value(id), dy: 0.0, fine });
                self.begin(setter, id);
            }
            if let Some(d) = self.drag.as_mut() {
                if d.knob == k && resp.dragged() {
                    if d.fine != fine {
                        // Modifier changed mid-drag: continue from the current position.
                        d.start = drag_value(d.start, d.dy, d.fine);
                        d.dy = 0.0;
                        d.fine = fine;
                    }
                    d.dy += resp.drag_delta().y;
                    let (param, v) = (d.param, drag_value(d.start, d.dy, d.fine));
                    let v = snap_normalized(v, self.steps(param));
                    self.set(setter, param, v);
                }
            }
            if resp.drag_stopped() {
                if let Some(d) = self.drag {
                    if d.knob == k {
                        self.end(setter, d.param);
                        self.drag = None;
                    }
                }
            }
            if resp.hovered() && scroll != 0.0 && self.drag.is_none() {
                let mut notches = scroll / SCROLL_PX_PER_NOTCH;
                if self.steps(id).is_some() {
                    // Stepped: accumulate until a whole notch has been scrolled.
                    self.scroll_acc += notches;
                    notches = self.scroll_acc.trunc();
                    self.scroll_acc -= notches;
                }
                if notches != 0.0 {
                    let v = scroll_value(self.value(id), notches, self.steps(id));
                    self.begin(setter, id);
                    self.set(setter, id, v);
                    self.end(setter, id);
                }
            }

            let primary_id = knob_param(k, false);
            let shift_id = knob_param(k, true);
            let (label, sec) = knob_label(k);
            let has_shift_fn = shift_id != primary_id;
            let shown = self.drag.filter(|d| d.knob == k).map_or(id, |d| d.param);
            let value = self.value(shown);
            paint_knob(ui.painter(), rect.center(), value, shift && has_shift_fn, resp.hovered());
            paint_labels(ui.painter(), rect, label, sec, shift && has_shift_fn);

            let over = (override_bit(primary_id) | override_bit(shift_id)) & overridden != 0;
            let tip = hover_text(
                (label, self.display(primary_id)),
                sec.filter(|_| has_shift_fn).map(|s| (s, self.display(shift_id))),
                over,
            );
            resp.on_hover_text(tip);
        }
    }
}

fn paint_labels(p: &Painter, r: egui::Rect, label: &str, sec: Option<&str>, shift: bool) {
    let (main_col, sec_col) = if shift {
        (theme::INK_SECONDARY, theme::INK)
    } else {
        (theme::INK, theme::INK_SECONDARY)
    };
    let x = r.center().x;
    p.text(Pos2::new(x, r.max.y + 6.0), Align2::CENTER_TOP, label, FontId::proportional(11.0), main_col);
    if let Some(s) = sec {
        p.text(Pos2::new(x, r.max.y + 20.0), Align2::CENTER_TOP, s, FontId::proportional(8.5), sec_col);
    }
}

fn paint_knob(p: &Painter, c: Pos2, value: f32, shift_layer: bool, hovered: bool) {
    let r = layout::KNOB_SIZE / 2.0;
    // Ring and cap: concentric discs shifted toward the light source fake a radial gradient.
    p.circle_filled(c + egui::vec2(0.0, 2.0), r, Color32::from_black_alpha(50));
    p.circle_filled(c, r, Color32::from_rgb(0x10, 0x12, 0x18));
    let steps = 7;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let g = (0x22 as f32 + t * 0x30 as f32) as u8;
        p.circle_filled(
            c + egui::vec2(-3.0, -4.0) * t,
            (r - 3.0) * (1.0 - 0.85 * t),
            Color32::from_rgb(g, g, g + 6),
        );
    }
    let ring = if shift_layer { theme::LED_AMBER } else if hovered { theme::BAR_GLOW } else { Color32::from_rgb(0x3a, 0x3f, 0x52) };
    p.circle_stroke(c, r - 0.5, Stroke::new(1.5_f32, ring));
    let a = angle_for(value).to_radians();
    let dir = egui::vec2(a.sin(), -a.cos());
    let pointer = if shift_layer { theme::LED_AMBER } else { Color32::from_rgb(0xf2, 0xf4, 0xfa) };
    p.line_segment([c + dir * (r * 0.38), c + dir * (r - 5.0)], Stroke::new(2.5_f32, pointer));
}

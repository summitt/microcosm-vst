//! Interactive pedal face besides the knobs: preset selector, bank LEDs, indicator bars,
//! phrase-looper panel, SELECT/SHIFT, footswitches and the status strip.

use super::format::{bar_states, strip_text, BarLook, SlotEffect};
use super::knob::Knobs;
use super::layout::{self, Control, FootId, LooperOpt};
use super::theme;
use crate::gestures::{press_travel, Footswitches, Gesture, Selector, Shift, ToggleTarget, UiOutput};
use crate::params::MicrocosmParams;
use crate::shared::{Shared, StatusSnapshot, UiCommand};
use mc_dsp::{Effect, EngineStatus, LooperState, PresetId, PRESET_COUNT};
use nih_plug::prelude::ParamSetter;
use nih_plug_egui::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
};
use std::collections::VecDeque;

/// Vertical drag distance that counts as one selector detent.
pub const DETENT_PX: f32 = 24.0;
/// Scroll pixels that count as one wheel notch.
const SCROLL_PX_PER_NOTCH: f32 = 40.0;

pub struct Panel {
    selector: Selector,
    feet: Footswitches,
    /// Commands the audio queue could not take yet; retried every frame so no click is lost.
    pending: VecDeque<UiCommand>,
    drag_acc: f32,
    scroll_acc: f32,
    /// A host gesture on `preset` is open for the selector drag in progress.
    sel_gesture: bool,
    sel_down: bool,
    /// Pointer position and travel so far for the selector press in progress.
    sel_origin: Option<(f32, f32)>,
    sel_last_travel: f32,
    foot_down: [bool; 3],
    shift_down: bool,
    /// The strip's USER-slot effect, read from the store once per selection.
    slot_effect: SlotEffect,
    /// Turns the `hold` param off after the engine released Hold.
    hold_sync: HoldSync,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            selector: Selector::default(),
            feet: Footswitches::default(),
            pending: VecDeque::new(),
            drag_acc: 0.0,
            scroll_acc: 0.0,
            sel_gesture: false,
            sel_down: false,
            sel_origin: None,
            sel_last_travel: 0.0,
            foot_down: [false; 3],
            shift_down: false,
            slot_effect: SlotEffect::default(),
            hold_sync: HoldSync::default(),
        }
    }
}

/// Press/release edges of a widget, including a click that both starts and ends in one frame.
fn edges(resp: &Response, prev: &mut bool) -> (bool, bool) {
    let down = resp.is_pointer_button_down_on();
    let (mut d, mut u) = (down && !*prev, !down && *prev);
    if !down && !*prev && resp.clicked() {
        d = true;
        u = true;
    }
    *prev = down;
    (d, u)
}

fn preset_norm(p: PresetId) -> f32 {
    p.0 as f32 / (PRESET_COUNT - 1) as f32
}

/// Preset after clicking an effect name: that effect, same variant.
pub fn preset_for_effect(current: PresetId, e: Effect) -> PresetId {
    let idx = Effect::ALL.iter().position(|x| *x == e).unwrap_or(0) as u8;
    PresetId(idx * 4 + current.variant())
}

/// Preset after clicking an indicator bar: same effect (or user bank), variant `v`.
pub fn preset_for_variant(current: PresetId, v: u8) -> PresetId {
    PresetId(current.0 / 4 * 4 + v.min(3))
}

/// The `hold` param change that makes it match the engine (`status`, authoritative), if any:
/// `(Hold, false)` when the param is on and the engine's Hold is not (released by the engage,
/// the bypass or a copy, or a request dropped). Never turns the param on.
pub fn sync_from_status(status: &EngineStatus, hold_param: bool) -> Option<(ToggleTarget, bool)> {
    (hold_param && !status.hold).then_some((ToggleTarget::Hold, false))
}

/// [`sync_from_status`] at most once per status the audio thread publishes, and only once the
/// engine was given the current `hold` param (`hold_sent`). Before that the status is older
/// than the param, and syncing would undo a click the host has not processed yet (a host that
/// is not processing publishes nothing new).
#[derive(Clone, Copy, Debug, Default)]
pub struct HoldSync {
    /// `StatusSnapshot::buffers` of the status the last sync acted on.
    synced_at: Option<u32>,
}

impl HoldSync {
    pub fn step(&mut self, status: &StatusSnapshot, hold_param: bool) -> Option<(ToggleTarget, bool)> {
        if status.hold_sent != hold_param || self.synced_at == Some(status.buffers) {
            return None;
        }
        let out = sync_from_status(&status.engine(), hold_param);
        if out.is_some() {
            self.synced_at = Some(status.buffers);
        }
        out
    }
}

impl Panel {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        setter: &ParamSetter,
        knobs: &Knobs,
        params: &MicrocosmParams,
        shared: &Shared,
        shift: &mut Shift,
    ) {
        let now_ms = (ui.input(|i| i.time) * 1000.0) as u64;
        let time = ui.input(|i| i.time) as f32;
        let status = shared.status.load();
        let preset = PresetId(params.preset.value().clamp(0, PRESET_COUNT as i32 - 1) as u8);

        // The engine is the source of truth: Hold it released (engage, bypass, copy) turns the
        // param off here, on the GUI thread (the audio thread never writes params).
        if let Some((t, v)) = self.hold_sync.step(&status, params.hold.value()) {
            self.emit(Some(UiOutput::Toggle(t, v)), setter, knobs);
        }
        let ctrl = params.controls();

        self.flush(shared);
        self.selector_ui(ui, setter, knobs, params, shared, preset, now_ms);
        self.bank_ui(ui, setter, knobs, preset);
        self.bars_ui(ui, setter, knobs, preset, status.reverse, status.looper);
        self.looper_ui(ui, setter, knobs, params, status.looper, time);
        self.shift_ui(ui, shift, now_ms);
        self.feet_ui(ui, setter, knobs, params, &ctrl, status.hold, now_ms);

        // Hold gestures fire while the button is still down.
        for _ in 0..2 {
            let out = self.feet.tick(now_ms, &ctrl);
            self.emit(out, setter, knobs);
        }
        let cp = shared.copy_pending.load(std::sync::atomic::Ordering::Relaxed);
        let out = self.selector.tick(now_ms, preset, cp);
        self.emit(out, setter, knobs);
        self.flush(shared);

        let text = strip_text(
            preset,
            self.strip_effect(params, preset),
            &status,
            ctrl.subdivision,
            status.reverse,
        );
        paint_strip(ui.painter(), &text);
    }

    /// The factory preset the engine runs for `preset` (the DSP note): a USER slot's saved
    /// effect, read without blocking the audio thread's lock, once per selection.
    fn strip_effect(&mut self, params: &MicrocosmParams, preset: PresetId) -> PresetId {
        use std::sync::TryLockError;
        let session = params.preset_session.load();
        self.slot_effect.effect(preset, session, || {
            let saved = |s: &crate::user_presets::UserPresets| s.get(preset).map(|p| p.effect_preset);
            match params.user_presets.try_lock() {
                Ok(store) => Some(saved(&store)),
                Err(TryLockError::Poisoned(p)) => Some(saved(&p.into_inner())),
                Err(TryLockError::WouldBlock) => None,
            }
        })
    }

    /// Forget an in-progress selector press/drag cut short by the window closing (its host
    /// gesture was already ended).
    pub(super) fn cancel_drag(&mut self) {
        self.selector = Selector::default();
        self.sel_gesture = false;
        self.sel_down = false;
        self.drag_acc = 0.0;
    }

    fn flush(&mut self, shared: &Shared) {
        while let Some(c) = self.pending.front().copied() {
            if shared.commands.push(c).is_err() {
                break;
            }
            self.pending.pop_front();
        }
    }

    fn emit(&mut self, out: Option<UiOutput>, setter: &ParamSetter, knobs: &Knobs) {
        match out {
            Some(UiOutput::Actions(a)) => self.pending.push_back(UiCommand::Actions(a)),
            Some(UiOutput::PresetOp(k)) => self.pending.push_back(UiCommand::PresetOp(k)),
            Some(UiOutput::Toggle(t, v)) => {
                let id = match t {
                    ToggleTarget::Bypass => "bypass",
                    ToggleTarget::Hold => "hold",
                    ToggleTarget::Reverse => "reverse",
                };
                knobs.set_once(setter, id, if v { 1.0 } else { 0.0 });
            }
            None => {}
        }
    }

    fn set_preset(&self, setter: &ParamSetter, knobs: &Knobs, p: PresetId) {
        knobs.set_once(setter, "preset", preset_norm(p));
    }

    #[allow(clippy::too_many_arguments)]
    fn selector_ui(
        &mut self,
        ui: &mut egui::Ui,
        setter: &ParamSetter,
        knobs: &Knobs,
        params: &MicrocosmParams,
        shared: &Shared,
        preset: PresetId,
        now_ms: u64,
    ) {
        let r = layout::rect(Control::SelectorKnob);
        let resp = ui.interact(r, egui::Id::new("selector"), Sense::click_and_drag());
        let (d, u) = edges(&resp, &mut self.sel_down);
        let cp = shared.copy_pending.load(std::sync::atomic::Ordering::Relaxed);
        let reverse = params.reverse.value();
        if d {
            self.drag_acc = 0.0;
            self.sel_origin = resp.interact_pointer_pos().map(|p| (p.x, p.y));
            self.sel_last_travel = 0.0;
            let out = self.selector.press(Gesture::Down, now_ms, preset, cp, reverse);
            self.emit(out, setter, knobs);
        }

        // Any pointer travel or scroll during the press makes it a rotation (no hold, no click).
        let scroll = if resp.hovered() { ui.input(|i| i.raw_scroll_delta.y) } else { 0.0 };
        // egui reports `dragged()` only after ~6 px, so measure from the press origin instead.
        let mut travel = 0.0;
        if resp.is_pointer_button_down_on() {
            if let (Some(o), Some(p)) = (self.sel_origin, resp.interact_pointer_pos()) {
                let total = press_travel(o, (p.x, p.y));
                travel = (total - self.sel_last_travel).max(0.0);
                self.sel_last_travel = self.sel_last_travel.max(total);
            }
        }
        self.selector.motion(travel, scroll != 0.0);

        // One host gesture spans the whole selector drag, like the knobs.
        if resp.drag_started() && !self.sel_gesture {
            knobs.begin(setter, "preset");
            self.sel_gesture = true;
        }
        let mut drag_detents = 0;
        if resp.dragged() {
            self.drag_acc -= resp.drag_delta().y; // drag up = next preset
            let n = (self.drag_acc / DETENT_PX).trunc();
            self.drag_acc -= n * DETENT_PX;
            drag_detents = n as i32;
        }
        let mut scroll_detents = 0;
        if scroll != 0.0 {
            self.scroll_acc += scroll / SCROLL_PX_PER_NOTCH;
            let n = self.scroll_acc.trunc();
            self.scroll_acc -= n;
            scroll_detents = n as i32;
        }
        let detents = drag_detents + scroll_detents;
        if detents != 0 {
            let next = self.selector.rotate(preset, detents);
            if self.sel_gesture {
                knobs.set(setter, "preset", preset_norm(next));
            } else {
                self.set_preset(setter, knobs, next);
            }
        }
        if self.sel_gesture && (resp.drag_stopped() || (!resp.is_pointer_button_down_on() && !resp.dragged())) {
            knobs.end(setter, "preset");
            self.sel_gesture = false;
        }
        if u {
            let out = self.selector.press(Gesture::Up, now_ms, preset, cp, reverse);
            self.emit(out, setter, knobs);
        }

        let p = ui.painter();
        paint_dial(p, r, preset.0 as f32 / (PRESET_COUNT - 1) as f32, resp.hovered());
        let sub = if cp && preset.is_user() { "SAVE" } else { "COPY (hold)" };
        let y = r.max.y + 8.0;
        p.text(Pos2::new(r.center().x, y), Align2::CENTER_TOP, "FWD/REV", FontId::proportional(9.0), theme::INK);
        p.text(Pos2::new(r.center().x, y + 12.0), Align2::CENTER_TOP, sub, FontId::proportional(9.0), theme::INK_SECONDARY);
        resp.on_hover_text(format!("{} · drag or scroll to change, click = FWD/REV, hold = copy/save", preset.name()));
    }

    fn bank_ui(&mut self, ui: &mut egui::Ui, setter: &ParamSetter, knobs: &Knobs, preset: PresetId) {
        let mut rows: Vec<(Control, Option<Effect>)> =
            Effect::ALL.iter().map(|e| (Control::BankLed(*e), Some(*e))).collect();
        rows.push((Control::UserLed, None));
        for (c, e) in rows {
            let r = layout::rect(c);
            let resp = ui.interact(r, egui::Id::new(("bank", c)), Sense::click());
            if resp.clicked() {
                let next = match e {
                    Some(e) => preset_for_effect(preset, e),
                    None => PresetId(mc_dsp::FACTORY_COUNT),
                };
                self.set_preset(setter, knobs, next);
            }
            let lit = match e {
                Some(e) => preset.effect() == Some(e),
                None => preset.is_user(),
            };
            let centre = r.left_center() + egui::vec2(6.0, 0.0);
            if lit {
                led(ui.painter(), centre, 4.0, theme::LED_AMBER, true);
            } else if resp.hovered() {
                ui.painter().circle_stroke(centre, 5.5, Stroke::new(1.0_f32, theme::BAR_GLOW));
            }
        }
    }

    fn bars_ui(
        &mut self,
        ui: &mut egui::Ui,
        setter: &ParamSetter,
        knobs: &Knobs,
        preset: PresetId,
        reverse: bool,
        looper: LooperState,
    ) {
        let looks = bar_states(preset, reverse, looper);
        for i in 0..4u8 {
            let r = layout::rect(Control::Bar(i));
            let resp = ui.interact(r, egui::Id::new(("bar", i)), Sense::click());
            if resp.clicked() {
                self.set_preset(setter, knobs, preset_for_variant(preset, i));
            }
            let col = look_colour(looks[i as usize]);
            let p = ui.painter();
            if looks[i as usize] != BarLook::White {
                p.rect_filled(r.expand(4.0), 6.0_f32, col.gamma_multiply(0.22));
            }
            p.rect_filled(r, 3.0_f32, col);
            p.rect_stroke(r, 3.0_f32, Stroke::new(1.0_f32, Color32::from_black_alpha(60)), StrokeKind::Inside);
            resp.on_hover_text(format!("Variant {}", (b'A' + i) as char));
        }
    }

    fn looper_ui(
        &mut self,
        ui: &mut egui::Ui,
        setter: &ParamSetter,
        knobs: &Knobs,
        params: &MicrocosmParams,
        looper: LooperState,
        time: f32,
    ) {
        let b = layout::LOOPER_PANEL;
        ui.painter().rect_stroke(b, 6.0_f32, Stroke::new(1.5_f32, theme::BANK_OUTLINE), StrokeKind::Inside);

        let on = params.looper_on.value();
        let exists = matches!(
            looper,
            LooperState::Recording | LooperState::Playing | LooperState::Overdubbing | LooperState::Stopped
        );
        let r = layout::rect(Control::LooperButton);
        let resp = ui.interact(r, egui::Id::new("looper_button"), Sense::click());
        if resp.clicked() {
            knobs.set_once(setter, "looper_on", if on { 0.0 } else { 1.0 });
        }
        let lit = if exists {
            true
        } else if looper == LooperState::Armed {
            (time * 5.0).sin() > 0.0
        } else {
            false
        };
        button_face(ui.painter(), r, "PHRASE LOOPER", on || exists, resp.hovered());
        led(ui.painter(), r.left_center() + egui::vec2(-9.0, 0.0), 4.0, theme::LED_AMBER, lit);
        resp.on_hover_text("Phrase Looper on/off");

        let r = layout::rect(Control::LooperReverseButton);
        let resp = ui.interact(r, egui::Id::new("looper_reverse"), Sense::click());
        let rev = params.looper_reverse.value();
        if resp.clicked() {
            knobs.set_once(setter, "looper_reverse", if rev { 0.0 } else { 1.0 });
        }
        button_face(ui.painter(), r, "REVERSE", rev, resp.hovered());
        resp.on_hover_text("Play the loop backwards");

        for (opt, id, label, right) in [
            (LooperOpt::PreFx, "looper_pre_fx", "PRE-FX", false),
            (LooperOpt::LooperOnly, "looper_only", "LOOPER ONLY", false),
            (LooperOpt::Burst, "looper_burst", "BURST", true),
            (LooperOpt::Quantize, "looper_quantize", "QUANTIZE", true),
        ] {
            let r = layout::rect(Control::LooperOptLed(opt));
            let resp = ui.interact(r, egui::Id::new(("looper_opt", opt)), Sense::click());
            let v = match opt {
                LooperOpt::PreFx => params.looper_pre_fx.value(),
                LooperOpt::LooperOnly => params.looper_only.value(),
                LooperOpt::Burst => params.looper_burst.value(),
                LooperOpt::Quantize => params.looper_quantize.value(),
            };
            if resp.clicked() {
                knobs.set_once(setter, id, if v { 0.0 } else { 1.0 });
            }
            let p = ui.painter();
            let (led_pos, text_pos, anchor) = if right {
                (r.right_center() - egui::vec2(6.0, 0.0), r.right_center() - egui::vec2(18.0, 0.0), Align2::RIGHT_CENTER)
            } else {
                (r.left_center() + egui::vec2(6.0, 0.0), r.left_center() + egui::vec2(18.0, 0.0), Align2::LEFT_CENTER)
            };
            led(p, led_pos, 4.0, theme::LED_AMBER, v);
            p.text(text_pos, anchor, label, FontId::proportional(10.0), theme::INK);
            resp.on_hover_text(label);
        }
    }

    fn shift_ui(&mut self, ui: &mut egui::Ui, shift: &mut Shift, now_ms: u64) {
        let r = layout::rect(Control::ShiftButton);
        let resp = ui.interact(r, egui::Id::new("shift"), Sense::click_and_drag());
        let (d, u) = edges(&resp, &mut self.shift_down);
        if d {
            shift.button(Gesture::Down, now_ms);
        }
        if u {
            shift.button(Gesture::Up, now_ms);
        }
        let on = shift.latched();
        let p = ui.painter();
        p.circle_filled(r.center(), 11.0, if on { theme::LED_AMBER } else { Color32::from_rgb(0xf5, 0xf5, 0xf5) });
        p.circle_stroke(r.center(), 11.0, Stroke::new(2.0_f32, Color32::from_rgb(0x6b, 0x71, 0x7b)));
        let x = r.max.x + 10.0;
        let y = r.center().y;
        p.text(Pos2::new(x, y), Align2::LEFT_CENTER, "SELECT / SHIFT", FontId::proportional(9.0), theme::INK);
        led(p, Pos2::new(x + 94.0, y), 4.0, theme::LED_AMBER, true);
        p.text(Pos2::new(x + 104.0, y), Align2::LEFT_CENTER, "SUBDIV", FontId::proportional(9.0), theme::INK);
        let tempo = Pos2::new(x + 154.0, y);
        led(p, tempo, 4.0, Color32::from_rgb(0xb4, 0xb9, 0xc6), false);
        p.text(tempo + egui::vec2(10.0, 0.0), Align2::LEFT_CENTER, "TEMPO", FontId::proportional(9.0), theme::INK_SECONDARY);
        resp.on_hover_text("Click to toggle the Shift layer (or hold the Shift key)");
        let tip = ui.interact(
            Rect::from_center_size(tempo + egui::vec2(24.0, 0.0), egui::vec2(60.0, 16.0)),
            egui::Id::new("tempo_led"),
            Sense::hover(),
        );
        tip.on_hover_text("Tempo follows DAW");
    }

    #[allow(clippy::too_many_arguments)]
    fn feet_ui(
        &mut self,
        ui: &mut egui::Ui,
        setter: &ParamSetter,
        knobs: &Knobs,
        params: &MicrocosmParams,
        ctrl: &mc_dsp::ControlState,
        engine_hold: bool,
        now_ms: u64,
    ) {
        for (i, f) in [FootId::Left, FootId::Middle, FootId::Right].into_iter().enumerate() {
            let r = layout::rect(Control::Footswitch(f));
            let resp = ui.interact(r, egui::Id::new(("foot", f)), Sense::click_and_drag());
            let (d, u) = edges(&resp, &mut self.foot_down[i]);
            for (happened, g) in [(d, Gesture::Down), (u, Gesture::Up)] {
                if !happened {
                    continue;
                }
                let out = match f {
                    FootId::Left => self.feet.left(g, now_ms, ctrl),
                    FootId::Middle => self.feet.middle(g, now_ms, params.bypass.value()),
                    FootId::Right => self.feet.right(g, now_ms, ctrl),
                };
                self.emit(out, setter, knobs);
            }
            let (title, sub, active) = match f {
                FootId::Left => ("TAP", "REC/PLAY/DUB", false),
                FootId::Middle => ("BYPASS", "", params.bypass.value()),
                // The engine's Hold, not the param: the light shows what is heard.
                FootId::Right => ("HOLD", "STOP/ERASE", engine_hold),
            };
            let p = ui.painter();
            paint_foot(p, r, self.foot_down[i], active);
            if f == FootId::Middle {
                p.text(Pos2::new(r.center().x, r.max.y + 8.0), Align2::CENTER_TOP, title, FontId::proportional(10.0), theme::INK);
            } else {
                p.text(Pos2::new(r.center().x, r.min.y - 26.0), Align2::CENTER_TOP, title, FontId::proportional(10.0), theme::INK);
                p.text(Pos2::new(r.center().x, r.min.y - 13.0), Align2::CENTER_TOP, sub, FontId::proportional(8.5), theme::INK_SECONDARY);
            }
            resp.on_hover_text(match f {
                FootId::Left => "Tap / record-play-overdub; hold = undo",
                FootId::Middle => "Bypass",
                FootId::Right => "Hold sampler / stop; hold with looper = erase",
            });
        }
    }
}

fn look_colour(l: BarLook) -> Color32 {
    match l {
        BarLook::White => theme::BAR_WHITE,
        BarLook::Amber => theme::BAR_ACTIVE,
        BarLook::Red => Color32::from_rgb(0xff, 0x4d, 0x4d),
        BarLook::Green => Color32::from_rgb(0x4f, 0xd1, 0x8b),
        BarLook::Yellow => Color32::from_rgb(0xff, 0xe0, 0x4a),
        BarLook::Blue => Color32::from_rgb(0x4d, 0x8c, 0xff),
    }
}

/// LED dot; `lit` adds a glow.
fn led(p: &Painter, c: Pos2, r: f32, col: Color32, lit: bool) {
    if lit {
        p.circle_filled(c, r + 4.0, col.gamma_multiply(0.18));
        p.circle_filled(c, r + 2.0, col.gamma_multiply(0.3));
        p.circle_filled(c, r, col);
    } else {
        p.circle_filled(c, r, theme::LED_OFF);
    }
}

fn button_face(p: &Painter, r: Rect, label: &str, active: bool, hovered: bool) {
    let fill = if active { Color32::from_rgb(0x2b, 0x3a, 0x7a) } else if hovered { Color32::from_rgb(0xdb, 0xe2, 0xee) } else { Color32::from_rgb(0xf2, 0xf5, 0xfa) };
    p.rect_filled(r, 5.0_f32, fill);
    p.rect_stroke(r, 5.0_f32, Stroke::new(1.5_f32, theme::BANK_OUTLINE), StrokeKind::Inside);
    let text = if active { Color32::WHITE } else { theme::INK };
    p.text(r.center() + egui::vec2(6.0, 0.0), Align2::CENTER_CENTER, label, FontId::proportional(9.5), text);
}

/// The big preset knob with a pointer mapped over the full preset range.
fn paint_dial(p: &Painter, r: Rect, value: f32, hovered: bool) {
    let c = r.center();
    let rad = r.width() / 2.0;
    p.circle_filled(c + egui::vec2(0.0, 3.0), rad, Color32::from_black_alpha(55));
    p.circle_filled(c, rad, Color32::from_rgb(0x0d, 0x10, 0x17));
    let steps = 8;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let g = (0x24 as f32 + t * 0x32 as f32) as u8;
        p.circle_filled(c + egui::vec2(-4.0, -5.0) * t, (rad - 4.0) * (1.0 - 0.85 * t), Color32::from_rgb(g, g, g + 6));
    }
    let ring = if hovered { theme::BAR_GLOW } else { Color32::from_rgb(0x3a, 0x3f, 0x52) };
    p.circle_stroke(c, rad - 0.5, Stroke::new(1.5_f32, ring));
    let a = ((value - 0.5) * 270.0).to_radians();
    let dir = egui::vec2(a.sin(), -a.cos());
    p.line_segment([c + dir * (rad * 0.4), c + dir * (rad - 6.0)], Stroke::new(3.0_f32, Color32::from_rgb(0xf2, 0xf4, 0xfa)));
}

fn paint_foot(p: &Painter, r: Rect, down: bool, active: bool) {
    let c = r.center();
    let rad = r.width() / 2.0;
    p.circle_filled(c + egui::vec2(0.0, 2.0), rad, Color32::from_black_alpha(60));
    let ring = if active { theme::LED_AMBER } else { Color32::from_rgb(0x6b, 0x71, 0x7b) };
    p.circle_filled(c, rad, ring);
    let (inner, shade) = if down { (rad - 6.0, 0xc4) } else { (rad - 5.0, 0xf5) };
    p.circle_filled(c, inner, Color32::from_rgb(0x8d, 0x93, 0x9c));
    p.circle_filled(c + egui::vec2(-2.0, -2.0), inner * 0.82, Color32::from_rgb(shade, shade, shade));
}

fn paint_strip(p: &Painter, t: &super::format::StripText) {
    let r = layout::rect(Control::Strip);
    let font = FontId::monospace(12.0);
    let y = r.center().y;
    let mut x = 16.0;
    for (s, col) in [
        (t.preset.as_str(), theme::LED_AMBER),
        (t.tempo.as_str(), theme::STRIP_TEXT),
        (t.subdiv.as_str(), theme::STRIP_TEXT),
        (t.looper.as_str(), theme::STRIP_TEXT),
    ] {
        let g = p.layout_no_wrap(s.to_string(), font.clone(), col);
        let w = g.size().x;
        p.galley(Pos2::new(x, y - g.size().y / 2.0), g, col);
        x += w + 18.0;
    }
    let note = p.layout_no_wrap(t.dsp_note.to_string(), FontId::monospace(10.5), theme::INK_SECONDARY);
    let note_w = note.size().x;
    let note_x = r.max.x - 16.0 - note_w;
    p.galley(Pos2::new(note_x, y - note.size().y / 2.0), note, theme::INK_SECONDARY);
    let dir = p.layout_no_wrap(t.direction.to_string(), font, theme::STRIP_TEXT);
    let dir_x = note_x - 18.0 - dir.size().x;
    p.galley(Pos2::new(dir_x, y - dir.size().y / 2.0), dir, theme::STRIP_TEXT);
    let bar = Rect::from_min_max(Pos2::new(x, y - 3.0), Pos2::new((dir_x - 18.0).max(x + 20.0), y + 3.0));
    p.rect_filled(bar, 3.0_f32, Color32::from_rgb(0x2a, 0x33, 0x50));
    let mut fill = bar;
    fill.max.x = bar.min.x + bar.width() * t.progress.clamp(0.0, 1.0);
    p.rect_filled(fill, 3.0_f32, theme::PROGRESS_GREEN);
}

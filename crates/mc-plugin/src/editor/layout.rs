//! Pure control layout in logical pixels (no display needed, so it is unit-testable).

use super::theme::{STRIP_H, WINDOW_W};
use mc_dsp::{Category, Effect};
use nih_plug_egui::egui::{pos2, vec2, Pos2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KnobId { Activity, Shape, Filter, Mix, Time, Repeats, Space, LoopLevel }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LooperOpt { PreFx, LooperOnly, Burst, Quantize }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FootId { Left, Middle, Right }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Knob(KnobId),
    SelectorKnob,
    BankLed(Effect),
    UserLed,
    Bar(u8),
    LooperButton,
    LooperReverseButton,
    LooperOptLed(LooperOpt),
    ShiftButton,
    Footswitch(FootId),
    Strip,
}

impl KnobId {
    /// Mockup order: top row Activity, Shape, Filter, Mix; bottom row Time, Repeats, Space, Loop Level.
    pub const GRID: [KnobId; 8] = [
        KnobId::Activity, KnobId::Shape, KnobId::Filter, KnobId::Mix,
        KnobId::Time, KnobId::Repeats, KnobId::Space, KnobId::LoopLevel,
    ];
}

pub const KNOB_SIZE: f32 = 56.0;
pub const SELECTOR_SIZE: f32 = 72.0;
const KNOB_PITCH_X: f32 = 90.0;
const KNOB_X0: f32 = 75.0; // centre of first column
const KNOB_ROW_Y: [f32; 2] = [190.0, 330.0];

pub const BANK_W: f32 = 150.0;
pub const BANK_H: f32 = 92.0;
const BANK_X: [f32; 2] = [410.0, 710.0];
const BANK_Y: [f32; 2] = [120.0, 226.0];
pub const BANK_TITLE_H: f32 = 22.0;
pub const BANK_ROW_H: f32 = 20.0;
const SELECTOR_CENTRE: Pos2 = pos2(635.0, 200.0);

pub const LOOPER_PANEL: Rect = Rect { min: pos2(410.0, 340.0), max: pos2(860.0, 412.0) };
pub const SHIFT_ROW_Y: f32 = 450.0;
const BAR_W: f32 = 14.0;
const BAR_H: f32 = 26.0;
const BAR_GAP: f32 = 5.0;
const BAR_Y: f32 = 490.0;
const FOOT_SIZE: f32 = 48.0;
const FOOT_Y: f32 = 590.0;
const FOOT_X: [f32; 3] = [140.0, 450.0, 760.0];

/// Bank boxes as (category, outer rect), in the mockup's arrangement.
pub fn bank_box(cat: Category) -> Rect {
    let (col, row) = match cat {
        Category::MicroLoop => (0, 0),
        Category::Granules => (1, 0),
        Category::Glitch => (0, 1),
        Category::Multidelay => (1, 1),
    };
    Rect::from_min_size(pos2(BANK_X[col], BANK_Y[row]), vec2(BANK_W, BANK_H))
}

/// Position of an effect within its bank (0..3), in mockup order.
fn bank_slot(e: Effect) -> usize {
    let order: [&[Effect]; 4] = [
        &[Effect::Mosaic, Effect::Seq, Effect::Glide],
        &[Effect::Haze, Effect::Tunnel, Effect::Strum],
        &[Effect::Blocks, Effect::Interrupt, Effect::Arp],
        &[Effect::Pattern, Effect::Warp],
    ];
    order.iter().find_map(|g| g.iter().position(|x| *x == e)).unwrap_or(0)
}

fn bank_row(cat: Category, slot: usize) -> Rect {
    let b = bank_box(cat);
    Rect::from_min_size(
        pos2(b.min.x + 6.0, b.min.y + BANK_TITLE_H + slot as f32 * BANK_ROW_H),
        vec2(BANK_W - 12.0, BANK_ROW_H - 2.0),
    )
}

pub fn rect(c: Control) -> Rect {
    match c {
        Control::Knob(k) => {
            let i = KnobId::GRID.iter().position(|x| *x == k).unwrap();
            let centre = pos2(KNOB_X0 + (i % 4) as f32 * KNOB_PITCH_X, KNOB_ROW_Y[i / 4]);
            Rect::from_center_size(centre, vec2(KNOB_SIZE, KNOB_SIZE))
        }
        Control::SelectorKnob => Rect::from_center_size(SELECTOR_CENTRE, vec2(SELECTOR_SIZE, SELECTOR_SIZE)),
        Control::BankLed(e) => bank_row(e.category(), bank_slot(e)),
        Control::UserLed => bank_row(Category::Multidelay, 2),
        Control::Bar(i) => {
            let total = 4.0 * BAR_W + 3.0 * BAR_GAP;
            let x = WINDOW_W / 2.0 - total / 2.0 + i as f32 * (BAR_W + BAR_GAP);
            Rect::from_min_size(pos2(x, BAR_Y), vec2(BAR_W, BAR_H))
        }
        Control::LooperButton => Rect::from_center_size(pos2(588.0, 376.0), vec2(96.0, 28.0)),
        Control::LooperReverseButton => Rect::from_center_size(pos2(684.0, 376.0), vec2(80.0, 28.0)),
        Control::LooperOptLed(o) => {
            let (x, y, w) = match o {
                LooperOpt::PreFx => (420.0, 350.0, 110.0),
                LooperOpt::LooperOnly => (420.0, 376.0, 110.0),
                LooperOpt::Burst => (742.0, 350.0, 108.0),
                LooperOpt::Quantize => (742.0, 376.0, 108.0),
            };
            Rect::from_min_size(pos2(x, y), vec2(w, 20.0))
        }
        Control::ShiftButton => Rect::from_center_size(pos2(48.0, SHIFT_ROW_Y), vec2(28.0, 28.0)),
        Control::Footswitch(f) => {
            let x = FOOT_X[match f { FootId::Left => 0, FootId::Middle => 1, FootId::Right => 2 }];
            Rect::from_center_size(pos2(x, FOOT_Y), vec2(FOOT_SIZE, FOOT_SIZE))
        }
        Control::Strip => Rect::from_min_size(pos2(0.0, 0.0), vec2(WINDOW_W, STRIP_H)),
    }
}

/// Every control, in a stable order (Strip last).
pub fn all_controls() -> Vec<Control> {
    let mut v: Vec<Control> = KnobId::GRID.iter().map(|k| Control::Knob(*k)).collect();
    v.push(Control::SelectorKnob);
    v.extend(Effect::ALL.iter().map(|e| Control::BankLed(*e)));
    v.push(Control::UserLed);
    v.extend((0..4).map(Control::Bar));
    v.push(Control::LooperButton);
    v.push(Control::LooperReverseButton);
    v.extend([LooperOpt::PreFx, LooperOpt::LooperOnly, LooperOpt::Burst, LooperOpt::Quantize].map(Control::LooperOptLed));
    v.push(Control::ShiftButton);
    v.extend([FootId::Left, FootId::Middle, FootId::Right].map(Control::Footswitch));
    v.push(Control::Strip);
    v
}

pub fn hit(pos: Pos2) -> Option<Control> {
    all_controls().into_iter().find(|c| rect(*c).contains(pos))
}

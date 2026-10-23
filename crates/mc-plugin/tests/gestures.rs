use mc_dsp::{Actions, ControlState, HoldStyle, PresetId};
use mc_plugin::gestures::*;

fn ctrl() -> ControlState {
    ControlState::default()
}

fn acts(a: Actions) -> Option<UiOutput> {
    Some(UiOutput::Actions(a))
}

#[test]
fn left_records_on_press_and_undoes_on_hold() {
    let mut c = ctrl();
    c.looper_on = true;
    let mut f = Footswitches::default();
    assert_eq!(f.left(Gesture::Down, 0, &c), acts(Actions::REC_PLAY_DUB));
    assert_eq!(f.tick(799, &c), None);
    assert_eq!(f.tick(800, &c), acts(Actions::UNDO));
    assert_eq!(f.tick(900, &c), None);
    assert_eq!(f.left(Gesture::Up, 1000, &c), None);
}

#[test]
fn left_tap_when_looper_off() {
    let c = ctrl();
    let mut f = Footswitches::default();
    assert_eq!(f.left(Gesture::Down, 0, &c), acts(Actions::TAP));
    assert_eq!(f.tick(2000, &c), None);
}

#[test]
fn burst_press_release() {
    let mut c = ctrl();
    c.looper_on = true;
    c.looper_burst = true;
    let mut f = Footswitches::default();
    assert_eq!(f.left(Gesture::Down, 0, &c), acts(Actions::BURST_PRESS));
    assert_eq!(f.tick(900, &c), None);
    assert_eq!(f.left(Gesture::Up, 1000, &c), acts(Actions::BURST_RELEASE));
}

#[test]
fn middle_toggles_bypass() {
    let mut f = Footswitches::default();
    assert_eq!(
        f.middle(Gesture::Down, 0, false),
        Some(UiOutput::Toggle(ToggleTarget::Bypass, true))
    );
    assert_eq!(f.middle(Gesture::Up, 10, true), None);
}

#[test]
fn right_stop_then_erase() {
    let mut c = ctrl();
    c.looper_on = true;
    let mut f = Footswitches::default();
    assert_eq!(f.right(Gesture::Down, 0, &c), acts(Actions::STOP));
    assert_eq!(f.tick(799, &c), None);
    assert_eq!(f.tick(800, &c), acts(Actions::ERASE));
    assert_eq!(f.tick(900, &c), None);
    assert_eq!(f.right(Gesture::Up, 1000, &c), None);
}

#[test]
fn right_hold_toggle_vs_momentary() {
    let mut c = ctrl();
    c.hold = false;
    c.hold_style = HoldStyle::Toggle;
    let mut f = Footswitches::default();
    assert_eq!(
        f.right(Gesture::Down, 0, &c),
        Some(UiOutput::Toggle(ToggleTarget::Hold, true))
    );
    assert_eq!(f.right(Gesture::Up, 50, &c), None);

    c.hold_style = HoldStyle::Momentary;
    assert_eq!(
        f.right(Gesture::Down, 100, &c),
        Some(UiOutput::Toggle(ToggleTarget::Hold, true))
    );
    assert_eq!(
        f.right(Gesture::Up, 200, &c),
        Some(UiOutput::Toggle(ToggleTarget::Hold, false))
    );
}

#[test]
fn selector_tap_vs_hold() {
    let cur = PresetId(10);
    let mut s = Selector::default();
    assert_eq!(s.press(Gesture::Down, 0, cur, false, false), None);
    assert_eq!(
        s.press(Gesture::Up, 300, cur, false, false),
        Some(UiOutput::Toggle(ToggleTarget::Reverse, true))
    );

    assert_eq!(s.press(Gesture::Down, 0, cur, false, false), None);
    assert_eq!(s.tick(799, cur, false), None);
    assert_eq!(s.tick(800, cur, false), Some(UiOutput::PresetOp(PresetOpKind::Copy)));
    assert_eq!(s.tick(900, cur, false), None);
    assert_eq!(s.press(Gesture::Up, 1000, cur, false, false), None);

    let user = PresetId(50);
    assert_eq!(s.press(Gesture::Down, 0, user, true, false), None);
    assert_eq!(s.tick(800, user, true), Some(UiOutput::PresetOp(PresetOpKind::Save)));
    // copy pending but on a factory preset: still Copy
    assert_eq!(s.press(Gesture::Down, 0, cur, true, false), None);
    assert_eq!(s.tick(800, cur, true), Some(UiOutput::PresetOp(PresetOpKind::Copy)));
}

#[test]
fn selector_tap_untoggles_reverse() {
    let cur = PresetId(10);
    let mut s = Selector::default();
    s.press(Gesture::Down, 0, cur, false, true);
    assert_eq!(
        s.press(Gesture::Up, 100, cur, false, true),
        Some(UiOutput::Toggle(ToggleTarget::Reverse, false))
    );
}

#[test]
fn selector_rotate_wraps() {
    let mut s = Selector::default();
    assert_eq!(s.rotate(PresetId(59), 1), PresetId(0));
    assert_eq!(s.rotate(PresetId(0), -1), PresetId(59));
    assert_eq!(s.rotate(PresetId(20), 3), PresetId(23));
    assert_eq!(s.rotate(PresetId(5), -125), PresetId(0));
}

#[test]
fn shift_from_button_or_keyboard() {
    let mut sh = Shift::default();
    assert!(!sh.active(false));
    sh.button(Gesture::Down, 0);
    assert!(sh.active(false));
    sh.button(Gesture::Up, 100);
    assert!(!sh.active(false));
    assert!(sh.active(true));
}


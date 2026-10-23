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
fn shift_button_toggles_keyboard_is_momentary() {
    let mut sh = Shift::default();
    assert!(!sh.active(false));
    // First click latches the Shift layer on; releasing keeps it on.
    sh.button(Gesture::Down, 0);
    assert!(sh.active(false));
    sh.button(Gesture::Up, 100);
    assert!(sh.active(false));
    assert!(sh.latched());
    // Second click turns it off again.
    sh.button(Gesture::Down, 500);
    sh.button(Gesture::Up, 600);
    assert!(!sh.active(false));
    assert!(!sh.latched());
    // The keyboard Shift key works while held, without latching.
    assert!(sh.active(true));
    assert!(!sh.latched());
}


#[test]
fn selector_slow_drag_cancels_hold() {
    // Down, slow drag (less than one detent), tick@800 -> no PresetOp (a pending copy on a
    // USER slot must never be saved by navigating).
    let user = PresetId(50);
    let mut s = Selector::default();
    assert_eq!(s.press(Gesture::Down, 0, user, true, false), None);
    for _ in 0..4 {
        s.motion(1.0, false); // 4 px total over several frames
    }
    assert_eq!(s.tick(800, user, true), None);
    assert_eq!(s.tick(2000, user, true), None);
    // Releasing after moving is not a click either.
    assert_eq!(s.press(Gesture::Up, 2100, user, true, false), None);
}

#[test]
fn selector_jitter_under_threshold_still_holds() {
    let user = PresetId(50);
    let mut s = Selector::default();
    s.press(Gesture::Down, 0, user, true, false);
    s.motion(1.0, false);
    s.motion(1.5, false); // 2.5 px total: still a press
    assert_eq!(s.tick(800, user, true), Some(UiOutput::PresetOp(PresetOpKind::Save)));
}

#[test]
fn selector_scroll_during_press_cancels_hold_and_click() {
    let cur = PresetId(10);
    let mut s = Selector::default();
    s.press(Gesture::Down, 0, cur, false, false);
    s.motion(0.0, true);
    assert_eq!(s.tick(800, cur, false), None);
    let mut s = Selector::default();
    s.press(Gesture::Down, 0, cur, false, false);
    s.motion(0.0, true);
    assert_eq!(s.press(Gesture::Up, 100, cur, false, false), None);
    // Motion with no press in progress is ignored; the next press works normally.
    s.motion(50.0, true);
    s.press(Gesture::Down, 1000, cur, false, false);
    assert_eq!(
        s.press(Gesture::Up, 1100, cur, false, false),
        Some(UiOutput::Toggle(ToggleTarget::Reverse, true))
    );
}

#[test]
fn press_travel_is_distance() {
    assert_eq!(press_travel((0., 0.), (3., 4.)), 5.0);
}

#[test]
fn selector_small_drag_cancels_hold() {
    let user = PresetId(50);
    let mut s = Selector::default();
    let origin = (10.0, 10.0);
    assert_eq!(s.press(Gesture::Down, 0, user, true, false), None);
    // Per-frame increase of the travel from the press origin, 4 px in total by t=500.
    let mut last = 0.0;
    for pointer in [(10.0, 11.0), (10.0, 12.0), (10.0, 13.0), (10.0, 14.0)] {
        let total = press_travel(origin, pointer);
        s.motion(total - last, false);
        last = total;
    }
    assert_eq!(s.tick(800, user, true), None);
    assert_eq!(s.press(Gesture::Up, 900, user, true, false), None);
}

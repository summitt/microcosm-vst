use mc_plugin::editor::format::{hover_text, knob_label};
use mc_plugin::editor::knob::{angle_for, drag_value, knob_param};
use mc_plugin::editor::layout::KnobId;

#[test]
fn angle_mapping() {
    assert_eq!(angle_for(0.0), -135.0);
    assert_eq!(angle_for(0.5), 0.0);
    assert_eq!(angle_for(1.0), 135.0);
}

#[test]
fn drag_math() {
    assert_eq!(drag_value(0.5, -100.0, false), 1.0);
    assert_eq!(drag_value(0.5, 100.0, false), 0.0);
    assert!((drag_value(0.5, -100.0, true) - 0.6).abs() < 1e-6);
    assert_eq!(drag_value(0.9, -500.0, false), 1.0);
    assert_eq!(drag_value(0.1, 500.0, true), 0.0);
}

#[test]
fn shift_mapping() {
    assert_eq!(knob_param(KnobId::Mix, true), "fx_volume");
    assert_eq!(knob_param(KnobId::Time, true), "looper_speed");
    assert_eq!(knob_param(KnobId::Activity, true), "activity");
    assert_eq!(knob_param(KnobId::Time, false), "subdivision");
    assert_eq!(knob_param(KnobId::LoopLevel, true), "loop_fade");
}

#[test]
fn hover_strings() {
    let s = hover_text(("MIX", "62%".into()), Some(("EFFECT VOLUME", "75%".into())), false);
    assert_eq!(s, "MIX 62% · Shift: EFFECT VOLUME 75%");
    let s = hover_text(("MIX", "62%".into()), Some(("EFFECT VOLUME", "75%".into())), true);
    assert!(s.ends_with(" · preset value"));
    assert_eq!(hover_text(("ACTIVITY", "40%".into()), None, false), "ACTIVITY 40%");
}

#[test]
fn labels_match_panel() {
    assert_eq!(knob_label(KnobId::Space), ("SPACE", Some("REVERB TIME")));
    assert_eq!(knob_label(KnobId::Activity), ("ACTIVITY", None));
}

use mc_plugin::editor::knob::{scroll_value, snap_normalized};

#[test]
fn snap_to_steps() {
    // 6 subdivisions = 5 steps; step centres at i/5.
    assert!((snap_normalized(0.37, Some(5)) - 0.4).abs() < 1e-6);
    assert_eq!(snap_normalized(1.2, Some(5)), 1.0);
    assert_eq!(snap_normalized(0.37, None), 0.37);
}

#[test]
fn scroll_steps_enum_and_continuous() {
    assert!((scroll_value(0.4, 1.0, Some(5)) - 0.6).abs() < 1e-6);
    assert!((scroll_value(0.4, -1.0, Some(5)) - 0.2).abs() < 1e-6);
    assert_eq!(scroll_value(1.0, 3.0, Some(5)), 1.0);
    assert_eq!(scroll_value(0.0, -1.0, Some(2)), 0.0);
    assert!((scroll_value(0.5, 2.0, None) - 0.52).abs() < 1e-6);
}

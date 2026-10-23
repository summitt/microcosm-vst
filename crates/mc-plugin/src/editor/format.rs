//! Knob labels and hover text (pure, no UI types).

use super::layout::KnobId;

/// Primary label and the grey secondary (Shift-layer) label, as printed on the pedal.
pub fn knob_label(k: KnobId) -> (&'static str, Option<&'static str>) {
    match k {
        KnobId::Activity => ("ACTIVITY", None),
        KnobId::Shape => ("SHAPE", Some("MOD FREQ")),
        KnobId::Filter => ("FILTER", Some("RESONANCE")),
        KnobId::Mix => ("MIX", Some("EFFECT VOLUME")),
        KnobId::Time => ("TIME", Some("1/4 · 1/2 · TAP · 2X · 4X · 8X")),
        KnobId::Repeats => ("REPEATS", Some("MOD DEPTH")),
        KnobId::Space => ("SPACE", Some("REVERB TIME")),
        KnobId::LoopLevel => ("LOOP LEVEL", Some("FADE TIME")),
    }
}

/// `"MIX 62% · Shift: EFFECT VOLUME 75%"`, plus `" · preset value"` while a loaded user
/// preset's saved value still overrides the knob.
pub fn hover_text(
    primary: (&str, String),
    shift: Option<(&str, String)>,
    preset_override: bool,
) -> String {
    let mut s = format!("{} {}", primary.0, primary.1);
    if let Some((label, value)) = shift {
        s.push_str(&format!(" · Shift: {label} {value}"));
    }
    if preset_override {
        s.push_str(" · preset value");
    }
    s
}

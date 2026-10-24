//! Knob labels and hover text (pure, no UI types).

use super::layout::KnobId;
use crate::shared::StatusSnapshot;
use crate::user_presets::SessionState;
use mc_dsp::{is_ported, LooperState, PresetId, Subdivision};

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

/// Text and progress shown in the top status strip.
#[derive(Clone, Debug, PartialEq)]
pub struct StripText {
    pub preset: String,
    pub tempo: String,
    pub subdiv: String,
    pub looper: String,
    /// Loop position, 0..=1.
    pub progress: f32,
    pub direction: &'static str,
    pub dsp_note: String,
}

/// `m:ss`, truncating fractions; negative or non-finite values show as 0:00.
pub fn mmss(seconds: f32) -> String {
    let s = if seconds.is_finite() { seconds.max(0.0) as u32 } else { 0 };
    format!("{}:{:02}", s / 60, s % 60)
}

/// The factory preset the engine runs while `selected` is chosen: `selected` itself, or for a
/// USER slot the effect saved in it (`saved`); an empty slot keeps the effect already
/// running (`running`), as the preset session does.
pub fn engine_preset(selected: PresetId, saved: Option<PresetId>, running: PresetId) -> PresetId {
    if !selected.is_user() {
        selected
    } else {
        saved.unwrap_or(running)
    }
}

/// The effect a USER slot runs, for the strip, without polling the user-preset store every
/// frame: once the audio side has applied the slot, the session's effect is it (lock-free);
/// before that the store is read once per selection.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlotEffect {
    /// The slot read last and its saved effect (`None`: empty).
    cached: Option<(PresetId, Option<PresetId>)>,
}

impl SlotEffect {
    /// `read_saved` reads the slot's saved effect: `None` when the store is busy (not
    /// cached; tried again next call), `Some(None)` for an empty slot.
    pub fn effect(
        &mut self,
        preset: PresetId,
        session: SessionState,
        read_saved: impl FnOnce() -> Option<Option<PresetId>>,
    ) -> PresetId {
        let running = session.active_effect;
        if !preset.is_user() || session.applied == Some(preset) {
            // A later selection of an unapplied slot reads the store afresh.
            self.cached = None;
            return engine_preset(preset, Some(running), running);
        }
        let saved = match self.cached {
            Some((p, saved)) if p == preset => saved,
            _ => match read_saved() {
                Some(saved) => {
                    self.cached = Some((preset, saved));
                    saved
                }
                None => return running,
            },
        };
        engine_preset(preset, saved, running)
    }
}

/// The strip's sound-status note for the factory preset the engine runs: whether it is
/// matched to the firmware emulator or not ported yet (it then runs the shared chain only).
pub fn dsp_note(effect: PresetId) -> String {
    match effect.effect() {
        _ if is_ported(effect) => "DSP: emulator-matched".to_string(),
        Some(e) => format!("DSP: {} not ported yet", e.name()),
        None => "DSP: not ported yet".to_string(),
    }
}

/// `preset` is the selected preset (named in the strip), `effect` the factory preset the
/// engine runs for it ([`engine_preset`]; the DSP note).
pub fn strip_text(
    preset: PresetId,
    effect: PresetId,
    s: &StatusSnapshot,
    sub: Subdivision,
    effect_reverse: bool,
) -> StripText {
    let has_len = s.loop_len_s.is_finite() && s.loop_len_s > 0.0;
    let recording = s.looper == LooperState::Recording;
    let looper = match s.looper {
        LooperState::Off | LooperState::Armed if !has_len => "LOOP —".to_string(),
        _ if has_len => format!("LOOP {} / {}", mmss(s.loop_pos_s), mmss(s.loop_len_s)),
        _ if recording => format!("LOOP {}", mmss(s.loop_pos_s)),
        _ => "LOOP —".to_string(),
    };
    let progress = if has_len { (s.loop_pos_s / s.loop_len_s).clamp(0.0, 1.0) } else { 0.0 };
    StripText {
        preset: preset.name(),
        tempo: format!("♩ {:.1} BPM ({})", s.tempo_bpm, if s.playing { "host" } else { "free" }),
        subdiv: format!("SUBDIV {}", sub.label()),
        looper,
        progress,
        direction: if effect_reverse { "REV" } else { "FWD" },
        dsp_note: dsp_note(effect),
    }
}

/// How an indicator bar is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarLook { White, Amber, Red, Green, Yellow, Blue }

/// Bar colours: looper states override everything (manual p.14); otherwise the active variant
/// is amber (a USER preset uses its bank colour) and the rest are white.
pub fn bar_states(preset: PresetId, _reverse: bool, looper: LooperState) -> [BarLook; 4] {
    match looper {
        LooperState::Recording => return [BarLook::Red; 4],
        LooperState::Playing => return [BarLook::Green; 4],
        LooperState::Overdubbing => return [BarLook::Yellow; 4],
        _ => {}
    }
    let active = match preset.user_slot() {
        Some(slot) => [BarLook::Red, BarLook::Yellow, BarLook::Green, BarLook::Blue][(slot / 4) as usize % 4],
        None => BarLook::Amber,
    };
    let mut bars = [BarLook::White; 4];
    bars[(preset.variant() % 4) as usize] = active;
    bars
}

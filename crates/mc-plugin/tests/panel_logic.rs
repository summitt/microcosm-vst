use mc_dsp::{LooperState, PresetId, Subdivision};
use mc_plugin::editor::format::{bar_states, strip_text, BarLook};
use mc_plugin::shared::StatusSnapshot;

fn snap(playing: bool, looper: LooperState, pos: f32, len: f32) -> StatusSnapshot {
    StatusSnapshot {
        tempo_bpm: 120.0,
        beat: 0.0,
        playing,
        looper,
        loop_pos_s: pos,
        loop_len_s: len,
        latency: 0,
        overridden: 0,
    }
}

#[test]
fn strip_for_mosaic_b() {
    let t = strip_text(PresetId(21), &snap(true, LooperState::Off, 0.0, 0.0), Subdivision::Tap, false);
    assert_eq!(t.preset, "MOSAIC B");
    assert_eq!(t.tempo, "♩ 120.0 BPM (host)");
    assert_eq!(t.subdiv, "SUBDIV TAP");
    assert_eq!(t.looper, "LOOP —");
    assert_eq!(t.direction, "FWD");
    assert_eq!(t.dsp_note, "DSP: placeholder (dry)");
}

#[test]
fn strip_loop_time() {
    let t = strip_text(PresetId(21), &snap(true, LooperState::Playing, 7.4, 18.0), Subdivision::Tap, true);
    assert_eq!(t.looper, "LOOP 0:07 / 0:18");
    assert!((t.progress - 0.411).abs() < 0.001);
    assert_eq!(t.direction, "REV");
}

#[test]
fn strip_free_tempo_when_stopped() {
    let t = strip_text(PresetId(21), &snap(false, LooperState::Off, 0.0, 0.0), Subdivision::Tap, false);
    assert!(t.tempo.ends_with("(free)"), "{}", t.tempo);
}

#[test]
fn bars_follow_variant_and_looper() {
    use BarLook::*;
    assert_eq!(bar_states(PresetId(22), false, LooperState::Off), [White, White, Amber, White]);
    assert_eq!(bar_states(PresetId(22), false, LooperState::Recording), [Red; 4]);
    assert_eq!(bar_states(PresetId(22), false, LooperState::Playing), [Green; 4]);
    assert_eq!(bar_states(PresetId(22), false, LooperState::Overdubbing), [Yellow; 4]);
}

#[test]
fn user_bar_colour() {
    use BarLook::*;
    assert_eq!(bar_states(PresetId(52), false, LooperState::Off), [Green, White, White, White]);
    assert_eq!(bar_states(PresetId(44), false, LooperState::Off)[0], Red);
    assert_eq!(bar_states(PresetId(59), false, LooperState::Off)[3], Blue);
}

#[test]
fn bank_and_variant_clicks() {
    use mc_dsp::Effect;
    use mc_plugin::editor::panel::{preset_for_effect, preset_for_variant};
    // MOSAIC C -> HAZE keeps variant C.
    assert_eq!(preset_for_effect(PresetId(22), Effect::Haze), PresetId(26));
    // MOSAIC C, click bar 0 -> MOSAIC A; USER 2-C (slot 6 = 50), bar 1 -> USER 2-B.
    assert_eq!(preset_for_variant(PresetId(22), 0), PresetId(20));
    assert_eq!(preset_for_variant(PresetId(50), 1), PresetId(49));
}

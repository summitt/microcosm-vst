use mc_dsp::{LooperState, PresetId, Subdivision};
use mc_plugin::editor::format::{
    bar_states, dsp_note, engine_preset, strip_text, BarLook, SlotEffect,
};
use mc_plugin::user_presets::SessionState;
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
        hold: false,
        reverse: false,
        hold_sent: false,
        buffers: 0,
    }
}

#[test]
fn strip_for_mosaic_b() {
    let t = strip_text(PresetId(21), PresetId(21), &snap(true, LooperState::Off, 0.0, 0.0), Subdivision::Tap, false);
    assert_eq!(t.preset, "MOSAIC B");
    assert_eq!(t.tempo, "♩ 120.0 BPM (host)");
    assert_eq!(t.subdiv, "SUBDIV TAP");
    assert_eq!(t.looper, "LOOP —");
    assert_eq!(t.direction, "FWD");
    assert_eq!(t.dsp_note, "DSP: emulator-matched");
}

#[test]
fn strip_loop_time() {
    let t = strip_text(PresetId(21), PresetId(21), &snap(true, LooperState::Playing, 7.4, 18.0), Subdivision::Tap, true);
    assert_eq!(t.looper, "LOOP 0:07 / 0:18");
    assert!((t.progress - 0.411).abs() < 0.001);
    assert_eq!(t.direction, "REV");
}

#[test]
fn strip_free_tempo_when_stopped() {
    let t = strip_text(PresetId(21), PresetId(21), &snap(false, LooperState::Off, 0.0, 0.0), Subdivision::Tap, false);
    assert!(t.tempo.ends_with("(free)"), "{}", t.tempo);
}

#[test]
fn strip_note_by_port_status() {
    assert_eq!(dsp_note(PresetId(20)), "DSP: emulator-matched");
    assert_eq!(dsp_note(PresetId(0)), "DSP: ARP not ported yet");
    for p in 20..=23 {
        assert_eq!(dsp_note(PresetId(p)), "DSP: emulator-matched", "{p}");
    }
    assert_eq!(dsp_note(PresetId(19)), "DSP: SEQ not ported yet");
    assert_eq!(dsp_note(PresetId(24)), "DSP: HAZE not ported yet");
    assert_eq!(dsp_note(PresetId(43)), "DSP: WARP not ported yet");
    // No factory effect to name (never what the engine runs).
    assert_eq!(dsp_note(PresetId(44)), "DSP: not ported yet");
    // A USER slot shows the note of the effect it loads.
    let off = snap(true, LooperState::Off, 0.0, 0.0);
    let t = strip_text(PresetId(48), PresetId(22), &off, Subdivision::Tap, false);
    assert_eq!((t.preset.as_str(), t.dsp_note.as_str()), ("USER 2-A", "DSP: emulator-matched"));
    let t = strip_text(PresetId(48), PresetId(4), &off, Subdivision::Tap, false);
    assert_eq!(t.dsp_note, "DSP: INTERRUPT not ported yet");
}

#[test]
fn engine_preset_of_user_slots() {
    // A factory preset runs itself; a USER slot its saved effect; an empty slot keeps the
    // effect already running.
    assert_eq!(engine_preset(PresetId(21), None, PresetId(0)), PresetId(21));
    assert_eq!(engine_preset(PresetId(50), Some(PresetId(3)), PresetId(20)), PresetId(3));
    assert_eq!(engine_preset(PresetId(50), None, PresetId(23)), PresetId(23));
}

#[test]
fn slot_effect_reads_the_store_once_per_selection() {
    let session = |applied: Option<u8>, active: u8| SessionState {
        applied: applied.map(PresetId),
        active_effect: PresetId(active),
        free: 0,
    };
    let mut cache = SlotEffect::default();
    let mut reads = 0;
    // A factory preset needs no store.
    let e = cache.effect(PresetId(21), session(Some(21), 21), || {
        reads += 1;
        Some(None)
    });
    assert_eq!((e, reads), (PresetId(21), 0));
    // A USER slot the audio side has applied runs the session's effect: no store read.
    let e = cache.effect(PresetId(48), session(Some(48), 2), || {
        reads += 1;
        Some(None)
    });
    assert_eq!((e, reads), (PresetId(2), 0));
    // Not applied yet: the store is read once, then cached while the selection stays.
    for _ in 0..3 {
        let e = cache.effect(PresetId(49), session(Some(48), 2), || {
            reads += 1;
            Some(Some(PresetId(22)))
        });
        assert_eq!(e, PresetId(22));
    }
    assert_eq!(reads, 1);
    // A new selection reads again; a busy store falls back to the running effect, uncached.
    let e = cache.effect(PresetId(50), session(Some(48), 2), || {
        reads += 1;
        None
    });
    assert_eq!((e, reads), (PresetId(2), 2));
    let e = cache.effect(PresetId(50), session(Some(48), 2), || {
        reads += 1;
        Some(None)
    });
    assert_eq!((e, reads), (PresetId(2), 3), "empty slot: the running effect");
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

#[test]
fn hold_param_follows_the_engine() {
    use mc_plugin::editor::panel::{sync_from_status, HoldSync};
    use mc_plugin::gestures::ToggleTarget;
    let status = |hold: bool, reverse: bool| mc_dsp::EngineStatus {
        looper: LooperState::Off,
        loop_pos_s: 0.0,
        loop_len_s: 0.0,
        hold,
        reverse,
    };
    // The engine released Hold (engage, bypass, copy) with the param still on: turn it off.
    assert_eq!(sync_from_status(&status(false, false), true), Some((ToggleTarget::Hold, false)));
    // Agreeing, or the param off: nothing (the sync never turns Hold on, nor touches Reverse).
    assert_eq!(sync_from_status(&status(true, false), true), None);
    assert_eq!(sync_from_status(&status(false, true), false), None);
    assert_eq!(sync_from_status(&status(true, true), false), None);
    // Only once the engine was given the current param: a click the audio thread has not
    // processed yet (`hold_sent` still off) is not undone.
    let s = |hold, hold_sent, buffers| StatusSnapshot {
        hold,
        hold_sent,
        buffers,
        ..snap(true, LooperState::Off, 0.0, 0.0)
    };
    let mut sync = HoldSync::default();
    assert_eq!(sync.step(&s(false, false, 1), true), None, "not processed yet");
    assert_eq!(sync.step(&s(true, true, 2), true), None);
    assert_eq!(sync.step(&s(true, true, 3), false), None, "turned off, not processed yet");
    // Released: the param goes off, once per published status.
    assert_eq!(sync.step(&s(false, true, 4), true), Some((ToggleTarget::Hold, false)));
    // The host processes nothing more and the user turns Hold on again: not undone.
    assert_eq!(sync.step(&s(false, true, 4), true), None, "the same status again");
    // The engine never saw the param off (no buffer between), so it stays released: the next
    // status turns the param off again.
    assert_eq!(sync.step(&s(false, true, 5), true), Some((ToggleTarget::Hold, false)));
    assert_eq!(sync.step(&s(true, true, 6), true), None);
}

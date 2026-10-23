use mc_dsp::{
    looper_speed_ratio, Actions, ControlState, FadeShape, HoldStyle, LoopOrder, PresetId,
    ReverbMode, Subdivision,
};
use mc_plugin::params::{looper_speed_knob, MicrocosmParams, TriggerEdges, TriggerLevels};
use mc_plugin::user_presets::{
    ControlResolver, PresetClipboard, PresetOps, PresetSession, UserPreset, UserPresets,
};
use nih_plug::prelude::*;

const IDS: &[&str] = &[
    "preset",
    "activity",
    "shape",
    "filter",
    "mix",
    "subdivision",
    "repeats",
    "space",
    "loop_level",
    "mod_rate",
    "resonance",
    "fx_volume",
    "looper_speed",
    "looper_speed_stepped",
    "mod_depth",
    "reverb_mode",
    "loop_fade",
    "looper_on",
    "looper_reverse",
    "looper_pre_fx",
    "looper_only",
    "looper_burst",
    "looper_quantize",
    "trig_record",
    "trig_play",
    "trig_overdub",
    "trig_stop",
    "trig_erase",
    "trig_undo",
    "trig_copy",
    "trig_save",
    "reverse",
    "hold",
    "trig_tap",
    "bypass",
    "fade_shape",
    "loop_order",
    "hold_style",
    "input_trim",
    "output_trim",
];

#[test]
fn param_ids_are_stable() {
    let params = MicrocosmParams::default();
    let mut got: Vec<String> = params
        .param_map()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    got.sort();
    let mut want: Vec<String> = IDS.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn defaults_match_table() {
    let params = MicrocosmParams::default();
    let c = params.controls();
    assert_eq!(c, ControlState::default());
    assert_eq!(c.preset, PresetId(20));
    assert_eq!(c.filter, 1.0);
    assert_eq!(c.subdivision, Subdivision::Tap);
    assert_eq!(params.trim_gains(), (1.0, 1.0));
}

fn preset(effect: u8, mix: f32) -> UserPreset {
    let controls = ControlState {
        mix,
        preset: PresetId(effect),
        ..ControlState::default()
    };
    UserPreset {
        effect_preset: PresetId(effect),
        controls,
    }
}

#[test]
fn user_presets_roundtrip() {
    let mut p = UserPresets::default();
    p.slots[1] = Some(preset(21, 0.3));
    p.slots[15] = Some(UserPreset {
        effect_preset: PresetId(3),
        controls: ControlState {
            reverb_mode: ReverbMode::Ambient,
            preset: PresetId(3),
            ..Default::default()
        },
    });
    let json = serde_json::to_string(&p).unwrap();
    let back: UserPresets = serde_json::from_str(&json).unwrap();
    assert_eq!(p, back);
}

#[test]
fn user_presets_corrupt_state_defaults() {
    assert_eq!(UserPresets::from_json("{not json"), UserPresets::default());
    assert_eq!(
        UserPresets::from_json(r#"{"slots":"x"}"#),
        UserPresets::default()
    );
    // The serde path (used by nih-plug's #[persist]) must not fail either.
    let v: UserPresets = serde_json::from_str(r#"{"slots":"x"}"#).unwrap();
    assert_eq!(v, UserPresets::default());
}

#[test]
fn user_presets_reject_out_of_range_ids() {
    let mut p = UserPresets::default();
    p.slots[0] = Some(preset(21, 0.3));
    p.slots[1] = Some(preset(21, 0.4));
    let mut json: serde_json::Value = serde_json::to_value(&p).unwrap();
    json["slots"][1]["effect_preset"] = serde_json::json!(200);
    let back = UserPresets::from_json(&json.to_string());
    assert_eq!(back.slots[0], p.slots[0]);
    assert_eq!(back.slots[1], None);
    json["slots"][0]["effect_preset"] = serde_json::json!(44); // a user id is not an effect
    assert_eq!(UserPresets::from_json(&json.to_string()).slots[0], None);
}

#[test]
fn resolver_saved_until_knob_moves() {
    let saved = ControlState {
        mix: 0.2,
        ..Default::default()
    };
    let knobs = ControlState {
        mix: 0.8,
        ..Default::default()
    };
    let mut r = ControlResolver::default();
    r.load(&saved, &knobs);
    assert_eq!(r.resolve(&knobs).mix, 0.2);
    assert_eq!(r.overridden_mask() & MIX_BIT, MIX_BIT);
    let moved = ControlState {
        mix: 0.81,
        ..Default::default()
    };
    assert_eq!(r.resolve(&moved).mix, 0.81);
    assert_eq!(r.overridden_mask() & MIX_BIT, 0);
    // Stays on the knob even if it returns to the captured value.
    assert_eq!(r.resolve(&knobs).mix, 0.8);
    r.clear();
    assert_eq!(r.overridden_mask(), 0);
}

const MIX_BIT: u32 = 1 << 3;

#[test]
fn resolver_untouched_fields_keep_saved_and_clear_follows_knobs() {
    let saved = ControlState {
        filter: 0.1,
        preset: PresetId(5),
        ..Default::default()
    };
    let knobs = ControlState::default();
    let mut r = ControlResolver::default();
    r.load(&saved, &knobs);
    let out = r.resolve(&knobs);
    assert_eq!(out.filter, 0.1);
    assert_eq!(out.preset, PresetId(5));
    r.clear();
    assert_eq!(r.resolve(&knobs), knobs);
}

/// Ruling R13: a saved preset only applies the 15 knob/shift fields (and its effect);
/// toggles and global config always follow their params.
#[test]
fn resolver_applies_only_knob_fields() {
    let saved = ControlState {
        mix: 0.2,
        reverb_mode: ReverbMode::Ambient,
        looper_speed: 0.9,
        looper_speed_stepped: false,
        looper_on: true,
        looper_reverse: true,
        looper_pre_fx: true,
        looper_only: true,
        looper_burst: true,
        looper_quantize: true,
        reverse: true,
        hold: true,
        fade_shape: FadeShape::OutOnly,
        loop_order: LoopOrder::RecDubPlay,
        hold_style: HoldStyle::Momentary,
        preset: PresetId(5),
        ..Default::default()
    };
    let knobs = ControlState::default();
    let mut r = ControlResolver::default();
    r.load(&saved, &knobs);
    let out = r.resolve(&knobs);
    // Knob/shift fields and the effect come from the preset ...
    assert_eq!(out.mix, 0.2);
    assert_eq!(out.reverb_mode, ReverbMode::Ambient);
    assert_eq!(out.looper_speed, 0.9);
    assert_eq!(out.preset, PresetId(5));
    // ... everything else follows the params.
    let expect = ControlState {
        mix: out.mix,
        reverb_mode: out.reverb_mode,
        looper_speed: out.looper_speed,
        preset: out.preset,
        ..knobs
    };
    assert_eq!(out, expect);
    // Toggles change immediately and do not touch the override mask.
    let flipped = ControlState {
        looper_on: true,
        hold: true,
        looper_speed_stepped: false,
        hold_style: HoldStyle::Momentary,
        ..knobs
    };
    let out = r.resolve(&flipped);
    assert!(out.looper_on && out.hold && !out.looper_speed_stepped);
    assert_eq!(out.hold_style, HoldStyle::Momentary);
    assert_eq!(out.mix, 0.2);
    assert_eq!(r.overridden_mask(), (1 << 15) - 1);
}

#[test]
fn actions_trigger_fires_once() {
    let mut e = TriggerEdges::default();
    let high = TriggerLevels {
        record: true,
        ..Default::default()
    };
    let mut n = 0;
    for _ in 0..3 {
        let (a, ops) = e.step(high);
        if a.contains(Actions::RECORD) {
            n += 1;
        }
        assert_eq!(ops, PresetOps::default());
    }
    assert_eq!(n, 1);
    e.step(TriggerLevels::default());
    assert!(e.step(high).0.contains(Actions::RECORD));
    let (a, ops) = e.step(TriggerLevels {
        copy: true,
        save: true,
        tap: true,
        ..Default::default()
    });
    assert!(a.contains(Actions::TAP) && !a.contains(Actions::RECORD));
    assert_eq!(
        ops,
        PresetOps {
            copy: true,
            save: true
        }
    );
}

#[test]
fn trigger_update_reads_params() {
    let params = MicrocosmParams::default();
    let mut e = TriggerEdges::default();
    let (a, ops) = e.update(&params);
    assert!(a.is_empty());
    assert_eq!(ops, PresetOps::default());
}

#[test]
fn copy_then_save_into_user_slot() {
    let mut presets = UserPresets::default();
    let mut clip = PresetClipboard::default();
    let controls = ControlState {
        mix: 0.3,
        preset: PresetId(21),
        ..Default::default()
    };
    clip.copy(PresetId(21), &controls);
    assert!(clip.save(PresetId(46), &mut presets));
    let slot = presets.slots[2].expect("slot 2");
    assert_eq!(slot.effect_preset, PresetId(21));
    assert_eq!(slot.controls.mix, 0.3);
    // Saving again without a fresh copy changes nothing.
    assert!(!clip.save(PresetId(47), &mut presets));
    assert!(presets.slots[3].is_none());
    // Save onto a factory preset keeps the pending copy and writes nothing.
    clip.copy(PresetId(21), &controls);
    assert!(!clip.save(PresetId(20), &mut presets));
    assert!(clip.save(PresetId(47), &mut presets));
    assert!(presets.slots[3].is_some());
}

#[test]
fn loading_user_slot_yields_factory_preset() {
    let mut presets = UserPresets::default();
    presets.slots[2] = Some(preset(21, 0.3));
    let c = presets.saved_controls(PresetId(46)).unwrap();
    assert_eq!(c.preset, PresetId(21));
    assert!(presets.saved_controls(PresetId(47)).is_none());
    assert!(presets.saved_controls(PresetId(21)).is_none());
}

#[test]
fn trigger_edges_seeded_high_do_not_fire() {
    // A session saved with a trigger left high must not fire it on recall.
    let high = TriggerLevels {
        record: true,
        save: true,
        ..Default::default()
    };
    let mut e = TriggerEdges::default();
    e.seed(high);
    let (a, ops) = e.step(high);
    assert!(a.is_empty());
    assert_eq!(ops, PresetOps::default());
    // A later genuine edge still fires.
    e.step(TriggerLevels::default());
    let (a, ops) = e.step(high);
    assert!(a.contains(Actions::RECORD));
    assert!(ops.save);
}

#[test]
fn trigger_edges_seed_from_params_matches_levels() {
    let params = MicrocosmParams::default();
    let mut e = TriggerEdges::default();
    e.seed_from(&params);
    assert_eq!(TriggerLevels::of(&params), TriggerLevels::default());
    assert!(e.update(&params).0.is_empty());
}

#[test]
fn looper_speed_knob_inverts_ratio() {
    for stepped in [false, true] {
        for r in [0.25f32, 0.5, 0.75, 1.0, 2.0, 3.0, 4.0] {
            if stepped && (r == 0.75 || r == 3.0) {
                continue;
            }
            let x = looper_speed_knob(r, stepped).unwrap();
            assert!((0.0..=1.0).contains(&x));
            let back = looper_speed_ratio(x, stepped);
            assert!(
                (back - r).abs() < 1e-4,
                "stepped={stepped} r={r} x={x} back={back}"
            );
        }
    }
    // Stepped mode snaps to the nearest step.
    assert_eq!(
        looper_speed_ratio(looper_speed_knob(0.9, true).unwrap(), true),
        1.0
    );
    // Out of range clamps; junk is rejected.
    assert_eq!(
        looper_speed_ratio(looper_speed_knob(9.0, false).unwrap(), false),
        4.0
    );
    assert_eq!(looper_speed_knob(0.0, false), None);
    assert_eq!(looper_speed_knob(f32::NAN, true), None);
}

#[test]
fn looper_speed_text_entry_sets_matching_ratio() {
    let params = MicrocosmParams::default();
    let stepped = params.looper_speed_stepped.value();
    let n = params
        .looper_speed
        .string_to_normalized_value("1.00x")
        .unwrap();
    let x = params.looper_speed.preview_plain(n);
    assert_eq!(looper_speed_ratio(x, stepped), 1.0);
    let n = params.looper_speed.string_to_normalized_value("2").unwrap();
    assert_eq!(
        looper_speed_ratio(params.looper_speed.preview_plain(n), stepped),
        2.0
    );
}

fn knobs(preset: u8, mix: f32) -> ControlState {
    ControlState {
        mix,
        preset: PresetId(preset),
        ..ControlState::default()
    }
}

const COPY: PresetOps = PresetOps {
    copy: true,
    save: false,
};
const SAVE: PresetOps = PresetOps {
    copy: false,
    save: true,
};
const NONE: PresetOps = PresetOps {
    copy: false,
    save: false,
};

#[test]
fn save_switches_engine_to_saved_effect() {
    // Copy on factory 3, select user slot 45 holding effect 10, save: engine runs effect 3.
    let mut store = UserPresets::default();
    store.slots[1] = Some(preset(10, 0.9));
    let store = std::sync::Mutex::new(store);
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(3, 0.2), COPY, &store);
    assert_eq!(s.step(&knobs(45, 0.5), NONE, &store).preset, PresetId(10));
    let c = s.step(&knobs(45, 0.5), SAVE, &store);
    assert_eq!(c.preset, PresetId(3));
    assert_eq!(c.mix, 0.2);
    assert_eq!(s.active_effect(), PresetId(3));
    assert_eq!(s.step(&knobs(45, 0.5), NONE, &store).preset, PresetId(3));
}

#[test]
fn save_into_empty_slot_after_moving_runs_copied_effect() {
    let store = std::sync::Mutex::new(UserPresets::default());
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(3, 0.2), COPY, &store);
    s.step(&knobs(7, 0.5), NONE, &store);
    // Empty user slot keeps the previous factory effect.
    assert_eq!(s.step(&knobs(46, 0.5), NONE, &store).preset, PresetId(7));
    let c = s.step(&knobs(46, 0.5), SAVE, &store);
    assert_eq!((c.preset, c.mix), (PresetId(3), 0.2));
}

#[test]
fn reset_keeps_knob_overrides_but_force_reload_restores_saved() {
    let mut store = UserPresets::default();
    store.slots[0] = Some(preset(10, 0.9));
    let store = std::sync::Mutex::new(store);
    let mut s = PresetSession::new(PresetId(0));
    assert_eq!(s.step(&knobs(44, 0.5), NONE, &store).mix, 0.9);
    // Moving the knob takes over.
    assert_eq!(s.step(&knobs(44, 0.6), NONE, &store).mix, 0.6);
    s.reset();
    assert_eq!(s.step(&knobs(44, 0.6), NONE, &store).mix, 0.6);
    // Re-initialisation (state recall) loads the slot afresh.
    s.force_reload();
    assert_eq!(s.step(&knobs(44, 0.6), NONE, &store).mix, 0.9);
}

#[test]
fn reset_drops_waiting_save_and_busy_lock_retries() {
    let store = std::sync::Mutex::new(UserPresets::default());
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(3, 0.2), COPY, &store);
    s.step(&knobs(44, 0.5), NONE, &store);
    {
        let _held = store.lock().unwrap();
        s.step(&knobs(44, 0.5), SAVE, &store);
    }
    // Lock was busy: the save retries on the next buffer.
    assert_eq!(s.step(&knobs(44, 0.5), NONE, &store).preset, PresetId(3));
    assert!(store.lock().unwrap().slots[0].is_some());

    let store = std::sync::Mutex::new(UserPresets::default());
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(3, 0.2), COPY, &store);
    s.step(&knobs(44, 0.5), NONE, &store);
    {
        let _held = store.lock().unwrap();
        s.step(&knobs(44, 0.5), SAVE, &store);
    }
    s.reset();
    s.step(&knobs(44, 0.5), NONE, &store);
    assert!(store.lock().unwrap().slots[0].is_none());
}

#[test]
fn user_presets_forward_compatible_slots() {
    let mut p = UserPresets::default();
    p.slots[0] = Some(preset(21, 0.3));
    p.slots[1] = Some(preset(5, 0.7));
    let mut json: serde_json::Value = serde_json::to_value(&p).unwrap();
    // An older save without a field, and a newer one with an extra unknown field.
    json["slots"][0]["controls"]
        .as_object_mut()
        .unwrap()
        .remove("hold_style");
    json["slots"][1]["controls"]["future_knob"] = serde_json::json!(0.25);
    json["slots"][1]["future_meta"] = serde_json::json!("x");
    let back = UserPresets::from_json(&json.to_string());
    let s0 = back.slots[0].expect("slot missing a field still loads");
    assert_eq!(s0.effect_preset, PresetId(21));
    assert_eq!(s0.controls.mix, 0.3);
    assert_eq!(s0.controls.hold_style, ControlState::default().hold_style);
    let s1 = back.slots[1].expect("slot with an unknown field still loads");
    assert_eq!((s1.effect_preset, s1.controls.mix), (PresetId(5), 0.7));
    // A slot with only some knobs keeps them and defaults the rest.
    let partial = r#"{"slots":[{"effect_preset":7,"controls":{"mix":0.9}}],"version":1}"#;
    let s = UserPresets::from_json(partial).slots[0].expect("partial slot");
    assert_eq!((s.effect_preset, s.controls.mix), (PresetId(7), 0.9));
    assert_eq!(s.controls.filter, ControlState::default().filter);
}

/// State recall / re-activation (`initialize`) of the session state saved with the plugin.
fn recall(s: &PresetSession, knobs: &ControlState, store: &std::sync::Mutex<UserPresets>) -> PresetSession {
    // Round-trip through nih-plug's persisted-field serialisation, as a save/restore does.
    let params = MicrocosmParams::default();
    params.preset_session.store(s.state());
    let fields = params.serialize_fields();
    let restored = MicrocosmParams::default();
    restored.deserialize_fields(&fields);
    let mut fresh = PresetSession::new(PresetId::DEFAULT);
    fresh.restore(restored.preset_session.load(), knobs, &store.lock().unwrap());
    fresh
}

#[test]
fn knob_override_on_user_preset_survives_state_recall() {
    let mut store = UserPresets::default();
    store.slots[0] = Some(preset(10, 0.2));
    let store = std::sync::Mutex::new(store);
    let mut s = PresetSession::new(PresetId(3));
    assert_eq!(s.step(&knobs(44, 0.5), NONE, &store).mix, 0.2);
    assert_eq!(s.step(&knobs(44, 0.6), NONE, &store).mix, 0.6);
    let mask = s.overridden_mask();
    assert_eq!(mask & MIX_BIT, 0);

    let mut r = recall(&s, &knobs(44, 0.6), &store);
    let c = r.step(&knobs(44, 0.6), NONE, &store);
    assert_eq!((c.mix, c.preset), (0.6, PresetId(10)));
    assert_eq!(r.overridden_mask(), mask);
    // Untouched fields still hold the saved preset until their knob moves.
    let mut k = knobs(44, 0.6);
    k.filter = 0.4;
    assert_eq!(r.step(&knobs(44, 0.6), NONE, &store).filter, 1.0);
    assert_eq!(r.step(&k, NONE, &store).filter, 0.4);

    // Re-activation with the same state (initialize without set_state) changes nothing.
    let mut again = recall(&r, &k, &store);
    assert_eq!(again.step(&k, NONE, &store), r.step(&k, NONE, &store));
}

#[test]
fn recall_on_empty_user_slot_restores_previous_effect() {
    let store = std::sync::Mutex::new(UserPresets::default());
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(7, 0.5), NONE, &store);
    assert_eq!(s.step(&knobs(46, 0.5), NONE, &store).preset, PresetId(7));
    let mut r = recall(&s, &knobs(46, 0.5), &store);
    assert_eq!(r.step(&knobs(46, 0.5), NONE, &store).preset, PresetId(7));
}

#[test]
fn recall_with_changed_preset_param_reloads() {
    let mut store = UserPresets::default();
    store.slots[0] = Some(preset(10, 0.2));
    store.slots[1] = Some(preset(11, 0.3));
    let store = std::sync::Mutex::new(store);
    let mut s = PresetSession::new(PresetId(3));
    s.step(&knobs(44, 0.5), NONE, &store);
    s.step(&knobs(44, 0.6), NONE, &store);
    // The recalled preset param is another slot: that slot loads afresh.
    let mut r = recall(&s, &knobs(45, 0.6), &store);
    let c = r.step(&knobs(45, 0.6), NONE, &store);
    assert_eq!((c.mix, c.preset), (0.3, PresetId(11)));
    // No saved session at all (older state): the selected slot loads afresh.
    let params = MicrocosmParams::default();
    let mut f = PresetSession::new(PresetId::DEFAULT);
    f.restore(params.preset_session.load(), &knobs(44, 0.6), &store.lock().unwrap());
    assert_eq!(f.step(&knobs(44, 0.6), NONE, &store).mix, 0.2);
}

#[test]
fn session_state_cell_is_lock_free() {
    assert!(nih_plug::prelude::Params::serialize_fields(&MicrocosmParams::default())
        .contains_key("preset-session"));
    assert!(mc_plugin::user_presets::session_state_is_lock_free());
}

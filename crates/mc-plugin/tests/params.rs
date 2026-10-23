use mc_dsp::{Actions, ControlState, PresetId, ReverbMode, Subdivision};
use mc_plugin::params::{MicrocosmParams, TriggerEdges, TriggerLevels};
use mc_plugin::user_presets::{
    ControlResolver, PresetClipboard, PresetOps, UserPreset, UserPresets,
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
        looper_on: true,
        preset: PresetId(5),
        ..Default::default()
    };
    let knobs = ControlState::default();
    let mut r = ControlResolver::default();
    r.load(&saved, &knobs);
    let out = r.resolve(&knobs);
    assert_eq!(out.filter, 0.1);
    assert!(out.looper_on);
    assert_eq!(out.preset, PresetId(5));
    r.clear();
    assert_eq!(r.resolve(&knobs), knobs);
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

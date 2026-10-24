use mc_dsp::controls::*;
use mc_dsp::engine::*;
use mc_dsp::placeholder::DryEngine;
use mc_dsp::presets::*;
use mc_dsp::BLOCK;

#[test]
fn preset_names() {
    assert_eq!(PresetId(0).name(), "ARP A");
    assert_eq!(PresetId(21).name(), "MOSAIC B");
    assert_eq!(PresetId(43).name(), "WARP D");
    assert_eq!(PresetId(44).name(), "USER 1-A");
    assert_eq!(PresetId(59).name(), "USER 4-D");
    assert_eq!(PresetId(20).effect(), Some(Effect::Mosaic));
    assert_eq!(PresetId(20).variant(), 0);
    assert!(PresetId(44).is_user());
    assert_eq!(PresetId(44).user_slot(), Some(0));
    assert_eq!(PresetId::DEFAULT, PresetId(20));
}

#[test]
fn categories_cover_all_effects() {
    use Effect::*;
    let all = [Arp, Interrupt, Blocks, Glide, Seq, Mosaic, Haze, Tunnel, Strum, Pattern, Warp];
    let cats = [Category::MicroLoop, Category::Granules, Category::Glitch, Category::Multidelay];
    for e in all {
        assert_eq!(cats.iter().filter(|c| e.category() == **c).count(), 1);
    }
    assert_eq!(Mosaic.category(), Category::MicroLoop);
    assert_eq!(Arp.category(), Category::Glitch);
    assert_eq!(Warp.category(), Category::Multidelay);
    assert_eq!(Mosaic.name(), "MOSAIC");
    assert_eq!(Category::MicroLoop.name(), "MICRO LOOP");
}

#[test]
fn looper_speed_curve() {
    let c = |x| looper_speed_ratio(x, false);
    assert!((c(0.0) - 0.25).abs() < 1e-6);
    assert!((c(0.275) - 0.625).abs() < 1e-6);
    assert!((c(0.5) - 1.0).abs() < 1e-6);
    assert!((c(0.6) - 1.0).abs() < 1e-6);
    assert!((c(0.75) - 2.5).abs() < 1e-6);
    assert!((c(1.0) - 4.0).abs() < 1e-6);
    let s = |x| looper_speed_ratio(x, true);
    assert_eq!(s(0.0), 0.25);
    assert_eq!(s(0.3), 0.5);
    assert_eq!(s(0.5), 1.0);
    assert_eq!(s(0.7), 2.0);
    assert_eq!(s(0.9), 4.0);
    assert_eq!(s(1.0), 4.0);
}

#[test]
fn subdivision_rates() {
    assert_eq!(Subdivision::Tap.rate(), 1.0);
    assert_eq!(Subdivision::Octuple.rate(), 8.0);
    assert_eq!(Subdivision::Quarter.label(), "1/4");
    assert_eq!(Subdivision::Half.label(), "1/2");
    assert_eq!(Subdivision::Tap.label(), "TAP");
    assert_eq!(Subdivision::Double.label(), "2X");
    assert_eq!(Subdivision::Quad.label(), "4X");
    assert_eq!(Subdivision::Octuple.label(), "8X");
    assert_eq!(ReverbMode::LargeHall.label(), "Large Hall");
}

#[test]
fn actions_bitset() {
    let mut a = Actions::empty();
    assert!(a.is_empty());
    a.insert(Actions::RECORD);
    a.insert(Actions::STOP);
    assert!(a.contains(Actions::RECORD));
    assert!(a.contains(Actions::STOP));
    assert!(!a.contains(Actions::PLAY));
    assert!(!a.is_empty());
}

#[test]
fn dry_engine_passes_through() {
    let mut e = DryEngine::default();
    let mut io = [[0.0f32; 2]; BLOCK];
    for (i, f) in io.iter_mut().enumerate() {
        *f = [i as f32 * 0.01, -(i as f32) * 0.01];
    }
    let orig = io;
    let mut c = ControlState { looper_on: true, ..Default::default() };
    let ctx = BlockContext { tempo_bpm: 120.0, beat: 0.0, playing: true, jumped: false };
    e.process_block(&mut io, &ctx, &c, Actions::empty());
    assert_eq!(io, orig);
    assert_eq!(e.latency(), 0);
    assert_eq!(e.status().looper, LooperState::Armed);
    c.looper_on = false;
    e.process_block(&mut io, &ctx, &c, Actions::empty());
    assert_eq!(e.status().looper, LooperState::Off);
}

#[test]
fn control_state_defaults_and_serde_roundtrip() {
    let d = ControlState::default();
    assert_eq!(d.preset, PresetId(20));
    assert_eq!(d.looper_speed, 0.575);
    assert!(d.looper_speed_stepped);
    assert_eq!(d.reverb_mode, ReverbMode::LargeHall);
    assert_eq!(d.mod_rate, 0.0);
    assert_eq!(d.fx_volume, 1.0);
    let j = serde_json::to_string(&d).unwrap();
    let back: ControlState = serde_json::from_str(&j).unwrap();
    assert_eq!(d, back);
}

#[test]
fn control_state_missing_fields_take_defaults() {
    let c: mc_dsp::ControlState = serde_json::from_str(r#"{"mix":0.1,"unknown":true}"#).unwrap();
    assert_eq!(c.mix, 0.1);
    assert_eq!(c.filter, mc_dsp::ControlState::default().filter);
    // Enum serde names are stable.
    let j = serde_json::to_value(mc_dsp::ControlState::default()).unwrap();
    assert_eq!(j["subdivision"], "Tap");
    assert_eq!(j["reverb_mode"], "LargeHall");
    assert_eq!(j["hold_style"], "Toggle");
}

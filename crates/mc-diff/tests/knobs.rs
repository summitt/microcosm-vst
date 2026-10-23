//! The knob layer (`mc_dsp::control::knobs`) against the firmware's knob entry point
//! FUN_080d9900 → FUN_080df7be (re/findings/chain-gains.md §7).
//!
//! One fixture machine and one Rust model run side by side: every knob, both layers, all 128
//! raw values (up, then down, so the zone hysteresis is crossed both ways) go through
//! FUN_080d9900 on the machine and through `KnobLayer::apply` + `KnobTargets::drive_gains` in
//! Rust. After each call the app and audio-object fields the firmware writes are compared with
//! the Rust targets and gains.
//!
//! The machine is reused across calls instead of restored: the Rust side starts from the
//! machine's decoded state and mirrors every call, so both carry the same history (zone holds,
//! ramp positions, the Mix law's stored input); that history is part of what is compared.

use bfin_emu::{Machine, Reg};
use mc_diff::decode::{decode_gains, GAINS_LEN};
use mc_diff::mosaic_a;
use mc_dsp::chain::gains::Gains;
use mc_dsp::control::knobs::{
    looper_speed, reverb_mode_for, subdivision_zone, KnobLayer, KnobTargets,
};
use mc_dsp::{ControlState, ReverbMode, Subdivision};

const APP: u32 = 0x0800_CDBC;
const AUDIO_OBJ: u32 = 0x0800_4780;
const KNOB_ENTRY: u32 = 0x080D_9900;
/// Shift layer active (byte).
const SHIFT: u32 = APP + 0x320;
/// Time knob mode (word): 0 subdivisions, 1 tempo.
const TIME_MODE: u32 = APP + 0x254;
/// Looper state flags that make Shift+Time stop the looper instead (bytes).
const LOOPER_FLAGS: u32 = 0x0800_C7AE;
/// Pointers to the knob structs, by knob id 0..=7.
const KNOB_PTRS: [u32; 8] = [
    0x0800_40FC,
    0x0800_4110,
    0x0800_4108,
    0x0800_4100,
    0x0800_4104,
    0x0800_4114,
    0x0800_410C,
    0x0800_4118,
];
const KNOB_LEN: usize = 0x34;

const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const BUDGET: u64 = 5_000_000;

fn machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

fn float(m: &Machine, addr: u32) -> u32 {
    m.read_u32(addr)
}

/// The machine and the Rust model side by side.
struct Pair {
    m: Machine,
    knobs: [u32; 8],
    layer: KnobLayer,
    targets: KnobTargets,
    gains: Gains,
    c: ControlState,
}

impl Pair {
    fn new() -> Self {
        let m = machine();
        let knobs = KNOB_PTRS.map(|p| m.read_u32(p));
        for (id, &k) in knobs.iter().enumerate() {
            assert_eq!(m.read_u8(k) as usize, id, "knob struct {k:#x}: id");
        }
        let mut layer = KnobLayer::new();
        layer.shape_zone = m.read_u8(knobs[1] + 0x1C);
        let gains = decode_gains(&m.read_bytes(AUDIO_OBJ, GAINS_LEN));
        let targets = KnobTargets {
            looper_speed: f32::from_bits(float(&m, APP + 0x4798)),
            ..KnobTargets::default()
        };
        Pair {
            m,
            knobs,
            layer,
            targets,
            gains,
            c: ControlState::default(),
        }
    }

    /// FUN_080d9900(app, raw, knob `id`) on the machine (with `x` in the knob's shift-layer
    /// slot +0xC when `shift`), and the same change of `c` in Rust (`edit`).
    fn turn(&mut self, id: usize, raw: u8, shift: bool, edit: impl FnOnce(&mut ControlState)) {
        let knob = self.knobs[id];
        let saved = self.m.read_bytes(knob, KNOB_LEN);
        self.m.write_bytes(SHIFT, &[u8::from(shift)]);
        if shift {
            self.m.write_u32(knob + 0xC, (raw as f32 / 127.0).to_bits());
        }
        self.m
            .call(KNOB_ENTRY, &[APP, raw.into(), knob], BUDGET)
            .unwrap_or_else(|e| panic!("knob {id} raw {raw} shift {shift}: {e}"));
        if shift {
            // In the plugin the Shift-layer parameters are separate from the knob's own
            // position; the pot path (FUN_080d8f94) writes only +0xC in Shift mode.
            self.m.write_bytes(knob, &saved);
        }
        let prev = self.c;
        edit(&mut self.c);
        self.layer.apply(&self.c, &prev, &mut self.targets);
        self.targets.drive_gains(&mut self.gains);
    }

    fn app_f32(&self, off: u32) -> u32 {
        float(&self.m, APP + off)
    }

    #[track_caller]
    fn check_gains(&self, what: &str) {
        let fw = decode_gains(&self.m.read_bytes(AUDIO_OBJ, GAINS_LEN));
        assert_eq!(fw, self.gains, "{what}: gains");
    }
}

fn x(raw: u8) -> f32 {
    raw as f32 / 127.0
}

/// Raw values up, then down.
fn raws() -> impl Iterator<Item = u8> {
    (0..=127).chain((0..=127).rev())
}

#[test]
fn knob_layer_matches_firmware() {
    let mut p = Pair::new();
    assert_eq!(p.m.read_u32(TIME_MODE), 0, "fixture time mode");
    assert_eq!(p.m.read_bytes(LOOPER_FLAGS, 2), [0, 0], "looper flags");
    assert_eq!(p.m.read_u8(p.knobs[3] + 0x10), 0, "time knob force flag");

    for raw in raws() {
        let w = format!("primary raw {raw}");
        p.turn(0, raw, false, |c| c.activity = x(raw));
        assert_eq!(
            p.targets.activity.to_bits(),
            float(&p.m, p.knobs[0] + 8),
            "{w}: activity"
        );

        p.turn(1, raw, false, |c| c.shape = x(raw));
        assert_eq!(
            p.layer.shape_zone,
            p.m.read_u8(p.knobs[1] + 0x1C),
            "{w}: shape zone"
        );
        assert_eq!(
            u32::from(p.targets.shape),
            p.m.read_u32(APP + 0x60),
            "{w}: shape"
        );

        p.turn(2, raw, false, |c| c.filter = x(raw));
        assert_eq!(
            p.targets.filter_cutoff.to_bits(),
            p.app_f32(0x4760),
            "{w}: cutoff"
        );

        // Time: the plugin's Time parameter is the subdivision itself; the knob's raw → zone
        // curve (with its hold) is checked through `subdivision_zone`.
        let held = p.m.read_u8(p.knobs[3] + 0x1C);
        let zone = subdivision_zone(raw, held);
        let sub = zone.min(5);
        p.turn(3, raw, false, |c| {
            c.subdivision = SUBDIVISIONS[usize::from(sub)]
        });
        assert_eq!(zone, p.m.read_u8(p.knobs[3] + 0x1C), "{w}: time zone");
        assert_eq!(
            p.targets.subdivision,
            p.m.read_u8(APP + 0x302),
            "{w}: subdivision"
        );

        p.turn(4, raw, false, |c| c.repeats = x(raw));
        assert_eq!(
            p.targets.repeats.to_bits(),
            float(&p.m, p.knobs[4] + 8),
            "{w}: repeats"
        );

        p.turn(5, raw, false, |c| c.space = x(raw));
        assert_eq!(
            p.targets.space.to_bits(),
            p.app_f32_audio(0x118C),
            "{w}: space"
        );
        p.check_gains(&format!("{w}: space"));

        p.turn(6, raw, false, |c| c.mix = x(raw));
        assert_eq!(p.targets.mix.to_bits(), p.app_f32_audio(0x10), "{w}: mix");
        p.check_gains(&format!("{w}: mix"));

        p.turn(7, raw, false, |c| c.loop_level = x(raw));
        p.check_gains(&format!("{w}: loop level"));
    }

    for time_mode in [0u32, 1] {
        p.m.write_u32(TIME_MODE, time_mode);
        for raw in raws() {
            let w = format!("shift (time mode {time_mode}) raw {raw}");
            p.turn(0, raw, true, |_| {});
            p.check_gains(&format!("{w}: activity"));

            p.turn(1, raw, true, |c| c.mod_rate = x(raw));
            assert_eq!(
                p.targets.mod_rate.to_bits(),
                p.app_f32(0x4B28),
                "{w}: mod rate"
            );
            assert_eq!(
                p.targets.mod_rate.to_bits(),
                p.app_f32(0x4770),
                "{w}: mod rate copy"
            );

            p.turn(2, raw, true, |c| c.resonance = x(raw));
            assert_eq!(
                p.targets.resonance.to_bits(),
                p.app_f32(0x4B20),
                "{w}: resonance"
            );
            assert_eq!(
                p.targets.resonance.to_bits(),
                p.app_f32(0x4784),
                "{w}: resonance copy"
            );

            p.turn(3, raw, true, |c| {
                c.looper_speed = x(raw);
                c.looper_speed_stepped = time_mode == 0;
            });
            assert_eq!(
                p.targets.looper_speed.to_bits(),
                p.app_f32(0x4798),
                "{w}: looper speed"
            );

            p.turn(4, raw, true, |c| c.mod_depth = x(raw));
            assert_eq!(
                p.targets.mod_depth.to_bits(),
                p.app_f32(0x476C),
                "{w}: mod depth"
            );

            let mode = reverb_mode_for(x(raw));
            p.turn(5, raw, true, |c| {
                c.reverb_mode = REVERB_MODES[usize::from(mode)]
            });
            assert_eq!(
                (p.targets.reverb_mode as f32).to_bits(),
                p.app_f32(0x4B1C),
                "{w}: reverb mode"
            );

            p.turn(6, raw, true, |c| c.fx_volume = x(raw));
            assert_eq!(
                p.targets.fx_volume.to_bits(),
                p.app_f32(0x4B34),
                "{w}: fx volume"
            );
            assert_eq!(
                p.targets.fx_volume.to_bits(),
                p.app_f32(0x477C),
                "{w}: fx volume copy"
            );
            p.check_gains(&format!("{w}: fx volume"));

            p.turn(7, raw, true, |c| c.loop_fade = x(raw));
            assert_eq!(
                p.targets.loop_fade.to_bits(),
                p.app_f32(0x4788),
                "{w}: loop fade"
            );
        }
    }
}

/// Shift+Time's looper speed at the curve's break points, where the firmware leaves the speed
/// unchanged (exactly 0.5 and 0.65) or clamps it.
#[test]
fn looper_speed_matches_firmware_at_break_points() {
    let mut p = Pair::new();
    p.m.write_u32(TIME_MODE, 1);
    let knob = p.knobs[3];
    for v in [
        0.3f32, 0.5, 0.05, 0.0501, 0.65, 0.6501, 0.85, 0.8499, 0.7, 1.0, 0.0, 0.2,
    ] {
        let before = p.app_f32(0x4798);
        p.m.write_bytes(SHIFT, &[1]);
        p.m.write_u32(knob + 0xC, v.to_bits());
        let saved = p.m.read_bytes(knob, KNOB_LEN);
        p.m.call(KNOB_ENTRY, &[APP, 64, knob], BUDGET).unwrap();
        p.m.write_bytes(knob, &saved);
        let expected = looper_speed(v, false).map_or(before, f32::to_bits);
        assert_eq!(p.app_f32(0x4798), expected, "looper speed at {v}");
    }
}

/// The subdivision zone of each Subdiv CC value (CC 5 sends the Time knob these raw values).
#[test]
fn subdivision_cc_values_select_each_subdivision() {
    for (i, raw) in [8u8, 32, 56, 88, 105, 126].into_iter().enumerate() {
        assert_eq!(usize::from(subdivision_zone(raw, 0)), i, "raw {raw}");
    }
}

const SUBDIVISIONS: [Subdivision; 6] = [
    Subdivision::Quarter,
    Subdivision::Half,
    Subdivision::Tap,
    Subdivision::Double,
    Subdivision::Quad,
    Subdivision::Octuple,
];

const REVERB_MODES: [ReverbMode; 4] = [
    ReverbMode::BrightRoom,
    ReverbMode::DarkMedium,
    ReverbMode::LargeHall,
    ReverbMode::Ambient,
];

impl Pair {
    fn app_f32_audio(&self, off: u32) -> u32 {
        float(&self.m, AUDIO_OBJ + off)
    }
}

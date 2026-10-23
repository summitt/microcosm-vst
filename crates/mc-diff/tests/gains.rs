//! The gain stages (`mc_dsp::chain::gains`) against the firmware (re/findings/chain-gains.md):
//! the gain-ramp update FUN_11a027f0 captured in the main process, the mute fade at the start of
//! the main process, and the gain setters called directly on the fixture machine.

use bfin_emu::{Machine, Reg};
use mc_diff::decode::{decode_gains, GAINS_LEN};
use mc_diff::{
    assert_words_eq, capture_calls, capture_section, mosaic_a, noise_block, read_i32s, region,
};
use mc_dsp::chain::gains::{Gains, UNITY};

const AUDIO_OBJ: u32 = 0x0800_4780;
const RAMP_UPDATE: u32 = 0x11A0_27F0;
const MAIN_PROCESS: u32 = 0x11A0_2F48;
/// Where every path of the main process's mute fade continues (0x11A02F8E).
const MUTE_FADE_END: u32 = 0x11A0_2F8E;
/// The flag FUN_11a04f6e stores when a mute fade completes.
const MUTE_NOTICE: u32 = 0x1190_2FE4;
/// The mute fade's floor, a word written at start-up.
const MUTE_FLOOR_WORD: u32 = 0x1190_2B88;

const SET_DRY: u32 = 0x11A0_1E2A;
const SET_WET: u32 = 0x11A0_1E56;
const SET_MIX: u32 = 0x11A0_1E82;
const SET_SPACE: u32 = 0x11A0_1F4A;
const SET_REVERB_SEND: u32 = 0x11A0_1F18;
const SET_LOOP_LEVEL: u32 = 0x11A0_179A;
const SET_FX_VOLUME: u32 = 0x11A0_2C18;
const SET_EFFECT_SEND: u32 = 0x11A0_2C6A;
const ENGAGE: u32 = 0x11A0_1BCE;
const BYPASS: u32 = 0x11A0_1BA2;
const SET_ENGINE_IN: u32 = 0x11A0_1A90;
const SET_ENGINE_OUT: u32 = 0x11A0_1AA4;
const SET_FX_OUT: u32 = 0x11A0_1AC8;
const SET_MUTE: u32 = 0x11A0_2450;
const SET_REVERB_PARAM_A: u32 = 0x11A0_3D36;
const SET_REVERB_PARAM_B: u32 = 0x11A0_3D50;
const CONSTRUCTOR: u32 = 0x11A0_3D6A;

/// The buffers FUN_11a027f0 writes: (name, audio-object offset).
const BUFFERS: [(&str, u32); 7] = [
    ("reverb send", 0x1C7C),
    ("space reverb", 0x1BFC),
    ("space dry", 0x1C3C),
    ("fx out", 0x130),
    ("wet", 0x198),
    ("dry", 0x1DC),
    ("loop level", 0x114C),
];

const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const BUDGET: u64 = 200_000;
const STEP_FAST: u32 = 0x51_EB85;

/// A fixture machine with scratch RAM for direct calls' stack.
fn machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

fn gains_of(m: &Machine) -> Gains {
    decode_gains(&m.read_bytes(AUDIO_OBJ, GAINS_LEN))
}

/// Panics unless the two states are equal, float fields compared by bit pattern (so a NaN mix
/// compares equal to the same NaN).
#[track_caller]
fn assert_same(expected: &Gains, actual: &Gains, what: &str) {
    let floats = |g: &Gains| {
        [
            g.wet_scale,
            g.dry_scale,
            g.mix,
            g.space,
            g.reverb_size,
            g.reverb_size_applied,
        ]
        .map(f32::to_bits)
    };
    let zeroed = |g: &Gains| Gains {
        wet_scale: 0.0,
        dry_scale: 0.0,
        mix: 0.0,
        space: 0.0,
        reverb_size: 0.0,
        reverb_size_applied: 0.0,
        ..*g
    };
    assert_eq!(
        floats(expected),
        floats(actual),
        "{what}: float fields (bits)"
    );
    assert_eq!(zeroed(expected), zeroed(actual), "{what}");
}

fn call(m: &mut Machine, func: u32, args: &[u32]) {
    m.call(func, args, BUDGET)
        .unwrap_or_else(|e| panic!("calling {func:#010x}{args:x?}: {e}"));
}

fn f(x: f32) -> u32 {
    x.to_bits()
}

/// A capture round's preparation: firmware setter calls on the machine.
type Round = Box<dyn Fn(&mut Machine)>;

/// Captures `blocks` calls of FUN_11a027f0 and replays each from its decoded before-state.
fn check_ramp_update(m: &mut Machine, what: &str, blocks: usize, seed: &mut u64) -> usize {
    let records = capture_calls(
        m,
        RAMP_UPDATE,
        1,
        |_| vec![(AUDIO_OBJ, GAINS_LEN as u32)],
        blocks,
        || noise_block(seed),
        blocks,
    )
    .expect("capturing FUN_11a027f0");
    assert_eq!(records.len(), blocks, "{what}: one call per block");
    for (i, r) in records.iter().enumerate() {
        assert_eq!(r.args[0], AUDIO_OBJ);
        let before = region(&r.before, AUDIO_OBJ, GAINS_LEN);
        let after = region(&r.after, AUDIO_OBJ, GAINS_LEN);
        let mut g = decode_gains(before);
        let resize_expected = g.reverb_size != g.reverb_size_applied;
        let out = g.block();
        assert_eq!(
            out.reverb_resize.is_some(),
            resize_expected,
            "{what}, call {i}: reverb resize"
        );
        let vectors = [
            out.reverb_send,
            out.space_reverb,
            out.space_dry,
            out.fx_out,
            out.wet,
            out.dry,
            out.loop_level,
        ];
        for ((name, off), v) in BUFFERS.iter().zip(&vectors) {
            let fw = read_i32s(&after[*off as usize..*off as usize + 64]);
            assert_words_eq(&format!("{what}: {name} (obj+{off:#x})"), i, &fw, v);
        }
        assert_same(
            &decode_gains(after),
            &g,
            &format!("{what}, call {i}: after-state"),
        );
    }
    records.len()
}

/// Port protocol capture: FUN_11a027f0 on MOSAIC A, with the gains moved between rounds through
/// the firmware's own setters so that every ramp moves (both directions) during the capture.
#[test]
fn gain_ramp_update_matches_firmware() {
    let mut m = machine();
    let mut seed = 0x6A1_25EE_u64;
    let mut n = check_ramp_update(&mut m, "settled", 8, &mut seed);
    let obj = AUDIO_OBJ;
    let rounds: Vec<(&str, Round)> = vec![
        (
            "mix to wet, space up",
            Box::new(move |m| {
                call(m, SET_MIX, &[obj, f(0.9)]);
                call(m, SET_SPACE, &[obj, f(0.8)]);
                call(m, SET_LOOP_LEVEL, &[obj, f(0.6)]);
                call(m, SET_REVERB_PARAM_A, &[obj, f(0.5)]);
                call(m, SET_REVERB_PARAM_B, &[obj, f(1.0)]);
            }),
        ),
        (
            "mix to centre, space down, fx volume",
            Box::new(move |m| {
                call(m, SET_FX_VOLUME, &[obj, f(0.3)]);
                call(m, SET_MIX, &[obj, f(0.5)]);
                call(m, SET_SPACE, &[obj, f(0.2)]);
                call(m, SET_REVERB_SEND, &[obj, f(0.7)]);
                call(m, SET_EFFECT_SEND, &[obj, f(0.25)]);
                call(m, SET_LOOP_LEVEL, &[obj, f(0.1)]);
                call(m, SET_REVERB_PARAM_A, &[obj, f(0.0)]);
            }),
        ),
        (
            "bypass, relay fade down",
            Box::new(move |m| {
                call(m, BYPASS, &[obj]);
                call(m, SET_ENGINE_IN, &[obj, 0, STEP_FAST]);
                call(m, SET_ENGINE_OUT, &[obj, 0, 0x1_0000]);
                call(m, SET_FX_OUT, &[obj, 0, 0x7_0000]);
                m.write_u32(obj + 0x1100, 0);
                m.write_u32(obj + 0x10F8, 1);
                m.write_u32(obj + 0x1D8, 0x4000_0000);
                call(m, SET_MIX, &[obj, f(0.0)]);
            }),
        ),
        (
            "engage, relay fade up",
            Box::new(move |m| {
                call(m, ENGAGE, &[obj]);
                call(m, SET_ENGINE_IN, &[obj, UNITY as u32, STEP_FAST]);
                call(m, SET_ENGINE_OUT, &[obj, UNITY as u32, STEP_FAST]);
                call(m, SET_FX_OUT, &[obj, UNITY as u32, 0x30_0000]);
                m.write_u32(obj + 0x10F8, 0);
                m.write_u32(obj + 0x10FC, 0x1234_5678);
                call(m, SET_MIX, &[obj, f(0.3)]);
                call(m, SET_SPACE, &[obj, f(0.005)]);
                call(m, SET_EFFECT_SEND, &[obj, f(1.0)]);
            }),
        ),
        (
            "extreme steps",
            Box::new(move |m| {
                call(m, SET_DRY, &[obj, f(-1.0)]);
                call(m, SET_WET, &[obj, f(-0.5)]);
                call(m, SET_FX_OUT, &[obj, i32::MIN as u32, 0x7FFF_FFFF]);
                call(m, SET_ENGINE_IN, &[obj, 0x10, 0x7FFF_FFFF]);
                call(m, SET_LOOP_LEVEL, &[obj, f(-1.0)]);
            }),
        ),
    ];
    for (what, prepare) in &rounds {
        prepare(&mut m);
        n += check_ramp_update(&mut m, what, 16, &mut seed);
    }
    assert!(n >= 64, "{n} calls");
}

/// The mute fade at the start of the main process (0x11A02F48 to 0x11A02F8E): muting from unity,
/// reaching the floor, and unmuting.
#[test]
fn mute_fade_matches_firmware() {
    let mut m = machine();
    assert_eq!(
        m.read_u32(MUTE_FLOOR_WORD) as i32,
        mc_dsp::chain::gains::MUTE_FLOOR
    );
    let mut seed = 0x307E_u64;
    let mut check = |m: &mut Machine, what: &str, blocks: usize| {
        let records = capture_section(
            m,
            MAIN_PROCESS,
            MUTE_FADE_END,
            |_| vec![(AUDIO_OBJ, GAINS_LEN as u32), (MUTE_NOTICE, 4)],
            blocks,
            || noise_block(&mut seed),
            blocks,
        )
        .expect("capturing the mute fade");
        assert_eq!(records.len(), blocks, "{what}");
        let mut notices = 0;
        for (i, r) in records.iter().enumerate() {
            let mut g = decode_gains(region(&r.before, AUDIO_OBJ, GAINS_LEN));
            let mut notice = region(&r.before, MUTE_NOTICE, 1)[0];
            if let Some(muted) = g.mute_step() {
                notice = u8::from(muted);
                notices += 1;
            }
            assert_same(
                &decode_gains(region(&r.after, AUDIO_OBJ, GAINS_LEN)),
                &g,
                &format!("{what}, block {i}: after-state"),
            );
            assert_eq!(
                region(&r.after, MUTE_NOTICE, 1)[0],
                notice,
                "{what}, block {i}: FUN_11a04f6e flag"
            );
        }
        notices
    };
    call(&mut m, SET_MUTE, &[AUDIO_OBJ, 1]);
    assert_eq!(check(&mut m, "muting from unity", 16), 0);
    m.write_u32(AUDIO_OBJ + 0x94, 0x1F00);
    assert_eq!(check(&mut m, "reaching the floor", 16), 1);
    assert!(gains_of(&m).muted);
    call(&mut m, SET_MUTE, &[AUDIO_OBJ, 0]);
    assert_eq!(check(&mut m, "unmuting", 8), 1);
    assert!(!gains_of(&m).muted);
}

/// The port protocol's setter sweep: all 128 CC values `i / 127` plus 0.25, 0.5 and 0.75.
fn sweep() -> Vec<f32> {
    (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .collect()
}

/// Calls a firmware setter on the audio object and the Rust setter on its decoded copy, then
/// compares the whole decoded state.
fn check_setter(m: &mut Machine, name: &str, func: u32, args: &[u32], rust: impl Fn(&mut Gains)) {
    let mut g = gains_of(m);
    let mut call_args = vec![AUDIO_OBJ];
    call_args.extend_from_slice(args);
    call(m, func, &call_args);
    rust(&mut g);
    assert_same(&gains_of(m), &g, &format!("{name}({args:x?})"));
}

#[test]
fn mix_law_matches_firmware() {
    let mut m = machine();
    for scale in [1.0f32, 0.3, 0.0] {
        m.write_u32(AUDIO_OBJ, scale.to_bits());
        m.write_u32(AUDIO_OBJ + 4, (1.0 - scale / 2.0).to_bits());
        for x in sweep().into_iter().chain([-0.25, 1.5, f32::NAN]) {
            // Move the ramps off their targets so the glide steps are not trivial.
            m.write_u32(AUDIO_OBJ + 0x18C, (x * 1e9) as i32 as u32);
            m.write_u32(AUDIO_OBJ + 0x1D8, (x * -7e8) as i32 as u32);
            check_setter(&mut m, "set_mix", SET_MIX, &[f(x)], |g| g.set_mix(x));
        }
    }
}

#[test]
fn glide_setters_match_firmware() {
    let mut m = machine();
    for x in sweep().into_iter().chain([-1.0, -0.5, 2.0]) {
        m.write_u32(AUDIO_OBJ + 0x1D8, i32::MIN as u32);
        check_setter(&mut m, "dry glide", SET_DRY, &[f(x)], |g| {
            g.dry.glide_to(mc_dsp::rom::f_to_fr32(x))
        });
        m.write_u32(AUDIO_OBJ + 0x18C, (x * 3e8) as i32 as u32);
        check_setter(&mut m, "wet glide", SET_WET, &[f(x)], |g| {
            g.wet.glide_to(mc_dsp::rom::f_to_fr32(x))
        });
    }
}

#[test]
fn space_law_matches_firmware() {
    let mut m = machine();
    for ready in [0u8, 1] {
        for mode in 0..4u32 {
            m.write_bytes(AUDIO_OBJ + 0x228, &[ready]);
            m.write_u32(AUDIO_OBJ + 0x22C, mode);
            for x in sweep()
                .into_iter()
                .chain([0.0099, 0.01, 0.2999, 0.3, 0.5001, -0.1, 1.2])
            {
                check_setter(&mut m, "set_space", SET_SPACE, &[f(x)], |g| g.set_space(x));
            }
        }
    }
}

#[test]
fn value_setters_match_firmware() {
    let mut m = machine();
    for x in sweep().into_iter().chain([-1.0, 1.5]) {
        check_setter(&mut m, "set_fx_volume", SET_FX_VOLUME, &[f(x)], |g| {
            g.set_fx_volume(x)
        });
        check_setter(&mut m, "set_loop_level", SET_LOOP_LEVEL, &[f(x)], |g| {
            g.set_loop_level(x)
        });
        check_setter(&mut m, "set_reverb_send", SET_REVERB_SEND, &[f(x)], |g| {
            g.set_reverb_send(x)
        });
        check_setter(&mut m, "set_effect_send", SET_EFFECT_SEND, &[f(x)], |g| {
            g.set_effect_send(x)
        });
    }
}

/// `set_engaged` is the audio object's engage / bypass (FUN_11a01bce / FUN_11a01ba2) plus the
/// three ramp setters the footswitch handlers call.
#[test]
fn engage_and_mute_match_firmware() {
    let mut m = machine();
    for on in [false, true, true, false] {
        let mut g = gains_of(&m);
        let target = if on { UNITY as u32 } else { 0 };
        call(&mut m, if on { ENGAGE } else { BYPASS }, &[AUDIO_OBJ]);
        for setter in [SET_ENGINE_IN, SET_ENGINE_OUT, SET_FX_OUT] {
            call(&mut m, setter, &[AUDIO_OBJ, target, STEP_FAST]);
        }
        g.set_engaged(on);
        assert_same(&gains_of(&m), &g, &format!("set_engaged({on})"));
        for mute in [true, false] {
            check_setter(&mut m, "set_muted", SET_MUTE, &[u32::from(mute)], |g| {
                g.set_muted(mute)
            });
        }
    }
}

/// `Gains::new()` is what the audio object's constructor leaves in a zeroed object.
#[test]
fn new_matches_constructor() {
    let mut m = machine();
    m.write_bytes(AUDIO_OBJ, &vec![0; 0x1D00]);
    m.call(CONSTRUCTOR, &[AUDIO_OBJ], 50_000_000)
        .expect("running the constructor");
    assert_same(&gains_of(&m), &Gains::new(), "constructor");
}

/// The glide setters' `ABS` (0x11A01E46) at the one value where saturating and wrapping
/// absolute values differ, against `fixed::abs_sat`.
#[test]
fn glide_abs_matches_emulator_at_most_negative_difference() {
    let mut m = machine();
    assert_eq!(m.disasm(0x11A0_1E46).unwrap().0, "R0 = ABS R0");
    for v in [i32::MIN, i32::MIN + 1, -1, 0, i32::MAX] {
        m.set_reg(Reg::R(0), v as u32);
        m.set_pc(0x11A0_1E46);
        m.step().unwrap();
        assert_eq!(
            m.reg(Reg::R(0)) as i32,
            mc_dsp::fixed::abs_sat(v),
            "ABS {v:#x}"
        );
    }
}

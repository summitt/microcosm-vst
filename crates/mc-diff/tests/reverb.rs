//! The reverb (`mc_dsp::chain::reverb`) against the firmware (re/findings/chain-reverb.md): the
//! stage FUN_11a02c94 as the main process calls it (0x11A035CE), with its parts (the pitch
//! modulation FUN_11a08298, the band filter FUN_11a06d34, the diffusers FUN_11a06c08 and the long
//! all-passes FUN_11a060c2); the mode change FUN_11a02b68, the resize FUN_11a0253c, the fades
//! FUN_11a045c4 / FUN_11a047ea, the control tick's modulation rule (inline in FUN_080ded5c) and
//! the constructor FUN_11a03d6a.
//!
//! The effect signal the reverb takes is silent in the MOSAIC A fixture, so the process test
//! writes noise into it each time execution reaches the call, then replays the call in Rust from
//! the decoded before-state: the output, every decoded field, every delay line and every
//! unmodelled byte of the audio object and of the delay memory must match bit for bit. Space
//! (CC 12) and the reverb mode (CC 20) reach the reverb through the firmware's own paths (the
//! Space law, the control layer's fade-out / mode change / fade-in sequence and the gain block's
//! resize).

use bfin_emu::{audio, midi, Machine, Reg};
use mc_diff::decode::{
    decode_gains, decode_reverb, reverb_fields, reverb_line_fields, GAINS_LEN, REVERB_LINES_LEN,
    REVERB_OUT,
};
use mc_diff::{assert_words_eq, capture_section_with, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::gains::Gains;
use mc_dsp::chain::pitch_mod::PitchMod;
use mc_dsp::chain::reverb::{Reverb, MODES, XFADE_DONE, XFADE_STEP};
use mc_dsp::fixed::Fr32;
use mc_dsp::rom::f2i;

const AUDIO_OBJ: u32 = 0x0800_4780;
const APP: u32 = 0x0800_CDBC;
/// The main process's call of FUN_11a02c94 and its return address.
const CALL_AT: u32 = 0x11A0_35CE;
const RETURN_AT: u32 = 0x11A0_35D2;
const SET_MODE: u32 = 0x11A0_2B68;
const RESIZE: u32 = 0x11A0_253C;
const FADE_OUT: u32 = 0x11A0_45C4;
const FADE_IN: u32 = 0x11A0_47EA;
const CONSTRUCTOR: u32 = 0x11A0_3D6A;
/// The control tick's reverb-modulation rule: from the depth test to the code both outcomes
/// continue at.
const DEPTH_RULE_START: u32 = 0x080D_EE34;
const DEPTH_RULE_END: u32 = 0x080D_EE86;
/// Audio-object bytes captured (the whole object).
const OBJ_LEN: u32 = 0x1D00;
/// `*(obj+0x1118)`: the delay memory.
const LINES_PTR: u32 = AUDIO_OBJ + 0x1118;
/// The effect-buffer pointer (obj+0xFD4): the reverb's input.
const BUFFER_PTR: u32 = AUDIO_OBJ + 0xFD4;
/// The last all-pass's `g d` (globals written by FUN_11a060c2).
const BACK_GLOBAL: u32 = 0x1190_32B4;
/// The long all-passes' cross-fade step (global read by FUN_11a060c2).
const XFADE_GLOBAL: u32 = 0x11B0_087C;
/// The pitch modulation's mix step (global read by FUN_11a08298).
const MIX_STEP_GLOBAL: u32 = 0x1190_3314;
/// The mode table the constructor writes (40 bytes per mode).
const MODE_TABLE: u32 = 0x8C00_0054;
/// The control layer's reverb sequence state (app+0x33C: 1 idle, 2 changing mode).
const SEQUENCE_STATE: u32 = APP + 0x33C;
/// The applied Mod depth (app+0x4B24).
const DEPTH_APPLIED: u32 = APP + 0x4B24;
const CC_SPACE: u8 = 12;
const CC_REVERB_MODE: u8 = 20;
const BUF: u32 = 0x80;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const SETTER_BUDGET: u64 = 2_000_000;

fn word(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn words16(b: &[u8], off: usize) -> [Fr32; 16] {
    std::array::from_fn(|i| word(b, off + 4 * i))
}

/// Byte masks of what the decoder models: (audio object, delay memory).
fn masks() -> (Vec<bool>, Vec<bool>) {
    let mut obj = vec![false; OBJ_LEN as usize];
    for (a, b) in reverb_fields()
        .into_iter()
        .chain([(REVERB_OUT, REVERB_OUT + BUF as usize)])
    {
        obj[a..b].iter_mut().for_each(|x| *x = true);
    }
    let mut lines = vec![false; REVERB_LINES_LEN];
    for (a, b) in reverb_line_fields() {
        lines[a..b].iter_mut().for_each(|x| *x = true);
    }
    (obj, lines)
}

fn pitch_mod_bits(p: &PitchMod) -> Vec<u32> {
    vec![
        p.depth_fr as u32,
        p.read_pos as u32,
        p.rate_now as u32,
        p.depth_target as u32,
        p.rate as u32,
        p.phase_copy as u32,
        p.write as u32,
        p.frac as u32,
        p.offset as u32,
        p.offset_sign as u32,
        p.depth_now as u32,
        p.center as u32,
        p.mix as u32,
        p.prev_sine as u32,
        p.depth.to_bits(),
        p.rate_hz.to_bits(),
        p.sine as u32,
        p.phase as u32,
        p.rate_alt as u32,
        p.lfo_level.to_bits(),
        p.depth_x128.to_bits(),
        p.depth_x64.to_bits(),
        p.out_l as u32,
        p.out_r as u32,
    ]
}

/// Every field of the reverb but the delay lines, floats by their bit patterns.
fn scalars(r: &Reverb) -> String {
    let f = &r.fades;
    let mut s = format!(
        "tank {:?}\npitch_mod {:x?}\nfilters {:?}\nback {:x?}\nfades {:x?}\nflags {:?}\n",
        r.tank,
        pitch_mod_bits(&r.pitch_mod),
        r.filters
            .iter()
            .map(|b| (
                b.state,
                b.highpass_coef,
                b.lowpass_coef,
                b.bypass,
                b.lowpass.to_bits(),
                b.highpass.to_bits()
            ))
            .collect::<Vec<_>>(),
        r.allpass_back,
        [f.input, f.output, f.send, f.diffusion, f.tone].map(f32::to_bits),
        (r.mode_set, r.fading_out, r.fade_in_pending, r.faded_in),
    );
    for (i, d) in r.diffusers.iter().enumerate() {
        s += &format!(
            "diffuser {i}: write {} delay {} forward {:x?} back {:x?} gain {:#x}\n",
            d.write, d.delay, d.forward, d.back, d.gain
        );
    }
    for (i, a) in r.allpasses.iter().enumerate() {
        s += &format!(
            "allpass {i}: flag {} gain {:#x} step {} change {} delay {:?} next {:?} write {} \
             xfade {:#x}\n",
            a.flag, a.gain, a.resize_step, a.resize_change, a.delay, a.next_delay, a.write, a.xfade
        );
    }
    s
}

/// Panics unless the firmware's reverb `fw` (decoded) equals the port's, delay lines included.
#[track_caller]
fn assert_reverb_eq(what: &str, call: usize, fw: &Reverb, port: &Reverb) {
    for c in 0..2 {
        assert_words_eq(
            &format!("{what}: pitch-mod line {c}"),
            call,
            &fw.pitch_mod.delay[c],
            &port.pitch_mod.delay[c],
        );
        for (i, (e, a)) in fw.diffusers.iter().zip(&port.diffusers).enumerate() {
            assert_words_eq(
                &format!("{what}: diffuser {i} line {c}"),
                call,
                &e.line[c],
                &a.line[c],
            );
        }
        for (i, (e, a)) in fw.allpasses.iter().zip(&port.allpasses).enumerate() {
            assert_words_eq(
                &format!("{what}: all-pass {i} line {c}"),
                call,
                &e.line[c],
                &a.line[c],
            );
        }
    }
    let (e, a) = (scalars(fw), scalars(port));
    assert!(e == a, "{what}, call {call}:\nfirmware\n{e}\nport\n{a}");
}

/// Captures `blocks` calls of the reverb with noise written into its input (`extreme` adds
/// full-scale words), replays each in Rust and checks it; returns the number of calls checked.
/// What the checked calls covered.
#[derive(Default)]
struct Coverage {
    calls: usize,
    /// Calls with a non-zero output.
    live: usize,
    /// Calls during a long all-pass cross-fade.
    xfading: usize,
    /// Calls with the reverb's modulation on.
    modulated: usize,
    /// Long all-passes whose cross-fade ended inside a checked call (the switch to the new
    /// delays).
    fade_ends: usize,
}

fn check(
    m: &mut Machine,
    what: &str,
    blocks: usize,
    seed: &mut u64,
    extreme: bool,
    cov: &mut Coverage,
) {
    let (obj_mask, line_mask) = masks();
    let mut in_seed = *seed ^ 0x5A5A;
    let records = capture_section_with(
        m,
        CALL_AT,
        RETURN_AT,
        |m| {
            vec![
                (AUDIO_OBJ, OBJ_LEN),
                (m.read_u32(LINES_PTR), REVERB_LINES_LEN as u32),
                (m.read_u32(BUFFER_PTR), BUF),
                (BACK_GLOBAL, 8),
                (MIX_STEP_GLOBAL, 4),
                (XFADE_GLOBAL, 4),
            ]
        },
        blocks,
        || noise_block(seed),
        usize::MAX,
        |m| {
            let mut words: Vec<u8> = Vec::with_capacity(BUF as usize);
            for (k, pair) in noise_block(&mut in_seed).iter().enumerate() {
                for (c, &s) in pair.iter().enumerate() {
                    let s = match (extreme, (k + c) % 4) {
                        (true, 0) => i32::MIN,
                        (true, 1) => i32::MAX,
                        _ => s,
                    };
                    words.extend_from_slice(&s.to_le_bytes());
                }
            }
            let at = m.read_u32(BUFFER_PTR);
            m.try_write_bytes(at, &words)?;
            Ok(())
        },
    )
    .expect("capturing the reverb");
    assert_eq!(records.len(), blocks, "{what}: one call per block");
    for (i, r) in records.iter().enumerate() {
        let what = format!("{what}, block {i}");
        let lines_at = r.before[1].0;
        let buf_at = r.before[2].0;
        assert_eq!(
            word(region(&r.before, XFADE_GLOBAL, 4), 0),
            XFADE_STEP,
            "{what}: cross-fade step"
        );
        assert_eq!(
            word(region(&r.before, MIX_STEP_GLOBAL, 4), 0),
            0x53E2,
            "{what}: mix step"
        );
        let ob = region(&r.before, AUDIO_OBJ, OBJ_LEN as usize);
        let lb = region(&r.before, lines_at, REVERB_LINES_LEN);
        let mut rv = decode_reverb(ob, lb, region(&r.before, BACK_GLOBAL, 8));
        cov.calls += 1;
        cov.xfading += usize::from(rv.allpasses.iter().any(|a| a.xfade < XFADE_DONE));
        cov.modulated += usize::from(rv.pitch_mod.depth_now > 0);
        let input = read_i32s(region(&r.before, buf_at, BUF as usize));
        let (l, rr): ([Fr32; 16], [Fr32; 16]) = (
            std::array::from_fn(|k| input[k]),
            std::array::from_fn(|k| input[16 + k]),
        );
        let (out_l, out_r) = rv.process(
            &l,
            &rr,
            &words16(ob, 0x1C7C),
            word(ob, 0x1600),
            word(ob, 0x1608),
            &words16(ob, 0x1BFC),
        );
        cov.live += usize::from(out_l.iter().chain(&out_r).any(|&x| x != 0));
        let oa = region(&r.after, AUDIO_OBJ, OBJ_LEN as usize);
        let la = region(&r.after, lines_at, REVERB_LINES_LEN);
        assert_words_eq(
            &format!("{what}: out left"),
            i,
            &words16(oa, REVERB_OUT),
            &out_l,
        );
        assert_words_eq(
            &format!("{what}: out right"),
            i,
            &words16(oa, REVERB_OUT + 0x40),
            &out_r,
        );
        assert_eq!(
            region(&r.after, buf_at, BUF as usize),
            region(&r.before, buf_at, BUF as usize),
            "{what}: input unchanged"
        );
        let fw = decode_reverb(oa, la, region(&r.after, BACK_GLOBAL, 8));
        let pre = decode_reverb(ob, lb, region(&r.before, BACK_GLOBAL, 8));
        for (b, a) in pre.allpasses.iter().zip(&fw.allpasses) {
            if b.xfade < XFADE_DONE && XFADE_DONE <= a.xfade {
                assert_eq!(a.delay, b.next_delay, "{what}: switched to the new delays");
                cov.fade_ends += 1;
            }
        }
        assert_reverb_eq(&what, i, &fw, &rv);
        for (k, (&modelled, (a, b))) in obj_mask.iter().zip(oa.iter().zip(ob)).enumerate() {
            assert!(
                modelled || a == b,
                "{what}: unmodelled byte obj+{k:#x} changed"
            );
        }
        for (k, (&modelled, (a, b))) in line_mask.iter().zip(la.iter().zip(lb)).enumerate() {
            assert!(
                modelled || a == b,
                "{what}: unmodelled delay byte +{k:#x} changed"
            );
        }
    }
}

/// Runs noise blocks until `done(m)` holds (at most `cap`).
fn run_until(
    m: &mut Machine,
    what: &str,
    cap: usize,
    seed: &mut u64,
    done: impl Fn(&Machine) -> bool,
) {
    let mut n = 0;
    while !done(m) {
        assert!(n < cap, "{what}: not reached in {cap} blocks");
        audio::process_block(m, &noise_block(seed)).unwrap();
        n += 1;
    }
}

fn first_xfade(m: &Machine) -> Fr32 {
    m.read_u32(AUDIO_OBJ + 0x1780 + 0x118) as Fr32
}

/// Space (CC 12) at 64 and 127 and the reverb mode (CC 20) at 0, 40, 80, 127 (modes 0-3),
/// through MIDI. For each: the blocks right after the CC (fading out), the blocks after the mode
/// change and resize (the long all-passes cross-fading to the new room) and the blocks once the
/// fade-in has completed; then two blocks of full-scale input.
#[test]
fn reverb_matches_firmware_across_modes_and_space() {
    let mut m = mosaic_a();
    let mut seed = 0x2E7E_2B00_u64;
    let mut cov = Coverage::default();
    let mut mode_now = m.read_u32(AUDIO_OBJ + 0x22C) as usize;
    for space in [64u8, 127] {
        for cc in [0u8, 40, 80, 127] {
            let mode = f2i(4.0 * (cc as f32 / 127.0)).clamp(0, 3) as usize;
            let what = format!("Space CC {space}, mode CC {cc}");
            midi::cc(&mut m, CC_SPACE, space).unwrap();
            midi::cc(&mut m, CC_REVERB_MODE, cc).unwrap();
            check(
                &mut m,
                &format!("{what}, fading out"),
                2,
                &mut seed,
                false,
                &mut cov,
            );
            let resized = MODES[mode].size != MODES[mode_now].size;
            run_until(
                &mut m,
                &format!("{what}: mode change"),
                3000,
                &mut seed,
                |m| {
                    m.read_u32(AUDIO_OBJ + 0x22C) as usize == mode
                        && (!resized || first_xfade(m) < XFADE_DONE)
                },
            );
            if resized {
                assert!(
                    first_xfade(&m) < XFADE_STEP * 64,
                    "{what}: early in the fade"
                );
            }
            check(
                &mut m,
                &format!("{what}, mode changed"),
                3,
                &mut seed,
                false,
                &mut cov,
            );
            if resized {
                // The blocks spanning the end of the cross-fade (the switch to the new delays).
                run_until(
                    &mut m,
                    &format!("{what}: cross-fade end"),
                    300,
                    &mut seed,
                    |m| first_xfade(m) >= XFADE_DONE - 3 * 16 * XFADE_STEP,
                );
                check(
                    &mut m,
                    &format!("{what}, cross-fade ending"),
                    4,
                    &mut seed,
                    false,
                    &mut cov,
                );
                assert!(first_xfade(&m) >= XFADE_DONE, "{what}: cross-fade over");
            }
            run_until(&mut m, &format!("{what}: fade-in"), 3000, &mut seed, |m| {
                m.read_u8(AUDIO_OBJ + 0x230) == 1 && m.read_u32(SEQUENCE_STATE) == 1
            });
            check(
                &mut m,
                &format!("{what}, settled"),
                3,
                &mut seed,
                false,
                &mut cov,
            );
            mode_now = mode;
        }
    }
    check(&mut m, "full scale", 2, &mut seed, true, &mut cov);
    let Coverage {
        calls,
        live,
        xfading,
        modulated,
        fade_ends,
    } = cov;
    // Six of the eight mode changes resize (modes 2 and 3 share a size); four all-passes each.
    assert!(
        calls >= 64 && live >= 60 && xfading >= 30 && modulated >= 20 && fade_ends == 24,
        "{calls} calls: {live} with output, {xfading} cross-fading, {modulated} modulated, \
         {fade_ends} cross-fade ends"
    );
}

/// The constructor's mode table, against [`MODES`].
#[test]
fn mode_table_matches_firmware() {
    let m = mosaic_a();
    let t = read_i32s(&m.read_bytes(MODE_TABLE, 160));
    for (i, md) in MODES.iter().enumerate() {
        let w = &t[10 * i..10 * i + 10];
        let ours = [
            md.depth,
            md.rate,
            md.size,
            md.send_scale,
            md.diffusion,
            md.highpass_in,
            md.lowpass_in,
            md.highpass_out,
            md.lowpass_out,
        ]
        .map(|x| x.to_bits() as i32);
        assert_eq!(&w[..9], &ours, "mode {i}");
    }
}

/// A fixture machine with scratch RAM for the setters' stack.
fn setter_machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The reverb and the gains as the firmware holds them (delay memory not read: the setters do
/// not touch it).
fn state(m: &Machine) -> (Reverb, Gains) {
    let obj = m.read_bytes(AUDIO_OBJ, OBJ_LEN as usize);
    let lines = vec![0; REVERB_LINES_LEN];
    (
        decode_reverb(&obj, &lines, &m.read_bytes(BACK_GLOBAL, 8)),
        decode_gains(&obj[..GAINS_LEN]),
    )
}

/// The gains fields the reverb's setters write, floats by bit pattern.
fn gains_bits(g: &Gains) -> String {
    format!(
        "mode {} size {:#x} ready {} params {:x?} send {:#x}",
        g.reverb_mode,
        g.reverb_size.to_bits(),
        g.reverb_ready,
        g.reverb_params.map(|p| (p.value, p.target)),
        g.reverb_send.target
    )
}

/// Calls firmware setter `func(obj, args…)` and `rust` on the decoded copy; compares the reverb
/// (but its delay lines), the gains fields it writes, and every other audio-object byte.
fn check_setter(
    m: &mut Machine,
    what: &str,
    func: u32,
    args: &[u32],
    rust: impl Fn(&mut Reverb, &mut Gains),
) {
    let before = m.read_bytes(AUDIO_OBJ, OBJ_LEN as usize);
    let (mut r, mut g) = state(m);
    let mut call_args = vec![AUDIO_OBJ];
    call_args.extend_from_slice(args);
    m.call(func, &call_args, SETTER_BUDGET)
        .unwrap_or_else(|e| panic!("{what}: {e:#}"));
    rust(&mut r, &mut g);
    let (fr, fg) = state(m);
    let (e, a) = (scalars(&fr), scalars(&r));
    assert!(e == a, "{what}:\nfirmware\n{e}\nport\n{a}");
    assert_eq!(gains_bits(&fg), gains_bits(&g), "{what}: gains");
    let after = m.read_bytes(AUDIO_OBJ, OBJ_LEN as usize);
    let (mask, _) = masks();
    let gains_written = [
        (0x14, 0x1C),
        (0x9C, 0xA0),
        (0x228, 0x229),
        (0x22C, 0x230),
        (0x1600, 0x1610),
    ];
    for (k, (a, b)) in after.iter().zip(&before).enumerate() {
        let known = mask[k] || gains_written.iter().any(|&(s, e)| (s..e).contains(&k));
        assert!(
            known || a == b,
            "{what}: unmodelled byte obj+{k:#x} changed"
        );
    }
}

/// FUN_11a02b68 with every mode (as the floats the control layer passes, and fractions of them).
#[test]
fn set_mode_matches_firmware() {
    let mut m = setter_machine();
    for x in [0.0f32, 1.0, 2.0, 3.0, 0.5, 1.75, 2.99, 3.5, 2.0, 0.0] {
        let mode = f2i(x) as u8;
        check_setter(
            &mut m,
            &format!("set_mode({x})"),
            SET_MODE,
            &[x.to_bits()],
            |r, g| r.set_mode(mode, g),
        );
    }
}

/// FUN_11a0253c over the port protocol's sweep (sizes `x · 32767`) and the modes' sizes, from
/// varied current delays (written into the struct before each call).
#[test]
fn resize_matches_firmware() {
    let mut m = setter_machine();
    let mut seed = 0x512E_u64;
    let mut sizes: Vec<f32> = (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .map(|x| x * 32767.0)
        .collect();
    sizes.extend(MODES.map(|md| md.size));
    sizes.extend([0.0, 1.0, 1341.0, 40000.0, 1e9]);
    for (n, size) in sizes.into_iter().enumerate() {
        for i in 0..4u32 {
            let at = AUDIO_OBJ + 0x1780 + 0x11C * i;
            for (k, off) in [0xFC, 0x100].into_iter().enumerate() {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let d = if n % 7 == 3 && k == 1 {
                    0
                } else {
                    (seed >> 49) as u32
                };
                m.write_u32(at + off, d);
            }
        }
        check_setter(
            &mut m,
            &format!("resize({size})"),
            RESIZE,
            &[size.to_bits()],
            |r, _| r.resize(size),
        );
    }
}

/// The reverb parameter smoothers reach their targets (as they do between control ticks).
fn follow_targets(m: &mut Machine) {
    for off in [0x1600, 0x1608] {
        let t = m.read_u32(AUDIO_OBJ + off + 4);
        m.write_u32(AUDIO_OBJ + off, t);
    }
}

/// The fades: from the fixture's settled reverb, fade out to zero and back in, at the control
/// layer's steps, for every mode; then single steps from odd positions (negative, ±0, NaN,
/// infinite, above the top) and odd steps.
#[test]
fn fades_match_firmware() {
    let mut m = setter_machine();
    let mut steps = 0;
    for mode in [2u8, 0, 1, 3] {
        for (out_step, in_step) in [(0.01f32, 0.1f32), (0.05, 0.01), (0.03, 0.05)] {
            m.write_u32(AUDIO_OBJ + 0x22C, mode as u32);
            m.write_bytes(AUDIO_OBJ + 0x229, &[1]);
            for k in 0..400 {
                if k > 0 {
                    follow_targets(&mut m);
                }
                check_setter(
                    &mut m,
                    &format!("mode {mode}: fade_out({out_step}) #{k}"),
                    FADE_OUT,
                    &[out_step.to_bits()],
                    |r, g| r.fade_out(out_step, g),
                );
                steps += 1;
                if m.read_u8(AUDIO_OBJ + 0x229) == 0 {
                    break;
                }
            }
            assert_eq!(m.read_u8(AUDIO_OBJ + 0x229), 0, "mode {mode}: faded out");
            for k in 0..400 {
                follow_targets(&mut m);
                check_setter(
                    &mut m,
                    &format!("mode {mode}: fade_in({in_step}) #{k}"),
                    FADE_IN,
                    &[in_step.to_bits()],
                    |r, g| r.fade_in(in_step, g),
                );
                steps += 1;
                if m.read_u8(AUDIO_OBJ + 0x230) == 1 {
                    break;
                }
            }
            assert_eq!(
                m.read_u8(AUDIO_OBJ + 0x230),
                1,
                "mode {mode}: faded in: {}",
                scalars(&state(&m).0)
            );
            m.write_bytes(AUDIO_OBJ + 0x230, &[0]);
        }
    }
    let odd = [
        -0.0f32,
        0.0,
        -0.5,
        0.25,
        0.7,
        1.5,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -f32::NAN,
        1e-30,
    ];
    for (i, &x) in odd.iter().enumerate() {
        for (j, step) in [0.01f32, 0.0, -0.01, 2.0, f32::NAN].into_iter().enumerate() {
            for (func, name) in [(FADE_OUT, "fade_out"), (FADE_IN, "fade_in")] {
                for (k, off) in [0x3C, 0x40, 0x44, 0x48, 0x4C].into_iter().enumerate() {
                    let v = odd[(i + k * (j + 1)) % odd.len()];
                    m.write_u32(AUDIO_OBJ + off, if k == i % 5 { x } else { v }.to_bits());
                }
                m.write_u32(
                    AUDIO_OBJ + 0x1600,
                    [0, 0x4000_0000, -1i32 as u32, 0x8000_0000][i % 4],
                );
                m.write_u32(
                    AUDIO_OBJ + 0x1608,
                    [i32::MAX as u32, 3, 0x8000_0000, 0][j % 4],
                );
                check_setter(
                    &mut m,
                    &format!("{name}({step}) at {x}"),
                    func,
                    &[step.to_bits()],
                    |r, g| {
                        if func == FADE_OUT {
                            r.fade_out(step, g)
                        } else {
                            r.fade_in(step, g)
                        }
                    },
                );
                steps += 1;
            }
        }
    }
    assert!(steps > 300, "{steps} steps");
}

/// The control tick's modulation rule, run in place over reverb depths × applied Mod depths ×
/// modes.
#[test]
fn mod_depth_rule_matches_firmware() {
    let mut m = setter_machine();
    let frame = SCRATCH + 0x8000;
    m.write_u32(frame + 0x10, AUDIO_OBJ);
    let values = [
        0.0f32,
        -0.0,
        0.5,
        0.02,
        0.65,
        1.0,
        -0.5,
        f32::INFINITY,
        f32::NAN,
        -f32::NAN,
        1e-40,
    ];
    let mut changed = 0;
    for mode in 0..4u8 {
        m.write_u32(AUDIO_OBJ + 0x22C, mode as u32);
        for &depth in &values {
            for &applied in &values {
                // Put the depth into the firmware's struct through the setter.
                m.call(
                    0x11A0_7B4A,
                    &[AUDIO_OBJ + 0x42C, 0, depth.to_bits()],
                    SETTER_BUDGET,
                )
                .unwrap();
                m.write_u32(DEPTH_APPLIED, applied.to_bits());
                let (mut r, _) = state(&m);
                let before = scalars(&r);
                r.follow_mod_depth(applied, mode);
                m.set_reg(Reg::P(5), APP);
                m.set_reg(Reg::FP, frame);
                m.set_reg(Reg::SP, frame - 0x100);
                m.set_pc(DEPTH_RULE_START);
                m.run_until(DEPTH_RULE_END, SETTER_BUDGET).unwrap();
                let (fr, _) = state(&m);
                let what = format!("mode {mode}, depth {depth:?}, applied {applied:?}");
                let (e, a) = (scalars(&fr), scalars(&r));
                assert!(e == a, "{what}:\nfirmware\n{e}\nport\n{a}");
                changed += usize::from(a != before);
            }
        }
    }
    assert!(changed > 50, "{changed} changes");
}

/// The constructor (on a zeroed audio object) leaves `Reverb::new()`.
#[test]
fn new_matches_constructor() {
    let mut m = setter_machine();
    m.write_bytes(AUDIO_OBJ, &vec![0; OBJ_LEN as usize]);
    m.write_bytes(BACK_GLOBAL, &[0; 8]);
    m.call(CONSTRUCTOR, &[AUDIO_OBJ], 50_000_000)
        .expect("running the constructor");
    let (fr, _) = state(&m);
    let (e, a) = (scalars(&fr), scalars(&Reverb::new()));
    assert!(e == a, "constructor:\nfirmware\n{e}\nport\n{a}");
}

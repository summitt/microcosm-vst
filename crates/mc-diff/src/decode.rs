//! Decoders from captured firmware memory (`CallRecord::before` / `after` regions) to the mc-dsp
//! structs of each port: one `pub fn decode_<type>(bytes: &[u8]) -> <Type>` per ported state
//! struct, added by the port that introduces the struct and reused by later tasks.

use mc_dsp::chain::band_filter::BandFilter;
use mc_dsp::chain::envelope::{Detector, EnvelopeFollower};
use mc_dsp::chain::gains::{Gains, Ramp, Smoother, STEP_FAST, STEP_SLOW};
use mc_dsp::chain::input::{FirState, InputStage, FIR_LEN};
use mc_dsp::chain::lowpass::{CutoffGlide, ResonantFilter};
use mc_dsp::chain::pitch_mod::{DepthControl, PitchMod, DELAY_LEN};
use mc_dsp::chain::reverb::{
    Allpass, Diffuser, Fades, Reverb, ALLPASS_LEN, DIFFUSER_DELAYS, DIFFUSER_LEN,
};
use mc_dsp::control::tick::{
    Clock, ControlClock, Governor, LooperFlags, LooperSpeedGlide, ReverbSequence,
};
use mc_dsp::presets::control::{
    Envelope, FloatDetector, Lfo, LooperLevel, PresetControl, StepCounter,
};
use mc_dsp::presets::layer::ProgramLayer;
use mc_dsp::presets::mosaic::MosaicState;
use mc_dsp::presets::PresetId;
use mc_dsp::voice::delay::LINE_LEN;
use mc_dsp::voice::engine::{LAUNCHERS, SCRATCH_LEN, TEMPO_DIVISIONS, VOICES};
use mc_dsp::voice::voice::RECORD_LEN;
use mc_dsp::voice::{GrainEngine, Launcher, OnsetHistory, Rng, Voice};

/// Address of the first `fir_fr32` state of the input stage (the second codec word's channel);
/// the first word's state follows at +0xA0. Each is `{h, d, p, k, l}` (5 words) followed by its
/// 35-word delay line, so `d = state + 0x14`.
const INPUT_FIR_STATES: u32 = 0x1190_2DC8;
const INPUT_FIR_STATE_LEN: usize = 0xA0;
/// The input FIR's taps, shared by both states.
const INPUT_FIR_TAPS: u32 = 0x1190_2F08;

/// The input stage (re/findings/chain-input.md) from `fir_states`, the 0x140 bytes at 0x11902DC8
/// (both `fir_fr32` states), and `audio_obj`, the audio object's bytes from 0x08004780 (at least
/// up to obj+0xD4: the input mode at +0x50 and the clamp at +0xD0). Panics if a state does not
/// have the layout the constructor FUN_11a03d6a gives it (taps 0x11902F08, its own delay line,
/// 35 taps, `p` inside the line).
pub fn decode_input_stage(fir_states: &[u8], audio_obj: &[u8]) -> InputStage {
    let word = |b: &[u8], off: usize| i32::from_le_bytes(b[off..off + 4].try_into().unwrap());
    let fir = |i: usize| {
        let at = INPUT_FIR_STATES + (i * INPUT_FIR_STATE_LEN) as u32;
        let s = &fir_states[i * INPUT_FIR_STATE_LEN..(i + 1) * INPUT_FIR_STATE_LEN];
        let (h, d, p, k) = (
            word(s, 0) as u32,
            word(s, 4) as u32,
            word(s, 8) as u32,
            word(s, 12),
        );
        assert_eq!(h, INPUT_FIR_TAPS, "input FIR {i}: taps pointer");
        assert_eq!(d, at + 0x14, "input FIR {i}: delay-line pointer");
        assert_eq!(k, FIR_LEN as i32, "input FIR {i}: tap count");
        let pos = p.wrapping_sub(d) / 4;
        assert!(
            p >= d && (p - d) % 4 == 0 && (pos as usize) < FIR_LEN,
            "input FIR {i}: position pointer {p:#010x} outside the delay line"
        );
        let mut delay = [0; FIR_LEN];
        for (j, v) in delay.iter_mut().enumerate() {
            *v = word(s, 0x14 + 4 * j);
        }
        FirState {
            delay,
            pos: pos as usize,
        }
    };
    InputStage {
        mode: word(audio_obj, 0x50),
        clamp: word(audio_obj, 0xD0),
        fir_l: fir(0),
        fir_r: fir(1),
    }
}

fn word(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn float(b: &[u8], off: usize) -> f32 {
    f32::from_bits(word(b, off) as u32)
}

fn words16(b: &[u8], off: usize) -> [i32; 16] {
    std::array::from_fn(|i| word(b, off + 4 * i))
}

/// Size of the band filter struct (re/findings/chain-filters.md §1).
pub const BAND_FILTER_LEN: usize = 0x3C;

/// A band filter (FUN_11A06D34's state, re/findings/chain-filters.md §1) from its 0x3C bytes.
pub fn decode_band_filter(bytes: &[u8]) -> BandFilter {
    BandFilter {
        state: std::array::from_fn(|i| word(bytes, 4 * i)),
        highpass_coef: word(bytes, 0x20),
        lowpass_coef: word(bytes, 0x24),
        bypass: bytes[0x28] != 0,
        lowpass: float(bytes, 0x34),
        highpass: float(bytes, 0x38),
    }
}

/// Size of the detector struct (re/findings/chain-filters.md §3).
pub const DETECTOR_LEN: usize = 0x30;

/// A detector (the type of the envelope stages and of 0x0800D078, re/findings/chain-filters.md
/// §3) from its 0x30 bytes. The fields only the float detector routines use (+0x00, +0x14,
/// +0x2C) are not decoded.
pub fn decode_detector(bytes: &[u8]) -> Detector {
    Detector {
        attack_gain: float(bytes, 0x04),
        release_gain: float(bytes, 0x08),
        attack: float(bytes, 0x0C),
        release: float(bytes, 0x10),
        state: word(bytes, 0x18),
        attack_coef: word(bytes, 0x1C),
        release_coef: word(bytes, 0x20),
        out: word(bytes, 0x24),
        rising: bytes[0x28] != 0,
    }
}

/// The main process's envelope stage (re/findings/chain-filters.md §3) from `audio_obj`, the
/// audio object's bytes from 0x08004780 up to at least obj+0xB8C: the detectors at +0x6F8 and
/// +0x728, the level at +0x758, the first stage's copy at +0x75C and the buffers at +0xACC
/// (|L|), +0xB0C (|R|) and +0xB4C (envelope).
pub fn decode_envelope_follower(audio_obj: &[u8]) -> EnvelopeFollower {
    EnvelopeFollower {
        stage1: decode_detector(&audio_obj[0x6F8..0x6F8 + DETECTOR_LEN]),
        stage2: decode_detector(&audio_obj[0x728..0x728 + DETECTOR_LEN]),
        abs_l: words16(audio_obj, 0xACC),
        abs_r: words16(audio_obj, 0xB0C),
        envelope: words16(audio_obj, 0xB4C),
        level: word(audio_obj, 0x758),
        stage1_out: word(audio_obj, 0x75C),
    }
}

/// Audio-object bytes [`decode_gains`] needs: up to the end of the Space target obj+0x1CC0.
pub const GAINS_LEN: usize = 0x1CC4;

/// The gain stages (re/findings/chain-gains.md §2) from `audio_obj`, the audio object's bytes
/// from 0x08004780, at least [`GAINS_LEN`] of them. Ramps with a fixed step in FUN_11A027F0 get
/// that step. Panics if a flag byte is not 0 or 1 or the reverb mode is above 3.
pub fn decode_gains(audio_obj: &[u8]) -> Gains {
    let b = audio_obj;
    let flag = |off: usize| match b[off] {
        0 => false,
        1 => true,
        v => panic!("gains: byte obj+{off:#x} is {v}, not a flag"),
    };
    let ramp = |value: usize, target: usize, step: usize| Ramp {
        value: word(b, value),
        target: word(b, target),
        step: word(b, step),
    };
    let fixed = |value: usize, target: usize, step: i32| Ramp {
        value: word(b, value),
        target: word(b, target),
        step,
    };
    let smoother = |value: usize| Smoother {
        value: word(b, value),
        target: word(b, value + 4),
    };
    let reverb_mode = word(b, 0x22C);
    assert!(
        (0..=3).contains(&reverb_mode),
        "gains: reverb mode obj+0x22c is {reverb_mode}"
    );
    Gains {
        wet_scale: float(b, 0x00),
        dry_scale: float(b, 0x04),
        mix: float(b, 0x10),
        wet: ramp(0x18C, 0x190, 0x194),
        dry: ramp(0x1D8, 0x21C, 0x220),
        space: float(b, 0x118C),
        space_reverb: fixed(0x1BF4, 0x1CBC, STEP_SLOW),
        space_dry: fixed(0x1BF8, 0x1CC0, STEP_SLOW),
        reverb_send: fixed(0x14, 0x18, STEP_SLOW),
        reverb_ready: flag(0x228),
        reverb_mode: reverb_mode as u8,
        reverb_size: float(b, 0x9C),
        reverb_size_applied: float(b, 0x98),
        reverb_params: [smoother(0x1600), smoother(0x1608)],
        effect_send: fixed(0xC4, 0xC8, STEP_SLOW),
        fx_out: ramp(0x124, 0x128, 0x12C),
        engine_out: ramp(0x170, 0x174, 0x178),
        engine_in: ramp(0x17C, 0x180, 0x184),
        loop_level: fixed(0x1144, 0x1148, STEP_FAST),
        engaged: flag(0x10F5),
        engaged_out: flag(0x10F4),
        relay_pending: flag(0x10ED),
        bypass_mode: word(b, 0x1100),
        relay_fade_state: word(b, 0x10F8),
        relay_fade: word(b, 0x10FC),
        mute_request: flag(0x90),
        muted: flag(0x91),
        mute: word(b, 0x94),
    }
}

/// Size of the resonant filter struct (re/findings/chain-lowpass.md §4).
pub const RESONANT_FILTER_LEN: usize = 0xEC;

/// Byte ranges of the resonant filter struct that [`decode_resonant_filter`] reads; the rest
/// (the clock at +0x00 and the fields only the per-sample process variants use) is not modelled.
pub const RESONANT_FILTER_FIELDS: [(usize, usize); 15] = [
    (0x28, 0x30), // step, step_now
    (0x34, 0x49), // q, q_copy, fb_lo, fb_hi, fb (low word + byte)
    (0x50, 0x54), // mode
    (0x54, 0x55), // mode_flag
    (0x58, 0x68), // left
    (0x70, 0x80), // right
    (0x94, 0x9C), // feedback_l, feedback_r
    (0x9D, 0x9E), // bypass
    (0xA0, 0xA4), // resonance
    (0xA4, 0xAC), // last_l, last_r
    (0xB4, 0xB8), // coef
    (0xB8, 0xBC), // coef_set
    (0xBC, 0xC0), // coef_target
    (0xCC, 0xD0), // coef_level
    (0xD4, 0xD8), // cutoff
];

/// A resonant filter (the global filter at audio obj+0x1190 or a voice's at +0x4EC,
/// re/findings/chain-lowpass.md §4) from its 0xEC bytes.
pub fn decode_resonant_filter(bytes: &[u8]) -> ResonantFilter {
    let fb_hi = i64::from(bytes[0x48] as i8);
    ResonantFilter {
        step: word(bytes, 0x28),
        step_now: word(bytes, 0x2C),
        q: word(bytes, 0x34),
        q_copy: word(bytes, 0x38),
        fb_lo: word(bytes, 0x3C),
        fb_hi: word(bytes, 0x40),
        fb: (fb_hi << 32) | i64::from(word(bytes, 0x44) as u32),
        mode: word(bytes, 0x50) as u32,
        mode_flag: bytes[0x54],
        left: std::array::from_fn(|i| word(bytes, 0x58 + 4 * i)),
        right: std::array::from_fn(|i| word(bytes, 0x70 + 4 * i)),
        feedback_l: word(bytes, 0x94),
        feedback_r: word(bytes, 0x98),
        bypass: bytes[0x9D] != 0,
        resonance: float(bytes, 0xA0),
        last_l: word(bytes, 0xA4),
        last_r: word(bytes, 0xA8),
        coef: word(bytes, 0xB4),
        coef_set: word(bytes, 0xB8),
        coef_target: word(bytes, 0xBC),
        coef_level: float(bytes, 0xCC),
        cutoff: float(bytes, 0xD4),
    }
}

/// Size of the pitch-modulation struct (audio obj+0x238 and +0x42C).
pub const PITCH_MOD_LEN: usize = 0x1F4;
/// Size of a pitch modulation's delay line: 512 left words, then 512 right words (at
/// `*(audio obj+0x1118) + 0x140000` for the global instance, `+ 0x141000` for the reverb's).
pub const PITCH_MOD_DELAY_LEN: usize = 8 * DELAY_LEN;

/// Byte ranges of the pitch-modulation struct that [`decode_pitch_mod`] reads; the rest (the
/// vtable at +0x00 and the fields only the variant FUN_11A07E40 uses) is not modelled.
pub const PITCH_MOD_FIELDS: [(usize, usize); 16] = [
    (0x04, 0x08),   // depth_fr
    (0x1C, 0x20),   // read_pos
    (0x2C, 0x30),   // rate_now
    (0x34, 0x3C),   // depth_target, rate
    (0x40, 0x4C),   // phase_copy, write, frac
    (0x50, 0x5C),   // offset, offset_sign, depth_now
    (0x60, 0x68),   // center, mix
    (0x6C, 0x70),   // prev_sine
    (0x70, 0x78),   // depth, rate_hz
    (0x98, 0x9C),   // sine
    (0xAC, 0xB0),   // phase
    (0xBC, 0xC0),   // rate_alt
    (0xC4, 0xC8),   // lfo_level
    (0xD0, 0xD4),   // depth_x128
    (0xD8, 0xDC),   // depth_x64
    (0x1EC, 0x1F4), // out_l, out_r
];

/// A pitch modulation (re/findings/chain-pitch-mod.md §4) from its 0x1F4 struct bytes and its
/// 0x1000-byte delay line.
pub fn decode_pitch_mod(bytes: &[u8], delay: &[u8]) -> PitchMod {
    let mut p = PitchMod::new();
    p.depth_fr = word(bytes, 0x04);
    p.read_pos = word(bytes, 0x1C);
    p.rate_now = word(bytes, 0x2C);
    p.depth_target = word(bytes, 0x34);
    p.rate = word(bytes, 0x38);
    p.phase_copy = word(bytes, 0x40);
    p.write = word(bytes, 0x44);
    p.frac = word(bytes, 0x48);
    p.offset = word(bytes, 0x50);
    p.offset_sign = word(bytes, 0x54);
    p.depth_now = word(bytes, 0x58);
    p.center = word(bytes, 0x60);
    p.mix = word(bytes, 0x64);
    p.prev_sine = word(bytes, 0x6C);
    p.depth = float(bytes, 0x70);
    p.rate_hz = float(bytes, 0x74);
    p.sine = word(bytes, 0x98);
    p.phase = word(bytes, 0xAC);
    p.rate_alt = word(bytes, 0xBC);
    p.lfo_level = float(bytes, 0xC4);
    p.depth_x128 = float(bytes, 0xD0);
    p.depth_x64 = float(bytes, 0xD8);
    p.out_l = word(bytes, 0x1EC);
    p.out_r = word(bytes, 0x1F0);
    for (c, line) in p.delay.iter_mut().enumerate() {
        for (i, w) in line.iter_mut().enumerate() {
            *w = word(delay, 4 * (c * DELAY_LEN + i));
        }
    }
    p
}

/// Audio-object bytes [`decode_reverb`] needs: up to the end of the last long all-pass
/// (obj+0x1AD4 + 0x11C).
pub const REVERB_OBJ_LEN: usize = 0x1BF0;
/// Bytes of the reverb's delay memory from `*(audio obj+0x1118)`: the long all-passes' rings
/// (0x40000 per instance: left, then right at +0x20000, 0x8000 words each), the global pitch
/// modulation's line (+0x140000, not the reverb's), the reverb's pitch modulation (+0x141000)
/// and the diffusers' lines (+0x142000 + 0x1000·i: left, then right at +0x800).
pub const REVERB_LINES_LEN: usize = 0x14_5000;
/// Offsets in the delay memory.
pub const REVERB_PITCH_MOD_LINE: usize = 0x14_1000;
const ALLPASS_LINE_STRIDE: usize = 0x4_0000;
const ALLPASS_RIGHT: usize = 0x2_0000;
const DIFFUSER_LINE: usize = 0x14_2000;
/// Audio-object offsets of the reverb's parts.
pub const REVERB_PITCH_MOD: usize = 0x42C;
pub const REVERB_DIFFUSERS: usize = 0x620;
pub const REVERB_DIFFUSER_LEN: usize = 0x48;
pub const REVERB_FILTERS: [usize; 2] = [0x154C, 0x1588];
pub const REVERB_ALLPASSES: usize = 0x1780;
pub const REVERB_ALLPASS_LEN: usize = 0x11C;
pub const REVERB_TANK: usize = 0xD4C;
/// The reverb's output buffer (obj+0xBCC, left then right; written by every block, not state).
pub const REVERB_OUT: usize = 0xBCC;

/// Audio-object byte ranges [`decode_reverb`] reads (the rest of the reverb's structs is not
/// modelled).
pub fn reverb_fields() -> Vec<(usize, usize)> {
    let mut f = vec![
        (0x3C, 0x50),                      // fades
        (0xAC, 0xAD),                      // mode_set
        (0x229, 0x22B),                    // fading_out, fade_in_pending
        (0x230, 0x231),                    // faded_in
        (REVERB_TANK, REVERB_TANK + 0x80), // tank
    ];
    f.extend(
        PITCH_MOD_FIELDS
            .iter()
            .map(|&(a, b)| (REVERB_PITCH_MOD + a, REVERB_PITCH_MOD + b)),
    );
    for i in 0..3 {
        let d = REVERB_DIFFUSERS + i * REVERB_DIFFUSER_LEN;
        f.extend([(d, d + 4), (d + 8, d + 0x1C), (d + 0x44, d + 0x48)]);
    }
    for o in REVERB_FILTERS {
        f.extend([(o, o + 0x29), (o + 0x34, o + 0x3C)]);
    }
    for i in 0..4 {
        let a = REVERB_ALLPASSES + i * REVERB_ALLPASS_LEN;
        f.extend([
            (a + 0x90, a + 0x91),
            (a + 0xB0, a + 0xB4),
            (a + 0xD4, a + 0xD8),
            (a + 0xEC, a + 0xF0),
            (a + 0xFC, a + 0x104),
            (a + 0x108, a + 0x110),
            (a + 0x114, a + 0x11C),
        ]);
    }
    f
}

/// The reverb (re/findings/chain-reverb.md §3) from `audio_obj`, the audio object's bytes from
/// 0x08004780 (at least [`REVERB_OBJ_LEN`]), `lines`, the [`REVERB_LINES_LEN`] bytes of delay
/// memory from `*(obj+0x1118)`, and `allpass_back`, the 8 bytes at 0x119032B4. Panics if a flag
/// byte is not 0 or 1 or a diffuser's delay is not the constructor's.
pub fn decode_reverb(audio_obj: &[u8], lines: &[u8], allpass_back: &[u8]) -> Reverb {
    let b = audio_obj;
    let flag = |off: usize| match b[off] {
        0 => false,
        1 => true,
        v => panic!("reverb: byte obj+{off:#x} is {v}, not a flag"),
    };
    let ring =
        |at: usize, n: usize| -> Vec<i32> { (0..n).map(|i| word(lines, at + 4 * i)).collect() };
    let p = REVERB_PITCH_MOD;
    let pitch_mod = decode_pitch_mod(
        &b[p..p + PITCH_MOD_LEN],
        &lines[REVERB_PITCH_MOD_LINE..REVERB_PITCH_MOD_LINE + PITCH_MOD_DELAY_LEN],
    );
    let diffusers = std::array::from_fn(|i| {
        let o = REVERB_DIFFUSERS + i * REVERB_DIFFUSER_LEN;
        let mut d = Diffuser::new(word(b, o + 8));
        assert_eq!(d.delay, DIFFUSER_DELAYS[i], "reverb: diffuser {i} delay");
        d.write = word(b, o);
        d.forward = [word(b, o + 0xC), word(b, o + 0x10)];
        d.back = [word(b, o + 0x14), word(b, o + 0x18)];
        d.gain = word(b, o + 0x44);
        let at = DIFFUSER_LINE + i * 0x1000;
        for (c, line) in d.line.iter_mut().enumerate() {
            line.copy_from_slice(&ring(at + c * 4 * DIFFUSER_LEN, DIFFUSER_LEN));
        }
        d
    });
    let allpasses = std::array::from_fn(|i| {
        let o = REVERB_ALLPASSES + i * REVERB_ALLPASS_LEN;
        let mut a = Allpass::new();
        a.flag = b[o + 0x90];
        a.gain = word(b, o + 0xB0);
        a.resize_step = word(b, o + 0xD4);
        a.resize_change = word(b, o + 0xEC);
        a.delay = [word(b, o + 0xFC), word(b, o + 0x100)];
        a.next_delay = [word(b, o + 0x108), word(b, o + 0x10C)];
        a.write = word(b, o + 0x114);
        a.xfade = word(b, o + 0x118);
        let at = i * ALLPASS_LINE_STRIDE;
        for (c, line) in a.line.iter_mut().enumerate() {
            line.copy_from_slice(&ring(at + c * ALLPASS_RIGHT, ALLPASS_LEN));
        }
        a
    });
    Reverb {
        tank: [words16(b, REVERB_TANK), words16(b, REVERB_TANK + 0x40)],
        pitch_mod,
        filters: REVERB_FILTERS.map(|o| decode_band_filter(&b[o..o + BAND_FILTER_LEN])),
        diffusers,
        allpasses,
        allpass_back: [word(allpass_back, 0), word(allpass_back, 4)],
        fades: Fades {
            input: float(b, 0x3C),
            output: float(b, 0x40),
            send: float(b, 0x44),
            diffusion: float(b, 0x48),
            tone: float(b, 0x4C),
        },
        mode_set: flag(0xAC),
        fading_out: flag(0x229),
        fade_in_pending: flag(0x22A),
        faded_in: flag(0x230),
    }
}

/// Byte ranges of the delay memory (offsets from `*(obj+0x1118)`) that [`decode_reverb`]
/// reads.
pub fn reverb_line_fields() -> Vec<(usize, usize)> {
    let mut f = Vec::new();
    for i in 0..4 {
        let at = i * ALLPASS_LINE_STRIDE;
        f.push((at, at + 4 * ALLPASS_LEN));
        f.push((at + ALLPASS_RIGHT, at + ALLPASS_RIGHT + 4 * ALLPASS_LEN));
    }
    f.push((
        REVERB_PITCH_MOD_LINE,
        REVERB_PITCH_MOD_LINE + PITCH_MOD_DELAY_LEN,
    ));
    f.push((DIFFUSER_LINE, DIFFUSER_LINE + 3 * 0x1000));
    f
}

/// Size of a grain voice (re/findings/voice-trigger.md §3).
pub const VOICE_LEN: usize = 0x748;

/// One modelled voice field: `w` a 32-bit word, `f` a float, `b` a byte, `a` a 9.31
/// accumulator (word plus sign-extended byte at +4), `w16` 16 consecutive words, `a16` 16
/// accumulators 8 bytes apart (bytes +5..+7 of each are not part of it). The voice's filter
/// (+0x4EC, [`VOICE_FILTER`]) is decoded with [`decode_resonant_filter`] and covered by
/// [`voice_byte_modelled`] and [`voice_field_bits`] too.
macro_rules! voice_layout {
    ($($off:literal $kind:ident $name:ident),* $(,)?) => {
        /// A grain voice (re/findings/voice-trigger.md §3, re/findings/voice-render.md §3) from
        /// its 0x748 bytes. Bytes outside the modelled fields ([`voice_byte_modelled`]) are not
        /// modelled.
        pub fn decode_voice(bytes: &[u8]) -> Voice {
            let mut v = Voice::new(0);
            $( v.$name = voice_layout!(@get $kind bytes $off); )*
            v.filter = decode_resonant_filter(&bytes[VOICE_FILTER..VOICE_FILTER + RESONANT_FILTER_LEN]);
            v
        }

        /// `(name, start, end)` of every voice field [`decode_voice`] reads, except the filter's
        /// (see [`voice_byte_modelled`]).
        pub const VOICE_FIELDS: &[(&str, usize, usize)] = &[
            $( (stringify!($name), $off, $off + voice_layout!(@size $kind)) ),*
        ];

        /// Every modelled voice field as `(name, raw bits)` (floats by their bit patterns; one
        /// entry per array element, `name[i]`; the filter's fields as `filter.name`), for
        /// comparisons that name the field that differs.
        pub fn voice_field_bits(v: &Voice) -> Vec<(String, u64)> {
            let mut out = Vec::new();
            $( voice_layout!(@bits $kind out stringify!($name), v.$name); )*
            for (name, bits) in resonant_filter_bits(&v.filter) {
                out.push((format!("filter.{name}"), bits));
            }
            out
        }
    };
    (@get w $b:ident $off:literal) => { word($b, $off) as _ };
    (@get f $b:ident $off:literal) => { float($b, $off) };
    (@get b $b:ident $off:literal) => { $b[$off] };
    (@get a $b:ident $off:literal) => { accum($b, $off) };
    (@get w16 $b:ident $off:literal) => { words16($b, $off) };
    (@get a16 $b:ident $off:literal) => { std::array::from_fn(|i| accum($b, $off + 8 * i)) };
    (@size w) => { 4 };
    (@size f) => { 4 };
    (@size b) => { 1 };
    (@size a) => { 5 };
    (@size w16) => { 64 };
    (@size a16) => { 128 };
    (@bits w $out:ident $n:expr, $v:expr) => { $out.push(($n.to_string(), $v as u32 as u64)) };
    (@bits f $out:ident $n:expr, $v:expr) => { $out.push(($n.to_string(), $v.to_bits() as u64)) };
    (@bits b $out:ident $n:expr, $v:expr) => { $out.push(($n.to_string(), $v as u64)) };
    (@bits a $out:ident $n:expr, $v:expr) => { $out.push(($n.to_string(), $v as u64)) };
    (@bits w16 $out:ident $n:expr, $v:expr) => {
        for (i, x) in $v.iter().enumerate() {
            $out.push((format!("{}[{i}]", $n), *x as u32 as u64));
        }
    };
    (@bits a16 $out:ident $n:expr, $v:expr) => {
        for (i, x) in $v.iter().enumerate() {
            $out.push((format!("{}[{i}]", $n), *x as u64));
        }
    };
}

fn accum(b: &[u8], off: usize) -> i64 {
    (word(b, off) as u32 as i64) | ((b[off + 4] as i8 as i64) << 32)
}

/// Offset of a voice's resonant filter (re/findings/voice-render.md §6).
pub const VOICE_FILTER: usize = 0x4EC;

/// Whether byte `off` of a voice belongs to a field [`decode_voice`] models (the named fields,
/// the 16-entry blocks, and the modelled fields of the filter at [`VOICE_FILTER`]; an `a16`
/// block's spare bytes +5..+7 of each entry are not modelled).
pub fn voice_byte_modelled(off: usize) -> bool {
    let named = VOICE_FIELDS.iter().any(|&(name, a, b)| {
        (a..b).contains(&off) && (!VOICE_ACCUM_BLOCKS.contains(&name) || (off - a) % 8 < 5)
    });
    let filter = off.checked_sub(VOICE_FILTER).is_some_and(|f| {
        RESONANT_FILTER_FIELDS
            .iter()
            .any(|&(a, b)| (a..b).contains(&f))
    });
    named || filter
}

/// The voice's `a16` fields (see [`voice_byte_modelled`]).
const VOICE_ACCUM_BLOCKS: [&str; 1] = ["rate_block"];

/// A resonant filter's modelled fields as `(name, raw bits)`.
pub fn resonant_filter_bits(f: &ResonantFilter) -> Vec<(&'static str, u64)> {
    let w = |x: i32| x as u32 as u64;
    let mut out = vec![
        ("step", w(f.step)),
        ("step_now", w(f.step_now)),
        ("q", w(f.q)),
        ("q_copy", w(f.q_copy)),
        ("fb_lo", w(f.fb_lo)),
        ("fb_hi", w(f.fb_hi)),
        ("fb", f.fb as u64),
        ("mode", f.mode as u64),
        ("mode_flag", f.mode_flag as u64),
    ];
    const POLES: [&str; 4] = ["left[0]", "left[1]", "left[2]", "left[3]"];
    const POLES_R: [&str; 4] = ["right[0]", "right[1]", "right[2]", "right[3]"];
    out.extend(POLES.iter().zip(f.left).map(|(&n, x)| (n, w(x))));
    out.extend(POLES_R.iter().zip(f.right).map(|(&n, x)| (n, w(x))));
    out.extend([
        ("feedback_l", w(f.feedback_l)),
        ("feedback_r", w(f.feedback_r)),
        ("bypass", f.bypass as u64),
        ("resonance", f.resonance.to_bits() as u64),
        ("last_l", w(f.last_l)),
        ("last_r", w(f.last_r)),
        ("coef", w(f.coef)),
        ("coef_set", w(f.coef_set)),
        ("coef_target", w(f.coef_target)),
        ("coef_level", f.coef_level.to_bits() as u64),
        ("cutoff", f.cutoff.to_bits() as u64),
    ]);
    out
}

voice_layout! {
    0x000 w dir_step,
    0x004 w speed_step,
    0x008 w start_offset,
    0x014 w live_delay,
    0x01C w live_fade,
    0x024 w hold_len,
    0x02C w live_l,
    0x030 w live_r,
    0x034 w live_new_l,
    0x038 w live_new_r,
    0x03C b crush_on,
    0x040 w crush_l,
    0x044 w crush_r,
    0x048 w pan_mode,
    0x04C w sample_l,
    0x050 w sample_r,
    0x054 w loop_l,
    0x058 w loop_r,
    0x05C w env,
    0x060 w16 env_block,
    0x0A0 w env_stage,
    0x0B0 w16 phase_block,
    0x0F0 w unk_0f0,
    0x0F8 w read_start,
    0x0FC w phase_inc,
    0x100 w phase,
    0x110 w unk_110,
    0x128 w pan_centred,
    0x12C f pan,
    0x130 w gain_l,
    0x134 w gain_r,
    0x138 w len,
    0x13C w frac_pos_copy,
    0x140 w unk_140,
    0x148 w len_frac,
    0x154 a frac_pos,
    0x168 w crush_limit,
    0x16C w crush_shift,
    0x170 w crush_period,
    0x174 w crush_period_req,
    0x178 w crush_count,
    0x17C f len_f,
    0x184 w len_req,
    0x188 w half_len,
    0x190 w sync_div,
    0x194 w sync_div_min,
    0x198 w sync_div_max,
    0x19C w start_copy,
    0x1A4 w start,
    0x1A8 w fixed_start,
    0x1AC w fixed_time,
    0x1B0 w step_index,
    0x1C0 w unk_1c0,
    0x1C8 w interval,
    0x1CC w interval_max,
    0x1D0 w clock_div,
    0x1D4 w clock_mult,
    0x1D8 w interval_mode,
    0x1DC b hold,
    0x1DD b hold_req,
    0x1E0 w hold_pos,
    0x1E4 w hold_count,
    0x1E8 w hold_start,
    0x1EC b random_lag,
    0x1ED b lag,
    0x1EE b lag_req,
    0x1F0 w repeat_count,
    0x1F8 b random_len,
    0x1F9 b sync_len,
    0x204 w trigger_mode,
    0x254 w read_next,
    0x258 w read_pos,
    0x25C w loop_next,
    0x260 w loop_pos,
    0x264 w read_offset_now,
    0x268 w read_offset,
    0x274 w state,
    0x278 b no_window,
    0x27A b index,
    0x27C w trigger_time,
    0x280 w tempo_free,
    0x284 b unk_284,
    0x2B0 f unk_2b0,
    0x30C w xfade_index,
    0x310 w fade_long,
    0x314 w fade_long_end,
    0x318 w fade_short,
    0x31C w fade_short_end,
    0x32C b onset_follow,
    0x330 w onset_offset,
    0x334 w onset_mode,
    0x338 w onset_used,
    0x34C b retrigger,
    0x34D b active,
    0x34E b random_len_range,
    0x350 w len_min,
    0x354 w len_max,
    0x358 w gain,
    0x35C w gain_level,
    0x360 w level,
    0x364 w gain_now,
    0x370 w dir_req,
    0x374 w dir,
    0x37C w speed_req,
    0x380 w speed,
    0x390 f phase_f,
    0x398 b started,
    0x39C w grain_samples,
    0x3A0 w16 out_l,
    0x3E0 w16 out_r,
    0x424 w window,
    0x428 w window_req,
    0x434 b releasing,
    0x435 b onset_hit,
    0x438 w onset_slot,
    0x43C w onset_time,
    0x448 a rate_now,
    0x450 a rate,
    0x458 a16 rate_block,
    0x4DC b filter_on,
    0x4DD b frac_rate,
    0x4E0 a rate_init,
    0x5B4 w rate_cap,
    0x5D8 b unk_5d8,
}

/// The random generator's state block (0x080FA710..0x080FA79C).
pub const RNG_STATE: u32 = 0x080F_A710;
pub const RNG_STATE_LEN: usize = 0x8C;

/// The random generator (re/findings/voice-trigger.md §1) from its 0x8C state bytes at
/// [`RNG_STATE`]: seed, last draw, the 32-entry table and the ready byte (+0x88).
pub fn decode_rng(bytes: &[u8]) -> Rng {
    Rng {
        seed: word(bytes, 0) as u32,
        last: word(bytes, 4) as u32,
        table: std::array::from_fn(|i| word(bytes, 8 + 4 * i) as u32),
        ready: bytes[0x88] != 0,
    }
}

/// Engine offsets of the onset history (re/findings/voice-trigger.md §3).
pub const ONSET_POS: usize = 0x595C;
pub const ONSET_AGE: usize = 0x59DC;
pub const ONSET_TIME: usize = 0x5A5C;
pub const ONSET_VALID: usize = 0x5ADC;

/// The engine's onset history from the engine's bytes (from 0x08006450, at least up to
/// +0x5AFC).
pub fn decode_onset_history(engine: &[u8]) -> OnsetHistory {
    OnsetHistory {
        pos: std::array::from_fn(|i| word(engine, ONSET_POS + 4 * i)),
        age: std::array::from_fn(|i| word(engine, ONSET_AGE + 4 * i) as u32),
        time: std::array::from_fn(|i| word(engine, ONSET_TIME + 4 * i) as u32),
        valid: std::array::from_fn(|i| engine[ONSET_VALID + i]),
    }
}

/// The grain engine object (re/findings/grain-engine.md §2).
pub const ENGINE: u32 = 0x0800_6450;
/// Engine bytes [`decode_grain_engine_into`] needs (up to the voice gain step at +0x6024).
pub const ENGINE_LEN: usize = 0x6028;
/// Offset of voice 0 in the engine.
pub const ENGINE_VOICES: usize = 0x1F0;
/// Offset of the record buffer's pointer in the engine (the buffer is 0x180000 left words,
/// then 0x180000 right words).
pub const ENGINE_RECORD_PTR: usize = 0x78;
/// Offsets of the delay, its feedback filter and the launchers in the engine.
pub const ENGINE_DELAY: usize = 0x5E78;
pub const ENGINE_DELAY_FILTER: usize = 0x5F98;
pub const ENGINE_LAUNCHERS: usize = 0x5C40;
pub const LAUNCHER_LEN: usize = 0x70;
pub const ENGINE_SCRATCH: usize = 0x5BAC;
/// Globals the engine owns: the release step, the frozen onset clock and the delay's feedback
/// pair.
pub const RELEASE_STEP: u32 = 0x1190_3344;
pub const HOLD_CLOCK: u32 = 0x8C00_01D4;
pub const DELAY_FEEDBACK: u32 = 0x1190_32C4;
/// The delay's lines (left, right), 0x8000 words each.
pub const DELAY_LINES: [u32; 2] = [0x8C00_098C, 0x8C02_098C];
/// The sample clock.
pub const CLOCK: u32 = 0x11B0_0968;

/// The engine-owned globals outside the engine object, decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EngineGlobals {
    pub release_step: i32,
    pub hold_clock: i32,
    pub delay_feedback: [i32; 2],
}

/// The globals of [`EngineGlobals`] from a machine-independent byte source: `read(addr, len)`.
pub fn decode_engine_globals(read: impl Fn(u32, usize) -> Vec<u8>) -> EngineGlobals {
    let fb = read(DELAY_FEEDBACK, 8);
    EngineGlobals {
        release_step: word(&read(RELEASE_STEP, 4), 0),
        hold_clock: word(&read(HOLD_CLOCK, 4), 0),
        delay_feedback: [word(&fb, 0), word(&fb, 4)],
    }
}

macro_rules! engine_layout {
    ($($off:literal $kind:ident $($f:ident).+),* $(,)?) => {
        fn decode_engine_scalars(e: &mut GrainEngine, b: &[u8]) {
            $( e.$($f).+ = voice_layout!(@get $kind b $off); )*
        }

        /// `(name, start, end)` of every scalar engine field [`decode_grain_engine_into`]
        /// reads (the voices, onsets, launchers, scratch block and delay filter are covered by
        /// [`engine_byte_modelled`] too).
        pub const ENGINE_FIELDS: &[(&str, usize, usize)] = &[
            $( (stringify!($($f).+), $off, $off + voice_layout!(@size $kind)) ),*
        ];

        fn engine_scalar_bits(e: &GrainEngine, out: &mut Vec<(String, u64)>) {
            $( voice_layout!(@bits $kind out stringify!($($f).+), e.$($f).+); )*
        }
    };
}

engine_layout! {
    0x03D b enabled,
    0x080 w16 out_l,
    0x0C0 w16 out_r,
    0x100 w steal_voice,
    0x104 b unk_104,
    0x108 w length_voice,
    0x10C w length_scaled,
    0x110 b unk_110,
    0x118 b fade_out,
    0x11C w fade_step,
    0x120 w gain,
    0x124 w gain_target,
    0x12C w write_pos,
    0x144 b initialized,
    0x17C f voice_spread,
    0x180 w voice_count,
    0x184 w voice_spread_count,
    0x188 w unk_188,
    0x18C w render_count,
    0x190 w voice_budget,
    0x19C w current_voice,
    0x1A0 f random_len_max,
    0x1A4 w interval_arg,
    0x1D8 b hold,
    0x1DC w hold_until,
    0x1E0 w record_level,
    0x1E4 w hold_time,
    0x1E8 w hold_settle_until,
    0x1EC b next_index,
    0x5950 w pan_centred,
    0x5954 b cleared,
    0x5958 w cleared_time,
    0x5AFC w onset_next,
    0x5B00 w onset_window,
    0x5B04 w onset_window_req,
    0x5B08 b onset_window_changed,
    0x5B0C w onset_window_time,
    0x5B10 w last_onset,
    0x5E70 w delay_level,
    0x5E78 w delay.unk_00,
    0x5E7C w delay.state,
    0x5F10 a delay.settle,
    0x5F18 w delay.settle_count,
    0x5F1C a delay.xfade,
    0x5F28 w delay.gain,
    0x5F2C w delay.level_target,
    0x5F38 b delay.clear,
    0x5F4C w delay.xfade_len,
    0x5F5C w delay.out_l,
    0x5F60 w delay.out_r,
    0x5F68 w delay.level,
    0x5F74 w delay.delay_l,
    0x5F78 w delay.delay_r,
    0x5F7C w delay.read_r,
    0x5F80 w delay.target_l,
    0x5F84 w delay.target_r,
    0x5F88 w delay.read_l,
    0x5F8C w delay.write,
    0x5F90 w delay.unk_118,
    0x5F94 b delay.on,
    0x5FD4 w active_voices,
    0x5FD8 b clear_onsets,
    0x5FD9 b clear_trigger_times,
    0x5FFC w feedback_from,
    0x6000 w feedback_req,
    0x6004 w feedback_voice,
    0x6008 w feedback_xfade,
    0x600C w feedback,
    0x6024 w voice_gain_step,
}

/// Launcher bytes [`decode_launcher`] reads (the rest, +0x12, +0x13, +0x3D..+0x3F, is not
/// modelled).
const LAUNCHER_FIELDS: [(usize, usize); 6] = [
    (0x00, 0x12),
    (0x14, 0x28),
    (0x28, 0x30),
    (0x30, 0x3C),
    (0x3C, 0x3D),
    (0x40, 0x70),
];

/// One launcher state (engine+0x5C40 + 0x70 i) from its 0x70 bytes.
pub fn decode_launcher(b: &[u8]) -> Launcher {
    Launcher {
        count: word(b, 0x00),
        last_time: word(b, 0x04) as u32,
        start_time: word(b, 0x08) as u32,
        interval: word(b, 0x0C) as u32,
        due: b[0x10],
        unk_11: b[0x11],
        voice: word(b, 0x14),
        unk_18: std::array::from_fn(|i| word(b, 0x18 + 4 * i)),
        len: float(b, 0x28),
        len_arg: float(b, 0x2C),
        unk_30: std::array::from_fn(|i| word(b, 0x30 + 4 * i)),
        unk_3c: b[0x3C],
        unk_40: std::array::from_fn(|i| word(b, 0x40 + 4 * i)),
    }
}

fn launcher_bits(l: &Launcher, p: &str, out: &mut Vec<(String, u64)>) {
    let w = |x: i32| x as u32 as u64;
    out.push((format!("{p}.count"), w(l.count)));
    out.push((format!("{p}.last_time"), l.last_time as u64));
    out.push((format!("{p}.start_time"), l.start_time as u64));
    out.push((format!("{p}.interval"), l.interval as u64));
    out.push((format!("{p}.due"), l.due as u64));
    out.push((format!("{p}.unk_11"), l.unk_11 as u64));
    out.push((format!("{p}.voice"), w(l.voice)));
    out.push((format!("{p}.len"), l.len.to_bits() as u64));
    out.push((format!("{p}.len_arg"), l.len_arg.to_bits() as u64));
    out.push((format!("{p}.unk_3c"), l.unk_3c as u64));
    for (i, x) in l
        .unk_18
        .iter()
        .chain(&l.unk_30)
        .chain(&l.unk_40)
        .enumerate()
    {
        out.push((format!("{p}.unk[{i}]"), w(*x)));
    }
}

/// Decodes the engine's state into `e`: every modelled field of the engine bytes `engine`
/// (from [`ENGINE`], at least [`ENGINE_LEN`]), the 12 voices, the generator (`rng`, the
/// [`RNG_STATE_LEN`] bytes at [`RNG_STATE`]) and `globals`. The record buffer, the delay lines
/// and the edge-fade tables are left as they are (see [`decode_grain_engine`]).
pub fn decode_grain_engine_into(
    e: &mut GrainEngine,
    engine: &[u8],
    rng: &[u8],
    globals: &EngineGlobals,
) {
    decode_engine_scalars(e, engine);
    for (k, v) in e.voices.iter_mut().enumerate() {
        let at = ENGINE_VOICES + k * VOICE_LEN;
        *v = decode_voice(&engine[at..at + VOICE_LEN]);
    }
    e.onsets = decode_onset_history(engine);
    e.scratch
        .copy_from_slice(&engine[ENGINE_SCRATCH..ENGINE_SCRATCH + SCRATCH_LEN]);
    for (i, l) in e.launchers.iter_mut().enumerate() {
        let at = ENGINE_LAUNCHERS + i * LAUNCHER_LEN;
        *l = decode_launcher(&engine[at..at + LAUNCHER_LEN]);
    }
    let f = ENGINE_DELAY_FILTER;
    e.delay.filter = decode_band_filter(&engine[f..f + BAND_FILTER_LEN]);
    e.delay.filter_out = [word(engine, f + 0x2C), word(engine, f + 0x30)];
    for (i, t) in e.tempo_lengths.iter_mut().enumerate() {
        *t = float(engine, 0x5FDC + 4 * i);
    }
    e.rng = decode_rng(rng);
    e.release_step = globals.release_step;
    e.hold_clock = globals.hold_clock;
    e.delay.fb_l = globals.delay_feedback[0];
    e.delay.fb_r = globals.delay_feedback[1];
}

/// The whole grain engine: [`decode_grain_engine_into`] on a new engine, plus the record
/// buffer (`record`: 0x180000 left words then 0x180000 right words from `*(engine+0x78)`) and
/// the delay lines (`delay_l`, `delay_r`: 0x8000 words each from [`DELAY_LINES`]).
pub fn decode_grain_engine(
    engine: &[u8],
    rng: &[u8],
    globals: &EngineGlobals,
    record: &[u8],
    delay_l: &[u8],
    delay_r: &[u8],
) -> GrainEngine {
    let mut e = GrainEngine::new();
    decode_grain_engine_into(&mut e, engine, rng, globals);
    let n = RECORD_LEN as usize;
    for i in 0..n {
        e.record
            .write(i as i32, word(record, 4 * i), word(record, 4 * (n + i)));
    }
    for i in 0..LINE_LEN {
        e.delay.line_l[i] = word(delay_l, 4 * i);
        e.delay.line_r[i] = word(delay_r, 4 * i);
    }
    e
}

/// Whether engine byte `off` belongs to a field [`decode_grain_engine_into`] models.
pub fn engine_byte_modelled(off: usize) -> bool {
    let voices = ENGINE_VOICES..ENGINE_VOICES + VOICES * VOICE_LEN;
    if voices.contains(&off) {
        return voice_byte_modelled((off - ENGINE_VOICES) % VOICE_LEN);
    }
    let scalar = ENGINE_FIELDS.iter().any(|&(_, a, b)| (a..b).contains(&off));
    let onsets = (ONSET_POS..ONSET_VALID + 32).contains(&off);
    let scratch = (ENGINE_SCRATCH..ENGINE_SCRATCH + SCRATCH_LEN).contains(&off);
    let launcher = (ENGINE_LAUNCHERS..ENGINE_LAUNCHERS + LAUNCHERS * LAUNCHER_LEN).contains(&off)
        && LAUNCHER_FIELDS
            .iter()
            .any(|&(a, b)| (a..b).contains(&((off - ENGINE_LAUNCHERS) % LAUNCHER_LEN)));
    let filter = off
        .checked_sub(ENGINE_DELAY_FILTER)
        .is_some_and(|f| f < 0x29 || (0x2C..0x34).contains(&f) || (0x34..0x3C).contains(&f));
    let tempo = (0x5FDC..0x5FDC + 4 * TEMPO_DIVISIONS).contains(&off);
    scalar || onsets || scratch || launcher || filter || tempo
}

/// Every modelled engine field as `(name, raw bits)` (voices as `voice[k].field`), for
/// comparisons that name the field that differs. The generator and the buffers are not
/// included.
pub fn grain_engine_field_bits(e: &GrainEngine) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    engine_scalar_bits(e, &mut out);
    for (k, v) in e.voices.iter().enumerate() {
        for (name, bits) in voice_field_bits(v) {
            out.push((format!("voice[{k}].{name}"), bits));
        }
    }
    let h = &e.onsets;
    for i in 0..32 {
        out.push((format!("onsets.pos[{i}]"), h.pos[i] as u32 as u64));
        out.push((format!("onsets.age[{i}]"), h.age[i] as u64));
        out.push((format!("onsets.time[{i}]"), h.time[i] as u64));
        out.push((format!("onsets.valid[{i}]"), h.valid[i] as u64));
    }
    for (i, b) in e.scratch.iter().enumerate() {
        out.push((format!("scratch[{i:#x}]"), *b as u64));
    }
    for (i, l) in e.launchers.iter().enumerate() {
        launcher_bits(l, &format!("launcher[{i}]"), &mut out);
    }
    let f = &e.delay.filter;
    for (i, s) in f.state.iter().enumerate() {
        out.push((format!("delay.filter.state[{i}]"), *s as u32 as u64));
    }
    out.push((
        "delay.filter.highpass_coef".into(),
        f.highpass_coef as u32 as u64,
    ));
    out.push((
        "delay.filter.lowpass_coef".into(),
        f.lowpass_coef as u32 as u64,
    ));
    out.push(("delay.filter.bypass".into(), f.bypass as u64));
    out.push(("delay.filter.lowpass".into(), f.lowpass.to_bits() as u64));
    out.push(("delay.filter.highpass".into(), f.highpass.to_bits() as u64));
    for (i, x) in e.delay.filter_out.iter().enumerate() {
        out.push((format!("delay.filter_out[{i}]"), *x as u32 as u64));
    }
    for (i, t) in e.tempo_lengths.iter().enumerate() {
        out.push((format!("tempo_lengths[{i}]"), t.to_bits() as u64));
    }
    out.push(("release_step".into(), e.release_step as u32 as u64));
    out.push(("hold_clock".into(), e.hold_clock as u32 as u64));
    out.push(("delay.fb_l".into(), e.delay.fb_l as u32 as u64));
    out.push(("delay.fb_r".into(), e.delay.fb_r as u32 as u64));
    out
}

/// The application object (the control layer's state).
pub const APP: u32 = 0x0800_CDBC;
/// Bytes of the application object [`decode_control_clock`] reads.
pub const APP_LEN: usize = 0x4B40;
/// The control tick's globals outside the application object (re/findings/control-tick.md §3).
pub const CLOCK_WRAPPED: u32 = 0x1190_2FF8;
pub const GOVERNOR_LOAD: u32 = 0x0800_D44C;
pub const GOVERNOR_MAX_INDEX: u32 = 0x0800_D450;
pub const LOOPER_GLIDE: u32 = 0x0800_D58C;
/// The start-up phase flag (FUN_080DED5C).
pub const STARTUP: u32 = 0x0800_D0F2;
pub const LOOPER_GLIDE_TICKS: u32 = 0x1180_2DA8;
pub const DEPTH_TICKS: u32 = 0x1180_2DB0;
pub const CUTOFF_GLIDE_TICKS: u32 = 0x0801_20A8;
/// The looper object; its speed is a 40-bit value at +0x214 (low word) / +0x218 (top byte), its
/// state flags the bytes +0x32D..+0x32F.
pub const LOOPER: u32 = 0x0800_C480;
/// The preset descriptor table (one pointer per preset) and the user preset's descriptor.
pub const DESCRIPTORS: u32 = 0x1190_173C;
pub const USER_DESCRIPTOR: u32 = 0x1190_17EC;

/// The control clock and tick state ([`ControlClock`]) from a machine-independent byte source
/// `read(addr, len)`: the application object, the sample clock and the globals above, and the
/// loaded preset's step count from its descriptor. The step last reported is the current step.
/// Panics if the flags are not 0/1 or the subdivision is above 5.
pub fn decode_control_clock(read: impl Fn(u32, usize) -> Vec<u8>) -> ControlClock {
    let app = read(APP, APP_LEN);
    let w = |addr: u32| word(&read(addr, 4), 0);
    let flag = |b: u8| match b {
        0 => false,
        1 => true,
        x => panic!("flag byte {x}"),
    };
    let desc = app[0x310];
    let table = if desc == 0xFD {
        USER_DESCRIPTOR
    } else {
        DESCRIPTORS + 4 * u32::from(desc)
    };
    let steps = w(w(table) as u32 + 0xC);
    let sub = app[0x301];
    assert!(sub < 6, "subdivision {sub}");
    let clock = Clock {
        sample_clock: w(CLOCK) as u32,
        wrapped: w(CLOCK_WRAPPED) != 0,
        clock_at_tick: word(&app, 0x1C) as u32,
        origin: word(&app, 0x28) as u32,
        period: word(&app, 0x2F0) as u32,
        pulse_samples: word(&app, 0x44) as u32,
        pulse: float(&app, 0x48),
        phase: word(&app, 0x38),
        last_phase: word(&app, 0x3C),
        beat: app[0x40],
        last_beat: app[0x41],
        ticks: word(&app, 0x2EC) as u32,
        scaled_period: float(&app, 0x2F8),
        scaled_period_ms: float(&app, 0x2FC),
        subdivision: Some(sub),
        multiplier: float(&app, 0x304),
        divider: word(&app, 0x30C),
        steps,
        step: word(&app, 0x314),
        host_driven: false,
        startup: flag(read(STARTUP, 1)[0]),
    };
    let looper = read(LOOPER, 0x330);
    let speed40 = (i64::from(looper[0x218] as i8) << 32) | i64::from(word(&looper, 0x214) as u32);
    let mut c = ControlClock::new();
    c.clock = clock;
    c.governor = Governor {
        load: w(GOVERNOR_LOAD),
        max_index: w(GOVERNOR_MAX_INDEX),
    };
    c.looper_glide = LooperSpeedGlide {
        value: f32::from_bits(w(LOOPER_GLIDE) as u32),
        ticks: w(LOOPER_GLIDE_TICKS),
        speed: speed40 as f32 / 2_147_483_648.0,
    };
    c.looper = LooperFlags {
        flags: [
            flag(looper[0x32D]),
            flag(looper[0x32E]),
            flag(looper[0x32F]),
        ],
        mode: word(&app, 0x67C),
    };
    c.depth = DepthControl {
        applied: float(&app, 0x4B24),
        ticks: w(DEPTH_TICKS),
    };
    c.cutoff = CutoffGlide {
        value: float(&app, 0x475C),
        ticks: w(CUTOFF_GLIDE_TICKS) as u32,
    };
    c.reverb = ReverbSequence {
        state: word(&app, 0x33C),
        prev: word(&app, 0x340),
        phase: word(&app, 0x24C),
        since: word(&app, 0x250) as u32,
        requested: float(&app, 0x4B1C) as u8,
        trails_step: float(&app, 0x670),
    };
    c.hold = mc_dsp::control::hold::HoldControl {
        on: flag(app[0x58]),
        led: decode_hold_led(&read),
    };
    c.reverse = mc_dsp::control::reverse::ReverseControl {
        on: flag(app[0x47D0]),
        led: decode_reverse_led(&read),
    };
    c.ui_ticks = w(UI_TICKS) as u32;
    c.set_reported_step(c.clock.step);
    c
}

/// The timer callback's UI-update counter (FUN_080E0BF0).
pub const UI_TICKS: u32 = 0x0801_2148;
/// The Hold LED's animation object, the variant light it last showed and the UI object.
pub const HOLD_LED: u32 = 0x8400_417C;
pub const HOLD_LED_SHOWN: u32 = 0x1190_37F0;
pub const UI_OBJ: u32 = 0x0800_418C;

/// The Hold LED's blink ([`mc_dsp::control::hold::HoldLed`]) from its animation object. Panics
/// if the object is not the mode-2 blink of 8 steps the port models, or a flag is not 0/1.
pub fn decode_hold_led(read: impl Fn(u32, usize) -> Vec<u8>) -> mc_dsp::control::hold::HoldLed {
    let o = read(HOLD_LED, 0x100);
    let flag = |off: usize| match o[off] {
        0 => false,
        1 => true,
        x => panic!("Hold LED: byte +{off:#x} is {x}, not a flag"),
    };
    assert_eq!(word(&o, 0xF0), 2, "Hold LED: not mode 2");
    assert_eq!(word(&o, 0x20), 8, "Hold LED: not 8 steps");
    mc_dsp::control::hold::HoldLed {
        start_pending: flag(0x34),
        stop_pending: flag(0xED),
        running: !flag(0xEC),
        requested_at: word(&o, 0x50) as u32,
        cycle_start: word(&o, 0x18) as u32,
        step: word(&o, 0x2C),
        variant: word(&o, 0xF8),
        shown: word(&read(HOLD_LED_SHOWN, 4), 0),
        ui_variant: word(&read(UI_OBJ + 0x80, 4), 0),
    }
}

/// The Reverse LED's animation object (list index 4, class FUN_080C328C, 10 steps).
pub const REVERSE_LED: u32 = 0x8400_2660;

/// The Reverse LED's animation ([`mc_dsp::control::reverse::ReverseLed`]) from its object.
/// Panics if the object is not the 10-step animation the port models, or a flag is not 0/1.
pub fn decode_reverse_led(
    read: impl Fn(u32, usize) -> Vec<u8>,
) -> mc_dsp::control::reverse::ReverseLed {
    let o = read(REVERSE_LED, 0x100);
    let flag = |off: usize| match o[off] {
        0 => false,
        1 => true,
        x => panic!("Reverse LED: byte +{off:#x} is {x}, not a flag"),
    };
    assert_eq!(word(&o, 0x20), 10, "Reverse LED: not 10 steps");
    // Period (ms) and cycle limit: 0 until the first start, then FUN_080C78D4's 450 and 2.
    assert!(matches!(word(&o, 0x4C), 0 | 450), "Reverse LED period");
    assert!(matches!(word(&o, 0x58), 0 | 2), "Reverse LED cycles");
    mc_dsp::control::reverse::ReverseLed {
        start_pending: flag(0x34),
        stop_pending: flag(0xED),
        running: !flag(0xEC),
        requested_at: word(&o, 0x50) as u32,
        cycle_start: word(&o, 0x18) as u32,
        step: word(&o, 0x2C),
        cycles: word(&o, 0x0C),
    }
}

/// The audio object and its onset level (`EnvelopeFollower` output, 0x08004ED8), the input of
/// the per-tick preset callback.
pub const AUDIO_OBJ: u32 = 0x0800_4780;
pub const ONSET_LEVEL: u32 = AUDIO_OBJ + 0x758;
/// FUN_080D7490's globals (step, clock of the last step, cleared word) and FUN_080C0F58's
/// shared random target.
pub const STEP_COUNTER: u32 = 0x0801_19A8;
pub const LFO_TARGET: u32 = 0x1190_36CC;
/// Looper byte +0x110 (FUN_080D634E reads it).
pub const LOOPER_B110: u32 = 0x0800_C590;
/// The per-tick preset callback pointer (app+0xB8C) and the four MOSAIC callbacks.
pub const PRESET_CALLBACK: u32 = APP + 0xB8C;
pub const MOSAIC_CALLBACKS: [u32; 4] = [0x8C04_8D82, 0x8C04_8F2E, 0x8C04_8FD2, 0x8C04_9076];
/// The MOSAIC step code's globals: the launch/window block, the level/counter block, the
/// per-voice cutoffs / gain targets / gains, the "near" counter.
pub const MOSAIC_BLOCK: u32 = 0x8C04_AA3C;
pub const MOSAIC_BLOCK_LEN: usize = 0x34;
pub const MOSAIC_LEVELS: u32 = 0x1180_1C4C;
pub const MOSAIC_LEVELS_LEN: usize = 0x24;
pub const MOSAIC_VOICES: u32 = 0x8C00_022C;
pub const MOSAIC_NEAR: u32 = 0x1190_06F4;

/// An envelope generator object (FUN_080C06D0, 0x4C bytes).
pub fn decode_envelope(b: &[u8]) -> Envelope {
    Envelope {
        mode: word(b, 0x00) as u32,
        active: flag_byte(b[0x04]),
        start: word(b, 0x08) as u32,
        len: word(b, 0x0C) as u32,
        elapsed: word(b, 0x10) as u32,
        frac: float(b, 0x14),
        segments: std::array::from_fn(|i| word(b, 0x18 + 4 * i) as u32),
        level: float(b, 0x28),
        value: float(b, 0x40),
        value_fr: word(b, 0x44),
        keep: b[0x48] != 0,
    }
}

/// An LFO object (FUN_080C0F58, 0x2C bytes).
pub fn decode_lfo(b: &[u8]) -> Lfo {
    Lfo {
        mode: word(b, 0x00) as u32,
        rate: float(b, 0x08),
        phase: float(b, 0x0C),
        value: float(b, 0x10),
        depth: float(b, 0x14),
        out: float(b, 0x1C),
    }
}

fn flag_byte(x: u8) -> bool {
    match x {
        0 => false,
        1 => true,
        x => panic!("flag byte {x}"),
    }
}

/// The per-tick preset callback's control state ([`PresetControl`]) from a byte source
/// `read(addr, len)`: the application object, FUN_080D7490's and FUN_080C0F58's globals and
/// the looper bytes FUN_080D634E reads.
pub fn decode_preset_control(read: impl Fn(u32, usize) -> Vec<u8>) -> PresetControl {
    let app = read(APP, 0x4B44);
    let sc = read(STEP_COUNTER, 12);
    let w = |off: usize| word(&app, off);
    let f = |off: usize| float(&app, off);
    let det = &app[0x2BC..0x2BC + DETECTOR_LEN];
    PresetControl {
        level: f(0x7C),
        smooth: [f(0x74), f(0x78)],
        smoothing: f(0x1F4),
        level_out: f(0x2AC),
        level_max: f(0xE0),
        level_min: f(0xE4),
        level_avg: f(0xE8),
        history: std::array::from_fn(|i| f(0xEC + 4 * i)),
        level_mid: f(0x1E8),
        level_norm: f(0x2B4),
        detector: FloatDetector {
            coefs: decode_detector(det),
            value: float(det, 0x00),
            flag: flag_byte(det[0x14]),
            out: float(det, 0x2C),
        },
        detector_out: f(0x2B8),
        threshold: f(0x1EC),
        rearmed: flag_byte(app[0x1F0]),
        threshold_factor: f(0x1F8),
        trigger_level: f(0x1FC),
        holdoff_ms: f(0x200),
        onset: flag_byte(app[0xA5]),
        trigger_value: f(0xA8),
        trigger_time: w(0xA0) as u32,
        onsets_blocked: flag_byte(app[0x336]),
        onsets_enabled: flag_byte(app[0x66C]),
        holdoff: decode_envelope(&app[0x4D8..0x524]),
        envelopes: std::array::from_fn(|i| {
            let o = 0x3A8 + 0x4C * i;
            decode_envelope(&app[o..o + 0x4C])
        }),
        lfos: std::array::from_fn(|i| {
            let o = 0x614 + 0x2C * i;
            decode_lfo(&app[o..o + 0x2C])
        }),
        lfo_target: float(&read(LFO_TARGET, 4), 0),
        step_counter: StepCounter {
            next: w(0x2A0) as u32,
            last: w(0x2A4) as u32,
            step: word(&sc, 8),
            time: word(&sc, 4) as u32,
            cleared: word(&sc, 0) as u32,
        },
        looper_sync: flag_byte(app[0x237]),
        internal_clock: w(0x3A4) == 1,
        step_mult: f(0x4B40),
        level_glide: f(0x218),
        level_glide_target: f(0x21C),
        looper_level: LooperLevel {
            has_loop: read(LOOPER + 0x320, 1)[0] != 0,
            b110: read(LOOPER_B110, 1)[0] != 0,
            app_68c: w(0x68C),
        },
        reverse: flag_byte(app[0x47D0]),
        menu_flag: w(0x4B3C),
    }
}

/// The MOSAIC step code's globals ([`MosaicState`]).
pub fn decode_mosaic(read: impl Fn(u32, usize) -> Vec<u8>) -> MosaicState {
    let a = read(MOSAIC_BLOCK, MOSAIC_BLOCK_LEN);
    let l = read(MOSAIC_LEVELS, MOSAIC_LEVELS_LEN);
    let v = read(MOSAIC_VOICES, 0x120);
    MosaicState {
        sites: word(&a, 0x00),
        repeats_n: word(&a, 0x04) as u32,
        recency: float(&a, 0x0C),
        window_ms: float(&a, 0x10),
        window: float(&a, 0x14),
        site_time: [word(&a, 0x24) as u32, word(&a, 0x28) as u32],
        free: word(&a, 0x30),
        level: float(&l, 0x00),
        level_applied: float(&l, 0x04),
        attack: float(&l, 0x08),
        step: word(&l, 0x0C),
        step_applied: word(&l, 0x10),
        delay_ticks: word(&l, 0x18),
        target_ticks: word(&l, 0x1C),
        meter: float(&l, 0x20),
        cutoff: std::array::from_fn(|i| float(&v, 4 * i)),
        gain_target: std::array::from_fn(|i| float(&v, 0xC0 + 4 * i)),
        gain: std::array::from_fn(|i| float(&v, 0xF0 + 4 * i)),
        near_count: word(&read(MOSAIC_NEAR, 4), 0) as u32,
    }
}

/// Every [`MosaicState`] field as `(name, bit pattern)`, in declaration order: floats by
/// `to_bits`, so NaN payloads and signed zeros compare exactly (a Debug string prints every
/// NaN alike).
pub fn mosaic_state_field_bits(s: &MosaicState) -> Vec<(String, u64)> {
    // Destructured, so a new field fails to compile until it is listed here.
    let MosaicState {
        sites,
        repeats_n,
        recency,
        window_ms,
        window,
        site_time,
        free,
        level,
        level_applied,
        attack,
        step,
        step_applied,
        delay_ticks,
        target_ticks,
        meter,
        cutoff,
        gain_target,
        gain,
        near_count,
    } = s;
    let f = |x: &f32| u64::from(x.to_bits());
    let i = |x: &i32| u64::from(*x as u32);
    let mut out: Vec<(String, u64)> = vec![
        ("sites".into(), i(sites)),
        ("repeats_n".into(), u64::from(*repeats_n)),
        ("recency".into(), f(recency)),
        ("window_ms".into(), f(window_ms)),
        ("window".into(), f(window)),
        ("site_time[0]".into(), u64::from(site_time[0])),
        ("site_time[1]".into(), u64::from(site_time[1])),
        ("free".into(), i(free)),
        ("level".into(), f(level)),
        ("level_applied".into(), f(level_applied)),
        ("attack".into(), f(attack)),
        ("step".into(), i(step)),
        ("step_applied".into(), i(step_applied)),
        ("delay_ticks".into(), i(delay_ticks)),
        ("target_ticks".into(), i(target_ticks)),
        ("meter".into(), f(meter)),
    ];
    for k in 0..cutoff.len() {
        out.push((format!("cutoff[{k}]"), f(&cutoff[k])));
        out.push((format!("gain_target[{k}]"), f(&gain_target[k])));
        out.push((format!("gain[{k}]"), f(&gain[k])));
    }
    out.push(("near_count".into(), u64::from(*near_count)));
    out
}

/// The preset whose per-tick callback is at `ptr` (one of [`MOSAIC_CALLBACKS`]); `None` for
/// none. Panics on another preset's callback (not ported).
pub fn decode_callback(ptr: u32) -> Option<PresetId> {
    if ptr == 0 {
        return None;
    }
    let v = MOSAIC_CALLBACKS
        .iter()
        .position(|&c| c == ptr)
        .unwrap_or_else(|| panic!("preset callback {ptr:#x} not ported"));
    Some(PresetId(20 + v as u8))
}

/// The program layer ([`ProgramLayer`]) from a byte source: the preset change state, the
/// registered callback, the control state, the MOSAIC state and the onset level.
pub fn decode_program_layer(read: impl Fn(u32, usize) -> Vec<u8>) -> ProgramLayer {
    let app = read(APP, 0xB90);
    let mut l = ProgramLayer::new();
    l.control = decode_preset_control(&read);
    l.onset_level = word(&read(ONSET_LEVEL, 4), 0);
    l.loaded = word(&app, 0x240) as u32;
    l.selected = app[0x310];
    l.apply_pending = flag_byte(app[0x311]);
    l.callback = decode_callback(word(&app, 0xB8C) as u32);
    l.change_pending = flag_byte(app[0x335]);
    l.pending = word(&app, 0x324) as u32;
    l.requested = word(&app, 0x32C) as u32;
    l.request_time = word(&app, 0x330) as u32;
    l.reload = flag_byte(app[0x334]);
    l.enabled = flag_byte(app[0x322]);
    l.normal_mode_ready = flag_byte(read(APP + 0xBB5, 1)[0]);
    let m = l.mosaic_mut();
    m.state = decode_mosaic(&read);
    if let Some(p) = l.callback {
        l.mosaic_mut().variant = p.variant();
    }
    l
}

/// The audio object's bytes [`decode_engine`] reads: up to the end of the Space ramps (the
/// gains' extent covers every chain field).
const AUDIO_OBJ_LEN: usize = GAINS_LEN;
/// Knob objects (pointers to their structs): the value `x` is at +0x8, the zone at +0x1C.
const KNOB_ACTIVITY: u32 = 0x0800_40FC;
const KNOB_REPEATS: u32 = 0x0800_4104;
const KNOB_FILTER: u32 = 0x0800_4108;
const KNOB_MIX: u32 = 0x0800_410C;
const KNOB_SHAPE: u32 = 0x0800_4110;
const KNOB_SPACE: u32 = 0x0800_4114;
const KNOB_LOOP_LEVEL: u32 = 0x0800_4118;
/// The last all-pass's feedback words (globals, the reverb's).
const ALLPASS_BACK: u32 = 0x1190_32B4;

/// The whole engine ([`mc_dsp::MicrocosmEngine`], re/findings/engine.md) from a byte source
/// `read(addr, len)` of a running firmware: every module's decoder above (input stage, band
/// filters obj+0x164C / +0x1700 / +0x173C, envelope follower, grain engine with its record
/// buffer and delay lines, global pitch modulation with its line, reverb with its lines,
/// resonant filter, gains, control clock, program layer), the knob state (the knobs' values
/// as `ControlState`, the targets the tick and the programs read, Shape's zone), the looper
/// routing bytes, the relay timer and the sample counter. The boot is over (no boot step
/// pending). Controls the firmware does not hold as knobs (the Shift layer, toggles) keep
/// `ControlState`'s defaults; they never differ from the decoded state unless a test changes
/// them.
pub fn decode_engine(read: impl Fn(u32, usize) -> Vec<u8>) -> mc_dsp::MicrocosmEngine {
    use mc_dsp::control::knobs::KnobTargets;
    use mc_dsp::microcosm::{Boot, FxBuffer, Relay, Routing};
    let obj = read(AUDIO_OBJ, AUDIO_OBJ_LEN);
    let app = read(APP, APP_LEN);
    let w = |addr: u32| word(&read(addr, 4), 0) as u32;
    let flag = |off: usize| match obj[off] {
        0 => false,
        1 => true,
        v => panic!("engine: byte obj+{off:#x} is {v}, not a flag"),
    };
    let band = |off: usize| decode_band_filter(&obj[off..off + BAND_FILTER_LEN]);
    let lines_at = w(AUDIO_OBJ + 0x1118);
    let lines = read(lines_at, REVERB_LINES_LEN);
    let pm = 0x238;
    let pm_line = 0x14_0000;
    let rec = w(ENGINE + ENGINE_RECORD_PTR as u32);
    let engine_bytes = read(ENGINE, ENGINE_LEN);
    let mut grain = decode_grain_engine(
        &engine_bytes,
        &read(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(&read),
        &read(rec, 2 * RECORD_LEN as usize * 4),
        &read(DELAY_LINES[0], 4 * LINE_LEN),
        &read(DELAY_LINES[1], 4 * LINE_LEN),
    );
    grain.enable_request = engine_bytes[0x20];
    grain.disable_request = engine_bytes[0x21];
    grain.started = engine_bytes[0x22];
    let fx_ptr = w(AUDIO_OBJ + 0xFD4);
    let fx_buffer = if fx_ptr == ENGINE + 0x80 {
        FxBuffer::Engine
    } else {
        FxBuffer::Scratch
    };
    let clock = decode_control_clock(&read);
    let layer = decode_program_layer(&read);
    let knob = |k: u32| f32::from_bits(w(w(k) + 8));
    let shape_zone = w(w(KNOB_SHAPE) + 0x1C) as u16;
    assert!(shape_zone < 4, "Shape zone {shape_zone}");
    let gains = decode_gains(&obj);
    let subdivision = [
        mc_dsp::Subdivision::Quarter,
        mc_dsp::Subdivision::Half,
        mc_dsp::Subdivision::Tap,
        mc_dsp::Subdivision::Double,
        mc_dsp::Subdivision::Quad,
        mc_dsp::Subdivision::Octuple,
    ][usize::from(clock.clock.subdivision.expect("subdivision applied"))];
    let controls = mc_dsp::ControlState {
        activity: knob(KNOB_ACTIVITY),
        shape: knob(KNOB_SHAPE),
        filter: knob(KNOB_FILTER),
        mix: knob(KNOB_MIX),
        repeats: knob(KNOB_REPEATS),
        space: knob(KNOB_SPACE),
        loop_level: knob(KNOB_LOOP_LEVEL),
        subdivision,
        // The Shift layer as the snapshot holds it (the power-on values, or what the fixture's
        // MIDI changed).
        mod_rate: float(&app, 0x4B28),
        fx_volume: float(&app, 0x4B34),
        reverb_mode: [
            mc_dsp::ReverbMode::BrightRoom,
            mc_dsp::ReverbMode::DarkMedium,
            mc_dsp::ReverbMode::LargeHall,
            mc_dsp::ReverbMode::Ambient,
        ][usize::from(clock.reverb.requested)],
        preset: PresetId(layer.loaded as u8),
        hold: clock.hold.on,
        reverse: clock.reverse.on,
        ..mc_dsp::ControlState::default()
    };
    let knobs = KnobTargets {
        activity: controls.activity,
        repeats: controls.repeats,
        shape: word(&app, 0x60) as u8,
        filter_cutoff: float(&app, 0x4760),
        resonance: float(&app, 0x4B20),
        mod_rate: float(&app, 0x4B28),
        mod_depth: float(&app, 0x476C),
        space: gains.space,
        reverb_mode: clock.reverb.requested,
        mix: gains.mix,
        fx_volume: float(&app, 0x4B34),
        loop_level: controls.loop_level,
        loop_fade: float(&app, 0x4788),
        looper_speed: float(&app, 0x4798),
        subdivision: clock.clock.subdivision.unwrap(),
        ..KnobTargets::default()
    };
    let mut e = mc_dsp::MicrocosmEngine::new();
    e.input = decode_input_stage(&read(INPUT_FIR_STATES, 2 * INPUT_FIR_STATE_LEN), &obj);
    e.input_filter = band(0x164C);
    e.envelope = decode_envelope_follower(&obj);
    e.engine_filter = band(0x1700);
    e.post_filter = band(0x173C);
    *e.grain = grain;
    e.pitch_mod = decode_pitch_mod(
        &obj[pm..pm + PITCH_MOD_LEN],
        &lines[pm_line..pm_line + PITCH_MOD_DELAY_LEN],
    );
    *e.reverb = decode_reverb(&obj, &lines, &read(ALLPASS_BACK, 8));
    e.filter = decode_resonant_filter(&obj[0x1190..0x1190 + RESONANT_FILTER_LEN]);
    e.gains = gains;
    e.clock = clock;
    e.layer = layer;
    e.knob_layer.shape_zone = shape_zone as u8;
    e.knobs = knobs;
    e.controls = controls;
    e.host = controls;
    e.routing = Routing {
        pre_fx_looper: flag(0xFE0),
        post_fx_looper: flag(0xFE1),
        looper_into_fx: flag(0xFE4),
        skip_post_filter: flag(0xFE6),
    };
    e.relay = Relay {
        settling: flag(0x10EC),
        since: word(&obj, 0x10F0) as u32,
    };
    e.sample_count = word(&obj, 0x234) as u32;
    e.fx_buffer = fx_buffer;
    e.boot = Boot::default();
    e
}

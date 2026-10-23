//! The reverb (spec: `re/findings/chain-reverb.md`): the stage FUN_11A02C94 of the main process
//! and its setters. One block-rate feedback loop: the tank buffer (the loop's output of the last
//! block) times the feedback gain, plus the effect signal times the input gain, runs through a
//! pitch modulation, a band filter, three short all-pass diffusers (347, 113 and 37 samples),
//! four long all-passes whose lengths follow the mode's room size (cross-faded over 2000
//! samples when they change) and a second band filter; the result is the new tank and, scaled by
//! the Space level and the output gain and doubled, the reverb's return.
//!
//! The four modes (Bright Room, Dark Medium, Large Hall, Ambient; [`MODES`]) set the
//! modulation, the room size, the send scale, the diffusion and the two filters. A mode change
//! is a fade out ([`Reverb::fade_out`]), [`Reverb::set_mode`], the room [`Reverb::resize`] (from
//! the gain block, [`crate::chain::gains::GainBlock::reverb_resize`]) and a fade in
//! ([`Reverb::fade_in`]); the control-layer state machine that sequences them (FUN_080D70DE) is
//! not part of this module.

use crate::chain::band_filter::BandFilter;
use crate::chain::gains::Gains;
use crate::chain::pitch_mod::PitchMod;
use crate::fixed::{add_sat, mul_fr_t, Fr32};
use crate::rom::{
    f2i, f_to_fr32, fr32_to_f, negative_bits, vecsmlt_fr32, vecvadd_fr32, vecvmlt_fr32,
};

/// Samples per block.
const BLOCK: usize = 16;
/// Samples per channel in a diffuser's delay line (index mask 0x1FF).
pub const DIFFUSER_LEN: usize = 0x200;
/// Samples per channel in a long all-pass's ring (the firmware reserves 0x8000 words per channel
/// and wraps at 0x7FFF).
pub const ALLPASS_LEN: usize = 0x7FFF;
/// The longest delay a resize sets.
const MAX_DELAY: i32 = ALLPASS_LEN as i32;
/// Diffuser delays in samples (the constructor's FUN_11A06CEA calls; Schroeder's 347, 113, 37).
pub const DIFFUSER_DELAYS: [i32; 3] = [347, 113, 37];
/// The diffusers' gain is this times the mode's diffusion (FUN_11A047EA).
const DIFFUSER_SCALE: f32 = 0.7;
/// The long all-passes' cross-fade advances by this per sample: 2^31 / 2000 rounded up, a
/// 2000-sample (42 ms) fade (global 0x11B0087C).
pub const XFADE_STEP: Fr32 = ((1u32 << 31) / 2000 + 1) as Fr32;
/// The cross-fade is over (the new delays become the current ones) from this value on: unity
/// less 2^31 / 10000 (0x7FFCB924, FUN_11A060C2).
pub const XFADE_DONE: Fr32 = ((1u32 << 31) - (1u32 << 31) / 10_000) as Fr32;
/// The room size a long all-pass's delay is given in: delay = size / 1341 × its tap
/// (FUN_11A0253C).
const SIZE_UNIT: f32 = 1341.0;
/// Each long all-pass's taps per [`SIZE_UNIT`] of room size, left and right (the multipliers in
/// FUN_11A0253C; the third and fourth differ by one between the channels).
pub const ALLPASS_TAPS: [(f32, f32); 4] = [
    (210.0, 210.0),
    (159.0, 159.0),
    (563.0, 562.0),
    (409.0, 410.0),
];
/// A resize's step field is the change in delay in 1/256 samples over this (FUN_11A0253C, a
/// multiply by 0x68DB8BAD and a shift by 44).
const RESIZE_DIVISOR: i32 = 10_000;

/// One reverb mode: a 10-word record of the table the constructor FUN_11A03D6A writes at
/// 0x8C000054 (40 bytes per mode). The tenth word (1, 0, 1, 1) has no reader in the code read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    /// Pitch-modulation depth (word 0; mode 2 has none).
    pub depth: f32,
    /// Pitch-modulation rate, the linear setter's `x` (word 1).
    pub rate: f32,
    /// Room size (word 2), handed to [`Reverb::resize`] through the gain block.
    pub size: f32,
    /// Feedback scale: the fade-in's send target and the Space law's send scale (word 3).
    pub send_scale: f32,
    /// Diffusion: the long all-passes' gain, 0.7 of it the diffusers' (word 4).
    pub diffusion: f32,
    /// First band filter's high-pass and low-pass settings (words 5, 6).
    pub highpass_in: f32,
    pub lowpass_in: f32,
    /// Second band filter's high-pass and low-pass settings (words 7, 8).
    pub highpass_out: f32,
    pub lowpass_out: f32,
}

/// Bright Room, Dark Medium, Large Hall, Ambient (manual p. 12), as the constructor writes them
/// (decimal values: every word is the binary32 nearest to the decimal shown).
pub const MODES: [Mode; 4] = [
    Mode {
        depth: 0.02,
        rate: 0.07,
        size: 8973.0,
        send_scale: 0.21,
        diffusion: 0.46,
        highpass_in: 0.28,
        lowpass_in: 0.87,
        highpass_out: 0.32,
        lowpass_out: 0.9,
    },
    Mode {
        depth: 0.02,
        rate: 0.07,
        size: 17452.0,
        send_scale: 0.5,
        diffusion: 0.5,
        highpass_in: 0.33,
        lowpass_in: 0.56,
        highpass_out: 0.33,
        lowpass_out: 0.86,
    },
    Mode {
        depth: 0.0,
        rate: 0.07,
        size: 32767.0,
        send_scale: 0.24,
        diffusion: 0.7,
        highpass_in: 0.33,
        lowpass_in: 0.9,
        highpass_out: 0.33,
        lowpass_out: 0.84,
    },
    Mode {
        depth: 0.65,
        rate: 0.07,
        size: 32767.0,
        send_scale: 0.6,
        diffusion: 0.7,
        highpass_in: 0.33,
        lowpass_in: 0.92,
        highpass_out: 0.32,
        lowpass_out: 0.97,
    },
];

/// The firmware's single-wrap of a ring index: one period added below 0, subtracted at or
/// above it.
#[inline]
fn wrap(i: i32, len: i32) -> usize {
    let w = if i < 0 {
        i + len
    } else if len <= i {
        i - len
    } else {
        i
    };
    w as usize
}

/// A short stereo all-pass (FUN_11A06C08; struct 0x48 bytes at audio obj+0x620, +0x668,
/// +0x6B0, delay lines of 2 × 512 words at `*(obj+0x1118) + 0x142000`, `+0x143000`,
/// `+0x144000`). The word at +0x04 and +0x1C..+0x44 are not used by it.
#[derive(Debug, Clone, PartialEq)]
pub struct Diffuser {
    /// Index of the last write (+0x00).
    pub write: i32,
    /// Delay in samples (+0x08).
    pub delay: i32,
    /// The last sample's `v × -gain`, left and right (+0x0C, +0x10).
    pub forward: [Fr32; 2],
    /// The last sample's `delayed × gain`, left and right (+0x14, +0x18).
    pub back: [Fr32; 2],
    /// Gain (+0x44).
    pub gain: Fr32,
    /// Left and right delay lines.
    pub line: Box<[[Fr32; DIFFUSER_LEN]; 2]>,
}

impl Diffuser {
    /// FUN_11A06BE0 then FUN_11A06CEA(0, `delay`): everything zero but the delay.
    pub fn new(delay: i32) -> Self {
        Self {
            write: 0,
            delay,
            forward: [0; 2],
            back: [0; 2],
            gain: 0,
            line: Box::new([[0; DIFFUSER_LEN]; 2]),
        }
    }

    /// FUN_11A06C08 on one block in place. Per sample: `d` read `delay` behind the write index,
    /// `v = x + g d` written one past it, `y = d - g v`.
    pub fn process(&mut self, l: &mut [Fr32; BLOCK], r: &mut [Fr32; BLOCK]) {
        let g = self.gain;
        let len = DIFFUSER_LEN as i32;
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            let at = wrap(self.write - self.delay, len);
            let (dl, dr) = (self.line[0][at], self.line[1][at]);
            self.back = [mul_fr_t(dl, g), mul_fr_t(dr, g)];
            let vl = add_sat(self.back[0], *xl);
            let vr = add_sat(self.back[1], *xr);
            // `(write + 1) & 0x1FF`, sign-extended when the sum is negative: C's remainder.
            self.write = (self.write + 1) % len;
            let w = self.write as usize;
            self.line[0][w] = vl;
            self.line[1][w] = vr;
            let ng = g.wrapping_neg();
            self.forward = [mul_fr_t(vl, ng), mul_fr_t(vr, ng)];
            *xl = add_sat(dl, self.forward[0]);
            *xr = add_sat(dr, self.forward[1]);
        }
    }
}

/// A long stereo all-pass whose delay can change (FUN_11A060C2; struct 0x11C bytes at audio
/// obj+0x1780 + 0x11C·i, rings at `*(obj+0x1118) + 0x40000·i` (left) and `+ 0x20000` (right)).
/// The struct belongs to a general delay type; the fields only its other methods use are not
/// modelled (chain-reverb.md §4).
#[derive(Debug, Clone, PartialEq)]
pub struct Allpass {
    /// A byte the reverb clears every block on the first instance (+0x90; no reader found).
    pub flag: u8,
    /// Gain (+0xB0).
    pub gain: Fr32,
    /// `max(step, 1)` of the last resize (+0xD4; not read here).
    pub resize_step: i32,
    /// The last resize's change of the right delay in 1/256 samples over 10000, absolute
    /// (+0xEC; not read here).
    pub resize_change: i32,
    /// Current delays, left and right, in samples (+0xFC, +0x100).
    pub delay: [i32; 2],
    /// Delays being faded to (+0x108, +0x10C). The fade reads the right channel's new tap from
    /// the left ring at the left channel's new delay (as the firmware does).
    pub next_delay: [i32; 2],
    /// Write index, 0..0x7FFF (+0x114).
    pub write: i32,
    /// Cross-fade position (1.31): below [`XFADE_DONE`] the output fades from the current taps
    /// to the new ones (+0x118).
    pub xfade: Fr32,
    /// Left and right rings.
    pub line: Box<[[Fr32; ALLPASS_LEN]; 2]>,
}

impl Default for Allpass {
    fn default() -> Self {
        Self::new()
    }
}

impl Allpass {
    /// FUN_11A06A64's state (delays 500, everything else here zero) with gain 0 (the audio
    /// constructor).
    pub fn new() -> Self {
        let line = vec![[0; ALLPASS_LEN]; 2].into_boxed_slice();
        Self {
            flag: 0,
            gain: 0,
            resize_step: 0,
            resize_change: 0,
            delay: [500, 500],
            next_delay: [0, 0],
            write: 0,
            xfade: 0,
            line: line.try_into().expect("two rings"),
        }
    }

    /// FUN_11A060C2 on one block in place. Per sample: `d` read `delay` behind the write index
    /// (cross-faded toward the new delay), `v = x + g d` written at the index, `y = d - g v`.
    /// Returns the last sample's `g d` (left, right), which the firmware leaves in the globals
    /// 0x119032B4 / 0x119032B8.
    pub fn process(&mut self, l: &mut [Fr32; BLOCK], r: &mut [Fr32; BLOCK]) -> [Fr32; 2] {
        let g = self.gain;
        let ng = g.wrapping_neg();
        let next = self.next_delay;
        let len = ALLPASS_LEN as i32;
        let mut back = [0; 2];
        for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
            let mut dl = self.line[0][wrap(self.write - self.delay[0], len)];
            let mut dr = self.line[1][wrap(self.write - self.delay[1], len)];
            if self.xfade < XFADE_DONE {
                let x = self.xfade;
                let keep = add_sat(x.wrapping_neg(), i32::MAX);
                let new_tap = self.line[0][wrap(self.write - next[0], len)];
                dl = add_sat(mul_fr_t(new_tap, x), mul_fr_t(dl, keep));
                dr = add_sat(mul_fr_t(new_tap, x), mul_fr_t(dr, keep));
                self.xfade = add_sat(x, XFADE_STEP);
                if XFADE_DONE <= self.xfade {
                    self.delay = next;
                }
            }
            back = [mul_fr_t(dl, g), mul_fr_t(dr, g)];
            let vl = add_sat(*xl, back[0]);
            let vr = add_sat(*xr, back[1]);
            let w = self.write as usize;
            self.line[0][w] = vl;
            self.line[1][w] = vr;
            *xl = add_sat(dl, mul_fr_t(vl, ng));
            *xr = add_sat(dr, mul_fr_t(vr, ng));
            self.write += 1;
            if self.write as u32 >= ALLPASS_LEN as u32 {
                self.write = 0;
            }
        }
        back
    }

    /// One instance's part of FUN_11A0253C: new delays `left`, `right`, cross-fade restarted.
    fn resize(&mut self, left: i32, right: i32) {
        self.next_delay = [left, right];
        self.xfade = 0;
        self.resize_change = resize_change(right, self.delay[1]);
        self.resize_step = self.resize_change.max(1);
    }
}

/// `|min(new·256 - old·256, 0x7FFF00) / 10000|` (division truncating toward zero).
fn resize_change(new: i32, old: i32) -> i32 {
    let diff = new
        .wrapping_shl(8)
        .wrapping_sub(old.wrapping_shl(8))
        .min(MAX_DELAY << 8);
    (diff / RESIZE_DIVISOR).wrapping_abs()
}

/// The mode-change fades' positions (audio obj+0x3C..+0x4C, floats 0..=their top): the input
/// gain (top 0.5), the output gain (1), the feedback (the mode's send scale), the diffusion (the
/// mode's diffusion) and the filters' tone factor (1, multiplying both filters' settings).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fades {
    pub input: f32,
    pub output: f32,
    pub send: f32,
    pub diffusion: f32,
    pub tone: f32,
}

/// The reverb's state (chain-reverb.md §3 has the field map).
#[derive(Debug, Clone, PartialEq)]
pub struct Reverb {
    /// The loop's output of the last block, left and right (obj+0xD4C, +0xD8C).
    pub tank: [[Fr32; BLOCK]; 2],
    /// The loop's pitch modulation (obj+0x42C; line at `*(obj+0x1118) + 0x141000`).
    pub pitch_mod: PitchMod,
    /// Band filters before and after the all-passes (obj+0x154C, +0x1588).
    pub filters: [BandFilter; 2],
    pub diffusers: [Diffuser; 3],
    pub allpasses: [Allpass; 4],
    /// The last all-pass's last `g d`, left and right (globals 0x119032B4 / 0x119032B8; no
    /// other reader).
    pub allpass_back: [Fr32; 2],
    pub fades: Fades,
    /// [`Self::set_mode`] has run (byte obj+0xAC; no reader found).
    pub mode_set: bool,
    /// A fade out is in progress; cleared by [`Self::fade_out`] at zero (byte obj+0x229, set by
    /// the control layer).
    pub fading_out: bool,
    /// Set by the control layer before the fade in; cleared by [`Self::fade_in`] when complete
    /// (byte obj+0x22A).
    pub fade_in_pending: bool,
    /// The fade in has completed (byte obj+0x230; the control layer clears it).
    pub faded_in: bool,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Reverb {
    /// The state the audio constructor FUN_11A03D6A leaves (with the delay memory zero):
    /// mode 3's settings from FUN_11A02B68, then the pitch modulation at depth 0.5 and rate
    /// 0.08, the filters at high-pass 0.33 / low-pass 0.92 and 0.33 / 1, gains and fades 0.
    /// Allocates every delay line (about 1 MB).
    pub fn new() -> Self {
        let mut r = Self {
            tank: [[0; BLOCK]; 2],
            pitch_mod: PitchMod::new(),
            filters: [BandFilter::new(), BandFilter::new()],
            diffusers: DIFFUSER_DELAYS.map(Diffuser::new),
            allpasses: std::array::from_fn(|_| Allpass::new()),
            allpass_back: [0; 2],
            fades: Fades::default(),
            mode_set: false,
            fading_out: false,
            fade_in_pending: false,
            faded_in: false,
        };
        r.apply_mode(3);
        r.pitch_mod.set_depth(0.5);
        r.pitch_mod.set_rate_linear(0.08);
        r.filters[0].set_highpass(0.33);
        r.filters[0].set_lowpass(0.92);
        r.filters[1].set_highpass(0.33);
        r.filters[1].set_lowpass(1.0);
        r
    }

    /// FUN_11A02C94 on one block. `l`, `r`: the effect signal (unchanged); `feedback`: the
    /// gain block's reverb-send ramp (obj+0x1C7C); `input_gain`, `output_gain`: the reverb
    /// parameter smoothers' values (obj+0x1600, +0x1608); `level`: the Space reverb ramp
    /// (obj+0x1BFC). Returns the reverb's output (obj+0xBCC, +0xC0C), which the main process adds
    /// to the effect signal after scaling that by the Space dry level.
    pub fn process(
        &mut self,
        l: &[Fr32; BLOCK],
        r: &[Fr32; BLOCK],
        feedback: &[Fr32; BLOCK],
        input_gain: Fr32,
        output_gain: Fr32,
        level: &[Fr32; BLOCK],
    ) -> ([Fr32; BLOCK], [Fr32; BLOCK]) {
        let [tl, tr] = &mut self.tank;
        for i in 0..BLOCK {
            tl[i] = mul_fr_t(tl[i], feedback[i]);
            tr[i] = mul_fr_t(tr[i], feedback[i]);
        }
        for i in 0..BLOCK {
            tl[i] = add_sat(mul_fr_t(l[i], input_gain), tl[i]);
            tr[i] = add_sat(mul_fr_t(r[i], input_gain), tr[i]);
        }
        self.pitch_mod.process(tl, tr);
        self.filters[0].process(tl, tr);
        self.allpasses[0].flag = 0;
        for d in &mut self.diffusers {
            d.process(tl, tr);
        }
        for a in &mut self.allpasses {
            self.allpass_back = a.process(tl, tr);
        }
        self.filters[1].process(tl, tr);
        let mut out = ([0; BLOCK], [0; BLOCK]);
        for (o, t) in [(&mut out.0, &*tl), (&mut out.1, &*tr)] {
            vecvmlt_fr32(t, level, o);
            let x = *o;
            vecsmlt_fr32(&x, output_gain, o);
            let x = *o;
            vecvadd_fr32(&x, &x, o);
        }
        out
    }

    /// FUN_11A02B68: mode `mode` (0..=3; panics above): its modulation, its filters' high-pass
    /// settings and, in the gains, the mode and the room size (applied by the next gain block
    /// through [`Self::resize`]).
    pub fn set_mode(&mut self, mode: u8, gains: &mut Gains) {
        gains.reverb_mode = mode;
        gains.reverb_size = MODES[usize::from(mode)].size;
        self.apply_mode(mode);
    }

    fn apply_mode(&mut self, mode: u8) {
        let m = &MODES[usize::from(mode)];
        self.pitch_mod.set_depth(m.depth);
        self.pitch_mod.set_rate_linear(m.rate);
        self.filters[0].set_highpass(m.highpass_in);
        self.filters[1].set_highpass(m.highpass_out);
        self.mode_set = true;
    }

    /// FUN_11A0253C: the room size `size` (a mode's [`Mode::size`]). Each long all-pass fades to
    /// `min(trunc(size / 1341 × tap), 0x7FFF)` samples per channel ([`ALLPASS_TAPS`]).
    pub fn resize(&mut self, size: f32) {
        let unit = size / SIZE_UNIT;
        let delay = |tap: f32| f2i(unit * tap).min(MAX_DELAY);
        for (a, &(tl, tr)) in self.allpasses.iter_mut().zip(&ALLPASS_TAPS) {
            a.resize(delay(tl), delay(tr));
        }
    }

    /// FUN_11A045C4: one fade-out step of `step`. The input and output gains restart from the
    /// smoothers' current values; each fade falls by `step` and stops at 0 (a negative position,
    /// and one that is negative or NaN to begin with, becomes +0). Hands the result on: the
    /// smoothers' targets, the feedback (`send × send_scale`) and the filters (their settings
    /// times `tone`). All four at ±0 clears [`Self::fading_out`].
    pub fn fade_out(&mut self, step: f32, gains: &mut Gains) {
        let falls = |x: f32, valid: bool| {
            if !valid {
                return 0.0;
            }
            let y = x - step;
            if negative_bits(y) {
                0.0
            } else {
                y
            }
        };
        // `+0..=+inf` or `-0`: the inline test before each of the first three.
        let usable = |x: f32| {
            let b = x.to_bits();
            b == 0x8000_0000 || (b as i32) <= 0x7F80_0000 && b >> 31 == 0
        };
        let positive = |x: f32| x.to_bits() != 0 && usable(x) && x.to_bits() >> 31 == 0;
        let f = &mut self.fades;
        f.input = falls(fr32_to_f(gains.reverb_params[0].value), usable(f.input));
        f.output = falls(fr32_to_f(gains.reverb_params[1].value), usable(f.output));
        f.send = falls(f.send, usable(f.send));
        // The tone fade only steps down from a positive value.
        f.tone = falls(f.tone, positive(f.tone));
        let m = MODES[usize::from(gains.reverb_mode)];
        gains.reverb_params[0].target = f_to_fr32(f.input);
        gains.reverb_params[1].target = f_to_fr32(f.output);
        gains.set_reverb_send(m.send_scale * f.send);
        self.set_tone(&m);
        let f = &self.fades;
        if [f.input, f.output, f.send, f.tone]
            .iter()
            .all(|x| x.to_bits() & 0x7FFF_FFFF == 0)
        {
            self.fading_out = false;
        }
    }

    /// FUN_11A047EA: one fade-in step of `step`. Each fade rises by `step` to its top (input 0.5,
    /// feedback and diffusion to the mode's values; the output once feedback, tone and diffusion
    /// are there; the tone once the feedback is there), then is handed on: the smoothers'
    /// targets, the feedback (`send`), the diffusers' gains (0.7 × diffusion), the long
    /// all-passes' gains (diffusion) and the filters. When every fade is at its top:
    /// `gains.reverb_ready`, [`Self::faded_in`] set and [`Self::fade_in_pending`] cleared.
    pub fn fade_in(&mut self, step: f32, gains: &mut Gains) {
        let rise = |x: f32, top: f32| {
            if x < top {
                let y = step + x;
                if top < y {
                    top
                } else {
                    y
                }
            } else {
                top
            }
        };
        let m = MODES[usize::from(gains.reverb_mode)];
        let f = &mut self.fades;
        f.input = rise(f.input, 0.5);
        if m.send_scale == f.send
            && f.tone.to_bits() == 1.0f32.to_bits()
            && m.diffusion == f.diffusion
        {
            f.output = rise(f.output, 1.0);
        }
        f.send = rise(f.send, m.send_scale);
        f.diffusion = rise(f.diffusion, m.diffusion);
        for d in &mut self.diffusers {
            d.gain = f_to_fr32(f.diffusion * DIFFUSER_SCALE);
        }
        if m.send_scale == f.send {
            f.tone = rise(f.tone, 1.0);
        }
        gains.reverb_params[0].target = f_to_fr32(f.input);
        gains.reverb_params[1].target = f_to_fr32(f.output);
        gains.set_reverb_send(f.send);
        let g = f_to_fr32(f.diffusion);
        for a in &mut self.allpasses {
            a.gain = g;
        }
        self.set_tone(&m);
        let f = &self.fades;
        if f.input.to_bits() == 0.5f32.to_bits()
            && f.output.to_bits() == 1.0f32.to_bits()
            && f.send == m.send_scale
            && f.tone.to_bits() == 1.0f32.to_bits()
            && f.diffusion == m.diffusion
        {
            gains.reverb_ready = true;
            self.faded_in = true;
            self.fade_in_pending = false;
        }
    }

    /// Both filters at the mode's settings times the tone fade (low-pass, then high-pass).
    fn set_tone(&mut self, m: &Mode) {
        let t = self.fades.tone;
        self.filters[0].set_lowpass(m.lowpass_in * t);
        self.filters[0].set_highpass(m.highpass_in * t);
        self.filters[1].set_lowpass(t * m.lowpass_out);
        self.filters[1].set_highpass(m.highpass_out * t);
    }

    /// The control tick's rule for the reverb's modulation (inline in FUN_080DED5C,
    /// 0x080DEE34-0x080DEE86): while the reverb's depth and the applied Mod depth `applied`
    /// (app+0x4B24) are both positive numbers, the reverb's depth is set to 0; once `applied` is
    /// ±0, the depth of mode `mode` (the gains' reverb mode) is restored when it differs.
    pub fn follow_mod_depth(&mut self, applied: f32, mode: u8) {
        let positive = |x: f32| {
            let b = x.to_bits();
            b != 0 && (b as i32) <= 0x7F80_0000 && b >> 31 == 0
        };
        let depth = self.pitch_mod.depth;
        if positive(depth) && positive(applied) {
            self.pitch_mod.set_depth(0.0);
        } else if applied.to_bits() & 0x7FFF_FFFF == 0 {
            let d = MODES[usize::from(mode)].depth;
            if d != depth {
                self.pitch_mod.set_depth(d);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossfade_constants() {
        assert_eq!(XFADE_STEP, 0x0010_624E);
        assert_eq!(XFADE_DONE, 0x7FFC_B924);
    }

    #[test]
    fn resize_change_is_the_firmware_magic_division() {
        // 0x68DB8BAD / 2^44 with the sign correction, as FUN_11A0253C computes it.
        let magic = |x: i32| {
            let hi = ((x as i64 * 0x68DB_8BAD) >> 32) as i32;
            (hi >> 12) - (x >> 31)
        };
        for x in (-0x7FFF00..=0x7FFF00)
            .step_by(997)
            .chain([-1, 0, 1, 9999, 10000, -10000])
        {
            assert_eq!(x / RESIZE_DIVISOR, magic(x), "{x}");
        }
    }

    #[test]
    fn resize_sets_the_delays_of_the_room() {
        let mut r = Reverb::new();
        r.resize(32767.0);
        let d: Vec<[i32; 2]> = r.allpasses.iter().map(|a| a.next_delay).collect();
        assert_eq!(
            d,
            [[5131, 5131], [3885, 3885], [13756, 13732], [9993, 10018]]
        );
        assert!(r.allpasses.iter().all(|a| a.xfade == 0));
    }

    #[test]
    fn crossfade_ends_after_2000_samples() {
        let mut a = Allpass::new();
        a.resize(100, 200);
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        for _ in 0..124 {
            a.process(&mut l, &mut r);
        }
        assert_eq!(a.delay, [500, 500], "1984 samples: still fading");
        a.process(&mut l, &mut r);
        assert_eq!(a.delay, [100, 200]);
    }

    #[test]
    fn diffuser_is_an_allpass_with_its_delay() {
        // An impulse comes out as -g at once and (1 - g^2) one sample after the delay.
        let mut d = Diffuser::new(37);
        d.gain = 0x4000_0000;
        let mut out = Vec::new();
        for b in 0..4 {
            let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
            if b == 0 {
                l[0] = 0x4000_0000;
            }
            d.process(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        assert_eq!(out[0], -0x2000_0000);
        assert_eq!(out[38], 0x3000_0000);
        assert!(out[1..38].iter().all(|&x| x == 0));
    }

    #[test]
    fn send_scales_agree_with_the_gains() {
        assert_eq!(
            MODES.map(|m| m.send_scale),
            crate::chain::gains::REVERB_SEND_SCALE
        );
    }
}

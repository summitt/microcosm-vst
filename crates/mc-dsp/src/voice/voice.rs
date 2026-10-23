//! One grain voice (0x748 bytes in the firmware, 12 of them at engine+0x1F0), its trigger
//! FUN_080B8C68 (spec: `re/findings/voice-trigger.md`) and its render FUN_080B93DC (spec:
//! `re/findings/voice-render.md`), with the record buffer and the edge-fade tables the render
//! reads.
//!
//! The trigger starts a grain: it latches the requested length, direction, speed and window,
//! picks where in the record buffer the grain starts (the write point, an onset from the
//! engine's onset history, or a fixed position), derives the repeat interval and the pan, and
//! resets the per-grain counters the render advances.
//!
//! The render produces one 16-sample block of the voice: it reads the record buffer at the
//! grain's position (interpolating at fractional rates, cross-fading the loop's end into its
//! start), applies the edge fades, the bit-crusher, the voice's filter, the window shape and the
//! pan gains, and re-triggers or ends the grain when it runs out.
//!
//! Only the fields the trigger or the render reads or writes are modelled.

use crate::chain::lowpass::ResonantFilter;
use crate::fixed::{abs_sat, acc_add_sat, acc_neg_sat, acc_sub_sat, add_sat, mul_fr_t, Fr32};
use crate::rom::{
    accum_div, cos_fr32, f2i, f2u, f_to_fr32, floorf, fr32_to_f, gen_window, i2f, i_mod, sin_fr32,
    u2f, u_mod, vecsmlt_fr32, vecvmlt_fr32, Accum,
};

use super::rng::Rng;
use super::window::{window_block, WindowShape};

/// Samples in the circular record buffer.
pub const RECORD_LEN: i32 = 0x18_0000;
/// The sample clock wraps here (30 min at 48 kHz).
pub const CLOCK_WRAP: i32 = 86_400_000;
/// A grain length above [`RECORD_LEN`] is replaced by this.
const DEFAULT_LEN: u32 = 12_000;
/// Shortest randomised grain length (the low bound of the random-length draw).
const RANDOM_LEN_MIN: i32 = 1_200;
/// Grain lengths at 4x and 2x speed are doubled until they reach these.
const MIN_LEN_4X: u32 = 0x2580;
const MIN_LEN_2X: u32 = 0x12C0;
/// Start offset of a forward grain (samples behind the start position).
const START_OFFSET: i32 = 0x10;
/// Edge fades: lengths of the long and the short fade (render, Task 11).
const FADE_LONG: u32 = 400;
const FADE_SHORT: u32 = 200;
/// The repeat interval's floor (modes 5 and 6) and ceiling.
const MIN_INTERVAL: i32 = 300;
const MAX_INTERVAL: u32 = 0x17_FFF0;
/// Onset slot meaning "none" that the trigger refuses even when its flag reads valid.
const ONSET_NONE: u32 = 0x473;
/// Rate cap for rates above 1.0 (global 0x1190331C, set by FUN_080BFE14).
pub const FAST_RATE_CAP: Fr32 = 0x6000_0000;
/// Playback rates in 9.31, latched by speed modes 0-3 (table 0x11B00C98).
pub const SPEED_RATES: [Accum; 4] = [1 << 31, 1 << 32, 1 << 33, 1 << 30];
const RATE_ONE: Accum = 1 << 31;
const RATE_TWO: Accum = 1 << 32;
/// The length helper's bounds: halve above, double below.
const SYNC_LEN_MAX: f32 = 393_216.0;
const SYNC_LEN_MIN: f32 = 1_200.0;
/// Speed mode for fractional rates.
const SPEED_FRACTIONAL: u32 = 4;
/// The centre pan position.
const CENTRE: f32 = 0.5;
/// Samples per block.
const BLOCK: usize = 16;
/// The fractional-rate glide: a rate change is spread over this many samples' worth of steps
/// (`|target - rate| / 15.0`, the 9.31 constant 0x11B00CD0).
pub const RATE_GLIDE_STEPS: Accum = 15 << 31;
/// The live path's cross-fade step from the old to the new delay (about 143 samples).
const LIVE_FADE_STEP: Fr32 = 0xE5_6042;
/// Kaiser parameter of both edge-fade windows (binary64 15.0 at 0x11B00CF8 / 0x11B00D00).
const FADE_BETA: f64 = 15.0;
/// Edge-fade lengths: the loop cross-fade (half of an 800-point window) and the grain's fade-in
/// and fade-out (halves of a 400-point window).
const LOOP_FADE_LEN: usize = 400;
const GRAIN_FADE_LEN: usize = 200;
/// The word after the fade-out table (0x080040D4, set once at start-up by FUN_080DDC5C), which
/// the fade-out reads as its entry 200.
const FADE_OUT_PAST_END: Fr32 = 0x3_46DC;
/// Envelope stages (voice+0xA0).
const STAGE_FADE_IN: u32 = 0;
const STAGE_SUSTAIN: u32 = 1;
const STAGE_FADE_OUT: u32 = 2;
const STAGE_IDLE: u32 = 3;
/// Voice states (voice+0x274).
const STATE_PENDING: u32 = 0;
const STATE_PLAYING: u32 = 1;
const STATE_ONE_SHOT_LAST: u32 = 2;
const STATE_ONE_SHOT: u32 = 3;
const STATE_DONE: u32 = 4;

/// The record buffer (Plan 3 Task 11): 0x180000 samples per channel, circular, written by the
/// engine (Task 12) and read by the voices. In the firmware it is one block of DDR (engine+0x78,
/// copied into each voice at +0x36C): channel `left` at the start, `right` 0x600000 bytes
/// (0x180000 words) after it. `left` holds the first half (words 0..15) of the engine's input
/// block and feeds the voices' `out_l`.
pub struct RecordBuffer {
    left: Box<[Fr32]>,
    right: Box<[Fr32]>,
}

impl Default for RecordBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RecordBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordBuffer").finish_non_exhaustive()
    }
}

impl RecordBuffer {
    /// A silent buffer (allocated zeroed on the heap, once).
    pub fn new() -> Self {
        let n = RECORD_LEN as usize;
        RecordBuffer {
            left: vec![0; n].into_boxed_slice(),
            right: vec![0; n].into_boxed_slice(),
        }
    }

    /// Index of position `pos`. The firmware wraps positions once into `0..0x180000` before
    /// reading; one that is still outside after that reads memory next to the buffer, which is
    /// not modelled: here it wraps again (re/findings/voice-render.md §7).
    fn index(pos: i32) -> usize {
        pos.rem_euclid(RECORD_LEN) as usize
    }

    /// The left and right samples at `pos`.
    pub fn read(&self, pos: i32) -> (Fr32, Fr32) {
        let i = Self::index(pos);
        (self.left[i], self.right[i])
    }

    /// Stores one sample pair at `pos`.
    pub fn write(&mut self, pos: i32, l: Fr32, r: Fr32) {
        let i = Self::index(pos);
        self.left[i] = l;
        self.right[i] = r;
    }

    /// Stores a block at `pos..pos + 16` (wrapping at the end of the buffer).
    pub fn write_block(&mut self, pos: i32, l: &[Fr32; BLOCK], r: &[Fr32; BLOCK]) {
        for (i, (&a, &b)) in l.iter().zip(r).enumerate() {
            self.write(pos.wrapping_add(i as i32), a, b);
        }
    }
}

/// The grain edge-fade tables (built by the engine constructor FUN_080BFB52 with the ROM's
/// window generator, `rom::gen_window`, Kaiser beta 15; re/findings/voice-render.md §5): the
/// rising and falling halves of an 800-point window (the loop cross-fade) and of a 400-point
/// window (the grain's fade-in and fade-out). One set serves all voices.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeFades {
    /// 0x08002194: rising half of the 800-point window (the loop start fading in).
    pub loop_in: [Fr32; LOOP_FADE_LEN],
    /// 0x080027D4: falling half (the loop end fading out).
    pub loop_out: [Fr32; LOOP_FADE_LEN],
    /// 0x08003A94: rising half of the 400-point window (grain fade-in).
    pub fade_in: [Fr32; GRAIN_FADE_LEN],
    /// 0x08003DB4: falling half (grain fade-out), plus the word after it, which the fade-out can
    /// read as entry 200.
    pub fade_out: [Fr32; GRAIN_FADE_LEN + 1],
}

impl Default for EdgeFades {
    fn default() -> Self {
        Self::new()
    }
}

impl EdgeFades {
    /// The tables as the engine constructor leaves them.
    pub fn new() -> Self {
        let mut long = vec![0; 2 * LOOP_FADE_LEN];
        gen_window(&mut long, FADE_BETA, 1, 2 * LOOP_FADE_LEN);
        let mut short = vec![0; 2 * GRAIN_FADE_LEN];
        gen_window(&mut short, FADE_BETA, 1, 2 * GRAIN_FADE_LEN);
        EdgeFades {
            loop_in: std::array::from_fn(|i| long[i]),
            loop_out: std::array::from_fn(|i| long[LOOP_FADE_LEN + i]),
            fade_in: std::array::from_fn(|i| short[i]),
            fade_out: std::array::from_fn(|i| {
                short
                    .get(GRAIN_FADE_LEN + i)
                    .copied()
                    .unwrap_or(FADE_OUT_PAST_END)
            }),
        }
    }
}

/// What the render reads besides the voice and the record buffer (the engine is Task 12).
#[derive(Debug, Clone, Copy)]
pub struct RenderCtx<'a> {
    /// The trigger's context: the record write position (the render's second argument), the
    /// clock and hold deadline the render's hold latch reads too. Its `restart` is ignored: the
    /// render always triggers with restart.
    pub trigger: TriggerCtx<'a>,
    /// Envelope decrement per sample while a grain is released (global 0x11903344, written by
    /// the release setters FUN_080BA556/582/5D2/5FC: 0 or `f_to_fr32(1 / (48 t))`).
    pub release_step: Fr32,
    pub fades: &'a EdgeFades,
}

/// The engine's onset history (engine+0x595C..+0x5AFC): 32 slots, each the record position of
/// an onset, its age in samples, the clock when it happened and whether it is still valid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnsetHistory {
    pub pos: [i32; 32],
    pub age: [u32; 32],
    pub time: [u32; 32],
    pub valid: [u8; 32],
}

/// Engine-level values the trigger reads (the engine itself is Task 12).
#[derive(Debug, Clone, Copy)]
pub struct TriggerCtx<'a> {
    /// The record buffer's write position (the render's second argument).
    pub write_pos: i32,
    /// Restart the grain at `write_pos` (the trigger's third argument).
    pub restart: bool,
    /// The sample clock (0x11B00968), `0..CLOCK_WRAP`.
    pub clock: u32,
    /// Voices in the engine (engine+0x180), the pan spread's denominator.
    pub voice_count: i32,
    /// Upper bound of random grain lengths in samples (float, engine+0x1A0).
    pub random_len_max: f32,
    /// Until the clock passes this (engine+0x1E8, set when the Hold switch changes), the
    /// trigger re-latches the hold state.
    pub hold_settle_until: u32,
    /// Tempo-derived lengths in samples for divisions 0-11 (engine+0x5FDC, floats).
    pub tempo_lengths: &'a [f32; 12],
    pub onsets: &'a OnsetHistory,
}

impl TriggerCtx<'_> {
    /// FUN_080B7ADE: the tempo length for division `i`, 0.0 outside 0..12 (the firmware
    /// compares signed; a negative index would read before the table and is not modelled).
    fn tempo_length(&self, i: i32) -> f32 {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.tempo_lengths.get(i))
            .copied()
            .unwrap_or(0.0)
    }
}

/// The fields of a grain voice that the trigger reads or writes, named after the field map in
/// `re/findings/voice-trigger.md` §3 (voice offset in brackets).
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// Read direction per sample: 1 forward, -1 reverse [+0x000].
    pub dir_step: i32,
    /// Samples advanced per output sample: 1, 2 or 4 [+0x004].
    pub speed_step: i32,
    /// Where the grain starts relative to `start`: 16 forward, `len` at 2x/4x, `len - 1`
    /// reversed [+0x008].
    pub start_offset: i32,
    /// Live path: the delay behind the write position being played, and the cross-fade
    /// (0..1, 1 = done) toward `interval_max` as the new delay [+0x014, +0x01C].
    pub live_delay: i32,
    pub live_fade: Fr32,
    /// Grain length when the hold state was latched [+0x024].
    pub hold_len: u32,
    /// Live path: the sample pair played (cross-faded) and the pair at the new delay
    /// [+0x02C, +0x030, +0x034, +0x038].
    pub live_l: Fr32,
    pub live_r: Fr32,
    pub live_new_l: Fr32,
    pub live_new_r: Fr32,
    /// Bit-crusher on (non-zero) [+0x03C] and its held sample pair [+0x040, +0x044].
    pub crush_on: u8,
    pub crush_l: Fr32,
    pub crush_r: Fr32,
    /// Pan mode: 0 random, 1 centre, 2 spread, 3 alternating around the centre, 4 alternating
    /// from the edges [+0x048].
    pub pan_mode: u32,
    /// The grain's current sample pair (interpolated, then cross-faded at the loop end)
    /// [+0x04C, +0x050], and the loop-start pair it cross-fades with [+0x054, +0x058].
    pub sample_l: Fr32,
    pub sample_r: Fr32,
    pub loop_l: Fr32,
    pub loop_r: Fr32,
    /// Grain envelope value (render) [+0x05C].
    pub env: Fr32,
    /// The block's envelope values [+0x060], multiplied into the output.
    pub env_block: [Fr32; BLOCK],
    /// Envelope stage: 0 fade-in, 1 sustain, 2 fade-out, 3 idle [+0x0A0].
    pub env_stage: u32,
    /// The block's window phases, turned into the window in place [+0x0B0].
    pub phase_block: [Fr32; BLOCK],
    /// Cleared at every render [+0x0F0].
    pub unk_0f0: u32,
    /// First record position the grain reads [+0x0F8].
    pub read_start: i32,
    /// Window phase increment per sample: `1 / (len (lag + 1))` [+0x0FC].
    pub phase_inc: Fr32,
    /// Window phase [+0x100].
    pub phase: Fr32,
    /// Cleared when a grain ends [+0x110].
    pub unk_110: u32,
    /// Centre the pan whatever the mode (== 1) [+0x128].
    pub pan_centred: u32,
    /// Pan position 0..1 [+0x12C] and its equal-power gains `sin`, `cos` of `pi/2 pan`
    /// [+0x130, +0x134].
    pub pan: f32,
    pub gain_l: Fr32,
    pub gain_r: Fr32,
    /// Grain length in samples, latched from `len_req` [+0x138].
    pub len: u32,
    /// The interpolation fraction of the current sample (the low word of `frac_pos`) [+0x13C],
    /// and a word zeroed with it [+0x140].
    pub frac_pos_copy: u32,
    pub unk_140: u32,
    /// Fractional part of the tempo-synced length [+0x148].
    pub len_frac: Fr32,
    /// Fractional read position (9.31, render) [+0x154, byte +0x158].
    pub frac_pos: Accum,
    /// Bit-crusher: clip level (0 = no clipping) [+0x168], left shift after clipping
    /// [+0x16C], hold period in samples [+0x170] and the requested period [+0x174].
    pub crush_limit: Fr32,
    pub crush_shift: u32,
    pub crush_period: i32,
    pub crush_period_req: i32,
    /// Bit-crush hold counter (render) [+0x178].
    pub crush_count: u32,
    /// Tempo-synced length as a float [+0x17C].
    pub len_f: f32,
    /// Requested grain length [+0x184].
    pub len_req: u32,
    /// `len / 2` [+0x188].
    pub half_len: u32,
    /// Tempo division of the synced length, and the range it is drawn from [+0x190..+0x198].
    pub sync_div: u32,
    pub sync_div_min: i32,
    pub sync_div_max: i32,
    /// Copy of `start` taken by the trigger [+0x19C].
    pub start_copy: i32,
    /// Grain start position in the record buffer [+0x1A4].
    pub start: i32,
    /// Fixed start position and its clock time, onset mode 5 [+0x1A8, +0x1AC].
    pub fixed_start: i32,
    pub fixed_time: u32,
    /// Sample index within the grain (render) [+0x1B0].
    pub step_index: i32,
    /// Cleared by the trigger when not held (render) [+0x1C0].
    pub unk_1c0: u32,
    /// Repeat interval in samples and its maximum [+0x1C8, +0x1CC].
    pub interval: u32,
    pub interval_max: u32,
    /// Tempo division and multiplier of the clocked interval modes [+0x1D0, +0x1D4].
    pub clock_div: i32,
    pub clock_mult: i32,
    /// Interval mode: 3 random, 5 clocked, 6 clocked x random; others keep the maximum
    /// [+0x1D8].
    pub interval_mode: u32,
    /// Hold state latched / requested [+0x1DC, +0x1DD].
    pub hold: u8,
    pub hold_req: u8,
    /// Write position, counter and start position latched with the hold state
    /// [+0x1E0, +0x1E4, +0x1E8].
    pub hold_pos: i32,
    pub hold_count: u32,
    pub hold_start: i32,
    /// Draw the onset lag at random (== 1) [+0x1EC]; lag in use [+0x1ED]; requested
    /// [+0x1EE].
    pub random_lag: u8,
    pub lag: u8,
    pub lag_req: u8,
    /// Grain repeats so far (render); the trigger seeds it from the lag [+0x1F0].
    pub repeat_count: u32,
    /// Random length 1200..`random_len_max` (== 1) [+0x1F8]; tempo-synced length (== 1)
    /// [+0x1F9].
    pub random_len: u8,
    pub sync_len: u8,
    /// Trigger mode 0-3 [+0x204].
    pub trigger_mode: u32,
    /// Record positions of the next and the current sample [+0x254, +0x258], and of the loop
    /// start's pair [+0x25C, +0x260].
    pub read_next: i32,
    pub read_pos: i32,
    pub loop_next: i32,
    pub loop_pos: i32,
    /// An extra offset back from `start` [+0x268] and the copy taken each sample [+0x264].
    pub read_offset_now: i32,
    pub read_offset: i32,
    /// Voice state: 0 trigger pending, 1 playing, 3 one-shot, 4 done [+0x274].
    pub state: u32,
    /// Force the flat window (== 1) [+0x278].
    pub no_window: u8,
    /// Voice index 0-11 [+0x27A].
    pub index: u8,
    /// Non-zero: the tempo resync FUN_080BF058 leaves this voice's length alone [+0x280].
    pub tempo_free: u32,
    /// Cleared by the engine reset; read by other presets' code (not modelled) [+0x284].
    pub unk_284: u8,
    /// Clock at the last trigger [+0x27C].
    pub trigger_time: u32,
    /// Index into the loop cross-fade tables [+0x30C].
    pub xfade_index: u32,
    /// Edge-fade lengths and the positions their fade-outs start [+0x310..+0x31C].
    pub fade_long: u32,
    pub fade_long_end: u32,
    pub fade_short: u32,
    pub fade_short_end: u32,
    /// Start grains at onsets (== 1) [+0x32C]; how (5 = the fixed position) [+0x334].
    pub onset_follow: u8,
    pub onset_mode: u32,
    /// Slots back from the newest onset (onset modes 0 and 4) or the random range (mode 2)
    /// [+0x330].
    pub onset_offset: i32,
    /// The onset slot the last grain started at [+0x338].
    pub onset_used: u32,
    /// Set with `active` by the trigger-mode setter for modes 0 and 2 [+0x34C].
    pub retrigger: u8,
    /// Playing (render) [+0x34D].
    pub active: u8,
    /// Random length in `len_min..=len_max` (== 1) [+0x34E, +0x350, +0x354].
    pub random_len_range: u8,
    pub len_min: i32,
    pub len_max: i32,
    /// The voice's gain [+0x358], its level [+0x360] (0.75 x the level setting) and their
    /// product [+0x35C], the target of the engine's per-voice output gain, which is ramped in
    /// [+0x364] (engine process).
    pub gain: Fr32,
    pub gain_level: Fr32,
    pub level: Fr32,
    pub gain_now: Fr32,
    /// Direction requested / latched: 0 forward, 1 reverse [+0x370, +0x374].
    pub dir_req: u32,
    pub dir: u32,
    /// Speed mode requested / latched: 0 1x, 1 2x, 2 4x, 3 half, 4 fractional [+0x37C,
    /// +0x380].
    pub speed_req: u32,
    pub speed: u32,
    /// The window phase as a float (render) [+0x390].
    pub phase_f: f32,
    /// Set by the trigger [+0x398].
    pub started: u8,
    /// Samples played in the grain (render) [+0x39C].
    pub grain_samples: u32,
    /// The voice's output block, left and right [+0x3A0, +0x3E0].
    pub out_l: [Fr32; BLOCK],
    pub out_r: [Fr32; BLOCK],
    /// Window shape latched / requested (see `window::WindowShape`) [+0x424, +0x428].
    pub window: u32,
    pub window_req: u32,
    /// Releasing (render) [+0x434].
    pub releasing: u8,
    /// The grain started at a valid onset [+0x435].
    pub onset_hit: u8,
    /// Onset slot to start from and that onset's clock time [+0x438, +0x43C].
    pub onset_slot: u32,
    pub onset_time: u32,
    /// The rate in use, gliding toward `rate` in speed mode 4 [+0x448, byte +0x44C].
    pub rate_now: Accum,
    /// Playback rate (9.31) [+0x450, byte +0x454].
    pub rate: Accum,
    /// The rate of each sample of the block [+0x458 + 8i, byte +0x45C + 8i].
    pub rate_block: [Accum; BLOCK],
    /// Per-voice filter on [+0x4DC]; fractional rate on [+0x4DD].
    pub filter_on: u8,
    pub frac_rate: u8,
    /// Written with `frac_rate` (1.0; not read by the engine) [+0x4E0, byte +0x4E4].
    pub rate_init: Accum,
    /// The voice's filter [+0x4EC, 0xEC bytes; `ResonantFilter::process_voice`].
    pub filter: ResonantFilter,
    /// Rate cap (not read by the render) [+0x5B4].
    pub rate_cap: Fr32,
    /// Cleared by the engine reset (not read by the engine) [+0x5D8].
    pub unk_5d8: u8,
    /// Set to 1.0 by the engine reset (inside the object at +0x288; not read by the engine)
    /// [+0x2B0].
    pub unk_2b0: f32,
}

/// `x * (1 - frac) + next * frac` the firmware's way: `inv` is `1 - frac` saturated, both
/// products truncate and the sum saturates.
fn lerp(x: Fr32, next: Fr32, frac: Fr32, inv: Fr32) -> Fr32 {
    add_sat(mul_fr_t(next, frac), mul_fr_t(x, inv))
}

/// A sample index wrapped once into `0..len` (0 for a zero length).
fn wrap_len(k: i32, len: i32) -> i32 {
    if len == 0 {
        0
    } else if k < 0 {
        k.wrapping_add(len)
    } else if len <= k {
        k.wrapping_sub(len)
    } else {
        k
    }
}

/// `x` wrapped once into `0..m` (the firmware's single add or subtract).
fn wrap(x: i32, m: i32) -> i32 {
    if x < 0 {
        x.wrapping_add(m)
    } else if x >= m {
        x.wrapping_sub(m)
    } else {
        x
    }
}

impl Voice {
    /// The power-on state of voice `index` (BSS zero, then the constructor FUN_080B88D6, then
    /// the engine's index assignment).
    pub fn new(index: u8) -> Self {
        let mut v = Voice {
            dir_step: 0,
            speed_step: 0,
            start_offset: 0,
            live_delay: 0,
            live_fade: 0,
            hold_len: 0,
            live_l: 0,
            live_r: 0,
            live_new_l: 0,
            live_new_r: 0,
            crush_on: 0,
            crush_l: 0,
            crush_r: 0,
            pan_mode: 1,
            sample_l: 0,
            sample_r: 0,
            loop_l: 0,
            loop_r: 0,
            env: 0,
            env_block: [0; BLOCK],
            env_stage: 0,
            phase_block: [0; BLOCK],
            unk_0f0: 0,
            read_start: 0,
            phase_inc: 0,
            phase: 0,
            unk_110: 0,
            pan_centred: 0,
            pan: 0.0,
            gain_l: 0,
            gain_r: 0,
            len: 0,
            frac_pos_copy: 0,
            unk_140: 0,
            len_frac: 0,
            frac_pos: 0,
            crush_limit: 0,
            crush_shift: 0,
            crush_period: 0,
            crush_period_req: 0,
            crush_count: 0,
            len_f: 0.0,
            len_req: 0,
            half_len: 0,
            sync_div: 0,
            sync_div_min: 3,
            sync_div_max: 2,
            start_copy: 0,
            start: 0,
            fixed_start: 0,
            fixed_time: 0,
            step_index: 0,
            unk_1c0: 0,
            interval: 0,
            interval_max: 0,
            clock_div: 5,
            clock_mult: 1,
            interval_mode: 0,
            hold: 0,
            hold_req: 0,
            hold_pos: 0,
            hold_count: 0,
            hold_start: 0,
            random_lag: 0,
            lag: 0,
            lag_req: 0,
            repeat_count: 0,
            random_len: 0,
            sync_len: 0,
            trigger_mode: 1,
            read_next: 0,
            read_pos: 0,
            loop_next: 0,
            loop_pos: 0,
            read_offset_now: 0,
            read_offset: 0,
            state: 0,
            no_window: 0,
            index,
            tempo_free: 0,
            unk_284: 0,
            trigger_time: 0,
            xfade_index: 0,
            fade_long: 0,
            fade_long_end: 0,
            fade_short: 0,
            fade_short_end: 0,
            onset_follow: 0,
            onset_mode: 0,
            onset_offset: 0,
            onset_used: 0x472,
            retrigger: 0,
            active: 0,
            random_len_range: 0,
            len_min: 0,
            len_max: 0,
            gain: 0,
            gain_level: 0,
            level: 0x7FFF_FFFF,
            gain_now: 0,
            dir_req: 0,
            dir: 0,
            speed_req: 0,
            speed: 0,
            phase_f: 0.0,
            started: 0,
            grain_samples: 0,
            out_l: [0; BLOCK],
            out_r: [0; BLOCK],
            window: 0,
            window_req: 0,
            releasing: 0,
            onset_hit: 0,
            onset_slot: 0,
            onset_time: 0,
            rate_now: 0,
            rate: 0,
            rate_block: [0; BLOCK],
            filter_on: 0,
            frac_rate: 0,
            rate_init: RATE_ONE,
            filter: ResonantFilter::new(),
            rate_cap: 0,
            unk_5d8: 0,
            unk_2b0: 0.0,
        };
        v.set_pan(CENTRE);
        v
    }

    /// FUN_080B8898: the pan position and its equal-power gains.
    pub fn set_pan(&mut self, pan: f32) {
        self.pan = pan;
        let g = f_to_fr32(pan);
        self.gain_l = sin_fr32(g);
        self.gain_r = cos_fr32(g);
    }

    /// FUN_080B8616: a grain length in samples from a float length, halved while above 393 216
    /// or doubled while below 1 200 (0 gives 1 200); the integer part goes to `len_req`, the
    /// fraction to `len_frac`. The firmware never returns for an infinite length (halving) or
    /// a negative one (doubling); here those loops stop.
    pub fn set_length_samples(&mut self, x: f32) {
        let mut p = x;
        if SYNC_LEN_MAX < x {
            while p.is_finite() {
                p /= 2.0;
                if p <= SYNC_LEN_MAX || p.is_nan() {
                    break;
                }
            }
        } else if x < SYNC_LEN_MIN {
            if x == 0.0 {
                p = SYNC_LEN_MIN;
            } else {
                while p > 0.0 {
                    p *= 2.0;
                    if p >= SYNC_LEN_MIN || p.is_nan() {
                        break;
                    }
                }
            }
        }
        let n = f2i(floorf(p));
        self.len_req = n as u32;
        self.len_frac = f_to_fr32(p - u2f(n as u32));
        self.len_f = p;
    }

    /// FUN_080B875E: a tempo-synced length from a random division in
    /// `sync_div_min..=sync_div_max`.
    fn set_sync_length(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        let div = rng.range(self.sync_div_min, self.sync_div_max) as u8;
        self.sync_div = div as u32;
        self.set_length_samples(ctx.tempo_length(div as i32));
    }

    /// FUN_080B8ADE: the pan for this grain from the pan mode.
    fn choose_pan(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        if self.pan_centred == 1 {
            return self.set_pan(CENTRE);
        }
        let idx = u2f(self.index as u32);
        let count = i2f(ctx.voice_count);
        let odd = self.index & 1 == 1;
        match self.pan_mode {
            0 => {
                let r = i_mod(rng.next() as i32, 100);
                self.set_pan(i2f(r) / 100.0);
            }
            1 => self.set_pan(CENTRE),
            2 => self.set_pan(idx / count),
            3 => {
                let pan = if ctx.voice_count == 0 {
                    CENTRE
                } else {
                    let f = idx / count / 2.0;
                    if odd {
                        f + CENTRE
                    } else {
                        CENTRE - f
                    }
                };
                self.set_pan(pan);
            }
            4 if ctx.voice_count > 1 => {
                let f = idx / count / 2.0;
                self.set_pan(if odd { f } else { 1.0 - f });
            }
            _ => {}
        }
    }

    /// FUN_080B8C68: start a grain.
    pub fn trigger(&mut self, ctx: &TriggerCtx, rng: &mut Rng) {
        self.phase_f = 0.0;
        if self.len_req > RECORD_LEN as u32 || self.len > RECORD_LEN as u32 {
            self.len_req = DEFAULT_LEN;
            self.len = DEFAULT_LEN;
        }
        self.releasing = 0;
        self.crush_count = 0;
        if self.random_len == 1 && self.hold == 0 {
            self.len_req = rng.range(RANDOM_LEN_MIN, f2i(ctx.random_len_max)) as u32;
        }
        if self.random_len_range == 1 && self.hold == 0 {
            self.len_req = rng.range(self.len_min, self.len_max) as u32;
        }
        if self.sync_len == 1 && self.hold == 0 {
            self.set_sync_length(ctx, rng);
        }
        self.dir = self.dir_req;
        self.lag = self.lag_req;
        self.window = if self.no_window == 1 {
            0
        } else {
            self.window_req
        };

        // Speed: latch the mode and its rate; 2x and 4x grains are at least 4 800 / 9 600
        // samples (doubled until they are).
        self.speed = self.speed_req;
        if self.frac_rate != 0 {
            self.speed = SPEED_FRACTIONAL;
        } else if let Some(&r) = SPEED_RATES.get(self.speed as usize) {
            self.rate = r;
        }
        let min_len = match self.speed {
            2 => Some(MIN_LEN_4X),
            1 => Some(MIN_LEN_2X),
            _ => None,
        };
        if let Some(min) = min_len {
            if self.len_req < min && self.len_req != 0 {
                let mut l = self.len_req;
                while l < min {
                    l <<= 1;
                }
                self.len_req = l;
            }
        }
        if self.filter_on == 0 {
            self.rate_cap = Fr32::MAX;
        }
        if self.rate > RATE_ONE {
            self.rate_cap = FAST_RATE_CAP;
        } else if self.rate < RATE_ONE {
            self.rate_cap = self.rate as u32 as Fr32;
        }

        // A new length restarts the grain's counters and edge fades.
        if self.len_req == self.len {
            if ctx.restart {
                self.repeat_count = 0;
                self.frac_pos = 0;
                self.frac_pos_copy = 0;
                self.unk_140 = 0;
            }
        } else {
            let len = self.len_req;
            self.len = len;
            self.frac_pos_copy = 0;
            self.unk_140 = 0;
            self.frac_pos = 0;
            self.fade_long_end = len.wrapping_sub(FADE_LONG);
            self.fade_short_end = len.wrapping_sub(FADE_SHORT);
            self.half_len = len >> 1;
            self.fade_long = FADE_LONG;
            self.fade_short = FADE_SHORT;
            if self.trigger_mode == 0 {
                self.repeat_count = match self.lag {
                    0 => 0,
                    lag if lag <= self.index => (self.index - lag) as u32,
                    _ => self.index as u32,
                };
            }
            self.grain_samples = 0;
        }
        if self.random_lag == 1 {
            self.lag = rng.range(0, self.lag_req as i32) as u8;
        }

        // Repeat interval.
        if self.interval_max != self.interval {
            self.interval = self.interval_max;
        }
        match self.interval_mode {
            3 => self.interval = rng.range(MIN_INTERVAL, self.interval_max as i32) as u32,
            5 => {
                let n = f2u(ctx.tempo_length(self.clock_div)) as i32;
                self.interval = n.wrapping_mul(self.clock_mult).max(MIN_INTERVAL) as u32;
            }
            6 => {
                let len = ctx.tempo_length(self.clock_div);
                let k = rng.range(0, self.clock_mult);
                self.interval = (f2u(len) as i32).wrapping_mul(k).max(MIN_INTERVAL) as u32;
            }
            _ => {}
        }

        // Hold: (re)latch while the switch is changing.
        if self.hold_req != self.hold || ctx.clock < ctx.hold_settle_until {
            self.hold = self.hold_req;
            self.hold_pos = ctx.write_pos;
            self.hold_count = 0;
            self.hold_len = self.len;
            self.hold_start = self.start;
        }
        self.env = 0;
        self.grain_samples = 0;
        self.choose_pan(ctx, rng);

        if self.trigger_mode < 4 {
            self.active = 1;
        }
        if self.trigger_mode == 3 {
            self.state = 3;
        } else {
            self.state = 1;
            if self.hold == 0 {
                self.unk_1c0 = 0;
            }
        }
        self.step_index = 0;
        self.start_offset = START_OFFSET;
        let len = self.len as i32;
        match self.speed {
            0 | 3 => self.speed_step = 1,
            1 => (self.start_offset, self.speed_step) = (len, 2),
            2 => (self.start_offset, self.speed_step) = (len, 4),
            4 => {
                if self.rate <= RATE_ONE {
                    self.speed_step = 1;
                } else if self.rate <= RATE_TWO {
                    (self.start_offset, self.speed_step) = (len, 2);
                } else {
                    (self.start_offset, self.speed_step) = (len, SPEED_FRACTIONAL as i32);
                }
            }
            _ => {}
        }
        match self.dir {
            0 => self.dir_step = 1,
            1 => (self.start_offset, self.dir_step) = (len.wrapping_sub(1), -1),
            _ => {}
        }
        self.onset_hit = 0;
        self.started = 1;

        // Start position.
        if self.onset_follow == 1 {
            if self.onset_mode == 5 {
                self.start = self.fixed_start;
                if self.dir == 1 {
                    self.reverse_from(self.fixed_time, ctx);
                }
            } else {
                let slot = self.onset_slot;
                let valid = ctx.onsets.valid.get(slot as usize).copied().unwrap_or(0);
                if valid == 1 && slot != ONSET_NONE {
                    let s = slot as usize;
                    self.onset_hit = 1;
                    self.start = ctx.onsets.pos[s];
                    self.onset_time = ctx.onsets.time[s];
                    let age = ctx.onsets.age[s];
                    if (self.start_offset as u32) <= age {
                        self.start_offset = START_OFFSET;
                    } else {
                        let back = (self.start_offset as u32).wrapping_sub(age) as i32;
                        self.start = wrap(self.start.wrapping_sub(back), RECORD_LEN);
                    }
                    if self.dir == 1 {
                        self.reverse_from(self.onset_time, ctx);
                    }
                    self.onset_used = slot;
                } else {
                    self.start = ctx.write_pos;
                    self.start_offset = START_OFFSET;
                    self.interval = self.len.wrapping_add(self.interval);
                }
            }
        } else if ctx.restart {
            self.start = ctx.write_pos;
            self.start_offset = START_OFFSET;
        }
        self.start_copy = self.start;
        if self.hold == 1 {
            if ctx.clock < ctx.hold_settle_until {
                self.hold_start = self.start;
            } else if self.onset_hit == 0 || self.onset_follow == 0 {
                self.start = self.hold_start;
                self.start_copy = self.hold_start;
            }
        }

        if self.interval > MAX_INTERVAL {
            self.interval = MAX_INTERVAL;
        }
        self.read_start = wrap(
            self.start
                .wrapping_sub(self.start_offset)
                .wrapping_sub(self.interval as i32),
            RECORD_LEN,
        );
        self.phase_inc = f_to_fr32(1.0 / (i2f(self.lag as i32 + 1) * u2f(self.len)));
        self.phase = 0;
        self.trigger_time = ctx.clock;
    }

    /// FUN_080B93DC: renders the voice's next block into `out_l`/`out_r` (also kept in the
    /// voice's `out_l`/`out_r`, which the firmware engine reads). `ctx.trigger` must carry the
    /// record write position for this block; `rng` is the engine's one generator (the render
    /// triggers, and so draws, when a grain is pending or re-triggers).
    pub fn render(
        &mut self,
        ctx: &RenderCtx,
        rng: &mut Rng,
        record: &RecordBuffer,
        out_l: &mut [Fr32; BLOCK],
        out_r: &mut [Fr32; BLOCK],
    ) {
        let trig = TriggerCtx {
            restart: true,
            ..ctx.trigger
        };
        self.unk_0f0 = 0;
        if self.crush_period_req != self.crush_period {
            self.crush_period = self.crush_period_req;
        }
        if self.hold_req != self.hold || (self.hold_req == 1 && trig.clock < trig.hold_settle_until)
        {
            self.hold = self.hold_req;
            self.hold_len = self.len;
            self.hold_pos = trig.write_pos;
            self.hold_count = 0;
            self.hold_start = self.start;
        }
        if self.state == STATE_PENDING {
            self.trigger(&trig, rng);
        } else if self.len_req != self.len {
            self.relatch_length();
        }
        self.lag = self.lag_req;
        // The grain loop reads these as they are now, even after a re-trigger mid-block.
        let back = self.start_offset.wrapping_add(self.interval as i32);
        self.glide_rate();

        if self.no_window == 0 {
            for i in 0..BLOCK {
                self.grain_sample(i, back, ctx, &trig, rng, record);
            }
        } else {
            self.live(trig.write_pos, record);
        }
        if self.crush_on != 0 {
            self.crush();
        }
        self.filter.process_voice(&mut self.out_l, &mut self.out_r);

        let (l, r) = (self.out_l, self.out_r);
        if let Some(w) = window_block(WindowShape::from_code(self.window), &self.phase_block) {
            self.phase_block = w;
            vecvmlt_fr32(&l, &w, &mut self.out_l);
            vecvmlt_fr32(&r, &w, &mut self.out_r);
        }
        let (l, r) = (self.out_l, self.out_r);
        vecvmlt_fr32(&l, &self.env_block, &mut self.out_l);
        vecvmlt_fr32(&r, &self.env_block, &mut self.out_r);
        let (l, r) = (self.out_l, self.out_r);
        vecsmlt_fr32(&l, self.gain_l, &mut self.out_l);
        vecsmlt_fr32(&r, self.gain_r, &mut self.out_r);
        self.phase_f = fr32_to_f(self.phase);
        *out_l = self.out_l;
        *out_r = self.out_r;
    }

    /// The render's length update while a grain plays (0x080B9450-0x080B94CA): a new requested
    /// length takes effect at once, with its edge fades; a longer one first adds
    /// `step_index % len` to the repeat count.
    fn relatch_length(&mut self) {
        if self.len_req > RECORD_LEN as u32 || self.len > RECORD_LEN as u32 {
            self.len_req = DEFAULT_LEN;
            self.len = DEFAULT_LEN;
        }
        if self.len < self.len_req {
            let r = u_mod(self.step_index as u32, self.len);
            self.repeat_count = self.repeat_count.wrapping_add(r);
        }
        let len = self.len_req;
        self.half_len = len >> 1;
        self.fade_long = FADE_LONG;
        self.fade_short = FADE_SHORT;
        self.fade_long_end = len.wrapping_sub(FADE_LONG);
        self.fade_short_end = len.wrapping_sub(FADE_SHORT);
        self.len = len;
    }

    /// The block's per-sample rates (0x080B94D6-0x080B9532, 0x080B9F1C-0x080B9FC8). In speed
    /// mode 4 the rate in use glides toward `rate` in steps of a fifteenth of the difference;
    /// a step that would pass the target is taken back, so it may stop short of it. Otherwise
    /// every sample uses `rate`.
    fn glide_rate(&mut self) {
        let target = self.rate;
        if self.speed != SPEED_FRACTIONAL || self.rate_now == target {
            self.rate_block = [target; BLOCK];
            self.rate_now = target;
            return;
        }
        let diff = acc_sub_sat(target, self.rate_now);
        let mag = if diff < 0 { acc_neg_sat(diff) } else { diff };
        let step = accum_div(mag, RATE_GLIDE_STEPS);
        let mut now = self.rate_now;
        for r in self.rate_block.iter_mut() {
            if now != target {
                if now < target {
                    now = acc_add_sat(now, step);
                }
                if now > target {
                    now = acc_sub_sat(now, step);
                }
            }
            *r = now;
        }
        self.rate_now = now;
    }

    /// One sample of a grain (0x080B9A46-0x080B9F0A). `back` is `start_offset + interval` as
    /// they were before the loop.
    fn grain_sample(
        &mut self,
        i: usize,
        back: i32,
        ctx: &RenderCtx,
        trig: &TriggerCtx,
        rng: &mut Rng,
        record: &RecordBuffer,
    ) {
        self.read_offset_now = self.read_offset;
        match self.active {
            0 => {
                self.sample_l = 0;
                self.sample_r = 0;
                self.step_index = 0;
                self.repeat_count = 0;
                self.grain_samples = 0;
                self.phase_f = 0.0;
                self.phase = 0;
                self.phase_block[i] = 0;
                self.out_l[i] = 0;
                self.out_r[i] = 0;
                self.env_stage = STAGE_IDLE;
                return;
            }
            1 => {}
            _ => return,
        }

        // Read (and interpolate) the sample at the grain position.
        let len = self.len as i32;
        let dir = self.dir_step;
        let base = self
            .start
            .wrapping_sub(self.read_offset_now)
            .wrapping_sub(back);
        let next = wrap_len(self.step_index.wrapping_add(1), len);
        self.read_next = wrap(base.wrapping_add(next.wrapping_mul(dir)), RECORD_LEN);
        self.read_pos = wrap(
            base.wrapping_add(dir.wrapping_mul(self.step_index)),
            RECORD_LEN,
        );
        self.phase_block[i] = self.phase;
        let frac = self.frac_pos_copy as i32;
        let inv = add_sat(frac.wrapping_neg(), Fr32::MAX);
        let (cl, cr) = record.read(self.read_pos);
        (self.sample_l, self.sample_r) = if frac == 0 {
            (cl, cr)
        } else {
            let (nl, nr) = record.read(self.read_next);
            (lerp(cl, nl, frac, inv), lerp(cr, nr, frac, inv))
        };

        // The last 400 samples of the grain cross-fade into the samples after its start.
        let si = self.step_index;
        if self.fade_long_end <= si as u32 {
            let d = si.wrapping_sub(self.fade_long_end as i32);
            let j = if d < 0 {
                0
            } else {
                d.min(LOOP_FADE_LEN as i32 - 1)
            };
            self.xfade_index = j as u32;
            let m = si.wrapping_sub(len);
            self.loop_next = wrap(
                base.wrapping_add(m.wrapping_add(1).wrapping_mul(dir)),
                RECORD_LEN,
            );
            self.loop_pos = wrap(base.wrapping_add(m.wrapping_mul(dir)), RECORD_LEN);
            let (pl, pr) = record.read(self.loop_pos);
            let (ql, qr) = record.read(self.loop_next);
            self.loop_l = lerp(pl, ql, frac, inv);
            self.loop_r = lerp(pr, qr, frac, inv);
            let (fin, fout) = (
                ctx.fades.loop_in[j as usize],
                ctx.fades.loop_out[j as usize],
            );
            self.sample_l = add_sat(mul_fr_t(self.sample_l, fout), mul_fr_t(self.loop_l, fin));
            self.sample_r = add_sat(mul_fr_t(self.sample_r, fout), mul_fr_t(self.loop_r, fin));
        }
        self.out_l[i] = self.sample_l;
        self.out_r[i] = self.sample_r;

        // Advance by the rate: whole samples into step_index, the rest into frac_pos.
        if self.rate_now == RATE_ONE {
            self.step_index = self.step_index.wrapping_add(1);
        } else {
            let mut a = acc_add_sat(self.frac_pos, self.rate_block[i]);
            if a >= RATE_ONE {
                loop {
                    a = acc_sub_sat(a, RATE_ONE);
                    self.step_index = self.step_index.wrapping_add(1);
                    if a < RATE_ONE {
                        break;
                    }
                }
            }
            self.frac_pos = a;
        }
        self.frac_pos_copy = self.frac_pos as u32;
        self.step_index = wrap_len(self.step_index, len);

        // Envelope: release ramp, or the edge fades of the first and the last repeat.
        let env = if self.releasing != 0 {
            let e = add_sat(self.env, ctx.release_step.wrapping_neg());
            self.env = e;
            if e <= 0 {
                self.env = 0;
                self.active = 0;
                self.releasing = 0;
                self.state = STATE_DONE;
                0
            } else {
                e
            }
        } else {
            let (stage, e) = if self.repeat_count == 0 && self.grain_samples < GRAIN_FADE_LEN as u32
            {
                (
                    STAGE_FADE_IN,
                    ctx.fades.fade_in[self.grain_samples as usize],
                )
            } else if self.repeat_count == self.lag as u32
                && self.fade_short_end <= self.grain_samples
            {
                let j = (self.grain_samples - self.fade_short_end).min(GRAIN_FADE_LEN as u32);
                (STAGE_FADE_OUT, ctx.fades.fade_out[j as usize])
            } else {
                (STAGE_SUSTAIN, Fr32::MAX)
            };
            self.env_stage = stage;
            self.env = e;
            e
        };
        self.grain_samples = self.grain_samples.wrapping_add(1);
        self.env_block[i] = env;
        self.phase = add_sat(self.phase, self.phase_inc);

        if self.len <= self.grain_samples {
            self.grain_end(trig, rng);
        }
    }

    /// A grain has played `len` samples (0x080B9DB0, jump table 0x11B00DB8).
    fn grain_end(&mut self, trig: &TriggerCtx, rng: &mut Rng) {
        self.unk_110 = 0;
        self.grain_samples = 0;
        self.repeat_count = self.repeat_count.wrapping_add(1);
        let last = (self.lag as i32) < self.repeat_count as i32;
        match self.trigger_mode {
            0 => {
                if last {
                    self.state = STATE_PENDING;
                    self.trigger(trig, rng);
                }
            }
            1 => {
                if last {
                    self.stop();
                }
            }
            2 => {
                self.repeat_count = 0;
                self.state = STATE_DONE;
            }
            3 => {
                if self.state == STATE_ONE_SHOT {
                    self.state = STATE_ONE_SHOT_LAST;
                }
                if last {
                    self.stop();
                }
            }
            _ => {}
        }
    }

    fn stop(&mut self) {
        self.repeat_count = 0;
        self.active = 0;
        self.state = STATE_DONE;
    }

    /// The live path (`no_window` set, 0x080B955C-0x080B971A): plays the input `live_delay`
    /// samples behind the write position, cross-fading to the delay `interval_max` when that
    /// changes; no window, a full-scale envelope.
    fn live(&mut self, write_pos: i32, record: &RecordBuffer) {
        self.window = 0;
        self.releasing = 0;
        self.state = STATE_PLAYING;
        self.active = 1;
        if self.live_delay != self.interval_max as i32 && self.live_fade == Fr32::MAX {
            self.live_fade = 0;
        }
        let len = self.len;
        for i in 0..BLOCK {
            self.hold_len = len;
            if self.live_fade < Fr32::MAX {
                self.live_fade = add_sat(self.live_fade, LIVE_FADE_STEP);
                if self.live_fade == Fr32::MAX {
                    self.live_delay = self.interval_max as i32;
                }
            }
            self.env_block[i] = Fr32::MAX;
            let at = |delay: i32| {
                wrap(
                    (i as i32).wrapping_add(write_pos.wrapping_sub(delay).wrapping_sub(16)),
                    RECORD_LEN,
                )
            };
            (self.live_l, self.live_r) = record.read(at(self.live_delay));
            let f = self.live_fade;
            if f < Fr32::MAX {
                let inv = add_sat(f.wrapping_neg(), Fr32::MAX);
                (self.live_new_l, self.live_new_r) = record.read(at(self.interval_max as i32));
                self.live_l = lerp(self.live_l, self.live_new_l, f, inv);
                self.live_r = lerp(self.live_r, self.live_new_r, f, inv);
            }
            self.out_l[i] = self.live_l;
            self.out_r[i] = self.live_r;
        }
    }

    /// The bit-crusher (0x080B9726-0x080B97AE): sample-and-hold every `crush_period` samples,
    /// then, with a non-zero `crush_limit`, samples beyond the limit become `±limit << shift`.
    fn crush(&mut self) {
        let (limit, shift) = (self.crush_limit, self.crush_shift);
        let clip = |held: Fr32| {
            if limit != 0 && limit < abs_sat(held) {
                let v = if held < 0 {
                    limit.wrapping_neg()
                } else {
                    limit
                };
                v.checked_shl(shift).unwrap_or(0)
            } else {
                held
            }
        };
        let mut count = self.crush_count as i32;
        let (mut hl, mut hr) = (self.crush_l, self.crush_r);
        for i in 0..BLOCK {
            if count == 0 {
                (hl, hr) = (self.out_l[i], self.out_r[i]);
            }
            count = count.wrapping_add(1);
            if self.crush_period <= count {
                count = 0;
            }
            self.out_l[i] = clip(hl);
            self.out_r[i] = clip(hr);
        }
        self.crush_count = count as u32;
        (self.crush_l, self.crush_r) = (hl, hr);
    }

    /// A reversed grain starting at an onset that happened at clock `time`: when the onset is
    /// younger than the grain's offset (or half its length), the grain plays back from
    /// `len - 1`; otherwise it starts `len - 1` samples after the onset.
    fn reverse_from(&mut self, time: u32, ctx: &TriggerCtx) {
        let age = wrap((ctx.clock as i32).wrapping_sub(time as i32), CLOCK_WRAP);
        let last = (self.len as i32).wrapping_sub(1);
        if age < self.start_offset.max(self.half_len as i32) {
            self.start_offset = last;
        } else {
            self.start = wrap(last.wrapping_add(self.start), RECORD_LEN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_buffer_wraps() {
        let mut b = RecordBuffer::new();
        assert_eq!(b.read(12_345), (0, 0));
        let l: [Fr32; 16] = std::array::from_fn(|i| i as Fr32 + 1);
        let r = l.map(|x| -x);
        b.write_block(RECORD_LEN - 8, &l, &r);
        assert_eq!(b.read(RECORD_LEN - 8), (1, -1));
        assert_eq!(b.read(RECORD_LEN - 1), (8, -8));
        assert_eq!(b.read(0), (9, -9));
        assert_eq!(b.read(7), (16, -16));
        assert_eq!(b.read(-1), b.read(RECORD_LEN - 1));
    }

    #[test]
    fn edge_fades_rise_and_fall() {
        let f = EdgeFades::new();
        for t in [&f.loop_in[..], &f.fade_in[..]] {
            assert!(t.windows(2).all(|w| w[0] <= w[1]), "rising");
            assert!(t[0] < 0x10_0000 && t[t.len() - 1] > 0x7F00_0000);
        }
        for t in [&f.loop_out[..], &f.fade_out[..GRAIN_FADE_LEN]] {
            assert!(t.windows(2).all(|w| w[0] >= w[1]), "falling");
        }
        // Mirror images: the window is symmetric.
        assert_eq!(f.loop_in[1], f.loop_out[LOOP_FADE_LEN - 2]);
        assert_eq!(f.fade_in[0], f.fade_out[GRAIN_FADE_LEN - 1]);
        assert_eq!(f.fade_out[GRAIN_FADE_LEN], FADE_OUT_PAST_END);
    }

    /// A voice playing a constant record at rate 1 from the start of a grain: the first block
    /// is the record value scaled by the fade-in and the pan gain.
    #[test]
    fn render_fades_a_grain_in() {
        let fades = EdgeFades::new();
        let mut record = RecordBuffer::new();
        for p in 0..RECORD_LEN {
            record.write(p, 0x4000_0000, -0x4000_0000);
        }
        let onsets = OnsetHistory::default();
        let tempo = [0.0; 12];
        let ctx = RenderCtx {
            trigger: TriggerCtx {
                write_pos: 1000,
                restart: true,
                clock: 0,
                voice_count: 12,
                random_len_max: 96_000.0,
                hold_settle_until: 0,
                tempo_lengths: &tempo,
                onsets: &onsets,
            },
            release_step: 0,
            fades: &fades,
        };
        let mut v = Voice::new(0);
        v.len_req = 4800;
        v.filter.bypass = true;
        let mut rng = Rng::power_on();
        let (mut l, mut r) = ([0; 16], [0; 16]);
        v.render(&ctx, &mut rng, &record, &mut l, &mut r);
        assert_eq!(
            (v.state, v.active, v.step_index, v.grain_samples),
            (1, 1, 16, 16)
        );
        assert_eq!(v.env_block[..], fades.fade_in[..16]);
        assert!(l.iter().zip(&r).all(|(&a, &b)| a == -b || a == -b - 1));
        assert!(l.windows(2).all(|w| w[0] <= w[1]) && l[15] > 0);
    }
}

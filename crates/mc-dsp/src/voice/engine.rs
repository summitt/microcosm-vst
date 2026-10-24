//! The grain engine (spec: `re/findings/grain-engine.md`): the firmware object at 0x08006450
//! whose process FUN_080BA72C runs once per 16-sample block. It owns the 12 voices, the one
//! random generator, the record buffer, the grain edge-fade tables, the onset history and the
//! delay that MOSAIC switches on.
//!
//! Per block it counts the playing voices and, over the budget, releases the oldest; ramps the
//! engine gain; ages the onset history; picks each onset-following voice's onset slot; writes
//! the (gained) input into the record buffer (with an optional feedback of one voice through a
//! filter, and the Hold freeze); renders the voices; sums them with per-voice gain ramps; and
//! runs the delay.
//!
//! The engine's setters (FUN_080BF916 reset and the ones the MOSAIC callbacks call) are in
//! `setters.rs`.

use crate::fixed::{abs_sat, add_sat, mul_fr_t, sub_sat, Fr32};
use crate::rom::{f_to_fr32, fr32_to_f};

use super::delay::GrainDelay;
use super::rng::Rng;
use super::voice::{
    EdgeFades, OnsetHistory, RecordBuffer, RenderCtx, TriggerCtx, Voice, RECORD_LEN,
};

/// Voices in the engine.
pub const VOICES: usize = 12;
/// Onset history slots.
pub const ONSET_SLOTS: usize = 32;
/// "No voice" (FUN_080BA556's and the voice search's sentinel).
pub const NO_VOICE: i32 = 0x472;
/// An onset slot that never matches (onset modes 5 and above).
pub const NO_SLOT: u32 = 0x473;
/// Marks an onset history entry as empty (its position and its age).
pub const ONSET_EMPTY: i32 = 0x18_0001;
/// The sample clock's wrap (30 min at 48 kHz).
pub const CLOCK_WRAP: i32 = 86_400_000;
/// The clock must be past this (2 s) before the delay-level and delay-gain setters take
/// effect.
pub const WARM_UP: u32 = 0x1_7700;
/// The voice spread the constructor sets (FUN_080BC9FC argument; with the voice count still 0
/// it gives every voice gain 0).
const CONSTRUCTOR_SPREAD: f32 = 12.0;
/// The interval the constructor sets (FUN_080BB440 argument).
const CONSTRUCTOR_INTERVAL: i32 = 15_300;
/// Tempo lengths stored before the feedback words (see [`GrainEngine::tempo_lengths`]).
pub const TEMPO_DIVISIONS: usize = 8;
/// Launcher states (engine+0x5C40, five of 0x70 bytes).
pub const LAUNCHERS: usize = 5;
/// Bytes of the preset scratch block (engine+0x5BAC).
pub const SCRATCH_LEN: usize = 0x94;
const BLOCK: usize = 16;
const STATE_DONE: u32 = 4;
/// Hold (engine byte +0x1D8): 0 records, 1 freezes the buffer (and the onset clock).
const HOLD_OFF: u8 = 0;
const HOLD_FROZEN: u8 = 1;
/// The record level snaps instead of smoothing from here up.
const RECORD_LEVEL_SNAP: Fr32 = 0x7FFF_FF80;
/// The record level smoother's rate (the float 1e-5 passed to FUN_11A01AEC).
const RECORD_LEVEL_RATE: f32 = 1.0e-5;
/// The feedback voice cross-fade's step per sample (1.0 in about 10 ms).
const FEEDBACK_XFADE_STEP: Fr32 = 0x3_46DC;
/// Samples the onset clock advances per block while frozen.
const FROZEN_STEP: u32 = BLOCK as u32;

/// One of the five launcher states at engine+0x5C40 (0x70 bytes each) that the grain launcher
/// FUN_080BE45E keeps per call site (MOSAIC passes +0x5C40, +0x5CB0, …). Fields the launcher
/// does not use are kept only so the reset can clear them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Launcher {
    /// Launches left; reloaded when 0 [+0x00].
    pub count: i32,
    /// Clock at the last launch [+0x04] and when `count` was reloaded [+0x08].
    pub last_time: u32,
    pub start_time: u32,
    /// Samples between launches [+0x0C].
    pub interval: u32,
    /// A launch is due [+0x10].
    pub due: u8,
    pub unk_11: u8,
    /// The voice last launched [+0x14].
    pub voice: i32,
    pub unk_18: [i32; 4],
    /// Grain length in samples (float) [+0x28] and the length argument it was derived from
    /// [+0x2C].
    pub len: f32,
    pub len_arg: f32,
    pub unk_30: [i32; 3],
    pub unk_3c: u8,
    pub unk_40: [i32; 12],
}

/// The grain engine (0x08006450; offsets in brackets).
pub struct GrainEngine {
    /// The 12 voices [+0x1F0 + 0x748 i].
    pub voices: [Voice; VOICES],
    /// The one random generator every drawing port shares (0x080FA710).
    pub rng: Rng,
    /// The record buffer (DDR, `*(engine+0x78)`).
    pub record: RecordBuffer,
    /// The grain edge-fade tables (built by the constructor).
    pub fades: EdgeFades,
    /// The onset history [+0x595C..+0x5AFC].
    pub onsets: OnsetHistory,
    /// The delay [+0x5E78] with its feedback filter [+0x5F98].
    pub delay: GrainDelay,
    /// Launcher states [+0x5C40].
    pub launchers: [Launcher; LAUNCHERS],
    /// Per-preset scratch bytes the reset clears; the engine does not read them [+0x5BAC].
    pub scratch: [u8; SCRATCH_LEN],
    /// The module is enabled; when 0 the process passes its input through [+0x3D].
    pub enabled: u8,
    /// Module requests the main process applies at its next block (FUN_11A01714 /
    /// FUN_11A016E4): enable [+0x20] (FUN_11A01742, from the tempo sync FUN_080E087C),
    /// disable [+0x21], and enabled at least once [+0x22].
    pub enable_request: u8,
    pub disable_request: u8,
    pub started: u8,
    /// The engine's output block [+0x80 left, +0xC0 right].
    pub out_l: [Fr32; BLOCK],
    pub out_r: [Fr32; BLOCK],
    /// The voice released for being over budget this block, or [`NO_VOICE`] [+0x100].
    pub steal_voice: i32,
    pub unk_104: u8,
    /// A voice index and a length derived from its requested length (FUN_080BF8CC) [+0x108,
    /// +0x10C].
    pub length_voice: i32,
    pub length_scaled: u32,
    pub unk_110: u8,
    /// The engine fade (FUN_080B79B0): fading out [+0x118], step [+0x11C], gain [+0x120],
    /// target [+0x124].
    pub fade_out: u8,
    pub fade_step: Fr32,
    pub gain: Fr32,
    pub gain_target: Fr32,
    /// Record write position [+0x12C].
    pub write_pos: i32,
    /// The first process has assigned the voice indexes [+0x144].
    pub initialized: u8,
    /// The voice spread last set (FUN_080BC9FC: voices playing at full gain, as a float)
    /// [+0x17C] and its whole part [+0x184]; the constructor's 0x472 at [+0x188] (not read).
    pub voice_spread: f32,
    pub voice_spread_count: i32,
    pub unk_188: i32,
    /// Voices (12) [+0x180] and voices rendered (12) [+0x18C].
    pub voice_count: i32,
    pub render_count: i32,
    /// The playing-voice budget, set by the control tick's governor (DAT_080065E0) [+0x190].
    pub voice_budget: i32,
    /// The voice being rendered or summed [+0x19C].
    pub current_voice: i32,
    /// Longest random grain length, samples (float) [+0x1A0].
    pub random_len_max: f32,
    /// The value last given to the interval setter FUN_080BB440 [+0x1A4].
    pub interval_arg: i32,
    /// Hold: 0 record, 1 frozen [+0x1D8]; frozen recording continues (cross-fading) until the
    /// clock passes `hold_until` [+0x1DC]; the record level [+0x1E0]; the trigger re-latches
    /// the hold until the clock passes `hold_settle_until` [+0x1E8]; the clock Hold was last
    /// engaged at [+0x1E4] (written by the Hold setter only).
    pub hold: u8,
    pub hold_until: u32,
    pub record_level: Fr32,
    pub hold_time: u32,
    pub hold_settle_until: u32,
    /// The next voice index the first process assigns [+0x1EC].
    pub next_index: u8,
    /// The value last given to FUN_080BA484 (with every voice's `pan_centred`); when 0 the
    /// feedback path crosses the channels [+0x5950].
    pub pan_centred: i32,
    /// Set with the clock by the clear FUN_080BA642 [+0x5954, +0x5958].
    pub cleared: u8,
    pub cleared_time: u32,
    /// Next onset slot to write [+0x5AFC]; onsets older than `onset_window` samples are
    /// dropped [+0x5B00]; a new window [+0x5B04] is applied by the next process when
    /// `onset_window_changed` [+0x5B08] (set with the clock [+0x5B0C]); the slot last written
    /// [+0x5B10].
    pub onset_next: i32,
    pub onset_window: u32,
    pub onset_window_req: u32,
    pub onset_window_changed: u8,
    pub onset_window_time: u32,
    pub last_onset: i32,
    /// The delay level given to FUN_080BA6F6 (also the delay's target) [+0x5E70].
    pub delay_level: Fr32,
    /// Playing voices counted at the start of the last process [+0x5FD4].
    pub active_voices: i32,
    /// Requests for the next process: empty the onset history [+0x5FD8], zero the voices'
    /// trigger times [+0x5FD9].
    pub clear_onsets: u8,
    pub clear_trigger_times: u8,
    /// Tempo-derived lengths, samples, for divisions 0-7 [+0x5FDC]. The firmware's lookup
    /// FUN_080B7ADE accepts divisions up to 11: 8-11 read the four feedback words that follow
    /// as floats ([`Self::tempo_table`]).
    pub tempo_lengths: [f32; TEMPO_DIVISIONS],
    /// Feedback voice cross-fade: from [+0x5FFC], requested [+0x6000], current [+0x6004],
    /// position [+0x6008]; feedback amount (0 off) [+0x600C].
    pub feedback_from: i32,
    pub feedback_req: i32,
    pub feedback_voice: i32,
    pub feedback_xfade: Fr32,
    pub feedback: Fr32,
    /// Step of the per-voice output gain ramps [+0x6024].
    pub voice_gain_step: Fr32,
    /// The release envelope's step per sample (global 0x11903344).
    pub release_step: Fr32,
    /// The onset clock while frozen (global 0x8C0001D4).
    pub hold_clock: i32,
}

impl std::fmt::Debug for GrainEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrainEngine")
            .field("write_pos", &self.write_pos)
            .field("active_voices", &self.active_voices)
            .field("voice_budget", &self.voice_budget)
            .finish_non_exhaustive()
    }
}

impl Default for GrainEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// `x` wrapped once into `0..m` with the firmware's single add or subtract.
fn wrap_once(x: i32, m: i32) -> i32 {
    if x < 0 {
        x.wrapping_add(m)
    } else if m <= x {
        x.wrapping_sub(m)
    } else {
        x
    }
}

/// FUN_11A01AEC: moves `*v` toward `target` by `rate` (a float, converted each call): snaps when
/// `*v - rate` is already below the target, else rises by `v * rate` (at most to the target)
/// or decays by `1 - rate` (at least to the target).
fn smooth(v: &mut Fr32, target: Fr32, rate: f32) {
    let c = f_to_fr32(rate);
    let x = *v;
    if add_sat(x, c.wrapping_neg()) < target {
        *v = target;
    } else if x < target {
        *v = add_sat(x, mul_fr_t(x, c)).min(target);
    } else if target < x {
        *v = mul_fr_t(x, add_sat(c.wrapping_neg(), 0x7FFF_FFFF)).max(target);
    }
}

impl GrainEngine {
    /// The engine as its constructor FUN_080BFB52 leaves it (zeroed memory, then the voice and
    /// delay constructors, the engine's fields, the voice spread 12.0 (FUN_080BC9FC, which
    /// reads the voice count before it is set: every voice's gain 0) and the interval 15 300 (FUN_080BB440)). The module starts disabled: the boot
    /// enables it, and the first process then assigns the voice indexes; the boot's preset load
    /// applies a preset.
    pub fn new() -> Self {
        let mut e = GrainEngine {
            voices: std::array::from_fn(|_| Voice::new(0)),
            rng: Rng::power_on(),
            record: RecordBuffer::new(),
            fades: EdgeFades::new(),
            onsets: OnsetHistory::default(),
            delay: GrainDelay::new(),
            launchers: Default::default(),
            scratch: [0; SCRATCH_LEN],
            enabled: 0,
            enable_request: 0,
            disable_request: 0,
            started: 0,
            out_l: [0; BLOCK],
            out_r: [0; BLOCK],
            steal_voice: 0,
            unk_104: 0,
            length_voice: 0,
            length_scaled: 0,
            unk_110: 0,
            fade_out: 0,
            fade_step: 0,
            gain: 0,
            gain_target: 0,
            write_pos: 0,
            initialized: 0,
            voice_spread: 1.0,
            voice_spread_count: NO_VOICE,
            unk_188: NO_VOICE,
            voice_count: 1,
            // Set to 12 at the constructor's end, after the voice spread below has read it.
            render_count: 0,
            voice_budget: 13,
            current_voice: 0,
            random_len_max: 0.0,
            interval_arg: 0,
            hold: HOLD_OFF,
            hold_until: 0,
            record_level: 0,
            hold_time: 0,
            hold_settle_until: 0,
            next_index: 0,
            pan_centred: 0,
            cleared: 0,
            cleared_time: 0,
            onset_next: 0,
            onset_window: RECORD_LEN as u32,
            onset_window_req: RECORD_LEN as u32,
            onset_window_changed: 0,
            onset_window_time: 0,
            last_onset: 0,
            delay_level: 0,
            active_voices: 0,
            clear_onsets: 0,
            clear_trigger_times: 0,
            tempo_lengths: [0.0; TEMPO_DIVISIONS],
            feedback_from: 0,
            feedback_req: 0,
            feedback_voice: 0,
            feedback_xfade: 0,
            feedback: 0,
            voice_gain_step: 0,
            release_step: 0,
            hold_clock: 0,
        };
        e.set_voice_spread(CONSTRUCTOR_SPREAD);
        e.set_interval_all(CONSTRUCTOR_INTERVAL);
        e.render_count = VOICES as i32;
        e
    }

    /// The 12 words FUN_080B7ADE reads for divisions 0-11, as floats: the 8 tempo lengths,
    /// then the bits of `feedback_from`, `feedback_req`, `feedback_voice` and
    /// `feedback_xfade`.
    pub fn tempo_table(&self) -> [f32; 12] {
        let mut t = [0.0; 12];
        t[..TEMPO_DIVISIONS].copy_from_slice(&self.tempo_lengths);
        for (x, w) in t[TEMPO_DIVISIONS..].iter_mut().zip([
            self.feedback_from,
            self.feedback_req,
            self.feedback_voice,
            self.feedback_xfade,
        ]) {
            *x = f32::from_bits(w as u32);
        }
        t
    }

    /// FUN_080B7C20: voices `0..render_count` that are playing (`active`) and not on the live
    /// path (`no_window == 0`).
    pub fn count_active(&self) -> i32 {
        let mut n = 0;
        for (i, v) in self.voices.iter().enumerate() {
            if v.active == 1 && (i as i32) < self.render_count && v.no_window == 0 {
                n += 1;
            }
        }
        n
    }

    /// The playing voices counted by the last process (engine+0x5FD4), which the control
    /// tick's governor compares with the budget.
    pub fn active_voices(&self) -> i32 {
        self.active_voices
    }

    /// The voice budget (engine+0x190, written by the control tick: `min(DAT_0800D450 + 1,
    /// 13 - load)`).
    pub fn set_voice_budget(&mut self, n: u8) {
        self.voice_budget = i32::from(n);
    }

    /// `engine+0x5FD4 < engine+0x190`: the last process found fewer playing voices than the
    /// budget (the pitch modulation's depth control and the governor read this).
    pub fn under_budget(&self) -> bool {
        self.active_voices < self.voice_budget
    }

    /// FUN_080B7B66: ask the next process to empty the onset history.
    pub fn request_clear_onsets(&mut self) {
        self.clear_onsets = 1;
    }

    /// FUN_080B7B54: ask the next process to zero every voice's trigger time.
    pub fn request_clear_trigger_times(&mut self) {
        self.clear_trigger_times = 1;
    }

    /// FUN_080BA556: release voice `i` with a zero release step (the voice keeps its envelope
    /// until something else ends it).
    pub fn release_voice_now(&mut self, i: i32) {
        self.release_step = 0;
        if i < VOICES as i32 {
            self.voices[i as usize].releasing = 1;
        }
    }

    /// FUN_080BA4A8: records an onset at the current write position (the control layer calls
    /// it when its onset detector fires). Ignored while frozen once the hold has settled.
    /// Returns whether it was recorded.
    pub fn record_onset(&mut self, clock: u32) -> bool {
        if self.hold != HOLD_OFF && clock >= self.hold_settle_until {
            return false;
        }
        let s = self.onset_next as usize;
        // The firmware indexes with the stored slot unchecked; it is always 0..32.
        self.onsets.age[s] = 0;
        self.onsets.valid[s] = 1;
        self.onsets.pos[s] = self.write_pos;
        self.onsets.time[s] = clock;
        self.last_onset = self.onset_next;
        self.onset_next = wrap_once(self.onset_next + 1, ONSET_SLOTS as i32);
        true
    }

    /// FUN_080BA6F6: the delay's level target `x` (0..1), forced to 0 during the first 2 s of
    /// the clock.
    pub fn set_delay_level(&mut self, x: f32, clock: u32) {
        let v = if WARM_UP < clock { f_to_fr32(x) } else { 0 };
        self.delay_level = v;
        self.delay.level_target = v;
    }

    /// FUN_080BA72C: one block. `input_l`/`input_r` are the engine's input block (the main
    /// process's obj+0xE4C: words 0-15 the second codec word's channel, 16-31 the first);
    /// `clock` is the sample clock (0x11B00968). The engine's output (engine+0x80) is copied to
    /// `out_l`/`out_r`.
    pub fn process(
        &mut self,
        input_l: &[Fr32; BLOCK],
        input_r: &[Fr32; BLOCK],
        clock: u32,
        out_l: &mut [Fr32; BLOCK],
        out_r: &mut [Fr32; BLOCK],
    ) {
        self.run(input_l, input_r, clock);
        *out_l = self.out_l;
        *out_r = self.out_r;
    }

    fn run(&mut self, input_l: &[Fr32; BLOCK], input_r: &[Fr32; BLOCK], clock: u32) {
        let active = self.count_active();
        self.render_count = VOICES as i32;
        self.voice_count = VOICES as i32;
        self.steal_voice = NO_VOICE;
        self.active_voices = active;
        if self.voice_budget < active {
            self.steal_oldest(clock);
        }
        for v in &mut self.voices {
            if v.state == STATE_DONE && v.no_window == 0 {
                v.out_l = [0; BLOCK];
                v.out_r = [0; BLOCK];
            }
        }
        self.ramp_gain(clock);
        self.age_onsets(clock);
        self.pick_onset_slots();
        if self.enabled == 0 {
            self.out_l = *input_l;
            self.out_r = *input_r;
            return;
        }
        if self.initialized == 0 {
            for v in &mut self.voices {
                v.index = self.next_index;
                self.next_index = self.next_index.wrapping_add(1);
            }
            self.initialized = 1;
            return;
        }
        for i in 0..BLOCK {
            self.record_sample(i, input_l[i], input_r[i], clock);
        }
        self.render_voices(clock);
        self.sum_voices();
        if self.delay.on != 0 {
            self.delay.process(&mut self.out_l, &mut self.out_r);
        }
    }

    /// Over budget: release the playing grain voice that started earliest (before `clock`).
    fn steal_oldest(&mut self, clock: u32) {
        let mut oldest = clock;
        for (i, v) in self.voices.iter().enumerate() {
            if v.active == 1 && v.trigger_time < oldest && v.no_window == 0 {
                self.steal_voice = i as i32;
                oldest = v.trigger_time;
            }
        }
        if self.steal_voice != NO_VOICE {
            self.release_voice_now(self.steal_voice);
        }
    }

    /// The engine gain's step toward its target, passed on as the delay level.
    fn ramp_gain(&mut self, clock: u32) {
        let (g, t) = (self.gain, self.gain_target);
        if g < t {
            self.gain = add_sat(g, self.fade_step).min(t);
        } else if t < g {
            self.gain = add_sat(self.fade_step.wrapping_neg(), g).max(t);
        } else {
            return;
        }
        self.set_delay_level(fr32_to_f(self.gain), clock);
    }

    /// Applies a new onset window, the clear request, and recomputes every slot's age and
    /// validity (advancing the onset times while frozen).
    fn age_onsets(&mut self, clock: u32) {
        let h = &mut self.onsets;
        if self.onset_window_changed != 0 {
            for i in 0..ONSET_SLOTS {
                if self.onset_window < h.age[i] && self.hold == HOLD_OFF {
                    h.pos[i] = ONSET_EMPTY;
                    h.age[i] = ONSET_EMPTY as u32;
                    h.valid[i] = 0;
                }
            }
            self.onset_window_changed = 0;
            self.onset_window = self.onset_window_req;
        }
        if self.clear_onsets != 0 && self.hold == HOLD_OFF {
            h.pos = [ONSET_EMPTY; ONSET_SLOTS];
            h.age = [ONSET_EMPTY as u32; ONSET_SLOTS];
            h.valid = [0; ONSET_SLOTS];
            self.clear_onsets = 0;
        }
        if self.clear_trigger_times != 0 {
            for v in &mut self.voices {
                v.trigger_time = 0;
            }
            self.clear_trigger_times = 0;
        }
        for i in 0..ONSET_SLOTS {
            if self.hold == HOLD_FROZEN {
                let t = h.time[i].wrapping_add(FROZEN_STEP);
                h.time[i] = if (CLOCK_WRAP as u32) < t {
                    t.wrapping_sub(CLOCK_WRAP as u32)
                } else {
                    t
                };
            }
            let age = wrap_once(clock.wrapping_sub(h.time[i]) as i32, CLOCK_WRAP) as u32;
            h.age[i] = age;
            let mut valid = 1;
            if self.hold == HOLD_OFF && (self.onset_window < age || h.pos[i] == ONSET_EMPTY) {
                h.age[i] = ONSET_EMPTY as u32;
                valid = 0;
            }
            h.valid[i] = valid;
        }
        if self.hold == HOLD_FROZEN {
            self.hold_clock = wrap_once(self.hold_clock.wrapping_add(BLOCK as i32), CLOCK_WRAP);
        }
    }

    /// Each onset-following voice's slot (`onset_slot`) by its onset mode.
    fn pick_onset_slots(&mut self) {
        let next = self.onset_next;
        let slots = ONSET_SLOTS as i32;
        for k in 0..VOICES {
            let v = &self.voices[k];
            if v.onset_follow != 1 {
                continue;
            }
            let slot = match v.onset_mode {
                0 => wrap_once(next.wrapping_sub(v.onset_offset), slots) as u32,
                1 => wrap_once(next.wrapping_sub(i32::from(v.index)), slots) as u32,
                2 => {
                    let r = self.rng.range(0, v.onset_offset);
                    wrap_once((next - 1).wrapping_sub(r), slots) as u32
                }
                3 => {
                    // The nearest onset older than the voice's interval, among slots 0-11.
                    let mut s = NO_SLOT;
                    for j in 0..VOICES {
                        let d = self.write_pos.wrapping_sub(self.onsets.pos[j]) as u32;
                        if v.interval < d && self.onsets.valid[j] != 0 {
                            s = j as u32;
                        }
                    }
                    s
                }
                4 => v.onset_offset as u32,
                _ => NO_SLOT,
            };
            self.voices[k].onset_slot = slot;
        }
    }

    /// One input sample pair: the engine gain, the feedback voice, and the record buffer.
    fn record_sample(&mut self, i: usize, in_l: Fr32, in_r: Fr32, clock: u32) {
        let mut x_r = mul_fr_t(in_r, self.gain);
        let mut x_l = mul_fr_t(in_l, self.gain);
        if self.feedback > 0 && self.delay.on == 0 {
            self.feedback_sample(i);
            let [f_l, f_r] = self.delay.filter_out;
            if self.pan_centred == 0 {
                x_l = add_sat(x_l, f_r);
                x_r = add_sat(x_r, f_l);
            } else {
                x_l = add_sat(x_l, f_l);
                x_r = add_sat(x_r, f_r);
            }
        }
        let wp = self.write_pos;
        match self.hold {
            HOLD_OFF => {
                if self.record_level < RECORD_LEVEL_SNAP {
                    smooth(&mut self.record_level, 0x7FFF_FFFF, RECORD_LEVEL_RATE);
                    let g = self.record_level;
                    self.record.write(wp, mul_fr_t(x_l, g), mul_fr_t(x_r, g));
                } else {
                    self.record.write(wp, x_l, x_r);
                }
            }
            HOLD_FROZEN => {
                if clock < self.hold_until {
                    if self.hold_settle_until < clock {
                        smooth(&mut self.record_level, 0, RECORD_LEVEL_RATE);
                    }
                    let g = self.record_level;
                    let keep = add_sat(g.wrapping_neg(), 0x7FFF_FFFF);
                    let (old_l, old_r) = self.record.read(wp);
                    let l = add_sat(mul_fr_t(mul_fr_t(x_l, g), g), mul_fr_t(old_l, keep));
                    let r = add_sat(mul_fr_t(mul_fr_t(x_r, g), g), mul_fr_t(old_r, keep));
                    self.record.write(wp, l, r);
                }
            }
            _ => return,
        }
        self.write_pos = wrap_once(wp + 1, RECORD_LEN);
    }

    /// The feedback voice's previous output sample `i`, doubled, scaled and filtered (the
    /// delay's filter, FUN_080B8544), cross-fading between voices when the requested one
    /// changes.
    fn feedback_sample(&mut self, i: usize) {
        let fb = self.feedback;
        let (src, amount) = if self.feedback_req == self.feedback_voice {
            if self.feedback_from == self.feedback_voice {
                (self.feedback_from, fb)
            } else {
                (self.feedback_voice, mul_fr_t(fb, self.feedback_xfade))
            }
        } else {
            (self.feedback_from, mul_fr_t(fb, self.feedback_xfade))
        };
        // The firmware indexes the voice unchecked; the indexes are voice numbers. One past the
        // 12 (a bad setter argument or restored state) feeds silence instead of panicking.
        let (out_l, out_r) = usize::try_from(src)
            .ok()
            .and_then(|k| self.voices.get(k))
            .map_or((0, 0), |v| (v.out_l[i], v.out_r[i]));
        let l = mul_fr_t(out_l.wrapping_shl(1), amount);
        let r = mul_fr_t(out_r.wrapping_shl(1), amount);
        let (fl, fr) = self.delay.filter.process_sample(l, r);
        self.delay.filter_out = [fl, fr];
        if self.feedback_req == self.feedback_voice {
            if self.feedback_from != self.feedback_voice {
                self.feedback_xfade = add_sat(self.feedback_xfade, FEEDBACK_XFADE_STEP);
                if self.feedback_xfade == 0x7FFF_FFFF {
                    self.feedback_from = self.feedback_voice;
                }
            }
        } else {
            self.feedback_xfade = add_sat(self.feedback_xfade, -FEEDBACK_XFADE_STEP);
            if self.feedback_xfade < 0 {
                self.feedback_xfade = 0;
                self.feedback_voice = self.feedback_req;
            }
        }
    }

    /// Renders every voice that is not done (or is on the live path).
    fn render_voices(&mut self, clock: u32) {
        let tempo = self.tempo_table();
        let mut i = 0;
        // The firmware loops to `render_count` unchecked; the process sets it to 12 first, and
        // the bound keeps a restored count above 12 from indexing past the voices.
        while i < self.render_count.min(VOICES as i32) {
            self.current_voice = i;
            let k = i as usize;
            let v = &self.voices[k];
            if v.state != STATE_DONE || v.no_window == 1 {
                let ctx = RenderCtx {
                    trigger: TriggerCtx {
                        write_pos: self.write_pos,
                        restart: true,
                        clock,
                        voice_count: self.voice_count,
                        random_len_max: self.random_len_max,
                        hold_settle_until: self.hold_settle_until,
                        tempo_lengths: &tempo,
                        onsets: &self.onsets,
                    },
                    release_step: self.release_step,
                    fades: &self.fades,
                };
                let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
                self.voices[k].render(&ctx, &mut self.rng, &self.record, &mut l, &mut r);
            }
            i += 1;
        }
    }

    /// Sums the voices' blocks into the output, each through its gain ramp and the engine
    /// gain (the sum wraps; it does not saturate).
    fn sum_voices(&mut self) {
        self.out_l = [0; BLOCK];
        self.out_r = [0; BLOCK];
        let mut i = 0;
        while i < self.render_count.min(VOICES as i32) {
            let v = &mut self.voices[i as usize];
            if v.gain_now != v.gain_level {
                self.voice_gain_step = abs_sat(sub_sat(v.gain_level, v.gain_now)) >> 4;
            }
            for j in 0..BLOCK {
                self.current_voice = i;
                let (now, target) = (v.gain_now, v.gain_level);
                if now < target {
                    v.gain_now = add_sat(now, self.voice_gain_step).min(target);
                } else if target < now {
                    v.gain_now = add_sat(now, self.voice_gain_step.wrapping_neg()).max(target);
                }
                let g = mul_fr_t(v.gain_now, self.gain);
                self.out_l[j] = self.out_l[j].wrapping_add(mul_fr_t(v.out_l[j], g));
                self.out_r[j] = self.out_r[j].wrapping_add(mul_fr_t(v.out_r[j], g));
            }
            v.gain_now = v.gain_level;
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_level_rate_is_the_firmware_immediate() {
        assert_eq!(RECORD_LEVEL_RATE.to_bits(), 0x3727_C5AC);
    }

    #[test]
    fn first_process_assigns_indexes_then_records() {
        let mut e = GrainEngine::new();
        e.enabled = 1;
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        let x = [0x1000_0000; BLOCK];
        e.process(&x, &x, 0, &mut l, &mut r);
        assert_eq!(e.initialized, 1);
        assert!(e
            .voices
            .iter()
            .enumerate()
            .all(|(i, v)| v.index as usize == i));
        assert_eq!(e.write_pos, 0);
        e.gain = 0x7FFF_FFFF;
        e.record_level = 0x7FFF_FFFF;
        e.process(&x, &x, 16, &mut l, &mut r);
        assert_eq!(e.write_pos, 16);
        assert_eq!(e.record.read(3), (0x0FFF_FFFF, 0x0FFF_FFFF));
    }

    #[test]
    fn onsets_age_and_expire() {
        let mut e = GrainEngine::new();
        e.enabled = 1;
        e.initialized = 1;
        e.onset_window = 100;
        assert!(e.record_onset(1000));
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        e.process(&[0; BLOCK], &[0; BLOCK], 1050, &mut l, &mut r);
        assert_eq!((e.onsets.age[0], e.onsets.valid[0]), (50, 1));
        e.process(&[0; BLOCK], &[0; BLOCK], 1101, &mut l, &mut r);
        assert_eq!(e.onsets.valid[0], 0);
    }

    /// Firmware-unchecked voice indexes (a bad argument or restored state) must not panic in
    /// the audio path.
    #[test]
    fn out_of_range_voice_indexes_do_not_panic() {
        let mut e = GrainEngine::new();
        e.enabled = 1;
        e.initialized = 1;
        e.voice_budget = 12;
        for v in &mut e.voices {
            v.state = STATE_DONE;
        }
        assert_eq!(e.find_idle_voice(-3, 40), 0);
        e.feedback_from = 50;
        e.feedback_voice = -2;
        e.feedback = 0x4000_0000;
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        e.process(&[0; BLOCK], &[0; BLOCK], 64, &mut l, &mut r);
        e.length_voice = 99;
        e.reset_defaults(80);
        // The render and the sum, entered directly with a restored count above 12.
        e.render_count = 13;
        e.render_voices(96);
        e.sum_voices();
    }

    #[test]
    fn over_budget_releases_the_oldest_voice() {
        let mut e = GrainEngine::new();
        // Disabled: the steal happens, then the input passes through (no render).
        e.enabled = 0;
        e.voice_budget = 1;
        for (i, t) in [(2, 500), (5, 300), (7, 900)] {
            e.voices[i].active = 1;
            e.voices[i].trigger_time = t;
        }
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        e.process(&[0; BLOCK], &[0; BLOCK], 1000, &mut l, &mut r);
        assert_eq!(e.steal_voice, 5);
        assert_eq!(e.voices[5].releasing, 1);
        assert_eq!(e.active_voices(), 3);
    }
}

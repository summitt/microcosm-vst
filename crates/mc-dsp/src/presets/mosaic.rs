//! MOSAIC A–D (presets 20–23; re/findings/preset-mosaic.md): the apply callbacks 0x8C048D94
//! (A) and 0x8C049134 (B–D's shared part) and the per-tick callback FUN_8C0498B0 that all four
//! register (with the variant 0–3). Every 1 ms tick the callback launches up to three
//! tempo-length grains through two grain launchers, sets each voice's speed from the variant's
//! speed set when its step counter moves, glides the voice gains and filter cutoffs toward
//! targets from how recent each voice's onset is, and drives the engine delay from Activity
//! and Repeats. The four variants share one state, as in the firmware.

use super::control::{elapsed, glide, GLIDE_OFFSET};
use super::{PresetId, PresetProgram, ProgramCtx};
use crate::rom::{f2i, f2u, i2f, u2f};
use crate::voice::LaunchArgs;

/// Voice speed modes the speed sets use (the voice's speed byte: 0 normal, 1 double, 2 quad,
/// 3 half).
const NORMAL: u32 = 0;
const DOUBLE: u32 = 1;
const QUAD: u32 = 2;
const HALF: u32 = 3;
const VOICES: usize = 12;

/// Each variant's speed per voice, set on every step (manual p.7: A normal and double, B
/// normal and half, C all double, D half, normal, double and quad). Voices 9–11 are normal
/// except in C.
const SPEED_SETS: [[u32; VOICES]; 4] = {
    let mut s = [[NORMAL; VOICES]; 4];
    let mut i = 0;
    while i < 9 {
        if i % 2 == 0 {
            s[0][i] = DOUBLE;
            s[1][i] = HALF;
            s[3][i] = DOUBLE;
        } else {
            s[3][i] = if i % 4 == 1 { HALF } else { QUAD };
        }
        i += 1;
    }
    let mut v = 0;
    while v < VOICES {
        s[2][v] = DOUBLE;
        v += 1;
    }
    s
};

/// Steps per pattern (the descriptors' +0xC): A–C 8, D 2.
const STEPS: [u32; 4] = [8, 8, 8, 2];
/// The applies' maximum voice index (0x0800D450).
const MAX_VOICE_INDEX: i32 = 10;
/// Voice levels the applies set: A 0.6, B–D 0.9.
const LEVEL_A: f32 = 0.6;
const LEVEL_BCD: f32 = 0.9;
/// The step counter's modulus and period multiplier (FUN_080D7490(app, trigger, 4, 1.0)).
const COUNTER_STEPS: i32 = 4;
/// Mix law input above which the detector attacks in 250 samples, below which in 5; release
/// 25 000 samples.
const MIX_SPLIT: f32 = 0.1;
const ATTACK_WET: f32 = 250.0;
const ATTACK_DRY: f32 = 5.0;
const RELEASE: f32 = 25_000.0;
/// Launch arguments common to the three sites.
const LAUNCH_END_VOICE: i32 = 10;
const LAUNCH_GAIN: f32 = 1.2;
/// Interval multipliers of the three launch sites.
const INTERVAL_MULTS: [f32; 3] = [1.0, 0.5, 1.5];
/// Delay times are set every 100 ticks.
const DELAY_PERIOD: i32 = 100;
/// Gain and cutoff targets are recomputed every 5 ticks.
const TARGET_PERIOD: i32 = 5;
/// A voice triggered within this many samples after the frozen onset clock counts as "near".
const NEAR_ONSET: u32 = 500;
/// The voice gains glide up `1.00192 v + 0.0001` / down `0.99808 v - 0.0001`.
const GAIN_UP: f32 = 1.001_92;
const GAIN_DOWN: f32 = 0.998_08;
/// The cutoffs glide up `1.1 v + 0.0001` / down `0.9 v - 0.0001`.
const CUTOFF_UP: f32 = 1.1;
const CUTOFF_DOWN: f32 = 0.9;
/// The meter decays by `0.995 v - 0.0001` (or grows back toward 0 by `1.005 v + 0.0001`).
const METER_DOWN: f32 = 0.995;
const METER_UP: f32 = 1.005;

/// The MOSAIC program's state (the firmware's globals; addresses in brackets).
#[derive(Debug, Clone, PartialEq)]
pub struct MosaicState {
    /// Launch sites in use, `count(4, Activity)` 0..=3 [0x8C04AA3C].
    pub sites: i32,
    /// `count(2, Repeats) + 1`, reset to 0 before the launches [0x8C04AA40].
    pub repeats_n: u32,
    /// How recent the frozen onset clock is, 1 → 0 over the onset window [0x8C04AA48].
    pub recency: f32,
    /// Onset window in ms [0x8C04AA4C] and samples [0x8C04AA50] (from Repeats).
    pub window_ms: f32,
    pub window: f32,
    /// The launches' earliest clocks for the second and third site [0x8C04AA60, +0x64].
    pub site_time: [u32; 2],
    /// Voices left under the budget [0x8C04AA6C].
    pub free: i32,
    /// The voice level of the last target pass [0x11801C4C] and the one last applied
    /// [0x11801C50].
    pub level: f32,
    pub level_applied: f32,
    /// The detector attack last set [0x11801C54].
    pub attack: f32,
    /// The step counter's step [0x11801C58] and the one the speeds were last set for
    /// [0x11801C5C].
    pub step: i32,
    pub step_applied: i32,
    /// Tick counters of the delay times [0x11801C64] and of the target pass [0x11801C68].
    pub delay_ticks: i32,
    pub target_ticks: i32,
    /// Launch meter [0x11801C6C] (drives the display only).
    pub meter: f32,
    /// Per voice: filter cutoff [0x8C00022C], gain target [0x8C0002EC], gain [0x8C00031C].
    pub cutoff: [f32; VOICES],
    pub gain_target: [f32; VOICES],
    pub gain: [f32; VOICES],
    /// Count of "near" targets on a fast voice [0x119006F4] (no reader found).
    pub near_count: u32,
}

impl Default for MosaicState {
    fn default() -> Self {
        Self {
            sites: 0,
            repeats_n: 0,
            recency: 0.0,
            window_ms: 0.0,
            window: 0.0,
            site_time: [0; 2],
            free: 0,
            level: 0.0,
            level_applied: 0.0,
            attack: 0.0,
            step: 0,
            step_applied: 0,
            delay_ticks: 0,
            target_ticks: 0,
            meter: 0.0,
            cutoff: [0.0; VOICES],
            gain_target: [0.0; VOICES],
            gain: [0.0; VOICES],
            near_count: 0,
        }
    }
}

/// MOSAIC A–D.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mosaic {
    /// The variant whose callback is registered, 0 = A … 3 = D.
    pub variant: u8,
    pub state: MosaicState,
}

/// `variant` (0 = A … 3 = D) as a table index; above 3 reads as D.
fn variant_index(variant: u8) -> usize {
    usize::from(variant.min(3))
}

/// FUN_080E2B04(n, x): `min(f2i((n - 1) x + 0.5), n - 1)`, a knob as a count 0..n-1.
pub fn knob_count(n: i32, x: f32) -> i32 {
    let p = n - 1;
    f2i(i2f(p) * x + 0.5).min(p)
}

/// The firmware's inline "negative" test (sign set, not -0, not NaN).
fn below_zero(x: f32) -> bool {
    let b = x.to_bits() as i32;
    b <= 0xFF80_0000_u32 as i32 && b != i32::MIN
}

/// The firmware's inline "positive" test (sign clear, not +0, not NaN).
fn above_zero(x: f32) -> bool {
    let b = x.to_bits() as i32;
    b > 0 && b <= 0x7F80_0000
}

impl Mosaic {
    pub fn new(variant: u8) -> Self {
        Self {
            variant: variant.min(3),
            state: MosaicState::default(),
        }
    }

    /// The variant as a table index. `variant` is public (a restored state sets it): one
    /// above 3 is read as D rather than indexing past the tables in the audio path.
    fn variant_index(&self) -> usize {
        variant_index(self.variant)
    }

    /// The speed set of the variant (one speed mode per voice).
    pub fn speed_set(&self) -> [u32; VOICES] {
        SPEED_SETS[self.variant_index()]
    }

    /// `1 - min(elapsed(clock, t) / window, 1)` (FUN_8C049834 and FUN_8C04978C): 1 at `t`,
    /// falling to 0 over the onset window.
    fn recency(&self, clock: u32, t: u32) -> f32 {
        let w = self.state.window;
        let f = if clock < t.wrapping_add(f2u(w)) {
            i2f(elapsed(clock, t) as i32) / w
        } else {
            1.0
        };
        1.0 - f
    }

    /// The apply: A's 0x8C048D94 (`a`) or B–D's shared 0x8C049134. Both reset the engine and
    /// run the same setters; A then sets voice level 0.6 and the speed and fractional-rate
    /// defaults, B–D voice level 0.9 and the start times of the second and third launch sites.
    /// (The callback registration is the layer's.)
    fn apply_common(&mut self, ctx: &mut ProgramCtx<'_>, a: bool) {
        let clock = ctx.clock.sample_clock;
        let e = &mut *ctx.engine;
        e.reset_defaults(clock);
        ctx.governor.max_index = MAX_VOICE_INDEX;
        e.set_tempo_free_all(1);
        e.set_trigger_mode_all(1);
        e.set_interval_mode_all(4);
        e.set_interval_all(0);
        e.set_filter_on_all(1);
        e.set_sync_division_all(6);
        if a {
            for v in &mut e.voices {
                v.set_level(LEVEL_A);
            }
            e.set_pan_centred_all(0);
            e.set_speed_mode_all(0);
            e.set_frac_rate_all(0);
            e.delay.on = 1;
        } else {
            e.set_pan_centred_all(0);
            e.delay.on = 1;
            for v in &mut e.voices {
                v.set_level(LEVEL_BCD);
            }
            let sp = f2u(ctx.clock.scaled_period);
            let base = if ctx.hold { clock } else { e.hold_clock as u32 };
            self.state.site_time = [
                base.wrapping_add(sp.wrapping_mul(2)),
                base.wrapping_add(sp.wrapping_mul(4)),
            ];
        }
        ctx.clock.sync_engine(e);
    }

    /// One launch site (FUN_080BE45E with launcher state `l`).
    fn launch(
        &self,
        ctx: &mut ProgramCtx<'_>,
        l: usize,
        site: usize,
        len: f32,
        forced: bool,
    ) -> bool {
        let args = LaunchArgs {
            interval_scale: ctx.clock.scaled_period,
            len_alt: u2f(ctx.clock.period),
            window: u32::from(ctx.knobs.shape),
            first_voice: 0,
            end_voice: LAUNCH_END_VOICE,
            len,
            onset: 1,
            interval_mult: INTERVAL_MULTS[site],
            gain: LAUNCH_GAIN,
            follow_onsets: 1,
            lag: self.state.repeats_n.wrapping_mul(2),
            random_len: 0.0,
            copy_speed: ctx.gains.mix,
            forced: i32::from(forced),
        };
        ctx.engine.launch_grain(l, &args, ctx.clock.sample_clock)
    }

    /// The time after a launch from which the next site may launch: `n` step periods after
    /// the frozen onset clock (Hold off) or the clock (Hold on; always 2 periods).
    fn site_after(&self, ctx: &ProgramCtx<'_>, n: u32) -> u32 {
        let sp = f2u(ctx.clock.scaled_period);
        if ctx.hold {
            ctx.clock.sample_clock.wrapping_add(sp.wrapping_mul(2))
        } else {
            (ctx.engine.hold_clock as u32).wrapping_add(sp.wrapping_mul(n))
        }
    }

    /// The gain and cutoff target pass (every 5 ticks).
    fn update_targets(&mut self, ctx: &mut ProgramCtx<'_>) {
        let clock = ctx.clock.sample_clock;
        for i in 0..VOICES {
            let e = &*ctx.engine;
            let t0 = e.voices[i].trigger_time;
            let speed = e.speed_mode(i);
            let mut t = self.recency(clock, t0);
            if !ctx.hold {
                if speed == 1 {
                    t *= 0.75;
                } else if speed == 2 {
                    t *= 0.65;
                }
            }
            if 0.2 < e.onset_closeness(i) {
                t *= e.onset_closeness(i) / 0.75;
            }
            if 1.0 < t {
                t = 1.0;
            }
            self.state.gain_target[i] = t;
            let hc = e.hold_clock as u32;
            let fast = speed == 1 || speed == 2;
            let near = t0 <= hc.wrapping_add(NEAR_ONSET) && hc <= t0;
            let cut = if near {
                if fast {
                    self.state.near_count = self.state.near_count.wrapping_add(1);
                    0.8
                } else {
                    0.97
                }
            } else {
                let target = if fast {
                    t * 0.100_000_024 + 0.7
                } else {
                    0.270_000_04 * t + 0.7
                };
                glide(self.state.cutoff[i], target, CUTOFF_UP, CUTOFF_DOWN)
            };
            self.state.cutoff[i] = cut;
            let e = &mut *ctx.engine;
            e.set_voice_gain(i as i32, self.state.gain[i]);
            e.set_voice_cutoff(i, cut);
        }
        let n = ctx.engine.count_active().min(6);
        let mut x = 1.0 - i2f(n) * 0.0625;
        if 1.0 < x {
            x = 1.0;
        }
        let g = ctx.control.level_glide(ctx.looper);
        let mut level = if x < g { x } else { g };
        if self.variant == 1 || self.variant == 3 {
            level *= 0.9;
        }
        self.state.level = level;
        if self.state.level_applied != level || self.state.step == 0 {
            for v in &mut ctx.engine.voices {
                v.set_level(level);
            }
            self.state.level_applied = level;
        }
        self.state.target_ticks = 0;
    }
}

impl PresetProgram for Mosaic {
    fn steps(&self) -> u32 {
        STEPS[self.variant_index()]
    }

    /// 0x8C048D94 (A) / 0x8C048F40, 0x8C048FE4, 0x8C049088 (B–D, through 0x8C049134).
    fn apply(&mut self, preset: PresetId, ctx: &mut ProgramCtx<'_>) {
        self.variant = preset.variant();
        self.apply_common(ctx, self.variant == 0);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    /// FUN_8C0498B0(variant, trigger), every 1 ms tick.
    fn control_tick(&mut self, trigger: bool, ctx: &mut ProgramCtx<'_>) {
        let clock = ctx.clock.sample_clock;
        let st = &mut self.state;
        st.sites = knob_count(4, ctx.knobs.activity);
        let mix = ctx.gains.mix;
        let det = &mut ctx.control.detector.coefs;
        let attack = if MIX_SPLIT < mix {
            Some(ATTACK_WET)
        } else if mix < MIX_SPLIT {
            Some(ATTACK_DRY)
        } else {
            None
        };
        if let Some(a) = attack {
            if det.attack.to_bits() != a.to_bits() {
                st.attack = a;
                det.set_attack(a);
                det.set_release(RELEASE);
            }
        }
        st.repeats_n = (knob_count(2, ctx.knobs.repeats) + 1) as u32;
        st.step = ctx
            .control
            .next_step(trigger, COUNTER_STEPS, 1.0, ctx.clock, ctx.looper);
        let mut forced = false;
        if trigger {
            ctx.engine.hold_clock = clock as i32;
            forced = true;
        }
        if st.step != st.step_applied {
            st.step_applied = st.step;
            for (i, &s) in SPEED_SETS[variant_index(self.variant)].iter().enumerate() {
                ctx.engine.set_speed_mode(i, s);
            }
            if ctx.control.onset && ctx.control.menu_flag == 0 && !trigger {
                let hc = ctx.engine.hold_clock as u32;
                if ctx.control.step_period(ctx.clock) < elapsed(clock, hc) {
                    ctx.control.timed_onset(clock, ctx.engine);
                }
                let hc = ctx.engine.hold_clock as u32;
                if f2u(0.5 * st.window) <= elapsed(clock, hc) && !ctx.hold {
                    ctx.engine.hold_clock = clock as i32;
                }
            }
        }
        let e = &mut *ctx.engine;
        e.set_interval_mode_all(4);
        if ctx.hold && e.active_voices == 0 {
            forced = true;
        }
        st.repeats_n = 0;
        let sp = ctx.clock.scaled_period;
        let len = if 0.5 < ctx.knobs.repeats {
            sp * 4.0
        } else {
            sp * 2.0
        };
        let budget = e.voice_budget;
        st.free = (budget - 1) - e.count_active();
        if st.free < 0 {
            st.free = 0;
        }
        let mut launched = 0;
        let mut r = self.launch(ctx, 0, 0, len, forced);
        let mut t = 0;
        if r {
            self.state.free -= 1;
            t = self.site_after(ctx, 2);
            launched = 1;
        }
        self.state.site_time[0] = t;
        if self.state.sites >= 2 && t < clock && (!r || ctx.hold) && self.state.free > 0 {
            r = self.launch(ctx, 1, 1, len, forced);
        }
        let mut t = 0;
        if r {
            launched += 1;
            self.state.free -= 1;
            t = self.site_after(ctx, 4);
        }
        self.state.site_time[1] = t;
        if self.state.sites >= 3 && t < clock && (!r || ctx.hold) && self.state.free > 0 {
            r = self.launch(ctx, 1, 2, len, forced);
        }
        let st = &mut self.state;
        st.delay_ticks += 1;
        if r {
            launched += 1;
        }
        let e = &mut *ctx.engine;
        if st.delay_ticks == DELAY_PERIOD {
            let ms = ctx.clock.scaled_period_ms;
            e.delay.set_times(2.0 * ms, ms * 2.0 + 14.0);
            st.delay_ticks = 0;
        }
        let act = ctx.knobs.activity;
        if act < 0.4 {
            e.set_delay_level(0.0, clock);
        } else {
            e.set_delay_level((act - 0.4) * 0.7 / 0.6, clock);
        }
        let rep = ctx.knobs.repeats;
        let space = ctx.gains.space;
        if rep < 0.4 {
            e.set_delay_feedback(0.0, clock);
        } else if rep < 0.7 {
            let k = (rep - 0.4) * 0.45 / 0.299_999_98;
            e.set_delay_feedback((1.0 - space) * k, clock);
        } else {
            let mut s = space * 2.0;
            if 1.0 < s {
                s = 1.0;
            }
            e.set_delay_feedback((1.0 - s) * 0.45, clock);
        }
        st.window_ms = if rep < 0.5 {
            4450.0 * rep / 0.5 + 550.0
        } else {
            (rep - 0.5) * 20_000.0 / 0.5 + 5000.0
        };
        st.window = st.window_ms * 48.0;
        let hc = e.hold_clock as u32;
        let rec = {
            let w = st.window;
            let f = if clock < hc.wrapping_add(f2u(w)) {
                i2f(elapsed(clock, hc) as i32) / w
            } else {
                1.0
            };
            1.0 - f
        };
        st.recency = if below_zero(rec) { 0.0 } else { rec };
        e.set_onset_window(f2u(st.window), clock);
        e.set_direction_all(u32::from(ctx.control.reverse));
        for i in 0..VOICES {
            st.gain[i] = glide(st.gain[i], st.gain_target[i], GAIN_UP, GAIN_DOWN);
        }
        st.target_ticks += 1;
        if st.target_ticks == TARGET_PERIOD {
            self.update_targets(ctx);
        }
        let st = &mut self.state;
        st.meter = if launched > 0 {
            1.0
        } else {
            let m = st.meter;
            if below_zero(m) {
                let n = METER_UP * m + GLIDE_OFFSET;
                if above_zero(n) {
                    0.0
                } else {
                    n
                }
            } else if above_zero(m) {
                let n = METER_DOWN * m - GLIDE_OFFSET;
                if below_zero(n) {
                    0.0
                } else {
                    n
                }
            } else {
                m
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::{program_for, ProgramLayer, DESCRIPTOR_STEPS};

    #[test]
    fn a_variant_out_of_range_reads_as_d() {
        let m = Mosaic {
            variant: 7,
            ..Mosaic::new(0)
        };
        assert_eq!(m.speed_set(), Mosaic::new(3).speed_set());
        assert_eq!(m.steps(), Mosaic::new(3).steps());
    }

    /// The decimal constants give the binary32 immediates the step code loads.
    #[test]
    fn constants_are_the_firmware_immediates() {
        let pairs: [(f32, u32); 16] = [
            (GAIN_UP, 0x3F80_3EEA),
            (GAIN_DOWN, 0x3F7F_822C),
            (CUTOFF_UP, 0x3F8C_CCCD),
            (CUTOFF_DOWN, 0x3F66_6666),
            (METER_UP, 0x3F80_A3D7),
            (METER_DOWN, 0x3F7E_B852),
            (GLIDE_OFFSET, 0x38D1_B717),
            (0.100_000_024, 0x3DCC_CCD0),
            (0.270_000_04, 0x3E8A_3D72),
            (0.299_999_98, 0x3E99_9999),
            (0.45, 0x3EE6_6666),
            (0.65, 0x3F26_6666),
            (0.97, 0x3F78_51EC),
            (LAUNCH_GAIN, 0x3F99_999A),
            (LEVEL_A, 0x3F19_999A),
            (LEVEL_BCD, 0x3F66_6666),
        ];
        for (x, bits) in pairs {
            assert_eq!(x.to_bits(), bits, "{x}");
        }
    }

    #[test]
    fn speed_sets_follow_the_manual() {
        assert_eq!(SPEED_SETS[0], [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0]);
        assert_eq!(SPEED_SETS[1], [3, 0, 3, 0, 3, 0, 3, 0, 3, 0, 0, 0]);
        assert_eq!(SPEED_SETS[2], [1; 12]);
        assert_eq!(SPEED_SETS[3], [1, 3, 1, 2, 1, 3, 1, 2, 1, 0, 0, 0]);
    }

    #[test]
    fn programs_exist_for_mosaic_only() {
        for p in 0..crate::FACTORY_COUNT {
            let prog = program_for(PresetId(p));
            assert_eq!(prog.is_some(), (20..=23).contains(&p), "preset {p}");
            if let Some(prog) = prog {
                assert_eq!(prog.steps(), u32::from(DESCRIPTOR_STEPS[usize::from(p)]));
            }
        }
        let mut l = ProgramLayer::new();
        assert!(l.program(PresetId(22)).is_some() && l.program(PresetId(0)).is_none());
        assert_eq!(l.mosaic_mut().variant, 0);
    }

    #[test]
    fn knob_count_rounds_and_caps() {
        assert_eq!(knob_count(4, 0.0), 0);
        assert_eq!(knob_count(4, 0.5), 2);
        assert_eq!(knob_count(4, 1.0), 3);
        assert_eq!(knob_count(4, 9.0), 3);
        assert_eq!(knob_count(2, 0.25), 0);
    }
}

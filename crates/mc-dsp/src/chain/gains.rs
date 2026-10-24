//! The gain stages of the main block process (spec: `re/findings/chain-gains.md`): the ramped
//! gains that FUN_11A027F0 advances once per block (dry, wet, Space, reverb send, loop level,
//! the effect path's gains, the reverb parameter smoothers, the relay fade), their setters (the
//! Mix law FUN_11A01E82, the Space law FUN_11A01F4A, effect volume FUN_11A02C18, loop level
//! FUN_11A0179A, engage/bypass, mute FUN_11A02450) and the mute fade on obj+0x94 at the start of
//! the main process.
//!
//! Every gain is a [`Ramp`]: a fract32 value that moves toward its target by a fixed step per
//! tick and stops on it. Where the firmware writes the per-sample values to a buffer, the block
//! returns them in a [`GainBlock`]; the scalar gains are read from the struct after the block.
//! Field names say what each gain scales in the main process; each field's doc names its
//! audio-object offsets (value / target / step, and the buffer).

use crate::fixed::{abs_sat, add_sat, mul_fr_t, sub_sat, Fr32};
use crate::rom::f_to_fr32;
use crate::BLOCK;

/// Unity gain (fract32 `0x7FFFFFFF`).
pub const UNITY: Fr32 = i32::MAX;

/// Step of the reverb send, Space and effect-send ramps: `9.6e-5 * 2^31` truncated (the
/// immediate 0x3254E in FUN_11A027F0), so 0 → unity takes 10 417 ticks.
pub const STEP_SLOW: Fr32 = 0x0003_254E;

/// Step of the loop-level ramp and of the engage/bypass/mute ramp targets: `0.0025 * 2^31`
/// truncated (the immediate 0x51EB85), so 0 → unity takes 400 ticks.
pub const STEP_FAST: Fr32 = 0x0051_EB85;

/// Step of the dry ramp, whatever the step the Mix law computes: `f_to_fr32(1/24000)` (the float
/// 0x382EC33E = 4.1666666e-5 that FUN_11A027F0 converts every block), so 0 → unity takes 24 000
/// samples (0.5 s).
pub const DRY_STEP: Fr32 = 89_478;

/// Rate of the reverb parameter smoothers and of the mute fade: `f_to_fr32(0.001)` (the float
/// 0x3A83126F).
pub const SMOOTH_RATE: Fr32 = 0x0020_C49B;

/// Rate of the relay fade: `f_to_fr32(0.00096)` (the float 0x3A7BA882).
pub const RELAY_FADE_RATE: Fr32 = 0x001F_7510;

/// The mute fade ends (muted) once the gain is at or below this (the word 0x11902B88, written
/// once at start-up).
pub const MUTE_FLOOR: Fr32 = 0xD6;

/// Reverb-send scale per reverb mode (Bright Room, Dark Medium, Large Hall, Ambient): the fourth
/// word of each mode's 10-word parameter record, which the audio object's constructor writes as
/// the floats 0.21, 0.5, 0.24 and 0.6.
pub const REVERB_SEND_SCALE: [f32; 4] = [0.21, 0.5, 0.24, 0.6];

/// One step of a ramp from `x` toward `target` by `step`, saturating, never passing the target.
#[inline]
pub(crate) fn step_toward(x: Fr32, target: Fr32, step: Fr32) -> Fr32 {
    if x < target {
        add_sat(x, step).min(target)
    } else if target < x {
        sub_sat(x, step).max(target)
    } else {
        x
    }
}

/// One step of the firmware's exponential approach (FUN_11A01AEC, and FUN_11A01B46, which
/// returns the value instead of storing it): from above, `x * (1 - r)` down to `target`; from
/// below or within `r` above, straight to `target`.
pub fn approach(x: Fr32, target: Fr32, r: Fr32) -> Fr32 {
    let neg = r.wrapping_neg();
    if add_sat(x, neg) < target {
        target
    } else if x < target {
        add_sat(x, mul_fr_t(x, r)).min(target)
    } else if target < x {
        mul_fr_t(x, add_sat(neg, UNITY)).max(target)
    } else {
        x
    }
}

/// A linear gain ramp: `value` moves toward `target` by `step` per tick (saturating) and stops
/// on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ramp {
    pub value: Fr32,
    pub target: Fr32,
    pub step: Fr32,
}

impl Ramp {
    /// A ramp settled at `value`, with step 0.
    pub fn new(value: Fr32) -> Self {
        Ramp {
            value,
            target: value,
            step: 0,
        }
    }

    /// Sets the target; the step is unchanged.
    pub fn set_target(&mut self, target: Fr32) {
        self.target = target;
    }

    /// Sets the target and the step (FUN_11A01A90 / FUN_11A01AA4 / FUN_11A01AC8).
    pub fn set(&mut self, target: Fr32, step: Fr32) {
        self.target = target;
        self.step = step;
    }

    /// Sets the target and a step that reaches it in 256 ticks: `|target - value| >> 8`
    /// (FUN_11A01E2A / FUN_11A01E56).
    pub fn glide_to(&mut self, target: Fr32) {
        self.target = target;
        self.step = abs_sat(sub_sat(target, self.value)) >> 8;
    }

    /// Advances one sample and returns the new value.
    #[inline]
    pub fn tick(&mut self) -> Fr32 {
        self.value = step_toward(self.value, self.target, self.step);
        self.value
    }

    /// Advances one block and returns the value after each sample.
    pub fn next_block(&mut self) -> [Fr32; BLOCK] {
        std::array::from_fn(|_| self.tick())
    }
}

/// An exponential smoother (FUN_11A01AEC at rate [`SMOOTH_RATE`]), one step per sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Smoother {
    pub value: Fr32,
    pub target: Fr32,
}

/// The per-sample gain vectors of one block (FUN_11A027F0's buffers), and what the block asks of
/// other stages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainBlock {
    /// Reverb send (obj+0x1C7C).
    pub reverb_send: [Fr32; BLOCK],
    /// Space: the reverb's level (obj+0x1BFC).
    pub space_reverb: [Fr32; BLOCK],
    /// Space: the level of the signal around the reverb (obj+0x1C3C).
    pub space_dry: [Fr32; BLOCK],
    /// The effect output, wet plus looper (obj+0x130).
    pub fx_out: [Fr32; BLOCK],
    /// Mix: wet (obj+0x198).
    pub wet: [Fr32; BLOCK],
    /// Mix: dry (obj+0x1DC).
    pub dry: [Fr32; BLOCK],
    /// Looper playback level (obj+0x114C).
    pub loop_level: [Fr32; BLOCK],
    /// A new reverb size (obj+0x9C) to hand to the reverb (the firmware calls FUN_11A0253C with
    /// it before the ramps; the reverb's state is disjoint from the gains).
    pub reverb_resize: Option<f32>,
}

/// The gain stages' state: the fields of the audio object (0x08004780) that FUN_11A027F0, the
/// mute fade and the gain setters read and write. Offsets are given as obj+offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gains {
    /// Mix law: scale of the wet target, set by effect volume (obj+0x00, float).
    pub wet_scale: f32,
    /// Mix law: scale of the dry target (obj+0x04, float; 1.0 from the constructor).
    pub dry_scale: f32,
    /// Mix law input `m` (obj+0x10, float): 0 wet only ... 1 dry only (both full at 0.5).
    pub mix: f32,
    /// Wet gain (obj+0x18C / +0x190 / +0x194; buffer obj+0x198).
    pub wet: Ramp,
    /// Dry gain (obj+0x1D8 / +0x21C / +0x220; buffer obj+0x1DC). `step` is what the Mix law
    /// stores; the block ramps at [`DRY_STEP`] instead.
    pub dry: Ramp,
    /// Space law input after the `< 0.01 → 0` gate (obj+0x118C, float).
    pub space: f32,
    /// Space: reverb level (obj+0x1BF4 / +0x1CBC, step [`STEP_SLOW`]; buffer obj+0x1BFC).
    pub space_reverb: Ramp,
    /// Space: level around the reverb (obj+0x1BF8 / +0x1CC0, step [`STEP_SLOW`]; buffer
    /// obj+0x1C3C).
    pub space_dry: Ramp,
    /// Reverb send (obj+0x14 / +0x18, step [`STEP_SLOW`]; buffer obj+0x1C7C).
    pub reverb_send: Ramp,
    /// The reverb is settled in its mode, so the Space law sets the reverb send (obj+0x228,
    /// byte).
    pub reverb_ready: bool,
    /// Reverb mode 0..=3 (obj+0x22C, word).
    pub reverb_mode: u8,
    /// Requested reverb size (obj+0x9C, float) and the size last handed on (obj+0x98).
    pub reverb_size: f32,
    pub reverb_size_applied: f32,
    /// Two reverb parameters (obj+0x1600 / +0x1604 and obj+0x1608 / +0x160C), smoothed per
    /// sample and passed to the reverb FUN_11A02C94.
    pub reverb_params: [Smoother; 2],
    /// Gain into the effect, third factor (obj+0xC4 / +0xC8, step [`STEP_SLOW`], one tick per
    /// block).
    pub effect_send: Ramp,
    /// Effect output gain on wet plus looper, also the first factor into the effect
    /// (obj+0x124 / +0x128 / +0x12C; buffer obj+0x130).
    pub fx_out: Ramp,
    /// Gain on the grain engine's output (obj+0x170 / +0x174 / +0x178).
    pub engine_out: Ramp,
    /// Gain into the effect, second factor (obj+0x17C / +0x180 / +0x184).
    pub engine_in: Ramp,
    /// Looper playback level (obj+0x1144 / +0x1148, step [`STEP_FAST`]; buffer obj+0x114C).
    pub loop_level: Ramp,
    /// Engaged: the dry gain follows the Mix law (obj+0x10F5, byte); bypassed, it rises to
    /// unity.
    pub engaged: bool,
    /// Engaged, output side (obj+0x10F4, byte).
    pub engaged_out: bool,
    /// A relay change is pending (obj+0x10ED, byte).
    pub relay_pending: bool,
    /// Bypass mode (obj+0x1100, word): 1 holds the dry gain where it is while bypassed (true
    /// bypass, the relay carries the dry signal).
    pub bypass_mode: i32,
    /// Relay fade state (obj+0x10F8, word): 0 rising, 1 falling, 2 up, 3 down.
    pub relay_fade_state: i32,
    /// Relay fade gain (obj+0x10FC).
    pub relay_fade: Fr32,
    /// Mute requested (obj+0x90, byte).
    pub mute_request: bool,
    /// Muted (obj+0x91, byte): the main process outputs silence.
    pub muted: bool,
    /// Mute fade gain (obj+0x94), applied while `muted != mute_request`.
    pub mute: Fr32,
}

impl Default for Gains {
    fn default() -> Self {
        Self::new()
    }
}

impl Gains {
    /// The state the audio object's constructor FUN_11A03D6A leaves (fields it does not write
    /// are zero: the object is zero in the firmware image).
    pub fn new() -> Self {
        let mut g = Gains {
            wet_scale: 1.0,
            dry_scale: 1.0,
            mix: 0.0,
            wet: Ramp::new(0),
            dry: Ramp::new(0),
            space: 0.0,
            space_reverb: Ramp::new(0),
            space_dry: Ramp::new(0),
            reverb_send: Ramp::new(0),
            reverb_ready: false,
            reverb_mode: 3,
            reverb_size: POWER_ON_REVERB_SIZE,
            reverb_size_applied: 0.0,
            reverb_params: [Smoother::default(); 2],
            effect_send: Ramp::new(UNITY),
            fx_out: Ramp::new(0),
            engine_out: Ramp::new(0),
            engine_in: Ramp::new(0),
            loop_level: Ramp::new(0),
            engaged: false,
            engaged_out: false,
            relay_pending: false,
            bypass_mode: 1,
            relay_fade_state: 0,
            relay_fade: 0,
            mute_request: false,
            muted: false,
            mute: 0,
        };
        for r in [
            &mut g.space_reverb,
            &mut g.space_dry,
            &mut g.reverb_send,
            &mut g.effect_send,
        ] {
            r.step = STEP_SLOW;
        }
        g.fx_out.step = STEP_FAST;
        g.engine_out.step = STEP_FAST;
        g.loop_level.step = STEP_FAST;
        g.dry.glide_to(0);
        g.wet.glide_to(f_to_fr32(0.999));
        g
    }

    /// The Mix law (FUN_11A01E82) for `m` in 0..1: below 0.5 the wet gain is full
    /// (`wet_scale`) and the dry gain rises as `2m * dry_scale`; from 0.5, the dry gain is full
    /// and the wet gain falls as `(2 - 2m) * wet_scale`. Both glide to their targets in 256
    /// samples.
    pub fn set_mix(&mut self, m: f32) {
        let twice = 2.0 * m;
        self.mix = m;
        if m >= 0.5 {
            self.wet
                .glide_to(f_to_fr32(((1.0 - twice) + 1.0) * self.wet_scale));
            self.dry.glide_to(f_to_fr32(self.dry_scale));
        } else {
            self.dry.glide_to(f_to_fr32(twice * self.dry_scale));
            self.wet.glide_to(f_to_fr32(self.wet_scale));
        }
    }

    /// Effect volume (FUN_11A02C18): `wet_scale = 0.875 v + 0.125`, then the Mix law again.
    pub fn set_fx_volume(&mut self, v: f32) {
        self.wet_scale = (0.875 * v) / 1.0 + 0.125;
        self.set_mix(self.mix);
    }

    /// The Space law (FUN_11A01F4A) for `q` in 0..1: below 0.01 it is 0. Below 0.5 the level
    /// around the reverb is full and the reverb's level rises as `2q`; from 0.5, the reverb is full
    /// and the level around it falls as `2 - 2q`. When the reverb is settled, the reverb send is
    /// also set, to `min(q / 0.3, 1) * REVERB_SEND_SCALE[mode]` (from `q` before the gate).
    pub fn set_space(&mut self, q: f32) {
        self.space = if q < 0.01 { 0.0 } else { q };
        let send = if q < 0.3 { q / 0.3 } else { 1.0 };
        if self.reverb_ready {
            self.set_reverb_send(send * REVERB_SEND_SCALE[usize::from(self.reverb_mode)]);
        }
        let twice = self.space * 2.0;
        if self.space >= 0.5 {
            self.space_dry.target = f_to_fr32((1.0 - twice) + 1.0);
            self.space_reverb.target = UNITY;
        } else {
            self.space_dry.target = UNITY;
            self.space_reverb.target = f_to_fr32(twice);
        }
    }

    /// The reverb send's target (FUN_11A01F18).
    pub fn set_reverb_send(&mut self, v: f32) {
        self.reverb_send.target = f_to_fr32(v);
    }

    /// The reverb mode the Space law scales the send by (obj+0x22C, written by the reverb's mode
    /// change FUN_11A02B68). Values above 3 are taken as 3.
    pub fn set_reverb_mode(&mut self, mode: u8) {
        self.reverb_mode = mode.min(3);
    }

    /// Loop level (FUN_11A0179A): the loop-level target.
    pub fn set_loop_level(&mut self, v: f32) {
        self.loop_level.target = f_to_fr32(v);
    }

    /// The effect-send target (FUN_11A02C6A).
    pub fn set_effect_send(&mut self, v: f32) {
        self.effect_send.target = f_to_fr32(v);
    }

    /// Engage (FUN_11A01BCE) or bypass (FUN_11A01BA2), with the effect-path ramps the
    /// footswitch handlers FUN_080DBEEC / FUN_080DC198 set: to unity, or to 0, at [`STEP_FAST`]
    /// (the handlers' plain bypass; their trails variant is not modelled, see the note §6).
    pub fn set_engaged(&mut self, on: bool) {
        self.relay_pending = true;
        self.engaged_out = on;
        self.engaged = on;
        let target = if on { UNITY } else { 0 };
        self.engine_in.set(target, STEP_FAST);
        self.engine_out.set(target, STEP_FAST);
        self.fx_out.set(target, STEP_FAST);
    }

    /// Mute (FUN_11A02450): muting fades the effect output to 0 and starts the mute fade from
    /// unity; unmuting while engaged fades the effect output back in and starts the mute fade
    /// from 0; unmuting while bypassed leaves the effect output fading to 0.
    pub fn set_muted(&mut self, on: bool) {
        self.mute_request = on;
        if on {
            self.fx_out.set(0, STEP_FAST);
            self.mute = UNITY;
        } else if self.engaged {
            self.mute = 0;
            self.fx_out.set(UNITY, STEP_FAST);
        } else {
            self.fx_out.set(0, STEP_FAST);
            self.mute = UNITY;
        }
    }

    /// The mute fade at the start of the main process (FUN_11A02F48, 0x11A02F6A-0x11A02F8C and
    /// 0x11A03CA0-0x11A03D1E), once per block. Returns `Some(muted)` when a fade completes
    /// (the firmware then calls FUN_11A04F6E(muted)).
    pub fn mute_step(&mut self) -> Option<bool> {
        if self.mute_request && !self.muted {
            self.mute = approach(self.mute, 0, SMOOTH_RATE);
            if self.mute <= MUTE_FLOOR {
                self.mute = 0;
                self.muted = true;
                return Some(true);
            }
        } else if !self.mute_request && self.muted {
            self.mute = approach(self.mute, UNITY, SMOOTH_RATE);
            if self.mute >= UNITY - 1 {
                self.muted = false;
                return Some(false);
            }
        }
        None
    }

    /// The gain-ramp update FUN_11A027F0, once per block.
    pub fn block(&mut self) -> GainBlock {
        let reverb_resize = if self.reverb_size != self.reverb_size_applied {
            self.reverb_size_applied = self.reverb_size;
            Some(self.reverb_size)
        } else {
            None
        };

        let mut reverb_send = [0; BLOCK];
        let mut space_reverb = [0; BLOCK];
        let mut space_dry = [0; BLOCK];
        for i in 0..BLOCK {
            reverb_send[i] = self.reverb_send.tick();
            for s in &mut self.reverb_params {
                s.value = approach(s.value, s.target, SMOOTH_RATE);
            }
            space_reverb[i] = self.space_reverb.tick();
            space_dry[i] = self.space_dry.tick();
        }
        self.effect_send.tick();
        let fx_out = self.fx_out.next_block();
        self.engine_out.next_block();
        self.engine_in.next_block();
        let loop_level = self.loop_level.next_block();

        if self.relay_fade_state == 0 {
            self.relay_fade = approach(self.relay_fade, UNITY, RELAY_FADE_RATE);
            if self.relay_fade >= UNITY - 1 {
                self.relay_fade = UNITY;
                self.relay_fade_state = 2;
            }
        }
        if self.relay_fade_state == 1 {
            self.relay_fade = approach(self.relay_fade, 0, RELAY_FADE_RATE);
            if self.relay_fade <= 0 {
                self.relay_fade = 0;
                self.relay_fade_state = 3;
            }
        }

        let wet = self.wet.next_block();
        let dry = std::array::from_fn(|_| {
            let d = &mut self.dry;
            if self.engaged {
                d.value = step_toward(d.value, d.target, DRY_STEP);
            } else if d.value < UNITY && self.bypass_mode != 1 {
                d.value = add_sat(d.value, DRY_STEP);
            }
            d.value
        });

        GainBlock {
            reverb_send,
            space_reverb,
            space_dry,
            fx_out,
            wet,
            dry,
            loop_level,
            reverb_resize,
        }
    }
}

/// The reverb size the constructor's mode change (to mode 3) leaves in obj+0x9C: the third word
/// of mode 3's parameter record.
const POWER_ON_REVERB_SIZE: f32 = 32767.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_are_the_firmware_conversions() {
        assert_eq!(STEP_SLOW, (9.6e-5f32 as f64 * 2f64.powi(31)) as i32);
        assert_eq!(STEP_FAST, (0.0025f32 as f64 * 2f64.powi(31)) as i32);
        assert_eq!(DRY_STEP, f_to_fr32(f32::from_bits(0x382E_C33E)));
        assert_eq!(SMOOTH_RATE, f_to_fr32(f32::from_bits(0x3A83_126F)));
        assert_eq!(RELAY_FADE_RATE, f_to_fr32(f32::from_bits(0x3A7B_A882)));
        let bits: Vec<u32> = REVERB_SEND_SCALE.iter().map(|v| v.to_bits()).collect();
        assert_eq!(bits, [0x3E57_0A3D, 0x3F00_0000, 0x3E75_C28F, 0x3F19_999A]);
        assert_eq!(POWER_ON_REVERB_SIZE.to_bits(), 0x46FF_FE00);
    }

    #[test]
    fn ramp_stops_on_target_from_both_sides() {
        let mut r = Ramp::new(0);
        r.set(10, 4);
        assert_eq!(r.next_block()[..4], [4, 8, 10, 10]);
        r.set(-3, 5);
        assert_eq!([r.tick(), r.tick(), r.tick(), r.tick()], [5, 0, -3, -3]);
        let mut r = Ramp::new(UNITY - 1);
        r.set(UNITY, UNITY);
        assert_eq!(r.tick(), UNITY, "saturates, then clamps to the target");
    }

    #[test]
    fn glide_reaches_target_in_256_samples() {
        let mut r = Ramp::new(0);
        r.glide_to(UNITY);
        for _ in 0..16 {
            r.next_block();
        }
        assert!(UNITY - r.value < 256, "{:#x}", r.value);
        for _ in 0..2 {
            r.tick();
        }
        assert_eq!(r.value, UNITY);
    }

    #[test]
    fn mix_law_is_full_at_centre() {
        let mut g = Gains::new();
        g.set_mix(0.5);
        assert_eq!((g.dry.target, g.wet.target), (UNITY, UNITY));
        g.set_mix(0.0);
        assert_eq!((g.dry.target, g.wet.target), (0, UNITY));
        g.set_mix(1.0);
        assert_eq!((g.dry.target, g.wet.target), (UNITY, 0));
    }

    #[test]
    fn space_law_gates_small_values() {
        let mut g = Gains::new();
        g.set_space(0.009);
        assert_eq!(g.space, 0.0);
        assert_eq!((g.space_reverb.target, g.space_dry.target), (0, UNITY));
        g.reverb_ready = true;
        g.set_reverb_mode(1);
        g.set_space(0.15);
        assert_eq!(g.reverb_send.target, f_to_fr32(0.5 * 0.5));
    }

    #[test]
    fn mute_fades_down_then_snaps_up() {
        let mut g = Gains::new();
        g.engaged = true;
        g.set_muted(true);
        let mut blocks = 0;
        while g.mute_step().is_none() {
            blocks += 1;
            assert!(blocks < 100_000);
        }
        assert!(g.muted && g.mute == 0);
        g.set_muted(false);
        assert_eq!(g.mute_step(), Some(false));
        assert_eq!(g.mute, UNITY);
    }

    #[test]
    fn bypassed_dry_rises_to_unity_unless_true_bypass() {
        let mut g = Gains::new();
        g.bypass_mode = 0;
        let mut blocks = 0;
        while g.dry.value < UNITY {
            g.block();
            blocks += 1;
        }
        assert_eq!(blocks, 24_000 / BLOCK + 1);
        let mut g = Gains::new();
        g.block();
        assert_eq!(g.dry.value, 0, "true bypass holds the dry gain");
    }
}

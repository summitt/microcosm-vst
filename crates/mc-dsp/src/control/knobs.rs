//! The knob layer (spec: `re/findings/chain-gains.md` §7): every knob and Shift-layer control of
//! [`ControlState`] through the firmware's curve (FUN_080DF7BE and the functions it calls) to the
//! value the engine consumes, collected in [`KnobTargets`].
//!
//! `ControlState` values are used as the firmware's knob value `x` directly (they equal `CC/127`
//! for MIDI-sized steps, which is what the firmware computes from a CC); the two knobs whose
//! firmware path works on the 7-bit raw value (Shape's zones) take `round(127 x)`. Values the
//! plugin holds as enums (subdivision, reverb mode) pass through as indices; their firmware
//! curves from a knob are [`subdivision_zone`] and [`reverb_mode_for`].

use crate::chain::gains::Gains;
use crate::controls::{ControlState, ReverbMode, Subdivision};
use crate::rom::{f2i, i2f};

/// Which targets the last [`KnobLayer::apply`] recomputed: the consumer calls the matching
/// setters only for these (the firmware acts on a knob only when it moves; the gain setters, for
/// one, restart their glides).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub activity: bool,
    pub repeats: bool,
    pub shape: bool,
    pub filter_cutoff: bool,
    pub resonance: bool,
    pub mod_rate: bool,
    pub mod_depth: bool,
    pub space: bool,
    pub reverb_mode: bool,
    pub mix: bool,
    pub fx_volume: bool,
    pub loop_level: bool,
    pub loop_fade: bool,
    pub looper_speed: bool,
    pub subdivision: bool,
}

/// Every engine-facing value the knobs set. Each field names the firmware location that holds it
/// (app = 0x0800CDBC) and who consumes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KnobTargets {
    /// Activity `x` (knob 0x080040FC +0x8), read by the preset step callbacks.
    pub activity: f32,
    /// Repeats `x` (knob 0x08004104 +0x8), read by the preset step callbacks.
    pub repeats: f32,
    /// Grain engine shape code 0..=3 (app+0x60), passed to FUN_080BC2AC(engine, code).
    pub shape: u8,
    /// Filter cutoff 0..1 (app+0x4760), read by the control tick for the filter (Task 7).
    pub filter_cutoff: f32,
    /// Resonance 0..0.9 (app+0x4B20, copy app+0x4784), passed to the filter's
    /// FUN_11A077FE(0x08005910, ·) (Task 7).
    pub resonance: f32,
    /// Mod rate 0..1 (app+0x4B28, copy app+0x4770); the pitch modulation's
    /// FUN_11A07B4A(obj+0x238, 2, ·) gets the unclamped knob value, the same for 0..1 (Task 8).
    pub mod_rate: f32,
    /// Mod depth 0..1 (app+0x476C), read by the pitch modulation (Task 8).
    pub mod_depth: f32,
    /// Space, quantised to 32 steps (the Space law's input, [`Gains::set_space`]).
    pub space: f32,
    /// Reverb mode 0..=3 (app+0x4B1C as a float); the mode change itself is the reverb's (Task 9).
    pub reverb_mode: u8,
    /// Mix law input `m` (1 = dry only, 0 = wet only; [`Gains::set_mix`]).
    pub mix: f32,
    /// Effect volume 0..1 (app+0x4B34, copy app+0x477C; [`Gains::set_fx_volume`]).
    pub fx_volume: f32,
    /// Loop level 0..1 ([`Gains::set_loop_level`]).
    pub loop_level: f32,
    /// Loop fade 0..1 (app+0x4788), for the looper's fade setters (Plan 6).
    pub loop_fade: f32,
    /// Looper speed ratio 0.25..4 (app+0x4798), for the looper (Plan 6).
    pub looper_speed: f32,
    /// Subdivision index 0..=5, 1/4 ... 8X (app+0x302), for the clock (Task 13).
    pub subdivision: u8,
    /// What the last `apply` recomputed.
    pub changed: Changed,
}

impl KnobTargets {
    /// Calls the gain setters for the gain targets that changed (effect volume first: it
    /// re-applies the Mix law with the stored input, which `set_mix` then replaces).
    pub fn drive_gains(&self, g: &mut Gains) {
        let c = self.changed;
        if c.fx_volume {
            g.set_fx_volume(self.fx_volume);
        }
        if c.mix {
            g.set_mix(self.mix);
        }
        if c.space {
            g.set_space(self.space);
        }
        if c.loop_level {
            g.set_loop_level(self.loop_level);
        }
    }
}

/// The knob layer's own state: the zone Shape's hysteresis holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnobLayer {
    /// Shape's current zone 0..=3 (knob 0x08004110 +0x1C).
    pub shape_zone: u8,
}

impl KnobLayer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recomputes the targets of every control that differs between `prev` and `c`, and sets
    /// `out.changed` to say which.
    pub fn apply(&mut self, c: &ControlState, prev: &ControlState, out: &mut KnobTargets) {
        self.update(c, Some(prev), out);
    }

    /// Recomputes every target (all marked changed): for the first block, or after a preset
    /// load.
    pub fn apply_all(&mut self, c: &ControlState, out: &mut KnobTargets) {
        self.update(c, None, out);
    }

    fn update(&mut self, c: &ControlState, prev: Option<&ControlState>, out: &mut KnobTargets) {
        let mut ch = Changed::default();
        macro_rules! on_change {
            ($field:ident, $flag:ident, $body:expr) => {
                if prev.is_none_or(|p| p.$field != c.$field) {
                    ch.$flag = true;
                    $body;
                }
            };
        }
        on_change!(activity, activity, out.activity = c.activity);
        on_change!(repeats, repeats, out.repeats = c.repeats);
        on_change!(shape, shape, {
            self.shape_zone = shape_zone(raw7(c.shape), self.shape_zone);
            out.shape = shape_code(self.shape_zone);
        });
        on_change!(
            filter,
            filter_cutoff,
            out.filter_cutoff = filter_cutoff(c.filter)
        );
        on_change!(resonance, resonance, out.resonance = resonance(c.resonance));
        on_change!(mod_rate, mod_rate, out.mod_rate = clamp_unit(c.mod_rate));
        on_change!(
            mod_depth,
            mod_depth,
            out.mod_depth = knob_curve(c.mod_depth)
        );
        on_change!(space, space, out.space = space_steps(c.space));
        on_change!(
            reverb_mode,
            reverb_mode,
            out.reverb_mode = reverb_index(c.reverb_mode)
        );
        on_change!(mix, mix, out.mix = 1.0 - knob_curve(c.mix));
        on_change!(
            fx_volume,
            fx_volume,
            out.fx_volume = clamp_unit(c.fx_volume)
        );
        on_change!(
            loop_level,
            loop_level,
            out.loop_level = knob_curve(c.loop_level)
        );
        on_change!(loop_fade, loop_fade, out.loop_fade = c.loop_fade);
        if prev.is_none_or(|p| {
            p.looper_speed != c.looper_speed || p.looper_speed_stepped != c.looper_speed_stepped
        }) {
            if let Some(s) = looper_speed(c.looper_speed, c.looper_speed_stepped) {
                ch.looper_speed = true;
                out.looper_speed = s;
            }
        }
        on_change!(
            subdivision,
            subdivision,
            out.subdivision = subdivision_index(c.subdivision)
        );
        out.changed = ch;
    }
}

/// The firmware's inline "is negative" test on a float's bit pattern (sign set, below or at
/// `-inf`, not `-0`): negative NaNs and `-0.0` do not count.
fn below_zero(x: f32) -> bool {
    let b = x.to_bits() as i32;
    b <= 0xFF80_0000_u32 as i32 && b != i32::MIN
}

/// `x` clamped to 0..1 the firmware's way: negative → 0, above 1 → 1, NaN and `-0.0` kept.
pub fn clamp_unit(x: f32) -> f32 {
    if below_zero(x) {
        0.0
    } else if 1.0 < x {
        1.0
    } else {
        x
    }
}

/// The curve most knobs share (Mix, Space, Loop Level, Mod depth): `clamp(1.2 x - 0.1, 0, 1)`,
/// a dead zone at each end of the travel.
pub fn knob_curve(x: f32) -> f32 {
    clamp_unit(1.2 * x - 0.1)
}

/// Filter cutoff (FUN_080DB20C): two lines meeting at (0.5, 0.74).
pub fn filter_cutoff(x: f32) -> f32 {
    if 0.5 >= x {
        0.74 * x / 0.5
    } else {
        (x - 0.5) * 0.26 / 0.5 + 0.74
    }
}

/// Resonance (FUN_080DB4D0): `clamp(0.9 x, 0, 0.9)`.
pub fn resonance(x: f32) -> f32 {
    let r = 0.9 * x;
    if below_zero(r) {
        0.0
    } else if 0.9 < r {
        0.9
    } else {
        r
    }
}

/// The Space knob (FUN_080DF7BE case 5): [`knob_curve`] quantised to 32 steps,
/// `min(int(31 v + 0.5), 31) / 32`.
pub fn space_steps(x: f32) -> f32 {
    let v = knob_curve(x);
    let n = f2i(31.0 * v + 0.5).min(31);
    i2f(n) * 0.03125
}

/// Reverb mode from a knob or CC value (Shift+Space, CC 20): `clamp(int(4 x), 0, 3)`.
pub fn reverb_mode_for(x: f32) -> u8 {
    f2i(4.0 * x).clamp(0, 3) as u8
}

/// The firmware index of a reverb mode.
pub fn reverb_index(m: ReverbMode) -> u8 {
    match m {
        ReverbMode::BrightRoom => 0,
        ReverbMode::DarkMedium => 1,
        ReverbMode::LargeHall => 2,
        ReverbMode::Ambient => 3,
    }
}

/// The firmware index of a subdivision (app+0x302; its period multiplier app+0x304 is
/// 4, 2, 1, 0.5, 0.25, 0.125).
pub fn subdivision_index(s: Subdivision) -> u8 {
    match s {
        Subdivision::Quarter => 0,
        Subdivision::Half => 1,
        Subdivision::Tap => 2,
        Subdivision::Double => 3,
        Subdivision::Quad => 4,
        Subdivision::Octuple => 5,
    }
}

/// `x` as a 7-bit raw knob value, `round(127 x)` in 0..=127.
pub fn raw7(x: f32) -> u8 {
    (x * 127.0).round().clamp(0.0, 127.0) as u8
}

/// A zone knob (FUN_080D64AC): the zone is the number of `thresholds` below `raw`; the knob
/// changes to it unless `raw` lies within 4 of the zone's own threshold (the top five values of
/// each zone hold the previous zone). The top zone, beyond the last threshold, never holds.
fn zone(raw: u8, held: u8, thresholds: &[u8]) -> u8 {
    let z = thresholds.iter().filter(|&&t| t < raw).count();
    match thresholds.get(z) {
        Some(&t) if raw <= t + 4 && raw + 4 >= t => held,
        _ => z as u8,
    }
}

/// Shape's zone 0..=3 from a raw value (thresholds 20, 62, 99), holding `held` in the hysteresis
/// band.
pub fn shape_zone(raw: u8, held: u8) -> u8 {
    zone(raw, held, &[20, 62, 99])
}

/// The grain engine's shape code of a Shape zone (FUN_080D7C30).
pub fn shape_code(zone: u8) -> u8 {
    [0, 3, 2, 1][usize::from(zone.min(3))]
}

/// The Time knob's subdivision zone 0..=5 from a raw value in subdivision mode (thresholds 17,
/// 43, 78, 98, 118), holding `held` in the hysteresis band. CC 5 sends the raw values 8, 32, 56,
/// 88, 105 and 126, one per zone.
pub fn subdivision_zone(raw: u8, held: u8) -> u8 {
    zone(raw, held, &[17, 43, 78, 98, 118])
}

/// Looper speed ratio for Shift+Time (FUN_080DF7BE shift case 3 → FUN_080D8070); `None` where
/// the firmware leaves the speed unchanged. Stepped (subdivision mode): `[0.25, 0.5, 1, 2,
/// 4][min(int(4 x + 0.5), 4)]`. Continuous (tempo mode): 0.25 up to 0.05, a line to 1.0 at 0.5,
/// 1.0 strictly between 0.5 and 0.65, a line from 1.0 at 0.65 to 4.0 at 0.85, then 4.0; exactly 0.5
/// leaves it unchanged. (The firmware's stop request while the looper records is the looper's.)
pub fn looper_speed(x: f32, stepped: bool) -> Option<f32> {
    let s = if stepped {
        let i = f2i(4.0 * x + 0.5).min(4);
        *[0.25, 0.5, 1.0, 2.0, 4.0].get(usize::try_from(i).ok()?)?
    } else if x < 0.5 {
        if 0.05 < x {
            (x - 0.05) * 0.75 / 0.45 + 0.25
        } else {
            0.25
        }
    } else if 0.5 < x && x < 0.65 {
        1.0
    } else if x >= 0.65 {
        if x < 0.85 {
            (x - 0.65) * 3.0 / f32::from_bits(0x3E4C_CCD0) + 1.0
        } else {
            4.0
        }
    } else {
        return None;
    };
    // FUN_080D8070 accepts 0 < s <= 8 only.
    (s > 0.0 && s <= 8.0).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_end_points() {
        assert_eq!(knob_curve(0.0), 0.0);
        assert_eq!(knob_curve(1.0), 1.0);
        assert_eq!(filter_cutoff(0.5), 0.74);
        assert_eq!(resonance(1.0), 0.9);
        assert_eq!(space_steps(1.0), 31.0 / 32.0);
        assert_eq!(reverb_mode_for(1.0), 3);
        assert_eq!(clamp_unit(-0.0).to_bits(), (-0.0f32).to_bits());
        assert_eq!(clamp_unit(-1e-30), 0.0);
    }

    #[test]
    fn zones_hold_near_their_threshold() {
        assert_eq!(shape_zone(15, 2), 0);
        assert_eq!(shape_zone(16, 2), 2, "16..=20 hold");
        assert_eq!(shape_zone(21, 0), 1);
        assert_eq!(shape_zone(58, 2), 2);
        assert_eq!(shape_zone(100, 0), 3);
        assert_eq!(subdivision_zone(119, 0), 5);
    }

    #[test]
    fn looper_speed_break_points() {
        assert_eq!(looper_speed(0.5, false), None);
        assert_eq!(looper_speed(0.65, false), Some(1.0));
        assert_eq!(looper_speed(0.0, false), Some(0.25));
        assert_eq!(looper_speed(1.0, false), Some(4.0));
        assert_eq!(looper_speed(0.6, false), Some(1.0));
        assert_eq!(looper_speed(1.0, true), Some(4.0));
        assert_eq!(looper_speed(-1.0, true), None);
    }

    #[test]
    fn apply_marks_only_what_moved() {
        let mut layer = KnobLayer::new();
        let mut t = KnobTargets::default();
        let prev = ControlState::default();
        layer.apply_all(&prev, &mut t);
        assert!(t.changed.mix && t.changed.subdivision);
        let mut c = prev;
        c.mix = 1.0;
        layer.apply(&c, &prev, &mut t);
        assert_eq!(
            t.changed,
            Changed {
                mix: true,
                ..Changed::default()
            }
        );
        assert_eq!(t.mix, 0.0);
    }
}

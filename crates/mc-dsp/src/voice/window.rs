//! Grain window shapes (spec: `re/findings/voice-trigger.md` §4): the render (FUN_080B93DC,
//! 0x080B987E-0x080B9FD2) turns the voice's 16-word window-phase block (voice+0xB0, 0..2^31 over
//! one grain) into a window block in place and multiplies both output channels by it.
//!
//! None of these shapes comes from the ROM window generator (`rom::gen_window`, the Kaiser
//! routine): they are arithmetic on the phase, plus `sin_fr32` for [`WindowShape::Sine`].

use crate::fixed::{add_sat, Fr32};
use crate::rom::sin_fr32;

/// Trapezoid ramps: up over the first eighth of the phase, down over the last (globals
/// 0x11903350 / 0x11903354, set by FUN_080BFE14).
pub const TRAPEZOID_RISE_END: Fr32 = 0x1000_0000;
pub const TRAPEZOID_FALL_START: Fr32 = 0x7000_0000;
/// Phase 1/4 and 3/4 of a period (the sine fold).
const QUARTER: Fr32 = 0x2000_0000;
const THREE_QUARTERS: Fr32 = 0x6000_0000;
/// Phase 1/2 (the triangle's apex).
const HALF: Fr32 = 0x4000_0000;

/// The window shape latched at trigger (voice+0x424).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowShape {
    /// Code 0 (and every code without a case: 5-9, 11 and up): no window.
    Flat,
    /// Code 1: `1 - phase`.
    Decay,
    /// Code 2: up to 1 at half the grain, back down to 0.
    Triangle,
    /// Code 3: the phase itself.
    Rise,
    /// Code 4: half a sine period, `sin(pi * phase)`.
    Sine,
    /// Code 10: up over the first eighth, flat, down over the last eighth.
    Trapezoid,
}

impl WindowShape {
    /// The shape for a firmware code.
    pub fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Decay,
            2 => Self::Triangle,
            3 => Self::Rise,
            4 => Self::Sine,
            10 => Self::Trapezoid,
            _ => Self::Flat,
        }
    }
}

/// The window block for a 16-word phase block; `None` for [`WindowShape::Flat`], where the
/// firmware leaves the signal unwindowed (it does not multiply by a full-scale window, which
/// would not be the identity in fract32).
///
/// The arithmetic wraps where the firmware's does: phases are expected in `0..2^31`, but any
/// word gives the firmware's answer.
pub fn window_block(shape: WindowShape, phase: &[Fr32; 16]) -> Option<[Fr32; 16]> {
    let f: fn(Fr32) -> Fr32 = match shape {
        WindowShape::Flat => return None,
        WindowShape::Decay => |p| add_sat(p.wrapping_neg(), Fr32::MAX),
        WindowShape::Triangle => |p| {
            if p < HALF {
                p << 1
            } else {
                (-2i32).wrapping_sub(p << 1)
            }
        },
        WindowShape::Rise => |p| p,
        WindowShape::Sine => |p| {
            if p < QUARTER {
                sin_fr32(p << 2)
            } else if p == QUARTER {
                Fr32::MAX
            } else if p < THREE_QUARTERS {
                sin_fr32(p << 2).wrapping_neg()
            } else {
                sin_fr32(p << 2)
            }
        },
        WindowShape::Trapezoid => |p| {
            if p < TRAPEZOID_RISE_END {
                p << 3
            } else if p > TRAPEZOID_FALL_START {
                (-2i32).wrapping_sub(p << 3)
            } else {
                Fr32::MAX
            }
        },
    };
    Some(phase.map(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(shape: WindowShape, p: Fr32) -> Fr32 {
        window_block(shape, &[p; 16]).unwrap()[0]
    }

    #[test]
    fn shapes_at_their_landmarks() {
        assert_eq!(window_block(WindowShape::Flat, &[0; 16]), None);
        assert_eq!(at(WindowShape::Decay, 0), Fr32::MAX);
        assert_eq!(at(WindowShape::Decay, Fr32::MAX), 0);
        assert_eq!(at(WindowShape::Triangle, 0), 0);
        assert_eq!(at(WindowShape::Triangle, HALF), 0x7FFF_FFFE);
        assert_eq!(at(WindowShape::Triangle, Fr32::MAX), 0);
        assert_eq!(at(WindowShape::Rise, 0x1234_5678), 0x1234_5678);
        assert_eq!(at(WindowShape::Sine, 0), 0);
        assert_eq!(at(WindowShape::Sine, QUARTER), Fr32::MAX);
        assert!(at(WindowShape::Sine, HALF).abs() < 4);
        assert_eq!(at(WindowShape::Trapezoid, 0), 0);
        assert_eq!(at(WindowShape::Trapezoid, HALF), Fr32::MAX);
        assert_eq!(at(WindowShape::Trapezoid, 0x0800_0000), HALF);
        assert_eq!(WindowShape::from_code(7), WindowShape::Flat);
        assert_eq!(WindowShape::from_code(10), WindowShape::Trapezoid);
    }
}

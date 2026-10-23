//! Integer division helpers. Division by zero is not observable in the firmware's call sites;
//! CONFIDENCE: low for it: quotient 0, remainder = dividend. `i32::MIN / -1` wraps.

use super::{r, set_r0, set_r01};
use crate::error::EmuError;
use crate::machine::Machine;
use crate::reg::Reg;

type R = Result<(), EmuError>;

fn sdivrem(n: i32, d: i32) -> (i32, i32) {
    if d == 0 {
        (0, n)
    } else {
        (n.wrapping_div(d), n.wrapping_rem(d))
    }
}

fn udivrem(n: u32, d: u32) -> (u32, u32) {
    n.checked_div(d).map_or((0, n), |q| (q, n % d))
}

/// Signed `a / b`. Evidence: 0x080C1B4C `[P0+0x24] = [P0+0x1C] / [P0+0x20]`.
pub fn i_div(m: &mut Machine) -> R {
    set_r0(m, sdivrem(r(m, 0) as i32, r(m, 1) as i32).0 as u32);
    Ok(())
}

/// Unsigned `a / b`. Evidence: 0x080C1B6C, 0x080D32D2.
pub fn u_div(m: &mut Machine) -> R {
    set_r0(m, udivrem(r(m, 0), r(m, 1)).0);
    Ok(())
}

/// Signed `a % b` (C remainder, sign of the dividend). Evidence: `rand() % 100` (0x080B8B2C).
pub fn i_mod(m: &mut Machine) -> R {
    set_r0(m, sdivrem(r(m, 0) as i32, r(m, 1) as i32).1 as u32);
    Ok(())
}

/// Signed divmod: R0 = a / b, R1 = a % b. Evidence: preset apply `idx / 4`, `idx % 4`
/// (0x080DD59C stores R1 and R0); FUN_080f24f8 halves the value before calling it so the top bit
/// never reaches a signed divide (0x080F2530), which marks it as signed.
pub fn divmod(m: &mut Machine) -> R {
    let (q, rem) = sdivrem(r(m, 0) as i32, r(m, 1) as i32);
    set_r0(m, q as u32);
    m.set_reg(Reg::R(1), rem as u32);
    Ok(())
}

/// Unsigned divmod: R0 = a / b, R1 = a % b. Evidence: itoa loop FUN_080d3f12 uses R1 as the
/// digit and stops on R0 == 0 (0x080D4068); 0x080DAB2A compares unsigned afterwards.
pub fn udivmod(m: &mut Machine) -> R {
    let (q, rem) = udivrem(r(m, 0), r(m, 1));
    set_r0(m, q);
    m.set_reg(Reg::R(1), rem);
    Ok(())
}

/// Signed 64-bit divmod: R0:R1 / R2:R3 -> quotient R0:R1, remainder R2:R3 (low:high).
/// Evidence: 64-bit itoa FUN_080f2560 shifts R1:R0 right by one, clears bit 63, passes the
/// divisor sign-extended in R2:R3, then uses R2 as the digit and `R0 | R1 == 0` to stop
/// (0x080F25AE). CONFIDENCE: medium (register assignment of the remainder high word unobserved).
pub fn divmod64(m: &mut Machine) -> R {
    let n = (r(m, 0) as u64 | (r(m, 1) as u64) << 32) as i64;
    let d = (r(m, 2) as u64 | (r(m, 3) as u64) << 32) as i64;
    let (q, rem) = if d == 0 {
        (0, n)
    } else {
        (n.wrapping_div(d), n.wrapping_rem(d))
    };
    set_r01(m, q as u64);
    m.set_reg(Reg::R(2), rem as u32);
    m.set_reg(Reg::R(3), (rem as u64 >> 32) as u32);
    Ok(())
}

/// 64-bit shift left: R0:R1 (low:high) << R2, result in R0:R1. Evidence: every call is
/// `(1, 0, obj->id)` and the result is ORed into (FUN_080c170e, 0x080C172C) or cleared with
/// `R0 =~ R0; R1 =~ R1` from (FUN_080c1a2a, 0x080C1BDA) the two-word mask at 0x118010A8, and
/// likewise 0x118010B8 (FUN_080c17ae): a per-object bit. CONFIDENCE: medium; counts >= 64
/// (never observed) give 0: low.
pub fn shl64(m: &mut Machine) -> R {
    let v = r(m, 0) as u64 | (r(m, 1) as u64) << 32;
    set_r01(m, v.checked_shl(r(m, 2)).unwrap_or(0));
    Ok(())
}

/// Unsigned `a % b` at 0x0402287C. Evidence: voice render FUN_080b93dc (0x080B9488): when a
/// grain's length grows (old length `+0x138` below the new one `+0x184`, both at most 0x180000
/// samples, compared unsigned), it adds `g(+0x1B0, old length)` to the repeat count `+0x1F0`:
/// the sample index wrapped into the old length (re/findings/voice-render.md §2.1). The routine follows `i_mod` (0x0402279C) in the runtime library
/// just as `u_div` follows `i_div`. CONFIDENCE: medium (division by zero, never observed: low).
pub fn u_mod(m: &mut Machine) -> R {
    set_r0(m, udivrem(r(m, 0), r(m, 1)).1);
    Ok(())
}

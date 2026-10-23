//! fract32 (1.31 fixed point) routines: libdsp-style `sin_fr32`/`cos_fr32` and the
//! 16-sample block vector ops `vec{v,s}mlt_fr32` / `vecvadd_fr32`.

use super::{arg, r, set_r0};
use crate::error::EmuError;
use crate::machine::Machine;

type R = Result<(), EmuError>;

const ONE: f64 = 2_147_483_648.0;

/// Rounds `v * 2^31` to nearest and saturates to fract32.
fn to_fr32(v: f64) -> u32 {
    (v * ONE).round() as i32 as u32 // `as` saturates
}

/// `sin(pi/2 * x)` for fract32 `x` (ADI `sin_fr16` convention). Evidence: FUN_080e2d10 and the
/// grain-window mode 4 code (decomp.c:3500) build a full sine period from a phase `p` as
/// `p < 0x20000000: f(4p)`, `p == 0x20000000: 0x7FFFFFFF`, `p < 0x60000000: -f(4p)`, else `f(4p)`
/// (4p wrapping), which is a sine exactly when `f(x) = sin(pi/2 * x)`.
/// Ghidra label `rom_0401cca4` / "fract sqrt (inferred)" in rom_helpers.md is superseded.
/// CONFIDENCE: medium for the function, low for the last bits (computed in binary64, rounded).
pub fn sin_fr32(m: &mut Machine) -> R {
    let x = r(m, 0) as i32 as f64 / ONE;
    set_r0(m, to_fr32((std::f64::consts::FRAC_PI_2 * x).sin()));
    Ok(())
}

/// `cos(pi/2 * x)` for fract32 `x`. Evidence: FUN_080b8898 computes `g = f_to_fr32(mix)`, then
/// `+0x130 = sin_fr32(g)` and `+0x134 = 0x04014E40(g)` (0x080B88B2 / 0x080B88C0); the voice render
/// scales the wet and dry blocks by those two gains (0x080BA00E / 0x080BA024), an equal-power
/// crossfade. CONFIDENCE: low (identity inferred from the pairing; last bits from binary64).
pub fn cos_fr32(m: &mut Machine) -> R {
    let x = r(m, 0) as i32 as f64 / ONE;
    set_r0(m, to_fr32((std::f64::consts::FRAC_PI_2 * x).cos()));
    Ok(())
}

/// fract32 multiply: `(a * b) >> 31`, rounded to nearest with ties to even (Blackfin default
/// unbiased rounding, ASTAT.RND_MOD = 0), saturating (`-1 * -1 -> 0x7FFFFFFF`).
/// CONFIDENCE: low: the ROM may truncate or round half up instead.
pub fn mul_fr32(a: i32, b: i32) -> i32 {
    let p = a as i64 * b as i64;
    let mut q = p >> 31;
    let rem = p & 0x7FFF_FFFF;
    if rem > 0x4000_0000 || (rem == 0x4000_0000 && q & 1 == 1) {
        q += 1;
    }
    q.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// `(a, b, out, n)` with `n` on the stack; `f` maps element `i` of `a` (and `b`) to `out[i]`.
/// Reads both inputs before writing so in-place use (`a == out`, 0x11A02F20) is safe.
fn vec_op(m: &mut Machine, b_is_scalar: bool, f: fn(i32, i32) -> i32) -> R {
    let (a, b, out, n) = (arg(m, 0)?, arg(m, 1)?, arg(m, 2)?, arg(m, 3)?);
    let words = |m: &Machine, at: u32| -> Result<Vec<i32>, EmuError> {
        Ok(m.try_read_bytes(at, 4 * n as usize)?
            .chunks(4)
            .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
            .collect())
    };
    let av = words(m, a)?;
    let bv = if b_is_scalar {
        vec![b as i32; n as usize]
    } else {
        words(m, b)?
    };
    let res: Vec<u8> = av
        .iter()
        .zip(&bv)
        .flat_map(|(&x, &y)| f(x, y).to_le_bytes())
        .collect();
    m.try_write_bytes(out, &res)
}

/// `vecvmlt_fr32(a[], b[], out[], n)`: `out[i] = a[i] * b[i]`. Evidence: voice render
/// (0x080B9FE6: R0 = R2 = block, R1 = window, `[SP+12]` = 16), input stage 0x11A02ECC.
pub fn vecvmlt(m: &mut Machine) -> R {
    vec_op(m, false, mul_fr32)
}

/// `vecsmlt_fr32(a[], s, out[], n)`: `out[i] = a[i] * s`. Evidence: 0x080BA00E (R1 = gain
/// `[P5+0x130]`), 0x11A02EF6.
pub fn vecsmlt(m: &mut Machine) -> R {
    vec_op(m, true, mul_fr32)
}

/// `vecvadd_fr32(a[], b[], out[], n)`: saturating `out[i] = a[i] + b[i]`. Evidence: 0x11A02F20
/// called as `(x, x, x, 16)` (x2 gain), 0x11A03BFC. CONFIDENCE: medium (saturation assumed, as for
/// all fract32 arithmetic).
pub fn vecvadd(m: &mut Machine) -> R {
    vec_op(m, false, i32::saturating_add)
}

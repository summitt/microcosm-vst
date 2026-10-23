//! Soft-float support (CrossCore "fast floating point" in ROM).
//!
//! Floats are raw IEEE binary32 bit patterns in R0/R1. Arithmetic uses the host's binary32
//! (round to nearest, ties to even) per controller Ruling 9.
//! CONFIDENCE: low for denormals, NaN payloads and signed zeros (the ROM's fast-FP library may
//! flush denormals or treat NaN differently); see rom-routines.md "Open questions".

use super::{r, set_r0, set_r01};
use crate::error::EmuError;
use crate::machine::Machine;

type R = Result<(), EmuError>;

fn fa(m: &Machine) -> f32 {
    f32::from_bits(r(m, 0))
}

fn fb(m: &Machine) -> f32 {
    f32::from_bits(r(m, 1))
}

fn ret(m: &mut Machine, v: f32) -> R {
    set_r0(m, v.to_bits());
    Ok(())
}

/// `a + b`. Evidence: looper-speed curve `+0.25`/`+1.0` (0x080DE2F2, 0x080DE394); sum loop with
/// the CALL as loop bottom (0x8C04F11A).
pub fn f_add(m: &mut Machine) -> R {
    ret(m, fa(m) + fb(m))
}

/// `a - b` (entry two bytes before `f_add`: flips R1's sign, falls into add).
/// Evidence: `x - 0.05`, `x - 0.65`; `f_sub(1.0, x)` window shapes (decomp.c:10189), 0x080B7D28.
pub fn f_sub(m: &mut Machine) -> R {
    ret(m, fa(m) - fb(m))
}

/// `a * b`. Evidence: 1029 sites, e.g. `x * 0.75`, `x * 3.0` (CC17 curve 0x080DE2D2).
pub fn f_mul(m: &mut Machine) -> R {
    ret(m, fa(m) * fb(m))
}

/// `a / b`. Evidence: `value / 127.0` in the MIDI handler, `x / 2.0` halving loop (0x080B866C).
pub fn f_div(m: &mut Machine) -> R {
    ret(m, fa(m) / fb(m))
}

/// `CC = a < b`. Evidence: FUN_080b8616 `if (393216 < x) do x /= 2 while (|x| > 393216)`
/// (0x080B862C; the inlined loop test is strict) and `x < 1200` (both strict).
pub fn f_lt(m: &mut Machine) -> R {
    m.set_cc(fa(m) < fb(m));
    Ok(())
}

/// `CC = a >= b` (Ghidra label `f_gt` is a misnomer). Evidence: FUN_080bf0a8 calls it as
/// `(x, 393216.0)` before a halving loop whose inlined test is `393216 <= |x|` (0x080BF0C2 /
/// 0x080BF0F8); the range ladder at decomp.c:15517 (`>= 0.25 / (0.25,1) / ==1 / (1,2] / (2,4]`)
/// only partitions without gaps with `>=`. CONFIDENCE: medium.
pub fn f_ge(m: &mut Machine) -> R {
    m.set_cc(fa(m) >= fb(m));
    Ok(())
}

/// `CC = a == b`. Evidence: 0x080C48DA `R0 = !CC; CC = R0 == 0; IF CC JUMP`, 0x080BE4D8.
/// CONFIDENCE: low for `0 == -0` (true) and NaN (never equal): IEEE semantics chosen.
pub fn f_eq(m: &mut Machine) -> R {
    m.set_cc(fa(m) == fb(m));
    Ok(())
}

/// `(float)(int32)x`, RNE, at **0x04021854** (pass-1 label `u2f`, Task 3 had the pair swapped).
/// Evidence that it is the *signed* conversion: the firmware powf (Cody-Waite) converts
/// `16 * (exponent - 126) - p` with it (0x11A01100), which is negative for every base < 1 (an
/// unsigned conversion makes `0.5^3.3` infinite); 0x8C045084..90 and 0x8C0451AC..B8 convert
/// `MIN(f2i(x), n)` back to float (a signed round trip); `rand() % 100` with signed `i_mod`
/// (0x080B8B34) and `byte + 1` (0x080B8484) are C `int`s, which a C compiler converts signed.
/// CONFIDENCE: high.
pub fn i2f(m: &mut Machine) -> R {
    ret(m, r(m, 0) as i32 as f32)
}

/// `(float)(uint32)x`, RNE, at **0x040218A0** (pass-1 label `i2f`): the partner of the signed
/// conversion above. Evidence: its inputs are zero-extended bytes/halves (`R0 = R0.B (Z)`,
/// 0x080C6286..; `W[P1] (Z)`, 0x080C8CC8) or unsigned counts guarded against zero before `- 1`
/// (FUN_080b845a: `if (n != 0) conv(n - 1)`); no site feeds it a value that is negative as an
/// int. CONFIDENCE: medium (signed and unsigned agree below 2^31, where every observed input is).
pub fn u2f(m: &mut Machine) -> R {
    ret(m, r(m, 0) as f32)
}

/// `(int32)x`, truncating. Evidence: `f2i(x * 4)` -> reverb mode 0..3; `f2i(floor-ish(x))`
/// integer part in FUN_080b8616 (0x080B869A).
/// CONFIDENCE: low for out-of-range input (saturates) and NaN (0).
pub fn f2i(m: &mut Machine) -> R {
    set_r0(m, fa(m) as i32 as u32);
    Ok(())
}

/// `(uint32)x`, truncating (Ghidra label `f2i_b`). Evidence: result compared unsigned
/// (`uVar1 < uVar4`, FUN at decomp.c:7080); 190 sites in 86 functions, typical of the unsigned
/// cast helper. CONFIDENCE: low: negative -> 0, too large -> 0xFFFF_FFFF, NaN -> 0.
pub fn f2u(m: &mut Machine) -> R {
    set_r0(m, fa(m) as u32);
    Ok(())
}

/// fract32 (1.31) -> float, `x / 2^31` with RNE. Evidence: FUN_080b85fe returns
/// `fr32_to_f(obj->0x5c)`; 0x080BA030 stores a float from a fract field.
pub fn fr32_to_f(m: &mut Machine) -> R {
    ret(m, r(m, 0) as i32 as f32 / 2_147_483_648.0)
}

/// float -> fract32: `x * 2^31`, saturated to [-1, 1 - 2^-31]. Evidence: coefficients stored
/// as fract (0x080C0BE8), `f_to_fr32(mix)` fed to sin_fr32/cos_fr32 (0x080B88A8).
/// CONFIDENCE: low: truncation toward zero; NaN -> 0.
pub fn f_to_fr32(m: &mut Machine) -> R {
    let v = (fa(m) as f64 * 2_147_483_648.0).trunc();
    set_r0(m, v as i32 as u32); // `as` saturates and maps NaN to 0
    Ok(())
}

/// float -> 40-bit accumulator (9.31 fixed point): `x * 2^31`, R0 = low word, R1 = high word
/// (sign-extended; callers store `B[..] = R1`). Evidence: 0x080B8070 stores R0/B R1 to
/// +0x450/+0x454, read back by `i64_to_f` and `- 0x0F800000` (exponent - 31).
/// CONFIDENCE: low: truncation toward zero, saturation to the 40-bit range, NaN -> 0.
pub fn f_to_accum(m: &mut Machine) -> R {
    const MAX: i64 = (1 << 39) - 1;
    let v = (fa(m) as f64 * 2_147_483_648.0).trunc() as i64; // saturating, NaN -> 0
    set_r01(m, v.clamp(-MAX - 1, MAX) as u64);
    Ok(())
}

/// int64 (R0 low, R1 high) -> float, RNE. Callers pass a sign-extended 40-bit accumulator and
/// scale the result by 2^-31 themselves (0x080B7BB2: `R0 = R0 - 0x0F800000` unless zero).
pub fn i64_to_f(m: &mut Machine) -> R {
    let v = (r(m, 0) as u64 | (r(m, 1) as u64) << 32) as i64;
    ret(m, v as f32)
}

/// float -> binary64 in R0 (low) : R1 (high). Evidence: FUN_080ba67c passes its result as the
/// 64-bit argument (R1:R2) of the window generator 0x04018634, whose other caller loads that
/// argument as two words (0x080BFC94). Exact conversion. CONFIDENCE: medium.
pub fn f_to_f64(m: &mut Machine) -> R {
    set_r01(m, (fa(m) as f64).to_bits());
    Ok(())
}

/// `sinf(x)`. Evidence: called with `pi * x`, `pi/2 * x` (0x080BF822, 0x080C08F8).
/// CONFIDENCE: low on the last bit: computed in binary64 and rounded (the ROM's polynomial may
/// differ by an ulp).
pub fn sinf(m: &mut Machine) -> R {
    ret(m, (fa(m) as f64).sin() as f32)
}

/// `modff(x, &ip)`: R0 = x, R1 = pointer; stores `truncf(x)` at `*R1` and returns `x - truncf(x)`.
/// Evidence: the firmware powf FUN_11a00ebc is Cody-Waite's POWER; each of its four calls
/// (0x11A0112C, 0x11A01184, 0x11A011D4, 0x11A01224) passes `16 * v` straight from `f_mul` in R0
/// and a stack slot in R1, then reads the slot and multiplies it by 0.0625: `REDUCE(v) =
/// AINT(16 v) / 16`, whose AINT is truncation. R0 is not read afterwards (C `modff` returns the
/// fraction). CONFIDENCE: medium (high for finite inputs; inf/NaN follow C modff, low).
pub fn modff(m: &mut Machine) -> R {
    let x = fa(m);
    let ip = x.trunc();
    m.try_write_u32(r(m, 1), ip.to_bits())?;
    ret(
        m,
        if x.is_infinite() {
            0.0f32.copysign(x)
        } else {
            x - ip
        },
    )
}

/// `floorf(x)` at 0x040175A4. Evidence:
/// - one float argument in R0, result consumed as a float: FUN_080b8616 splits a value into
///   integer and fraction as `i = f2i(g(x)); frac = x - i2f(i)` (0x080B8692); FUN_080d64ac
///   quantises a knob as `g(v / s) * s` (0x080D6572, 0x080D661C); FUN_11a07e40 takes
///   `f2i(g(pos))` of a read position (0x11A07F06);
/// - the boot-ROM library is laid out alphabetically (see `fract::fir_fr32`): the routine lies
///   between fir_fr32 (0x0401730C) and gen_* (0x04018634), where `floorf` is the only one-argument
///   float function (fabsf, ceilf, expf sort before fir; fmodf, frexpf take two arguments).
///
/// CONFIDENCE: medium (floor vs trunc differ only for negative inputs, none observed).
pub fn floorf(m: &mut Machine) -> R {
    ret(m, fa(m).floor())
}

/// `sqrtf(x)` at 0x0401D7E0. Evidence: the easing curves in FUN_080e2144 (decomp.c:38150): cases
/// 0xF / 0x10 / 0x11 are Penner's circular easings (in, out, in-out: `(1 - g(..)) * 0.5` for
/// x < 0.5 and `(g(..) + 1) * 0.5` above), next to the Penner back (case 0x12, constants 1.70158 /
/// 2.70158) and elastic (cases 0x13 / 0x14) easings; the circular ones need a square root. The
/// alphabetical ROM layout puts it after sinf (0x0401CFB8) and before vecsmlt (0x0401EB70).
/// Correctly rounded binary32 (as IEEE sqrt). CONFIDENCE: medium.
pub fn sqrtf(m: &mut Machine) -> R {
    ret(m, fa(m).sqrt())
}

/// `cosf(x)` at 0x04015188. Evidence: easing case 0x14 (decomp.c:38238) is `(x - 1)^4 * g(4.5 pi
/// x)`, an elastic easing; the alphabetical ROM layout places it between cos_fr32 (0x04014E40) and
/// fir_fr32 (0x0401730C), where `cosf` sorts (`sinf` is 0x0401CFB8). Computed in binary64 and
/// rounded. CONFIDENCE: medium; last bit low (as `sinf`).
pub fn cosf(m: &mut Machine) -> R {
    ret(m, (fa(m) as f64).cos() as f32)
}

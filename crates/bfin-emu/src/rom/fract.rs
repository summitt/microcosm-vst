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

/// 40-bit (9.31 `accum`) value passed as a low word plus a sign-extended high byte.
fn acc40(lo: u32, hi: u32) -> i64 {
    ((hi as u8 as i8 as i64) << 32) | lo as i64
}

/// `accum` divide (ISO TR 18037 9.31): (R0:R1) / (R2:R3) -> R0:R1, each operand as low word plus
/// sign-extended high byte (callers build them with `R0 = A0.W; R1 = A0.X` / `R3 = R3.B (X)`, and
/// move the result back with `A1.W = R0; A1.X = R1`). Evidence:
/// - voice render 0x080B9F74 and looper 0x11A09292 divide `|target - current|` by the accum
///   constant at 0x11B00CD0 = {0x80000000, 7} = 15.0, then step `current` toward `target` 16 times
///   with clamping: a linear parameter ramp (a multiply by 15 would overshoot every block);
/// - FUN_11a079a8 computes `fb = q + q / (1.0 - f)` (q = obj+0x34, f = fract32 of its float
///   argument, 1.0 = accum {0x80000000, 0} at 0x11B00934) and clamps it to [-1, 1]: the classic
///   resonant-filter feedback formula.
///
/// CONFIDENCE: medium for the operation; low for rounding (truncation toward zero chosen) and for
/// overflow / division by zero (saturation to the 40-bit range chosen; FUN_11a079a8 at f = 1.0
/// divides by 2^-31 and relies on its own clamp afterwards).
pub fn accum_div(m: &mut Machine) -> R {
    const MAX: i128 = (1 << 39) - 1;
    const MIN: i128 = -(1 << 39);
    let a = acc40(r(m, 0), r(m, 1)) as i128;
    let b = acc40(r(m, 2), r(m, 3)) as i128;
    let q = match b {
        0 if a < 0 => MIN,
        0 => MAX,
        _ => ((a << 31) / b).clamp(MIN, MAX),
    } as i64;
    set_r0(m, q as u32);
    m.set_reg(crate::reg::Reg::R(1), (q >> 32) as u32);
    Ok(())
}

/// Modified Bessel function of the first kind, order 0 (power series; converges for all x).
fn bessel_i0(x: f64) -> f64 {
    let q = x * x / 4.0;
    let (mut term, mut sum, mut k) = (1.0f64, 1.0f64, 1.0f64);
    while term > sum * 1e-17 {
        term *= q / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Window generator at 0x04018634, implemented as libdsp `gen_kaiser_fr32(w[], beta, a, n)`:
/// `w[i * a] = I0(beta * sqrt(1 - ((i - h) / h)^2)) / I0(beta)`, `h = (n - 1) / 2`, i = 0..n-1,
/// as fract32 (rounded, saturated). Arguments: R0 = w, R1:R2 = beta as a binary64 (low:high),
/// `[SP+12]` = a (stride), `[SP+16]` = n.
///
/// Evidence: FUN_080bfb52 (0x080BFCA4) calls it with beta = 15.0 (0x11B00CF8), a = 1, n = 800 into
/// 0x08002E14, then splits the result into the rising half 0x08002194[400] and the falling half
/// 0x080027D4[400]; the grain-switch code (decomp.c:2909-2915) crossfades `new * rise[i] + old *
/// fall[i]` with fract32 multiplies, so the output is a symmetric fract32 bell from ~0 to ~1. The
/// same holds for the 400-point call (0x080BFD0E, 0x11B00D00 = 15.0) split into the grain fade-in
/// 0x08003A94[200] / fade-out 0x08003DB4[200] (decomp.c:2985-2996). FUN_080ba67c passes the
/// parameter through `f_to_f64`, so it is a 64-bit floating parameter (libdsp `gen_kaiser_fr32` /
/// `gen_gaussian_fr32` take a `long double`).
///
/// CONFIDENCE: low. The call sites fix the argument layout, the bell shape and the fract32
/// scaling, but not the window family: Kaiser and Gaussian are the only libdsp windows with a
/// parameter. Kaiser is chosen because beta = 15 gives a usable ~100-sample fade (half-height at
/// |x| ~ 0.3 of the half-width), whereas a libdsp Gaussian with alpha = 15 would collapse each
/// fade to ~15 samples (half-height at |x| ~ 0.08). Exact edge values and rounding are unpinned.
pub fn gen_window(m: &mut Machine) -> R {
    let w = r(m, 0);
    let beta = f64::from_bits(r(m, 1) as u64 | (r(m, 2) as u64) << 32);
    let stride = arg(m, 3)?;
    let n = arg(m, 4)? as i32;
    if n <= 0 {
        return Ok(());
    }
    let h = (n - 1) as f64 / 2.0;
    let norm = bessel_i0(beta);
    for i in 0..n as u32 {
        let x = if h == 0.0 { 0.0 } else { (i as f64 - h) / h };
        let v = bessel_i0(beta * (1.0 - x * x).max(0.0).sqrt()) / norm;
        let addr = w.wrapping_add(i.wrapping_mul(stride).wrapping_mul(4));
        m.try_write_u32(addr, to_fr32(v))?;
    }
    Ok(())
}

/// Reads `n` fract32 words at `at`.
fn read_words(m: &Machine, at: u32, n: u32) -> Result<Vec<i32>, EmuError> {
    Ok(m.try_read_bytes(at, 4 * n as usize)?
        .chunks(4)
        .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
        .collect())
}

/// Rounds a fract32 x fract32 product sum (scaled by 2^62) to fract32: to nearest, ties to even
/// (the Blackfin default unbiased rounding), saturating.
fn round_acc(acc: i128) -> i32 {
    let mut q = acc >> 31;
    let rem = acc & 0x7FFF_FFFF;
    if rem > 0x4000_0000 || (rem == 0x4000_0000 && q & 1 == 1) {
        q += 1;
    }
    q.clamp(i32::MIN as i128, i32::MAX as i128) as i32
}

/// libdsp `fir_fr32(x[], y[], n, fir_state_fr32 *s)` at 0x0401730C: `y[i] = sum_j h[j] * x[i-j]`
/// over `k` taps, the past inputs kept in the circular delay line of the state. Arguments:
/// R0 = x, R1 = y (in place at both call sites), R2 = n, `[SP+12]` = state.
///
/// State (`fir_state_fr32`, libdsp `fir_init(s, h, d, k, l)`): `+0 h` coefficients, `+4 d` delay
/// line (k words), `+8 p` read/write pointer into d, `+0xC k` taps, `+0x10 l` (interpolation
/// index, unused by `fir_fr32`). Evidence:
/// - FUN_11a03d6a (0x11A03F30-0x11A03F6A) fills both states 0x11902DC8 / 0x11902E68 as
///   `{h = 0x11902F08, d = p = state + 0x14, k = 35, l = 0}`: each delay line is exactly the 35
///   words between its state and the next object (0x11902DDC..0x11902E68, 0x11902E7C..0x11902F08);
/// - FUN_11a04d0c writes the 35 coefficients at 0x11902F08: symmetric (h[j] = h[34-j], centre
///   0x6F253900), sum 1.0555, a linear-phase low-pass (about +-0.5 dB to 20 kHz, -40 dB above
///   22 kHz at 48 kHz): an anti-alias/band-limit FIR, which no IIR coefficient layout fits;
/// - main process 0x11A030A2 / 0x11A030BE filters the 16-sample input blocks in place;
/// - the boot-ROM library is laid out alphabetically (cos_fr32 0x04014E40, cosf 0x04015188,
///   **fir_fr32 0x0401730C**, floorf 0x040175A4, gen_* 0x04018634, mean_fr32 0x0401ACFC, modff
///   0x0401ADEC, sin_fr32, sinf, sqrtf, vecsmlt, vecvadd, vecvmlt), which places this routine
///   between cosf and floorf.
///
/// The symmetric taps make the coefficient order irrelevant for the firmware's filter; the delay
/// line is private to this routine, so its internal order is the HLE's choice (newest sample at
/// `p`, `p` advancing circularly). Products are summed exactly and rounded once.
/// CONFIDENCE: high for the operation (k-tap FIR with state); low for the last bit (the ROM's
/// accumulator width and final rounding are unknown).
pub fn fir_fr32(m: &mut Machine) -> R {
    let (x, y, n, s) = (arg(m, 0)?, arg(m, 1)?, arg(m, 2)? as i32, arg(m, 3)?);
    let h = m.try_read_u32(s)?;
    let d = m.try_read_u32(s + 4)?;
    let mut p = m.try_read_u32(s + 8)?;
    let k = m.try_read_u32(s + 12)? as i32;
    if n <= 0 || k <= 0 {
        return Ok(());
    }
    let (n, k) = (n as u32, k as u32);
    let taps = read_words(m, h, k)?;
    let mut delay = read_words(m, d, k)?;
    let input = read_words(m, x, n)?;
    let mut pos = p.wrapping_sub(d) / 4 % k;
    let mut out = Vec::with_capacity(4 * n as usize);
    for &v in &input {
        delay[pos as usize] = v;
        let acc: i128 = (0..k)
            .map(|j| taps[j as usize] as i128 * delay[((pos + k - j) % k) as usize] as i128)
            .sum();
        out.extend_from_slice(&round_acc(acc).to_le_bytes());
        pos = (pos + 1) % k;
    }
    p = d + 4 * pos;
    let bytes: Vec<u8> = delay.iter().flat_map(|v| v.to_le_bytes()).collect();
    m.try_write_bytes(d, &bytes)?;
    m.try_write_u32(s + 8, p)?;
    m.try_write_bytes(y, &out)
}

/// libdsp `mean_fr32(a[], n)` at 0x0401ACFC: the arithmetic mean of `n` fract32 values, in R0.
/// Evidence:
/// - the single call (main process 0x11A033A6, R0 = obj+0xB4C, R1 = 16) reduces the 16
///   per-sample outputs of the two-stage attack/release envelope follower (obj+0x710 / +0x740)
///   to one value per block, stored at obj+0x758 (0x08004ED8) and read once per block by the
///   level logic FUN_080d6c96 (`fr32_to_f`, then a one-pole smoother);
/// - the alphabetical ROM layout (see [`fir_fr32`]) puts it between gen_* (0x04018634) and modff
///   (0x0401ADEC): of the libdsp (pointer, count) -> fract32 reductions (mean, rms, var, vecmax,
///   vecmin, ...) only `mean_fr32` sorts there, and its 240-byte size fits.
///
/// CONFIDENCE: medium for the identity (from the layout); low for rounding (the exact sum divided
/// by n, truncated toward zero; the firmware's input is a non-negative envelope, where this equals
/// floor).
pub fn mean_fr32(m: &mut Machine) -> R {
    let (a, n) = (arg(m, 0)?, arg(m, 1)? as i32);
    if n <= 0 {
        set_r0(m, 0);
        return Ok(());
    }
    let sum: i64 = read_words(m, a, n as u32)?.iter().map(|&v| v as i64).sum();
    set_r0(m, (sum / n as i64) as i32 as u32);
    Ok(())
}

/// 9.31 `accum` multiply at 0x04022680: `(a, b, c)` with `a` in R0:R1, `b` in R2:`[SP+12]` (each a
/// 64-bit value whose high word is the sign-extended accumulator byte) and `c` in `[SP+16]`;
/// result `(a * b) >> 31` in R0:R1, saturated to the 40-bit range. Evidence:
/// - every call passes c = 0 and builds the operands as accum values (`R3 = R3.B (X)` for the
///   high byte, 0x11A02262, 0x11A08E38, 0x11A08000) and moves the result into an accumulator
///   (`A0.W = R0; A0.X = R1`, 0x11A022A2) or converts it with `i64_to_f` and multiplies by 2^-31
///   (exponent - 31, 0x11A08E4E-0x11A08E62): the result is 9.31;
/// - FUN_11a07e40 (0x11A08024) multiplies a `sin_fr32` value (sign-extended to an accum) by the
///   accum `f_to_accum(0.5 * x)`; FUN_11a0225a chains it with the accum constants at 0x11B006B4.
///
/// CONFIDENCE: medium for the operation; low for rounding (floor, i.e. an arithmetic shift, is
/// chosen) and saturation. The meaning of `c` is unknown: a non-zero `c` is reported as
/// `UnimplementedRom` instead of being guessed.
pub fn accum_mul(m: &mut Machine) -> R {
    const MAX: i128 = (1 << 39) - 1;
    const MIN: i128 = -(1 << 39);
    if arg(m, 4)? != 0 {
        return Err(EmuError::UnimplementedRom {
            pc: m.reg(crate::reg::Reg::RETS),
            target: 0x0402_2680,
        });
    }
    let a = acc40(r(m, 0), r(m, 1)) as i128;
    let b = acc40(r(m, 2), arg(m, 3)?) as i128;
    let p = ((a * b) >> 31).clamp(MIN, MAX) as i64;
    set_r0(m, p as u32);
    m.set_reg(crate::reg::Reg::R(1), (p >> 32) as u32);
    Ok(())
}

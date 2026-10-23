//! Our re-expression of the BF70x boot-ROM routines the firmware's DSP and control paths call.
//!
//! The boot ROM is not part of the firmware update; what is known about each routine (call-site
//! contracts, chosen semantics and their confidence) is in `re/findings/rom-routines.md`. The
//! emulator answers these calls with the same contracts; every function here is proven
//! bit-identical to the emulator's answer by `crates/mc-diff/tests/rom.rs`. Names follow the
//! findings doc's HLE names; vector routines take slices instead of (pointer, count) pairs.
//!
//! Routines with no function here are plain operations, bit-identical in Rust:
//! - soft-float arithmetic and compares (`f_add`, `f_sub`, `f_mul`, `f_div`, `f_lt`, `f_ge`,
//!   `f_eq`): the `f32` operators (IEEE binary32, round to nearest even);
//! - `memcpy` / `memset`: `copy_from_slice` / `fill`;
//! - the control-layer helpers `divmod`, `udivmod`, `divmod64`, `shl64` and the switch
//!   dispatcher: not on the audio path.

use crate::fixed::Fr32;

/// A 9.31 `accum` (40-bit accumulator) value, sign-extended to 64 bits.
pub type Accum = i64;

const ONE: f64 = 2_147_483_648.0;
const ACCUM_MAX: i64 = (1 << 39) - 1;
const ACCUM_MIN: i64 = -(1 << 39);

/// Rounds `v * 2^31` to nearest and saturates to fract32.
fn to_fr32(v: f64) -> Fr32 {
    (v * ONE).round() as i32 // `as` saturates
}

/// Sign-extends the low 40 bits (an accumulator's W:X parts).
fn acc40(v: i64) -> i64 {
    (v << 24) >> 24
}

/// Rounds a fract32 x fract32 product sum (scaled by 2^62) to fract32: to nearest, ties to even,
/// saturating.
fn round_rne(acc: i128) -> Fr32 {
    let mut q = acc >> 31;
    let rem = acc & 0x7FFF_FFFF;
    if rem > 0x4000_0000 || (rem == 0x4000_0000 && q & 1 == 1) {
        q += 1;
    }
    q.clamp(i32::MIN as i128, i32::MAX as i128) as i32
}

// ---- fract32 ------------------------------------------------------------------------------

/// `sin_fr32` (0x0401CCA4): `sin(pi/2 * x)`, rounded to fract32 and saturated.
pub fn sin_fr32(x: Fr32) -> Fr32 {
    to_fr32((std::f64::consts::FRAC_PI_2 * (x as f64 / ONE)).sin())
}

/// `cos_fr32` (0x04014E40): `cos(pi/2 * x)`, rounded to fract32 and saturated.
pub fn cos_fr32(x: Fr32) -> Fr32 {
    to_fr32((std::f64::consts::FRAC_PI_2 * (x as f64 / ONE)).cos())
}

/// The element multiply of the vector routines: `(a * b) >> 31` rounded to nearest, ties to
/// even, `-1 * -1` saturating (unlike [`crate::fixed::mul_fr`], which truncates).
fn vec_mul(a: Fr32, b: Fr32) -> Fr32 {
    round_rne(a as i128 * b as i128)
}

/// `vecvmlt_fr32(a, b, out, n)` (0x0401ED14): `out[i] = a[i] * b[i]` for `i < out.len()`.
/// The firmware often works in place (`out == a`); copy the input first.
pub fn vecvmlt_fr32(a: &[Fr32], b: &[Fr32], out: &mut [Fr32]) {
    for ((o, &x), &y) in out.iter_mut().zip(a).zip(b) {
        *o = vec_mul(x, y);
    }
}

/// `vecsmlt_fr32(a, s, out, n)` (0x0401EB70): `out[i] = a[i] * s` for `i < out.len()`.
pub fn vecsmlt_fr32(a: &[Fr32], s: Fr32, out: &mut [Fr32]) {
    for (o, &x) in out.iter_mut().zip(a) {
        *o = vec_mul(x, s);
    }
}

/// `vecvadd_fr32(a, b, out, n)` (0x0401EC90): saturating `out[i] = a[i] + b[i]`.
pub fn vecvadd_fr32(a: &[Fr32], b: &[Fr32], out: &mut [Fr32]) {
    for ((o, &x), &y) in out.iter_mut().zip(a).zip(b) {
        *o = x.saturating_add(y);
    }
}

/// `fir_fr32(x, y, n, state)` (0x0401730C): `y[i] = sum_j h[j] * x[i - j]` over `k = h.len()`
/// taps, for `i < x.len()` (= `y.len()`).
///
/// The libdsp state `{h, d, p, k}` is split into the taps `h`, the circular delay line `d`
/// (`k` words, the past inputs) and `p`, the delay-line index the next input is written to
/// (the state's pointer as a word offset into `d`). Each input is stored at `p`, the output sums
/// `h[j] * d[p - j]` (indices mod `k`) exactly and rounds once (to nearest, ties to even,
/// saturating), then `p` advances by one modulo `k`. Nothing happens when `k` or `n` is 0.
pub fn fir_fr32(x: &[Fr32], y: &mut [Fr32], h: &[Fr32], d: &mut [Fr32], p: &mut usize) {
    let k = h.len();
    if k == 0 || x.is_empty() {
        return;
    }
    debug_assert_eq!(d.len(), k);
    let mut pos = *p % k;
    for (out, &v) in y.iter_mut().zip(x) {
        d[pos] = v;
        let acc: i128 = (0..k)
            .map(|j| h[j] as i128 * d[(pos + k - j) % k] as i128)
            .sum();
        *out = round_rne(acc);
        pos = (pos + 1) % k;
    }
    *p = pos;
}

/// `mean_fr32(a, n)` (0x0401ACFC): the exact sum divided by `n`, truncated toward zero; 0 for
/// an empty slice.
pub fn mean_fr32(a: &[Fr32]) -> Fr32 {
    if a.is_empty() {
        return 0;
    }
    let sum: i64 = a.iter().map(|&v| v as i64).sum();
    (sum / a.len() as i64) as i32
}

/// Modified Bessel function of the first kind, order 0 (power series).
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

/// The window generator (0x04018634), as libdsp `gen_kaiser_fr32(w, beta, a, n)`:
/// `w[i * a] = I0(beta * sqrt(1 - ((i - h) / h)^2)) / I0(beta)` for `i < n`, `h = (n - 1) / 2`,
/// rounded to fract32. Other words of `w` are left alone.
pub fn gen_window(w: &mut [Fr32], beta: f64, a: usize, n: usize) {
    if n == 0 {
        return;
    }
    let h = (n - 1) as f64 / 2.0;
    let norm = bessel_i0(beta);
    for i in 0..n {
        let x = if h == 0.0 { 0.0 } else { (i as f64 - h) / h };
        w[i * a] = to_fr32(bessel_i0(beta * (1.0 - x * x).max(0.0).sqrt()) / norm);
    }
}

// ---- 9.31 accum ---------------------------------------------------------------------------

/// `accum` divide (0x04020E98): `a / b` in 9.31, truncated toward zero and saturated to the
/// 40-bit range; division by zero saturates by the sign of `a`. Only the low 40 bits of each
/// operand count.
pub fn accum_div(a: Accum, b: Accum) -> Accum {
    let (a, b) = (acc40(a) as i128, acc40(b) as i128);
    match b {
        0 if a < 0 => ACCUM_MIN,
        0 => ACCUM_MAX,
        _ => ((a << 31) / b).clamp(ACCUM_MIN as i128, ACCUM_MAX as i128) as i64,
    }
}

/// `accum` multiply (0x04022680, third argument 0): `(a * b) >> 31` (floor), saturated to the
/// 40-bit range. Only the low 40 bits of each operand count.
pub fn accum_mul(a: Accum, b: Accum) -> Accum {
    let p = (acc40(a) as i128 * acc40(b) as i128) >> 31;
    p.clamp(ACCUM_MIN as i128, ACCUM_MAX as i128) as i64
}

// ---- conversions --------------------------------------------------------------------------

/// `f_to_fr32` (0x040212CC): `x * 2^31` truncated toward zero, saturated; NaN gives 0.
pub fn f_to_fr32(x: f32) -> Fr32 {
    (x as f64 * ONE).trunc() as i32
}

/// `fr32_to_f` (0x0402051C): `x / 2^31` (one rounding, in the int-to-float conversion).
pub fn fr32_to_f(x: Fr32) -> f32 {
    x as f32 / 2_147_483_648.0
}

/// `f_to_accum` (0x040213D4): `x * 2^31` truncated toward zero, saturated to 40 bits; NaN
/// gives 0.
pub fn f_to_accum(x: f32) -> Accum {
    ((x as f64 * ONE).trunc() as i64).clamp(ACCUM_MIN, ACCUM_MAX)
}

/// `i64_to_f` (0x040216D8): `(float)x`, round to nearest even. Callers scale an accumulator by
/// 2^-31 themselves.
pub fn i64_to_f(x: i64) -> f32 {
    x as f32
}

/// `f_to_f64` (0x04021CC8): exact widening.
pub fn f_to_f64(x: f32) -> f64 {
    x as f64
}

/// `f2i` (0x04020FD8): `(int32)x` truncated; out of range saturates, NaN gives 0.
pub fn f2i(x: f32) -> i32 {
    x as i32
}

/// `f2u` (0x0402101C): `(uint32)x` truncated; negative gives 0, too large saturates, NaN 0.
pub fn f2u(x: f32) -> u32 {
    x as u32
}

/// `i2f` (0x04021854): `(float)(int32)x`, round to nearest even.
pub fn i2f(x: i32) -> f32 {
    x as f32
}

/// `u2f` (0x040218A0): `(float)(uint32)x`, round to nearest even.
pub fn u2f(x: u32) -> f32 {
    x as f32
}

// ---- float math ---------------------------------------------------------------------------

/// `sinf` (0x0401CFB8): computed in binary64, rounded to binary32.
pub fn sinf(x: f32) -> f32 {
    (x as f64).sin() as f32
}

/// `cosf` (0x04015188): computed in binary64, rounded to binary32.
pub fn cosf(x: f32) -> f32 {
    (x as f64).cos() as f32
}

/// `floorf` (0x040175A4).
pub fn floorf(x: f32) -> f32 {
    x.floor()
}

/// `sqrtf` (0x0401D7E0), correctly rounded.
pub fn sqrtf(x: f32) -> f32 {
    x.sqrt()
}

/// `modff` (0x0401ADEC): `(fraction, integer part)` = `(x - truncf(x), truncf(x))`; an infinite
/// `x` has fraction ±0.
pub fn modff(x: f32) -> (f32, f32) {
    let ip = x.trunc();
    let frac = if x.is_infinite() {
        0.0f32.copysign(x)
    } else {
        x - ip
    };
    (frac, ip)
}

// ---- powf ---------------------------------------------------------------------------------

/// Fixed-point scale of the table derivation: values are `u128` multiples of 2^-63.
const POW_SCALE: u32 = 63;

/// `2^(-k/16)` for `k` in 0..=16, as a multiple of 2^-63 rounded down: `2^-k` (exact) through
/// four integer square roots, each rounded down. The result is below the exact value by less
/// than 2^-62, far less than any table entry's distance to a binary32 boundary (the closest,
/// `A2[3]`, is about 2^-56 from one; re/findings/chain-filters.md §4).
const fn pow2_neg_sixteenths(k: u32) -> u128 {
    let mut x: u128 = 1 << (POW_SCALE - k);
    let mut n = 0;
    while n < 4 {
        x = (x << POW_SCALE).isqrt();
        n += 1;
    }
    x
}

/// A positive multiple of 2^-63 truncated (rounded toward zero) to binary32 bits; 0 gives 0.
const fn truncate_to_f32_bits(x: u128) -> u32 {
    if x == 0 {
        return 0;
    }
    let top = 127 - x.leading_zeros(); // x in [2^top, 2^(top+1))
    let mant = if top >= 23 {
        x >> (top - 23)
    } else {
        x << (23 - top)
    };
    let exp = top + 127 - POW_SCALE;
    (exp << 23) | (mant as u32 & 0x007F_FFFF)
}

/// Binary32 bits of a normal positive float as a multiple of 2^-63 (exact).
const fn f32_bits_to_scaled(b: u32) -> u128 {
    let mant = ((b & 0x007F_FFFF) | 0x0080_0000) as u128;
    let shift = ((b >> 23) as i32) - 127 - 23 + POW_SCALE as i32;
    mant << shift
}

/// Cody & Waite's table `A1` for [`powf`]: `A1[i] = 2^(-(i-1)/16)` truncated to binary32, for
/// `i` in 1..=17 (bit patterns). `A1[0]` is unused (0).
pub const POW_A1: [u32; 18] = {
    let mut t = [0; 18];
    let mut i = 1;
    while i < 18 {
        t[i] = truncate_to_f32_bits(pow2_neg_sixteenths(i as u32 - 1));
        i += 1;
    }
    t
};

/// Cody & Waite's table `A2` for [`powf`]: `A2[j] = 2^(-(2j-1)/16) - A1[2j]` (the part of the
/// odd entries that `A1` misses) truncated to binary32, for `j` in 1..=8 (bit patterns).
/// `A2[0]` is unused (0).
pub const POW_A2: [u32; 9] = {
    let mut t = [0; 9];
    let mut j = 1;
    while j < 9 {
        let exact = pow2_neg_sixteenths(2 * j as u32 - 1);
        t[j] = truncate_to_f32_bits(exact - f32_bits_to_scaled(POW_A1[2 * j]));
        j += 1;
    }
    t
};

const F32_INF_BITS: u32 = 0x7F80_0000;

fn a1(i: usize) -> f32 {
    f32::from_bits(POW_A1[i])
}

/// `y > 0` and not NaN, tested on the bit pattern the way the firmware does (sign clear,
/// `bits <= +inf`, `bits != 0`).
fn positive_bits(y: f32) -> bool {
    let b = y.to_bits();
    b >> 31 == 0 && b as i32 <= F32_INF_BITS as i32 && b != 0
}

/// `y < 0` and not NaN on the bit pattern (sign set, `bits <= -inf` as signed, `bits != -0`), the
/// firmware's inline test.
pub(crate) fn negative_bits(y: f32) -> bool {
    let b = y.to_bits();
    b >> 31 == 1 && b as i32 <= 0xFF80_0000_u32 as i32 && b != 0x8000_0000
}

/// The firmware's `powf(x, y)` (its own routine at 0x11A00EBC, built on the ROM's soft-float
/// operations; spec in re/findings/chain-filters.md §4): Cody & Waite's POWER algorithm in
/// binary32 with the 16-entry tables [`POW_A1`] / [`POW_A2`]. Every operation, its operand
/// order and every special case follows the firmware, so the result is bit-identical to it,
/// including where it is not IEEE `powf` (a negative `x` with a non-integral `y` returns the
/// bit pattern `0xFFFFFFFF`; zero, infinite and NaN arguments have the firmware's results).
pub fn powf(x: f32, y: f32) -> f32 {
    let yb = y.to_bits();
    if yb & 0x7FFF_FFFF == 0 {
        return 1.0;
    }
    if yb == 1.0f32.to_bits() {
        return x;
    }
    let xb = x.to_bits();
    if xb & 0x7FFF_FFFF == 0 {
        return if positive_bits(y) { 0.0 } else { f32::INFINITY };
    }
    // A negative x: work on |x|; an integral y gives the result's sign by its parity.
    let mut odd = false;
    let mut xa = x;
    if negative_bits(x) {
        xa = f32::from_bits(xb ^ 0x8000_0000);
        if (-2_147_483_648.0..=2_147_483_648.0).contains(&y) {
            let iy = f2i(y);
            if (y - i2f(iy)).to_bits() & 0x7FFF_FFFF != 0 {
                return f32::from_bits(0xFFFF_FFFF);
            }
            odd = iy & 1 != 0;
        }
    }
    let signed = |v: f32| if odd { -v } else { v };
    if xa.to_bits() == F32_INF_BITS {
        return if positive_bits(y) {
            signed(f32::INFINITY)
        } else {
            0.0
        };
    }
    if xa.to_bits() == 1.0f32.to_bits() {
        return signed(1.0);
    }

    // xa = 2^m * g with g in [0.5, 1); p (odd, 1..=15) picks A1[p + 1], the table entry
    // nearest g from above in steps of 2^(-1/8).
    let xab = xa.to_bits();
    let g = f32::from_bits((xab & 0x807F_FFFF) | 0x3F00_0000);
    let mut p = if a1(9) >= g { 9 } else { 1 };
    if a1(p + 4) >= g {
        p += 4;
    }
    if a1(p + 2) >= g {
        p += 2;
    }
    // log2(g / A1[p + 1]) = u2, from s = 2 (g - a) / (g + a) and a short odd series.
    let a = a1(p + 1);
    let s = (((g - a) - f32::from_bits(POW_A2[(p + 1) >> 1])) / (g + a)) * 2.0;
    let v = s * s;
    let r = ((v * f32::from_bits(0x3C4C_E800)) + f32::from_bits(0x3DAA_AAAA)) * v * s;
    let k = f32::from_bits(0x3EE2_A8ED); // log2(e) - 1
    let u2 = ((s * k) + ((r * k) + r)) + s;
    // u1 = m - p/16 (exact in binary32).
    let m16 = (((xab as i32) >> 23) - 126) << 4;
    let u1 = i2f(m16 - p as i32) * 0.0625;

    // w = y * (u1 + u2) = iw1 / 16 + w2, carried in pieces whose leading part is a multiple of
    // 1/16 (REDUCE(v) = trunc(16 v) / 16).
    let y1 = 0.0625 * modff(y * 16.0).1;
    let y2 = y - y1;
    let w = y * u2 + y2 * u1;
    let w1 = modff(w * 16.0).1 * 0.0625;
    let w2 = w - w1;
    let w = y1 * u1 + w1;
    let w1 = modff(w * 16.0).1 * 0.0625;
    let w2 = (w - w1) + w2;
    let w3 = 0.0625 * modff(w2 * 16.0).1;
    let iw16 = (w3 + w1) * 16.0;
    let mut iw1 = f2i(iw16);
    let mut w2 = w2 - w3;

    let nan = iw16.to_bits() & 0x7FFF_FFFF > F32_INF_BITS;
    if (nan && positive_bits(y) == (1.0 < xa)) || iw1 > 0x7FE {
        return signed(f32::INFINITY);
    }
    if positive_bits(w2) {
        w2 -= 0.0625;
        iw1 += 1;
    }
    if (nan && negative_bits(y) != (1.0 < xa)) || iw1 < -0x7DF {
        return 0.0;
    }

    // 2^(iw1 / 16 + w2) = 2^mp * 2^(-pp / 16) * 2^w2, with 2^w2 - 1 by a polynomial.
    let mp = if iw1 < 0 { iw1 / 16 } else { iw1 / 16 + 1 };
    let pp = (mp * 16 - iw1) as usize;
    let mut z = w2 * f32::from_bits(0x3AAB_1518);
    for c in [0x3C1D_8D4B, 0x3D63_5837, 0x3E75_FDF0, 0x3F31_7218] {
        z = (z + f32::from_bits(c)) * w2;
    }
    let a = a1(pp + 1);
    let z = z * a + a;
    // ADX(z, mp): add mp to the exponent field (wrapping in its 8 bits).
    let zb = z.to_bits();
    let exp = (mp as u32).wrapping_add((zb >> 23) & 0xFF) & 0xFF;
    signed(f32::from_bits((zb & 0x807F_FFFF) | (exp << 23)))
}

// ---- integer division ---------------------------------------------------------------------

/// `i_div` (0x0402058C): signed `a / b` truncated; `i32::MIN / -1` wraps, `/ 0` gives 0.
pub fn i_div(a: i32, b: i32) -> i32 {
    if b == 0 {
        0
    } else {
        a.wrapping_div(b)
    }
}

/// `i_mod` (0x0402279C): C remainder (sign of `a`); `% 0` gives `a`.
pub fn i_mod(a: i32, b: i32) -> i32 {
    if b == 0 {
        a
    } else {
        a.wrapping_rem(b)
    }
}

/// `u_div` (0x04020610): unsigned `a / b`; `/ 0` gives 0.
pub fn u_div(a: u32, b: u32) -> u32 {
    a.checked_div(b).unwrap_or(0)
}

/// `u_mod` (0x0402287C): unsigned `a % b`; `% 0` gives `a`.
pub fn u_mod(a: u32, b: u32) -> u32 {
    a.checked_rem(b).unwrap_or(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_cos_quadrants() {
        assert_eq!(sin_fr32(0), 0);
        assert_eq!(sin_fr32(i32::MIN), i32::MIN, "sin(-pi/2) = -1");
        assert_eq!(cos_fr32(0), i32::MAX, "cos(0) = 1 saturates");
        assert_eq!(sin_fr32(i32::MAX), i32::MAX);
    }

    #[test]
    fn fir_is_a_delay_line_convolution() {
        // Taps [1/2, 1/4]: y[i] = x[i]/2 + x[i-1]/4, with the delay line carrying across calls.
        let h = [0x4000_0000, 0x2000_0000];
        let mut d = [0; 2];
        let mut p = 0;
        let mut y = [0; 2];
        fir_fr32(&[0x4000_0000, 0], &mut y, &h, &mut d, &mut p);
        assert_eq!(y, [0x2000_0000, 0x1000_0000]);
        fir_fr32(&[0, 0], &mut y, &h, &mut d, &mut p);
        assert_eq!(y, [0, 0]);
    }

    #[test]
    fn vector_multiply_rounds_to_nearest_even() {
        let mut o = [0; 3];
        vecvmlt_fr32(
            &[i32::MIN, 1, 3],
            &[i32::MIN, 0x4000_0000, 0x4000_0000],
            &mut o,
        );
        assert_eq!(
            o,
            [i32::MAX, 0, 2],
            "-1*-1 saturates; 0.5 LSB -> 0, 1.5 LSB -> 2"
        );
    }

    #[test]
    fn accum_ops() {
        const ONE: i64 = 1 << 31;
        assert_eq!(accum_div(ONE, 15 * ONE), ONE / 15);
        assert_eq!(accum_div(-ONE, 0), ACCUM_MIN);
        assert_eq!(accum_mul(2 * ONE, 3 * ONE), 6 * ONE);
        assert_eq!(accum_mul(ACCUM_MAX, ACCUM_MAX), ACCUM_MAX);
    }

    #[test]
    fn powf_is_close_to_ieee_and_keeps_the_firmware_special_cases() {
        for (x, y) in [
            (0.5f32, 1.0 / 200.0),
            (2.0, 0.5),
            (10.0, 2.0),
            (0.5, 3.3),
            (100.0, -0.25),
        ] {
            let (got, want) = (powf(x, y), x.powf(y));
            assert!(
                (got - want).abs() <= want * 4.0 * f32::EPSILON,
                "{x}^{y}: {got} vs {want}"
            );
        }
        assert_eq!(powf(-2.0, 3.0), -8.0);
        assert_eq!(powf(-2.0, 0.5).to_bits(), 0xFFFF_FFFF);
        assert_eq!(powf(0.0, -1.0), f32::INFINITY);
        assert_eq!(powf(7.0, 0.0), 1.0);
        // 0.5^inf is 2^-127, not 0.
        assert_eq!(powf(0.5, f32::INFINITY).to_bits(), 0x0040_0000);
    }

    /// The derived `A1` against an independent derivation in binary64 (whose error is far
    /// below the entries' distance to a binary32 boundary), and `A2` against its definition:
    /// `A1[2j] + A2[j]` is within one `A2` ulp below `2^(-(2j-1)/16)` in binary64.
    #[test]
    fn powf_tables_are_the_truncated_powers_of_two() {
        let trunc64 = |v: f64| {
            let b = v.to_bits();
            ((((b >> 52) & 0x7FF) as u32 + 127 - 1023) << 23) | ((b >> 29) as u32 & 0x7F_FFFF)
        };
        for (i, &a1) in POW_A1.iter().enumerate().skip(1) {
            let k = i as i32 - 1;
            let v = 0.5f64.powi(k / 16) * 2f64.powf(-((k % 16) as f64) / 16.0);
            assert_eq!(a1, trunc64(v), "A1[{i}]");
        }
        assert_eq!((POW_A1[1], POW_A1[17]), (0x3F80_0000, 0x3F00_0000));
        for j in 1..9 {
            let exact = 2f64.powf(-((2 * j - 1) as f64) / 16.0);
            let a1 = f32::from_bits(POW_A1[2 * j]) as f64;
            let a2 = f32::from_bits(POW_A2[j]) as f64;
            let ulp = f32::from_bits(POW_A2[j] + 1) as f64 - a2;
            let rest = exact - a1;
            assert!(a2 <= rest + 1e-16 && rest - a2 < ulp + 1e-16, "A2[{j}]");
        }
    }

    #[test]
    fn mean_truncates_toward_zero() {
        assert_eq!(mean_fr32(&[]), 0);
        assert_eq!(mean_fr32(&[1, 2]), 1);
        assert_eq!(mean_fr32(&[-1, -2]), -1);
        assert_eq!(mean_fr32(&[i32::MAX, i32::MAX]), i32::MAX);
    }
}

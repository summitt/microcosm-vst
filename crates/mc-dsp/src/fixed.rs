//! 1.31 fixed-point (fract32) primitives with the Blackfin+ semantics the firmware's DSP code
//! relies on: saturating add/subtract/negate/absolute value and the truncating fractional
//! multiply.

/// A 1.31 fixed-point value: `x / 2^31`, range `[-1, 1 - 2^-31]`.
pub type Fr32 = i32;

/// `a + b`, saturated to the fract32 range (Blackfin `R0 = R1 + R2 (S)`).
#[inline]
pub fn add_sat(a: Fr32, b: Fr32) -> Fr32 {
    a.saturating_add(b)
}

/// `a - b`, saturated to the fract32 range (Blackfin `R0 = R1 - R2 (S)`).
#[inline]
pub fn sub_sat(a: Fr32, b: Fr32) -> Fr32 {
    a.saturating_sub(b)
}

/// The Blackfin+ 32-bit fractional multiply as the emulator executes it (the accuracy
/// reference, Ruling R6): `(a * b) >> 31` with an arithmetic shift (rounded toward minus
/// infinity), keeping the low 32 bits. **Ports use this one** for every firmware
/// `Rd = Rs * Rt`, `(T)` and `(M,T)` multiply: the emulator's SLEIGH (bfin_plus.sinc, Mult32)
/// gives all three the same semantics. The firmware's L1 audio code uses `(T)` for 191 of its
/// 210 32-bit multiplies (e.g. the band filter FUN_11a06d34), the default form for 14.
///
/// It differs from the hardware (PRM) at two points, recorded as an open emulator-vs-hardware
/// risk in re/findings/emulator-selfcheck.md §5: `-1 * -1` wraps to `0x80000000` (hardware
/// saturates, see [`mul_fr`]), and the default form truncates (hardware presumably rounds).
#[inline]
pub fn mul_fr_t(a: Fr32, b: Fr32) -> Fr32 {
    ((a as i64 * b as i64) >> 31) as i32
}

/// The PRM's `(T)` fractional multiply: [`mul_fr_t`], except that the only overflowing product,
/// `-1 * -1`, saturates to `0x7FFFFFFF`. Not for ports (they must match the emulator, which
/// wraps there: use [`mul_fr_t`]); kept as the hardware reference for that corner.
#[inline]
pub fn mul_fr(a: Fr32, b: Fr32) -> Fr32 {
    let p = (a as i64 * b as i64) >> 31;
    p.min(i32::MAX as i64) as i32
}

/// `|a|`, saturated: `|-1|` is `0x7FFFFFFF` (Blackfin `R0 = ABS R1`).
#[inline]
pub fn abs_sat(a: Fr32) -> Fr32 {
    a.saturating_abs()
}

/// `-a`, saturated: `-(-1)` is `0x7FFFFFFF` (Blackfin `R0 = -R1 (S)`).
#[inline]
pub fn neg_sat(a: Fr32) -> Fr32 {
    a.saturating_neg()
}

/// The 40-bit accumulator range (Blackfin `A0`/`A1`: 32-bit `.W` plus the 8-bit `.X`), as a
/// sign-extended `i64`.
pub const ACC_MAX: i64 = (1 << 39) - 1;
pub const ACC_MIN: i64 = -(1 << 39);

/// Sign-extends the low 40 bits of `v` (an accumulator loaded from `.W` and `.X`).
#[inline]
pub fn acc40(v: i64) -> i64 {
    (v << 24) >> 24
}

/// `A0 += A1` on 40-bit accumulators, saturated to 40 bits (bfin_dspalu.sinc `accadd`:
/// both operands sign-extended from 40 bits, the sum clamped by `sat40s`).
#[inline]
pub fn acc_add_sat(a: i64, b: i64) -> i64 {
    (acc40(a) + acc40(b)).clamp(ACC_MIN, ACC_MAX)
}

/// `A0 -= A1` on 40-bit accumulators, saturated to 40 bits (bfin_dspalu.sinc `accsub`).
#[inline]
pub fn acc_sub_sat(a: i64, b: i64) -> i64 {
    (acc40(a) - acc40(b)).clamp(ACC_MIN, ACC_MAX)
}

/// `A0 = -A0` on a 40-bit accumulator, saturated: `-(-2^39)` is `2^39 - 1`
/// (bfin_dspalu.sinc `accneg`).
#[inline]
pub fn acc_neg_sat(a: i64) -> i64 {
    (-acc40(a)).clamp(ACC_MIN, ACC_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i32 = i32::MIN;
    const MAX: i32 = i32::MAX;
    const HALF: i32 = 0x4000_0000;

    #[test]
    fn add_and_sub_saturate() {
        assert_eq!(add_sat(MAX, 1), MAX);
        assert_eq!(add_sat(MAX, MAX), MAX);
        assert_eq!(add_sat(MIN, -1), MIN);
        assert_eq!(add_sat(MIN, MIN), MIN);
        assert_eq!(add_sat(HALF, HALF), MAX);
        assert_eq!(add_sat(-HALF, -HALF), MIN);
        assert_eq!(add_sat(5, -7), -2);
        assert_eq!(sub_sat(MIN, 1), MIN);
        assert_eq!(sub_sat(MAX, -1), MAX);
        assert_eq!(sub_sat(0, MIN), MAX);
        assert_eq!(sub_sat(-1, MIN), MAX);
        assert_eq!(sub_sat(MIN, MAX), MIN);
        assert_eq!(sub_sat(7, 5), 2);
    }

    #[test]
    fn mul_fr_truncates_and_saturates() {
        assert_eq!(mul_fr(MIN, MIN), MAX, "-1 * -1 saturates");
        assert_eq!(mul_fr(MAX, MAX), 0x7FFF_FFFE);
        assert_eq!(mul_fr(MIN, MAX), -MAX);
        assert_eq!(mul_fr(HALF, HALF), 0x2000_0000);
        assert_eq!(mul_fr(MIN, HALF), -HALF);
        assert_eq!(mul_fr(0, MIN), 0);
        // Truncation is toward minus infinity: the smallest positive and negative products.
        assert_eq!(mul_fr(1, 1), 0);
        assert_eq!(mul_fr(-1, 1), -1);
        assert_eq!(mul_fr(3, HALF), 1, "1.5 LSB truncates to 1");
        assert_eq!(mul_fr(-3, HALF), -2, "-1.5 LSB truncates to -2");
        assert_eq!(mul_fr(MIN, 1), -1);
        assert_eq!(mul_fr(MIN, -1), 1);
    }

    #[test]
    fn mul_fr_t_truncates_and_wraps_like_the_emulator() {
        assert_eq!(
            mul_fr_t(MIN, MIN),
            MIN,
            "-1 * -1 wraps (emulator), unlike mul_fr"
        );
        assert_eq!(mul_fr_t(MAX, MAX), 0x7FFF_FFFE);
        assert_eq!(mul_fr_t(MIN, MAX), -MAX);
        assert_eq!(mul_fr_t(HALF, HALF), 0x2000_0000);
        assert_eq!(mul_fr_t(1, 1), 0);
        assert_eq!(mul_fr_t(-1, 1), -1);
        assert_eq!(mul_fr_t(3, HALF), 1);
        assert_eq!(mul_fr_t(-3, HALF), -2);
        assert_eq!(mul_fr_t(MIN, -1), 1);
    }

    #[test]
    fn abs_and_neg_saturate() {
        assert_eq!(abs_sat(MIN), MAX);
        assert_eq!(abs_sat(MIN + 1), MAX);
        assert_eq!(abs_sat(-5), 5);
        assert_eq!(abs_sat(0), 0);
        assert_eq!(neg_sat(MIN), MAX);
        assert_eq!(neg_sat(MAX), MIN + 1);
        assert_eq!(neg_sat(0), 0);
        assert_eq!(neg_sat(-5), 5);
    }

    #[test]
    fn accumulator_ops_saturate_at_40_bits() {
        let (amax, amin) = ((1i64 << 39) - 1, -(1i64 << 39));
        assert_eq!(acc_add_sat(amax, 1), amax);
        assert_eq!(acc_add_sat(amin, -1), amin);
        assert_eq!(acc_add_sat(1 << 31, 1 << 31), 1 << 32);
        assert_eq!(acc_sub_sat(amin, 1), amin);
        assert_eq!(acc_sub_sat(amax, -1), amax);
        assert_eq!(acc_sub_sat(3 << 31, 1 << 31), 1 << 32);
        assert_eq!(acc_neg_sat(amin), amax);
        assert_eq!(acc_neg_sat(5), -5);
        // Only the low 40 bits of an operand count.
        assert_eq!(acc_add_sat(1 << 40, 7), 7);
        assert_eq!(acc_add_sat(0xFF_FFFF_FFFF, 0), -1);
    }
}

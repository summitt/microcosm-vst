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

/// Fractional multiply `(a * b) >> 31`, truncated (rounded toward minus infinity), as the
/// Blackfin+ 32-bit multiply `R0 = R1 * R2 (T)` that the firmware's L1 audio code uses almost
/// exclusively (191 of 210 32-bit multiplies in 0x11A0xxxx, e.g. the band filter FUN_11a06d34).
/// The only product that overflows, `-1 * -1`, saturates to `0x7FFFFFFF` (PRM).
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
}

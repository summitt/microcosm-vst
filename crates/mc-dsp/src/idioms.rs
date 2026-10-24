//! Inline idioms the firmware's compiled code repeats across modules, each re-expressed once:
//! the single wrap of an index or a clock value, the elapsed-time wrap of the sample clock, and
//! the float sign tests done on bit patterns.

/// The sample clock's range: it wraps to 0 at 86 400 000 samples (30 minutes at 48 kHz).
pub const CLOCK_WRAP: u32 = 86_400_000;

/// `x` wrapped once into `0..m`: `m` added below 0, subtracted at or above `m` (the firmware's
/// single add or subtract, wrapping like its 32-bit registers). A value more than one period
/// out stays out.
#[inline]
pub fn wrap_once(x: i32, m: i32) -> i32 {
    if x < 0 {
        x.wrapping_add(m)
    } else if m <= x {
        x.wrapping_sub(m)
    } else {
        x
    }
}

/// A clock value or clock difference wrapped once into `0..CLOCK_WRAP`.
#[inline]
pub fn wrap_clock(x: i32) -> i32 {
    wrap_once(x, CLOCK_WRAP as i32)
}

/// `clock - t` wrapped into the clock's range once (the firmware's elapsed-time idiom). The
/// bits are the same whatever the call site's signedness; a site that compares signed casts
/// the result to `i32`.
#[inline]
pub fn elapsed(clock: u32, t: u32) -> u32 {
    wrap_clock(clock.wrapping_sub(t) as i32) as u32
}

/// The firmware's inline "is negative" test on a float's bit pattern (sign set, below or at
/// `-inf`, not `-0`): negative NaNs and `-0.0` do not count.
#[inline]
pub fn below_zero(x: f32) -> bool {
    let b = x.to_bits() as i32;
    b <= 0xFF80_0000_u32 as i32 && b != i32::MIN
}

/// The firmware's inline "is positive" test on a float's bit pattern (sign clear, not `+0`,
/// at most `+inf`): NaNs and `+0.0` do not count.
#[inline]
pub fn above_zero(x: f32) -> bool {
    let b = x.to_bits() as i32;
    b > 0 && b <= 0x7F80_0000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_once_adds_or_subtracts_one_period() {
        assert_eq!(wrap_once(-1, 10), 9);
        assert_eq!(wrap_once(10, 10), 0);
        assert_eq!(wrap_once(9, 10), 9);
        assert_eq!(wrap_once(25, 10), 15);
        assert_eq!(wrap_once(i32::MIN, 10), i32::MIN + 10);
    }

    #[test]
    fn elapsed_wraps_once() {
        assert_eq!(elapsed(100, 40), 60);
        assert_eq!(elapsed(10, CLOCK_WRAP - 6), 16);
        assert_eq!(elapsed(CLOCK_WRAP - 1, 0), CLOCK_WRAP - 1);
        assert_eq!(elapsed(40, 100) as i32, CLOCK_WRAP as i32 - 60);
    }

    #[test]
    fn sign_tests_skip_zeros_and_nans() {
        assert!(below_zero(-1e-30) && below_zero(f32::NEG_INFINITY));
        assert!(!below_zero(-0.0) && !below_zero(0.0) && !below_zero(-f32::NAN));
        assert!(above_zero(1e-30) && above_zero(f32::INFINITY));
        assert!(!above_zero(0.0) && !above_zero(-0.0) && !above_zero(f32::NAN));
    }
}

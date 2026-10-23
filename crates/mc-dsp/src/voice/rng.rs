//! The firmware's random generator (spec: `re/findings/voice-trigger.md` §1): a linear
//! congruential generator, `x = 1664525 x + 1013904223 (mod 2^32)`, behind a 32-entry
//! Bays-Durham shuffle table, returning 30-bit values; and the range helper every random choice
//! of the grain engine and the preset step code goes through.
//!
//! One generator is shared by everything in the firmware (control-layer step callbacks and the
//! audio callback), so the engine owns one [`Rng`] and lends it to each user in turn.

use crate::rom::{f2i, i2f};

/// LCG multiplier and increment.
const MUL: u32 = 1_664_525;
const INC: u32 = 1_013_904_223;
/// LCG steps discarded before the table is filled.
const WARM_UP: usize = 8;
/// Shuffle-table entries.
const TABLE: usize = 32;
/// Draws are 30-bit: `range` scales them by `1 / 2^30`.
const DRAW_MASK: u32 = 0x3FFF_FFFF;
const DRAW_SCALE: f32 = 1_073_741_824.0;

/// The generator's state, as the firmware keeps it (0x080FA710..0x080FA798).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng {
    /// LCG state (0x080FA710).
    pub seed: u32,
    /// The table entry the last draw returned, unmasked; its low 5 bits pick the next entry
    /// (0x080FA714).
    pub last: u32,
    /// The shuffle table (0x080FA718).
    pub table: [u32; TABLE],
    /// Set by the first draw, which seeds the table (byte 0x080FA798).
    pub ready: bool,
}

impl Rng {
    /// The state at power-on: everything zero, the table filled on the first draw.
    pub fn power_on() -> Self {
        Rng {
            seed: 0,
            last: 0,
            table: [0; TABLE],
            ready: false,
        }
    }

    fn step(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(MUL).wrapping_add(INC);
        self.seed
    }

    /// The next 30-bit draw (FUN_080F3B94).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        if !self.ready {
            for _ in 0..WARM_UP {
                self.step();
            }
            for i in 0..TABLE {
                self.table[i] = self.step();
            }
            self.ready = true;
            self.last = self.table[TABLE - 1];
        }
        let i = (self.last & (TABLE as u32 - 1)) as usize;
        let x = self.step();
        self.last = self.table[i];
        self.table[i] = x;
        self.last & DRAW_MASK
    }

    /// A draw scaled to `lo..=hi` (FUN_080E2D58), in the firmware's float arithmetic:
    /// `f2i(lo + (hi - lo + 1) * (draw / 2^30))`. `hi - lo + 1` wraps as an `i32`; rounding can
    /// give `hi + 1` for a draw just below 2^30.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        let span = hi.wrapping_sub(lo).wrapping_add(1);
        let unit = i2f(self.next() as i32) / DRAW_SCALE;
        f2i(i2f(lo) + i2f(span) * unit)
    }
}

impl Default for Rng {
    fn default() -> Self {
        Self::power_on()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_draw_seeds_the_table_from_zero() {
        let mut r = Rng::power_on();
        let d = r.next();
        assert!(r.ready);
        // Seed after 8 + 32 + 1 LCG steps from 0.
        let mut x = 0u32;
        for _ in 0..41 {
            x = x.wrapping_mul(MUL).wrapping_add(INC);
        }
        assert_eq!(r.seed, x);
        assert!(d <= DRAW_MASK);
    }

    #[test]
    fn range_stays_in_bounds() {
        let mut r = Rng::power_on();
        for _ in 0..1000 {
            let v = r.range(300, 400);
            assert!((300..=401).contains(&v));
        }
        assert!((5..=6).contains(&r.range(5, 5)));
    }
}

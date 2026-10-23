//! The envelope follower of the main block process (step 6; spec: `re/findings/chain-filters.md`
//! §3): the band-filtered input's `(|L| + |R|) / 2` through two attack/release one-pole stages,
//! each a [`Detector`] (the firmware's detector type, whose setters are FUN_080C0BE8 /
//! FUN_080C0C28), and the block mean of the second stage, the onset level.

use crate::fixed::{abs_sat, add_sat, mul_fr_t, sub_sat, Fr32};
use crate::rom::{f_to_fr32, mean_fr32, powf};

/// The firmware's attack/release detector (0x30 bytes) as the envelope stage uses it. Its
/// float state (+0x00), retrigger flag (+0x14) and float output (+0x2C) belong to the float
/// detector routines, which the main process does not run; they are not kept here.
#[derive(Debug, Clone, PartialEq)]
pub struct Detector {
    /// Attack time in samples (+0x0C): the distance to a rising input halves every `attack`
    /// samples.
    pub attack: f32,
    /// Release time in samples (+0x10), likewise for a falling input.
    pub release: f32,
    /// `0.5^(1 / attack)` (+0x04).
    pub attack_gain: f32,
    /// `0.5^(1 / release)` (+0x08).
    pub release_gain: f32,
    /// [`Self::attack_gain`] in 1.31 (+0x1C), what the envelope stage uses.
    pub attack_coef: Fr32,
    /// [`Self::release_gain`] in 1.31 (+0x20).
    pub release_coef: Fr32,
    /// The envelope (+0x18).
    pub state: Fr32,
    /// The envelope at the end of the last block (+0x24).
    pub out: Fr32,
    /// The last sample was in attack (input above the envelope; byte +0x28).
    pub rising: bool,
}

impl Detector {
    /// A detector with the given attack and release times (samples) and a zero envelope.
    pub fn new(attack: f32, release: f32) -> Self {
        let mut d = Self {
            attack: 0.0,
            release: 0.0,
            attack_gain: 0.0,
            release_gain: 0.0,
            attack_coef: 0,
            release_coef: 0,
            state: 0,
            out: 0,
            rising: false,
        };
        d.set_attack(attack);
        d.set_release(release);
        d
    }

    /// FUN_080C0BE8: the attack time `t` in samples (`t = 0` gives coefficient 0: instant
    /// attack).
    pub fn set_attack(&mut self, t: f32) {
        self.attack = t;
        self.attack_gain = powf(0.5, 1.0 / t);
        self.attack_coef = f_to_fr32(self.attack_gain);
    }

    /// FUN_080C0C28: the release time `t` in samples.
    pub fn set_release(&mut self, t: f32) {
        self.release = t;
        self.release_gain = powf(0.5, 1.0 / t);
        self.release_coef = f_to_fr32(self.release_gain);
    }

    /// One sample: `s = x + (s - x) * g`, with the attack gain when the envelope is below `x`,
    /// the release gain otherwise (saturating).
    #[inline]
    fn step(&mut self, x: Fr32) -> Fr32 {
        self.rising = self.state < x;
        let g = if self.rising {
            self.attack_coef
        } else {
            self.release_coef
        };
        self.state = add_sat(x, mul_fr_t(sub_sat(self.state, x), g));
        self.state
    }
}

/// The main process's envelope stage (audio object +0x6F8..+0x760, +0xACC..+0xB8C).
#[derive(Debug, Clone, PartialEq)]
pub struct EnvelopeFollower {
    /// First stage (+0x6F8), fed `(|L| + |R|) / 2`.
    pub stage1: Detector,
    /// Second stage (+0x728), fed the first.
    pub stage2: Detector,
    /// `|L|` of the last block (+0xACC).
    pub abs_l: [Fr32; 16],
    /// `|R|` of the last block (+0xB0C).
    pub abs_r: [Fr32; 16],
    /// The second stage's output per sample of the last block (+0xB4C).
    pub envelope: [Fr32; 16],
    /// The onset level: the mean of [`Self::envelope`] (+0x758).
    pub level: Fr32,
    /// The first stage at the end of the last block (+0x75C; the firmware zeroes it when the
    /// stage starts and writes it at the end).
    pub stage1_out: Fr32,
}

impl Default for EnvelopeFollower {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvelopeFollower {
    /// The power-on state of the audio setup FUN_11A03D6A: stage 1 attack 0, release 2.36
    /// samples; stage 2 attack 0.48, release 0.7 samples; everything else zero.
    pub fn new() -> Self {
        Self {
            stage1: Detector::new(0.0, 2.36),
            stage2: Detector::new(0.48, 0.7),
            abs_l: [0; 16],
            abs_r: [0; 16],
            envelope: [0; 16],
            level: 0,
            stage1_out: 0,
        }
    }

    /// Runs one block of the band-filtered input and returns the onset level.
    pub fn process(&mut self, l: &[Fr32; 16], r: &[Fr32; 16]) -> Fr32 {
        for i in 0..16 {
            let (al, ar) = (abs_sat(l[i]), abs_sat(r[i]));
            self.abs_l[i] = al;
            self.abs_r[i] = ar;
            let x = add_sat(al >> 1, ar >> 1);
            let e1 = self.stage1.step(x);
            self.envelope[i] = self.stage2.step(e1);
        }
        self.stage1.out = self.stage1.state;
        self.stage1_out = self.stage1.state;
        self.stage2.out = self.stage2.state;
        self.level = mean_fr32(&self.envelope);
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detector_gains() {
        // Attack 0: 1/0 = inf, and the firmware powf gives 2^-127 (not 0) for 0.5^inf.
        let d = Detector::new(0.0, 1.0);
        assert_eq!((d.attack_gain.to_bits(), d.attack_coef), (0x0040_0000, 0));
        assert_eq!(d.release_gain, 0.5);
        assert_eq!(d.release_coef, 0x4000_0000);
        let d = Detector::new(200.0, 250_000.0);
        assert!((d.attack_gain - 0.5f32.powf(1.0 / 200.0)).abs() < 1e-6);
    }

    #[test]
    fn follows_attack_and_release() {
        let mut e = EnvelopeFollower::new();
        let loud = [0x4000_0000; 16];
        let level = e.process(&loud, &loud);
        assert!(level > 0x3000_0000, "attack is fast: {level:#x}");
        assert!(e.stage1.rising || e.stage1.state == 0x4000_0000);
        for _ in 0..4 {
            e.process(&[0; 16], &[0; 16]);
        }
        assert!(e.level < 0x0100_0000, "release: {:#x}", e.level);
        assert!(!e.stage2.rising);
    }

    #[test]
    fn full_scale_saturates_abs() {
        let mut e = EnvelopeFollower::new();
        e.process(&[i32::MIN; 16], &[i32::MIN; 16]);
        assert_eq!(e.abs_l, [i32::MAX; 16]);
    }
}

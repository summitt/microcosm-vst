//! The Hold sampler's application-level state and setter (re/findings/hold-reverse-survey.md
//! §1, §8): the engaged flag app+0x58 and FUN_080D7BE0, which sets it, the grain engine's own
//! Hold ([`GrainEngine::set_hold`], FUN_080BB59A) and the Hold LED.
//!
//! The LED is UI, but its blink animation (object 0x8400417C, mode 2) draws from the one random
//! generator the grain engine and the presets share: one draw per blink step, and one more when
//! the preset variant shown changed. [`HoldLed`] models the animation's timing and its draws,
//! nothing of the light.

use crate::voice::GrainEngine;

/// The Hold sampler as the application object holds it, with its LED.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HoldControl {
    /// Hold is engaged [byte app+0x58]. The clock wrap, the preset load and MOSAIC read it.
    pub on: bool,
    /// The Hold LED's blink animation, as far as it draws random numbers.
    pub led: HoldLed,
}

impl HoldControl {
    /// The power-on state (the application constructor writes app+0x58 = 0; the LED is off).
    pub const fn new() -> Self {
        Self {
            on: false,
            led: HoldLed::new(),
        }
    }

    /// FUN_080D7BE0(app, on) at sample clock `clock`. Off always applies: the flag clears, the
    /// engine's Hold is set off and the LED stops. On applies only while the pedal is
    /// `engaged` (the onsets enabled, app+0x66C); then the flag sets, the engine's Hold is set
    /// on, which starts a fresh capture even when Hold was already on, and the LED starts
    /// blinking. A dropped request changes nothing. Returns the flag afterwards.
    pub fn set(&mut self, on: bool, engaged: bool, engine: &mut GrainEngine, clock: u32) -> bool {
        if !on {
            self.on = false;
            engine.set_hold(false, clock);
            self.led.stop();
        } else if engaged {
            self.on = true;
            engine.set_hold(true, clock);
            self.led.start(clock);
        }
        self.on
    }

    /// The release the engage, the bypass and the "copy preset" control call:
    /// FUN_080D7BE0(app, 0).
    pub fn release(&mut self, engine: &mut GrainEngine, clock: u32) {
        self.set(false, false, engine, clock);
    }
}

/// The blink's cycle in samples: 560 ms (FUN_080C7830's period, × 48 samples per ms).
const BLINK_CYCLE: i32 = 560 * 48;
/// Steps per cycle (the UI constructor's step count for the object, FUN_080C178C(·, 8)).
const BLINK_STEPS: i32 = 8;
/// One step: the cycle over the steps (3360 samples, 70 ms).
const BLINK_STEP: i32 = BLINK_CYCLE / BLINK_STEPS;
/// The UI update FUN_080D77DC runs on every 12th timer tick.
pub const UI_TICKS: u32 = 12;
/// The animation's step handler FUN_080C3C26 draws a fade time in this range (ms) per step.
const FADE_MS: (i32, i32) = (300, 600);
const CLOCK_WRAP: i32 = 86_400_000;

/// The Hold LED's blink (the animation object 0x8400417C, its UI-update steps FUN_080C1A2A and
/// its mode-2 step handler FUN_080C3C26), reduced to what reaches the random generator. While
/// it runs, every UI update (each 12th timer tick) checks whether the animation passed a step
/// boundary; when it did, the handler draws once for the step it leaves (steps 0..7, none for
/// 8), and once more when the preset variant shown changed. A cycle is 8 steps of 70 ms and
/// restarts from the update's clock once past step 8; it repeats until Hold is released.
///
/// The UI update enables the step handler (and so the draws) of the newest running animation
/// of the priority group only (FUN_080C7C3C): the one whose start clock is the greatest. The
/// one other animation of the group the engine models is the Reverse LED's
/// ([`crate::control::reverse::ReverseLed`]); while it is the newer one the Hold LED steps
/// without drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HoldLed {
    /// A start is pending: the next UI update initialises the animation [byte obj+0x34].
    pub start_pending: bool,
    /// A stop is pending: the next UI update ends it [byte obj+0xED].
    pub stop_pending: bool,
    /// The animation runs [byte obj+0xEC == 0].
    pub running: bool,
    /// The clock of the start request [obj+0x50].
    pub requested_at: u32,
    /// The clock the current cycle started at [obj+0x18].
    pub cycle_start: u32,
    /// The step reached in the cycle [obj+0x2C].
    pub step: i32,
    /// The preset variant the animation last saw [obj+0xF8] and the one it last showed
    /// [0x119037F0].
    pub variant: i32,
    pub shown: i32,
    /// The preset variant the UI shows (A–D as 0–3) [UI object 0x0800418C + 0x80]: set by the
    /// preset selection and load, copied to `variant` at the end of each UI update.
    pub ui_variant: i32,
}

impl HoldLed {
    pub const fn new() -> Self {
        Self {
            start_pending: false,
            stop_pending: false,
            running: false,
            requested_at: 0,
            cycle_start: 0,
            step: 0,
            variant: 0,
            shown: 0,
            ui_variant: 0,
        }
    }

    /// The UI shows preset `idx`'s variant (FUN_080C66D0 from the preset selection
    /// FUN_080DF6FC and the load: `idx & 3`, A-D as 0-3).
    pub fn show_preset(&mut self, idx: u32) {
        self.ui_variant = (idx & 3) as i32;
    }

    /// FUN_080C170E (from the LED setter FUN_080C7830 with "on"): a start at `clock`.
    pub fn start(&mut self, clock: u32) {
        self.start_pending = true;
        self.requested_at = clock;
    }

    /// FUN_080C1A18 (FUN_080C7830 with "off"): a stop.
    pub fn stop(&mut self) {
        self.stop_pending = true;
    }

    /// The UI update FUN_080C7C3C's two animation loops for this object, at sample clock
    /// `clock`: a pending start initialises it (its cycle from the request's clock), a pending
    /// stop ends it, and a running animation takes its step; then it copies the variant shown.
    /// The step handler, which draws from `engine`'s generator, runs only if this animation is
    /// the newest of its group: its start clock above `rival`, the greatest start clock of the
    /// group's other running animations that come before it in the UI's list (0 for none; the
    /// unsigned compare is strict, so an equal clock loses).
    pub fn ui_update(&mut self, clock: u32, rival: u32, engine: &mut GrainEngine) {
        if self.start_pending {
            self.start_pending = false;
            self.running = true;
            self.cycle_start = self.requested_at;
            self.step = 0;
        }
        if self.stop_pending {
            self.stop_pending = false;
            self.running = false;
        }
        if self.running {
            let enabled = rival < self.requested_at;
            self.advance(clock, enabled, engine);
        }
        self.variant = self.ui_variant;
    }

    /// FUN_080C1A2A's step check for a running animation; the handler runs if `enabled`.
    fn advance(&mut self, clock: u32, enabled: bool, engine: &mut GrainEngine) {
        let mut since = clock.wrapping_sub(self.cycle_start) as i32;
        if since < 0 {
            since = since.wrapping_add(CLOCK_WRAP);
        } else if CLOCK_WRAP <= since {
            since -= CLOCK_WRAP;
        }
        let n = since / BLINK_STEP;
        if self.step < n {
            if enabled {
                self.step_handler(engine);
            }
            self.step = n;
        }
        if BLINK_STEPS < self.step {
            // The cycle count is the "repeat forever" one (0x400): always restart.
            self.step = 0;
            self.cycle_start = clock;
        }
    }

    /// FUN_080C3C26 in mode 2 for the step being left: a fade time for steps 0–7, and one for
    /// the variant's light when the variant changed.
    fn step_handler(&mut self, engine: &mut GrainEngine) {
        if (0..BLINK_STEPS).contains(&self.step) {
            engine.rng.range(FADE_MS.0, FADE_MS.1);
        }
        if self.variant != self.shown {
            engine.rng.range(FADE_MS.0, FADE_MS.1);
            self.shown = self.variant;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_needs_the_engage_and_off_always_applies() {
        let mut e = Box::new(GrainEngine::new());
        let mut h = HoldControl::new();
        assert!(!h.set(true, false, &mut e, 100), "dropped while bypassed");
        assert_eq!(e.hold, 0);
        assert!(!h.led.start_pending);
        assert!(h.set(true, true, &mut e, 200));
        assert_eq!((e.hold, e.hold_time), (1, 200));
        assert!(
            h.set(true, false, &mut e, 300),
            "a dropped request keeps Hold on"
        );
        assert_eq!(e.hold_time, 200);
        h.release(&mut e, 400);
        assert!(!h.on);
        assert_eq!(e.hold, 0);
    }

    #[test]
    fn the_blink_draws_once_per_step() {
        let mut e = Box::new(GrainEngine::new());
        let mut led = HoldLed::new();
        led.start(1000);
        let mut draws = 0;
        let mut clock = 0;
        while clock < 1000 + 2 * BLINK_CYCLE as u32 {
            let before = e.rng.clone();
            led.ui_update(clock, 0, &mut e);
            draws += usize::from(e.rng != before);
            clock += 576;
        }
        // Two cycles: steps 0..7 draw, the eighth step's end restarts the cycle.
        assert!((14..=16).contains(&draws), "{draws} draws");
        led.stop();
        led.ui_update(clock, 0, &mut e);
        assert!(!led.running);
    }

    #[test]
    fn a_newer_animation_takes_the_draws() {
        let mut e = Box::new(GrainEngine::new());
        let mut led = HoldLed::new();
        led.start(1000);
        let mut clock = 1000;
        while clock < 1000 + BLINK_CYCLE as u32 {
            let before = e.rng.clone();
            led.ui_update(clock, 1000, &mut e);
            assert_eq!(e.rng, before, "an equal start clock loses");
            clock += 576;
        }
        assert!(led.running && led.step > 0, "it still steps");
    }
}

//! Reverse at the application level (re/findings/hold-reverse-survey.md §2): the flag
//! app+0x47D0, its setter FUN_080DB372 and the Reverse LED.
//!
//! The setter stores the flag, which MOSAIC's per-tick callback re-applies to every voice
//! ([`crate::presets::PresetControl::reverse`]), and sets every voice's requested direction at
//! once ([`GrainEngine::set_direction_all`]). A voice latches the direction when its next grain
//! starts, so a grain already playing keeps its own.
//!
//! The LED is UI, and its animation (object 0x84002660) draws no random numbers. But it shares
//! the Hold LED's priority group: while it is the newer of the two, the UI update enables its
//! step handler instead of the Hold LED's, and the Hold LED's draws from the shared generator
//! stop (§2.5). [`ReverseLed`] models its lifetime for that.

use crate::presets::ProgramLayer;
use crate::voice::GrainEngine;

/// Reverse as the application object holds it, with its LED.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReverseControl {
    /// Reverse is on [byte app+0x47D0]. The same byte as
    /// [`crate::presets::PresetControl::reverse`], which MOSAIC reads; [`Self::set`] writes both.
    pub on: bool,
    /// The Reverse LED's animation, as far as it decides which LED handler runs.
    pub led: ReverseLed,
}

impl ReverseControl {
    /// The power-on state (app+0x47D0 = 0; the LED is off).
    pub const fn new() -> Self {
        Self {
            on: false,
            led: ReverseLed::new(),
        }
    }

    /// FUN_080DB372(app, on, 0) at sample clock `clock` (the CC 47 handler's call): the flag,
    /// every voice's requested direction (reverse when on) and the LED's animation, started
    /// whichever way it turned. Nothing else: no fade, no voice release. It applies whether
    /// or not the pedal is engaged.
    pub fn set(
        &mut self,
        on: bool,
        engine: &mut GrainEngine,
        presets: &mut ProgramLayer,
        clock: u32,
    ) {
        self.on = on;
        presets.control.reverse = on;
        engine.set_direction_all(u32::from(on));
        self.led.start(clock);
    }
}

/// One cycle of the LED's animation in samples: 450 ms (FUN_080C78D4 / FUN_080C787E's period,
/// × 48 samples per ms).
const CYCLE: i32 = 450 * 48;
/// Steps per cycle (the UI constructor's FUN_080C178C(·, 10) for the object).
const STEPS: i32 = 10;
/// One step: the cycle over the steps (2160 samples, 45 ms).
const STEP: i32 = CYCLE / STEPS;
/// The animation runs this many cycles, then stops (FUN_080C170E's count argument).
const CYCLES: i32 = 2;
const CLOCK_WRAP: i32 = 86_400_000;

/// The Reverse LED's animation (object 0x84002660 and the generic steps FUN_080C1A2A), reduced
/// to its lifetime: a start pends until the next UI update, which starts the first cycle from
/// the request's clock; a cycle is 10 steps of 45 ms and restarts from the update's clock once
/// past step 10; after the second cycle the animation stops itself (a pending stop that the
/// next UI update takes). Its step handler (FUN_080C32C2) only moves lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReverseLed {
    /// A start is pending [byte obj+0x34].
    pub start_pending: bool,
    /// A stop is pending [byte obj+0xED].
    pub stop_pending: bool,
    /// The animation runs [byte obj+0xEC == 0].
    pub running: bool,
    /// The clock of the start request [obj+0x50]; once started also its priority clock
    /// [obj+0x38].
    pub requested_at: u32,
    /// The clock the current cycle started at [obj+0x18].
    pub cycle_start: u32,
    /// The step reached in the cycle [obj+0x2C].
    pub step: i32,
    /// The cycles completed [obj+0x0C].
    pub cycles: i32,
}

impl ReverseLed {
    pub const fn new() -> Self {
        Self {
            start_pending: false,
            stop_pending: false,
            running: false,
            requested_at: 0,
            cycle_start: 0,
            step: 0,
            cycles: 0,
        }
    }

    /// FUN_080C170E (from FUN_080C78D4 / FUN_080C787E): a start at `clock`. A start while it
    /// runs starts it over at the next UI update.
    pub fn start(&mut self, clock: u32) {
        self.start_pending = true;
        self.requested_at = clock;
    }

    /// The UI update FUN_080C7C3C for this object at sample clock `clock`. Its first loop takes
    /// a pending start (the first cycle from the request's clock), then a pending stop; the
    /// second takes a running animation's step. Returns the clock the Hold LED must beat to be
    /// the newest animation of the group (the first loop's selection, before the step): this
    /// one's start clock while it runs, else 0.
    pub fn ui_update(&mut self, clock: u32) -> u32 {
        if self.start_pending {
            self.start_pending = false;
            self.running = true;
            self.cycle_start = self.requested_at;
            self.step = 0;
            self.cycles = 0;
        }
        if self.stop_pending {
            self.stop_pending = false;
            self.running = false;
        }
        if !self.running {
            return 0;
        }
        let rival = self.requested_at;
        self.advance(clock);
        rival
    }

    /// FUN_080C1A2A's step check for a running animation (the handler draws nothing).
    fn advance(&mut self, clock: u32) {
        let mut since = clock.wrapping_sub(self.cycle_start) as i32;
        if since < 0 {
            since = since.wrapping_add(CLOCK_WRAP);
        } else if CLOCK_WRAP <= since {
            since -= CLOCK_WRAP;
        }
        let n = since / STEP;
        if self.step < n {
            self.step = n;
        }
        if STEPS < self.step {
            self.cycles += 1;
            if self.cycles < CYCLES {
                self.step = 0;
                self.cycle_start = clock;
            } else {
                self.stop_pending = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setter_sets_every_voice_and_the_flag() {
        let mut e = Box::new(GrainEngine::new());
        let mut layer = ProgramLayer::new();
        let mut r = ReverseControl::new();
        e.voices[3].dir_req = 0;
        r.set(true, &mut e, &mut layer, 500);
        assert!(r.on && layer.control.reverse);
        assert!(e.voices.iter().all(|v| v.dir_req == 1));
        assert!(
            e.voices.iter().all(|v| v.dir == 0),
            "no grain changes direction"
        );
        assert!(r.led.start_pending && r.led.requested_at == 500);
        r.set(false, &mut e, &mut layer, 600);
        assert!(!r.on && !layer.control.reverse);
        assert!(e.voices.iter().all(|v| v.dir_req == 0));
    }

    #[test]
    fn the_animation_runs_two_cycles() {
        let mut led = ReverseLed::new();
        led.start(1000);
        let mut clock = 1000;
        let mut last_rival = 0;
        while led.running || led.start_pending || clock == 1000 {
            last_rival = led.ui_update(clock).max(last_rival);
            clock += 576;
        }
        assert_eq!(last_rival, 1000);
        // Two cycles of a little over 11 steps each (the restart waits for the update grid).
        let ran = clock - 1000;
        assert!(
            (2 * 11 * STEP as u32..2 * 13 * STEP as u32).contains(&ran),
            "{ran}"
        );
        assert_eq!(led.ui_update(clock), 0);
    }
}

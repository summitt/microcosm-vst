//! Hold and Reverse through `MicrocosmEngine` against the firmware
//! (re/findings/hold-reverse-survey.md).
//!
//! Every block of every run asserts bit-exact: the output words, the grain engine's random
//! generator, every grain-engine field, the Hold LED's blink state, the Reverse LED's
//! animation and the UI-update counter (the blink draws from the shared generator, and the
//! Reverse LED takes those draws while it is the newer animation: survey §8, §2.5), app+0x58
//! against `status().hold`, and app+0x47D0 against `status().reverse` and
//! `PresetControl::reverse`.
//!
//! - `hold_matches_firmware_across_mosaic`: from the `mosaic-a` snapshot at 8X with Activity at
//!   full, CC 48 on the firmware and `ControlState::hold` in Rust engage Hold while voices
//!   play, hold it for 10 s (past the 0x60000-sample record stop), release it, engage it again,
//!   change MOSAIC A→B→C→D by Program Change while held, and release it. Noise bursts while
//!   held must not trigger. The record buffer is compared at the phase ends. Each MOSAIC Hold
//!   branch point of the survey's §3 is reached at least once (counted from firmware state).
//! - `hold_across_the_clock_wrap_matches_firmware`: Hold engaged 1.3 s before the sample clock
//!   wraps (the wrap keeps the onsets and launchers while held; the record deadline wraps
//!   below the clock).
//! - `hold_toggled_rapidly_matches_firmware`: Hold toggled every 5 to 40 blocks.
//! - `hold_with_knob_moves_matches_firmware`: every knob and the Time knob moved while held.
//! - `app_hold_setter_matches_firmware`: FUN_080D7BE0 by direct call for every `on`, engaged and
//!   prior state, at clocks near the wrap: app+0x58, the Hold LED and every grain-engine field.
//! - `ui_counter_phase_matches_a_cold_boot`: the UI-update counter's phase against the clock,
//!   in the firmware and in `MicrocosmEngine::new()`.
//! - `reverse_matches_firmware_across_mosaic`: CC 47 / `ControlState::reverse` flipped while
//!   grains play, during preset loads, with Program Changes A→B→C→D while on, and combined
//!   with Hold in both orders (the Reverse LED pre-empts the Hold LED's draws, and the other way
//!   round). Grains start in each direction under each preset (counted from firmware state).
//! - `hold_and_reverse_in_one_block_match_firmware`: CC 48 and CC 47 between the same two
//!   blocks, in both orders, on and off: the two LED animations tie, and the Reverse LED takes
//!   the Hold LED's draws.
//! - `reverse_setter_matches_firmware`: FUN_080DB372 by direct call, with the voices' requested
//!   and latched directions mixed: app+0x47D0, every voice's +0x370, the Reverse LED and every
//!   grain-engine field.
//! - `leds_power_on_match_a_cold_boot`: the Hold and Reverse LED state of a cold boot
//!   (`boot::boot`) against `MicrocosmEngine::new()`, through the boot and the engage.
//! - `engage_while_held_matches_firmware`: CC 102 = 127 while held runs the engage's Hold
//!   release (FUN_080DBEEC), against `MicrocosmEngine::engage`; then Hold off and on again.
//! - `copy_while_held_matches_firmware`: CC 45 (FUN_080D999A) while held against
//!   `Actions::HOLD_RELEASE`.
//! - `reverse_before_the_engage_matches_a_cold_boot`: CC 47 on a cold boot before its engage
//!   (no engage gate), then through the engage and the power-up load.
//!
//! Debugging aid: `HOLD_TRACE=<label>` prints, for the blocks whose label contains it, the
//! callers of every random draw the firmware makes (the draw counts in a generator mismatch say
//! which side drew more).
//!
//! Test-side MIDI rules (re/findings/engine.md §1, §7): a control change goes to the firmware
//! between two blocks and into `ControlState` for the next block. An unchanged CC 48 = 127 is
//! never sent while held: the firmware re-runs its setter, which re-arms the capture, while an
//! unchanged `ControlState` is no change. The same holds for CC 47: a repeat restarts the
//! Reverse LED.

use bfin_emu::audio::{self, FRAMES};
use bfin_emu::{midi, Machine};
use mc_diff::decode::{
    decode_engine, decode_engine_globals, decode_grain_engine_into, decode_hold_led, decode_mosaic,
    decode_program_layer, decode_reverse_led, grain_engine_field_bits, APP, CLOCK, ENGINE,
    ENGINE_LEN, ENGINE_RECORD_PTR, HOLD_LED, REVERSE_LED, RNG_STATE, RNG_STATE_LEN, UI_TICKS,
};
use mc_diff::{mosaic_a, noise_block, read_i32s};
use mc_dsp::chain::input::{f32_to_word, word_to_f32};
use mc_dsp::control::hold::HoldControl;
use mc_dsp::control::reverse::ReverseControl;
use mc_dsp::presets::layer::ProgramLayer;
use mc_dsp::voice::voice::RECORD_LEN;
use mc_dsp::voice::GrainEngine;
use mc_dsp::{
    Actions, BlockContext, ControlState, Engine, MicrocosmEngine, PresetId, Subdivision, BLOCK,
};

const CTX: BlockContext = BlockContext {
    tempo_bpm: 120.0,
    beat: 0.0,
    playing: false,
    jumped: false,
};
/// The Hold CC (FUN_080DE076 → FUN_080D7BE0; on at 64 and above).
const CC_HOLD: u8 = 48;
/// FUN_080D7BE0(app, on): the application's Hold setter.
const SET_HOLD_APP: u32 = 0x080D_7BE0;
/// The Reverse CC (FUN_080DE076 → FUN_080DB372(app, on, 0); on at 64 and above).
const CC_REVERSE: u8 = 47;
/// FUN_080DB372(app, on, quiet): the application's Reverse setter.
const SET_REVERSE_APP: u32 = 0x080D_B372;
/// Reverse (app+0x47D0) and a preset change in progress (app+0x335).
const REVERSE_FLAG: u32 = APP + 0x47D0;
const CHANGE_PENDING: u32 = APP + 0x335;
/// An LED animation's "handler enabled" byte (the newest running animation of the group).
const LED_ENABLED: u32 = 0x15;
const CALL_BUDGET: u64 = 5_000_000;
/// The engaged flag the setter gates on (app+0x66C) and the Hold flag it sets (app+0x58).
const ENGAGED: u32 = APP + 0x66C;
const HOLD_FLAG: u32 = APP + 0x58;
/// The sample clock wraps to 0 past this.
const CLOCK_WRAP: u32 = 86_400_000;
/// The engine's capture: full level for 12 000 samples, recording ends 0x60000 samples in.
const HOLD_SETTLE: u32 = 12_000;
const HOLD_RECORD: u32 = 0x6_0000;
/// Blocks per second.
const BLOCKS_PER_S: usize = 48_000 / BLOCK;

/// The two sides of a parity run, with the firmware's grain engine decoded every block.
struct Run {
    m: Machine,
    e: MicrocosmEngine,
    c: ControlState,
    /// The firmware's grain engine after the last block.
    fw: Box<GrainEngine>,
    seen: Seen,
    /// One-shot actions for the next Rust block (the firmware got their MIDI already).
    actions: Actions,
}

/// What the run reached, counted from the firmware's state after each block (survey §3).
#[derive(Debug, Default)]
struct Seen {
    /// Blocks with app+0x58 set.
    held: usize,
    /// Blocks past the settle (engine Hold on, clock ≥ hold_settle_until) with noise in.
    settled_noise: usize,
    /// Blocks with noise in and Hold off in which the onset trigger fired (the trigger time
    /// app+0x1F8 changed): the input does trigger when not held.
    unheld_triggers: usize,
    /// B–D applies (the per-tick callback newly registered) with Hold on (FUN_8C049134's
    /// `site_time` base is the clock).
    applies_held: usize,
    /// Preset loads (app+0x240 changed) with Hold on (no onset clear, no Hold release).
    loads_held: usize,
    /// MOSAIC step changes with Hold on (the onset clock is not refreshed).
    steps_held: usize,
    /// Grain starts with Hold on (`site_after` takes the clock + 2 periods).
    launches_held: usize,
    /// Grain starts with Hold on in a block that began with no voice playing (the tick's
    /// `forced` is set: Hold with no active voice).
    forced_held: usize,
    /// Launches from MOSAIC's sites 2 or 3 with Hold on: the only users of launcher 1, whose
    /// `last_time` a launch sets (FUN_8C0498B0's `(!r || hold)` let them run).
    multi_site_held: usize,
    /// Blocks with Hold on and MOSAIC's per-tick callback running (its target pass skips the
    /// speed-mode scaling).
    callback_held: usize,
    /// Clock wraps with Hold on.
    wraps_held: usize,
    /// Grains started (a voice's trigger time changed) per MOSAIC variant (A–D) and direction
    /// (the latched +0x374: forward, reverse).
    starts: [[usize; 2]; 4],
    /// Blocks in which a playing voice's direction differs from the one requested: a grain
    /// keeps its direction after a flip.
    kept: usize,
    /// Reverse flips with a voice playing, and with a preset change in progress (app+0x335).
    flips_playing: usize,
    flips_loading: usize,
    /// Blocks in which the Hold LED runs with its handler off because the Reverse LED is the
    /// newer animation (no Hold draws), and blocks in which both run and Hold's is the enabled
    /// one.
    hold_led_preempted: usize,
    reverse_led_superseded: usize,
}

impl Run {
    fn new(m: Machine) -> Self {
        let e = decode_engine(|a, n| m.read_bytes(a, n));
        let c = e.controls;
        let mut fw = Box::new(GrainEngine::new());
        read_engine(&m, &mut fw);
        Run {
            m,
            e,
            c,
            fw,
            seen: Seen::default(),
            actions: Actions::empty(),
        }
    }

    /// Hold on or off: CC 48 = 127 / 0 to the firmware and `ControlState::hold` in Rust.
    fn set_hold(&mut self, on: bool) {
        assert_ne!(
            self.c.hold, on,
            "an unchanged CC 48 re-arms the firmware's capture"
        );
        self.c.hold = on;
        midi::cc(&mut self.m, CC_HOLD, if on { 127 } else { 0 }).unwrap();
    }

    /// CC `cc` = `v` to the firmware and its knob in `ControlState` (`v / 127`).
    fn set_knob(&mut self, cc: u8, v: u8) {
        let x = f32::from(v) / 127.0;
        match cc {
            6 => self.c.activity = x,
            10 => {
                assert_eq!(v, 126, "only 8X is mirrored");
                self.c.subdivision = mc_dsp::Subdivision::Octuple;
            }
            _ => panic!("CC {cc} not mirrored"),
        }
        midi::cc(&mut self.m, cc, v).unwrap();
    }

    /// Reverse on or off: CC 47 = 127 / 0 to the firmware and `ControlState::reverse` in Rust.
    fn set_reverse(&mut self, on: bool) {
        assert_ne!(
            self.c.reverse, on,
            "an unchanged CC 47 restarts the firmware's Reverse LED"
        );
        self.c.reverse = on;
        midi::cc(&mut self.m, CC_REVERSE, if on { 127 } else { 0 }).unwrap();
        self.seen.flips_playing += usize::from(self.fw.active_voices > 0);
        self.seen.flips_loading += usize::from(self.m.read_u8(CHANGE_PENDING) != 0);
    }

    fn pc(&mut self, preset: u8) {
        midi::pc(&mut self.m, preset).unwrap();
        self.c.preset = PresetId(preset);
    }

    /// One block on both sides: output words, the random generator, every grain-engine field
    /// and the Hold flag bit-exact; then the branch counters.
    #[track_caller]
    fn block(&mut self, input: &[[i32; 2]; FRAMES], at: &str) {
        let before = Firmware::read(&self.m, &self.fw);
        let seed0 = self.e.grain.rng.seed;
        let fw_out = if std::env::var("HOLD_TRACE").is_ok_and(|v| at.contains(&v)) {
            trace_draws(&mut self.m, input, at)
        } else {
            audio::process_block(&mut self.m, input).unwrap()
        };
        let mut io: [[f32; 2]; BLOCK] =
            std::array::from_fn(|i| [word_to_f32(input[i][1] >> 8), word_to_f32(input[i][0] >> 8)]);
        let actions = std::mem::replace(&mut self.actions, Actions::empty());
        self.e.process_block(&mut io, &CTX, &self.c, actions);
        for (i, (r, f)) in io.iter().zip(&fw_out).enumerate() {
            let rw = [f32_to_word(r[1]), f32_to_word(r[0])];
            let fw = [f[0] >> 8, f[1] >> 8];
            assert!(
                rw == fw,
                "{at}: frame {i}: rust [{:#08x}, {:#08x}], firmware [{:#08x}, {:#08x}]",
                rw[0] & 0xFF_FFFF,
                rw[1] & 0xFF_FFFF,
                fw[0] & 0xFF_FFFF,
                fw[1] & 0xFF_FFFF
            );
        }
        read_engine(&self.m, &mut self.fw);
        let (a, b) = (
            grain_engine_field_bits(&self.e.grain),
            grain_engine_field_bits(&self.fw),
        );
        for ((name, x), (_, y)) in a.iter().zip(&b) {
            assert_eq!(
                x, y,
                "{at}: engine field {name}: rust {x:#x}, firmware {y:#x}"
            );
        }
        // The generator's draws in this block on each side (one LCG step per draw).
        let draws = |to: u32| {
            let mut x = seed0;
            (0..10_000).find(|_| {
                let hit = x == to;
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                hit
            })
        };
        assert!(
            self.e.grain.rng == self.fw.rng,
            "{at}: the random generator differs: {:?} draws in Rust, {:?} in the firmware",
            draws(self.e.grain.rng.seed),
            draws(self.fw.rng.seed)
        );
        let led = decode_hold_led(|a, n| self.m.read_bytes(a, n));
        assert_eq!(self.e.clock.hold.led, led, "{at}: the Hold LED");
        let led = decode_reverse_led(|a, n| self.m.read_bytes(a, n));
        assert_eq!(self.e.clock.reverse.led, led, "{at}: the Reverse LED");
        assert_eq!(
            self.e.clock.ui_ticks,
            self.m.read_u32(UI_TICKS),
            "{at}: the UI update counter"
        );
        let after = Firmware::read(&self.m, &self.fw);
        assert_eq!(
            self.e.status().hold,
            after.hold,
            "{at}: status().hold against app+0x58"
        );
        assert_eq!(
            (self.e.status().reverse, self.e.layer.control.reverse),
            (after.reverse, after.reverse),
            "{at}: status().reverse and PresetControl::reverse against app+0x47D0"
        );
        self.count(&before, &after, input);
    }

    fn count(&mut self, b: &Firmware, a: &Firmware, input: &[[i32; 2]; FRAMES]) {
        let s = &mut self.seen;
        let noise = input.iter().any(|f| f[1] != 0);
        let fw = &self.fw;
        if a.clock < b.clock && a.hold {
            s.wraps_held += 1;
        }
        if noise && !a.hold && !b.hold && a.trigger_time != b.trigger_time {
            s.unheld_triggers += 1;
        }
        if let Some(v) = a.loaded.checked_sub(20).filter(|&v| v < 4) {
            for (k, voice) in fw.voices.iter().enumerate() {
                if voice.trigger_time != b.trigger_times[k] && voice.trigger_time != 0 {
                    s.starts[v as usize][usize::from(voice.dir != 0)] += 1;
                }
            }
        }
        s.kept += usize::from(
            fw.voices
                .iter()
                .any(|v| v.active != 0 && v.dir != v.dir_req),
        );
        let (hold_led, reverse_led) = (&a.leds[0], &a.leds[1]);
        if hold_led.0 && reverse_led.0 {
            s.hold_led_preempted += usize::from(!hold_led.1 && reverse_led.1);
            s.reverse_led_superseded += usize::from(hold_led.1 && !reverse_led.1);
        }
        if !(a.hold && b.hold) {
            return;
        }
        s.held += 1;
        let settled = fw.hold == 1 && b.clock >= fw.hold_settle_until && b.engine_hold;
        if settled && noise {
            s.settled_noise += 1;
            assert_eq!(
                a.trigger_time, b.trigger_time,
                "an onset triggered after the hold settled"
            );
        }
        if a.loaded != b.loaded {
            s.loads_held += 1;
        }
        if a.callback != b.callback && matches!(a.callback, Some(PresetId(21..=23))) {
            s.applies_held += 1;
        }
        let running = a.callback.is_some() && !a.change_pending;
        s.callback_held += usize::from(running);
        if running && a.step != b.step {
            s.steps_held += 1;
        }
        let launches = a
            .trigger_times
            .iter()
            .zip(&b.trigger_times)
            .filter(|(x, y)| x != y)
            .count();
        if launches > 0 && running {
            s.launches_held += launches;
            if b.active == 0 {
                s.forced_held += 1;
            }
        }
        if running && a.launch1 != b.launch1 {
            s.multi_site_held += 1;
        }
    }

    /// The record buffer bit-exact (checked at phase ends: the capture is Hold's state).
    #[track_caller]
    fn check_record(&self, at: &str) {
        let rec = self.m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
        let n = RECORD_LEN as usize;
        let fw = read_i32s(&self.m.read_bytes(rec, 8 * n));
        for i in 0..n {
            let r = self.e.grain.record.read(i as i32);
            assert!(
                r == (fw[i], fw[n + i]),
                "{at}: record buffer sample {i}: rust {r:?}, firmware {:?}",
                (fw[i], fw[n + i])
            );
        }
    }
}

/// The firmware state the branch counters read, at a block boundary.
struct Firmware {
    clock: u32,
    hold: bool,
    reverse: bool,
    engine_hold: bool,
    trigger_time: u32,
    loaded: u32,
    callback: Option<PresetId>,
    change_pending: bool,
    step: i32,
    active: i32,
    trigger_times: Vec<u32>,
    /// Launcher 1's last launch clock (MOSAIC's sites 2 and 3).
    launch1: u32,
    /// The Hold and Reverse LEDs: (running, handler enabled).
    leds: [(bool, bool); 2],
}

impl Firmware {
    fn read(m: &Machine, fw: &GrainEngine) -> Self {
        let l: ProgramLayer = decode_program_layer(|a, n| m.read_bytes(a, n));
        let st = decode_mosaic(|a, n| m.read_bytes(a, n));
        Firmware {
            clock: m.read_u32(CLOCK),
            hold: flag(m.read_u8(HOLD_FLAG)),
            reverse: flag(m.read_u8(REVERSE_FLAG)),
            engine_hold: fw.hold != 0,
            trigger_time: l.control.trigger_time,
            loaded: l.loaded,
            callback: l.callback,
            change_pending: l.change_pending,
            step: st.step,
            active: fw.active_voices,
            trigger_times: fw.voices.iter().map(|v| v.trigger_time).collect(),
            launch1: fw.launchers[1].last_time,
            leds: [HOLD_LED, REVERSE_LED]
                .map(|o| (m.read_u8(o + 0xEC) == 0, m.read_u8(o + LED_ENABLED) != 0)),
        }
    }
}

fn flag(b: u8) -> bool {
    match b {
        0 => false,
        1 => true,
        v => panic!("{v} is not a flag"),
    }
}

/// The firmware's grain engine (its fields, not the record buffer or the delay lines) into `e`.
fn read_engine(m: &Machine, e: &mut GrainEngine) {
    decode_grain_engine_into(
        e,
        &m.read_bytes(ENGINE, ENGINE_LEN),
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(|a, n| m.read_bytes(a, n)),
    );
}

/// Noise in bursts of `on` blocks every `period` blocks, else silence.
fn burst(b: usize, period: usize, on: usize, seed: &mut u64) -> [[i32; 2]; FRAMES] {
    if b % period < on {
        noise_block(seed)
    } else {
        [[0; 2]; FRAMES]
    }
}

/// The `mosaic-a` run at 8X with Activity at full (each change in its own block).
fn mosaic_8x_full() -> Run {
    let mut r = Run::new(mosaic_a());
    assert!(
        !r.c.hold && !r.e.status().hold,
        "the fixture starts with Hold off"
    );
    r.set_knob(10, 126);
    r.block(&[[0; 2]; FRAMES], "Time to 8X");
    r.set_knob(6, 127);
    r.block(&[[0; 2]; FRAMES], "Activity to full");
    r
}

#[test]
fn hold_matches_firmware_across_mosaic() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x401D_0001;
    for b in 0..1200 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("before Hold, block {b}"));
    }
    // Engage while voices play; hold 10 s with noise bursts (refused after the settle).
    assert!(r.fw.active_voices > 0, "no voice playing at the engage");
    r.set_hold(true);
    let engaged_at = r.m.read_u32(CLOCK);
    for b in 0..10 * BLOCKS_PER_S {
        let input = burst(b, 600, 150, &mut seed);
        r.block(&input, &format!("held, block {b}"));
        assert!(r.e.status().hold, "held, block {b}: Hold dropped");
    }
    let clock = r.m.read_u32(CLOCK);
    assert!(
        clock.wrapping_sub(engaged_at) > HOLD_RECORD,
        "the hold did not pass the record stop"
    );
    r.check_record("after 10 s held");
    let frozen_level = r.fw.record_level;
    r.set_hold(false);
    for b in 0..1200 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("released, block {b}"));
        if b == 0 {
            assert_eq!(
                r.e.grain.record_level,
                i32::MAX,
                "the release snaps the record level back to full (it was {frozen_level:#x})"
            );
        }
    }
    r.check_record("after the release");
    // Engage again and change presets while held: the loads keep Hold on.
    r.set_hold(true);
    for b in 0..600 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("held again, block {b}"));
    }
    for preset in [21u8, 22, 23, 20] {
        r.pc(preset);
        for b in 0..1600 {
            let input = burst(b, 400, 100, &mut seed);
            r.block(&input, &format!("held, preset {preset}, block {b}"));
        }
        assert_eq!(
            r.e.layer.loaded,
            u32::from(preset),
            "preset {preset} not loaded"
        );
        assert!(r.e.status().hold, "preset {preset}: the load released Hold");
    }
    r.check_record("after the held preset changes");
    r.set_hold(false);
    for b in 0..600 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("released again, block {b}"));
    }
    let s = &r.seen;
    eprintln!("{s:?}");
    assert!(s.held > 10 * BLOCKS_PER_S, "{s:?}");
    assert!(
        s.settled_noise > 0 && s.unheld_triggers > 0,
        "triggers: {s:?}"
    );
    assert!(
        s.applies_held >= 3 && s.loads_held >= 4,
        "held loads: {s:?}"
    );
    assert!(
        s.steps_held > 0 && s.launches_held > 0 && s.forced_held > 0,
        "held steps / launches: {s:?}"
    );
    assert!(
        s.multi_site_held > 0 && s.callback_held > 0,
        "held sites: {s:?}"
    );
}

#[test]
fn hold_across_the_clock_wrap_matches_firmware() {
    // The fixture's clock moved to 1.5 s before the wrap, keeping its phase in the 1 ms tick
    // (the wrap is a multiple of 48); every module is decoded after the move.
    let mut m = mosaic_a();
    let old = m.read_u32(CLOCK);
    let moved = CLOCK_WRAP - 72_000 + old % 48;
    m.write_u32(CLOCK, moved);
    let mut r = Run::new(m);
    r.set_knob(6, 127);
    r.block(&[[0; 2]; FRAMES], "Activity to full");
    let mut seed = 0x401D_0002;
    for b in 0..600 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("before Hold, block {b}"));
    }
    // Engaged 1.3 s before the wrap: the record deadline (8.2 s on) wraps below the clock.
    r.set_hold(true);
    for b in 0..6 * BLOCKS_PER_S {
        let input = burst(b, 300, 100, &mut seed);
        r.block(&input, &format!("held, block {b}"));
    }
    r.check_record("held across the wrap");
    r.set_hold(false);
    for b in 0..600 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("released, block {b}"));
    }
    assert!(r.seen.wraps_held == 1, "{:?}", r.seen);
}

/// FUN_080D7BE0 for `on`, engaged and the prior state in {0, 1}, at clocks near the wrap (the
/// engine's deadlines wrap): app+0x58, the returned state and every grain-engine field. (The
/// engine's own setter FUN_080BB59A is `mosaic.rs`'s `hold_setter_matches_firmware`.)
#[test]
fn app_hold_setter_matches_firmware() {
    let mut m = mosaic_a();
    let mut rust = Box::new(GrainEngine::new());
    let mut fw = Box::new(GrainEngine::new());
    let clocks = [
        CLOCK_WRAP - 1,
        CLOCK_WRAP - 16,
        CLOCK_WRAP - HOLD_SETTLE,
        CLOCK_WRAP - HOLD_SETTLE - 16,
        CLOCK_WRAP - HOLD_RECORD,
        CLOCK_WRAP - HOLD_RECORD + 16,
        CLOCK_WRAP - HOLD_RECORD - 16,
        0,
        48,
        1_234_560,
    ];
    let mut n = 0;
    for &clock in &clocks {
        for prior in [false, true] {
            for engaged in [false, true] {
                for on in [false, true] {
                    // The prior state through the setter itself, engaged, a little earlier.
                    m.write_bytes(ENGAGED, &[1]);
                    m.write_u32(CLOCK, clock.wrapping_sub(4800) % CLOCK_WRAP);
                    m.call(SET_HOLD_APP, &[APP, u32::from(prior)], CALL_BUDGET)
                        .unwrap();
                    m.write_bytes(ENGAGED, &[u8::from(engaged)]);
                    m.write_u32(CLOCK, clock);
                    read_engine(&m, &mut rust);
                    let mut h = HoldControl {
                        on: flag(m.read_u8(HOLD_FLAG)),
                        led: decode_hold_led(|a, n| m.read_bytes(a, n)),
                    };
                    assert_eq!(h.on, prior);
                    m.call(SET_HOLD_APP, &[APP, u32::from(on)], CALL_BUDGET)
                        .unwrap();
                    let got = h.set(on, engaged, &mut rust, clock);
                    read_engine(&m, &mut fw);
                    let at = format!("clock {clock}, prior {prior}, engaged {engaged}, on {on}");
                    let fw_on = flag(m.read_u8(HOLD_FLAG));
                    assert_eq!((h.on, got), (fw_on, fw_on), "{at}: app+0x58");
                    let led = decode_hold_led(|a, n| m.read_bytes(a, n));
                    assert_eq!(h.led, led, "{at}: the Hold LED");
                    let (a, b) = (grain_engine_field_bits(&rust), grain_engine_field_bits(&fw));
                    for ((name, x), (_, y)) in a.iter().zip(&b) {
                        assert_eq!(
                            x, y,
                            "{at}: engine field {name}: rust {x:#x}, firmware {y:#x}"
                        );
                    }
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 80);
}

/// Debugging aid (`HOLD_TRACE=<label>`): one firmware block, printing the caller of every
/// random draw (FUN_080F3B94) in the audio callback and in the timer tick.
fn trace_draws(m: &mut Machine, input: &[[i32; 2]; FRAMES], at: &str) -> [[i32; 2]; FRAMES] {
    const DRAW: u32 = 0x080F_3B94;
    const RANGE: u32 = 0x080E_2D58;
    let block = audio::begin_block(m, input).unwrap();
    if block.at_callback() {
        let ret = m.reg(bfin_emu::Reg::RETS);
        loop {
            let pc = m.run_until_any(&[DRAW, ret], 50_000_000).unwrap();
            if pc == ret {
                break;
            }
            eprintln!("{at}: audio draw from {:#010x}", m.reg(bfin_emu::Reg::RETS));
            m.step().unwrap();
        }
    }
    audio::finish_block_observed(
        m,
        block,
        &[DRAW, RANGE, 0x080C_3C26, 0x080C_1A2A],
        &mut |m, pc| {
            if pc == 0x080C_3C26 || pc == 0x080C_1A2A {
                let o = m.reg(bfin_emu::Reg::R(0));
                if o == 0x8400_417C {
                    let w: Vec<u32> = (0..0x40).map(|i| m.read_u32(o + 4 * i)).collect();
                    eprintln!(
                        "{at}: {pc:#x} clock {} ctr {} f0 {} idx {} start {} : {:x?}",
                        m.read_u32(CLOCK),
                        m.read_u32(0x0801_2148),
                        m.read_u32(0x1190_37F0),
                        w[0xb],
                        w[6],
                        &w[..0x17]
                    );
                }
                return;
            }
            let mut chain = vec![m.reg(bfin_emu::Reg::RETS)];
            let mut fp = m.reg(bfin_emu::Reg::FP);
            for _ in 0..8 {
                if fp == 0 || m.try_read_u32(fp + 4).is_err() {
                    break;
                }
                chain.push(m.read_u32(fp + 4));
                fp = m.read_u32(fp);
            }
            eprintln!("{at}: tick {pc:#010x} from {chain:#010x?}");
        },
    )
    .unwrap()
    .unwrap_or([[0; 2]; FRAMES])
}

/// Hold toggled every 5 to 40 blocks (a host automating it): starts and stops of the LED's
/// blink land in the same UI update, before and after the settle.
#[test]
fn hold_toggled_rapidly_matches_firmware() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x401D_0003;
    let mut g = 0x5EED_u32;
    let mut next = 0;
    for b in 0..6000 {
        if b == next {
            let on = !r.c.hold;
            r.set_hold(on);
            g = g.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            next = b + 5 + (g >> 16) as usize % 36;
        }
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("toggling, block {b}"));
    }
    assert!(r.seen.held > 1000, "{:?}", r.seen);
}

/// Every knob and the Time knob moved while held (the knob handlers' LED displays must not
/// change the Hold LED's draws): bit-exact.
#[test]
fn hold_with_knob_moves_matches_firmware() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x401D_0004;
    r.set_hold(true);
    let times = [
        (8, Subdivision::Quarter),
        (56, Subdivision::Tap),
        (126, Subdivision::Octuple),
    ];
    for b in 0..6000 {
        if b % 250 == 125 {
            let k = b / 250;
            let v = (k * 37 % 128) as u8;
            let x = f32::from(v) / 127.0;
            let cc = [6u8, 7, 8, 9, 11, 12, 10][k % 7];
            let knob = match cc {
                6 => Some(&mut r.c.activity),
                7 => Some(&mut r.c.shape),
                8 => Some(&mut r.c.filter),
                9 => Some(&mut r.c.mix),
                11 => Some(&mut r.c.repeats),
                12 => Some(&mut r.c.space),
                _ => None,
            };
            match knob {
                // An unchanged value is no change for `ControlState`; the firmware's handler
                // would re-run the setter (engine_blocks.rs `set_knob`).
                Some(k) if *k != x => {
                    *k = x;
                    midi::cc(&mut r.m, cc, v).unwrap();
                }
                Some(_) => {}
                None => {
                    let (v, s) = times[k % 3];
                    if r.c.subdivision != s {
                        r.c.subdivision = s;
                        midi::cc(&mut r.m, 10, v).unwrap();
                    }
                }
            }
        }
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("knobs while held, block {b}"));
    }
    assert!(r.e.status().hold);
}

/// The UI-update counter 0x08012148 (the Hold LED's step grid) has the same phase in the
/// firmware since its boot and in `MicrocosmEngine::new()`: one count per 1 ms tick from the tick
/// at clock 0, so a plugin booted by the port blinks on the firmware's grid.
#[test]
fn ui_counter_phase_matches_a_cold_boot() {
    let ticks_mod = |clock: u32| (clock / 48 + 1) % 12;
    let m = mosaic_a();
    let clock = m.read_u32(CLOCK);
    assert_eq!(
        m.read_u32(UI_TICKS),
        ticks_mod(clock),
        "firmware at clock {clock}"
    );
    let mut e = MicrocosmEngine::new();
    for b in 0..3000 {
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &CTX, &ControlState::default(), Actions::empty());
        let clock = e.clock.clock.sample_clock;
        assert_eq!(
            e.clock.ui_ticks,
            ticks_mod(clock),
            "port, block {b}, clock {clock}"
        );
    }
}

/// `n` blocks with noise bursts.
fn play(r: &mut Run, n: usize, seed: &mut u64, at: &str) {
    for b in 0..n {
        let input = burst(b, 200, 100, seed);
        r.block(&input, &format!("{at}, block {b}"));
    }
}

/// Reverse (CC 47 / `ControlState::reverse`) from the `mosaic-a` snapshot at 8X with Activity
/// at full: flipped while grains play; on through Program Changes A→B→C→D, flipped twice
/// during two of the loads and both ways under each preset; and combined with Hold in both
/// orders, so that each LED animation is the newer one in turn (survey §2.5). Every block is
/// bit-exact (`Run::block`).
#[test]
fn reverse_matches_firmware_across_mosaic() {
    let mut r = mosaic_8x_full();
    assert!(
        !r.c.reverse && !r.e.status().reverse,
        "the fixture starts with Reverse off"
    );
    let mut seed = 0x4E7E_0001;
    play(&mut r, 900, &mut seed, "forward");
    // Flips while grains play: playing grains keep their direction, new ones take the new one.
    for k in 0..6 {
        assert!(r.fw.active_voices > 0, "flip {k}: no voice playing");
        r.set_reverse(!r.c.reverse);
        play(&mut r, 300 + 70 * k, &mut seed, &format!("flip {k}"));
    }
    assert!(r.seen.kept > 0, "no grain kept its direction: {:?}", r.seen);
    r.set_reverse(true);
    play(&mut r, 300, &mut seed, "reversed");
    // Program Changes with Reverse on; during the loads of B and D it flips off and on again.
    for preset in [21u8, 22, 23, 20] {
        r.pc(preset);
        if matches!(preset, 22 | 20) {
            let mut b = 0;
            while r.m.read_u8(CHANGE_PENDING) == 0 {
                play(
                    &mut r,
                    1,
                    &mut seed,
                    &format!("preset {preset} requested, {b}"),
                );
                b += 1;
                assert!(b < 3000, "preset {preset}: no change in progress");
            }
            r.set_reverse(false);
            play(
                &mut r,
                3,
                &mut seed,
                &format!("preset {preset} loading, off"),
            );
            assert!(
                r.m.read_u8(CHANGE_PENDING) != 0,
                "preset {preset}: the load ended"
            );
            r.set_reverse(true);
        }
        let mut b = 0;
        while r.e.layer.loaded != u32::from(preset) || r.e.layer.change_pending {
            play(
                &mut r,
                1,
                &mut seed,
                &format!("preset {preset} loading, {b}"),
            );
            b += 1;
            assert!(b < 6000, "preset {preset} not loaded");
        }
        assert!(
            r.e.status().reverse,
            "preset {preset}: the load turned Reverse off"
        );
        play(
            &mut r,
            900,
            &mut seed,
            &format!("preset {preset}, reversed"),
        );
        r.set_reverse(false);
        play(&mut r, 900, &mut seed, &format!("preset {preset}, forward"));
        r.set_reverse(true);
        play(
            &mut r,
            300,
            &mut seed,
            &format!("preset {preset}, reversed again"),
        );
    }
    r.set_reverse(false);
    play(&mut r, 300, &mut seed, "forward before Hold");
    // Hold, then Reverse while held (the Reverse LED is newer: no Hold draws while it runs,
    // 2 × 450 ms), then Reverse off while held (newer again), Hold off.
    r.set_hold(true);
    play(&mut r, 600, &mut seed, "held");
    r.set_reverse(true);
    play(&mut r, 1500, &mut seed, "held, reversed");
    r.set_reverse(false);
    play(&mut r, 3600, &mut seed, "held, forward");
    r.set_hold(false);
    play(&mut r, 600, &mut seed, "released");
    // Reverse, then Hold while the Reverse LED runs (Hold's is newer), then Reverse off while
    // held, Hold off.
    r.set_reverse(true);
    play(&mut r, 300, &mut seed, "reversed before Hold");
    r.set_hold(true);
    play(&mut r, 3600, &mut seed, "reversed, held");
    r.set_reverse(false);
    play(&mut r, 3600, &mut seed, "held after Reverse off");
    r.set_hold(false);
    play(&mut r, 600, &mut seed, "released at the end");
    let s = &r.seen;
    eprintln!("{s:?}");
    for (v, d) in s.starts.iter().enumerate() {
        assert!(
            d[0] > 0 && d[1] > 0,
            "variant {v}: grains started forward / reversed: {d:?}"
        );
    }
    assert!(s.flips_playing >= 6 && s.flips_loading >= 4, "flips: {s:?}");
    assert!(
        s.hold_led_preempted > 0 && s.reverse_led_superseded > 0,
        "LED priority: {s:?}"
    );
}

/// Hold and Reverse changed between the same two blocks (a host automating both at once), in
/// both CC orders: CC 48 then CC 47, and CC 47 then CC 48, on and later off. Both LED
/// animations then start at the same clock, and the port gives the tie to the Reverse LED
/// (survey §2.5: the strict compare in list order), so the Hold LED's steps make no draw while
/// the Reverse LED runs. Every block is bit-exact (`Run::block`), the random generator
/// included.
#[test]
fn hold_and_reverse_in_one_block_match_firmware() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x4E7E_0003;
    for b in 0..1200 {
        let input = burst(b, 200, 100, &mut seed);
        r.block(&input, &format!("before, block {b}"));
    }
    for hold_first in [true, false] {
        let order = if hold_first {
            "CC 48, CC 47"
        } else {
            "CC 47, CC 48"
        };
        assert!(r.fw.active_voices > 0, "{order}: no voice playing");
        for on in [true, false] {
            if hold_first {
                r.set_hold(on);
                r.set_reverse(on);
            } else {
                r.set_reverse(on);
                r.set_hold(on);
            }
            let preempted = r.seen.hold_led_preempted;
            let phase = if on { "on" } else { "off" };
            for b in 0..3600 {
                let input = burst(b, 600, 150, &mut seed);
                r.block(&input, &format!("{order} {phase}, block {b}"));
                if b == 0 && on {
                    let (h, v) = (&r.e.clock.hold.led, &r.e.clock.reverse.led);
                    assert_eq!(
                        h.requested_at, v.requested_at,
                        "{order}: both animations start at the same clock"
                    );
                }
            }
            if on {
                assert!(
                    r.seen.hold_led_preempted - preempted > 2000,
                    "{order}: the Reverse LED did not take the tie: {:?}",
                    r.seen
                );
            }
            assert_eq!(
                (r.e.status().hold, r.e.status().reverse),
                (on, on),
                "{order}"
            );
        }
    }
}

/// FUN_080DB372(app, on, 0) for `on` and the prior state in {0, 1}, with the voices' requested
/// and latched directions in two complementary patterns (0x5A5 and 0xA5A, so every voice's
/// +0x370 is driven both ways: 0 → 1 and 1 → 0) and the voices in the states 50 blocks of
/// noise leave, at 8 clocks: app+0x47D0, every voice's +0x370 (and every other grain-engine
/// field), and the Reverse LED. Some calls have both playing and idle voices (asserted).
#[test]
fn reverse_setter_matches_firmware() {
    let mut m = mosaic_a();
    let mut rust = Box::new(GrainEngine::new());
    let mut fw = Box::new(GrainEngine::new());
    let mut seed = 0x4E7E_0002;
    let clocks = [
        1_234_560,
        1_234_561,
        CLOCK_WRAP - 1,
        0,
        48,
        40_000_000,
        40_002_160,
        77_777_777,
    ];
    let voice = |k: u32| ENGINE + 0x1F0 + 0x748 * k;
    let mut n = 0;
    // Per voice: requested direction changes 0 → 1 and 1 → 0 the firmware made.
    let mut driven = [[0usize; 2]; 12];
    // Calls with some voices playing and some idle.
    let mut mixed = 0;
    for &clock in &clocks {
        for _ in 0..50 {
            audio::process_block(&mut m, &noise_block(&mut seed)).unwrap();
        }
        for pattern in [0x5A5u32, 0xA5A] {
            for prior in [false, true] {
                for on in [false, true] {
                    m.write_u32(CLOCK, clock.wrapping_sub(2000) % CLOCK_WRAP);
                    m.call(SET_REVERSE_APP, &[APP, u32::from(prior), 0], CALL_BUDGET)
                        .unwrap();
                    for k in 0..12 {
                        let bit = pattern >> k & 1;
                        m.write_u32(voice(k) + 0x370, bit);
                        m.write_u32(voice(k) + 0x374, bit ^ (k & 1));
                    }
                    m.write_u32(CLOCK, clock);
                    read_engine(&m, &mut rust);
                    let mut layer: ProgramLayer = decode_program_layer(|a, n| m.read_bytes(a, n));
                    let mut c = ReverseControl {
                        led: decode_reverse_led(|a, n| m.read_bytes(a, n)),
                    };
                    assert_eq!(flag(m.read_u8(REVERSE_FLAG)), prior);
                    assert_eq!(layer.control.reverse, prior);
                    let active = rust.voices.iter().filter(|v| v.active != 0).count();
                    mixed += usize::from(0 < active && active < 12);
                    m.call(SET_REVERSE_APP, &[APP, u32::from(on), 0], CALL_BUDGET)
                        .unwrap();
                    c.set(on, &mut rust, &mut layer, clock);
                    read_engine(&m, &mut fw);
                    let at = format!(
                        "clock {clock}, pattern {pattern:#x}, prior {prior}, on {on}, {active} active"
                    );
                    let fw_on = flag(m.read_u8(REVERSE_FLAG));
                    assert_eq!(layer.control.reverse, fw_on, "{at}: app+0x47D0");
                    for k in 0..12 {
                        let req = m.read_u32(voice(k) + 0x370);
                        let was = pattern >> k & 1;
                        if was != req {
                            driven[k as usize][req as usize] += 1;
                        }
                        assert_eq!(
                            rust.voices[k as usize].dir_req, req,
                            "{at}: voice {k} +0x370"
                        );
                    }
                    let led = decode_reverse_led(|a, n| m.read_bytes(a, n));
                    assert_eq!(c.led, led, "{at}: the Reverse LED");
                    let (a, b) = (grain_engine_field_bits(&rust), grain_engine_field_bits(&fw));
                    for ((name, x), (_, y)) in a.iter().zip(&b) {
                        assert_eq!(
                            x, y,
                            "{at}: engine field {name}: rust {x:#x}, firmware {y:#x}"
                        );
                    }
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 64);
    assert!(
        driven.iter().all(|d| d[0] > 0 && d[1] > 0),
        "every voice driven both ways: {driven:?}"
    );
    assert!(mixed > 0, "no call had playing and idle voices");
    eprintln!("calls with playing and idle voices: {mixed} of {n}");
}

/// The Hold and Reverse LEDs' power-on state (both off, no variant shown) is the firmware's:
/// a cold boot (`boot::boot`) against `MicrocosmEngine::new()` after the same blocks, then
/// through the engage (CC 102) and the power-up preset load.
#[test]
fn leds_power_on_match_a_cold_boot() {
    let mut m = bfin_emu::boot::boot(&mc_diff::elf()).unwrap();
    let boot_blocks = (m.read_u32(CLOCK) as usize) / BLOCK;
    let mut e = MicrocosmEngine::new();
    let c = ControlState::default();
    let rust_block = |e: &mut MicrocosmEngine| {
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &CTX, &c, Actions::empty());
    };
    for _ in 0..boot_blocks {
        rust_block(&mut e);
    }
    let check = |m: &Machine, e: &MicrocosmEngine, at: &str| {
        assert_eq!(
            e.clock.hold.led,
            decode_hold_led(|a, n| m.read_bytes(a, n)),
            "{at}: the Hold LED"
        );
        assert_eq!(
            e.clock.reverse.led,
            decode_reverse_led(|a, n| m.read_bytes(a, n)),
            "{at}: the Reverse LED"
        );
        assert_eq!(
            m.read_u8(REVERSE_FLAG),
            u8::from(e.status().reverse),
            "{at}: app+0x47D0"
        );
    };
    check(&m, &e, &format!("after the boot ({boot_blocks} blocks)"));
    midi::cc(&mut m, 102, 127).unwrap();
    // Through the power-up preset load (MOSAIC A) and 3000 blocks more.
    let mut b = 0;
    while b < 3000 || midi::preset_load_pending(&m).unwrap() {
        audio::process_block(&mut m, &[[0; 2]; FRAMES]).unwrap();
        rust_block(&mut e);
        check(&m, &e, &format!("engaged, block {b}"));
        b += 1;
        assert!(b < 20_000, "the power-up load did not end");
    }
    assert_eq!(midi::loaded_preset(&m).unwrap(), 20);
}

/// The engage's Hold release (FUN_080DBEEC: `if app+0x58 == 1: FUN_080D7BE0(app, 0)`, Task 3
/// M1). CC 102 = 127 runs the engage on every message, engaged or not (FUN_080DE076, case
/// 0x080DE53A); the Rust side calls `MicrocosmEngine::engage` in the same gap. (CC 102 off→on
/// cannot reach the release: the bypass FUN_080DC198 releases Hold and clears app+0x66C, so
/// the engage finds Hold off, and a CC 48 while bypassed is dropped.) Then Hold is turned off
/// and on again (the param's edge after an engine-side release) and engages.
#[test]
fn engage_while_held_matches_firmware() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x401D_E9A6;
    play(&mut r, 600, &mut seed, "before Hold");
    r.set_hold(true);
    play(&mut r, 600, &mut seed, "held");
    assert!(r.e.status().hold && r.fw.hold == 1, "Hold not engaged");
    midi::cc(&mut r.m, 102, 127).unwrap();
    r.e.engage();
    play(&mut r, 1200, &mut seed, "engaged again");
    assert!(
        !r.e.status().hold && r.fw.hold == 0,
        "the engage did not release Hold"
    );
    assert!(r.c.hold, "the release leaves the last applied hold on");
    r.check_record("after the engage");
    r.set_hold(false);
    play(&mut r, 100, &mut seed, "Hold param off");
    r.set_hold(true);
    play(&mut r, 1200, &mut seed, "held after the engage");
    assert!(r.e.status().hold, "Hold did not engage again");
    r.check_record("held after the engage");
}

/// The "copy preset" control's Hold release (CC 45: FUN_080D999A always calls
/// FUN_080D7BE0(app, 0)) against `Actions::HOLD_RELEASE`, on MOSAIC A (a factory preset: the
/// copy changes no gain). The copy also enters the save state (app+0x4708) and its UI
/// (FUN_080C73C2); this run shows whether that state reaches the sound or the random
/// generator (survey §8.3).
#[test]
fn copy_while_held_matches_firmware() {
    let mut r = mosaic_8x_full();
    let mut seed = 0x401D_C0B1;
    play(&mut r, 600, &mut seed, "before Hold");
    r.set_hold(true);
    play(&mut r, 600, &mut seed, "held");
    assert!(r.e.status().hold, "Hold not engaged");
    midi::cc(&mut r.m, 45, 127).unwrap();
    r.actions = Actions::HOLD_RELEASE;
    play(&mut r, 3000, &mut seed, "copied");
    assert!(!r.e.status().hold, "the copy did not release Hold");
    r.check_record("after the copy");
    r.set_hold(false);
    play(&mut r, 100, &mut seed, "Hold param off");
    r.set_hold(true);
    play(&mut r, 1200, &mut seed, "held after the copy");
    assert!(r.e.status().hold, "Hold did not engage again");
    r.check_record("held after the copy");
}

/// Carried Task 4 item: Reverse has no engage gate. A cold boot (its pot scan done, not yet
/// engaged: app+0x66C = 0) takes CC 47 = 127: app+0x47D0 sets at once, before the engage
/// (CC 102, in the same gap). `MicrocosmEngine::new()` takes `ControlState::reverse` in the
/// same block as its own boot engage; from then on app+0x47D0, the Reverse LED and every
/// voice's requested direction (+0x370) agree through the power-up load and 3000 blocks. (The
/// plugin boots on the default controls, Reverse off: a restored Reverse reaches the booted
/// engine as an edge on the first host block.)
#[test]
fn reverse_before_the_engage_matches_a_cold_boot() {
    let mut m = bfin_emu::boot::boot(&mc_diff::elf()).unwrap();
    let boot_blocks = (m.read_u32(CLOCK) as usize) / BLOCK;
    let mut e = MicrocosmEngine::new();
    let mut c = ControlState::default();
    let rust_block = |e: &mut MicrocosmEngine, c: &ControlState| {
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &CTX, c, Actions::empty());
    };
    for _ in 0..boot_blocks {
        rust_block(&mut e, &c);
    }
    assert_eq!(m.read_u8(ENGAGED), 0, "the firmware is engaged already");
    midi::cc(&mut m, CC_REVERSE, 127).unwrap();
    assert_eq!(
        m.read_u8(REVERSE_FLAG),
        1,
        "Reverse was gated before the engage"
    );
    assert_eq!(m.read_u8(ENGAGED), 0);
    midi::cc(&mut m, 102, 127).unwrap();
    c.reverse = true;
    let mut fw = Box::new(GrainEngine::new());
    let mut b = 0;
    while b < 3000 || midi::preset_load_pending(&m).unwrap() {
        audio::process_block(&mut m, &[[0; 2]; FRAMES]).unwrap();
        rust_block(&mut e, &c);
        let at = format!("reverse on, block {b}");
        assert_eq!(
            e.clock.reverse.led,
            decode_reverse_led(|a, n| m.read_bytes(a, n)),
            "{at}: the Reverse LED"
        );
        assert_eq!(
            (m.read_u8(REVERSE_FLAG), m.read_u8(ENGAGED)),
            (
                u8::from(e.status().reverse),
                u8::from(e.layer.control.onsets_enabled)
            ),
            "{at}: app+0x47D0 and app+0x66C"
        );
        read_engine(&m, &mut fw);
        let dirs = |g: &GrainEngine| g.voices.iter().map(|v| v.dir_req).collect::<Vec<_>>();
        assert_eq!(
            dirs(&e.grain),
            dirs(&fw),
            "{at}: the voices' requested directions"
        );
        b += 1;
        assert!(b < 20_000, "the power-up load did not end");
    }
    assert!(e.status().reverse);
    assert_eq!(midi::loaded_preset(&m).unwrap(), 20);
}

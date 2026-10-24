//! The control tick, step clock and voice governor (`mc_dsp::control::tick`) against the
//! firmware (re/findings/control-tick.md): the 1 ms timer FUN_080E0BF0 → tempo clock
//! FUN_080DA01E → normal-mode tick FUN_080DED5C (reverb sequence FUN_080D70DE, the wrap
//! handling, the reverb modulation rule, the governor with the depth step and the looper-speed
//! glide, the step clock FUN_080E06B4, the cutoff glide), the subdivision setter FUN_080DA472,
//! the tempo sync FUN_080E087C and the tempo-length setter FUN_080BF0A8.
//!
//! The sequence tests run the firmware block by block. Each block stops at the audio
//! callback's return, before the timer tick: the modules the tick touches (engine, gains,
//! reverb, global pitch modulation and filter, knob targets) are decoded from that state, the
//! Rust tick runs on them, and the result is compared with the firmware after the tick. The
//! clock and tick state (`ControlClock`) is decoded once from the start state and then carried
//! in Rust through the whole run, as is the engine's voice budget; both are compared after
//! every block. Control changes go through MIDI in the firmware and through the matching
//! `ControlClock` entry in Rust, between the same two blocks.

use std::fmt::Debug;

use bfin_emu::audio::{self, BLOCK_BUDGET};
use bfin_emu::{midi, Machine};
use mc_diff::decode::{
    decode_control_clock, decode_engine_globals, decode_gains, decode_grain_engine_into,
    decode_pitch_mod, decode_resonant_filter, decode_reverb, grain_engine_field_bits, APP, CLOCK,
    ENGINE, ENGINE_LEN, GAINS_LEN, PITCH_MOD_DELAY_LEN, PITCH_MOD_LEN, RESONANT_FILTER_LEN,
    REVERB_LINES_LEN, RNG_STATE, RNG_STATE_LEN,
};
use mc_diff::{mosaic_a, noise_block, CALLBACK_RETURN};
use mc_dsp::chain::gains::Gains;
use mc_dsp::chain::lowpass::ResonantFilter;
use mc_dsp::chain::pitch_mod::PitchMod;
use mc_dsp::chain::reverb::Reverb;
use mc_dsp::control::knobs::{reverb_mode_for, subdivision_zone, KnobTargets};
use mc_dsp::control::tick::{
    divider, multiplier, period_for_bpm, ControlClock, TickModules, CLOCK_WRAP, PHASE_CYCLE,
};
use mc_dsp::voice::GrainEngine;
use mc_dsp::{Subdivision, BLOCK};

const AUDIO_OBJ: u32 = 0x0800_4780;
/// The global pitch modulation and resonant filter in the audio object.
const PITCH_MOD_GLOBAL: usize = 0x238;
const FILTER_GLOBAL: usize = 0x1190;
/// The long all-passes' feedback words (the reverb decoder's third input).
const ALLPASS_BACK: u32 = 0x1190_32B4;
/// Knob targets the tick reads: Filter cutoff, Mod depth, Looper speed.
const CUTOFF_TARGET: u32 = APP + 0x4760;
const DEPTH_TARGET: u32 = APP + 0x476C;
const LOOPER_SPEED_TARGET: u32 = APP + 0x4798;
/// The step index and the voice budget (the firmware's view the brief names).
const STEP: u32 = APP + 0x314;
const BUDGET: u32 = 0x0800_65E0;
const TICKS: u32 = APP + 0x2EC;
/// The preset's per-tick callback pointer.
const PRESET_CALLBACK: u32 = APP + 0xB8C;
/// The bypass handler takes the trails path (reverb state 5) when this is 1.
const TRAILS: u32 = 0x0800_588C;
/// FUN_080D7734 (tempo setter), FUN_080E087C (tempo sync), FUN_080BF0A8 (tempo length).
const SET_TEMPO: u32 = 0x080D_7734;
const SYNC_ENGINE: u32 = 0x080E_087C;
const SET_TEMPO_LENGTH: u32 = 0x080B_F0A8;
const CALL_BUDGET: u64 = 5_000_000;
const CC_TIME: u8 = 10;
const CC_DEPTH: u8 = 19;
const CC_LOOPER_SPEED: u8 = 17;
const CC_REVERB_MODE: u8 = 20;
const CC_BYPASS: u8 = 102;
/// CC 10 values for each subdivision (knobs test `subdivision_cc_values_select_each_subdivision`).
const TIME_CC: [u8; 6] = [8, 32, 56, 88, 105, 126];
const SUBDIVISIONS: [Subdivision; 6] = [
    Subdivision::Quarter,
    Subdivision::Half,
    Subdivision::Tap,
    Subdivision::Double,
    Subdivision::Quad,
    Subdivision::Octuple,
];
const SEED: u64 = 0x7A5C_0D13;

fn read_f32(m: &Machine, a: u32) -> f32 {
    f32::from_bits(m.read_u32(a))
}

/// Panics naming `what`, the block and the first differing stretch of the two values' Debug
/// output when they differ.
#[track_caller]
fn assert_same<T: Debug + PartialEq>(what: &str, block: usize, rust: &T, fw: &T) {
    if rust == fw {
        return;
    }
    let a = format!("{rust:?}");
    let b = format!("{fw:?}");
    let at = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let from = at.saturating_sub(100);
    let cut = |s: &str| {
        s.get(from..(at + 100).min(s.len()))
            .unwrap_or("")
            .to_owned()
    };
    panic!(
        "block {block}: {what} differs\n  rust:     ...{}...\n  firmware: ...{}...",
        cut(&a),
        cut(&b)
    );
}

/// The modules the tick touches, decoded from a machine (the engine is decoded into a long-lived
/// one: its record buffer is not read).
struct Modules {
    gains: Gains,
    reverb: Reverb,
    pitch_mod: PitchMod,
    filter: ResonantFilter,
    knobs: KnobTargets,
}

impl Modules {
    fn decode(m: &Machine, engine: &mut GrainEngine, zero_lines: &[u8]) -> Self {
        let obj = m.read_bytes(AUDIO_OBJ, GAINS_LEN);
        let read = |a: u32, n: usize| m.read_bytes(a, n);
        decode_grain_engine_into(
            engine,
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(read),
        );
        let pm = PITCH_MOD_GLOBAL;
        let f = FILTER_GLOBAL;
        Modules {
            gains: decode_gains(&obj),
            reverb: decode_reverb(&obj, zero_lines, &m.read_bytes(ALLPASS_BACK, 8)),
            pitch_mod: decode_pitch_mod(&obj[pm..pm + PITCH_MOD_LEN], &[0; PITCH_MOD_DELAY_LEN]),
            filter: decode_resonant_filter(&obj[f..f + RESONANT_FILTER_LEN]),
            knobs: KnobTargets {
                filter_cutoff: read_f32(m, CUTOFF_TARGET),
                mod_depth: read_f32(m, DEPTH_TARGET),
                looper_speed: read_f32(m, LOOPER_SPEED_TARGET),
                ..KnobTargets::default()
            },
        }
    }

    fn lend<'a>(&'a mut self, engine: &'a mut GrainEngine) -> TickModules<'a> {
        TickModules {
            engine,
            gains: &mut self.gains,
            reverb: &mut self.reverb,
            pitch_mod: &mut self.pitch_mod,
            filter: &mut self.filter,
            knobs: &mut self.knobs,
        }
    }

    /// Every module (and the knob targets the tick writes) equal to `fw`'s.
    #[track_caller]
    fn check_eq(&self, fw: &Modules, block: usize) {
        assert_same("gains", block, &self.gains, &fw.gains);
        assert_same("reverb fades", block, &self.reverb.fades, &fw.reverb.fades);
        let flags = |r: &Reverb| (r.fading_out, r.fade_in_pending, r.faded_in, r.mode_set);
        assert_same(
            "reverb flags",
            block,
            &flags(&self.reverb),
            &flags(&fw.reverb),
        );
        assert_same(
            "reverb filters",
            block,
            &self.reverb.filters,
            &fw.reverb.filters,
        );
        let gains = |r: &Reverb| {
            let d: Vec<i32> = r.diffusers.iter().map(|d| d.gain).collect();
            let a: Vec<i32> = r.allpasses.iter().map(|a| a.gain).collect();
            (d, a)
        };
        assert_same(
            "reverb gains",
            block,
            &gains(&self.reverb),
            &gains(&fw.reverb),
        );
        let pm = |p: &PitchMod| {
            (
                p.depth.to_bits(),
                p.depth_fr,
                p.depth_target,
                p.rate,
                p.rate_hz.to_bits(),
                p.rate_alt,
                p.lfo_level.to_bits(),
                p.depth_x128.to_bits(),
                p.depth_x64.to_bits(),
            )
        };
        assert_same(
            "reverb pitch mod",
            block,
            &pm(&self.reverb.pitch_mod),
            &pm(&fw.reverb.pitch_mod),
        );
        assert!(self.reverb == fw.reverb, "block {block}: reverb differs");
        assert_same(
            "global pitch mod",
            block,
            &pm(&self.pitch_mod),
            &pm(&fw.pitch_mod),
        );
        assert!(
            self.pitch_mod == fw.pitch_mod,
            "block {block}: pitch mod differs"
        );
        assert_same("filter", block, &self.filter, &fw.filter);
        assert_same(
            "mod depth target",
            block,
            &self.knobs.mod_depth.to_bits(),
            &fw.knobs.mod_depth.to_bits(),
        );
    }
}

/// The engine fields the tick writes: the voice budget, the wrap's requests and the launchers
/// it resets. (The preset's per-tick callback, which the firmware's tick also runs, changes
/// voices and launchers: see [`Run::launchers`].)
#[track_caller]
fn assert_tick_engine_eq(rust: &GrainEngine, fw: &GrainEngine, launchers: bool, block: usize) {
    let tick_fields = |e: &GrainEngine| (e.voice_budget, e.clear_onsets, e.clear_trigger_times);
    assert_same(
        "engine budget and requests",
        block,
        &tick_fields(rust),
        &tick_fields(fw),
    );
    if launchers {
        assert_same("engine launchers", block, &rust.launchers, &fw.launchers);
    }
}

#[track_caller]
fn assert_engine_eq(rust: &GrainEngine, fw: &GrainEngine, block: usize) {
    let a = grain_engine_field_bits(rust);
    let b = grain_engine_field_bits(fw);
    for ((name, x), (_, y)) in a.iter().zip(&b) {
        assert_eq!(
            x, y,
            "{block}: engine field {name}: rust {x:#x}, firmware {y:#x}"
        );
    }
}

/// A control change between two blocks.
#[derive(Clone, Copy, Debug)]
enum Event {
    /// Time knob (subdivision mode): CC 10.
    Time(u8),
    /// A CC the tick only reads through the knob targets (Mod depth, Looper speed).
    Target(u8, u8),
    /// Reverb mode: CC 20.
    ReverbMode(u8),
    /// Bypass (CC 102 = 0) or engage (127).
    Bypass(bool),
}

/// One run: the firmware machine, the Rust clock carried across blocks, and what both did.
struct Run {
    m: Machine,
    clock: ControlClock,
    /// The Rust engine (decoded before each tick; its budget is carried) and a scratch engine
    /// the firmware's state after the tick is decoded into.
    engine: Box<GrainEngine>,
    fw_engine: Box<GrainEngine>,
    /// Modules lent to `begin_block` when no event can make it touch them.
    idle: Modules,
    zero_lines: Vec<u8>,
    sub: Subdivision,
    seed: u64,
    block: usize,
    /// Per block, (tick ran, step, budget): Rust's from `TickEvents` (step: the clock's), the
    /// firmware's from its memory.
    rust_seq: Vec<(bool, i32, i32)>,
    fw_seq: Vec<(bool, i32, i32)>,
    /// Whether the launchers are compared after each tick: only with the preset's per-tick
    /// callback switched off (it launches grains), see [`Run::without_preset_callback`].
    launchers: bool,
    /// Coverage: loads seen, reverb states seen, step changes.
    loads: Vec<i32>,
    states: Vec<i32>,
    step_changes: usize,
}

impl Run {
    fn new(m: Machine) -> Self {
        let clock = decode_control_clock(|a, n| m.read_bytes(a, n));
        let sub = SUBDIVISIONS[usize::from(clock.clock.subdivision.unwrap())];
        let mut engine = Box::new(GrainEngine::new());
        let zero_lines = vec![0; REVERB_LINES_LEN];
        // The budget is carried from here: this decode is the start state.
        let idle = Modules::decode(&m, &mut engine, &zero_lines);
        Run {
            m,
            clock,
            engine,
            fw_engine: Box::new(GrainEngine::new()),
            idle,
            zero_lines,
            sub,
            seed: SEED,
            block: 0,
            launchers: false,
            rust_seq: Vec::new(),
            fw_seq: Vec::new(),
            loads: Vec::new(),
            states: Vec::new(),
            step_changes: 0,
        }
    }

    /// Switches the firmware's preset per-tick callback (app+0xB8C, called by FUN_080D6C96) off,
    /// so the tick's own engine writes (the wrap's launcher reset) can be compared.
    fn without_preset_callback(mut self) -> Self {
        self.m.write_u32(PRESET_CALLBACK, 0);
        self.launchers = true;
        self
    }

    /// The modules from the firmware now, the engine into the Rust one, whose carried budget
    /// must match the firmware's.
    fn decode(&mut self) -> Modules {
        let carried = self.engine.voice_budget;
        let mods = Modules::decode(&self.m, &mut self.engine, &self.zero_lines);
        assert_eq!(
            self.engine.voice_budget, carried,
            "block {}: the firmware's budget before the tick",
            self.block
        );
        mods
    }

    /// The modules from the firmware now, the engine into the scratch one.
    fn decode_fw(&mut self) -> Modules {
        Modules::decode(&self.m, &mut self.fw_engine, &self.zero_lines)
    }

    fn fw_clock(&self) -> ControlClock {
        decode_control_clock(|a, n| self.m.read_bytes(a, n))
    }

    /// One block, with `event` (if any) between it and the previous one.
    fn step(&mut self, event: Option<Event>) {
        let b = self.block;
        let after_event = if let Some(ev) = event {
            let mut mods = self.decode();
            // Whether the firmware's handler does only what the Rust side mirrors (otherwise
            // the modules are compared from the next tick on).
            let mut mirrored = true;
            match ev {
                Event::Time(v) => {
                    midi::cc(&mut self.m, CC_TIME, v).unwrap();
                    self.sub = SUBDIVISIONS[usize::from(subdivision_zone(v, 0))];
                }
                Event::Target(cc, v) => {
                    midi::cc(&mut self.m, cc, v).unwrap();
                    // What the knob layer hands the tick.
                    mods.knobs.mod_depth = read_f32(&self.m, DEPTH_TARGET);
                    mods.knobs.looper_speed = read_f32(&self.m, LOOPER_SPEED_TARGET);
                }
                Event::ReverbMode(v) => {
                    midi::cc(&mut self.m, CC_REVERB_MODE, v).unwrap();
                    let mode = reverb_mode_for(f32::from(v) / 127.0);
                    self.clock.request_reverb_mode(mode, &mut mods.reverb);
                }
                Event::Bypass(engage) => {
                    let trails = self.m.read_u32(TRAILS) == 1;
                    midi::cc(&mut self.m, CC_BYPASS, if engage { 127 } else { 0 }).unwrap();
                    let state = match (engage, trails) {
                        (true, _) => 6,
                        (false, true) => 5,
                        (false, false) => 3,
                    };
                    self.clock.set_reverb_state(state, &mut mods.reverb);
                    if !engage {
                        // The bypass FUN_080DC198 always releases Hold (FUN_080D7BE0(app, 0)).
                        let clock = self.clock.clock.sample_clock;
                        self.clock.hold.release(&mut self.engine, clock);
                    }
                    mirrored = false;
                }
            }
            let c = {
                let mut t = mods.lend(&mut self.engine);
                self.clock.begin_block(self.sub, &mut t, &mut ())
            };
            Some((c, mods, mirrored))
        } else {
            None
        };
        let rust_clock = match &after_event {
            Some((c, ..)) => *c,
            None => {
                let mut t = self.idle.lend(&mut self.engine);
                self.clock.begin_block(self.sub, &mut t, &mut ())
            }
        };
        let mut input = noise_block(&mut self.seed);
        if b % 400 >= 200 {
            input = [[0; 2]; BLOCK];
        }
        let fw_ticks = self.m.read_u32(TICKS);
        // To the audio callback's entry: the event and the clock advance are done.
        let blk = audio::begin_block(&mut self.m, &input).unwrap();
        assert_eq!(
            rust_clock,
            self.m.read_u32(CLOCK),
            "block {b}: sample clock"
        );
        if let Some((_, mods, mirrored)) = after_event {
            // A changed step is reported by the next `block`.
            let mut c = self.clock.clone();
            c.set_reported_step(c.clock.step);
            assert_same("clock after the event", b, &c, &self.fw_clock());
            let fw_budget = self.m.read_u32(ENGINE + 0x190) as i32;
            assert_eq!(
                self.engine.voice_budget, fw_budget,
                "block {b}: budget after the event"
            );
            if mirrored {
                let fw = self.decode_fw();
                mods.check_eq(&fw, b);
            }
        }
        if blk.at_callback() {
            self.m.run_until(CALLBACK_RETURN, BLOCK_BUDGET).unwrap();
        }
        let ev = if self.clock.clock.tick_due() {
            let mut mods = self.decode();
            let ev = {
                let mut t = mods.lend(&mut self.engine);
                self.clock.block(&mut t, &mut ())
            };
            audio::finish_block(&mut self.m, blk).unwrap();
            let fw = self.decode_fw();
            mods.check_eq(&fw, b);
            assert_tick_engine_eq(&self.engine, &self.fw_engine, self.launchers, b);
            ev
        } else {
            let ev = {
                let mut t = self.idle.lend(&mut self.engine);
                self.clock.block(&mut t, &mut ())
            };
            audio::finish_block(&mut self.m, blk).unwrap();
            ev
        };
        assert_same("control clock", b, &self.clock, &self.fw_clock());
        let fw_tick = self.m.read_u32(TICKS) != fw_ticks;
        assert_eq!(ev.tick, fw_tick, "block {b}: tick ran");
        self.rust_seq
            .push((ev.tick, self.clock.clock.step, ev.budget));
        self.fw_seq.push((
            fw_tick,
            self.m.read_u32(STEP) as i32,
            self.m.read_u32(BUDGET) as i32,
        ));
        assert_eq!(
            self.rust_seq.last(),
            self.fw_seq.last(),
            "block {b}: sequence"
        );
        if ev.step.is_some() {
            self.step_changes += 1;
        }
        let load = self.clock.governor.load;
        if !self.loads.contains(&load) {
            self.loads.push(load);
        }
        if !self.states.contains(&self.clock.reverb.state) {
            self.states.push(self.clock.reverb.state);
        }
        self.block += 1;
    }

    fn run(&mut self, blocks: usize, events: &[(usize, Event)]) {
        while self.block < blocks {
            let ev = events
                .iter()
                .find(|(at, _)| *at == self.block)
                .map(|&(_, e)| e);
            self.step(ev);
        }
    }
}

#[test]
fn tick_sequence_matches_firmware() {
    let mut r = Run::new(mosaic_a());
    r.run(3000, &[]);
    assert_eq!(r.rust_seq, r.fw_seq);
    let ticks = r.rust_seq.iter().filter(|s| s.0).count();
    assert_eq!(ticks, 1000, "a tick every third block");
    assert!(r.step_changes >= 1, "the step clock moved");
    let budgets: Vec<i32> = r.rust_seq.iter().map(|s| s.2).collect();
    assert!(budgets.iter().all(|&b| b == 11), "MOSAIC A's steady budget");
}

/// Subdivision changes, a Mod depth change (load +1 until applied), a looper speed change
/// (load +4 while gliding), a reverb mode change through the whole sequence (states 2 → 1) and a
/// bypass and engage (states 3 or 5, then 6).
#[test]
fn tick_matches_firmware_through_control_changes() {
    let mut r = Run::new(mosaic_a());
    let events = [
        (100, Event::Time(TIME_CC[2])),
        (400, Event::Target(CC_DEPTH, 100)),
        (700, Event::Target(CC_LOOPER_SPEED, 127)),
        (1000, Event::ReverbMode(0)),
        (2600, Event::Time(TIME_CC[5])),
        (2900, Event::Bypass(false)),
        (3300, Event::Bypass(true)),
        (3700, Event::Time(TIME_CC[1])),
    ];
    r.run(4200, &events);
    assert_eq!(r.rust_seq, r.fw_seq);
    for load in [2, 3, 6] {
        assert!(
            r.loads.contains(&load),
            "load {load} reached ({:?})",
            r.loads
        );
    }
    for state in [1, 2, 6] {
        assert!(
            r.states.contains(&state),
            "reverb state {state} ({:?})",
            r.states
        );
    }
    assert!(
        r.states.contains(&3) || r.states.contains(&5),
        "bypass state ({:?})",
        r.states
    );
    assert!(r.step_changes >= 10, "{} step changes", r.step_changes);
    assert!(r.clock.depth.applied > 0.7, "the Mod depth was applied");
}

/// A fast tempo (300 BPM: period 9600 set with the firmware's own setter) at 8X: the step
/// period 1200 is under 1800 samples, which adds 2 to the load (budget 9).
#[test]
fn tick_matches_firmware_at_a_fast_tempo() {
    let mut m = mosaic_a();
    m.call(SET_TEMPO, &[APP, 2, 9600], CALL_BUDGET).unwrap();
    let mut r = Run::new(m);
    assert_eq!(r.clock.clock.period, period_for_bpm(300.0));
    r.run(
        900,
        &[
            (30, Event::Time(TIME_CC[5])),
            (600, Event::Time(TIME_CC[3])),
        ],
    );
    assert_eq!(r.rust_seq, r.fw_seq);
    assert!(r.loads.contains(&4), "fast-step load ({:?})", r.loads);
    assert!(r.rust_seq.iter().any(|s| s.2 == 9), "budget 9");
    // 8X at 300 BPM: a step every 1200 samples (75 blocks) from block 30 to 600.
    assert!(r.step_changes >= 8, "{} step changes", r.step_changes);
}

/// Across the sample-clock wrap (30 minutes), with a reverb mode change waiting across it: the
/// wrap's engine requests and launcher reset, the phase glitch, the sequence's one-second start
/// condition and its wrapped elapsed times.
#[test]
fn tick_matches_firmware_across_the_clock_wrap() {
    let mut m = mosaic_a();
    // The wrap 720 blocks in: after the fade out, while the sequence waits to fade in. The
    // sequence then also waits for the restarted clock to pass one second (3000 blocks).
    m.write_u32(CLOCK, CLOCK_WRAP - 16 * 720);
    let mut r = Run::new(m).without_preset_callback();
    r.run(5600, &[(0, Event::ReverbMode(127))]);
    assert_eq!(r.rust_seq, r.fw_seq);
    assert!(
        r.clock.clock.sample_clock < CLOCK_WRAP / 2,
        "the clock wrapped"
    );
    assert_eq!(
        r.states,
        [2, 1],
        "the mode change completed across the wrap"
    );
    assert_eq!(r.clock.reverb.requested, 3);
}

/// FUN_080BF0A8 over lengths around the halving limit, the extremes the clock produces, and
/// odd values, with half the voices tempo-synced (`tempo_free = 0`, varied divisions) so the
/// resync runs: every engine field equal.
#[test]
fn set_tempo_length_matches_firmware() {
    let mut m = mosaic_a();
    let voice = |k: u32| ENGINE + 0x1F0 + 0x748 * k;
    for k in 0..6 {
        m.write_u32(voice(k) + 0x280, 0);
        m.write_u32(voice(k) + 0x190, k);
    }
    let read = |m: &Machine, e: &mut GrainEngine| {
        decode_grain_engine_into(
            e,
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(|a, n| m.read_bytes(a, n)),
        );
    };
    let mut rust = GrainEngine::new();
    let mut fw = GrainEngine::new();
    // Nothing <= 0: a synced voice's length setter (FUN_080B8616) doubles a short length until
    // it reaches 1200, which never ends for 0, -0 or a negative length (the clock never passes
    // one).
    let mut lengths = vec![
        1.0,
        37.5,
        1200.0,
        1500.0,
        9600.0,
        24_000.0,
        96_000.0,
        196_608.0,
        393_215.0,
        393_216.0,
        393_217.0,
        576_000.0,
        786_432.0,
        1_152_000.0,
        2.5e6,
        1e9,
        3.0e38,
        f32::NAN,
    ];
    lengths.extend((0..=127u8).map(|v| f32::from(v) / 127.0 * 600_000.0));
    for (i, &x) in lengths.iter().enumerate() {
        read(&m, &mut rust);
        rust.set_tempo_length(x);
        m.call(SET_TEMPO_LENGTH, &[ENGINE, x.to_bits()], CALL_BUDGET)
            .unwrap();
        read(&m, &mut fw);
        assert_engine_eq(&rust, &fw, i);
    }
}

/// FUN_080E087C at every subdivision and at 20, 120 and 300 BPM (the firmware's tempo fields
/// written as FUN_080D7734 would): every engine field equal.
#[test]
fn sync_engine_matches_firmware() {
    let mut m = mosaic_a();
    let mut rust = GrainEngine::new();
    let mut fw = GrainEngine::new();
    let read = |m: &Machine, e: &mut GrainEngine| {
        decode_grain_engine_into(
            e,
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(|a, n| m.read_bytes(a, n)),
        );
    };
    let mut n = 0;
    for bpm in [20.0, 120.0, 300.0] {
        m.call(SET_TEMPO, &[APP, 2, period_for_bpm(bpm)], CALL_BUDGET)
            .unwrap();
        for s in 0..6u8 {
            m.write_u32(APP + 0x304, multiplier(s).to_bits());
            let clock = decode_control_clock(|a, n| m.read_bytes(a, n));
            read(&m, &mut rust);
            clock.sync_engine(&mut rust);
            m.call(SYNC_ENGINE, &[], CALL_BUDGET).unwrap();
            read(&m, &mut fw);
            assert_engine_eq(&rust, &fw, n);
            n += 1;
        }
    }
}

/// The engine-facing lengths the clock gives an engine (the tempo sync's length and interval,
/// the step period) stay within [1200, 0x180000] at 20 and 300 BPM and through a 60 → 240 BPM
/// jump, at every subdivision, and the step index stays below the step count.
#[test]
fn tempo_extremes_stay_in_firmware_ranges() {
    const STEPS: u32 = 8;
    let mut engine = GrainEngine::new();
    let mut gains = Gains::new();
    let mut reverb = Reverb::new();
    let mut pitch_mod = PitchMod::new();
    let mut filter = ResonantFilter::default();
    let mut knobs = KnobTargets {
        looper_speed: 1.0,
        ..KnobTargets::default()
    };
    let check = |c: &ControlClock, e: &mut GrainEngine, what: &str| {
        c.sync_engine(e);
        let lengths = [
            e.random_len_max,
            e.tempo_lengths[5],
            e.interval_arg as f32,
            c.clock.scaled_period,
        ];
        for x in lengths {
            assert!(
                (1200.0..=0x18_0000 as f32).contains(&x),
                "{what}: length {x} out of range"
            );
        }
        assert!(
            e.tempo_lengths[7] <= 0x18_0000 as f32,
            "{what}: longest tempo length"
        );
        assert!(
            (c.clock.step as u32) < STEPS,
            "{what}: step {}",
            c.clock.step
        );
    };
    let mut checked = 0;
    let runs: [(&[f64], &str); 3] = [
        (&[20.0], "20 BPM"),
        (&[300.0], "300 BPM"),
        (&[60.0, 240.0], "60 -> 240 BPM"),
    ];
    for (bpms, label) in runs {
        for sub in SUBDIVISIONS {
            let mut c = ControlClock::new();
            c.set_steps(STEPS);
            for (i, &bpm) in bpms.iter().enumerate() {
                c.set_tempo_bpm(bpm);
                for _ in 0..(if i == 0 { 7000 } else { 9000 }) {
                    let mut t = TickModules {
                        engine: &mut engine,
                        gains: &mut gains,
                        reverb: &mut reverb,
                        pitch_mod: &mut pitch_mod,
                        filter: &mut filter,
                        knobs: &mut knobs,
                    };
                    c.begin_block(sub, &mut t, &mut ());
                    c.block(&mut t, &mut ());
                    // The scaled period follows the tempo at the first tick after a change.
                    if c.clock.ticks > 1 {
                        check(&c, &mut *t.engine, &format!("{label} {sub:?}"));
                        checked += 1;
                    }
                }
            }
            assert_eq!(
                c.clock.period,
                period_for_bpm(*bpms.last().unwrap()),
                "{label}"
            );
        }
    }
    assert!(checked > 170_000, "{checked} blocks checked");
}

/// At 120 BPM, TAP, aligned at beat 0 at blocks on and off the 1 ms grid: one step change per
/// beat (beats 1..=20), each within one block of the beat's block, counting 1, 2, ... modulo 8.
#[test]
fn beat_alignment_puts_steps_on_grid() {
    const STEPS: u32 = 8;
    let blocks_per_beat = period_for_bpm(120.0) as usize / BLOCK;
    let mut engine = GrainEngine::new();
    let mut gains = Gains::new();
    let mut reverb = Reverb::new();
    let mut pitch_mod = PitchMod::new();
    let mut filter = ResonantFilter::default();
    let mut knobs = KnobTargets {
        looper_speed: 1.0,
        ..KnobTargets::default()
    };
    for offset in [0usize, 1, 2, 1001] {
        let mut c = ControlClock::new();
        c.set_steps(STEPS);
        c.set_tempo_bpm(120.0);
        let mut changes = Vec::new();
        let mut aligned_at = None;
        for b in 0..offset + 20 * blocks_per_beat + 2 {
            if b == offset {
                c.align_to_beat(0.0);
                aligned_at = Some(b);
            }
            let mut t = TickModules {
                engine: &mut engine,
                gains: &mut gains,
                reverb: &mut reverb,
                pitch_mod: &mut pitch_mod,
                filter: &mut filter,
                knobs: &mut knobs,
            };
            c.begin_block(Subdivision::Tap, &mut t, &mut ());
            let ev = c.block(&mut t, &mut ());
            if let (Some(a), Some(step)) = (aligned_at, ev.step) {
                changes.push((b - a, step));
            }
        }
        // Beat k starts block k × blocks_per_beat after the alignment.
        assert_eq!(changes.len(), 20, "offset {offset}: {changes:?}");
        for (k, &(b, step)) in changes.iter().enumerate() {
            let beat = (k + 1) * blocks_per_beat;
            assert!(
                b.abs_diff(beat) <= 1,
                "offset {offset}: step change at block {b}, beat at {beat}"
            );
            assert_eq!(step, (k as u32 + 1) % STEPS, "offset {offset}: step");
        }
        assert_eq!(divider(2) * 16, PHASE_CYCLE);
    }
}

/// Runs `beats` host beats at `bpm` from host beat `beat0`, calling `follow_host` every block
/// as the engine does (playing), with the sample clock starting at `start_clock`. Every step
/// change must come at the first 1 ms tick at or after its host step boundary, within the
/// rounding of the anchor to whole samples: less than one sample early, less than one tick
/// (48 samples) plus one sample late. The step must be the one the host position gives, and no
/// boundary may be missed.
fn host_lock_run(bpm: f64, sub: Subdivision, beats: f64, beat0: f64, start_clock: u32) -> usize {
    const STEPS: u32 = 8;
    let samples_per_beat = 2_880_000.0 / bpm;
    let s_idx = SUBDIVISIONS.iter().position(|&x| x == sub).unwrap() as u8;
    let mult = f64::from(multiplier(s_idx));
    let div = divider(s_idx);
    let mut engine = GrainEngine::new();
    let mut gains = Gains::new();
    let mut reverb = Reverb::new();
    let mut pitch_mod = PitchMod::new();
    let mut filter = ResonantFilter::default();
    let mut knobs = KnobTargets {
        looper_speed: 1.0,
        ..KnobTargets::default()
    };
    let mut c = ControlClock::new();
    c.set_steps(STEPS);
    c.clock.sample_clock = start_clock;
    c.clock.clock_at_tick = start_clock;
    let beat_at = |t: f64| beat0 + t / samples_per_beat;
    let blocks = (beats * samples_per_beat / BLOCK as f64) as usize;
    let mut changes: usize = 0;
    let mut wrapped = false;
    for n in 0..blocks {
        let start = (n * BLOCK) as f64;
        c.follow_host(bpm, beat_at(start), true);
        let mut t = TickModules {
            engine: &mut engine,
            gains: &mut gains,
            reverb: &mut reverb,
            pitch_mod: &mut pitch_mod,
            filter: &mut filter,
            knobs: &mut knobs,
        };
        let before = c.clock.sample_clock;
        c.begin_block(sub, &mut t, &mut ());
        wrapped |= c.clock.sample_clock < before;
        let ev = c.block(&mut t, &mut ());
        // The block's end, where its tick ran.
        let end = start + BLOCK as f64;
        if let Some(step) = ev.step {
            if n < 4 {
                continue; // the first alignment may report the current step
            }
            changes += 1;
            let boundary = ((beat_at(end + 1.0)) / mult).floor() * mult;
            let late = end - (boundary - beat0) * samples_per_beat;
            assert!(
                (-1.0..49.0).contains(&late),
                "{bpm} BPM {sub:?}: step {step} at block {n}, {late:.2} samples after the boundary at beat {boundary}"
            );
            let pulses = ((boundary * 24.0).round() as i64).rem_euclid(i64::from(PHASE_CYCLE));
            let want = (pulses / i64::from(div)) as u32 % STEPS;
            assert_eq!(step, want, "{bpm} BPM {sub:?}: step at beat {boundary}");
        }
    }
    let expected = ((beat_at(blocks as f64 * BLOCK as f64) / mult).floor()
        - (beat_at(4.0 * BLOCK as f64) / mult).floor()) as usize;
    assert!(
        changes.abs_diff(expected) <= 1,
        "{bpm} BPM {sub:?}: {changes} step changes for {expected} boundaries"
    );
    assert_eq!(wrapped, start_clock > CLOCK_WRAP / 2, "wrap");
    changes
}

/// The host lock holds over 500+ beats at tempos whose beat period is not a whole number of
/// samples (140 BPM: 20571.43; 97.3; 173), at TAP and 8X, from a fractional start beat.
#[test]
fn host_lock_holds_at_non_integer_tempos() {
    for bpm in [140.0, 97.3, 173.0] {
        for sub in [Subdivision::Tap, Subdivision::Octuple] {
            let n = host_lock_run(bpm, sub, 520.0, 0.37, 0);
            assert!(n >= 500, "{bpm} {sub:?}: {n}");
        }
    }
}

/// The host lock holds across the 30-minute sample-clock wrap.
#[test]
fn host_lock_holds_across_the_clock_wrap() {
    // The tick at the wrap sees a jumped phase unless the wrap keeps it; the start beats vary
    // where that jump lands, so some land on a step boundary.
    let start = CLOCK_WRAP - 48 * 2_000;
    for k in 0..24 {
        let beat0 = 3.5 + f64::from(k) * 0.173;
        for sub in [Subdivision::Tap, Subdivision::Octuple] {
            host_lock_run(140.0, sub, 60.0, beat0, start);
        }
    }
}

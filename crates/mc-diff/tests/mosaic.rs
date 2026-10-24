//! MOSAIC A–D (`mc_dsp::presets`) against the firmware (re/findings/preset-mosaic.md): the
//! preset change FUN_080D7058 → FUN_080DD626 / FUN_080DCE78 → the apply callbacks 0x8C048D94
//! and 0x8C049134 (through FUN_080E0734), and every 1 ms tick's FUN_080D6C96 with the per-tick
//! callback FUN_8C0498B0.
//!
//! Each run starts from the `mosaic-a` fixture with Activity (CC 6) and Repeats (CC 11) at one
//! of 0, 64 and 127, decodes the firmware's state once (grain engine with its record buffer and
//! delay lines, control clock, program layer) and from then on carries it in Rust: every block
//! the Rust `ControlClock` and `GrainEngine` run on the firmware's engine input (captured at
//! the engine call FUN_080BA72C) and the Rust `ProgramLayer` runs at its places in the tick.
//! The modules the tick only reads or that the audio chain drives (gains, reverb, global pitch
//! modulation and filter, knob values, the onset level) are decoded from the firmware before
//! each tick, as in the tick test. A Program Change goes to both sides between the same two
//! blocks. The state is compared
//! - after the request (engine, gains, layer),
//! - at the apply's return (FUN_080E0734 after the call: the state after the preset load),
//! - at the per-tick callback's return in FUN_080D6C96 (engine, control state, MOSAIC state),
//! - and after every block (engine, control clock, layer, gains).
//!
//! Every engine comparison includes the random generator, and the MOSAIC state is compared as
//! bit patterns (`mosaic_state_field_bits`), so a NaN payload cannot hide in a Debug string.
//! `mosaic_window_sweep_matches_firmware` drives the callback directly over the protocol's
//! sweep of Activity and Repeats.
//!
//! MOSAIC A is reached through MOSAIC D (from the fixture, which already has A loaded, a load
//! of A would only reload it); B–D are loaded directly. After the last apply the run continues
//! for 3000 blocks; input is noise in bursts ([`BURSTS`]).
//!
//! Debugging aids: `MOSAIC_CC=<v>` runs only the CC value `v`; `MOSAIC_DEEP=<block>` also
//! compares the record buffer and the delay lines from that block on (slow).

use std::fmt::Debug;

use bfin_emu::audio::{self, BLOCK_BUDGET};
use bfin_emu::{midi, Machine, Reg};
use mc_diff::decode::{
    decode_control_clock, decode_engine_globals, decode_gains, decode_grain_engine,
    decode_grain_engine_into, decode_pitch_mod, decode_program_layer, decode_resonant_filter,
    decode_reverb, grain_engine_field_bits, mosaic_state_field_bits, APP, CLOCK, DELAY_LINES,
    DESCRIPTORS, ENGINE, ENGINE_LEN, ENGINE_RECORD_PTR, GAINS_LEN, GOVERNOR_MAX_INDEX, ONSET_LEVEL,
    PITCH_MOD_DELAY_LEN, PITCH_MOD_LEN, RESONANT_FILTER_LEN, REVERB_LINES_LEN, RNG_STATE,
    RNG_STATE_LEN,
};
use mc_diff::{mosaic_a, noise_block, read_i32s, CALLBACK_RETURN};
use mc_dsp::chain::gains::Gains;
use mc_dsp::chain::lowpass::ResonantFilter;
use mc_dsp::chain::pitch_mod::PitchMod;
use mc_dsp::chain::reverb::Reverb;
use mc_dsp::control::knobs::KnobTargets;
use mc_dsp::control::tick::{ControlClock, LayerClock, PresetLayer, TickModules};
use mc_dsp::presets::layer::ProgramLayer;
use mc_dsp::presets::{program_for, PresetId, PresetProgram, ProgramCtx, DESCRIPTOR_STEPS};
use mc_dsp::voice::voice::RECORD_LEN;
use mc_dsp::voice::{GrainEngine, Rng};
use mc_dsp::{Subdivision, BLOCK};

const AUDIO_OBJ: u32 = 0x0800_4780;
const PITCH_MOD_GLOBAL: usize = 0x238;
const FILTER_GLOBAL: usize = 0x1190;
const ALLPASS_BACK: u32 = 0x1190_32B4;
const CUTOFF_TARGET: u32 = APP + 0x4760;
const DEPTH_TARGET: u32 = APP + 0x476C;
const LOOPER_SPEED_TARGET: u32 = APP + 0x4798;
/// Shape code (app+0x60) and the Activity / Repeats knob objects (value at +8).
const SHAPE: u32 = APP + 0x60;
const KNOB_ACTIVITY: u32 = 0x0800_40FC;
const KNOB_REPEATS: u32 = 0x0800_4104;
/// The selector's list layout flag (FUN_080DF6FC remaps indices below 24 when it is set).
const SELECTOR_LIST: u32 = APP + 0xD0;
/// The engine process FUN_080BA72C; the apply's return in FUN_080E0734; the per-tick
/// callback's return in FUN_080D6C96.
const ENGINE_PROCESS: u32 = 0x080B_A72C;
const APPLY_RETURN: u32 = 0x080E_0790;
const CALLBACK_DONE: u32 = 0x080D_6EF4;
/// The engine fade steps FUN_080D7058 / FUN_080DD626 read (the port's constants).
const ENGINE_FADES: u32 = 0x0800_40E0;
const CC_ACTIVITY: u8 = 6;
const CC_REPEATS: u8 = 11;
const CC_MIX: u8 = 9;
const CC_TIME: u8 = 10;
/// CC 10 values for 1/4, TAP and 8X (the tick test's table).
const TIME_CC: [u8; 3] = [8, 56, 126];
const CC_VALUES: [u8; 3] = [0, 64, 127];
/// Noise bursts (and silences) of this many blocks, per run: short bursts give onsets and
/// triggers; the long one (after a gap of [`GAP_LEN`] blocks at block [`GAP`] that re-arms the trigger)
/// keeps the level up past the trigger hold-off, for the step code's own onsets.
const LONG_BURST: usize = 2500;
const GAP: usize = 100;
const GAP_LEN: usize = 150;
const BURSTS: [usize; 3] = [50, 300, LONG_BURST];
const BLOCKS_AFTER_LOAD: usize = 3000;
/// Blocks a preset load may take (12 000 samples plus the fades: about 760 blocks).
const LOAD_CAP: usize = 2000;
const SEED: u64 = 0x0D05_A1C5;

fn read_f32(m: &Machine, a: u32) -> f32 {
    f32::from_bits(m.read_u32(a))
}

/// Panics naming `what`, `at` and the first differing stretch of the two values' Debug output.
#[track_caller]
fn assert_same<T: Debug>(what: &str, at: &str, rust: &T, fw: &T) {
    let a = format!("{rust:?}");
    let b = format!("{fw:?}");
    if a == b {
        return;
    }
    let p = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let from = p.saturating_sub(120);
    let cut = |s: &str| s.get(from..(p + 120).min(s.len())).unwrap_or("").to_owned();
    panic!(
        "{at}: {what} differs\n  rust:     ...{}...\n  firmware: ...{}...",
        cut(&a),
        cut(&b)
    );
}

/// Whether engine field `name` is the engine's output block (engine+0x80 / +0xC0), which the
/// main process scales and overwrites in place after the engine call (the engine-out gain
/// obj+0x170, then the global pitch modulation's output): the chain's, not the engine's,
/// after the audio callback. It is compared at the engine call's return instead.
fn chain_owned(name: &str) -> bool {
    name.starts_with("out_l[") || name.starts_with("out_r[")
}

/// Panics naming the first fields (up to 12) that differ, the output block excepted
/// ([`chain_owned`]).
#[track_caller]
fn assert_fields_eq(what: &str, at: &str, rust: &[(String, u64)], fw: &[(String, u64)]) {
    let diffs: Vec<String> = rust
        .iter()
        .zip(fw)
        .filter(|((name, x), (_, y))| x != y && !chain_owned(name))
        .take(12)
        .map(|((name, x), (_, y))| format!("{name}: rust {x:#x}, firmware {y:#x}"))
        .collect();
    assert!(
        diffs.is_empty(),
        "{at}: {what} fields differ:\n  {}",
        diffs.join("\n  ")
    );
}

/// The modules the tick reads that the audio chain drives, decoded from the firmware.
struct Modules {
    gains: Gains,
    reverb: Reverb,
    pitch_mod: PitchMod,
    filter: ResonantFilter,
    knobs: KnobTargets,
}

impl Modules {
    fn decode(m: &Machine, zero_lines: &[u8]) -> Self {
        let obj = m.read_bytes(AUDIO_OBJ, GAINS_LEN);
        let (pm, f) = (PITCH_MOD_GLOBAL, FILTER_GLOBAL);
        let knob = |k: u32| read_f32(m, m.read_u32(k) + 8);
        Modules {
            gains: decode_gains(&obj),
            reverb: decode_reverb(&obj, zero_lines, &m.read_bytes(ALLPASS_BACK, 8)),
            pitch_mod: decode_pitch_mod(&obj[pm..pm + PITCH_MOD_LEN], &[0; PITCH_MOD_DELAY_LEN]),
            filter: decode_resonant_filter(&obj[f..f + RESONANT_FILTER_LEN]),
            knobs: KnobTargets {
                activity: knob(KNOB_ACTIVITY),
                repeats: knob(KNOB_REPEATS),
                shape: m.read_u32(SHAPE) as u8,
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
}

/// The state compared at the apply's and the callback's return.
#[derive(Debug)]
struct Snap {
    pc: u32,
    engine: Vec<(String, u64)>,
    rng: Rng,
    control: String,
    /// The MOSAIC variant and state ([`mosaic_state_field_bits`]).
    variant: u8,
    mosaic: Vec<(String, u64)>,
    max_index: i32,
}

fn rust_snap(pc: u32, e: &GrainEngine, layer: &mut ProgramLayer, max_index: i32) -> Snap {
    let mosaic = layer.mosaic_mut();
    Snap {
        pc,
        engine: grain_engine_field_bits(e),
        rng: e.rng.clone(),
        variant: mosaic.variant,
        mosaic: mosaic_state_field_bits(&mosaic.state),
        control: format!("{:?}", layer.control),
        max_index,
    }
}

fn fw_snap(pc: u32, m: &Machine, scratch: &mut GrainEngine) -> Snap {
    decode_grain_engine_into(
        scratch,
        &m.read_bytes(ENGINE, ENGINE_LEN),
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(|a, n| m.read_bytes(a, n)),
    );
    let mut layer = decode_program_layer(|a, n| m.read_bytes(a, n));
    let mosaic = layer.mosaic_mut();
    Snap {
        pc,
        engine: grain_engine_field_bits(scratch),
        rng: scratch.rng.clone(),
        variant: mosaic.variant,
        mosaic: mosaic_state_field_bits(&mosaic.state),
        control: format!("{:?}", layer.control),
        max_index: m.read_u32(GOVERNOR_MAX_INDEX) as i32,
    }
}

#[track_caller]
fn assert_snap_eq(at: &str, rust: &Snap, fw: &Snap) {
    assert_eq!(rust.pc, fw.pc, "{at}: snapshot point");
    let at = &format!("{at} at {:#x}", fw.pc);
    assert_fields_eq("engine", at, &rust.engine, &fw.engine);
    assert!(rust.rng == fw.rng, "{at}: the random generator differs");
    assert_same("control state", at, &rust.control, &fw.control);
    assert_eq!(rust.variant, fw.variant, "{at}: MOSAIC variant");
    assert_fields_eq("MOSAIC state", at, &rust.mosaic, &fw.mosaic);
    assert_eq!(rust.max_index, fw.max_index, "{at}: max voice index");
}

/// The program layer, taking a snapshot at the apply's and the callback's return.
struct Observed<'a> {
    layer: &'a mut ProgramLayer,
    snaps: Vec<Snap>,
}

impl PresetLayer for Observed<'_> {
    fn pending_load(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        self.layer.pending_load(c, m);
    }

    fn control_tick(&mut self, c: &mut LayerClock<'_>, m: &mut TickModules<'_>) {
        let l = &mut *self.layer;
        let applies = !l.change_pending && l.enabled && l.apply_pending;
        l.apply_pending_preset(c, m);
        if applies {
            let s = rust_snap(APPLY_RETURN, m.engine, l, c.governor.max_index);
            self.snaps.push(s);
        }
        if !l.change_pending {
            l.run_callback(c, m);
            let s = rust_snap(CALLBACK_DONE, m.engine, l, c.governor.max_index);
            self.snaps.push(s);
            l.finish_tick();
        }
    }
}

#[track_caller]
fn assert_layer_eq(at: &str, rust: &mut ProgramLayer, fw: &mut ProgramLayer) {
    let scalars = |l: &ProgramLayer| {
        (
            l.loaded,
            l.selected,
            l.apply_pending,
            l.callback,
            l.change_pending,
            l.pending,
            l.requested,
            l.request_time,
            l.reload,
            l.enabled,
            l.normal_mode_ready,
        )
    };
    assert_same("layer", at, &scalars(rust), &scalars(fw));
    assert_same("control state", at, &rust.control, &fw.control);
    let (r, f) = (rust.mosaic_mut(), fw.mosaic_mut());
    assert_eq!(r.variant, f.variant, "{at}: MOSAIC variant");
    assert_fields_eq(
        "MOSAIC",
        at,
        &mosaic_state_field_bits(&r.state),
        &mosaic_state_field_bits(&f.state),
    );
}

/// Coverage of one run.
#[derive(Debug, Default)]
struct Seen {
    applies: usize,
    callbacks: usize,
    /// Launches by launcher state (engine+0x5C40, +0x5CB0).
    launches: [usize; 2],
    triggers: usize,
    steps: usize,
    /// Callbacks with Hold on.
    held: usize,
    /// Target passes that gave a voice a "near onset" cutoff (0.8 or 0.97).
    near: usize,
    /// Detector attack times the callback set.
    attacks: Vec<u32>,
    /// Onsets the step code recorded itself (FUN_080D6308, not the tick's trigger).
    timed_onsets: usize,
}

impl Seen {
    fn add(&mut self, s: &Seen) {
        self.applies += s.applies;
        self.callbacks += s.callbacks;
        self.launches[0] += s.launches[0];
        self.launches[1] += s.launches[1];
        self.triggers += s.triggers;
        self.steps += s.steps;
        self.held += s.held;
        self.near += s.near;
        self.timed_onsets += s.timed_onsets;
        for &a in &s.attacks {
            if !self.attacks.contains(&a) {
                self.attacks.push(a);
            }
        }
    }
}

struct Run {
    m: Machine,
    clock: ControlClock,
    engine: Box<GrainEngine>,
    scratch: Box<GrainEngine>,
    layer: ProgramLayer,
    idle: Modules,
    zero_lines: Vec<u8>,
    sub: Subdivision,
    seed: u64,
    block: usize,
    seen: Seen,
    name: String,
    burst: usize,
    /// The bursts restart at each apply.
    burst_from: usize,
}

const SUBDIVISIONS: [Subdivision; 6] = [
    Subdivision::Quarter,
    Subdivision::Half,
    Subdivision::Tap,
    Subdivision::Double,
    Subdivision::Quad,
    Subdivision::Octuple,
];

impl Run {
    fn new(m: Machine, name: String, burst: usize) -> Self {
        let read = |a: u32, n: usize| m.read_bytes(a, n);
        let clock = decode_control_clock(read);
        let sub = SUBDIVISIONS[usize::from(clock.clock.subdivision.unwrap())];
        let rec = m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
        let engine = Box::new(decode_grain_engine(
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(read),
            &m.read_bytes(rec, 2 * RECORD_LEN as usize * 4),
            &m.read_bytes(DELAY_LINES[0], 4 * mc_dsp::voice::delay::LINE_LEN),
            &m.read_bytes(DELAY_LINES[1], 4 * mc_dsp::voice::delay::LINE_LEN),
        ));
        let layer = decode_program_layer(read);
        let zero_lines = vec![0; REVERB_LINES_LEN];
        let idle = Modules::decode(&m, &zero_lines);
        Run {
            m,
            clock,
            engine,
            scratch: Box::new(GrainEngine::new()),
            layer,
            idle,
            zero_lines,
            sub,
            seed: SEED,
            block: 0,
            seen: Seen::default(),
            name,
            burst,
            burst_from: 0,
        }
    }

    fn at(&self) -> String {
        format!("{} block {}", self.name, self.block)
    }

    fn fw_layer(&self) -> ProgramLayer {
        decode_program_layer(|a, n| self.m.read_bytes(a, n))
    }

    #[track_caller]
    fn check_engine(&mut self, what: &str) {
        if let Some(from) = std::env::var("MOSAIC_DEEP")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
        {
            if self.block >= from {
                self.check_buffers(what);
            }
        }
        let fw = fw_snap(0, &self.m, &mut self.scratch);
        let at = format!("{} ({what})", self.at());
        assert_fields_eq(
            "engine",
            &at,
            &grain_engine_field_bits(&self.engine),
            &fw.engine,
        );
        assert!(
            self.engine.rng == fw.rng,
            "{at}: the random generator differs"
        );
    }

    /// The record buffer and the delay lines against the firmware's (slow: debugging only).
    #[track_caller]
    fn check_buffers(&self, what: &str) {
        let at = format!("{} ({what})", self.at());
        for (k, &a) in DELAY_LINES.iter().enumerate() {
            let fw = read_i32s(&self.m.read_bytes(a, 4 * mc_dsp::voice::delay::LINE_LEN));
            let line = if k == 0 {
                &self.engine.delay.line_l
            } else {
                &self.engine.delay.line_r
            };
            if let Some(i) = (0..fw.len()).find(|&i| fw[i] != line[i]) {
                panic!(
                    "{at}: delay line {k}[{i}]: rust {:#x}, firmware {:#x}",
                    line[i], fw[i]
                );
            }
        }
        let rec = self.m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
        let n = RECORD_LEN as usize;
        let fw = read_i32s(&self.m.read_bytes(rec, 8 * n));
        for i in 0..n as i32 {
            let (l, r) = self.engine.record.read(i);
            let (fl, fr) = (fw[i as usize], fw[n + i as usize]);
            assert!(
                (l, r) == (fl, fr),
                "{at}: record[{i}]: rust {l:#x}/{r:#x}, firmware {fl:#x}/{fr:#x}"
            );
        }
    }

    /// A Program Change to `preset` between this block and the last.
    fn program_change(&mut self, preset: u8) {
        let mut gains = decode_gains(&self.m.read_bytes(AUDIO_OBJ, GAINS_LEN));
        midi::pc(&mut self.m, preset).unwrap();
        self.layer.request(
            preset,
            true,
            &self.clock.clock,
            &mut self.engine,
            &mut gains,
        );
        // The selection's UI variant (MicrocosmEngine::select_preset does the same).
        self.clock.hold.led.show_preset(self.layer.requested);
        let at = format!("{} (request {preset})", self.at());
        let fw_gains = decode_gains(&self.m.read_bytes(AUDIO_OBJ, GAINS_LEN));
        assert_same("gains", &at, &gains, &fw_gains);
        self.check_engine("request");
        let mut fw = self.fw_layer();
        assert_layer_eq(&at, &mut self.layer, &mut fw);
    }

    /// One block.
    fn step(&mut self) {
        let b = self.block;
        let clock = {
            let mut t = self.idle.lend(&mut self.engine);
            self.clock.begin_block(self.sub, &mut t, &mut self.layer)
        };
        let t = b - self.burst_from;
        let noisy = if self.burst == LONG_BURST {
            // A gap re-arms the trigger; then the level stays up past the hold-off.
            !(GAP..GAP + GAP_LEN).contains(&t) && t < LONG_BURST
        } else {
            (t / self.burst).is_multiple_of(2)
        };
        let input = if noisy {
            noise_block(&mut self.seed)
        } else {
            [[0; 2]; BLOCK]
        };
        let blk = audio::begin_block(&mut self.m, &input).unwrap();
        assert!(blk.at_callback(), "{}: no audio callback", self.at());
        assert_eq!(clock, self.m.read_u32(CLOCK), "{}: sample clock", self.at());
        let stop = self
            .m
            .run_until_any(&[ENGINE_PROCESS, CALLBACK_RETURN], BLOCK_BUDGET)
            .unwrap();
        assert_eq!(stop, ENGINE_PROCESS, "{}: engine not called", self.at());
        let buf = self.m.reg(Reg::R(1));
        let ret = self.m.reg(Reg::RETS);
        let x = read_i32s(&self.m.read_bytes(buf, 0x80));
        let (mut l, mut r) = ([0; BLOCK], [0; BLOCK]);
        self.engine.process(
            &x[..BLOCK].try_into().unwrap(),
            &x[BLOCK..].try_into().unwrap(),
            clock,
            &mut l,
            &mut r,
        );
        self.m.run_until(ret, BLOCK_BUDGET).unwrap();
        let fw_out = read_i32s(&self.m.read_bytes(ENGINE + 0x80, 0x80));
        assert_eq!(
            [&l[..], &r[..]].concat(),
            fw_out,
            "{}: engine output at the engine call's return",
            self.at()
        );
        self.check_engine("engine call");
        self.m.run_until(CALLBACK_RETURN, BLOCK_BUDGET).unwrap();
        if self.clock.clock.tick_due() {
            let mut mods = Modules::decode(&self.m, &self.zero_lines);
            self.layer.onset_level = self.m.read_u32(ONSET_LEVEL) as i32;
            let launches: Vec<u32> = self.engine.launchers.iter().map(|l| l.last_time).collect();
            let trig = self.layer.control.trigger_time;
            let step = self.layer.mosaic_mut().state.step;
            let mut obs = Observed {
                layer: &mut self.layer,
                snaps: Vec::new(),
            };
            {
                let mut t = mods.lend(&mut self.engine);
                self.clock.block(&mut t, &mut obs);
            }
            let rust_snaps = std::mem::take(&mut obs.snaps);
            let mut fw_snaps = Vec::new();
            let scratch = &mut self.scratch;
            audio::finish_block_observed(
                &mut self.m,
                blk,
                &[APPLY_RETURN, CALLBACK_DONE],
                &mut |m, pc| fw_snaps.push(fw_snap(pc, m, scratch)),
            )
            .unwrap();
            let at = self.at();
            assert_eq!(
                rust_snaps.iter().map(|s| s.pc).collect::<Vec<_>>(),
                fw_snaps.iter().map(|s| s.pc).collect::<Vec<_>>(),
                "{at}: callbacks run"
            );
            for (rs, fs) in rust_snaps.iter().zip(&fw_snaps) {
                assert_snap_eq(&at, rs, fs);
                match rs.pc {
                    APPLY_RETURN => {
                        self.seen.applies += 1;
                        self.burst_from = b + 1;
                    }
                    _ => self.seen.callbacks += 1,
                }
            }
            let fw = Modules::decode(&self.m, &self.zero_lines);
            assert_same("gains", &at, &mods.gains, &fw.gains);
            assert!(mods.reverb == fw.reverb, "{at}: reverb differs");
            assert!(mods.pitch_mod == fw.pitch_mod, "{at}: pitch mod differs");
            assert_same("filter", &at, &mods.filter, &fw.filter);
            for (n, (l, t)) in self
                .seen
                .launches
                .iter_mut()
                .zip(self.engine.launchers.iter().zip(&launches))
            {
                *n += usize::from(l.last_time != *t);
            }
            let c = &self.layer.control;
            let now = self.clock.clock.sample_clock;
            self.seen.triggers += usize::from(c.trigger_time != trig && c.holdoff.start == now);
            self.seen.timed_onsets += usize::from(c.trigger_time != trig && c.holdoff.start != now);
            let st = self.layer.mosaic_mut().state.clone();
            self.seen.steps += usize::from(st.step != step);
            if st.target_ticks == 0 {
                self.seen.near += st.cutoff.iter().filter(|&&c| c == 0.8 || c == 0.97).count();
            }
            let a = st.attack.to_bits();
            if !self.seen.attacks.contains(&a) {
                self.seen.attacks.push(a);
            }
            self.seen.held += usize::from(self.clock.hold.on);
        } else {
            let mut t = self.idle.lend(&mut self.engine);
            self.clock.block(&mut t, &mut self.layer);
            audio::finish_block(&mut self.m, blk).unwrap();
        }
        let at = self.at();
        let fw_clock = decode_control_clock(|a, n| self.m.read_bytes(a, n));
        let mut c = self.clock.clone();
        c.set_reported_step(fw_clock.clock.step);
        assert_same("control clock", &at, &c, &fw_clock);
        self.check_engine("after the block");
        let mut fw = self.fw_layer();
        assert_layer_eq(&at, &mut self.layer, &mut fw);
        self.block += 1;
    }

    /// Hold (app+0x58) on or off on both sides. Only the control layer's flag: the engine's
    /// own Hold (its setter, Plan 4) is not engaged, so this exercises the step code's Hold
    /// paths only.
    fn set_hold(&mut self, on: bool) {
        self.m.write_bytes(APP + 0x58, &[u8::from(on)]);
        self.clock.hold.on = on;
    }

    /// Blocks until `preset` has been applied, then `after` more; Hold is on during the
    /// `hold` blocks of those.
    fn load_and_run(&mut self, preset: u8, after: usize, hold: std::ops::Range<usize>) {
        self.program_change(preset);
        let applies = self.seen.applies;
        let mut n = 0;
        while self.seen.applies == applies {
            assert!(n < LOAD_CAP, "{}: preset {preset} not applied", self.at());
            self.step();
            n += 1;
        }
        assert_eq!(self.layer.callback, Some(PresetId(preset)), "{}", self.at());
        for k in 0..after {
            if !hold.is_empty() && (k == hold.start || k == hold.end) {
                self.set_hold(k == hold.start);
            }
            self.step();
        }
    }
}

/// Program `preset` with Activity, Repeats and Mix at each of [`CC_VALUES`] (with the Time
/// knob at 1/4, TAP and 8X and noise bursts of [`BURSTS`] respectively, so the step counter
/// moves at three rates), Hold on for a stretch of the last run.
fn check_program(preset: u8) {
    let mut total = Seen::default();
    for (k, v) in CC_VALUES.into_iter().enumerate() {
        if std::env::var("MOSAIC_CC").is_ok_and(|c| c != v.to_string()) {
            continue;
        }
        let mut m = mosaic_a();
        assert_eq!(m.read_bytes(SELECTOR_LIST, 1)[0], 0, "selector list layout");
        assert_eq!(
            [m.read_u32(ENGINE_FADES), m.read_u32(ENGINE_FADES + 4)],
            [0x51_EB85, 0x14_7AE1],
            "engine fade steps"
        );
        midi::cc(&mut m, CC_ACTIVITY, v).unwrap();
        midi::cc(&mut m, CC_REPEATS, v).unwrap();
        midi::cc(&mut m, CC_MIX, v).unwrap();
        midi::cc(&mut m, CC_TIME, TIME_CC[k]).unwrap();
        let mut run = Run::new(m, format!("preset {preset}, CC {v}"), BURSTS[k]);
        for _ in 0..20 {
            run.step();
        }
        if preset == 20 {
            run.load_and_run(23, 200, 0..0);
        }
        let hold = if k == 2 { 1000..2000 } else { 0..0 };
        run.load_and_run(preset, BLOCKS_AFTER_LOAD, hold);
        let s = &run.seen;
        eprintln!("preset {preset}, CC {v}: {s:?}");
        assert!(s.callbacks >= BLOCKS_AFTER_LOAD / 3, "{s:?}");
        total.add(s);
    }
    eprintln!("preset {preset}: {total:?}");
    if std::env::var_os("MOSAIC_CC").is_some() {
        return; // coverage is asserted over all three runs only
    }
    let t = &total;
    assert!(t.launches[0] > 0 && t.launches[1] > 0, "{t:?}");
    assert!(
        t.triggers > 0 && t.steps > 0 && t.held > 0 && t.near > 0,
        "{t:?}"
    );
    assert!(t.timed_onsets > 0, "{t:?}");
    assert!(
        t.attacks.contains(&250f32.to_bits()) && t.attacks.contains(&5f32.to_bits()),
        "{t:?}"
    );
}

#[test]
fn mosaic_a_matches_firmware() {
    check_program(20);
}

#[test]
fn mosaic_b_matches_firmware() {
    check_program(21);
}

#[test]
fn mosaic_c_matches_firmware() {
    check_program(22);
}

#[test]
fn mosaic_d_matches_firmware() {
    check_program(23);
}

/// The speed sets and the step counts against the firmware's table (0x8C04AB00) and
/// descriptors.
#[test]
fn speed_sets_and_steps_match_firmware() {
    let m = mosaic_a();
    for v in 0..4u8 {
        let mut p = program_for(PresetId(20 + v)).unwrap();
        let fw: Vec<u32> = (0..12)
            .map(|i| m.read_u32(0x8C04_AB00 + 0x30 * u32::from(v) + 4 * i))
            .collect();
        let mosaic: &mut mc_dsp::presets::Mosaic = p.as_any_mut().downcast_mut().unwrap();
        assert_eq!(mosaic.speed_set().to_vec(), fw, "variant {v}");
        let desc = m.read_u32(DESCRIPTORS + 4 * u32::from(20 + v));
        assert_eq!(p.steps(), m.read_u32(desc + 0xC), "variant {v}");
    }
    for (i, &s) in DESCRIPTOR_STEPS.iter().enumerate() {
        let desc = m.read_u32(DESCRIPTORS + 4 * i as u32);
        assert_eq!(u32::from(s), m.read_u32(desc + 0xC), "preset {i}");
    }
}

const CALL_BUDGET: u64 = 5_000_000;
/// FUN_080C06D0 (envelope), FUN_080C0F58 (LFO), FUN_080C0C68 (float detector), FUN_080D7490
/// (step counter), FUN_080D634E (level glide), FUN_080DBDD6 (step period), FUN_080E2B04
/// (knob count), FUN_080BB59A (Hold setter).
const ENVELOPE_TICK: u32 = 0x080C_06D0;
const LFO_TICK: u32 = 0x080C_0F58;
const DETECTOR_STEP: u32 = 0x080C_0C68;
const NEXT_STEP: u32 = 0x080D_7490;
const LEVEL_GLIDE: u32 = 0x080D_634E;
const STEP_PERIOD: u32 = 0x080D_BDD6;
const KNOB_COUNT: u32 = 0x080E_2B04;
const SET_HOLD: u32 = 0x080B_B59A;
const ENVELOPE_AT: u32 = APP + 0x3A8;
const LFO_AT: u32 = APP + 0x614;
const DETECTOR_AT: u32 = APP + 0x2BC;

/// A deterministic generator for the sweeps.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn unit(&mut self) -> f32 {
        self.next() as f32 / (1u64 << 31) as f32
    }
}

/// The protocol's sweep: every CC value as x/127, plus 0.25, 0.5 and 0.75.
fn sweep() -> Vec<f32> {
    let mut xs: Vec<f32> = (0..=127).map(|c| c as f32 / 127.0).collect();
    xs.extend([0.25, 0.5, 0.75]);
    xs
}

fn put(m: &mut Machine, a: u32, words: &[(usize, u32)]) {
    for &(off, w) in words {
        m.write_u32(a + off as u32, w);
    }
}

fn read_control(m: &Machine) -> mc_dsp::presets::PresetControl {
    mc_diff::decode::decode_preset_control(|a, n| m.read_bytes(a, n))
}

/// FUN_080C06D0 for every mode (0..=13, the unused ones included), idle and running, with and
/// without `keep`, across each mode's ranges (mode 12's four segments and its end).
#[test]
fn envelope_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0xE4E1_0FE5);
    let mut modes = [0usize; 14];
    for i in 0..1400 {
        let mode = (i % 14) as u32;
        let len = 8 * (1 + g.below(2500));
        let segs = [
            g.below(4000),
            g.below(4000),
            g.below(4000),
            g.below(4000) + 1,
        ];
        let total: u32 = segs.iter().sum();
        let span = if mode == 12 { total + 500 } else { len + 100 };
        let start = g.next();
        // Every fourth call on a breakpoint (fractions 1/8, 1/2, 7/8; the end).
        let d = match (i / 14) % 4 {
            0 => [len / 8, len / 2, 7 * len / 8, len - 1][g.below(4) as usize],
            _ => g.below(span),
        };
        let clock = start.wrapping_add(d);
        let active = g.below(8) != 0;
        let keep = g.below(2) == 0;
        let value = g.unit();
        put(
            &mut m,
            ENVELOPE_AT,
            &[
                (0x00, mode),
                (0x08, start),
                (0x0C, len),
                (0x10, g.next()),
                (0x14, g.unit().to_bits()),
                (0x18, segs[0]),
                (0x1C, segs[1]),
                (0x20, segs[2]),
                (0x24, segs[3]),
                (0x28, g.unit().to_bits()),
                (0x40, value.to_bits()),
            ],
        );
        m.write_bytes(ENVELOPE_AT + 0x04, &[u8::from(active)]);
        m.write_bytes(ENVELOPE_AT + 0x48, &[u8::from(keep)]);
        let mut rust = read_control(&m).envelopes[0];
        m.call(ENVELOPE_TICK, &[ENVELOPE_AT, clock], CALL_BUDGET)
            .unwrap();
        rust.tick(clock);
        let fw = read_control(&m).envelopes[0];
        assert_same("envelope", &format!("call {i} (mode {mode})"), &rust, &fw);
        if active {
            modes[mode as usize] += 1;
        }
    }
    assert!(modes.iter().all(|&n| n >= 64), "{modes:?}");
}

/// FUN_080C0F58 for every mode (0..=12), phases on both sides of 0.5 and 1.0; mode 11 draws
/// from the shared generator (compared too) and glides toward its shared target.
#[test]
fn lfo_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0x1F0_5EED);
    let mut engine = GrainEngine::new();
    let mut draws = 0;
    for i in 0..2600 {
        let mode = (i % 13) as u32;
        let rate = [0.002, 0.005, 0.3, 0.6][g.below(4) as usize] * g.unit();
        // A phase of 0 (just wrapped) or below makes mode 11 draw a new target.
        let phase = match g.below(4) {
            0 => 0.0,
            1 => -0.01 * g.unit(),
            _ => 1.1 * g.unit(),
        };
        put(
            &mut m,
            LFO_AT,
            &[
                (0x00, mode),
                (0x08, rate.to_bits()),
                (0x0C, phase.to_bits()),
                (0x10, g.unit().to_bits()),
                (0x14, g.unit().to_bits()),
            ],
        );
        m.write_u32(mc_diff::decode::LFO_TARGET, g.unit().to_bits());
        let before = read_control(&m);
        let mut rust = before.lfos[0];
        let mut target = before.lfo_target;
        decode_grain_engine_into(
            &mut engine,
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(|a, n| m.read_bytes(a, n)),
        );
        m.call(LFO_TICK, &[LFO_AT], CALL_BUDGET).unwrap();
        rust.tick(&mut target, &mut engine.rng);
        let after = read_control(&m);
        let at = format!("call {i} (mode {mode})");
        assert_same("LFO", &at, &rust, &after.lfos[0]);
        assert_eq!(target.to_bits(), after.lfo_target.to_bits(), "{at}: target");
        let fw_rng = mc_diff::decode::decode_rng(&m.read_bytes(RNG_STATE, RNG_STATE_LEN));
        assert_eq!(engine.rng, fw_rng, "{at}: generator");
        if mode == 11 && rate >= rate + phase {
            draws += 1;
        }
    }
    assert!(draws >= 64, "{draws} draws");
}

/// FUN_080C0C68: rising, falling, the clamp at 1 and the floor at 5e-7, across the attack and
/// release times the presets set.
#[test]
fn float_detector_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0xDE7E_C70B);
    let mut rust_det = read_control(&m).detector;
    let mut xs = sweep();
    xs.extend((0..200).map(|_| 1.5 * g.unit()));
    xs.extend((0..20).map(|_| 1e-6 * g.unit()));
    for (i, x) in xs.into_iter().enumerate() {
        if i % 40 == 0 {
            let t = [5.0f32, 100.0, 250.0, 25_000.0][(i / 40) % 4];
            rust_det.coefs.set_attack(t);
            rust_det.coefs.set_release(25_000.0 / t);
            let mut b = m.read_bytes(DETECTOR_AT, 0x30);
            b[0x04..0x08].copy_from_slice(&rust_det.coefs.attack_gain.to_le_bytes());
            b[0x08..0x0C].copy_from_slice(&rust_det.coefs.release_gain.to_le_bytes());
            m.write_bytes(DETECTOR_AT, &b);
        }
        if i % 7 == 0 {
            let v = if i % 14 == 0 {
                1e-6 * g.unit()
            } else {
                g.unit()
            };
            m.write_u32(DETECTOR_AT, v.to_bits());
        }
        let mut rust = read_control(&m).detector;
        let r0 = m
            .call(DETECTOR_STEP, &[DETECTOR_AT, x.to_bits()], CALL_BUDGET)
            .unwrap();
        let out = rust.step(x);
        assert_eq!(out.to_bits(), r0, "call {i}: return value");
        assert_same(
            "detector",
            &format!("call {i}"),
            &rust,
            &read_control(&m).detector,
        );
        rust_det = rust;
    }
}

/// FUN_080D7490 (the step counter): waiting, advancing on time and on the trigger, the
/// modulus (0, 1, 4, 16, with steps beyond it), the multiplier, and the clock-source and looper
/// paths; FUN_080DBDD6 (the step period) for both multiplier ranges.
#[test]
fn step_counter_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0x57E9_C0DE);
    let looper_flag = mc_diff::decode::LOOPER + 0x32D;
    for i in 0..400 {
        let clock = g.next() % 90_000_000;
        let next = clock.wrapping_add(g.below(4000)).wrapping_sub(2000);
        let n = [0u32, 1, 4, 16][g.below(4) as usize];
        let step = g.below(20) as i32 - 2;
        let trigger = g.below(3) == 0;
        let mult = [0.25f32, 0.5, 1.0, 2.0][g.below(4) as usize];
        let internal = g.below(8) != 0;
        let sync = g.below(6) == 0;
        let recording = g.below(2) == 0;
        m.write_u32(CLOCK, clock);
        m.write_u32(APP + 0x2A0, next);
        m.write_u32(APP + 0x3A4, u32::from(internal));
        m.write_bytes(APP + 0x237, &[u8::from(sync)]);
        m.write_bytes(looper_flag, &[u8::from(recording)]);
        m.write_u32(mc_diff::decode::STEP_COUNTER + 8, step as u32);
        m.write_u32(APP + 0x314, g.below(16));
        m.write_u32(APP + 0x4B40, mult.to_bits());
        let mut rust = read_control(&m);
        let rc = decode_control_clock(|a, n| m.read_bytes(a, n));
        let lf = rc.looper;
        let r0 = m
            .call(
                NEXT_STEP,
                &[APP, u32::from(trigger), n, mult.to_bits()],
                CALL_BUDGET,
            )
            .unwrap();
        let s = rust.next_step(trigger, n as i32, mult, &rc.clock, &lf);
        let at = format!("call {i}");
        assert_eq!(s as u32, r0, "{at}: step");
        assert_same("control state", &at, &rust, &read_control(&m));
        let p = m.call(STEP_PERIOD, &[APP], CALL_BUDGET).unwrap();
        assert_eq!(rust.step_period(&rc.clock), p, "{at}: step period");
    }
}

/// FUN_080D634E (the voice level glide) for each looper state, gliding up and down.
#[test]
fn level_glide_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0x91DE_1E7E);
    let looper = mc_diff::decode::LOOPER;
    for i in 0..400 {
        let flags = [g.below(2), g.below(2), g.below(2)];
        for (k, f) in flags.iter().enumerate() {
            m.write_bytes(looper + 0x32D + k as u32, &[*f as u8]);
        }
        m.write_bytes(looper + 0x320, &[g.below(2) as u8]);
        m.write_bytes(mc_diff::decode::LOOPER_B110, &[g.below(2) as u8]);
        m.write_u32(APP + 0x68C, g.below(2));
        m.write_u32(APP + 0x67C, g.below(4));
        m.write_u32(APP + 0x218, (1.2 * g.unit()).to_bits());
        let mut rust = read_control(&m);
        let lf = decode_control_clock(|a, n| m.read_bytes(a, n)).looper;
        m.call(LEVEL_GLIDE, &[APP], CALL_BUDGET).unwrap();
        rust.level_glide(&lf);
        assert_same(
            "control state",
            &format!("call {i}"),
            &rust,
            &read_control(&m),
        );
    }
}

/// The per-tick callback FUN_8C0498B0 (all four variants share it).
const MOSAIC_TICK: u32 = 0x8C04_98B0;

/// FUN_8C0498B0(variant, 0) by direct call, Activity and Repeats over the protocol's sweep (131
/// values): once together and once with Repeats in reverse order, so the sites count (from
/// Activity) and the onset window formula (from Repeats) meet every value, including
/// `0 < rep < 0.5` with `sites == 1`. Before each call the firmware state is decoded into Rust;
/// after it the MOSAIC state (as bit patterns), the control state, every engine field and the
/// random generator are compared.
#[test]
fn mosaic_window_sweep_matches_firmware() {
    let mut m = mosaic_a();
    let zero_lines = vec![0; REVERB_LINES_LEN];
    let mut engine = Box::new(GrainEngine::new());
    let mut scratch = Box::new(GrainEngine::new());
    let xs = sweep();
    let n = xs.len();
    assert_eq!(n, 131);
    let (mut sites, mut short_one_site, mut long_window) = ([0usize; 4], 0, 0);
    for i in 0..2 * n {
        let act = xs[i % n];
        let rep = if i < n { xs[i] } else { xs[2 * n - 1 - i] };
        let variant = (i % 4) as u8;
        let at = format!("call {i} (variant {variant}, activity {act}, repeats {rep})");
        let knob = |m: &Machine, k: u32| m.read_u32(k) + 8;
        let (ka, kr) = (knob(&m, KNOB_ACTIVITY), knob(&m, KNOB_REPEATS));
        m.write_u32(ka, act.to_bits());
        m.write_u32(kr, rep.to_bits());
        m.write_u32(CLOCK, m.read_u32(CLOCK).wrapping_add(48));
        let read = |a: u32, n: usize| m.read_bytes(a, n);
        let cc = decode_control_clock(read);
        let mut layer = decode_program_layer(read);
        let mods = Modules::decode(&m, &zero_lines);
        assert_eq!(
            (mods.knobs.activity, mods.knobs.repeats),
            (act, rep),
            "{at}"
        );
        decode_grain_engine_into(
            &mut engine,
            &m.read_bytes(ENGINE, ENGINE_LEN),
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(read),
        );
        let mut mosaic = layer.mosaic_mut().clone();
        mosaic.variant = variant;
        let mut governor = cc.governor.clone();
        let mut ctx = ProgramCtx {
            engine: &mut engine,
            clock: &cc.clock,
            governor: &mut governor,
            hold: cc.hold.on,
            looper: &cc.looper,
            knobs: &mods.knobs,
            gains: &mods.gains,
            control: &mut layer.control,
        };
        m.call(MOSAIC_TICK, &[u32::from(variant), 0], CALL_BUDGET)
            .unwrap();
        mosaic.control_tick(false, &mut ctx);
        let fw = fw_snap(0, &m, &mut scratch);
        assert_fields_eq(
            "MOSAIC state",
            &at,
            &mosaic_state_field_bits(&mosaic.state),
            &fw.mosaic,
        );
        assert_same(
            "control state",
            &at,
            &format!("{:?}", layer.control),
            &fw.control,
        );
        assert_fields_eq("engine", &at, &grain_engine_field_bits(&engine), &fw.engine);
        assert!(engine.rng == fw.rng, "{at}: the random generator differs");
        let st = &mosaic.state;
        sites[st.sites as usize] += 1;
        short_one_site += usize::from(0.0 < rep && rep < 0.5 && st.sites == 1);
        long_window += usize::from(0.5 <= rep);
    }
    eprintln!(
        "sites {sites:?}, 0 < rep < 0.5 with one site: {short_one_site}, rep >= 0.5: {long_window}"
    );
    assert!(sites.iter().all(|&k| k > 0), "{sites:?}");
    assert!(short_one_site > 0 && long_window > 0);
}

/// FUN_080E2B04 (a knob value as a count) over the protocol's sweep and out-of-range values.
#[test]
fn knob_count_matches_firmware() {
    let mut m = mosaic_a();
    for n in [1i32, 2, 4, 8] {
        for x in sweep().into_iter().chain([-0.5, 1.5, 7.0]) {
            let r0 = m
                .call(KNOB_COUNT, &[n as u32, x.to_bits()], CALL_BUDGET)
                .unwrap();
            let r = mc_dsp::presets::mosaic::knob_count(n, x);
            assert_eq!(r as u32, r0, "count({n}, {x})");
        }
    }
}

/// FUN_080BB59A (the Hold setter, which a preset load calls to release Hold): on and off at
/// clocks across the range and near the wrap; every engine field.
#[test]
fn hold_setter_matches_firmware() {
    let mut m = mosaic_a();
    let mut g = Lcg(0x401D_5E77);
    let mut rust = GrainEngine::new();
    let mut fw = GrainEngine::new();
    for i in 0..200 {
        let clock = if i % 4 == 0 {
            86_400_000 - g.below(0x7_0000)
        } else {
            g.below(86_400_000)
        };
        let on = i % 2 == 0;
        m.write_u32(CLOCK, clock);
        let read_engine = |m: &Machine, e: &mut GrainEngine| {
            decode_grain_engine_into(
                e,
                &m.read_bytes(ENGINE, ENGINE_LEN),
                &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
                &decode_engine_globals(|a, n| m.read_bytes(a, n)),
            )
        };
        read_engine(&m, &mut rust);
        m.call(SET_HOLD, &[ENGINE, u32::from(on)], CALL_BUDGET)
            .unwrap();
        rust.set_hold(on, clock);
        read_engine(&m, &mut fw);
        let at = format!("call {i} (on {on}, clock {clock})");
        let (a, b) = (grain_engine_field_bits(&rust), grain_engine_field_bits(&fw));
        for ((name, x), (_, y)) in a.iter().zip(&b) {
            assert_eq!(
                x, y,
                "{at}: engine field {name}: rust {x:#x}, firmware {y:#x}"
            );
        }
    }
}

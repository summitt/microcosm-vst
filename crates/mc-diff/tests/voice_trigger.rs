//! The grain voice's trigger, random generator and window shapes (`mc_dsp::voice`) against the
//! firmware (re/findings/voice-trigger.md):
//! - the trigger FUN_080b8c68 on real calls from MOSAIC A blocks, and by direct calls on voices
//!   set up to reach every branch;
//! - the generator FUN_080f3b94 and its range helper FUN_080e2d58 from the power-on state;
//! - the window-shape switch of the render (0x080B987E-0x080B9FD2), run in place;
//! - the voice constructor FUN_080b88d6 and the constants the port re-expresses.
//!
//! Each trigger check compares every modelled voice field and the generator state, and checks
//! that the voice bytes the port does not model and the engine state the trigger reads are left
//! unchanged.

use bfin_emu::{audio, midi, Machine, Reg};
use mc_diff::decode::{
    decode_onset_history, decode_rng, decode_voice, voice_field_bits, ONSET_AGE, ONSET_POS,
    ONSET_TIME, ONSET_VALID, RNG_STATE, RNG_STATE_LEN, VOICE_FIELDS, VOICE_LEN,
};
use mc_diff::{capture_calls, mosaic_a, noise_block, region};
use mc_dsp::fixed::Fr32;
use mc_dsp::voice::voice::{FAST_RATE_CAP, SPEED_RATES};
use mc_dsp::voice::window::{TRAPEZOID_FALL_START, TRAPEZOID_RISE_END};
use mc_dsp::voice::{window_block, OnsetHistory, Rng, TriggerCtx, Voice, WindowShape};

const TRIGGER: u32 = 0x080B_8C68;
const RNG_DRAW: u32 = 0x080F_3B94;
const RNG_RANGE: u32 = 0x080E_2D58;
const VOICE_CTOR: u32 = 0x080B_88D6;
/// The render's window-shape switch: from the shape's load to where every case continues.
const WINDOW_START: u32 = 0x080B_987E;
const WINDOW_END: u32 = 0x080B_9FD2;
const ENGINE: u32 = 0x0800_6450;
/// Engine bytes the trigger reads: up to the end of the tempo lengths (+0x5FDC + 48).
const ENGINE_LEN: usize = 0x6010;
const VOICES: u32 = ENGINE + 0x1F0;
const VOICE_COUNT: usize = 0x180;
const RANDOM_LEN_MAX: usize = 0x1A0;
const HOLD_SETTLE: usize = 0x1E8;
const TEMPO_LENGTHS: usize = 0x5FDC;
const CLOCK: u32 = 0x11B0_0968;
/// The first-trigger latch's guard byte (and the word it latches, never read back).
const FIRST_TRIGGER_GUARD: u32 = 0x1190_3360;
/// Globals and table the port re-expresses as constants.
const FAST_RATE_CAP_GLOBAL: u32 = 0x1190_331C;
const TRAPEZOID_GLOBALS: u32 = 0x1190_3350;
const SPEED_RATE_TABLE: u32 = 0x11B0_0C98;
const CC_ACTIVITY: u8 = 6;
const CC_TIME: u8 = 10;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const CALL_BUDGET: u64 = 400_000;

fn word(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// The engine's bytes other than its 12 voices (which start at +0x1F0).
fn outside_voices(engine: &[u8]) -> Vec<u8> {
    let voices = (VOICES - ENGINE) as usize;
    [&engine[..voices], &engine[voices + 12 * VOICE_LEN..]].concat()
}

/// The engine values a trigger reads, owned (a [`TriggerCtx`] borrows them).
struct EngineView {
    voice_count: i32,
    random_len_max: f32,
    hold_settle_until: u32,
    tempo_lengths: [f32; 12],
    onsets: OnsetHistory,
}

impl EngineView {
    fn new(engine: &[u8]) -> Self {
        EngineView {
            voice_count: word(engine, VOICE_COUNT) as i32,
            random_len_max: f32::from_bits(word(engine, RANDOM_LEN_MAX)),
            hold_settle_until: word(engine, HOLD_SETTLE),
            tempo_lengths: std::array::from_fn(|i| {
                f32::from_bits(word(engine, TEMPO_LENGTHS + 4 * i))
            }),
            onsets: decode_onset_history(engine),
        }
    }

    fn ctx(&self, clock: u32, write_pos: u32, restart: u32) -> TriggerCtx<'_> {
        TriggerCtx {
            write_pos: write_pos as i32,
            restart: restart != 0,
            clock,
            voice_count: self.voice_count,
            random_len_max: self.random_len_max,
            hold_settle_until: self.hold_settle_until,
            tempo_lengths: &self.tempo_lengths,
            onsets: &self.onsets,
        }
    }
}

/// Asserts that the firmware's voice bytes `fw` decode to `port`, field by field, and that the
/// bytes outside the modelled fields are as in `untouched`.
#[track_caller]
fn assert_voice_eq(what: &str, call: usize, fw: &[u8], port: &Voice, untouched: &[u8]) {
    assert_fields_eq(what, call, fw, port);
    for i in 0..VOICE_LEN {
        if !VOICE_FIELDS.iter().any(|&(_, a, b)| (a..b).contains(&i)) {
            assert_eq!(
                fw[i], untouched[i],
                "{what}, call {call}: unmodelled byte +{i:#x} changed"
            );
        }
    }
}

/// Asserts that the firmware's voice bytes `fw` decode to `port`, naming the first field that
/// differs.
#[track_caller]
fn assert_fields_eq(what: &str, call: usize, fw: &[u8], port: &Voice) {
    let expected = voice_field_bits(&decode_voice(fw));
    for ((name, e), (_, a)) in expected.iter().zip(voice_field_bits(port)) {
        assert_eq!(
            *e, a,
            "{what}, call {call}: field {name}: expected {e:#x}, got {a:#x}"
        );
    }
}

#[track_caller]
fn assert_rng_eq(what: &str, call: usize, fw: &[u8], port: &Rng) {
    assert_eq!(
        decode_rng(fw),
        *port,
        "{what}, call {call}: generator state"
    );
}

/// A fixture machine with scratch RAM for direct calls' stacks.
fn call_machine(m: Machine) -> Machine {
    let mut m = m;
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// MOSAIC A with Activity and Time at maximum (the most grains per second) and input in
/// bursts (50 blocks of noise, 50 of silence: onsets keep the step code launching grains).
fn mosaic_a_busy() -> Machine {
    let mut m = mosaic_a();
    midi::cc(&mut m, CC_ACTIVITY, 127).unwrap();
    midi::cc(&mut m, CC_TIME, 127).unwrap();
    m
}

fn bursts(seed: &mut u64, k: &mut usize) -> [[i32; 2]; 16] {
    *k += 1;
    if *k % 100 < 50 {
        noise_block(seed)
    } else {
        [[0; 2]; 16]
    }
}

/// Every trigger of the first 64 grains MOSAIC A launches (Activity and Time at maximum,
/// bursts of noise): the whole voice and the generator after each call.
#[test]
fn trigger_matches_firmware_over_mosaic_a() {
    let mut m = mosaic_a_busy();
    let (mut seed, mut k) = (0x7A1_6E2u64, 0usize);
    let records = capture_calls(
        &mut m,
        TRIGGER,
        3,
        |a| {
            vec![
                (a[0], VOICE_LEN as u32),
                (ENGINE, ENGINE_LEN as u32),
                (RNG_STATE, RNG_STATE_LEN as u32),
                (CLOCK, 4),
                (FIRST_TRIGGER_GUARD, 1),
            ]
        },
        12_000,
        || bursts(&mut seed, &mut k),
        64,
    )
    .expect("capturing the trigger");
    assert_eq!(records.len(), 64, "MOSAIC A triggers captured");
    let mut voices = [0usize; 12];
    for (i, r) in records.iter().enumerate() {
        let at = r.args[0];
        let slot = (at - VOICES) as usize / VOICE_LEN;
        assert_eq!(at, VOICES + (slot * VOICE_LEN) as u32, "voice address");
        voices[slot] += 1;
        assert_eq!(
            region(&r.before, FIRST_TRIGGER_GUARD, 1),
            [1],
            "the first-trigger latch has already run"
        );
        let before = region(&r.before, at, VOICE_LEN);
        let engine = region(&r.before, ENGINE, ENGINE_LEN);
        let clock = word(region(&r.before, CLOCK, 4), 0);
        let view = EngineView::new(engine);
        let mut v = decode_voice(before);
        let mut rng = decode_rng(region(&r.before, RNG_STATE, RNG_STATE_LEN));
        v.trigger(&view.ctx(clock, r.args[1], r.args[2]), &mut rng);
        assert_voice_eq("MOSAIC A", i, region(&r.after, at, VOICE_LEN), &v, before);
        assert_rng_eq(
            "MOSAIC A",
            i,
            region(&r.after, RNG_STATE, RNG_STATE_LEN),
            &rng,
        );
        assert_eq!(
            outside_voices(region(&r.after, ENGINE, ENGINE_LEN)),
            outside_voices(engine),
            "call {i}: engine state"
        );
    }
    assert!(
        voices.iter().filter(|&&n| n > 0).count() >= 4,
        "triggers spread over voices: {voices:?}"
    );
}

/// Byte offset and length of a modelled voice field.
fn field(name: &str) -> (u32, usize) {
    let &(_, a, b) = VOICE_FIELDS
        .iter()
        .find(|f| f.0 == name)
        .unwrap_or_else(|| panic!("no voice field {name}"));
    (a as u32, b - a)
}

fn put(m: &mut Machine, voice: u32, name: &str, value: u64) {
    let (off, len) = field(name);
    m.write_bytes(voice + off, &value.to_le_bytes()[..len]);
}

/// A small deterministic generator for the scenarios.
struct Pick(u64);

impl Pick {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn of<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
}

/// Fixed-point 9.31 rate from a float.
fn rate(x: f64) -> u64 {
    ((x * 2_147_483_648.0) as i64 as u64) & 0xFF_FFFF_FFFF
}

/// Direct calls of the trigger on voice 0 of a MOSAIC A machine, its fields (and the onset
/// history, tempo lengths, voice count and hold deadline it reads) set to combinations that
/// reach every branch: random, ranged and tempo-synced lengths (with lengths to halve and
/// double), the length clamps, all speed modes with fixed and fractional rates, both
/// directions, all trigger, interval, pan and onset modes, the hold latch, random lag and the
/// restart argument.
#[test]
fn trigger_matches_firmware_over_modes() {
    let mut m = call_machine(mosaic_a_busy());
    let mut seed = 3u64;
    for _ in 0..200 {
        audio::process_block(&mut m, &noise_block(&mut seed)).unwrap();
    }
    let voice = VOICES;
    let base = m.read_bytes(voice, VOICE_LEN);
    let base_engine = m.read_bytes(ENGINE, ENGINE_LEN);
    let mut p = Pick(0x5EED);
    // No zero lengths and no NaN tempo length: a zero length at 2x or 4x never leaves the
    // firmware's doubling loop.
    let tempo_pool: [f32; 13] = [
        3000.0, 6000.0, 12000.0, 96000.0, 384000.0, 0.0, 1.0e6, 7.5, 393216.0, 393217.0, 1199.9,
        1200.0, 2.5e-40,
    ];
    let lens = [
        1u64, 100, 1199, 1200, 3000, 4799, 4800, 6000, 9599, 12000, 0x18_0000, 0x18_0001, 0x20_0000,
    ];
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    let n = 6000;
    for i in 0..n {
        m.write_bytes(voice, &base);
        m.write_bytes(ENGINE, &base_engine);
        let clock = p.below(86_400_000) as u32;
        m.write_u32(CLOCK, clock);
        let settle = p.of(&[0u32, clock.wrapping_add(500), clock.saturating_sub(1)]);
        m.write_u32(ENGINE + HOLD_SETTLE as u32, settle);
        m.write_u32(ENGINE + VOICE_COUNT as u32, p.of(&[0u32, 1, 2, 12]));
        m.write_u32(
            ENGINE + RANDOM_LEN_MAX as u32,
            p.of(&[96000.0f32, 1200.0, 500.0]).to_bits(),
        );
        for t in 0..12 {
            let v = if p.below(2) == 0 {
                f32::from_bits(word(&base_engine, TEMPO_LENGTHS + 4 * t))
            } else {
                p.of(&tempo_pool)
            };
            m.write_u32(ENGINE + (TEMPO_LENGTHS + 4 * t) as u32, v.to_bits());
        }
        for s in 0..32u32 {
            m.write_u32(ENGINE + ONSET_POS as u32 + 4 * s, p.below(0x18_0000) as u32);
            m.write_u32(ENGINE + ONSET_AGE as u32 + 4 * s, p.below(40_000) as u32);
            let t = clock.wrapping_sub(p.below(30_000) as u32);
            m.write_u32(ENGINE + ONSET_TIME as u32 + 4 * s, t);
            m.write_bytes(ENGINE + ONSET_VALID as u32 + s, &[p.of(&[0u8, 1, 1, 2])]);
        }
        let flag = |p: &mut Pick| p.of(&[0u64, 0, 1, 2]);
        let len_req = p.of(&lens);
        put(&mut m, voice, "len_req", len_req);
        let len = if p.below(3) == 0 {
            len_req
        } else {
            p.of(&lens)
        };
        put(&mut m, voice, "len", len);
        for name in ["random_len", "random_len_range", "sync_len"] {
            let f = if p.below(3) == 0 { 1 } else { flag(&mut p) };
            put(&mut m, voice, name, f);
        }
        put(&mut m, voice, "hold", p.below(2));
        put(&mut m, voice, "hold_req", p.below(2));
        let (lo, hi) = p.of(&[(100u64, 5000u64), (3000, 3000), (1, 20_000)]);
        put(&mut m, voice, "len_min", lo);
        put(&mut m, voice, "len_max", hi);
        let (lo, hi) = p.of(&[(0u64, 11u64), (3, 2), (8, 15), (5, 5), (0, 255)]);
        put(&mut m, voice, "sync_div_min", lo);
        put(&mut m, voice, "sync_div_max", hi);
        put(&mut m, voice, "dir_req", p.of(&[0, 0, 1, 1, 2]));
        put(&mut m, voice, "lag_req", p.below(14));
        put(&mut m, voice, "random_lag", flag(&mut p));
        put(&mut m, voice, "window_req", p.below(12));
        put(&mut m, voice, "no_window", flag(&mut p));
        put(&mut m, voice, "speed_req", p.below(6));
        put(&mut m, voice, "frac_rate", p.of(&[0, 0, 1]));
        let r = p.of(&[
            0.5,
            1.0,
            1.5,
            2.0,
            3.0,
            -1.0,
            0.75,
            1.000_000_001,
            2.000_000_001,
        ]);
        put(&mut m, voice, "rate", rate(r));
        put(&mut m, voice, "filter_on", p.below(2));
        put(&mut m, voice, "trigger_mode", p.below(6));
        put(&mut m, voice, "index", p.below(12));
        put(&mut m, voice, "interval_mode", p.below(8));
        let imax = p.of(&[0u64, 300, 5000, 0x17_FFF0, 0x20_0000]);
        put(&mut m, voice, "interval_max", imax);
        let ival = if p.below(2) == 0 {
            imax
        } else {
            p.of(&[0, 1000])
        };
        put(&mut m, voice, "interval", ival);
        put(&mut m, voice, "clock_div", p.below(14));
        put(&mut m, voice, "clock_mult", p.of(&[0, 1, 3, 8]));
        put(&mut m, voice, "pan_mode", p.below(6));
        put(&mut m, voice, "pan_centred", p.of(&[0, 0, 0, 1, 2]));
        put(&mut m, voice, "onset_follow", flag(&mut p));
        put(&mut m, voice, "onset_mode", p.of(&[0, 0, 5, 3]));
        // Slots 32 and up (but the sentinel 0x473) read past the history: not modelled.
        put(&mut m, voice, "onset_slot", p.of(&[0, 1, 7, 31, 0x473]));
        put(&mut m, voice, "fixed_start", p.below(0x18_0000));
        let ft = clock.wrapping_sub(p.below(30_000) as u32) as u64;
        put(&mut m, voice, "fixed_time", ft);
        put(&mut m, voice, "start", p.below(0x18_0000));
        put(&mut m, voice, "hold_start", p.below(0x18_0000));
        put(&mut m, voice, "half_len", p.of(&[0, 3000, 50_000]));
        let write_pos = p.below(0x18_0000) as u32;
        let restart = p.below(2) as u32;

        let before = m.read_bytes(voice, VOICE_LEN);
        let engine = m.read_bytes(ENGINE, ENGINE_LEN);
        let rng_before = m.read_bytes(RNG_STATE, RNG_STATE_LEN);
        let view = EngineView::new(&engine);
        let mut v = decode_voice(&before);
        let mut rng = decode_rng(&rng_before);
        v.trigger(&view.ctx(clock, write_pos, restart), &mut rng);
        m.call(TRIGGER, &[voice, write_pos, restart], CALL_BUDGET)
            .unwrap_or_else(|e| panic!("scenario {i}: {e}"));
        let after = m.read_bytes(voice, VOICE_LEN);
        assert_voice_eq("modes", i, &after, &v, &before);
        assert_rng_eq("modes", i, &m.read_bytes(RNG_STATE, RNG_STATE_LEN), &rng);
        assert_eq!(
            outside_voices(&m.read_bytes(ENGINE, ENGINE_LEN)),
            outside_voices(&engine),
            "{i}: engine state"
        );

        let d = decode_voice(&before);
        for (name, hit) in [
            ("onset hit", v.onset_hit == 1),
            (
                "onset fallback",
                d.onset_follow == 1 && d.onset_mode != 5 && v.onset_hit == 0,
            ),
            (
                "fixed start reversed",
                d.onset_follow == 1 && d.onset_mode == 5 && v.dir == 1,
            ),
            ("new length", v.len != d.len),
            (
                "2x/4x doubling",
                v.len_req != d.len_req && matches!(v.speed, 1 | 2),
            ),
            ("sync length", d.sync_len == 1 && d.hold == 0),
            ("fractional", v.speed == 4),
            (
                "rng drawn",
                rng_before != m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            ),
            (
                "hold relatch",
                v.hold_pos == write_pos as i32 && v.hold_count == 0,
            ),
            ("hold restore", v.hold == 1 && v.start == v.hold_start),
            ("length clamp", d.len_req > 0x18_0000 || d.len > 0x18_0000),
            (
                "repeat count from lag",
                d.trigger_mode == 0 && v.len != d.len && v.lag > 0,
            ),
            ("fractional 1x", v.speed == 4 && v.speed_step == 1),
            ("fractional 2x", v.speed == 4 && v.speed_step == 2),
            ("fractional 4x", v.speed == 4 && v.speed_step == 4),
            ("fast rate capped", v.rate_cap == FAST_RATE_CAP),
            (
                "slow rate capped",
                v.rate < 1 << 31 && v.rate_cap == v.rate as u32 as i32,
            ),
            ("random pan", d.pan_mode == 0 && d.pan_centred != 1),
            (
                "onset start moved back",
                v.onset_hit == 1 && v.start != view.onsets.pos[d.onset_slot as usize],
            ),
            (
                "interval floor",
                matches!(d.interval_mode, 5 | 6) && v.interval == 300,
            ),
        ] {
            *hits.entry(name).or_default() += usize::from(hit);
        }
    }
    eprintln!("branches reached: {hits:?}");
    for (name, count) in &hits {
        assert!(*count >= 20, "branch {name:?} reached only {count} times");
    }
}

/// 10 000 draws from the power-on state, against FUN_080f3b94; then 10 000 range draws from
/// the power-on state against FUN_080e2d58 over the ranges its callers use.
#[test]
fn rng_matches_firmware() {
    let image = Machine::load_elf(&mc_diff::elf()).unwrap();
    let power_on = image.read_bytes(RNG_STATE, RNG_STATE_LEN);
    assert_eq!(decode_rng(&power_on), Rng::power_on(), "power-on state");
    let mut m = call_machine(mosaic_a());

    m.write_bytes(RNG_STATE, &power_on);
    let mut rng = Rng::power_on();
    for i in 0..10_000 {
        let fw = m.call(RNG_DRAW, &[], CALL_BUDGET).unwrap();
        assert_eq!(fw, rng.next(), "draw {i}");
    }
    assert_rng_eq(
        "draws",
        10_000,
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &rng,
    );

    m.write_bytes(RNG_STATE, &power_on);
    let mut rng = Rng::power_on();
    let ranges: [(i32, i32); 12] = [
        (0, 1),
        (0, 2),
        (0, 12),
        (300, 3000),
        (1200, 96_000),
        (3000, 6000),
        (0x2580, 0x1_0000),
        (80, 100),
        (5, 5),
        (10, 2),
        (-1000, 1000),
        (0, i32::MAX),
    ];
    for i in 0..10_000 {
        let (lo, hi) = ranges[i % ranges.len()];
        let fw = m
            .call(RNG_RANGE, &[lo as u32, hi as u32], CALL_BUDGET)
            .unwrap();
        assert_eq!(fw as i32, rng.range(lo, hi), "range draw {i} ({lo}..={hi})");
    }
    assert_rng_eq(
        "ranges",
        10_000,
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &rng,
    );
}

/// The render's window-shape switch run in place on a scratch voice, for every shape code
/// 0-11 and phase blocks covering the shapes' breakpoints and arbitrary words.
#[test]
fn window_shapes_match_firmware() {
    let mut m = call_machine(mosaic_a());
    let voice = SCRATCH;
    let (buf_l, buf_r) = (SCRATCH + 0x1000, SCRATCH + 0x1100);
    let frame = SCRATCH + 0x8000;
    m.write_bytes(voice, &[0; VOICE_LEN]);
    let edges: [Fr32; 16] = [
        0,
        1,
        0x0FFF_FFFF,
        0x1000_0000,
        0x1FFF_FFFF,
        0x2000_0000,
        0x2000_0001,
        0x3FFF_FFFF,
        0x4000_0000,
        0x5FFF_FFFF,
        0x6000_0000,
        0x6FFF_FFFF,
        0x7000_0001,
        Fr32::MAX,
        Fr32::MIN,
        -1,
    ];
    let mut blocks = vec![edges];
    blocks.push(std::array::from_fn(|i| (i as i32) << 27));
    blocks.push(std::array::from_fn(|i| 0x7000_0000 + ((i as i32) << 24)));
    let mut p = Pick(0x51DE);
    for _ in 0..30 {
        blocks.push(std::array::from_fn(|_| p.below(1 << 31) as i32));
        blocks.push(std::array::from_fn(|_| p.below(1 << 32) as u32 as i32));
    }
    for code in 0..12u32 {
        for (b, phase) in blocks.iter().enumerate() {
            m.write_u32(voice + 0x424, code);
            let bytes: Vec<u8> = phase.iter().flat_map(|w| w.to_le_bytes()).collect();
            m.write_bytes(voice + 0xB0, &bytes);
            m.write_u32(frame + 0x30, voice);
            m.write_u32(frame + 0x3C, buf_r);
            m.set_reg(Reg::P(5), voice);
            m.set_reg(Reg::P(4), buf_l);
            m.set_reg(Reg::SP, frame);
            for l in 0..4 {
                m.set_reg(Reg::L(l), 0);
            }
            m.set_pc(WINDOW_START);
            m.run_until(WINDOW_END, CALL_BUDGET).unwrap();
            let fw: Vec<i32> = (0..16)
                .map(|i| m.read_u32(voice + 0xB0 + 4 * i) as i32)
                .collect();
            let port = window_block(WindowShape::from_code(code), phase).unwrap_or(*phase);
            mc_diff::assert_words_eq(&format!("window code {code}"), b, &fw, &port);
        }
    }
}

/// FUN_080b88d6 on a zeroed voice gives `Voice::new` (the engine then sets the index byte).
#[test]
fn new_matches_constructor() {
    let mut m = call_machine(mosaic_a());
    let at = SCRATCH;
    let zero = vec![0u8; VOICE_LEN];
    m.write_bytes(at, &zero);
    m.call(VOICE_CTOR, &[at], CALL_BUDGET).unwrap();
    m.write_bytes(at + 0x27A, &[7]);
    assert_fields_eq(
        "constructor",
        0,
        &m.read_bytes(at, VOICE_LEN),
        &Voice::new(7),
    );
}

/// The globals and table the port writes as constants hold those values in the firmware.
#[test]
fn constants_match_firmware() {
    let m = mosaic_a();
    assert_eq!(m.read_u32(FAST_RATE_CAP_GLOBAL) as Fr32, FAST_RATE_CAP);
    assert_eq!(m.read_u32(TRAPEZOID_GLOBALS) as Fr32, TRAPEZOID_RISE_END);
    assert_eq!(
        m.read_u32(TRAPEZOID_GLOBALS + 4) as Fr32,
        TRAPEZOID_FALL_START
    );
    // Speed modes 0-3 read pairs (low word, high byte) at these table offsets.
    for (mode, off) in [0x00u32, 0x10, 0x18, 0x08].into_iter().enumerate() {
        let lo = m.read_u32(SPEED_RATE_TABLE + off) as u64;
        let hi = m.read_u32(SPEED_RATE_TABLE + off + 4) as u8 as i8 as i64;
        assert_eq!(
            (hi << 32) | lo as i64,
            SPEED_RATES[mode],
            "speed mode {mode}"
        );
    }
}

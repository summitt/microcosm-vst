//! The grain engine (`GrainEngine`, re/findings/grain-engine.md) against the firmware:
//! - every call of the engine process FUN_080BA72C in MOSAIC A blocks (Activity and Time at
//!   maximum, bursts of noise), with the record buffer and the delay lines mirrored;
//! - direct calls of the process with the engine set up to reach the paths MOSAIC A does not
//!   (Hold, the disabled module, the first call, the voice feedback, every onset mode, the
//!   onset-window change and the clear requests, voice stealing, the gain ramps, every delay
//!   state and the delay clear);
//! - the setters the MOSAIC callbacks call (and the reset), by direct calls with the callbacks'
//!   values and sweeps.
//!
//! Each comparison covers every modelled engine field (all 12 voices, the onset history, the
//! launchers, the delay and its filter), the generator, the engine-owned globals, the engine
//! bytes the port does not model (unchanged), the record-buffer samples written and the delay
//! lines.

use bfin_emu::{midi, Machine, Reg};
use mc_diff::decode::{
    decode_engine_globals, decode_grain_engine, decode_grain_engine_into, engine_byte_modelled,
    grain_engine_field_bits, EngineGlobals, CLOCK, DELAY_FEEDBACK, DELAY_LINES, ENGINE,
    ENGINE_DELAY, ENGINE_LEN, ENGINE_RECORD_PTR, HOLD_CLOCK, RELEASE_STEP, RNG_STATE,
    RNG_STATE_LEN,
};
use mc_diff::{capture_calls_with, mosaic_a, noise_block, read_i32s, region, CallRecord};
use mc_dsp::fixed::Fr32;
use mc_dsp::voice::delay::LINE_LEN;
use mc_dsp::voice::engine::NO_VOICE;
use mc_dsp::voice::voice::RECORD_LEN;
use mc_dsp::voice::GrainEngine;

const PROCESS: u32 = 0x080B_A72C;
/// Blocks of MOSAIC A whose engine calls are all checked.
const MOSAIC_BLOCKS: usize = 3_000;
const CC_ACTIVITY: u8 = 6;
const CC_TIME: u8 = 10;
/// Bytes from the record buffer's left channel to its right.
const RECORD_RIGHT: u32 = 0x60_0000;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const CALL_BUDGET: u64 = 20_000_000;
/// Engine offsets the tests read or set directly.
const WRITE_POS: u32 = 0x12C;
const DELAY_WRITE: u32 = 0x114;
const DELAY_CLEAR: u32 = 0xC0;
const DELAY_LEVEL: u32 = 0xF0;

fn word(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// MOSAIC A with Activity and Time at maximum (the most grains per second).
fn mosaic_a_busy() -> Machine {
    let mut m = mosaic_a();
    midi::cc(&mut m, CC_ACTIVITY, 127).unwrap();
    midi::cc(&mut m, CC_TIME, 127).unwrap();
    m
}

/// 50 blocks of noise, then 50 of silence (onsets keep the step code launching grains).
fn bursts(seed: &mut u64, k: &mut usize) -> [[i32; 2]; 16] {
    *k += 1;
    if *k % 100 < 50 {
        noise_block(seed)
    } else {
        [[0; 2]; 16]
    }
}

/// The regions holding ring positions `start..start + n` of a ring of `ring` words at `base`
/// (one region, or two when the run wraps).
fn ring_regions(base: u32, ring: i32, start: i32, n: i32) -> Vec<(u32, u32)> {
    let s = start.rem_euclid(ring);
    let first = n.min(ring - s);
    let mut r = vec![(base + 4 * s as u32, 4 * first as u32)];
    if first < n {
        r.push((base, 4 * (n - first) as u32));
    }
    r
}

/// Ring positions `start..start + n`, wrapped.
fn ring_positions(ring: i32, start: i32, n: i32) -> impl Iterator<Item = i32> {
    (0..n).map(move |i| (start + i).rem_euclid(ring))
}

/// Everything one process call can read or write, at its entry: the engine, the generator,
/// the globals, the clock, the input block, the record samples it writes and the delay samples
/// it writes (the whole lines when it will clear them).
fn process_regions(m: &Machine, input: u32) -> Vec<(u32, u32)> {
    let rec = m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
    let wp = m.read_u32(ENGINE + WRITE_POS) as i32;
    let dw = m.read_u32(ENGINE + ENGINE_DELAY as u32 + DELAY_WRITE) as i32;
    let mut rs = vec![
        (ENGINE, ENGINE_LEN as u32),
        (RNG_STATE, RNG_STATE_LEN as u32),
        (RELEASE_STEP, 4),
        (HOLD_CLOCK, 4),
        (DELAY_FEEDBACK, 8),
        (CLOCK, 4),
        (input, 0x80),
    ];
    rs.extend(ring_regions(rec, RECORD_LEN, wp, 16));
    rs.extend(ring_regions(rec + RECORD_RIGHT, RECORD_LEN, wp, 16));
    let clear = m.read_u8(ENGINE + ENGINE_DELAY as u32 + DELAY_CLEAR) != 0
        && m.read_u32(ENGINE + ENGINE_DELAY as u32 + DELAY_LEVEL) == 0;
    for line in DELAY_LINES {
        if clear {
            rs.push((line, 4 * LINE_LEN as u32));
        } else {
            rs.extend(ring_regions(line, LINE_LEN as i32, dw + 1, 16));
        }
    }
    rs
}

/// The captured globals.
fn globals(r: &[(u32, Vec<u8>)]) -> EngineGlobals {
    decode_engine_globals(|a, n| region(r, a, n).to_vec())
}

/// The firmware's whole engine (buffers included) as a port engine.
fn read_engine(m: &Machine) -> GrainEngine {
    let rec = m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
    decode_grain_engine(
        &m.read_bytes(ENGINE, ENGINE_LEN),
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(|a, n| m.read_bytes(a, n)),
        &m.read_bytes(rec, 2 * RECORD_LEN as usize * 4),
        &m.read_bytes(DELAY_LINES[0], 4 * LINE_LEN),
        &m.read_bytes(DELAY_LINES[1], 4 * LINE_LEN),
    )
}

/// Panics unless the port's modelled engine fields, generator and globals equal the firmware
/// state `fw` (engine bytes, generator bytes, globals), naming the first field that differs.
#[track_caller]
fn assert_engine_eq(
    what: &str,
    call: usize,
    fw: (&[u8], &[u8], &EngineGlobals),
    scratch: &mut GrainEngine,
    port: &GrainEngine,
) {
    decode_grain_engine_into(scratch, fw.0, fw.1, fw.2);
    for ((name, e), (_, a)) in grain_engine_field_bits(scratch)
        .iter()
        .zip(grain_engine_field_bits(port))
    {
        assert_eq!(
            *e, a,
            "{what}, call {call}: field {name}: expected {e:#x}, got {a:#x}"
        );
    }
    assert_eq!(scratch.rng, port.rng, "{what}, call {call}: generator");
}

/// Panics unless the engine bytes the port does not model are the same in `before` and
/// `after` (the firmware wrote nothing the port leaves out).
#[track_caller]
fn assert_unmodelled_unchanged(what: &str, call: usize, before: &[u8], after: &[u8]) {
    for off in 0..ENGINE_LEN {
        if !engine_byte_modelled(off) {
            assert_eq!(
                before[off], after[off],
                "{what}, call {call}: unmodelled engine byte +{off:#x} changed"
            );
        }
    }
}

/// Panics unless the port's record buffer and delay lines hold the firmware's samples at the
/// positions the call wrote (`wp`, `dw` at entry), or the whole lines after a clear.
#[track_caller]
fn assert_buffers_eq(
    what: &str,
    call: usize,
    after: &[(u32, Vec<u8>)],
    rec: u32,
    (wp, dw, cleared): (i32, i32, bool),
    port: &GrainEngine,
) {
    for pos in ring_positions(RECORD_LEN, wp, 16) {
        let l = word(region(after, rec + 4 * pos as u32, 4), 0) as Fr32;
        let r = word(region(after, rec + RECORD_RIGHT + 4 * pos as u32, 4), 0) as Fr32;
        assert_eq!(
            port.record.read(pos),
            (l, r),
            "{what}, call {call}: record sample {pos:#x}"
        );
    }
    let positions: Vec<i32> = if cleared {
        (0..LINE_LEN as i32).collect()
    } else {
        ring_positions(LINE_LEN as i32, dw + 1, 16).collect()
    };
    for (c, line) in DELAY_LINES.into_iter().enumerate() {
        let ours = if c == 0 {
            &port.delay.line_l
        } else {
            &port.delay.line_r
        };
        for &pos in &positions {
            let fw = word(region(after, line + 4 * pos as u32, 4), 0) as Fr32;
            assert_eq!(
                ours[pos as usize], fw,
                "{what}, call {call}: delay line {c} sample {pos:#x}"
            );
        }
    }
}

/// Runs the port on one captured call (decoding its entry state into `port`, whose buffers
/// carry over) and checks the result.
fn check_call(
    r: &CallRecord,
    i: usize,
    rec: u32,
    port: &mut GrainEngine,
    scratch: &mut GrainEngine,
) {
    let before = region(&r.before, ENGINE, ENGINE_LEN);
    let after = region(&r.after, ENGINE, ENGINE_LEN);
    let g = globals(&r.before);
    decode_grain_engine_into(
        port,
        before,
        region(&r.before, RNG_STATE, RNG_STATE_LEN),
        &g,
    );
    let input = read_i32s(region(&r.before, r.args[1], 0x80));
    let clock = word(region(&r.before, CLOCK, 4), 0);
    let wp = port.write_pos;
    let dw = port.delay.write;
    let cleared = port.delay.clear != 0 && port.delay.level == 0;
    let (mut l, mut rr) = ([0; 16], [0; 16]);
    port.process(
        &input[..16].try_into().unwrap(),
        &input[16..].try_into().unwrap(),
        clock,
        &mut l,
        &mut rr,
    );
    assert_eq!((l, rr), (port.out_l, port.out_r), "call {i}: output copy");
    assert_engine_eq(
        "mosaic",
        i,
        (
            after,
            region(&r.after, RNG_STATE, RNG_STATE_LEN),
            &globals(&r.after),
        ),
        scratch,
        port,
    );
    assert_unmodelled_unchanged("mosaic", i, before, after);
    assert_buffers_eq("mosaic", i, &r.after, rec, (wp, dw, cleared), port);
}

/// Every engine process call of MOSAIC A for [`MOSAIC_BLOCKS`] blocks, with the record buffer
/// and delay lines read once at the start and mirrored by the port from then on (only the
/// engine writes them; checked at the end).
#[test]
fn process_matches_firmware_over_mosaic_a() {
    let mut m = mosaic_a_busy();
    let rec = m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
    let mut port = read_engine(&m);
    let mut scratch = GrainEngine::new();
    let (mut seed, mut k) = (0x6E61_7E12u64, 0usize);
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    let mut n = 0;
    for _ in 0..MOSAIC_BLOCKS {
        let records = capture_calls_with(
            &mut m,
            PROCESS,
            2,
            |m, a| process_regions(m, a[1]),
            1,
            || bursts(&mut seed, &mut k),
            usize::MAX,
        )
        .expect("capturing the engine process");
        for r in &records {
            let before = region(&r.before, ENGINE, ENGINE_LEN);
            let after = region(&r.after, ENGINE, ENGINE_LEN);
            let mut add = |c: bool, f| {
                if c {
                    *hits.entry(f).or_default() += 1;
                }
            };
            add(before[ENGINE_DELAY + 0x11C] != 0, "delay on");
            add(word(after, 0x100) as i32 != NO_VOICE, "voice stolen");
            add(word(before, 0x120) != word(before, 0x124), "gain ramp");
            add(
                (word(before, 0x1E0) as i32) < 0x7FFF_FF80,
                "record level ramp",
            );
            add(
                word(before, 0x5FD4) != word(after, 0x5FD4),
                "active count changed",
            );
            add(before[0x5B08] != 0, "onset window change");
            add(before[0x5FD8] != 0, "clear onsets");
            for v in 0..12 {
                let at = 0x1F0 + v * 0x748;
                add(word(before, at + 0x274) == 0, "voice trigger");
                add(before[at + 0x32C] == 1, "onset follow");
                add(
                    word(before, at + 0x35C) != word(before, at + 0x364),
                    "voice gain ramp",
                );
            }
            let st = word(before, ENGINE_DELAY + 4);
            add(st == 0, "delay state 0");
            add(st == 1, "delay state 1");
            add(st == 2, "delay state 2");
            add(st == 3, "delay state 3");
            check_call(r, n, rec, &mut port, &mut scratch);
            n += 1;
        }
    }
    println!("{n} calls\nfeatures {hits:#?}");
    assert!(n >= 64, "{n} calls");
    // Nothing but the engine writes the buffers: the mirrors still match in full.
    let fw = read_engine(&m);
    for pos in 0..RECORD_LEN {
        assert_eq!(
            fw.record.read(pos),
            port.record.read(pos),
            "record sample {pos:#x}"
        );
    }
    assert!(fw.delay.line_l == port.delay.line_l && fw.delay.line_r == port.delay.line_r);
    for f in [
        "delay on",
        "voice trigger",
        "onset follow",
        "voice gain ramp",
    ] {
        let c = hits.get(f).copied().unwrap_or(0);
        assert!(c >= 20, "feature {f:?} reached {c} times");
    }
}

/// A machine for direct calls: a stack in scratch RAM.
fn call_machine(m: Machine) -> Machine {
    let mut m = m;
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The test's own generator (xorshift).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u32) as usize]
    }
}

/// Engine offsets of the fields the modes test sets (re/findings/grain-engine.md §2).
mod off {
    pub const ENABLED: u32 = 0x3D;
    pub const FADE_STEP: u32 = 0x11C;
    pub const GAIN: u32 = 0x120;
    pub const GAIN_TARGET: u32 = 0x124;
    pub const INITIALIZED: u32 = 0x144;
    pub const BUDGET: u32 = 0x190;
    pub const HOLD: u32 = 0x1D8;
    pub const HOLD_UNTIL: u32 = 0x1DC;
    pub const RECORD_LEVEL: u32 = 0x1E0;
    pub const HOLD_SETTLE: u32 = 0x1E8;
    pub const NEXT_INDEX: u32 = 0x1EC;
    pub const PAN_CENTRED: u32 = 0x5950;
    pub const ONSET_POS: u32 = 0x595C;
    pub const ONSET_TIME: u32 = 0x5A5C;
    pub const ONSET_NEXT: u32 = 0x5AFC;
    pub const ONSET_WINDOW: u32 = 0x5B00;
    pub const ONSET_WINDOW_REQ: u32 = 0x5B04;
    pub const ONSET_WINDOW_CHANGED: u32 = 0x5B08;
    pub const CLEAR_ONSETS: u32 = 0x5FD8;
    pub const CLEAR_TRIGGER_TIMES: u32 = 0x5FD9;
    pub const FEEDBACK_FROM: u32 = 0x5FFC;
    pub const FEEDBACK_XFADE: u32 = 0x6008;
    pub const FEEDBACK: u32 = 0x600C;
    /// Delay fields (from the delay at engine+0x5E78).
    pub const D_STATE: u32 = 0x04;
    pub const D_SETTLE: u32 = 0x98;
    pub const D_COUNT: u32 = 0xA0;
    pub const D_XFADE: u32 = 0xA4;
    pub const D_GAIN: u32 = 0xB0;
    pub const D_LEVEL_TARGET: u32 = 0xB4;
    pub const D_CLEAR: u32 = 0xC0;
    pub const D_LEVEL: u32 = 0xF0;
    pub const D_DELAYS: u32 = 0xFC;
    pub const D_TARGETS: u32 = 0x108;
    pub const D_ON: u32 = 0x11C;
    /// Voice fields (from the voice).
    pub const V_ACTIVE: u32 = 0x34D;
    pub const V_TRIGGER_TIME: u32 = 0x27C;
    pub const V_ONSET_FOLLOW: u32 = 0x32C;
    pub const V_ONSET_OFFSET: u32 = 0x330;
    pub const V_ONSET_MODE: u32 = 0x334;
    pub const V_GAIN_LEVEL: u32 = 0x35C;
    pub const V_GAIN_NOW: u32 = 0x364;
}

fn put(m: &mut Machine, field: u32, v: u32) {
    m.write_u32(ENGINE + field, v);
}

fn put8(m: &mut Machine, field: u32, v: u8) {
    m.write_bytes(ENGINE + field, &[v]);
}

/// A 9.31 value at `field` (word, then the high byte).
fn put_acc(m: &mut Machine, field: u32, v: i64) {
    put(m, field, v as u32);
    put8(m, field + 4, (v >> 32) as u8);
}

const ONE: i64 = 1 << 31;

/// Sets up one modes scenario on the machine.
fn perturb(m: &mut Machine, g: &mut Lcg, clock: u32) {
    use off::*;
    let d = ENGINE_DELAY as u32;
    // Hold.
    let hold = g.pick(&[0u8, 0, 0, 1, 1, 2]);
    put8(m, HOLD, hold);
    let near = |g: &mut Lcg| clock.wrapping_add(g.below(4000)).wrapping_sub(2000);
    put(m, HOLD_UNTIL, near(g));
    put(m, HOLD_SETTLE, near(g));
    put(
        m,
        RECORD_LEVEL,
        g.pick(&[
            0,
            0x7FFF_FFFF,
            0x7FFF_FF7F,
            0x7FFF_FF80,
            0x4000_0000,
            0x1234,
        ]),
    );
    // The module switch and the first call.
    put8(m, ENABLED, if g.chance(5) { 0 } else { 1 });
    if g.chance(5) {
        put8(m, INITIALIZED, 0);
        put8(m, NEXT_INDEX, 0);
    }
    // Voice feedback (only with the delay off).
    let delay_on = g.chance(60);
    put8(m, d + D_ON, delay_on as u8);
    if !delay_on && g.chance(70) {
        put(m, FEEDBACK, g.below(0x6CCC_CCCC) + 1);
        for k in 0..3 {
            put(m, FEEDBACK_FROM + 4 * k, g.pick(&[0, 3, 3, 7, 11]));
        }
        put(
            m,
            FEEDBACK_XFADE,
            g.pick(&[0, 0x10, 0x7FFF_FFFF, 0x7FFF_FFF0, 0x4000_0000]),
        );
        put(m, PAN_CENTRED, g.below(2));
    } else {
        put(m, FEEDBACK, if g.chance(10) { 0x8000_0000 } else { 0 });
    }
    // The delay's state machine, clear and cross-fade.
    if g.chance(50) {
        put(m, d + D_STATE, g.below(5));
        put_acc(
            m,
            d + D_SETTLE,
            g.pick(&[ONE, 0, 0x10_0000, -0x10_0000, ONE - 0x10_0000, ONE + 5]),
        );
        put(m, d + D_COUNT, g.pick(&[0, 249, 250, 251, 7]));
        put_acc(
            m,
            d + D_XFADE,
            g.pick(&[0, ONE, ONE - 0x100_0000, 0x4000_0000, ONE + 1]),
        );
        let dl = g.below(0x7FF0) as i32;
        put(m, d + D_DELAYS, dl as u32);
        put(m, d + D_DELAYS + 4, g.below(0x7FF0));
        put(
            m,
            d + D_TARGETS,
            if g.chance(50) {
                dl as u32
            } else {
                g.below(0x7FF0)
            },
        );
        put(m, d + D_TARGETS + 4, g.below(0x7FF0));
        put(m, d + D_GAIN, g.next() >> 1);
        let r = g.next() >> 1;
        put(m, d + D_LEVEL, g.pick(&[0, 0x7FFF_FFFF, 0x30_0000, r]));
        let r = g.next() >> 1;
        put(m, d + D_LEVEL_TARGET, g.pick(&[0, 0x7FFF_FFFF, r]));
        put8(m, d + D_CLEAR, g.chance(20) as u8);
    }
    // Onsets: modes, window, clears.
    put(m, ONSET_NEXT, g.below(32));
    for s in 0..32 {
        if g.chance(10) {
            let pos = if g.chance(10) {
                0x18_0001
            } else {
                g.below(RECORD_LEN as u32)
            };
            put(m, ONSET_POS + 4 * s, pos);
            put(m, ONSET_TIME + 4 * s, clock.wrapping_sub(g.below(200_000)));
        }
    }
    put(m, ONSET_WINDOW, g.pick(&[0x18_0000, 1000, 50_000, 150_000]));
    if g.chance(10) {
        put(m, ONSET_WINDOW_REQ, g.pick(&[0x18_0000, 2000, 40_000]));
        put8(m, ONSET_WINDOW_CHANGED, 1);
    }
    put8(m, CLEAR_ONSETS, g.chance(5) as u8);
    put8(m, CLEAR_TRIGGER_TIMES, g.chance(5) as u8);
    for k in 0..12u32 {
        let v = 0x1F0 + 0x748 * k;
        if g.chance(30) {
            put8(m, v + V_ONSET_FOLLOW, g.pick(&[0, 1, 1, 2]));
            let mode = g.below(8);
            put(m, v + V_ONSET_MODE, mode);
            put(
                m,
                v + V_ONSET_OFFSET,
                g.below(if mode == 2 { 31 } else { 32 }),
            );
        }
        if g.chance(10) {
            put(m, v + V_GAIN_NOW, g.next() >> 1);
            let r = g.next() >> 1;
            put(m, v + V_GAIN_LEVEL, g.pick(&[0, 0x7FFF_FFFF, r]));
        }
        if g.chance(20) {
            put(m, v + V_TRIGGER_TIME, clock.wrapping_sub(g.below(100_000)));
        }
        if g.chance(3) {
            put8(m, v + V_ACTIVE, 1);
        }
    }
    // Stealing and the engine gain.
    put(m, BUDGET, if g.chance(30) { g.below(4) } else { 13 });
    if g.chance(30) {
        let r = g.next() >> 1;
        put(m, GAIN, g.pick(&[0, 0x7FFF_FFFF, r, 0x7FFF_0000]));
        let r = g.next() >> 1;
        put(m, GAIN_TARGET, g.pick(&[0, 0x7FFF_FFFF, r]));
        let r = g.below(0x100_0000);
        put(m, FADE_STEP, g.pick(&[0x51_EB85, 0x7FFF_FFFF, r]));
    }
}

/// The engine bytes the first call writes that the port does not model: the buffer pointers
/// copied to engine+0x148..+0x17C and to every voice's +0x368.
fn first_call_pointer(off: usize) -> bool {
    (0x148..0x17C).contains(&off)
        || (0x1F0..0x1F0 + 12 * 0x748).contains(&off)
            && (0x368..0x36C).contains(&((off - 0x1F0) % 0x748))
}

/// Direct calls of the process, each on the engine as the last call left it with fields set
/// to reach the paths MOSAIC A does not (each path at least 20 times).
#[test]
fn process_matches_firmware_over_modes() {
    let mut m = mosaic_a_busy();
    let (mut seed, mut k) = (0x5EED_0012u64, 0usize);
    for _ in 0..400 {
        bfin_emu::audio::process_block(&mut m, &bursts(&mut seed, &mut k)).unwrap();
    }
    let mut m = call_machine(m);
    let rec = m.read_u32(ENGINE + ENGINE_RECORD_PTR as u32);
    let input = SCRATCH + 0x8000;
    let mut port = read_engine(&m);
    let mut scratch = GrainEngine::new();
    let mut g = Lcg(0x1357_9BDF_2468_ACE0);
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    let mut clock = m.read_u32(CLOCK);
    for i in 0..3_000 {
        clock = if g.chance(3) {
            g.pick(&[50_000, 96_000, 96_001])
        } else {
            clock + 16
        };
        m.write_u32(CLOCK, clock);
        perturb(&mut m, &mut g, clock);
        let noise: Vec<u8> = (0..32)
            .flat_map(|_| ((g.next() as i32) >> 1).to_le_bytes())
            .collect();
        m.write_bytes(input, &noise);
        let rs = process_regions(&m, input);
        let before: Vec<(u32, Vec<u8>)> = rs
            .iter()
            .map(|&(a, n)| (a, m.read_bytes(a, n as usize)))
            .collect();
        m.call(PROCESS, &[ENGINE, input], CALL_BUDGET)
            .unwrap_or_else(|e| panic!("scenario {i}: {e}"));
        let after: Vec<(u32, Vec<u8>)> = rs
            .iter()
            .map(|&(a, n)| (a, m.read_bytes(a, n as usize)))
            .collect();
        let r = CallRecord {
            args: vec![ENGINE, input],
            before,
            after,
        };
        let eb = region(&r.before, ENGINE, ENGINE_LEN);
        let ea = region(&r.after, ENGINE, ENGINE_LEN);
        let mut add = |c: bool, f| {
            if c {
                *hits.entry(f).or_default() += 1;
            }
        };
        let d = ENGINE_DELAY;
        let enabled = eb[0x3D] != 0;
        let initialized = eb[0x144] != 0;
        let runs = enabled && initialized;
        add(!enabled, "disabled");
        add(enabled && !initialized, "first call");
        add(
            runs && eb[0x1D8] == 1 && clock < word(eb, 0x1DC),
            "frozen, mixing",
        );
        add(
            runs && eb[0x1D8] == 1 && clock >= word(eb, 0x1DC),
            "frozen, held",
        );
        add(
            runs && eb[0x1D8] == 1 && word(eb, 0x1E8) < clock && clock < word(eb, 0x1DC),
            "frozen, fading",
        );
        add(runs && eb[0x1D8] == 2, "hold 2");
        add(
            runs && eb[0x1D8] == 0 && (word(eb, 0x1E0) as i32) < 0x7FFF_FF80,
            "record level smoothing",
        );
        let fb = runs && (word(eb, 0x600C) as i32) > 0 && eb[d + 0x11C] == 0;
        add(fb, "feedback");
        add(
            fb && word(eb, 0x6000) != word(eb, 0x6004),
            "feedback fading out",
        );
        add(
            fb && word(eb, 0x6000) == word(eb, 0x6004) && word(eb, 0x5FFC) != word(eb, 0x6004),
            "feedback fading in",
        );
        add(fb && word(eb, 0x5950) != 0, "feedback uncrossed");
        add(word(ea, 0x100) as i32 != NO_VOICE, "voice stolen");
        add(word(eb, 0x120) < word(eb, 0x124), "gain up");
        add(word(eb, 0x120) > word(eb, 0x124), "gain down");
        add(eb[0x5B08] != 0, "onset window change");
        add(eb[0x5FD8] != 0 && eb[0x1D8] == 0, "clear onsets");
        add(eb[0x5FD9] != 0, "clear trigger times");
        for v in 0..12 {
            let at = 0x1F0 + v * 0x748;
            if eb[at + 0x32C] == 1 {
                add(
                    true,
                    [
                        "onset mode 0",
                        "onset mode 1",
                        "onset mode 2",
                        "onset mode 3",
                        "onset mode 4",
                        "onset mode 5",
                        "onset mode 6",
                        "onset mode 7",
                    ][word(eb, at + 0x334).min(7) as usize],
                );
            }
        }
        let on = runs && eb[d + 0x11C] != 0;
        let st = word(eb, d + 4);
        add(
            on && st == 0 && eb[d + 0x9C] & 0x80 == 0,
            "delay settling down",
        );
        add(
            on && st == 0 && word(ea, d + 4) == 1,
            "delay cross-fade starts",
        );
        add(
            on && st == 1 && word(ea, d + 4) == 2,
            "delay cross-fade ends",
        );
        add(on && st == 2 && word(ea, d + 4) == 3, "delay settled");
        add(on && st == 3 && word(ea, d + 4) == 0, "delay time change");
        add(on && st == 4, "delay state 4");
        add(
            on && eb[d + 0xC0] != 0 && word(eb, d + 0xF0) == 0,
            "delay clear",
        );
        // Decode, run, compare.
        let g0 = globals(&r.before);
        decode_grain_engine_into(
            &mut port,
            eb,
            region(&r.before, RNG_STATE, RNG_STATE_LEN),
            &g0,
        );
        let wp = port.write_pos;
        let dw = port.delay.write;
        let cleared = port.delay.clear != 0 && port.delay.level == 0;
        let x = read_i32s(region(&r.before, input, 0x80));
        let (mut l, mut rr) = ([0; 16], [0; 16]);
        port.process(
            &x[..16].try_into().unwrap(),
            &x[16..].try_into().unwrap(),
            clock,
            &mut l,
            &mut rr,
        );
        assert_engine_eq(
            "modes",
            i,
            (
                ea,
                region(&r.after, RNG_STATE, RNG_STATE_LEN),
                &globals(&r.after),
            ),
            &mut scratch,
            &port,
        );
        for o in 0..ENGINE_LEN {
            if !engine_byte_modelled(o) && !(enabled && !initialized && first_call_pointer(o)) {
                assert_eq!(
                    eb[o], ea[o],
                    "modes, call {i}: unmodelled engine byte +{o:#x} changed"
                );
            }
        }
        assert_buffers_eq("modes", i, &r.after, rec, (wp, dw, cleared), &port);
    }
    println!("features {hits:#?}");
    for f in [
        "disabled",
        "first call",
        "frozen, mixing",
        "frozen, held",
        "frozen, fading",
        "hold 2",
        "record level smoothing",
        "feedback",
        "feedback fading out",
        "feedback fading in",
        "feedback uncrossed",
        "voice stolen",
        "gain up",
        "gain down",
        "onset window change",
        "clear onsets",
        "clear trigger times",
        "onset mode 0",
        "onset mode 1",
        "onset mode 2",
        "onset mode 3",
        "onset mode 4",
        "onset mode 5",
        "onset mode 7",
        "delay settling down",
        "delay cross-fade starts",
        "delay cross-fade ends",
        "delay settled",
        "delay time change",
        "delay state 4",
        "delay clear",
    ] {
        let c = hits.get(f).copied().unwrap_or(0);
        assert!(c >= 20, "feature {f:?} reached {c} times");
    }
}

const RESET: u32 = 0x080B_F916;
const SET_TEMPO_FREE_ALL: u32 = 0x080B_B3E8;
const SET_TRIGGER_MODE_ALL: u32 = 0x080B_EFDE;
const SET_INTERVAL_MODE_ALL: u32 = 0x080B_C1DC;
const SET_INTERVAL_ALL: u32 = 0x080B_B440;
const SET_FILTER_ON_ALL: u32 = 0x080B_B86E;
const SET_SYNC_DIVISION_ALL: u32 = 0x080B_F6F6;
const SET_LEVEL: u32 = 0x080B_A43A;
const SET_PAN_CENTRED_ALL: u32 = 0x080B_A484;
const SET_SPEED_MODE_ALL: u32 = 0x080B_B338;
const SET_FRAC_RATE_ALL: u32 = 0x080B_BC96;
const SPEED_MODE: u32 = 0x080B_B356;
const ONSET_CLOSENESS: u32 = 0x080B_7D3A;
const SET_DELAY_FEEDBACK: u32 = 0x080B_B036;
const LAUNCH_GRAIN: u32 = 0x080B_E45E;
const SET_VOICE_GAIN: u32 = 0x080B_C2F0;
const SET_VOICE_CUTOFF: u32 = 0x080B_B8C4;
const SET_DIRECTION_ALL: u32 = 0x080B_B390;
const SET_SPEED_MODE: u32 = 0x080B_B31A;
const SET_DELAY_LEVEL: u32 = 0x080B_A6F6;
const COUNT_ACTIVE: u32 = 0x080B_7C20;
const SET_ONSET_WINDOW: u32 = 0x080B_79D2;
const SET_DELAY_TIMES: u32 = 0x11A0_69E0;
const RECORD_ONSET: u32 = 0x080B_A4A8;
const SET_ONSET_LAG: u32 = 0x080B_B6BA;
const SET_FADE: u32 = 0x080B_79B0;
const RELEASE_VOICE: u32 = 0x080B_A582;
const RELEASE_ALL: u32 = 0x080B_A5FC;
const RELEASE_VOICE_NOW: u32 = 0x080B_A556;
const SET_FEEDBACK: u32 = 0x080B_F892;
const VOICE0: u32 = ENGINE + 0x1F0;
const VOICE_STRIDE: u32 = 0x748;

/// The setter sweep of the port protocol: every CC value as x/127, plus 0.25, 0.5 and 0.75.
fn sweep() -> Vec<f32> {
    let mut xs: Vec<f32> = (0..=127).map(|c| c as f32 / 127.0).collect();
    xs.extend([0.25, 0.5, 0.75]);
    xs
}

fn bits(x: f32) -> u32 {
    x.to_bits()
}

/// Calls setter `func` with `args` on the machine and `apply` on the port (decoded from the
/// machine first), then compares the engine, generator and globals, the unmodelled engine
/// bytes and, when `apply` returns one, the return value (R0).
#[allow(clippy::too_many_arguments)]
fn check_setter(
    m: &mut Machine,
    port: &mut GrainEngine,
    scratch: &mut GrainEngine,
    what: &str,
    i: usize,
    func: u32,
    args: &[u32],
    apply: impl FnOnce(&mut GrainEngine, u32) -> Option<u32>,
) {
    let before = m.read_bytes(ENGINE, ENGINE_LEN);
    decode_grain_engine_into(
        port,
        &before,
        &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
        &decode_engine_globals(|a, n| m.read_bytes(a, n)),
    );
    let clock = m.read_u32(CLOCK);
    let r0 = m
        .call(func, args, CALL_BUDGET)
        .unwrap_or_else(|e| panic!("{what} {i}: {e}"));
    let ret = apply(port, clock);
    let after = m.read_bytes(ENGINE, ENGINE_LEN);
    assert_engine_eq(
        what,
        i,
        (
            &after,
            &m.read_bytes(RNG_STATE, RNG_STATE_LEN),
            &decode_engine_globals(|a, n| m.read_bytes(a, n)),
        ),
        scratch,
        port,
    );
    for off in 0..ENGINE_LEN {
        if !engine_byte_modelled(off) && !filter_clock(off) {
            assert_eq!(
                before[off], after[off],
                "{what}, call {i}: unmodelled engine byte +{off:#x} changed"
            );
        }
    }
    if let Some(v) = ret {
        assert_eq!(r0, v, "{what} {i}: return value");
    }
}

/// A voice filter's +0x00 word: the clock of its last cutoff change, which the cutoff setter
/// writes and nothing reads (not modelled, re/findings/chain-lowpass.md §4).
fn filter_clock(off: usize) -> bool {
    (0x1F0..0x1F0 + 12 * 0x748).contains(&off) && ((off - 0x1F0) % 0x748).wrapping_sub(0x4EC) < 4
}

/// A MOSAIC A machine after some busy blocks (voices playing), ready for direct calls.
fn setter_machine() -> Machine {
    let mut m = mosaic_a_busy();
    let (mut seed, mut k) = (0x5E77_E125u64, 0usize);
    for _ in 0..300 {
        bfin_emu::audio::process_block(&mut m, &bursts(&mut seed, &mut k)).unwrap();
    }
    call_machine(m)
}

/// The reset and the engine-wide setters of the MOSAIC apply callbacks, with the values the
/// callbacks use and sweeps around them.
#[test]
fn engine_setters_match_firmware() {
    let mut m = setter_machine();
    let mut port = GrainEngine::new();
    let mut scratch = GrainEngine::new();
    let mut g = Lcg(0xACE0_1357_2468_9BDF);
    let mut n = 0;
    let mut call = |m: &mut Machine,
                    what: &str,
                    func: u32,
                    args: &[u32],
                    apply: &dyn Fn(&mut GrainEngine, u32) -> Option<u32>| {
        check_setter(m, &mut port, &mut scratch, what, n, func, args, apply);
        n += 1;
    };
    // The MOSAIC A apply's sequence (0x8C048D94), then B-D's shared part (0x8C049134).
    for level in [0.6f32, 0.9] {
        let c = m.read_u32(CLOCK);
        call(&mut m, "reset", RESET, &[ENGINE], &|e, c| {
            e.reset_defaults(c);
            None
        });
        call(
            &mut m,
            "tempo free",
            SET_TEMPO_FREE_ALL,
            &[ENGINE, 1],
            &|e, _| {
                e.set_tempo_free_all(1);
                None
            },
        );
        call(
            &mut m,
            "trigger mode",
            SET_TRIGGER_MODE_ALL,
            &[ENGINE, 1],
            &|e, _| {
                e.set_trigger_mode_all(1);
                None
            },
        );
        call(
            &mut m,
            "interval mode",
            SET_INTERVAL_MODE_ALL,
            &[ENGINE, 4],
            &|e, _| {
                e.set_interval_mode_all(4);
                None
            },
        );
        call(
            &mut m,
            "interval",
            SET_INTERVAL_ALL,
            &[ENGINE, 0],
            &|e, _| {
                e.set_interval_all(0);
                None
            },
        );
        call(
            &mut m,
            "filter on",
            SET_FILTER_ON_ALL,
            &[ENGINE, 1],
            &|e, _| {
                e.set_filter_on_all(1);
                None
            },
        );
        call(
            &mut m,
            "sync division",
            SET_SYNC_DIVISION_ALL,
            &[ENGINE, 6],
            &|e, _| {
                e.set_sync_division_all(6);
                None
            },
        );
        for k in 0..12 {
            call(
                &mut m,
                "level",
                SET_LEVEL,
                &[VOICE0 + VOICE_STRIDE * k, bits(level)],
                &|e, _| {
                    e.voices[k as usize].set_level(level);
                    None
                },
            );
        }
        call(
            &mut m,
            "pan centred",
            SET_PAN_CENTRED_ALL,
            &[ENGINE, 0],
            &|e, _| {
                e.set_pan_centred_all(0);
                None
            },
        );
        call(
            &mut m,
            "speed mode",
            SET_SPEED_MODE_ALL,
            &[ENGINE, 0],
            &|e, _| {
                e.set_speed_mode_all(0);
                None
            },
        );
        call(
            &mut m,
            "frac rate",
            SET_FRAC_RATE_ALL,
            &[ENGINE, 0],
            &|e, _| {
                e.set_frac_rate_all(0);
                None
            },
        );
        let _ = c;
    }
    // Resets from varied states.
    for _ in 0..20 {
        for k in 0..12u32 {
            let v = 0x1F0 + VOICE_STRIDE * k;
            put8(&mut m, v + 0x1F8, g.below(2) as u8); // random length on
            put(&mut m, v + 0x190, g.below(8)); // division
            put8(&mut m, v + 0x3C, g.below(2) as u8); // crusher
        }
        put(&mut m, 0x108, g.below(12)); // length voice
        let r = g.next();
        put(&mut m, 0x1A0, bits(1200.0 + (r % 200_000) as f32));
        call(&mut m, "reset", RESET, &[ENGINE], &|e, c| {
            e.reset_defaults(c);
            None
        });
    }
    // Sweeps.
    for x in 0..3 {
        call(
            &mut m,
            "tempo free",
            SET_TEMPO_FREE_ALL,
            &[ENGINE, x],
            &|e, _| {
                e.set_tempo_free_all(x);
                None
            },
        );
        call(
            &mut m,
            "direction",
            SET_DIRECTION_ALL,
            &[ENGINE, x],
            &|e, _| {
                e.set_direction_all(x);
                None
            },
        );
        call(
            &mut m,
            "pan centred",
            SET_PAN_CENTRED_ALL,
            &[ENGINE, x],
            &|e, _| {
                e.set_pan_centred_all(x as i32);
                None
            },
        );
        call(
            &mut m,
            "filter on",
            SET_FILTER_ON_ALL,
            &[ENGINE, x],
            &|e, _| {
                e.set_filter_on_all(x as u8);
                None
            },
        );
        call(
            &mut m,
            "frac rate",
            SET_FRAC_RATE_ALL,
            &[ENGINE, x],
            &|e, _| {
                e.set_frac_rate_all(x as u8);
                None
            },
        );
    }
    for md in 0..6 {
        call(
            &mut m,
            "trigger mode",
            SET_TRIGGER_MODE_ALL,
            &[ENGINE, md],
            &|e, _| {
                e.set_trigger_mode_all(md);
                None
            },
        );
        call(
            &mut m,
            "speed mode",
            SET_SPEED_MODE_ALL,
            &[ENGINE, md],
            &|e, _| {
                e.set_speed_mode_all(md);
                None
            },
        );
    }
    for lag in [0u32, 1, 3, 7, 200, 255, 0x1_0005] {
        call(
            &mut m,
            "onset lag",
            SET_ONSET_LAG,
            &[ENGINE, lag],
            &|e, _| {
                e.set_onset_lag(lag as u8);
                None
            },
        );
    }
    for md in 0..9 {
        call(
            &mut m,
            "interval mode",
            SET_INTERVAL_MODE_ALL,
            &[ENGINE, md],
            &|e, _| {
                e.set_interval_mode_all(md);
                None
            },
        );
        for x in [0i32, 1, 299, 1000, 48_000, 0x18_0000, 0x10_0000, -5, 77_777] {
            for k in 0..12u32 {
                let v = 0x1F0 + VOICE_STRIDE * k;
                put(&mut m, v + 0x1D0, g.below(14)); // clock division
                put(&mut m, v + 0x1D4, g.below(4)); // clock multiplier
            }
            call(
                &mut m,
                "interval",
                SET_INTERVAL_ALL,
                &[ENGINE, x as u32],
                &|e, _| {
                    e.set_interval_all(x);
                    None
                },
            );
        }
    }
    for div in 0..13u32 {
        for k in 0..12u32 {
            put(&mut m, 0x1F0 + VOICE_STRIDE * k + 0x280, g.below(2));
        }
        call(
            &mut m,
            "sync division",
            SET_SYNC_DIVISION_ALL,
            &[ENGINE, div],
            &|e, _| {
                e.set_sync_division_all(div as u8);
                None
            },
        );
    }
    for (j, x) in sweep().into_iter().enumerate() {
        let k = (j % 12) as u32;
        let v = VOICE0 + VOICE_STRIDE * k;
        call(&mut m, "level", SET_LEVEL, &[v, bits(x)], &|e, _| {
            e.voices[k as usize].set_level(x);
            None
        });
        call(
            &mut m,
            "voice gain",
            SET_VOICE_GAIN,
            &[ENGINE, k + (j as u32 % 3), bits(x)],
            &|e, _| {
                e.set_voice_gain((k + (j as u32 % 3)) as i32, x);
                None
            },
        );
        call(
            &mut m,
            "voice cutoff",
            SET_VOICE_CUTOFF,
            &[ENGINE, k, bits(x)],
            &|e, _| {
                e.set_voice_cutoff(k as usize, x);
                None
            },
        );
        call(
            &mut m,
            "feedback",
            SET_FEEDBACK,
            &[ENGINE, bits(x)],
            &|e, _| {
                e.set_feedback(x);
                None
            },
        );
        let c = if j % 4 == 0 {
            50_000
        } else {
            m.read_u32(CLOCK) | 0x10_0000
        };
        m.write_u32(CLOCK, c);
        call(
            &mut m,
            "delay feedback",
            SET_DELAY_FEEDBACK,
            &[ENGINE, bits(x)],
            &|e, c| {
                e.set_delay_feedback(x, c);
                None
            },
        );
        call(
            &mut m,
            "delay level",
            SET_DELAY_LEVEL,
            &[ENGINE, bits(x)],
            &|e, c| {
                e.set_delay_level(x, c);
                None
            },
        );
        let ms = x * 700.0;
        call(
            &mut m,
            "delay times",
            SET_DELAY_TIMES,
            &[
                ENGINE + ENGINE_DELAY as u32,
                bits(ms),
                bits(ms * 0.5 + 14.0),
            ],
            &|e, _| {
                e.delay.set_times(ms, ms * 0.5 + 14.0);
                None
            },
        );
        let t = 1.0 + x * 500.0;
        call(
            &mut m,
            "release voice",
            RELEASE_VOICE,
            &[ENGINE, k + 1, bits(t)],
            &|e, _| {
                e.release_voice((k + 1) as i32, t);
                None
            },
        );
        call(
            &mut m,
            "fade",
            SET_FADE,
            &[ENGINE, j as u32 % 2, (x * 1e6) as u32],
            &|e, _| {
                e.set_fade(j % 2 == 1, (x * 1e6) as i32);
                None
            },
        );
    }
    for x in [1.0f32, 0.9, 1.1, 2.0, 1e-3] {
        call(
            &mut m,
            "feedback",
            SET_FEEDBACK,
            &[ENGINE, bits(x)],
            &|e, _| {
                e.set_feedback(x);
                None
            },
        );
    }
    for t in [400.0f32, 500.0, 1.0] {
        call(
            &mut m,
            "release all",
            RELEASE_ALL,
            &[ENGINE, bits(t)],
            &|e, _| {
                e.release_all(t);
                None
            },
        );
    }
    for i in [0u32, 5, 11, 12, 0x472] {
        call(
            &mut m,
            "release now",
            RELEASE_VOICE_NOW,
            &[ENGINE, i],
            &|e, _| {
                e.release_voice_now(i as i32);
                None
            },
        );
    }
    for w in [0x18_0000u32, 0x18_0000, 1000, 48_000, 0] {
        call(
            &mut m,
            "onset window",
            SET_ONSET_WINDOW,
            &[ENGINE, w],
            &|e, c| {
                e.set_onset_window(w, c);
                None
            },
        );
    }
    println!("{n} setter calls");
}

/// The step function's per-voice setters and getters, the onset record and the active-voice
/// count.
#[test]
fn voice_setters_and_getters_match_firmware() {
    let mut m = setter_machine();
    let mut port = GrainEngine::new();
    let mut scratch = GrainEngine::new();
    let mut g = Lcg(0x2468_ACE0_1357_9BDF);
    let mut n = 0;
    let mut call = |m: &mut Machine,
                    what: &str,
                    func: u32,
                    args: &[u32],
                    apply: &dyn Fn(&mut GrainEngine, u32) -> Option<u32>| {
        check_setter(m, &mut port, &mut scratch, what, n, func, args, apply);
        n += 1;
    };
    for j in 0..400u32 {
        let k = j % 12;
        let v = 0x1F0 + VOICE_STRIDE * k;
        // Random voice and onset state.
        put(&mut m, v + 0x380, g.below(6)); // latched speed
        put8(&mut m, v + 0x34D, g.below(2) as u8); // active
        put8(&mut m, v + 0x278, if g.chance(10) { 1 } else { 0 }); // live path
        put(&mut m, v + 0x438, g.below(32)); // onset slot
        put(&mut m, 0x18C, g.pick(&[12, 12, 0, 5, 13]));
        put(&mut m, 0x5B00, g.pick(&[0x18_0000, 1000, 40_000]));
        let slot = g.below(32);
        let r = g.below(60_000);
        put(&mut m, 0x59DC + 4 * slot, g.pick(&[0x18_0001, r, 0]));
        put8(&mut m, 0x1D8, g.pick(&[0, 0, 1, 2]));
        let c = m.read_u32(CLOCK);
        put(
            &mut m,
            0x1E8,
            c.wrapping_add(g.below(2000)).wrapping_sub(1000),
        );
        put(&mut m, 0x5AFC, g.below(32));
        call(&mut m, "speed mode", SPEED_MODE, &[ENGINE, k], &|e, _| {
            Some(e.speed_mode(k as usize))
        });
        call(
            &mut m,
            "set speed mode",
            SET_SPEED_MODE,
            &[ENGINE, k, j % 6],
            &|e, _| {
                e.set_speed_mode(k as usize, j % 6);
                None
            },
        );
        call(
            &mut m,
            "onset closeness",
            ONSET_CLOSENESS,
            &[ENGINE, k],
            &|e, _| Some(e.onset_closeness(k as usize).to_bits()),
        );
        call(&mut m, "count active", COUNT_ACTIVE, &[ENGINE], &|e, _| {
            Some(e.count_active() as u32)
        });
        call(&mut m, "record onset", RECORD_ONSET, &[ENGINE], &|e, c| {
            Some(e.record_onset(c) as u32)
        });
    }
    println!("{n} calls");
}

/// The grain launcher FUN_080BE45E with MOSAIC's arguments (its three call sites in the step
/// function) and variations reaching every branch.
#[test]
fn launch_grain_matches_firmware() {
    use mc_dsp::voice::LaunchArgs;
    let mut m = setter_machine();
    let mut port = GrainEngine::new();
    let mut scratch = GrainEngine::new();
    let mut g = Lcg(0x9BDF_1357_ACE0_2468);
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    for i in 0..3_000 {
        let c = m.read_u32(CLOCK).wrapping_add(g.below(5000));
        m.write_u32(CLOCK, c);
        // Idle some voices, vary their speeds, the budget and the onsets.
        for k in 0..12u32 {
            let v = 0x1F0 + VOICE_STRIDE * k;
            if g.chance(30) {
                put8(&mut m, v + 0x34D, 0);
                put(&mut m, v + 0x274, 4);
            } else if g.chance(20) {
                put8(&mut m, v + 0x34D, 1);
            }
            put(&mut m, v + 0x380, g.pick(&[0, 0, 1, 2, 3, 4]));
        }
        put(&mut m, 0x190, g.pick(&[13, 11, 9, 5, 3, 0]));
        put(&mut m, 0x5B10, g.below(32));
        put8(&mut m, 0x5ADC + g.below(32), g.below(2) as u8);
        put(
            &mut m,
            0x5958,
            c.wrapping_add(g.below(2000)).wrapping_sub(1000),
        );
        put(&mut m, 0x5FD4, g.below(12));
        let l = g.below(5);
        let lp = 0x5C40 + 0x70 * l;
        if g.chance(30) {
            put(&mut m, lp, g.pick(&[0, 1, 5]));
            put(&mut m, lp + 4, c.wrapping_sub(g.below(30_000)));
            put(&mut m, lp + 0xC, g.below(20_000));
        }
        let len = g.pick(&[3000.0f32, 6000.0, 12_000.0, 24_000.0, 1500.5]);
        if g.chance(50) {
            put(&mut m, lp + 0x2C, bits(len));
        }
        let a = LaunchArgs {
            interval_scale: g.pick(&[0.0f32, 2400.0, 9600.5, 48_000.0]),
            len_alt: g.pick(&[1000.0f32, 5000.0, 20_000.0]),
            window: g.pick(&[0, 1, 4, 10]),
            first_voice: g.pick(&[0, 0, 2]),
            end_voice: g.pick(&[10, 10, 12, 6]),
            len,
            onset: g.pick(&[1, 1, 0, 12_345]),
            interval_mult: g.pick(&[1.0f32, 0.5, 1.5, 1.2]),
            gain: g.pick(&[1.0f32, 1.2, 0.5, 0.9]),
            follow_onsets: g.pick(&[1, 1, 0]),
            lag: g.pick(&[0, 2, 4, 0x103]),
            random_len: g.pick(&[0.0f32, 0.0, 0.5, 0.9]),
            copy_speed: g.pick(&[0.0f32, 0.05, 0.5]),
            forced: g.pick(&[0, 0, 1]),
        };
        let args = [
            ENGINE,
            bits(a.interval_scale),
            bits(a.len_alt),
            0,
            a.window,
            a.first_voice as u32,
            a.end_voice as u32,
            bits(a.len),
            a.onset as u32,
            bits(a.interval_mult),
            bits(a.gain),
            ENGINE + lp,
            0,
            a.follow_onsets as u32,
            0,
            a.lag,
            bits(a.random_len),
            bits(a.copy_speed),
            a.forced as u32,
        ];
        let before = m.read_bytes(ENGINE, ENGINE_LEN);
        let mut launched = false;
        check_setter(
            &mut m,
            &mut port,
            &mut scratch,
            "launch",
            i,
            LAUNCH_GRAIN,
            &args,
            |e, c| {
                launched = e.launch_grain(l as usize, &a, c);
                Some(launched as u32)
            },
        );
        let mut add = |cnd: bool, f| {
            if cnd {
                *hits.entry(f).or_default() += 1;
            }
        };
        add(launched, "launched");
        add(!launched, "not launched");
        add(launched && a.forced != 0, "forced");
        add(launched && a.random_len > 0.4, "random length");
        add(launched && a.follow_onsets == 0, "no onset follow");
        add(
            launched && a.onset != 1 && a.follow_onsets != 0,
            "fixed start",
        );
        add(launched && a.gain < 1.0, "gain");
        let after = m.read_bytes(ENGINE, ENGINE_LEN);
        let lv = word(&after, lp as usize + 0x14);
        if launched {
            let st = word(&after, 0x1F0 + 0x748 * lv as usize + 0x274);
            add(st == 0, "started pending");
            add(
                word(&before, 0x1F0 + 0x748 * lv as usize + 0x380) == 2,
                "4x length",
            );
            add(
                word(&before, 0x1F0 + 0x748 * lv as usize + 0x380) == 1,
                "2x length",
            );
        }
    }
    println!("features {hits:#?}");
    for f in [
        "launched",
        "not launched",
        "forced",
        "random length",
        "no onset follow",
        "fixed start",
        "gain",
        "started pending",
        "4x length",
        "2x length",
    ] {
        let c = hits.get(f).copied().unwrap_or(0);
        assert!(c >= 20, "feature {f:?} reached {c} times");
    }
}

const CONSTRUCTOR: u32 = 0x080B_FB52;

/// `GrainEngine::new()` is the state the constructor FUN_080BFB52 leaves on zeroed memory.
#[test]
fn new_matches_constructor() {
    let mut m = call_machine(mosaic_a());
    m.write_bytes(ENGINE, &vec![0; ENGINE_LEN]);
    m.call(CONSTRUCTOR, &[ENGINE], CALL_BUDGET).unwrap();
    let mut expected = GrainEngine::new();
    let g = decode_engine_globals(|a, n| m.read_bytes(a, n));
    let rng = m.read_bytes(RNG_STATE, RNG_STATE_LEN);
    decode_grain_engine_into(&mut expected, &m.read_bytes(ENGINE, ENGINE_LEN), &rng, &g);
    let mut port = GrainEngine::new();
    // The constructor writes neither the generator nor the globals.
    port.rng = expected.rng.clone();
    port.release_step = g.release_step;
    port.hold_clock = g.hold_clock;
    port.delay.fb_l = g.delay_feedback[0];
    port.delay.fb_r = g.delay_feedback[1];
    for ((name, e), (_, a)) in grain_engine_field_bits(&expected)
        .iter()
        .zip(grain_engine_field_bits(&port))
    {
        assert_eq!(
            *e, a,
            "constructor: field {name}: expected {e:#x}, got {a:#x}"
        );
    }
}

/// The delay's 9.31 constants (0x11B00880..0x11B008D0) and the voices' rate reset value
/// (0x11B00C88) hold the values the port writes as constants.
#[test]
fn constants_match_firmware() {
    use mc_dsp::voice::delay::{ONE, SETTLE_STEP, XFADE_STEP};
    let m = mosaic_a();
    let acc = |a: u32| (m.read_u32(a) as i64) | ((m.read_u32(a + 4) as u8 as i8 as i64) << 32);
    assert_eq!(acc(0x11B0_0880), -SETTLE_STEP);
    assert_eq!(acc(0x11B0_0890), SETTLE_STEP);
    assert_eq!(acc(0x11B0_08B0), XFADE_STEP);
    for a in [
        0x11B0_0888,
        0x11B0_0898,
        0x11B0_08A0,
        0x11B0_08A8,
        0x11B0_08B8,
        0x11B0_08C0,
        0x11B0_08C8,
        0x11B0_08D0,
        0x11B0_0C88,
    ] {
        assert_eq!(acc(a), ONE, "{a:#x}");
    }
}

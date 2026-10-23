//! The grain voice's render FUN_080b93dc (`Voice::render`, re/findings/voice-render.md) against
//! the firmware:
//! - real calls from MOSAIC A blocks (Activity and Time at maximum, bursts of noise), with the
//!   record-buffer windows each call reads;
//! - direct calls on voice 0 set up to reach the paths MOSAIC A does not: every speed and
//!   fractional rate (with the rate glide), reverse, the loop cross-fade, the edge fades, the
//!   release, every trigger mode at a grain's end (re-triggering in mode 0), length changes,
//!   the live path, the bit-crusher, every filter variant and every window shape;
//! - the edge-fade tables and the constants the port re-expresses.
//!
//! Each call compares every modelled voice field (including the output block and the filter),
//! the generator state (the render triggers), the voice bytes the port does not model and the
//! engine state outside the voice.

use bfin_emu::{audio, midi, Machine, Reg};
use mc_diff::decode::{
    decode_onset_history, decode_rng, decode_voice, voice_byte_modelled, voice_field_bits,
    RNG_STATE, RNG_STATE_LEN, VOICE_FIELDS, VOICE_FILTER, VOICE_LEN,
};
use mc_diff::{capture_calls_with, mosaic_a, noise_block, read_i32s, region, CallRecord};
use mc_dsp::fixed::Fr32;
use mc_dsp::rom::Accum;
use mc_dsp::voice::voice::{RATE_GLIDE_STEPS, RECORD_LEN};
use mc_dsp::voice::{EdgeFades, OnsetHistory, RecordBuffer, RenderCtx, Rng, TriggerCtx, Voice};

const RENDER: u32 = 0x080B_93DC;
const ENGINE: u32 = 0x0800_6450;
/// Engine bytes the render and its trigger read: up to the end of the tempo lengths.
const ENGINE_LEN: usize = 0x6010;
const VOICES: u32 = ENGINE + 0x1F0;
/// The engine's bytes before and after its 12 voices.
const ENGINE_HEAD: usize = 0x1F0;
const ENGINE_TAIL: (u32, usize) = (
    VOICES + 12 * VOICE_LEN as u32,
    ENGINE_LEN - 0x1F0 - 12 * VOICE_LEN,
);
/// Blocks of MOSAIC A whose render calls are all checked.
const MOSAIC_BLOCKS: usize = 8_000;
const VOICE_COUNT: usize = 0x180;
const RANDOM_LEN_MAX: usize = 0x1A0;
const HOLD_SETTLE: usize = 0x1E8;
const TEMPO_LENGTHS: usize = 0x5FDC;
/// The engine's record-buffer pointer (engine+0x78), copied into every voice at +0x36C.
const ENGINE_RECORD: u32 = ENGINE + 0x78;
const VOICE_RECORD: u32 = 0x36C;
/// The voice index byte.
const INDEX: u32 = 0x27A;
/// Bytes from the left channel's start to the right's.
const RECORD_RIGHT: u32 = 0x60_0000;
const CLOCK: u32 = 0x11B0_0968;
const RELEASE_STEP: u32 = 0x1190_3344;
/// The edge-fade tables (re/findings/voice-render.md §5).
const LOOP_IN: u32 = 0x0800_2194;
const LOOP_OUT: u32 = 0x0800_27D4;
const FADE_IN: u32 = 0x0800_3A94;
const FADE_OUT: u32 = 0x0800_3DB4;
/// Constants of the rate code (9.31: word, then the high byte's word).
const RATE_GLIDE_DIVISOR: u32 = 0x11B0_0CD0;
const RATE_CONSTANTS: [(u32, Accum); 4] = [
    (0x11B0_0CD8, -(1 << 31)),
    (0x11B0_0CE0, 1 << 31),
    (0x11B0_0CE8, 1 << 31),
    (0x11B0_0CF0, 1 << 31),
];
/// The Kaiser parameters (binary64) of the two edge-fade windows.
const FADE_BETAS: [u32; 2] = [0x11B0_0CF8, 0x11B0_0D00];
const CC_ACTIVITY: u8 = 6;
const CC_TIME: u8 = 10;
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const CALL_BUDGET: u64 = 2_000_000;
/// Samples captured on each side of a position the render will read.
const WINDOW: i32 = 160;
/// What the test buffers hold outside the captured windows (two different values: a port that
/// reads outside them gives different results with each).
const SENTINELS: [Fr32; 2] = [0x7654_3210, -0x1357_9BDF];

fn word(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// The engine's bytes other than its 12 voices.
fn outside_voices(engine: &[u8]) -> Vec<u8> {
    let voices = (VOICES - ENGINE) as usize;
    [&engine[..voices], &engine[voices + 12 * VOICE_LEN..]].concat()
}

/// The engine values the render and its trigger read, owned.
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

    fn ctx<'a>(
        &'a self,
        clock: u32,
        write_pos: u32,
        release_step: u32,
        fades: &'a EdgeFades,
    ) -> RenderCtx<'a> {
        RenderCtx {
            trigger: TriggerCtx {
                write_pos: write_pos as i32,
                restart: true,
                clock,
                voice_count: self.voice_count,
                random_len_max: self.random_len_max,
                hold_settle_until: self.hold_settle_until,
                tempo_lengths: &self.tempo_lengths,
                onsets: &self.onsets,
            },
            release_step: release_step as Fr32,
            fades,
        }
    }
}

/// Asserts that the firmware's voice bytes `fw` decode to `port` field by field (naming the
/// first field that differs) and that the unmodelled bytes are as in `untouched`.
#[track_caller]
fn assert_voice_eq(what: &str, call: usize, fw: &[u8], port: &Voice, untouched: &[u8]) {
    let expected = voice_field_bits(&decode_voice(fw));
    for ((name, e), (_, a)) in expected.iter().zip(voice_field_bits(port)) {
        assert_eq!(
            *e, a,
            "{what}, call {call}: field {name}: expected {e:#x}, got {a:#x}"
        );
    }
    for i in 0..VOICE_LEN {
        if !voice_byte_modelled(i) {
            assert_eq!(
                fw[i], untouched[i],
                "{what}, call {call}: unmodelled byte +{i:#x} changed"
            );
        }
    }
}

/// Runs the port on `v` with `rng` and checks everything against the firmware's after-state.
#[allow(clippy::too_many_arguments)]
#[track_caller]
fn check_call(
    what: &str,
    call: usize,
    before: &[u8],
    after: &[u8],
    rng_before: &[u8],
    rng_after: &[u8],
    ctx: &RenderCtx,
    record: &RecordBuffer,
) -> Voice {
    let mut v = decode_voice(before);
    let mut rng = decode_rng(rng_before);
    let (mut l, mut r) = ([0; 16], [0; 16]);
    v.render(ctx, &mut rng, record, &mut l, &mut r);
    assert_voice_eq(what, call, after, &v, before);
    assert_eq!(
        decode_rng(rng_after),
        rng,
        "{what}, call {call}: generator state"
    );
    assert_eq!((l, r), (v.out_l, v.out_r), "{what}, call {call}: outputs");
    v
}

/// The voice state the render's grain loop starts from: the hold latch, then the trigger of a
/// pending grain (the length update does not move the read position).
fn loop_start(v: &Voice, ctx: &RenderCtx, rng: &Rng) -> Voice {
    let mut v = v.clone();
    let t = &ctx.trigger;
    if v.hold_req != v.hold || (v.hold_req == 1 && t.clock < t.hold_settle_until) {
        v.hold = v.hold_req;
        v.hold_start = v.start;
    }
    if v.state == 0 {
        v.trigger(t, &mut rng.clone());
    }
    v
}

/// Record positions around which the render of `v` (as [`loop_start`] gives it) reads: the
/// grain position and its loop start (the cross-fade and the wrap at the grain's end), or for
/// the live path the two delays behind `write_pos`.
fn read_centres(v: &Voice, write_pos: i32) -> Vec<i32> {
    if v.no_window != 0 {
        return vec![
            write_pos.wrapping_sub(v.live_delay),
            write_pos.wrapping_sub(v.interval_max as i32),
        ];
    }
    let base = v
        .start
        .wrapping_sub(v.read_offset)
        .wrapping_sub(v.start_offset)
        .wrapping_sub(v.interval as i32);
    let si = v.step_index;
    vec![
        base.wrapping_add(v.dir_step.wrapping_mul(si)),
        base.wrapping_add(v.dir_step.wrapping_mul(si.wrapping_sub(v.len as i32))),
    ]
}

/// The `(address, length)` regions of the record buffer at `rec` holding positions
/// `centre - WINDOW ..= centre + WINDOW` (wrapped), both channels.
fn record_regions(rec: u32, centre: i32) -> Vec<(u32, u32)> {
    let lo = (centre - WINDOW).rem_euclid(RECORD_LEN);
    let n = 2 * WINDOW + 1;
    let first = n.min(RECORD_LEN - lo);
    let mut spans = vec![(lo, first)];
    if first < n {
        spans.push((0, n - first));
    }
    spans
        .into_iter()
        .flat_map(|(p, k)| {
            let at = rec + 4 * p as u32;
            [(at, 4 * k as u32), (at + RECORD_RIGHT, 4 * k as u32)]
        })
        .collect()
}

/// Two record buffers holding the [`SENTINELS`] outside the windows a call captured.
struct WindowedRecord {
    rec: u32,
    bufs: [RecordBuffer; 2],
}

impl WindowedRecord {
    fn new(rec: u32) -> Self {
        let mut bufs = [RecordBuffer::new(), RecordBuffer::new()];
        for (b, &s) in bufs.iter_mut().zip(&SENTINELS) {
            for p in 0..RECORD_LEN {
                b.write(p, s, s);
            }
        }
        WindowedRecord { rec, bufs }
    }

    /// The `(position, right channel, samples)` of each captured record region.
    fn windows(&self, regions: &[(u32, Vec<u8>)]) -> Vec<(i32, bool, Vec<i32>)> {
        let end = self.rec + 2 * RECORD_RIGHT;
        regions
            .iter()
            .filter(|(at, _)| (self.rec..end).contains(at))
            .map(|(at, bytes)| {
                let off = at - self.rec;
                let right = off >= RECORD_RIGHT;
                ((off % RECORD_RIGHT) as i32 / 4, right, read_i32s(bytes))
            })
            .collect()
    }

    /// Writes the captured windows into both buffers, or (`restore`) the sentinels back.
    fn fill(&mut self, regions: &[(u32, Vec<u8>)], restore: bool) {
        let ws = self.windows(regions);
        for (k, buf) in self.bufs.iter_mut().enumerate() {
            for (p, right, samples) in &ws {
                for (j, &w) in samples.iter().enumerate() {
                    let pos = p + j as i32;
                    let (l, r) = buf.read(pos);
                    let x = if restore { SENTINELS[k] } else { w };
                    if *right {
                        buf.write(pos, l, x);
                    } else {
                        buf.write(pos, x, r);
                    }
                }
            }
        }
    }
}

/// A fixture machine with scratch RAM for direct calls' stacks.
fn call_machine(m: Machine) -> Machine {
    let mut m = m;
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// MOSAIC A with Activity and Time at maximum (the most grains per second).
fn mosaic_a_busy() -> Machine {
    let mut m = mosaic_a();
    midi::cc(&mut m, CC_ACTIVITY, 127).unwrap();
    midi::cc(&mut m, CC_TIME, 127).unwrap();
    m
}

/// Input in bursts: 50 blocks of noise, 50 of silence (onsets keep grains launching).
fn bursts(seed: &mut u64, k: &mut usize) -> [[i32; 2]; 16] {
    *k += 1;
    if *k % 100 < 50 {
        noise_block(seed)
    } else {
        [[0; 2]; 16]
    }
}

/// What a call exercised, for the coverage assertions.
fn features(before: &Voice, after: &Voice) -> Vec<&'static str> {
    let mut f = Vec::new();
    let mut add = |c: bool, name| {
        if c {
            f.push(name)
        }
    };
    add(before.state == 0, "trigger at entry");
    add(before.no_window != 0, "live");
    add(before.no_window == 0 && before.active == 0, "inactive");
    let grain = before.no_window == 0 && (before.active == 1 || before.state == 0);
    add(grain && after.dir_step == 1, "forward");
    add(grain && after.dir_step == -1, "reverse");
    add(grain && after.rate_now == 1 << 31, "rate 1x");
    add(grain && after.rate_now == 1 << 32, "rate 2x");
    add(grain && after.rate_now == 1 << 33, "rate 4x");
    add(grain && after.rate_now == 1 << 30, "rate 0.5x");
    add(
        grain && after.speed == 4 && before.rate_now != before.rate,
        "rate glide",
    );
    add(grain && after.frac_pos_copy != 0, "interpolated");
    add(
        grain && after.step_index as u32 >= after.fade_long_end,
        "loop cross-fade",
    );
    add(grain && after.env_stage == 0, "fade-in");
    add(grain && after.env_stage == 2, "fade-out");
    add(before.releasing != 0, "releasing");
    add(
        grain
            && (after.repeat_count != before.repeat_count
                || after.grain_samples < before.grain_samples),
        "grain end",
    );
    add(after.state == 4 && before.state != 4, "grain done");
    add(before.crush_on != 0, "crusher");
    add(
        before.filter.mode_flag == 0 && !before.filter.bypass,
        "resonant filter",
    );
    add(
        before.filter.mode_flag == 1 && !before.filter.bypass,
        "plain filter",
    );
    add(
        before.len_req != before.len && before.state != 0,
        "new length",
    );
    add(after.window != 0, "window shape");
    add(
        before.state != 0 && after.trigger_time != before.trigger_time,
        "re-trigger at a grain's end",
    );
    add(before.hold != before.hold_req, "hold latch");
    add(
        grain && after.env_block.contains(&0x3_46DC),
        "fade-out entry 200",
    );
    f
}

/// MOSAIC A's real render calls: every call in 8 000 blocks of bursts, checked as they are
/// captured (block by block). MOSAIC A only ever starts voices 0-6 (the others stay idle and
/// are not rendered); the direct-call test covers all 12 voice slots.
#[test]
fn render_matches_firmware_over_mosaic_a() {
    let mut m = mosaic_a_busy();
    let rec = m.read_u32(ENGINE_RECORD);
    let fades = EdgeFades::new();
    let mut windowed = WindowedRecord::new(rec);
    let (mut seed, mut k) = (0x7A1_6E2u64, 0usize);
    let mut voices = [0usize; 12];
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    let mut n = 0;
    for _ in 0..MOSAIC_BLOCKS {
        let records = capture_calls_with(
            &mut m,
            RENDER,
            2,
            |m, a| {
                let view = EngineView::new(&engine_bytes(
                    &m.read_bytes(ENGINE, ENGINE_HEAD),
                    &m.read_bytes(ENGINE_TAIL.0, ENGINE_TAIL.1),
                ));
                let v = decode_voice(&m.read_bytes(a[0], VOICE_LEN));
                let rng = decode_rng(&m.read_bytes(RNG_STATE, RNG_STATE_LEN));
                let ctx = view.ctx(m.read_u32(CLOCK), a[1], m.read_u32(RELEASE_STEP), &fades);
                let mut rs = vec![
                    (a[0], VOICE_LEN as u32),
                    (ENGINE, ENGINE_HEAD as u32),
                    (ENGINE_TAIL.0, ENGINE_TAIL.1 as u32),
                    (RNG_STATE, RNG_STATE_LEN as u32),
                    (CLOCK, 4),
                    (RELEASE_STEP, 4),
                ];
                for c in read_centres(&loop_start(&v, &ctx, &rng), a[1] as i32) {
                    rs.extend(record_regions(rec, c));
                }
                rs
            },
            1,
            || bursts(&mut seed, &mut k),
            usize::MAX,
        )
        .expect("capturing the render");
        for r in &records {
            check_mosaic_call(r, n, rec, &fades, &mut windowed, &mut voices, &mut hits);
            n += 1;
        }
    }
    println!("{n} calls, voices {voices:?}\nfeatures {hits:#?}");
    assert!(
        voices[..7].iter().all(|&c| c >= 64),
        "calls on voices 0-6: {voices:?}"
    );
    for f in [
        "trigger at entry",
        "grain end",
        "grain done",
        "loop cross-fade",
        "fade-in",
        "fade-out",
        "rate 2x",
    ] {
        let c = hits.get(f).copied().unwrap_or(0);
        assert!(c >= 20, "feature {f:?} reached {c} times");
    }
}

/// The engine's bytes (as [`EngineView`] reads them) from the parts outside the voices.
fn engine_bytes(head: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut e = vec![0; ENGINE_LEN];
    e[..ENGINE_HEAD].copy_from_slice(head);
    e[(ENGINE_TAIL.0 - ENGINE) as usize..].copy_from_slice(tail);
    e
}

fn check_mosaic_call(
    r: &CallRecord,
    i: usize,
    rec: u32,
    fades: &EdgeFades,
    windowed: &mut WindowedRecord,
    voices: &mut [usize; 12],
    hits: &mut std::collections::BTreeMap<&'static str, usize>,
) {
    let at = r.args[0];
    let slot = (at - VOICES) as usize / VOICE_LEN;
    assert_eq!(at, VOICES + (slot * VOICE_LEN) as u32, "voice address");
    voices[slot] += 1;
    let before = region(&r.before, at, VOICE_LEN);
    let after = region(&r.after, at, VOICE_LEN);
    assert_eq!(
        word(before, VOICE_RECORD as usize),
        rec,
        "voice record pointer"
    );
    let view = EngineView::new(&engine_bytes(
        region(&r.before, ENGINE, ENGINE_HEAD),
        region(&r.before, ENGINE_TAIL.0, ENGINE_TAIL.1),
    ));
    let clock = word(region(&r.before, CLOCK, 4), 0);
    let release = word(region(&r.before, RELEASE_STEP, 4), 0);
    let ctx = view.ctx(clock, r.args[1], release, fades);
    let rng_before = region(&r.before, RNG_STATE, RNG_STATE_LEN);
    let rng_after = region(&r.after, RNG_STATE, RNG_STATE_LEN);
    windowed.fill(&r.before, false);
    let port = check_call(
        "MOSAIC A",
        i,
        before,
        after,
        rng_before,
        rng_after,
        &ctx,
        &windowed.bufs[0],
    );
    // The same call on the other sentinel: nothing outside the captured windows was read.
    let mut v = decode_voice(before);
    let mut rng = decode_rng(rng_before);
    let (mut l, mut rr) = ([0; 16], [0; 16]);
    v.render(&ctx, &mut rng, &windowed.bufs[1], &mut l, &mut rr);
    assert_eq!(
        v, port,
        "MOSAIC A, call {i}: the render read outside the windows"
    );
    windowed.fill(&r.before, true);
    // Regions 1 and 2 are the engine outside the voices; 6 on the record buffer.
    for w in (1..3).chain(6..r.before.len()) {
        assert_eq!(
            r.before[w], r.after[w],
            "call {i}: region {w} (engine or record buffer) changed"
        );
    }
    for f in features(&decode_voice(before), &port) {
        *hits.entry(f).or_default() += 1;
    }
}

/// The edge-fade tables in firmware memory are the port's (built with `rom::gen_window`, so
/// this pins the port to the emulator's Kaiser HLE, not to the hardware's ROM).
#[test]
fn edge_fades_match_firmware() {
    let m = mosaic_a();
    let fades = EdgeFades::new();
    let read = |at: u32, n: usize| -> Vec<Fr32> {
        (0..n as u32)
            .map(|i| m.read_u32(at + 4 * i) as Fr32)
            .collect()
    };
    mc_diff::assert_words_eq("loop_in", 0, &read(LOOP_IN, 400), &fades.loop_in);
    mc_diff::assert_words_eq("loop_out", 0, &read(LOOP_OUT, 400), &fades.loop_out);
    mc_diff::assert_words_eq("fade_in", 0, &read(FADE_IN, 200), &fades.fade_in);
    mc_diff::assert_words_eq("fade_out", 0, &read(FADE_OUT, 201), &fades.fade_out);
}

/// The constants of the rate code and the Kaiser parameter hold the port's values.
#[test]
fn constants_match_firmware() {
    let m = mosaic_a();
    let accum = |at: u32| -> Accum {
        (m.read_u32(at) as u64 as i64) | ((m.read_u32(at + 4) as u8 as i8 as i64) << 32)
    };
    assert_eq!(accum(RATE_GLIDE_DIVISOR), RATE_GLIDE_STEPS);
    for (at, v) in RATE_CONSTANTS {
        assert_eq!(accum(at), v, "{at:#010x}");
    }
    for at in FADE_BETAS {
        let bits = (m.read_u32(at + 4) as u64) << 32 | m.read_u32(at) as u64;
        assert_eq!(f64::from_bits(bits), 15.0, "{at:#010x}");
    }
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
    m.write_bytes(voice + off, &value.to_le_bytes()[..len.min(8)]);
}

/// Writes a filter field (offset within the filter struct).
fn put_filter(m: &mut Machine, voice: u32, off: u32, bytes: &[u8]) {
    m.write_bytes(voice + VOICE_FILTER as u32 + off, bytes);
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

    fn word(&mut self) -> u32 {
        (self.below(1 << 32)) as u32
    }
}

/// 9.31 bits from a float.
fn rate(x: f64) -> u64 {
    ((x * 2_147_483_648.0) as i64 as u64) & 0xFF_FFFF_FFFF
}

/// The record-buffer contents of the direct-call scenarios: a fixed pseudo-random pattern.
fn pattern(pos: i32, right: bool) -> Fr32 {
    let x = (pos as u32 ^ if right { 0x9E37_79B9 } else { 0 }).wrapping_mul(0x85EB_CA6B);
    (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35) as Fr32
}

/// Direct calls of the render on voice 0, its fields set to combinations that reach every
/// path (counts asserted per feature).
#[test]
fn render_matches_firmware_over_modes() {
    let mut m = call_machine(mosaic_a_busy());
    let mut seed = 3u64;
    for _ in 0..300 {
        audio::process_block(&mut m, &noise_block(&mut seed)).unwrap();
    }
    let rec = m.read_u32(ENGINE_RECORD);
    let mut record = RecordBuffer::new();
    let mut bytes = Vec::with_capacity(4 * RECORD_LEN as usize);
    for right in [false, true] {
        bytes.clear();
        for p in 0..RECORD_LEN {
            bytes.extend_from_slice(&pattern(p, right).to_le_bytes());
        }
        m.write_bytes(rec + if right { RECORD_RIGHT } else { 0 }, &bytes);
    }
    for p in 0..RECORD_LEN {
        record.write(p, pattern(p, false), pattern(p, true));
    }
    let fades = EdgeFades::new();
    // A playing voice's state, run in each of the 12 voice slots in turn.
    let base = m.read_bytes(VOICES, VOICE_LEN);
    let base_engine = m.read_bytes(ENGINE, ENGINE_LEN);
    let base_rng = m.read_bytes(RNG_STATE, RNG_STATE_LEN);
    let mut p = Pick(0x5EED_0011);
    let mut hits = std::collections::BTreeMap::<&str, usize>::new();
    let n = 4000;
    let mut slots = [0usize; 12];
    for i in 0..n {
        let slot = i % 12;
        slots[slot] += 1;
        let voice = VOICES + (slot * VOICE_LEN) as u32;
        m.write_bytes(voice, &base);
        m.write_bytes(voice + INDEX, &[slot as u8]);
        m.write_bytes(ENGINE, &base_engine);
        m.write_bytes(RNG_STATE, &base_rng);
        let write_pos = p.below(RECORD_LEN as u64) as u32;
        let clock = p.below(86_400_000) as u32;
        m.write_u32(CLOCK, clock);
        let settle = p.of(&[0u32, clock.wrapping_add(500)]);
        m.write_u32(ENGINE + HOLD_SETTLE as u32, settle);
        let release = p.of(&[0x51_EB85u32, 0x0800_0000, 0, 0x7FFF_FFFF]);
        m.write_u32(RELEASE_STEP, release);
        scenario(&mut m, voice, &mut p, write_pos);
        let before = m.read_bytes(voice, VOICE_LEN);
        let rng_before = m.read_bytes(RNG_STATE, RNG_STATE_LEN);
        let engine = m.read_bytes(ENGINE, ENGINE_LEN);
        m.call(RENDER, &[voice, write_pos], CALL_BUDGET)
            .unwrap_or_else(|e| panic!("call {i}: {e}"));
        let after = m.read_bytes(voice, VOICE_LEN);
        let rng_after = m.read_bytes(RNG_STATE, RNG_STATE_LEN);
        let view = EngineView::new(&engine);
        let ctx = view.ctx(clock, write_pos, release, &fades);
        let port = check_call(
            "modes",
            i,
            &before,
            &after,
            &rng_before,
            &rng_after,
            &ctx,
            &record,
        );
        assert_eq!(
            outside_voices(&m.read_bytes(ENGINE, ENGINE_LEN)),
            outside_voices(&engine),
            "call {i}: engine state"
        );
        for f in features(&decode_voice(&before), &port) {
            *hits.entry(f).or_default() += 1;
        }
    }
    println!("slots {slots:?}\nfeatures {hits:#?}");
    for f in [
        "trigger at entry",
        "live",
        "inactive",
        "forward",
        "reverse",
        "rate 1x",
        "rate 2x",
        "rate 4x",
        "rate 0.5x",
        "rate glide",
        "interpolated",
        "loop cross-fade",
        "fade-in",
        "fade-out",
        "releasing",
        "grain end",
        "grain done",
        "crusher",
        "resonant filter",
        "plain filter",
        "new length",
        "window shape",
        "re-trigger at a grain's end",
        "hold latch",
        "fade-out entry 200",
    ] {
        let c = hits.get(f).copied().unwrap_or(0);
        assert!(c >= 20, "feature {f:?} reached {c} times");
    }
}

/// Sets voice 0's fields for one direct-call scenario. Positions stay inside the record buffer
/// after the firmware's single wrap (larger offsets make it read outside the buffer, which the
/// port does not model).
fn scenario(m: &mut Machine, voice: u32, p: &mut Pick, write_pos: u32) {
    let lens = [1200u64, 1600, 2400, 4800, 9600, 12_000, 30_000];
    let len = p.of(&lens);
    let len_req = if p.below(4) == 0 {
        p.of(&[1200u64, 4800, 20_000, 0x18_0001])
    } else {
        len
    };
    put(m, voice, "len", len);
    put(m, voice, "len_req", len_req);
    let fle = len.wrapping_sub(400) & 0xFFFF_FFFF;
    let fse = len.wrapping_sub(200) & 0xFFFF_FFFF;
    put(m, voice, "fade_long_end", fle);
    put(m, voice, "fade_short_end", fse);
    put(m, voice, "fade_long", 400);
    put(m, voice, "fade_short", 200);
    // Position in the grain: the start, the middle, the cross-fade, the last samples.
    let si = match p.below(5) {
        0 => p.below(64),
        1 => p.below(len),
        2 => fle + p.below(400),
        3 => len - 1 - p.below(40),
        _ => fle.saturating_sub(20) + p.below(40),
    };
    put(m, voice, "step_index", si);
    let gs = match p.below(4) {
        0 => p.below(220),
        1 => fse + p.below(200),
        2 => len - 1 - p.below(40),
        _ => p.below(len + 300),
    };
    put(m, voice, "grain_samples", gs);
    let lag = p.below(3);
    put(m, voice, "lag_req", lag);
    put(m, voice, "lag", lag);
    put(m, voice, "repeat_count", p.of(&[0, lag, lag + 1, 1]));
    put(m, voice, "trigger_mode", p.of(&[0u64, 1, 2, 3, 4]));
    put(m, voice, "state", p.of(&[0u64, 1, 1, 1, 3, 4]));
    put(m, voice, "active", p.of(&[0u64, 1, 1, 1, 1, 2]));
    put(m, voice, "no_window", p.of(&[0u64, 0, 0, 0, 0, 1]));
    put(m, voice, "releasing", p.of(&[0u64, 0, 0, 1]));
    put(m, voice, "env", p.word() as u64 & 0x7FFF_FFFF);
    // Where the grain reads: start, offsets, interval, direction.
    put(m, voice, "start", p.below(RECORD_LEN as u64));
    put(m, voice, "read_offset", p.of(&[0u64, 0, 1000, 77]));
    let dir = p.of(&[1u64, 1, 0xFFFF_FFFF]);
    put(m, voice, "dir_step", dir);
    put(m, voice, "dir_req", p.below(2));
    put(m, voice, "start_offset", p.of(&[16u64, len, len - 1]));
    let interval_max = p.of(&[300u64, 4000, 48_000, 200_000]);
    put(
        m,
        voice,
        "interval",
        p.of(&[300u64, 4000, 48_000, interval_max]),
    );
    put(m, voice, "interval_max", interval_max);
    put(m, voice, "interval_mode", p.of(&[0u64, 0, 3]));
    // Speed and rates.
    let speed = p.of(&[0u64, 1, 2, 3, 4, 4, 4]);
    put(m, voice, "speed", speed);
    put(m, voice, "speed_req", p.of(&[0u64, 1, 2, 3]));
    let rates = [1.0, 2.0, 4.0, 0.5, 0.75, 1.5, 3.3, 0.01, 1.0 + 1e-9];
    let target = rate(p.of(&rates));
    put(m, voice, "rate", target);
    let now = if p.below(2) == 0 {
        target
    } else {
        rate(p.of(&rates))
    };
    put(m, voice, "rate_now", now);
    put(m, voice, "frac_rate", p.of(&[0u64, 0, 1]));
    let any = p.below(1 << 31);
    let frac = p.of(&[0u64, 0, 1 << 30, any]);
    put(m, voice, "frac_pos", frac);
    put(m, voice, "frac_pos_copy", frac);
    put(m, voice, "phase", p.below(1 << 31));
    put(m, voice, "phase_inc", p.of(&[0x1_0000u64, 0x7FFF_FFFF, 1]));
    let window = p.below(13);
    put(m, voice, "window", window);
    put(m, voice, "window_req", p.below(13));
    // Live path.
    put(m, voice, "live_delay", p.of(&[300u64, 4000, interval_max]));
    put(
        m,
        voice,
        "live_fade",
        p.of(&[0x7FFF_FFFFu64, 0, 0x7F00_0000, 0x4000_0000]),
    );
    // Hold.
    put(m, voice, "hold", p.below(2));
    put(m, voice, "hold_req", p.below(2));
    put(m, voice, "hold_start", p.below(RECORD_LEN as u64));
    // Bit-crusher.
    put(m, voice, "crush_on", p.of(&[0u64, 0, 1]));
    put(
        m,
        voice,
        "crush_limit",
        p.of(&[0u64, 0x0800_0000, 0x4000_0000]),
    );
    put(m, voice, "crush_shift", p.of(&[0u64, 1, 3, 33, 40]));
    let period = p.of(&[1u64, 3, 8, 0]);
    put(m, voice, "crush_period_req", period);
    put(m, voice, "crush_period", p.of(&[period, 5]));
    put(m, voice, "crush_count", p.below(4));
    // Filter (offsets within the filter struct).
    let flag = p.of(&[0u8, 0, 1, 1, 2]);
    put_filter(m, voice, 0x54, &[flag]);
    put_filter(m, voice, 0x50, &(p.below(4) as u32).to_le_bytes());
    put_filter(m, voice, 0x9D, &[p.of(&[0u8, 0, 0, 1])]);
    let target = p.of(&[0x7FFF_FFFFu32, 0x0080_0000, 0x2000_0000]);
    put_filter(m, voice, 0xBC, &target.to_le_bytes());
    let coef = p.of(&[target, 0x0080_0000, 0x7FDF_3B64]);
    put_filter(m, voice, 0xB4, &coef.to_le_bytes());
    put_filter(m, voice, 0x28, &(p.below(0x80_0000) as u32).to_le_bytes());
    let fb_lo = p.of(&[0u32, 0x4000_0000, 0x7FFF_FFFF]);
    put_filter(m, voice, 0x3C, &fb_lo.to_le_bytes());
    put_filter(m, voice, 0x40, &p.of(&[0u32, 0x1000_0000]).to_le_bytes());
    for off in [0x58u32, 0x5C, 0x70, 0x74] {
        put_filter(m, voice, off, &(p.word() >> 2).to_le_bytes());
    }
    let _ = write_pos;
}

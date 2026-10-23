//! mc-dsp's ROM routine re-expressions (`mc_dsp::rom`) against the emulator's HLE routines, called
//! at their ROM addresses on a fixture machine; plus the oracle's own fixture cache and call
//! capture.
//!
//! Every routine gets at least 256 seeded random input vectors, edge values included (0, ±full
//! scale, `i32::MIN`, and for floats ±0, infinities, NaN and denormals), and must match bit for
//! bit.

use std::time::Instant;

use bfin_emu::{Machine, Reg};
use mc_diff::{capture_calls, fixture, noise_block, read_i32s, region, Knobs};
use mc_dsp::fixed::Fr32;
use mc_dsp::rom;

/// Random vectors per routine.
const VECTORS: usize = 300;
/// Scratch RAM mapped for the tests' buffers (unused by the firmware), and a stack inside it.
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const STACK_TOP: u32 = SCRATCH + SCRATCH_LEN - 64;
const A: u32 = SCRATCH;
const B: u32 = SCRATCH + 0x1000;
const OUT: u32 = SCRATCH + 0x2000;
const STATE: u32 = SCRATCH + 0x3000;
const BUDGET: u64 = 1_000;

/// A fixture machine with the scratch RAM mapped and SP inside it.
fn machine() -> Machine {
    let mut m = fixture("rom", 20, &Knobs(vec![]), 0);
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, STACK_TOP);
    m
}

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// A fract32: an edge value one time in four, otherwise uniform.
    fn fr32(&mut self) -> i32 {
        const EDGES: [i32; 9] = [
            0,
            1,
            -1,
            i32::MAX,
            i32::MIN,
            i32::MIN + 1,
            0x4000_0000,
            -0x4000_0000,
            0x7FFF_FF00,
        ];
        if self.below(4) == 0 {
            EDGES[self.below(EDGES.len() as u64) as usize]
        } else {
            self.next() as i32
        }
    }

    fn fr32s(&mut self, n: usize) -> Vec<i32> {
        (0..n).map(|_| self.fr32()).collect()
    }

    /// A float: an edge value one time in four, a value in [-4, 4] half the time, otherwise any
    /// bit pattern.
    fn f32(&mut self) -> f32 {
        const EDGES: [f32; 12] = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            f32::MIN_POSITIVE,
            1e-40,
            0.999_999_94,
            2_147_483_648.0,
        ];
        match self.below(4) {
            0 => EDGES[self.below(EDGES.len() as u64) as usize],
            1 => f32::from_bits(self.next() as u32),
            _ => (self.next() as i32 as f64 / 2_147_483_648.0 * 4.0) as f32,
        }
    }

    /// A 9.31 accumulator value (40 bits, sign-extended): an edge value one time in four.
    fn accum(&mut self) -> i64 {
        const EDGES: [i64; 8] = [
            0,
            1,
            -1,
            1 << 31,
            -(1 << 31),
            (1 << 39) - 1,
            -(1 << 39),
            15 << 31,
        ];
        if self.below(4) == 0 {
            EDGES[self.below(EDGES.len() as u64) as usize]
        } else {
            ((self.next() as i64) << 24) >> 24
        }
    }
}

fn put(m: &mut Machine, at: u32, v: &[i32]) {
    let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    m.write_bytes(at, &b);
}

fn get(m: &Machine, at: u32, n: usize) -> Vec<i32> {
    read_i32s(&m.read_bytes(at, 4 * n))
}

fn call(m: &mut Machine, addr: u32, args: &[u32]) -> u32 {
    m.call(addr, args, BUDGET).unwrap()
}

/// Same bits (NaN payloads included).
fn assert_f32(what: &str, i: usize, x: impl std::fmt::Debug, exp: u32, act: f32) {
    assert_eq!(
        exp,
        act.to_bits(),
        "{what} vector {i} ({x:?}): HLE {:?} ({exp:#010x}), Rust {act:?} ({:#010x})",
        f32::from_bits(exp),
        act.to_bits()
    );
}

/// Maps `x` to a vector length in 0..=32, 16 (the block size) one time in four.
fn len(rng: &mut Rng) -> usize {
    if rng.below(4) == 0 {
        16
    } else {
        rng.below(33) as usize
    }
}

// ---- fract32 -----------------------------------------------------------------------------

#[test]
fn sin_cos_fr32_match_hle() {
    let mut m = machine();
    let mut rng = Rng(1);
    for i in 0..VECTORS {
        let x = rng.fr32();
        let s = call(&mut m, 0x0401_CCA4, &[x as u32]) as i32;
        assert_eq!(s, rom::sin_fr32(x), "sin_fr32 vector {i}: x = {x:#x}");
        let c = call(&mut m, 0x0401_4E40, &[x as u32]) as i32;
        assert_eq!(c, rom::cos_fr32(x), "cos_fr32 vector {i}: x = {x:#x}");
    }
}

#[test]
fn vector_ops_match_hle() {
    let mut m = machine();
    let mut rng = Rng(2);
    for i in 0..VECTORS {
        let n = len(&mut rng);
        let (a, b, s) = (rng.fr32s(n), rng.fr32s(n), rng.fr32());
        put(&mut m, A, &a);
        put(&mut m, B, &b);
        let mut out = vec![0; n];

        call(&mut m, 0x0401_ED14, &[A, B, OUT, n as u32]);
        rom::vecvmlt_fr32(&a, &b, &mut out);
        mc_diff::assert_words_eq("vecvmlt_fr32", i, &get(&m, OUT, n), &out);

        call(&mut m, 0x0401_EB70, &[A, s as u32, OUT, n as u32]);
        rom::vecsmlt_fr32(&a, s, &mut out);
        mc_diff::assert_words_eq("vecsmlt_fr32", i, &get(&m, OUT, n), &out);

        call(&mut m, 0x0401_EC90, &[A, B, OUT, n as u32]);
        rom::vecvadd_fr32(&a, &b, &mut out);
        mc_diff::assert_words_eq("vecvadd_fr32", i, &get(&m, OUT, n), &out);
    }
}

#[test]
fn fir_fr32_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(3);
    let (h_at, d_at) = (A, B);
    for i in 0..VECTORS {
        let k = if rng.below(4) == 0 {
            35
        } else {
            1 + rng.below(40) as usize
        };
        let n = len(&mut rng);
        let h = rng.fr32s(k);
        let mut d = rng.fr32s(k);
        let mut p = rng.below(k as u64) as usize;
        let x = rng.fr32s(n);
        put(&mut m, h_at, &h);
        put(&mut m, d_at, &d);
        put(&mut m, A + 0x800, &x);
        put(
            &mut m,
            STATE,
            &[
                h_at as i32,
                d_at as i32,
                (d_at + 4 * p as u32) as i32,
                k as i32,
                0,
            ],
        );

        call(&mut m, 0x0401_730C, &[A + 0x800, OUT, n as u32, STATE]);
        let mut y = vec![0; n];
        rom::fir_fr32(&x, &mut y, &h, &mut d, &mut p);

        mc_diff::assert_words_eq("fir_fr32 y", i, &get(&m, OUT, n), &y);
        mc_diff::assert_words_eq("fir_fr32 delay", i, &get(&m, d_at, k), &d);
        let hle_p = (m.read_u32(STATE + 8) - d_at) / 4;
        assert_eq!(hle_p as usize, p, "fir_fr32 vector {i}: delay position");
    }
}

#[test]
fn mean_fr32_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(4);
    for i in 0..VECTORS {
        let n = len(&mut rng);
        let a = rng.fr32s(n);
        put(&mut m, A, &a);
        let r = call(&mut m, 0x0401_ACFC, &[A, n as u32]) as i32;
        assert_eq!(r, rom::mean_fr32(&a), "mean_fr32 vector {i}: {a:x?}");
    }
}

#[test]
fn gen_window_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(5);
    const SENTINEL: i32 = 0x5A5A_5A5A;
    for i in 0..VECTORS {
        let (n, beta) = match rng.below(16) {
            0 => (800, 15.0),
            1 => (400, 15.0),
            2 => (0, 15.0),
            _ => (
                1 + rng.below(64) as usize,
                rng.below(30_000) as f64 / 1000.0,
            ),
        };
        let a = 1 + rng.below(3) as usize;
        let words = if n == 0 { 4 } else { (n - 1) * a + 4 };
        put(&mut m, OUT, &vec![SENTINEL; words]);
        let bits = beta.to_bits();
        call(
            &mut m,
            0x0401_8634,
            &[OUT, bits as u32, (bits >> 32) as u32, a as u32, n as u32],
        );
        let mut w = vec![SENTINEL; words];
        rom::gen_window(&mut w, beta, a, n);
        mc_diff::assert_words_eq("gen_window", i, &get(&m, OUT, words), &w);
    }
}

// ---- 9.31 accum --------------------------------------------------------------------------

fn split(v: i64) -> (u32, u32) {
    (v as u32, (v >> 32) as u32)
}

fn join(m: &Machine) -> i64 {
    (m.reg(Reg::R(0)) as u64 | (m.reg(Reg::R(1)) as u64) << 32) as i64
}

#[test]
fn accum_div_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(6);
    for i in 0..VECTORS {
        let (a, b) = (rng.accum(), rng.accum());
        let ((alo, ahi), (blo, bhi)) = (split(a), split(b));
        m.set_reg(Reg::R(3), bhi);
        call(&mut m, 0x0402_0E98, &[alo, ahi, blo]);
        assert_eq!(
            join(&m),
            rom::accum_div(a, b),
            "accum_div vector {i}: {a:#x} / {b:#x}"
        );
    }
}

#[test]
fn accum_mul_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(7);
    for i in 0..VECTORS {
        let (a, b) = (rng.accum(), rng.accum());
        let ((alo, ahi), (blo, bhi)) = (split(a), split(b));
        call(&mut m, 0x0402_2680, &[alo, ahi, blo, bhi, 0]);
        assert_eq!(
            join(&m),
            rom::accum_mul(a, b),
            "accum_mul vector {i}: {a:#x} * {b:#x}"
        );
    }
}

// ---- conversions -------------------------------------------------------------------------

#[test]
fn fract_and_accum_conversions_match_hle() {
    let mut m = machine();
    let mut rng = Rng(8);
    for i in 0..VECTORS {
        let x = rng.f32();
        let r = call(&mut m, 0x0402_12CC, &[x.to_bits()]) as i32;
        assert_eq!(r, rom::f_to_fr32(x), "f_to_fr32 vector {i}: {x:?}");

        let q = rng.fr32();
        let r = call(&mut m, 0x0402_051C, &[q as u32]);
        assert_f32("fr32_to_f", i, q, r, rom::fr32_to_f(q));

        call(&mut m, 0x0402_13D4, &[x.to_bits()]);
        assert_eq!(join(&m), rom::f_to_accum(x), "f_to_accum vector {i}: {x:?}");

        let v = rng.next() as i64 >> rng.below(64);
        let (lo, hi) = split(v);
        let r = call(&mut m, 0x0402_16D8, &[lo, hi]);
        assert_f32("i64_to_f", i, v, r, rom::i64_to_f(v));

        call(&mut m, 0x0402_1CC8, &[x.to_bits()]);
        assert_eq!(
            join(&m) as u64,
            rom::f_to_f64(x).to_bits(),
            "f_to_f64 vector {i}: {x:?}"
        );
    }
}

#[test]
fn int_float_conversions_match_hle() {
    let mut m = machine();
    let mut rng = Rng(9);
    for i in 0..VECTORS {
        let x = rng.f32();
        let r = call(&mut m, 0x0402_0FD8, &[x.to_bits()]) as i32;
        assert_eq!(r, rom::f2i(x), "f2i vector {i}: {x:?}");
        let r = call(&mut m, 0x0402_101C, &[x.to_bits()]);
        assert_eq!(r, rom::f2u(x), "f2u vector {i}: {x:?}");

        let n = rng.fr32();
        let r = call(&mut m, 0x0402_1854, &[n as u32]);
        assert_f32("i2f", i, n, r, rom::i2f(n));
        let r = call(&mut m, 0x0402_18A0, &[n as u32]);
        assert_f32("u2f", i, n as u32, r, rom::u2f(n as u32));
    }
}

// ---- float math --------------------------------------------------------------------------

type Unary = fn(f32) -> f32;

#[test]
fn float_math_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(10);
    let unary: [(u32, &str, Unary); 4] = [
        (0x0401_CFB8, "sinf", rom::sinf),
        (0x0401_5188, "cosf", rom::cosf),
        (0x0401_75A4, "floorf", rom::floorf),
        (0x0401_D7E0, "sqrtf", rom::sqrtf),
    ];
    for i in 0..VECTORS {
        let x = rng.f32();
        for (addr, name, f) in unary {
            let r = call(&mut m, addr, &[x.to_bits()]);
            assert_f32(name, i, x, r, f(x));
        }
        let frac = call(&mut m, 0x0401_ADEC, &[x.to_bits(), A]);
        let (rf, ri) = rom::modff(x);
        assert_f32("modff fraction", i, x, frac, rf);
        assert_f32("modff integer part", i, x, m.read_u32(A), ri);
    }
}

/// `rom::POW_A1` / `POW_A2`, derived in mc-dsp by truncating `2^(-k/16)`, are the tables the
/// firmware powf reads (0x11B00590, 18 words; 0x11B005D8, words 0..9).
#[test]
fn powf_tables_match_firmware() {
    let m = machine();
    let a1: Vec<u32> = get(&m, 0x11B0_0590, 18).iter().map(|&w| w as u32).collect();
    let a2: Vec<u32> = get(&m, 0x11B0_05D8, 9).iter().map(|&w| w as u32).collect();
    assert_eq!(a1, rom::POW_A1, "A1");
    assert_eq!(a2, rom::POW_A2, "A2");
}

/// The firmware's own powf (FUN_11a00ebc, Cody & Waite on the ROM's soft-float routines)
/// against `rom::powf`: random `(x, y)` pairs and edge values, the one-pole coefficient uses
/// (`powf(0.5, 1/t)` of the detector setters, `powf(0.5, 8 (1 - k))` of the band-filter
/// setters), negative bases with integral and non-integral exponents, and overflow/underflow.
#[test]
fn firmware_powf_matches_rust() {
    const POWF: u32 = 0x11A0_0EBC;
    const POWF_BUDGET: u64 = 20_000;
    let mut m = machine();
    let mut pairs: Vec<(f32, f32)> = Vec::new();
    let edges = [
        0.0f32,
        -0.0,
        1.0,
        -1.0,
        0.5,
        2.0,
        -2.0,
        3.0,
        -3.0,
        0.25,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -f32::NAN,
        f32::MIN_POSITIVE,
        1e-40,
        1e30,
        -1e30,
        2_147_483_648.0,
        -2_147_483_648.0,
        100.0,
        -0.5,
    ];
    for &x in &edges {
        for &y in &edges {
            pairs.push((x, y));
        }
    }
    for t in [
        0.0f32, 0.48, 0.7, 2.36, 5.0, 20.0, 30.0, 100.0, 200.0, 250.0, 360.0, 25_000.0, 250_000.0,
        1e6, 1e-6,
    ] {
        pairs.push((0.5, 1.0 / t));
    }
    for i in 0..=127 {
        let k = i as f32 / 127.0;
        pairs.push((0.5, (1.0 - k) * 8.0));
        pairs.push((0.5, 1.0 / k));
    }
    let mut rng = Rng(0x9077);
    for _ in 0..2000 {
        let x = match rng.below(4) {
            0 => rng.f32(),
            1 => -(rng.below(20) as f32),
            _ => f32::from_bits(rng.next() as u32 & 0x7FFF_FFFF),
        };
        let y = match rng.below(4) {
            0 => rng.f32(),
            1 => rng.below(64) as f32 - 32.0,
            2 => f32::from_bits(rng.next() as u32),
            _ => (rng.next() as i32 as f64 / 2_147_483_648.0 * 300.0) as f32,
        };
        pairs.push((x, y));
    }
    for (i, &(x, y)) in pairs.iter().enumerate() {
        let fw = m
            .call(POWF, &[x.to_bits(), y.to_bits()], POWF_BUDGET)
            .unwrap();
        assert_f32("powf", i, (x, y), fw, rom::powf(x, y));
    }
}

// ---- integer division --------------------------------------------------------------------

#[test]
fn int_division_matches_hle() {
    let mut m = machine();
    let mut rng = Rng(11);
    for i in 0..VECTORS {
        let a = rng.fr32();
        let b = match rng.below(8) {
            0 => 0,
            1 => -1,
            2 => 1 + rng.below(16) as i32,
            _ => rng.fr32(),
        };
        let (ua, ub) = (a as u32, b as u32);
        let what = format!("vector {i}: {a:#x}, {b:#x}");
        assert_eq!(
            call(&mut m, 0x0402_058C, &[ua, ub]) as i32,
            rom::i_div(a, b),
            "i_div {what}"
        );
        assert_eq!(
            call(&mut m, 0x0402_279C, &[ua, ub]) as i32,
            rom::i_mod(a, b),
            "i_mod {what}"
        );
        assert_eq!(
            call(&mut m, 0x0402_0610, &[ua, ub]),
            rom::u_div(ua, ub),
            "u_div {what}"
        );
        assert_eq!(
            call(&mut m, 0x0402_287C, &[ua, ub]),
            rom::u_mod(ua, ub),
            "u_mod {what}"
        );
    }
}

// ---- the oracle itself -------------------------------------------------------------------

#[test]
fn fixture_is_cached() {
    const NAME: &str = "cache-test";
    let dir = mc_diff::fixture_dir(NAME);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let knobs = Knobs(vec![(14, 100)]);

    let t = Instant::now();
    let mut built = fixture(NAME, 20, &knobs, 8);
    let first = t.elapsed();
    assert!(dir.is_dir(), "first call saves {}", dir.display());

    let t = Instant::now();
    let mut loaded = fixture(NAME, 20, &knobs, 8);
    let second = t.elapsed();
    assert!(
        second * 10 <= first,
        "loading took {second:?}, building {first:?}: less than 10x faster"
    );

    // The loaded machine continues exactly as the built one.
    let (mut s1, mut s2) = (99u64, 99u64);
    for b in 0..8 {
        let o1 = bfin_emu::audio::process_block(&mut built, &noise_block(&mut s1)).unwrap();
        let o2 = bfin_emu::audio::process_block(&mut loaded, &noise_block(&mut s2)).unwrap();
        let (o1, o2): (Vec<i32>, Vec<i32>) = (o1.concat(), o2.concat());
        mc_diff::assert_words_eq("block output after load", b, &o1, &o2);
    }
    let regions = built.written_regions();
    assert_eq!(regions, loaded.written_regions());
    for (start, len) in regions {
        let same = built.read_bytes(start, len as usize) == loaded.read_bytes(start, len as usize);
        assert!(same, "memory {start:#010x}+{len:#x} differs after load");
    }
}

#[test]
fn capture_sees_band_filter_calls() {
    const BAND_FILTER: u32 = 0x11A0_6D34;
    let mut m = mc_diff::mosaic_a();
    let mut seed = 7;
    let records = capture_calls(
        &mut m,
        BAND_FILTER,
        3,
        |a| vec![(a[0], 0x2C), (a[1], 0x80), (a[2], 0x80)],
        4,
        || noise_block(&mut seed),
        usize::MAX,
    )
    .unwrap();
    let changed: Vec<&mc_diff::CallRecord> =
        records.iter().filter(|r| r.before != r.after).collect();
    assert!(
        changed.len() >= 4,
        "{} records, {} with changed regions",
        records.len(),
        changed.len()
    );
    for r in &records {
        assert_eq!(r.args.len(), 3);
        let state: Vec<Fr32> = read_i32s(region(&r.before, r.args[0], 0x2C));
        assert_eq!(state.len(), 11);
    }
}

#[test]
fn capture_stops_at_max_calls() {
    let mut m = mc_diff::mosaic_a();
    let mut seed = 8;
    let records = capture_calls(
        &mut m,
        0x11A0_6D34,
        3,
        |_| vec![],
        4,
        || noise_block(&mut seed),
        2,
    )
    .unwrap();
    assert_eq!(records.len(), 2);
}

#[test]
fn noise_block_is_24_bit_and_deterministic() {
    let (mut a, mut b) = (5u64, 5u64);
    let x = noise_block(&mut a);
    assert_eq!(x, noise_block(&mut b));
    assert_ne!(x, noise_block(&mut a), "the seed advances");
    let all: Vec<i32> = (0..64).flat_map(|_| noise_block(&mut a).concat()).collect();
    assert!(all.iter().all(|s| s & 0xFF == 0), "low 8 bits zero");
    let peak = all.iter().map(|s| s.unsigned_abs()).max().unwrap();
    assert!(
        peak <= 1 << 30 && peak > 15 << 26,
        "about -6 dBFS peak: {peak:#x}"
    );
}

#[test]
#[should_panic(expected = "call 3")]
fn assert_words_eq_names_call_and_index() {
    mc_diff::assert_words_eq("x", 3, &[1, 2, 3], &[1, 2, 4]);
}

// ---- the emulator's 32-bit fractional multiply -------------------------------------------

/// `fixed::mul_fr_t` against the emulator executing the firmware's own multiply instructions in
/// place (one step from each, operands set in registers): a `(T)` multiply in the band filter
/// and a default-mode one in FUN_11a08f54.
#[test]
fn mul_fr_t_matches_emulator_mult32() {
    use mc_dsp::fixed::mul_fr_t;
    // (address, expected disassembly, destination, left, right)
    let sites: [(u32, &str, u8, u8, u8); 2] = [
        (0x11A0_6D8C, "R0 = R7 * R0 (T)", 0, 7, 0),
        (0x11A0_9A24, "R1 = R1 * R3", 1, 1, 3),
    ];
    let mut m = machine();
    let mut rng = Rng(12);
    for (addr, text, dst, l, r) in sites {
        assert_eq!(m.disasm(addr).unwrap().0, text);
        for i in 0..VECTORS {
            let (a, b) = if i == 0 {
                (i32::MIN, i32::MIN)
            } else {
                (rng.fr32(), rng.fr32())
            };
            m.set_reg(Reg::R(l), a as u32);
            m.set_reg(Reg::R(r), b as u32);
            m.set_pc(addr);
            m.step().unwrap();
            let got = m.reg(Reg::R(dst)) as i32;
            assert_eq!(got, mul_fr_t(a, b), "{text} vector {i}: {a:#x} * {b:#x}");
        }
    }
}

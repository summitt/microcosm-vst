//! ROM HLE contracts (see re/findings/rom-routines.md for the evidence behind each one).

use bfin_emu::{rom, EmuError, Machine, Reg};
use std::path::{Path, PathBuf};

fn elf() -> &'static Path {
    static ELF: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ELF.get_or_init(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf"))
}

fn load() -> Machine {
    let mut m = Machine::load_elf(elf()).unwrap();
    rom::install_all(&mut m);
    m
}

fn f(x: f32) -> u32 {
    x.to_bits()
}

/// Calls a ROM routine with raw register arguments and returns R0.
fn rc(m: &mut Machine, addr: u32, args: &[u32]) -> u32 {
    m.call(addr, args, 100).unwrap()
}

/// Calls a float -> float routine.
fn ff(m: &mut Machine, addr: u32, args: &[f32]) -> f32 {
    let a: Vec<u32> = args.iter().map(|x| x.to_bits()).collect();
    f32::from_bits(rc(m, addr, &a))
}

/// Calls a compare routine and returns CC.
fn cmp(m: &mut Machine, addr: u32, a: f32, b: f32) -> bool {
    m.set_cc(!m.cc()); // make sure the routine writes CC rather than leaving it
    rc(m, addr, &[f(a), f(b)]);
    m.cc()
}

// ---- memory -------------------------------------------------------------------------------

#[test]
fn rom_memcpy() {
    let mut m = load();
    m.write_bytes(0x0800_5000, &(0u8..64).collect::<Vec<_>>());
    let r = m
        .call(0x040201c4, &[0x0800_6000, 0x0800_5000, 0x40], 100)
        .unwrap();
    assert_eq!(m.read_bytes(0x0800_6000, 64), (0u8..64).collect::<Vec<_>>());
    assert_eq!(r, 0x0800_6000, "returns dst");
    // odd length (0x080C66C2 copies 7 bytes)
    m.write_bytes(0x0800_6100, &[0xAA; 8]);
    rc(&mut m, 0x040201c4, &[0x0800_6100, 0x0800_5000, 7]);
    assert_eq!(
        m.read_bytes(0x0800_6100, 8),
        vec![0, 1, 2, 3, 4, 5, 6, 0xAA]
    );
}

#[test]
fn rom_memset() {
    let mut m = load();
    m.write_bytes(0x0800_6000, &[0x55; 0x98]);
    let r = rc(&mut m, 0x04022ea8, &[0x0800_6000, 0x1AB, 0x94]);
    assert_eq!(r, 0x0800_6000);
    assert_eq!(
        m.read_bytes(0x0800_6000, 0x94),
        vec![0xAB; 0x94],
        "value is the low byte"
    );
    assert_eq!(m.read_bytes(0x0800_6094, 4), vec![0x55; 4]);
}

#[test]
fn rom_memcpy_unmapped_is_typed_error() {
    let mut m = load();
    let e = m
        .call(0x040201c4, &[0x3000_0000, 0x0800_5000, 4], 100)
        .unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnmappedWrite {
                addr: 0x3000_0000,
                ..
            }
        ),
        "{e:?}"
    );
}

// ---- float arithmetic --------------------------------------------------------------------

#[test]
fn rom_float_arith() {
    let mut m = load();
    assert_eq!(ff(&mut m, 0x040218e2, &[1.5, 2.25]), 3.75);
    assert_eq!(ff(&mut m, 0x040218e0, &[1.0, 0.25]), 0.75, "f_sub = a - b");
    assert_eq!(ff(&mut m, 0x04021ac0, &[0.75, 3.0]), 2.25);
    assert_eq!(ff(&mut m, 0x040219e4, &[64.0, 127.0]), 64.0f32 / 127.0);
    assert_eq!(ff(&mut m, 0x040219e4, &[1.0, 0.0]), f32::INFINITY);
}

#[test]
fn rom_float_round_nearest_even() {
    // CONFIDENCE: low (Ruling 9): host binary32 RNE.
    let mut m = load();
    let ulp = f32::EPSILON; // 2^-23
    assert_eq!(
        ff(&mut m, 0x040218e2, &[1.0, ulp / 2.0]),
        1.0,
        "tie to even"
    );
    assert_eq!(ff(&mut m, 0x040218e2, &[1.0, ulp * 0.75]), 1.0 + ulp);
    assert_eq!(
        ff(&mut m, 0x040218e2, &[1.0 + ulp, ulp / 2.0]),
        1.0 + 2.0 * ulp
    );
}

// ---- float compares -> CC ----------------------------------------------------------------

#[test]
fn rom_f_lt() {
    let mut m = load();
    assert!(cmp(&mut m, 0x040217fc, 1.0, 2.0));
    assert!(!cmp(&mut m, 0x040217fc, 2.0, 1.0));
    assert!(!cmp(&mut m, 0x040217fc, 1.0, 1.0));
}

#[test]
fn rom_f_ge() {
    // 0x040217D0 (Ghidra label "f_gt") is a >= b: see rom-routines.md (FUN_080bf0a8 loop,
    // FUN_080c485a-style range partition at decomp.c:15517).
    let mut m = load();
    assert!(cmp(&mut m, 0x040217d0, 2.0, 1.0));
    assert!(cmp(&mut m, 0x040217d0, 1.0, 1.0));
    assert!(!cmp(&mut m, 0x040217d0, 1.0, 2.0));
}

#[test]
fn rom_f_eq() {
    let mut m = load();
    assert!(cmp(&mut m, 0x04021788, 0.5, 0.5));
    assert!(!cmp(&mut m, 0x04021788, 0.5, 0.25));
    assert!(cmp(&mut m, 0x04021788, 0.0, -0.0)); // CONFIDENCE: low (IEEE semantics chosen)
    assert!(!cmp(&mut m, 0x04021788, f32::NAN, f32::NAN)); // CONFIDENCE: low
}

#[test]
fn rom_compare_preserves_r0() {
    // Call sites use R0 after a compare only after reloading it, but the HLE must not
    // invent a result in R0: it leaves R0 alone.
    let mut m = load();
    assert_eq!(rc(&mut m, 0x040217fc, &[f(1.0), f(2.0)]), f(1.0));
}

// ---- conversions -------------------------------------------------------------------------

#[test]
fn rom_int_to_float() {
    let mut m = load();
    // 0x04021854 is the signed conversion (powf exponent, f2i/MIN round trips; see float.rs)
    assert_eq!(rc(&mut m, 0x04021854, &[(-5i32) as u32]), f(-5.0));
    assert_eq!(
        rc(&mut m, 0x04021854, &[16_777_217]),
        f(16_777_216.0),
        "RNE"
    );
    // 0x040218A0 is the unsigned partner
    assert_eq!(rc(&mut m, 0x040218a0, &[0xFFFF_FFFF]), f(4_294_967_296.0));
    assert_eq!(rc(&mut m, 0x040218a0, &[200]), f(200.0));
}

#[test]
fn rom_float_to_int() {
    let mut m = load();
    assert_eq!(rc(&mut m, 0x04020fd8, &[f(-2.7)]) as i32, -2, "truncates");
    assert_eq!(rc(&mut m, 0x04020fd8, &[f(3.99)]), 3);
    // CONFIDENCE: low: out-of-range saturates, NaN -> 0.
    assert_eq!(rc(&mut m, 0x04020fd8, &[f(1e10)]), 0x7FFF_FFFF);
    assert_eq!(rc(&mut m, 0x04020fd8, &[f(-1e10)]), 0x8000_0000);
    assert_eq!(rc(&mut m, 0x04020fd8, &[f(f32::NAN)]), 0);
}

#[test]
fn rom_float_to_uint() {
    let mut m = load();
    assert_eq!(rc(&mut m, 0x0402101c, &[f(3.7)]), 3);
    assert_eq!(
        rc(&mut m, 0x0402101c, &[f(3.0e9)]),
        3_000_000_000,
        "unsigned range"
    );
    // CONFIDENCE: low: negative -> 0, too large -> 0xFFFFFFFF.
    assert_eq!(rc(&mut m, 0x0402101c, &[f(-3.5)]), 0);
    assert_eq!(rc(&mut m, 0x0402101c, &[f(1e10)]), 0xFFFF_FFFF);
}

#[test]
fn rom_fract32_conversions() {
    let mut m = load();
    assert_eq!(rc(&mut m, 0x0402051c, &[0x4000_0000]), f(0.5));
    assert_eq!(rc(&mut m, 0x0402051c, &[0x8000_0000]), f(-1.0));
    assert_eq!(
        rc(&mut m, 0x0402051c, &[0x7FFF_FFFF]),
        f(1.0),
        "RNE of (2^31-1)/2^31"
    );
    assert_eq!(rc(&mut m, 0x040212cc, &[f(0.5)]), 0x4000_0000);
    assert_eq!(rc(&mut m, 0x040212cc, &[f(-1.0)]), 0x8000_0000);
    assert_eq!(rc(&mut m, 0x040212cc, &[f(1.0)]), 0x7FFF_FFFF, "saturates");
    assert_eq!(rc(&mut m, 0x040212cc, &[f(-3.0)]), 0x8000_0000, "saturates");
    // CONFIDENCE: low: truncation toward zero.
    assert_eq!(rc(&mut m, 0x040212cc, &[f(1.5 / 2147483648.0)]), 1);
    assert_eq!(
        rc(&mut m, 0x040212cc, &[f(-1.5 / 2147483648.0)]),
        (-1i32) as u32
    );
}

#[test]
fn rom_accum40_conversions() {
    let mut m = load();
    // float -> 9.31 accumulator, R0 = low word, R1 = high (sign-extended)
    rc(&mut m, 0x040213d4, &[f(1.0)]);
    assert_eq!((m.reg(Reg::R(0)), m.reg(Reg::R(1))), (0x8000_0000, 0));
    rc(&mut m, 0x040213d4, &[f(-1.0)]);
    assert_eq!(
        (m.reg(Reg::R(0)), m.reg(Reg::R(1))),
        (0x8000_0000, 0xFFFF_FFFF)
    );
    rc(&mut m, 0x040213d4, &[f(300.0)]); // CONFIDENCE: low: saturates to 40 bits
    assert_eq!((m.reg(Reg::R(0)), m.reg(Reg::R(1))), (0xFFFF_FFFF, 0x7F));
    // 64-bit integer (R0 low, R1 high) -> float; callers scale by 2^-31 themselves
    assert_eq!(
        rc(&mut m, 0x040216d8, &[0x8000_0000, 0]),
        f(2_147_483_648.0)
    );
    assert_eq!(rc(&mut m, 0x040216d8, &[0xFFFF_FFFF, 0xFFFF_FFFF]), f(-1.0));
    assert_eq!(
        rc(&mut m, 0x040216d8, &[0x0000_0000, 0x0000_0001]),
        f(4_294_967_296.0)
    );
}

#[test]
fn rom_float_to_double() {
    let mut m = load();
    rc(&mut m, 0x04021cc8, &[f(1.5)]);
    let bits = 1.5f64.to_bits();
    assert_eq!(
        (m.reg(Reg::R(0)), m.reg(Reg::R(1))),
        (bits as u32, (bits >> 32) as u32)
    );
}

// ---- integer division --------------------------------------------------------------------

#[test]
fn rom_int_div() {
    let mut m = load();
    assert_eq!(rc(&mut m, 0x0402058c, &[(-7i32) as u32, 2]) as i32, -3);
    assert_eq!(
        rc(&mut m, 0x04020610, &[0xFFFF_FFFE, 2]),
        0x7FFF_FFFF,
        "unsigned"
    );
    assert_eq!(
        rc(&mut m, 0x0402279c, &[(-7i32) as u32, 2]) as i32,
        -1,
        "C remainder"
    );
    assert_eq!(rc(&mut m, 0x0402279c, &[1234, 100]), 34);
    assert_eq!(
        rc(&mut m, 0x0402058c, &[0x8000_0000, (-1i32) as u32]),
        0x8000_0000,
        "wraps"
    );
}

#[test]
fn rom_div_by_zero_pinned() {
    // CONFIDENCE: low: quotient 0, remainder = dividend.
    let mut m = load();
    assert_eq!(rc(&mut m, 0x0402058c, &[7, 0]), 0);
    assert_eq!(rc(&mut m, 0x04020610, &[7, 0]), 0);
    assert_eq!(rc(&mut m, 0x0402279c, &[7, 0]), 7);
}

#[test]
fn rom_divmod_pairs() {
    let mut m = load();
    rc(&mut m, 0x04020a70, &[(-7i32) as u32, 2]);
    assert_eq!((m.reg(Reg::R(0)) as i32, m.reg(Reg::R(1)) as i32), (-3, -1));
    rc(&mut m, 0x04020a70, &[13, 4]);
    assert_eq!((m.reg(Reg::R(0)), m.reg(Reg::R(1))), (3, 1));
    rc(&mut m, 0x04020b84, &[0xFFFF_FFFF, 10]);
    assert_eq!((m.reg(Reg::R(0)), m.reg(Reg::R(1))), (429_496_729, 5));
    // 64-bit: R0:R1 / R2:R3 -> quotient R0:R1, remainder R2:R3
    let n: i64 = 123_456_789_012_345;
    m.set_reg(Reg::R(3), 0);
    rc(&mut m, 0x04020b22, &[n as u32, (n >> 32) as u32, 1000]);
    let q = (m.reg(Reg::R(0)) as u64 | (m.reg(Reg::R(1)) as u64) << 32) as i64;
    let r = (m.reg(Reg::R(2)) as u64 | (m.reg(Reg::R(3)) as u64) << 32) as i64;
    assert_eq!((q, r), (n / 1000, n % 1000));
}

/// 64-bit shift left, R0:R1 (low:high) << R2. Boot reaches it from FUN_080c170e (voice mask set).
#[test]
fn rom_shl64() {
    let mut m = load();
    let mut shl = |lo: u32, hi: u32, n: u32| {
        rc(&mut m, 0x0402_2340, &[lo, hi, n]);
        (m.reg(Reg::R(0)), m.reg(Reg::R(1)))
    };
    assert_eq!(shl(1, 0, 0), (1, 0));
    assert_eq!(shl(1, 0, 21), (1 << 21, 0));
    assert_eq!(shl(1, 0, 32), (0, 1));
    assert_eq!(shl(1, 0, 63), (0, 0x8000_0000));
    assert_eq!(shl(0x8000_0001, 0, 1), (2, 1));
    // CONFIDENCE: low (never observed): counts >= 64 give 0
    assert_eq!(shl(1, 0, 64), (0, 0));
}

/// FUN_080c170e(obj) sets bit obj->id in the 64-bit mask at 0x118010A8 through the ROM shift.
#[test]
fn rom_shl64_from_firmware_sets_mask_bit() {
    let mut m = load();
    let obj = 0x0800_4000;
    m.write_u32(obj + 4, 37);
    m.write_u32(0x1180_10a8, 0);
    m.write_u32(0x1180_10ac, 0);
    m.call(0x080c_170e, &[obj, 0, 0, 0, 0], 1000).unwrap();
    assert_eq!(
        (m.read_u32(0x1180_10a8), m.read_u32(0x1180_10ac)),
        (0, 1 << 5)
    );
}

/// 9.31 accumulator divide, (R0:R1) / (R2:R3) with each operand as low word + sign-extended
/// high byte; result in the same form.
#[test]
fn rom_accum_div() {
    let mut m = load();
    let mut div = |a: i64, b: i64| {
        let lo = |v: i64| v as u32;
        let hi = |v: i64| (v >> 32) as u32;
        m.set_reg(Reg::R(3), hi(b)); // R3 is a register argument here, not the stack slot
        rc(&mut m, 0x0402_0e98, &[lo(a), hi(a), lo(b)]);
        let (r0, r1) = (m.reg(Reg::R(0)), m.reg(Reg::R(1)));
        assert_eq!(
            r1,
            (r1 as u8 as i8) as i32 as u32,
            "R1 is the sign-extended high byte"
        );
        ((r1 as u64) << 32 | r0 as u64) as i64
    };
    const ONE: i64 = 1 << 31;
    assert_eq!(div(ONE, 15 * ONE), ONE / 15); // voice ramp: |diff| / 15.0 (0x11B00CD0)
    assert_eq!(div(ONE / 2, ONE / 4), 2 * ONE);
    assert_eq!(div(-ONE / 2, ONE / 4), -2 * ONE);
    assert_eq!(div(-ONE, 3 * ONE), -(ONE / 3)); // CONFIDENCE: low (truncates toward zero)
                                                // CONFIDENCE: low: overflow and division by zero saturate to the 40-bit range
    const MAX: i64 = (1 << 39) - 1;
    assert_eq!(div(ONE / 2, 1), MAX); // q / (1 - 1.0) in FUN_11a079a8
    assert_eq!(div(-ONE / 2, 1), -MAX - 1);
    assert_eq!(div(ONE, 0), MAX);
    assert_eq!(div(-ONE, 0), -MAX - 1);
}

/// modff: R0 = x - trunc(x), *R1 = trunc(x) (Cody-Waite REDUCE in the firmware powf).
#[test]
fn rom_modff() {
    let mut m = load();
    let slot = 0x0800_4000;
    let mut modf = |x: f32| {
        m.write_u32(slot, 0xdead_beef);
        let frac = f32::from_bits(rc(&mut m, 0x0401_adec, &[x.to_bits(), slot]));
        (frac, f32::from_bits(m.read_u32(slot)))
    };
    assert_eq!(modf(85.76), (85.76 - 85.0, 85.0));
    assert_eq!(modf(-2.5), (-0.5, -2.0));
    assert_eq!(modf(3.0), (0.0, 3.0));
    assert_eq!(modf(f32::INFINITY), (0.0, f32::INFINITY));
}

/// The firmware powf FUN_11a00ebc (Cody-Waite, reaches modff four times) against the host.
#[test]
fn rom_firmware_powf_matches_host() {
    let mut m = load();
    for (x, y) in [
        (2.0f32, 0.5f32),
        (10.0, 2.0),
        (0.5, 3.3),
        (5.36, 1.7),
        (100.0, -0.25),
    ] {
        let got = f32::from_bits(
            m.call(0x11a0_0ebc, &[x.to_bits(), y.to_bits()], 20_000)
                .unwrap(),
        );
        let want = x.powf(y);
        assert!(
            (got - want).abs() <= want.abs() * 4.0 * f32::EPSILON,
            "{x}^{y}: {got} vs {want}"
        );
    }
}

/// Window generator 0x04018634 (implemented as libdsp gen_kaiser_fr32; CONFIDENCE low for the
/// family): fract32 output, symmetric, peak ~1 at the centre, ~0 at the edges, stride honoured.
#[test]
fn rom_gen_window() {
    let mut m = load();
    let w = 0x0800_4000;
    let beta = 15.0f64.to_bits();
    // R0 = w, R1:R2 = beta (low:high), [SP+12] = a, [SP+16] = n, as at 0x080BFCA4
    m.call(
        0x0401_8634,
        &[w, beta as u32, (beta >> 32) as u32, 1, 800],
        100,
    )
    .unwrap();
    let v: Vec<i32> = (0..800).map(|i| m.read_u32(w + 4 * i) as i32).collect();
    for i in 0..400 {
        assert_eq!(v[i], v[799 - i], "symmetric at {i}");
    }
    for i in 0..399 {
        assert!(v[i] <= v[i + 1], "rising half is monotonic at {i}");
    }
    assert!(v[399] > 0x7ff0_0000, "centre ~1.0: {:#x}", v[399]);
    let i0_15 = 339_649.373_995_478_f64; // I0(15)
    assert_eq!(
        v[0],
        (2_147_483_648.0 / i0_15).round() as i32,
        "edge = 1 / I0(beta)"
    );
    // half height near |x| = 0.3 of the half-width (a smooth ~100-sample fade per side)
    let half = v.iter().position(|&x| x >= 0x4000_0000).unwrap();
    assert!((260..300).contains(&half), "half-height index {half}");
    // stride a = 2 writes every other word
    m.write_u32(w + 4, 0x1234_5678);
    m.call(
        0x0401_8634,
        &[w, beta as u32, (beta >> 32) as u32, 2, 3],
        100,
    )
    .unwrap();
    assert_eq!(m.read_u32(w + 4), 0x1234_5678);
    assert_eq!(m.read_u32(w + 8), 0x7fff_ffff);
}

// ---- transcendental ----------------------------------------------------------------------

#[test]
fn rom_sinf() {
    let mut m = load();
    assert_eq!(ff(&mut m, 0x0401cfb8, &[std::f32::consts::FRAC_PI_2]), 1.0);
    assert_eq!(ff(&mut m, 0x0401cfb8, &[0.0]), 0.0);
    // CONFIDENCE: low on the last bit: correctly rounded from f64.
    assert_eq!(ff(&mut m, 0x0401cfb8, &[1.0]), (1.0f64).sin() as f32);
}

#[test]
fn rom_sin_cos_fr32() {
    let mut m = load();
    // sin(pi/2 * x), x fract32 (FUN_080e2d10 quadrant folding)
    assert_eq!(rc(&mut m, 0x0401cca4, &[0]), 0);
    assert_eq!(rc(&mut m, 0x0401cca4, &[0x4000_0000]), 0x5A82_799A); // sin(pi/4)
    assert_eq!(rc(&mut m, 0x0401cca4, &[0xC000_0000]), 0xA57D_8666); // sin(-pi/4)
    assert_eq!(rc(&mut m, 0x0401cca4, &[0x8000_0000]), 0x8000_0000); // sin(-pi/2)
    assert_eq!(rc(&mut m, 0x0401cca4, &[0x7FFF_FFFF]), 0x7FFF_FFFF);
    // cos(pi/2 * x) (paired with sin at 0x080B88B2 / 0x080B88C0)
    assert_eq!(rc(&mut m, 0x04014e40, &[0]), 0x7FFF_FFFF);
    assert_eq!(rc(&mut m, 0x04014e40, &[0x4000_0000]), 0x5A82_799A);
    assert_eq!(rc(&mut m, 0x04014e40, &[0x7FFF_FFFF]), 2); // cos(pi/2 * (1 - 2^-31)) * 2^31 = 1.57
}

// ---- fract32 vector ops ------------------------------------------------------------------

const A: u32 = 0x0800_7000;
const B: u32 = 0x0800_7100;
const OUT: u32 = 0x0800_7200;

fn put(m: &mut Machine, at: u32, v: &[i32]) {
    let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    m.write_bytes(at, &b);
}

fn get(m: &Machine, at: u32, n: usize) -> Vec<i32> {
    m.read_bytes(at, 4 * n)
        .chunks(4)
        .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn rom_vec_vmul() {
    let mut m = load();
    let a = [0x4000_0000, i32::MIN, 3, 1, 5, -3, 0x7FFF_FFFF, 0x2000_0000];
    let b = [
        0x4000_0000,
        i32::MIN,
        0x4000_0000,
        0x4000_0000,
        0x4000_0000,
        0x4000_0000,
        0x7FFF_FFFF,
        -0x4000_0000,
    ];
    put(&mut m, A, &a);
    put(&mut m, B, &b);
    put(&mut m, OUT, &[0x1111; 9]);
    m.call(0x0401ed14, &[A, B, OUT, 8], 100).unwrap();
    // CONFIDENCE: low: (a*b) >> 31 rounded to nearest, ties to even; -1*-1 saturates.
    assert_eq!(
        get(&m, OUT, 9),
        vec![
            0x2000_0000,
            0x7FFF_FFFF,
            2,
            0,
            2,
            -2,
            0x7FFF_FFFE,
            -0x1000_0000,
            0x1111
        ]
    );
}

#[test]
fn rom_vec_smul_and_add() {
    let mut m = load();
    put(&mut m, A, &[0x4000_0000, -0x4000_0000, 0x7FFF_FFFF, 0x10]);
    m.call(0x0401eb70, &[A, 0x4000_0000, OUT, 4], 100).unwrap();
    assert_eq!(
        get(&m, OUT, 4),
        vec![0x2000_0000, -0x2000_0000, 0x4000_0000, 8]
    );
    // in place, a == b == out (0x11A02F20)
    put(&mut m, A, &[0x3000_0000, 0x5000_0000, -0x5000_0000, 7]);
    m.call(0x0401ec90, &[A, A, A, 4], 100).unwrap();
    assert_eq!(
        get(&m, A, 4),
        vec![0x6000_0000, 0x7FFF_FFFF, i32::MIN, 14],
        "saturating"
    );
}

// ---- sparse switch -----------------------------------------------------------------------

#[test]
fn rom_switch_dispatch_firmware_table() {
    // FUN_080c3c26: P0 = 0x11900028 = {4, keys 1,2,4,8, default 0x080c3c90, targets...}
    let mut m = load();
    for (key, target) in [
        (1, 0x080c_3c78),
        (2, 0x080c_3c7e),
        (4, 0x080c_3c84),
        (8, 0x080c_3c8a),
        (3, 0x080c_3c90),
    ] {
        m.set_reg(Reg::P(0), 0x1190_0028);
        m.set_reg(Reg::R(0), key);
        rom::switch_dispatch(&mut m).unwrap();
        assert_eq!(m.pc(), target, "key {key}");
    }
}

#[test]
fn rom_switch_is_a_jump() {
    // Entered with JUMP.A (RETS untouched): control must go to the table target, not RETS.
    let mut m = load();
    let t = 0x0800_7400;
    // {n=2, keys 10, 20, default -> unmapped, targets: 10 -> unmapped, 20 -> return sentinel}
    for (i, w) in [2, 10, 20, 0x3000_0000, 0x3000_0004, 0xFFFF_FFF0]
        .iter()
        .enumerate()
    {
        m.write_u32(t + 4 * i as u32, *w);
    }
    m.set_reg(Reg::P(0), t);
    m.call(0x04022a84, &[20], 100).unwrap();
    m.set_reg(Reg::P(0), t);
    let e = m.call(0x04022a84, &[99], 100).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::Exit {
                pc: 0x3000_0000,
                ..
            } | EmuError::UnmappedRead { .. }
        ),
        "{e:?}"
    );
}

// ---- integration: ROM calls from firmware code -------------------------------------------

#[test]
fn rom_fr32_from_firmware() {
    // FUN_080b85fe(obj): return fr32_to_f(obj->0x5c)
    let mut m = load();
    m.write_u32(0x0800_4000 + 0x5c, 0xC000_0000);
    assert_eq!(m.call(0x080b85fe, &[0x0800_4000], 100).unwrap(), f(-0.5));
}

#[test]
fn rom_call_at_loop_bottom_continues_loop() {
    // FUN_8c04f100: R0 = 0; LSETUP LC0 = 12 { R1 = [I0++]; CALL.A f_add } with the CALL as the
    // loop bottom (PRM: RETS = loop top). Patch a jump to the epilogue after the loop so the
    // function returns the sum.
    let mut m = load();
    let xs: Vec<f32> = (1..=12).map(|i| i as f32 * 0.5).collect();
    let bytes: Vec<u8> = xs.iter().flat_map(|x| x.to_le_bytes()).collect();
    m.write_bytes(0x8c00_02ec, &bytes);
    m.write_bytes(0x8c04_f122, &[0x8b, 0x20]); // JUMP.S 0x8c04f238 (SP += 0x10; pop; UNLINK; RTS)
    let sum = m.call(0x8c04_f100, &[0], 500).unwrap();
    assert_eq!(f32::from_bits(sum), xs.iter().sum::<f32>());
    assert_eq!(m.reg(Reg::LC0), 0);
}

#[test]
fn rom_open_routines_stay_unimplemented() {
    let mut m = load();
    for target in [0x0402_319c, 0x0402_0218] {
        let e = m
            .call(target, &[0x0800_4000, 0x0800_4000, 16], 100)
            .unwrap_err();
        assert!(
            matches!(e, EmuError::UnimplementedRom { target: t, .. } if t == target),
            "{e:?}"
        );
    }
}

// ---- routines resolved for the audio path (Task 5) ---------------------------------------

/// The 35 taps FUN_11a04d0c writes to 0x11902F08 (symmetric linear-phase low-pass).
const TAPS: [u32; 18] = [
    0x03ac_acf0,
    0xffe7_d394,
    0xffac_8028,
    0x00f7_ce97,
    0xfe49_e4a4,
    0x0262_1658,
    0xfd32_c2e4,
    0x02c4_a8a0,
    0xfddd_82ac,
    0x00d0_b7f9,
    0x012f_977e,
    0xfc3d_7f0c,
    0x06b4_b820,
    0xf641_0380,
    0x0c90_8280,
    0xf126_8340,
    0x1056_7960,
    0x6f25_3900,
];

fn firmware_taps() -> Vec<i32> {
    let half: Vec<i32> = TAPS.iter().map(|&t| t as i32).collect();
    half.iter()
        .chain(half[..17].iter().rev())
        .copied()
        .collect()
}

/// fir_state_fr32 at `s` as FUN_11a03d6a builds it: {h, d, p = d, k, l = 0}, delay at s + 0x14.
fn fir_state(m: &mut Machine, s: u32, h: u32, k: u32) {
    let d = s + 0x14;
    put(m, s, &[h as i32, d as i32, d as i32, k as i32, 0]);
    put(m, d, &vec![0; k as usize]);
}

/// fir_fr32(x, y, n, state): R0 = x, R1 = y, R2 = n, [SP+12] = state (main process 0x11A030A2).
#[test]
fn rom_fir_fr32_impulse_response_spans_blocks() {
    let mut m = load();
    let (h, s, x) = (0x0800_7400u32, 0x0800_7500u32, 0x0800_7600u32);
    let taps = firmware_taps();
    put(&mut m, h, &taps);
    fir_state(&mut m, s, h, 35);
    let mut y = Vec::new();
    for blk in 0..3 {
        let mut input = [0i32; 16];
        if blk == 0 {
            input[0] = i32::MIN; // -1.0: every product is exact
        }
        put(&mut m, x, &input);
        m.call(0x0401_730c, &[x, x, 16, s], 100).unwrap(); // in place, as the firmware calls it
        y.extend(get(&m, x, 16));
    }
    // y[n] = -h[n]: the negated taps, then silence
    let neg: Vec<i32> = taps.iter().map(|&t| -t).collect();
    assert_eq!(&y[..35], &neg[..]);
    assert!(y[35..].iter().all(|&v| v == 0));
    // the state pointer has advanced 48 samples around the 35-word delay line
    assert_eq!(m.read_u32(s + 8), s + 0x14 + 4 * (48 % 35));
}

#[test]
fn rom_fir_fr32_sums_and_rounds_once() {
    let mut m = load();
    let (h, s, x, y) = (
        0x0800_7400u32,
        0x0800_7500u32,
        0x0800_7600u32,
        0x0800_7700u32,
    );
    put(&mut m, h, &[0x4000_0000, 0x4000_0000, 0x4000_0000]); // three taps of 0.5
    fir_state(&mut m, s, h, 3);
    put(&mut m, x, &[3, 3, 3, i32::MAX, i32::MAX, i32::MAX]);
    m.call(0x0401_730c, &[x, y, 6, s], 100).unwrap();
    // 1.5, 3, 4.5 -> ties to even 2, 3, 4 (one rounding of the exact sum); then saturation
    assert_eq!(
        get(&m, y, 6),
        vec![2, 3, 4, 0x4000_0002, 0x7fff_ffff, 0x7fff_ffff]
    );
}

/// mean_fr32(a, n): R0 = a, R1 = n -> R0 (main process 0x11A033A6, envelope follower).
#[test]
fn rom_mean_fr32() {
    let mut m = load();
    put(
        &mut m,
        A,
        &(1..=16).map(|i| i * 0x0100_0000).collect::<Vec<_>>(),
    );
    assert_eq!(rc(&mut m, 0x0401_acfc, &[A, 16]), 0x0880_0000); // mean of 1..16 = 8.5
    put(&mut m, A, &[i32::MAX; 16]);
    assert_eq!(rc(&mut m, 0x0401_acfc, &[A, 16]), i32::MAX as u32); // no overflow
    put(&mut m, A, &[7, 8, 8, 8]);
    assert_eq!(rc(&mut m, 0x0401_acfc, &[A, 4]), 7); // 31 / 4 truncates (CONFIDENCE: low)
    put(&mut m, A, &[-7, -8, -8, -8]);
    assert_eq!(rc(&mut m, 0x0401_acfc, &[A, 4]), (-7i32) as u32);
}

#[test]
fn rom_floorf_sqrtf_cosf() {
    let mut m = load();
    for (x, want) in [
        (2.75f32, 2.0f32),
        (-2.25, -3.0),
        (5.0, 5.0),
        (0.5, 0.0),
        (-0.0, -0.0),
    ] {
        let got = ff(&mut m, 0x0401_75a4, &[x]);
        assert_eq!(got.to_bits(), want.to_bits(), "floorf({x})");
    }
    for x in [0.0f32, 0.25, 0.5, 2.0, 1e-3] {
        assert_eq!(ff(&mut m, 0x0401_d7e0, &[x]), x.sqrt(), "sqrtf({x})");
    }
    for x in [0.0f32, 1.0, 14.137167, -3.0] {
        assert_eq!(
            ff(&mut m, 0x0401_5188, &[x]),
            (x as f64).cos() as f32,
            "cosf({x})"
        );
    }
}

/// Unsigned remainder (voice render 0x080B9488: position % old grain length).
#[test]
fn rom_u_mod() {
    let mut m = load();
    assert_eq!(rc(&mut m, 0x0402_287c, &[100, 7]), 2);
    assert_eq!(
        rc(&mut m, 0x0402_287c, &[0xffff_fff0, 0x0018_0000]),
        0xffff_fff0 % 0x0018_0000
    );
    assert_eq!(rc(&mut m, 0x0402_287c, &[5, 0]), 5); // CONFIDENCE: low (never observed)
}

/// 9.31 accum multiply: (R0:R1) * (R2:[SP+12]) with [SP+16] = 0 -> R0:R1, operands and result
/// as a low word plus a sign-extended high byte.
#[test]
fn rom_accum_mul() {
    let mut m = load();
    let mut mul = |a: i64, b: i64| {
        rc(
            &mut m,
            0x0402_2680,
            &[a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32, 0],
        );
        let (r0, r1) = (m.reg(Reg::R(0)), m.reg(Reg::R(1)));
        ((r1 as u64) << 32 | r0 as u64) as i64
    };
    const ONE: i64 = 1 << 31;
    assert_eq!(mul(ONE / 2, 3 * ONE), 3 * ONE / 2);
    assert_eq!(mul(-ONE / 2, 3 * ONE), -3 * ONE / 2);
    assert_eq!(mul(ONE / 4, -ONE / 2), -ONE / 8);
    assert_eq!(mul(3, ONE / 2), 1); // 1.5 LSB -> 1 (floor; CONFIDENCE: low)
    assert_eq!(mul(-3, ONE / 2), -2);
    const MAX: i64 = (1 << 39) - 1;
    assert_eq!(mul(200 * ONE, 200 * ONE), MAX); // saturates to 40 bits
    assert_eq!(mul(-200 * ONE, 200 * ONE), -MAX - 1);
    // a non-zero third argument has no established contract
    let e = m.call(0x0402_2680, &[0, 0, 0, 0, 1], 100).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnimplementedRom {
                target: 0x0402_2680,
                ..
            }
        ),
        "{e:?}"
    );
}

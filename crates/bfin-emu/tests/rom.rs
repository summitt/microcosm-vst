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
    assert_eq!(rc(&mut m, 0x040218a0, &[(-5i32) as u32]), f(-5.0));
    assert_eq!(
        rc(&mut m, 0x040218a0, &[16_777_217]),
        f(16_777_216.0),
        "RNE"
    );
    assert_eq!(rc(&mut m, 0x04021854, &[0xFFFF_FFFF]), f(4_294_967_296.0));
    assert_eq!(rc(&mut m, 0x04021854, &[200]), f(200.0));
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
    for target in [
        0x0401_730c,
        0x0401_acfc,
        0x0401_8634,
        0x0402_2680,
        0x0402_0e98,
        0x0401_75a4,
    ] {
        let e = m
            .call(target, &[0x0800_4000, 0x0800_4000, 16], 100)
            .unwrap_err();
        assert!(
            matches!(e, EmuError::UnimplementedRom { target: t, .. } if t == target),
            "{e:?}"
        );
    }
}

use bfin_emu::{Machine, Reg};
use std::path::{Path, PathBuf};

fn elf() -> &'static Path {
    static ELF: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ELF.get_or_init(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf"))
}

#[test]
fn decodes_blackfin_plus_ldimm() {
    // observed bytes da00 1190 01a4 0000
    let m = Machine::load_elf(elf()).unwrap();
    let (txt, len) = m.disasm(0x080c58ca).unwrap();
    assert_eq!(len, 8);
    assert!(
        txt.contains("R0") && txt.to_lowercase().contains("0x119001a4"),
        "{txt}"
    );
}

#[test]
fn executes_ldimm() {
    let mut m = Machine::load_elf(elf()).unwrap();
    m.set_pc(0x080c58ca);
    m.step().unwrap();
    assert_eq!(m.reg(Reg::R(0)), 0x119001a4);
    assert_eq!(m.pc(), 0x080c58d2);
}

#[test]
fn decodes_link() {
    let m = Machine::load_elf(elf()).unwrap();
    assert!(m.disasm(0x11a03d20).unwrap().0.starts_with("LINK"));
}

/// Guards the icicle adaptation of the spec: LSETUP marks the loop bottom via
/// globalset, and the bottom branches back to LT0 while LC0 counts down.
/// Firmware loop at 0x080b7c3c: LSETUP (0x080b7c68) LC0 = 0xc, top 0x080b7c40.
#[test]
fn runs_hardware_loop() {
    let mut m = Machine::load_elf(elf()).unwrap();
    for p in 0..6 {
        m.set_reg(Reg::P(p), 0x080c0000); // readable firmware bytes
    }
    m.set_reg(Reg::P(5), 0); // stride 0 keeps every load in range
    m.set_pc(0x080b7c3c);
    let mut loop_backs = 0;
    while m.pc() != 0x080b7c6a {
        let from = m.pc();
        m.step().unwrap();
        if from == 0x080b7c68 && m.pc() == 0x080b7c40 {
            loop_backs += 1;
        }
        assert!(loop_backs <= 12, "loop never exits");
    }
    assert_eq!(loop_backs, 11);
    assert_eq!(m.reg(Reg::LC0), 0);
    assert_eq!(m.reg(Reg::R(2)), 12); // R2 += 1 at the bottom, once per iteration
}

/// The boot ROM (0x04000000..0x04080000) has no data in the ELF; calls into it
/// must stop with an error, never slide through zero-filled NOPs.
#[test]
fn rom_range_is_unmapped() {
    let mut m = Machine::load_elf(elf()).unwrap();
    m.set_pc(0x040201c4);
    assert!(m.step().is_err());
}

/// Runs a hand-assembled two-level loop at L2 0x08004000 whose loops share one bottom:
/// `LSETUP (outer, bottom) LC0 = P0 (2); outer: R1 += 1; LSETUP (inner, bottom) LC1 = P1 (3);
/// inner: R2 += 1; [P2++] = R2; bottom: <bottom insn>`. Returns the (R2, R1) pairs recorded.
fn run_shared_bottom(bottom: [u8; 2], sub: &[u8]) -> (Machine, Vec<(u32, u32)>) {
    const BASE: u32 = 0x0800_4000;
    const OUT: u32 = 0x0800_4100;
    let mut m = Machine::load_elf(elf()).unwrap();
    #[rustfmt::skip]
    let mut code = vec![
        0xA2, 0xE0, 0x07, 0x00, // 0x00 LSETUP (0x04, 0x0E) LC0 = P0
        0x09, 0x64,             // 0x04 R1 += 1
        0xB2, 0xE0, 0x04, 0x10, // 0x06 LSETUP (0x0A, 0x0E) LC1 = P1
        0x0A, 0x64,             // 0x0A R2 += 1
        0x12, 0x92,             // 0x0C [P2++] = R2
    ];
    code.extend_from_slice(&bottom); // 0x0E loop bottom of both loops
    m.write_bytes(BASE, &code);
    m.write_bytes(BASE + 0x20, sub);
    assert_eq!(
        m.disasm(BASE).unwrap().0,
        "LSETUP (0x8004004,0x800400e) LC0 = P0"
    );
    assert_eq!(
        m.disasm(BASE + 6).unwrap().0,
        "LSETUP (0x800400a,0x800400e) LC1 = P1"
    );
    m.set_reg(Reg::P(0), 2);
    m.set_reg(Reg::P(1), 3);
    m.set_reg(Reg::P(2), OUT);
    m.set_reg(Reg::P(3), BASE + 0x20);
    m.set_reg(Reg::R(1), 0);
    m.set_reg(Reg::R(2), 0);
    m.set_pc(BASE);
    let mut steps = 0;
    while m.pc() != BASE + 0x10 {
        m.step().unwrap();
        steps += 1;
        assert!(steps < 200, "loop never exits (pc {:#x})", m.pc());
    }
    let n = (m.reg(Reg::P(2)) - OUT) / 8;
    let pairs = (0..n)
        .map(|i| (m.read_u32(OUT + 8 * i), m.read_u32(OUT + 8 * i + 4)))
        .collect();
    (m, pairs)
}

/// PRM: with LB0 == LB1, Loop Unit 1 is the inner loop and has priority; LC0 loops back only
/// once LC1 is exhausted.
#[test]
fn shared_loop_bottom_inner_loop_is_lc1() {
    let (m, pairs) = run_shared_bottom([0x11, 0x92], &[]); // bottom: [P2++] = R1
    assert_eq!(m.disasm(0x0800_400e).unwrap().0, "[ P2++] = R1");
    assert_eq!(pairs, vec![(1, 1), (2, 1), (3, 1), (4, 2), (5, 2), (6, 2)]);
    assert_eq!((m.reg(Reg::LC0), m.reg(Reg::LC1)), (0, 0));
}

/// Same with a CALL as the shared bottom: RETS must follow the same priority.
#[test]
fn shared_loop_bottom_call_returns_by_priority() {
    // bottom: CALL (P3); subroutine at +0x20: [P2++] = R1; RTS
    let (m, pairs) = run_shared_bottom([0x63, 0x00], &[0x11, 0x92, 0x10, 0x00]);
    assert_eq!(m.disasm(0x0800_400e).unwrap().0, "CALL ( P3 )");
    assert_eq!(pairs, vec![(1, 1), (2, 1), (3, 1), (4, 2), (5, 2), (6, 2)]);
    assert_eq!((m.reg(Reg::LC0), m.reg(Reg::LC1)), (0, 0));
}

/// LdStAbs (0xD800, 64-bit): SZ/W/Z/REG come from the fourth halfword. Firmware bytes at
/// 0x11A0000A are `d800 1fc0 a000 0200` = `[0x1FC0A000] = R0` (32-bit store).
#[test]
fn ldstabs_fields_come_from_fourth_word() {
    use bfin_emu::DefaultMmr;
    let mut m = Machine::load_elf(elf()).unwrap();
    let mut mmr = DefaultMmr::default();
    mmr.set(0x1fc0_2108, 0xcafe_f00d);
    m.set_mmr_handler(Box::new(mmr));
    assert_eq!(
        m.disasm(0x11a0_000a).unwrap(),
        ("[ 0x1fc0a000 ] = R0".into(), 8)
    );
    m.set_reg(Reg::R(0), 0x1234_5678);
    m.set_pc(0x11a0_000a);
    m.step().unwrap();
    let w = m.mmr_handler::<DefaultMmr>().unwrap().writes().to_vec();
    assert_eq!(w, vec![(0x1fc0_a000, 4, 0x1234_5678)]);
    // 0x11A001A0: d800 1fc0 2108 0000 = R0 = [0x1FC02108]
    assert_eq!(m.disasm(0x11a0_01a0).unwrap().0, "R0 = [ 0x1fc02108 ]");
    m.set_pc(0x11a0_01a0);
    m.step().unwrap();
    assert_eq!(m.reg(Reg::R(0)), 0xcafe_f00d);
}

/// PushPopReg: every pushable group-4 register decodes (0x0167 at 0x11A0019C is
/// `[--SP] = RETS` in the firmware's interrupt prologue).
#[test]
fn push_group4_registers_decode() {
    let mut m = Machine::load_elf(elf()).unwrap();
    assert_eq!(m.disasm(0x11a0_019c).unwrap().0, "[--SP] = RETS");
    for (w, txt) in [
        (0x0161u16, "[--SP] = A0.W"),
        (0x0163, "[--SP] = A1.W"),
        (0x0167, "[--SP] = RETS"),
    ] {
        m.write_bytes(0x0800_4000, &w.to_le_bytes());
        assert_eq!(m.disasm(0x0800_4000).unwrap().0, txt);
    }
    // and it executes: push RETS stores it below SP
    m.write_bytes(0x0800_4000, &0x0167u16.to_le_bytes());
    m.set_reg(Reg::SP, 0x0800_5000);
    m.set_reg(Reg::RETS, 0x1357_9bdf);
    m.set_pc(0x0800_4000);
    m.step().unwrap();
    assert_eq!(m.reg(Reg::SP), 0x0800_4ffc);
    assert_eq!(m.read_u32(0x0800_4ffc), 0x1357_9bdf);
}

/// Writes 16-bit words at `base` (plus a `JUMP.S 0` terminator so translation stops there) and
/// steps until PC reaches `end` (at most 100 steps). icicle does not support self-modifying
/// code (rewriting translated bytes fails), so each distinct program needs its own page.
fn run_words(m: &mut Machine, base: u32, words: &[u16], end: u32) {
    let bytes: Vec<u8> = words
        .iter()
        .chain(&[0x2000])
        .flat_map(|w| w.to_le_bytes())
        .collect();
    m.write_bytes(base, &bytes);
    m.set_pc(base);
    for _ in 0..100 {
        if m.pc() == end {
            return;
        }
        m.step().unwrap();
    }
    panic!("did not reach {end:#x} (pc {:#x})", m.pc());
}

/// LSETUPZ / LSETUPLEZ (Rev 2.0): a zero (Z) or non-positive (LEZ) count skips the loop body
/// entirely (PRM 8-132). Program: `LSETUP?Z (+4) LC0 = P1; R0 += 1; NOP`.
#[test]
fn lsetupz_zero_trip_skips_loop() {
    let mut m = Machine::load_elf(elf()).unwrap();
    const Z: u32 = 0x0800_4000; // LSETUPZ
    const LEZ: u32 = 0x0800_5000; // LSETUPLEZ
    for (base, second, p1, expect) in [
        (Z, 0x1402u16, 0u32, 0u32),       // P1 = 0: skipped
        (Z, 0x1402, 3, 3),                // P1 = 3: three trips
        (LEZ, 0x1802, 0, 0),              // P1 = 0: skipped
        (LEZ, 0x1802, (-2i32) as u32, 0), // P1 = -2: skipped (signed count)
        (LEZ, 0x1802, 2, 2),              // P1 = 2: two trips
    ] {
        m.set_reg(Reg::R(0), 0);
        m.set_reg(Reg::P(1), p1);
        run_words(&mut m, base, &[0xe0a2, second, 0x6408, 0x0000], base + 6);
        assert_eq!(m.reg(Reg::R(0)), expect, "{second:#x} P1={p1:#x}");
    }
    assert_eq!(m.disasm(Z).unwrap().0, "LSETUPZ (0x8004004) LC0 = P1");
    assert_eq!(m.disasm(LEZ).unwrap().0, "LSETUPLEZ (0x8005004) LC0 = P1");
    // the skip marker (LT0 bit 0) is cleared at the bottom, so a later trip is unaffected
    m.set_reg(Reg::R(0), 0);
    m.set_reg(Reg::P(1), 0);
    run_words(&mut m, Z, &[0xe0a2, 0x1402, 0x6408, 0x0000], Z + 6);
    m.set_reg(Reg::P(1), 1);
    run_words(&mut m, Z, &[0xe0a2, 0x1402, 0x6408, 0x0000], Z + 6);
    assert_eq!(m.reg(Reg::R(0)), 1);
}

/// The firmware relies on the zero trip: the CCES heap lookup FUN_080ef1ac(0) walks
/// `LSETUPLEZ ... LC0 = P1` with P1 = heap index 0 and must return the first heap (0x11903800),
/// not its successor (NULL), or `operator new` reports a fatal error during the constructors.
#[test]
fn heap_lookup_with_zero_trip_loop() {
    let mut m = Machine::load_elf(elf()).unwrap();
    m.map_ram(0x1190_3800, 0x800).unwrap(); // heap 0 lies past the loaded part of L1 data B
    assert_eq!(m.call(0x080e_f1ac, &[0], 10_000).unwrap(), 0x1190_3800);
}

/// AddSubAC0 (Dsp32Alu AOPC 25, Rev 2.0): 32-bit add/subtract with carry, used for 64-bit
/// arithmetic (0x11A079D6 in a parallel packet).
#[test]
fn add_sub_with_carry() {
    let mut m = Machine::load_elf(elf()).unwrap();
    let ac0 = 1 << 12;
    let mut run = |words: [u16; 2], r3: u32, r1: u32, carry: bool| {
        let base = 0x0800_4000 + 0x1000 * (words[1] >> 14) as u32; // one page per program
        m.set_reg(Reg::R(3), r3);
        m.set_reg(Reg::R(1), r1);
        m.set_reg(Reg::ASTAT, if carry { ac0 } else { 0 });
        run_words(&mut m, base, &words, base + 4);
        (m.reg(Reg::R(1)), m.reg(Reg::ASTAT) & ac0 != 0)
    };
    // R1 = R3 + R1 + AC0
    assert_eq!(run([0xc419, 0x0219], 0xffff_ffff, 1, true), (1, true));
    assert_eq!(run([0xc419, 0x0219], 5, 7, false), (12, false));
    // R1 = R3 - R1 + AC0 - 1
    assert_eq!(run([0xc419, 0x4219], 5, 7, true), ((-2i32) as u32, false));
    assert_eq!(run([0xc419, 0x4219], 5, 7, false), ((-3i32) as u32, false));
    assert_eq!(run([0xc419, 0x4219], 7, 5, true), (2, true));
    assert_eq!(
        m.disasm(0x11a0_79d6).unwrap().0,
        "R1 = R3 - R1 + AC0 - 1 (NS) || R0 = [P5 + 0x34] || R7 = [P4 + 0x8]"
    );
}

/// Dsp32Mac with a MAC0 result write (`Rn = A0`, 0x11A07A24) and Dsp32Mult with a MUL0 result
/// (`R0 = R0.L * R1.L (FU)`, 0x080DA944) decode and execute.
#[test]
fn mac0_and_mul0_results() {
    let mut m = Machine::load_elf(elf()).unwrap();
    assert_eq!(m.disasm(0x11a0_7a24).unwrap().0.trim(), "R2 = A0");
    assert_eq!(
        m.disasm(0x080d_a944).unwrap().0.trim(),
        "R0 = R0.L * R1.L (FU)"
    );
    const BASE: u32 = 0x0800_4000;
    // A0.W = R7; A0.X = R4; R2 = A0 (32-bit, saturating)
    m.set_reg(Reg::R(7), 0x1234_5678);
    m.set_reg(Reg::R(4), 0);
    run_words(&mut m, BASE, &[0x380f, 0x3804, 0xc00b, 0x3880], BASE + 8);
    assert_eq!(m.reg(Reg::R(2)), 0x1234_5678);
    m.set_reg(Reg::R(4), 1); // A0 = 0x1_12345678 saturates
    run_words(&mut m, BASE, &[0x380f, 0x3804, 0xc00b, 0x3880], BASE + 8);
    assert_eq!(m.reg(Reg::R(2)), 0x7fff_ffff);
    // R0 = R0.L * R1.L (FU): unsigned 16 x 16 -> 32
    m.set_reg(Reg::R(0), 0xffff);
    m.set_reg(Reg::R(1), 0xffff);
    run_words(&mut m, BASE + 0x1000, &[0xc288, 0x2001], BASE + 0x1004);
    assert_eq!(m.reg(Reg::R(0)), 0xfffe_0001);
}

/// Dsp32Mult with P = 1 (Blackfin+ 32 x 32 -> 64-bit product into a register pair), which Ghidra
/// does not decode: `R3:2 = R0 * R6 (IS,NS)` is the firmware's divide-by-10000 idiom (0x11A025A6,
/// R6 = 0x68DB8BAD) and `R1:0 = R0 * R3 (IU,NS)` multiplies magnitudes (0x11A083A8).
#[test]
fn mult64_register_pair() {
    let mut m = Machine::load_elf(elf()).unwrap();
    assert_eq!(
        m.disasm(0x11a0_25a6).unwrap().0,
        "R3 : R2 = R0 * R6 (IS,NS)"
    );
    assert_eq!(
        m.disasm(0x11a0_83a8).unwrap().0,
        "R1 : R0 = R0 * R3 (IU,NS)"
    );
    const BASE: u32 = 0x0800_4000;
    for (x, q) in [
        (123_456_789i32, 12_345i32),
        (-123_456_789, -12_345),
        (8_388_352, 838),
    ] {
        m.set_reg(Reg::R(0), x as u32);
        m.set_reg(Reg::R(6), 0x68db_8bad);
        run_words(&mut m, BASE, &[0xc279, 0x2086], BASE + 4);
        let p = (m.reg(Reg::R(3)) as u64) << 32 | m.reg(Reg::R(2)) as u64;
        assert_eq!(p as i64, x as i64 * 0x68db_8bad);
        // the firmware's quotient: (R3 >>> 12) - (R0 >>> 31)
        assert_eq!((m.reg(Reg::R(3)) as i32 >> 12) - (x >> 31), q);
    }
    m.set_reg(Reg::R(0), 0x8000_0000);
    m.set_reg(Reg::R(3), 0xffff_ffff);
    run_words(&mut m, BASE + 0x1000, &[0xc2f9, 0x2003], BASE + 0x1004);
    let p = (m.reg(Reg::R(1)) as u64) << 32 | m.reg(Reg::R(0)) as u64;
    assert_eq!(p, 0x8000_0000u64 * 0xffff_ffff);
}

/// Every instruction Ghidra disassembled in the firmware decodes in the emulator with the same
/// text, up to formatting (hex padding, `(R7:0x4)` vs `(R7:4)`, `[P1 ++ P1]` vs `[P1]`).
#[test]
fn firmware_decodes_like_ghidra() {
    fn norm(x: &str) -> String {
        let x = x.to_lowercase().replace(' ', "");
        let b: Vec<char> = x.chars().collect();
        let mut o = String::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == '0' && b.get(i + 1) == Some(&'x') {
                o.push_str("0x");
                i += 2;
                while b[i] == '0' && b.get(i + 1).is_some_and(|c| c.is_ascii_hexdigit()) {
                    i += 1;
                }
            } else {
                o.push(b[i]);
                i += 1;
            }
        }
        for n in 0..6 {
            o = o.replace(&format!("p{n}++p{n}]"), &format!("p{n}]"));
        }
        o.replace(":0x", ":")
    }
    let m = Machine::load_elf(elf()).unwrap();
    let tsv = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/ghidra_export/asm.tsv"),
    )
    .unwrap();
    let mut bad = Vec::new();
    let mut n = 0;
    for line in tsv.lines() {
        let mut f = line.split('\t');
        let addr = u32::from_str_radix(f.next().unwrap(), 16).unwrap();
        let ghidra = f.nth(1).unwrap_or("");
        if addr < 0x0500_0000 {
            continue; // ROM stubs
        }
        n += 1;
        match m.disasm(addr) {
            Ok((t, _)) if norm(&t) == norm(ghidra) => {}
            r => bad.push(format!("{addr:08x}: ghidra `{ghidra}`, emulator {r:?}")),
        }
    }
    assert!(n > 100_000, "{n} instructions");
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad[..bad.len().min(20)].join("\n")
    );
}

/// Silicon services a loop unit at an instruction only while PC == LBn; the decoder's loop-bottom
/// mark (globalset by LSETUP) is never removed. Program: `LSETUP (0x04, 0x08) LC0 = P0 (5);
/// 0x04: JUMP.S 0x0C` exits the loop at once with LC0 = 5; `0x0C: LSETUP (0x10, 0x12) LC0` moves
/// LB0 (LC0 unchanged); `0x10: JUMP.S 0x08` reaches the old bottom `0x08: <bottom>`, which must
/// run once and fall through to 0x0A (not loop back to LT0 = 0x10).
#[test]
fn stale_loop_bottom_mark_is_ignored() {
    let mut m = Machine::load_elf(elf()).unwrap();
    // bottom = R2 += 1, and bottom = CALL (P3) to `R2 += 1; RTS` at +0x20
    for (base, bottom) in [(0x0800_5000u32, 0x0063u16), (0x0800_4000, 0x640A)] {
        #[rustfmt::skip]
        let mut words = vec![
            0xE0A2, 0x0004, // 0x00 LSETUP (0x04, 0x08) LC0 = P0
            0x2004,         // 0x04 JUMP.S 0x0C
            0x0000,         // 0x06 NOP
            bottom,         // 0x08 old loop bottom
            0x2000,         // 0x0A JUMP.S 0 (end)
            0xE082, 0x0003, // 0x0C LSETUP (0x10, 0x12) LC0
            0x2FFC,         // 0x10 JUMP.S 0x08
            0x0000,         // 0x12 NOP
        ];
        words.resize(16, 0);
        words.extend([0x640A, 0x0010]); // 0x20: R2 += 1; RTS
        m.set_reg(Reg::P(0), 5);
        m.set_reg(Reg::P(3), base + 0x20);
        m.set_reg(Reg::R(2), 0);
        run_words(&mut m, base, &words, base + 0x0A);
        assert_eq!(
            m.disasm(base + 0x0C).unwrap().0,
            format!("LSETUP ({:#x},{:#x}) LC0", base + 0x10, base + 0x12)
        );
        assert_eq!(
            m.reg(Reg::R(2)),
            1,
            "bottom {bottom:#06x}: looped back at a stale mark"
        );
        assert_eq!(
            m.reg(Reg::LC0),
            5,
            "bottom {bottom:#06x}: LC0 serviced at a stale mark"
        );
    }
}

/// A zero-trip inner LSETUPZ whose bottom is shared with loop 0: the inner loop is skipped (its
/// bottom does not run) and Loop Unit 0 is still serviced at that bottom, so the outer loop
/// iterates. Program: `LSETUP (0x04, 0x0A) LC0 = P0 (2); 0x04: R1 += 1;
/// 0x06: LSETUPZ (0x0A) LC1 = P1; 0x0A: R2 += 1 (shared bottom); 0x0C: end`.
#[test]
fn zero_trip_inner_loop_at_shared_bottom_services_lc0() {
    let mut m = Machine::load_elf(elf()).unwrap();
    for (base, p1, expect) in [
        (0x0800_4000u32, 0u32, (2u32, 0u32)),
        (0x0800_5000, 3, (2, 6)),
    ] {
        m.set_reg(Reg::P(0), 2);
        m.set_reg(Reg::P(1), p1);
        m.set_reg(Reg::R(1), 0);
        m.set_reg(Reg::R(2), 0);
        #[rustfmt::skip]
        let words = [
            0xE0A2, 0x0005, // 0x00 LSETUP (0x04, 0x0A) LC0 = P0
            0x6409,         // 0x04 R1 += 1
            0xE0B2, 0x1402, // 0x06 LSETUPZ (0x0A) LC1 = P1
            0x640A,         // 0x0A R2 += 1
        ];
        run_words(&mut m, base, &words, base + 0x0C);
        assert_eq!(
            m.disasm(base + 6).unwrap().0,
            format!("LSETUPZ ({:#x}) LC1 = P1", base + 0x0A)
        );
        assert_eq!((m.reg(Reg::R(1)), m.reg(Reg::R(2))), expect, "P1 = {p1}");
        assert_eq!((m.reg(Reg::LC0), m.reg(Reg::LC1)), (0, 0));
    }
}

/// A conditional move whose condition is false at a loop bottom still loops back (PRM: the
/// sequencer loops back whenever PC == LBn and LCn > 1; the bottom instruction's own effect does
/// not matter). Firmware loop 0x11A029C0-0x11A029DE (the loop-level ramp in FUN_11a027f0) ends in
/// `IF CC R0 = R7`, false while the ramp rises or is settled: the 15-pass loop must store 15 words
/// either way.
#[test]
fn false_conditional_move_at_loop_bottom_loops_back() {
    const BUF: u32 = 0x0800_4000;
    for (x, t) in [(0, 0x4000_0000), (0x10, 0x10), (0x4000_0000, 0)] {
        let mut m = Machine::load_elf(elf()).unwrap();
        assert_eq!(m.disasm(0x11A0_29DE).unwrap().0, "IF CC R0 = R7");
        m.set_reg(Reg::P(1), BUF);
        m.set_reg(Reg::R(0), x as u32);
        m.set_reg(Reg::R(1), t as u32);
        m.set_reg(Reg::R(2), 0x51_EB85);
        m.set_reg(Reg::R(3), (-0x51_EB85i32) as u32);
        m.set_pc(0x11A0_29C0);
        let mut steps = 0;
        while m.pc() != 0x11A0_29E0 {
            m.step().unwrap();
            steps += 1;
            assert!(steps < 1000, "loop never exits");
        }
        assert_eq!(m.reg(Reg::P(1)), BUF + 15 * 4, "x {x:#x}, target {t:#x}");
        assert_eq!(m.reg(Reg::LC0), 0, "x {x:#x}, target {t:#x}");
    }
}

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

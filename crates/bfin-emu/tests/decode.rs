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

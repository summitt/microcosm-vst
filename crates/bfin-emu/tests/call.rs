use bfin_emu::{EmuError, Machine, Reg};
use std::path::{Path, PathBuf};

fn elf() -> &'static Path {
    static ELF: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ELF.get_or_init(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf"))
}

fn load() -> Machine {
    Machine::load_elf(elf()).unwrap()
}

#[test]
fn call_trivial_setter() {
    // FUN_11a0177a: *(p+0x40) = v
    let mut m = load();
    let obj = 0x0800_4000;
    m.call(0x11a0177a, &[obj, 0xdead_beef], 1000).unwrap();
    assert_eq!(m.read_u32(obj + 0x40), 0xdead_beef);
}

#[test]
fn budget_reports_pc() {
    let mut m = load();
    let e = m.call(0x080e0fb8, &[], 5000).unwrap_err(); // contains an infinite loop
    assert!(
        matches!(e, EmuError::Budget { executed: 5000, .. }),
        "{e:?}"
    );
}

#[test]
fn rom_call_is_error() {
    let mut m = load();
    let e = m
        .call(0x04022ea8, &[0x0800_4000, 0, 0x40], 100)
        .unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnimplementedRom {
                target: 0x04022ea8,
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn hle_hook_runs_and_returns() {
    let mut m = load();
    m.hook_rom(0x04022ea8, |m| {
        let a = m.reg(Reg::R(0));
        let b = m.reg(Reg::R(2));
        m.set_reg(Reg::R(0), a + b);
        Ok(())
    });
    assert_eq!(m.call(0x04022ea8, &[5, 0, 7], 100).unwrap(), 12);
}

#[test]
fn memory_roundtrip_and_unmapped() {
    let mut m = load();
    m.write_bytes(0x0800_4010, &[1, 2, 3, 4, 5]);
    assert_eq!(m.read_u8(0x0800_4012), 3);
    assert_eq!(m.read_bytes(0x0800_4010, 5), vec![1, 2, 3, 4, 5]);
    assert_eq!(m.read_u32(0x0800_4010), 0x0403_0201);
    m.write_u32(0x0800_4020, 0x1122_3344);
    assert_eq!(m.read_u32(0x0800_4020), 0x1122_3344);
}

#[test]
fn unmapped_access_is_typed_error() {
    let mut m = load();
    // P0 = 0x30000000 style unmapped read: call a function that loads from R0.
    // FUN_11a0177a writes to R0+0x40, so an unmapped object faults on write.
    let e = m.call(0x11a0177a, &[0x3000_0000, 1], 1000).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnmappedWrite {
                addr: 0x3000_0040,
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn insn_count_advances() {
    let mut m = load();
    let before = m.insn_count();
    m.call(0x11a0177a, &[0x0800_4000, 1], 1000).unwrap();
    assert!(m.insn_count() > before);
}

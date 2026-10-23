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

#[test]
fn rom_call_from_firmware_reports_return_address() {
    // FUN_080ba538: R2=0x94; R1=0; CALL.A memset (0x04022ea8) at 0x080ba548; next insn 0x080ba550.
    let mut m = load();
    let e = m.call(0x080ba538, &[0x0800_4000], 100).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnimplementedRom {
                pc: 0x080ba550,
                target: 0x04022ea8
            }
        ),
        "{e:?}"
    );
}

#[test]
fn direct_rom_call_reports_sentinel_pc() {
    let mut m = load();
    let e = m
        .call(0x04022ea8, &[0x0800_4000, 0, 0x40], 100)
        .unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnimplementedRom {
                pc: 0xFFFF_FFF0,
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn try_access_reports_unmapped() {
    let mut m = load();
    assert!(matches!(
        m.try_read_bytes(0x3000_0000, 4),
        Err(EmuError::UnmappedRead {
            addr: 0x3000_0000,
            ..
        })
    ));
    assert!(matches!(
        m.try_write_u32(0x3000_0010, 1),
        Err(EmuError::UnmappedWrite {
            addr: 0x3000_0010,
            ..
        })
    ));
    assert_eq!(m.try_read_u32(0x0800_4000).unwrap(), 0);
}

/// Hooks work at any address, not only in the ROM: a firmware CALL to a hooked function runs
/// the handler and returns to RETS. FUN_080e1fe8 is `main() { FUN_080e20ae(); return 0; }` and
/// FUN_080e20ae never returns (it starts the scheduler and spins).
#[test]
fn hook_replaces_firmware_function() {
    let mut m = load();
    m.hook(0x080e_20ae, |m| {
        m.set_reg(Reg::R(7), 0x5151);
        Ok(())
    });
    assert_eq!(m.call(0x080e_1fe8, &[], 100).unwrap(), 0);
    assert_eq!(m.reg(Reg::R(7)), 0x5151);
}

/// `run_until` stops at an address, with the same budget accounting as `call`.
#[test]
fn run_until_stops_at_address() {
    let mut m = load();
    m.set_reg(Reg::SP, 0x0800_5000);
    m.set_pc(0x080e_1fe8);
    m.run_until(0x080e_1fec, 100).unwrap(); // after LINK
    assert_eq!(m.pc(), 0x080e_1fec);
    assert!(matches!(
        m.run_until(0x1234_5678, 50),
        Err(EmuError::Budget { executed: 50, .. })
    ));
}

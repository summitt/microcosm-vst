//! Peripheral (MMR) routing to a host handler.

use bfin_emu::{mmr::DefaultMmr, EmuError, Machine, Reg};
use std::path::Path;

fn load() -> Machine {
    Machine::load_elf(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf"))
        .unwrap()
}

#[test]
fn mmr_reads_configured_values() {
    let mut m = load();
    let mut h = DefaultMmr::default();
    h.set(0x2000_1000, 0x1234_5678);
    h.set(0x1FC0_0004, 0xCAFE);
    m.set_mmr_handler(Box::new(h));
    assert_eq!(m.read_u32(0x2000_1000), 0x1234_5678);
    assert_eq!(m.read_u32(0x1FC0_0004), 0xCAFE, "core MMRs are routed too");
    assert_eq!(
        m.read_bytes(0x2000_1000, 2),
        vec![0x78, 0x56],
        "narrow reads see the low bytes"
    );
}

#[test]
fn mmr_unknown_read_is_unmapped() {
    let mut m = load();
    m.set_mmr_handler(Box::new(DefaultMmr::default()));
    assert!(matches!(
        m.try_read_u32(0x2000_2000),
        Err(EmuError::UnmappedRead {
            addr: 0x2000_2000,
            ..
        })
    ));
}

#[test]
fn mmr_records_writes() {
    let mut m = load();
    m.set_mmr_handler(Box::new(DefaultMmr::default()));
    m.write_u32(0x2000_3000, 7);
    m.write_bytes(0x2FFF_FFFE, &[1, 2]);
    let h = m.mmr_handler::<DefaultMmr>().unwrap();
    assert_eq!(h.writes(), &[(0x2000_3000, 4, 7), (0x2FFF_FFFE, 2, 0x0201)]);
    // a write does not make an unknown register readable
    assert!(matches!(
        m.try_read_u32(0x2000_3000),
        Err(EmuError::UnmappedRead {
            addr: 0x2000_3000,
            ..
        })
    ));
}

/// A write to a register registered with `set` updates its readback; a narrow write merges
/// into the 32-bit value by size (at the register address or inside its word).
#[test]
fn mmr_registered_write_reads_back_merged() {
    let mut m = load();
    let mut h = DefaultMmr::default();
    h.set(0x2000_1000, 0x1234_5678);
    m.set_mmr_handler(Box::new(h));
    m.write_u32(0x2000_1000, 0xAABB_CCDD);
    assert_eq!(m.read_u32(0x2000_1000), 0xAABB_CCDD);
    m.write_bytes(0x2000_1000, &[0x11, 0x22]);
    assert_eq!(m.read_u32(0x2000_1000), 0xAABB_2211);
    m.write_bytes(0x2000_1002, &[0x33]);
    assert_eq!(m.read_u32(0x2000_1000), 0xAA33_2211);
    assert_eq!(m.read_bytes(0x2000_1002, 2), vec![0x33, 0xAA]);
}

/// A write-1-to-clear register: writing 1s clears those bits, 0s leave them.
#[test]
fn mmr_w1c_register() {
    let mut m = load();
    let mut h = DefaultMmr::default();
    h.set_w1c(0x2004_A034, 0x3E);
    m.set_mmr_handler(Box::new(h));
    m.write_bytes(0x2004_A034, &[0x0A, 0]);
    assert_eq!(m.read_bytes(0x2004_A034, 2), vec![0x34, 0]);
    m.write_bytes(0x2004_A034, &[0xFF, 0xFF]);
    assert_eq!(m.read_bytes(0x2004_A034, 2), vec![0, 0]);
}

/// Firmware code that loads an MMR the model does not know stops with `UnmappedRead` naming
/// the address and the loading instruction, even after the firmware has written it.
#[test]
fn firmware_read_of_unknown_mmr_is_error() {
    let mut m = load();
    m.set_mmr_handler(Box::new(DefaultMmr::default()));
    // 0x11A001A0: R0 = [0x1FC02108] (IPEND), not registered.
    m.set_pc(0x11a0_01a0);
    let e = m.run_until(0x11a0_01a8, 10).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnmappedRead {
                pc: 0x11a0_01a0,
                addr: 0x1fc0_2108
            }
        ),
        "{e:?}"
    );
    // FUN_11a0177a writes 0x2008_0040; then `R0 = [P0]` (0x9100) at L2 loads it back.
    m.call(0x11a0177a, &[0x2008_0000, 0xABCD], 1000).unwrap();
    m.write_bytes(0x0800_4000, &[0x00, 0x91, 0x00, 0x20]); // R0 = [P0]; JUMP.S 0
    m.set_reg(Reg::P(0), 0x2008_0040);
    m.set_pc(0x0800_4000);
    let e = m.run_until(0x0800_4002, 10).unwrap_err();
    assert!(
        matches!(
            e,
            EmuError::UnmappedRead {
                pc: 0x0800_4000,
                addr: 0x2008_0040
            }
        ),
        "{e:?}"
    );
}

#[test]
fn mmr_access_from_firmware_code() {
    // FUN_11a0177a: *(R0 + 0x40) = R1, with R0 pointing into the system MMR space.
    let mut m = load();
    m.set_mmr_handler(Box::new(DefaultMmr::default()));
    m.call(0x11a0177a, &[0x2008_0000, 0xABCD], 1000).unwrap();
    assert_eq!(
        m.mmr_handler::<DefaultMmr>().unwrap().writes(),
        &[(0x2008_0040, 4, 0xABCD)]
    );
}

#[test]
fn mmr_range_unmapped_without_handler() {
    let m = load();
    assert!(matches!(
        m.try_read_u32(0x2000_1000),
        Err(EmuError::UnmappedRead { .. })
    ));
}

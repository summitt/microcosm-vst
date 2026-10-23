//! Peripheral (MMR) routing to a host handler.

use bfin_emu::{mmr::DefaultMmr, EmuError, Machine};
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
    // a written register reads back what was written
    assert_eq!(m.read_u32(0x2000_3000), 7);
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

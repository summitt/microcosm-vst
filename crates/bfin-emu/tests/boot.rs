//! Booting the firmware to the post-init state (C runtime, global constructors, Init_Task).

use bfin_emu::boot;
use std::path::{Path, PathBuf};

fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

#[test]
fn boot_registers_audio_callback_and_modules() {
    let m = boot::boot(&elf()).unwrap();
    assert_eq!(m.read_u32(0x1190195c), 0x11a03d20); // audio callback ptr
    assert_eq!(m.read_u8(0x11b0060c), 2); // module count
    assert_eq!(m.read_u32(m.read_u32(0x11902cc0)), 0x11b00c7c); // module 0 vtable (12-voice engine)
}

/// main and Init_Task create the FreeRTOS tasks of re/NOTES.md with the firmware's own FreeRTOS
/// code; the HLE replaces only blocking calls. (Init_Task itself has run, so its initial frame
/// is gone and it is skipped.)
#[test]
fn boot_creates_firmware_tasks() {
    let m = boot::boot(&elf()).unwrap();
    let tasks: Vec<(String, u32, u32)> = boot::tasks(&m)
        .unwrap()
        .into_iter()
        .filter(|t| t.name != "Init_Task")
        .map(|t| (t.name, t.entry, t.priority))
        .collect();
    let want = [
        ("UART_RX_H", 0x080f_0000, 6),
        ("UART_TX_H", 0x080e_0a2c, 6),
        ("Jack Even", 0x080e_0cac, 5),
        ("IO Handle", 0x080e_0b28, 4),
        ("Control E", 0x080e_0c64, 3),
        ("Audio_Pro", 0x080e_0a74, 2),
        ("SD Read", 0x080e_0cf0, 1),
    ];
    let want: Vec<(String, u32, u32)> = want.iter().map(|&(n, e, p)| (n.into(), e, p)).collect();
    assert_eq!(tasks, want);
}

/// The granular engine constructor FUN_080bfb52 fills the crossfade and grain-fade tables from
/// the ROM window generator (0x04018634): fract32 halves rising from ~0 to ~1 and falling back.
#[test]
fn boot_builds_window_tables() {
    let m = boot::boot(&elf()).unwrap();
    let tab =
        |a: u32, n: u32| -> Vec<i32> { (0..n).map(|i| m.read_u32(a + 4 * i) as i32).collect() };
    for (rise, fall, n) in [
        (0x0800_2194, 0x0800_27d4, 400),
        (0x0800_3a94, 0x0800_3db4, 200),
    ] {
        let (r, f) = (tab(rise, n), tab(fall, n));
        assert!(
            r[0] < 0x2000 && r[n as usize - 1] > 0x7ff0_0000,
            "{rise:#x}"
        ); // edge 1/I0(15)
        assert!(r.windows(2).all(|w| w[0] <= w[1]), "{rise:#x} rises");
        assert!(f.windows(2).all(|w| w[0] >= w[1]), "{fall:#x} falls");
        assert_eq!(r[0], f[n as usize - 1], "symmetric window");
    }
}

/// Boot is deterministic: same instruction count and same memory image every time.
#[test]
fn boot_is_deterministic() {
    let image = |m: &bfin_emu::Machine| {
        let mut v = m.read_bytes(0x0800_2000, 0xb_59ac); // L2 data/BSS
        v.extend(m.read_bytes(0x1190_0000, 0x8000)); // L1 data B
        v.extend(m.read_bytes(0x11b0_0000, 0x2000)); // L1 scratch (vtables, module table)
        v
    };
    let a = boot::boot(&elf()).unwrap();
    let b = boot::boot(&elf()).unwrap();
    assert_eq!(a.insn_count(), b.insn_count());
    assert!(image(&a) == image(&b));
}

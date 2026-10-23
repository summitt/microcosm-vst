//! Driving the firmware over MIDI through its own UART byte parser (re/findings/midi-input.md).

use bfin_emu::audio::process_block;
use bfin_emu::{boot, midi, Machine};
use std::path::{Path, PathBuf};

fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

/// Booted (power-up control state: normal mode, pots scanned, power-up preset load pending) and
/// engaged (CC 102 = 127).
fn boot() -> Machine {
    let mut m = boot::boot(&elf()).unwrap();
    midi::send(&mut m, &[0xB0, 102, 127]).unwrap();
    m
}

fn run_blocks(m: &mut Machine, n: usize) {
    for _ in 0..n {
        process_block(m, &[[0; 2]; 16]).unwrap();
    }
}

/// Application object (`&DAT_0800cdbc`, re/findings/presets.md).
const APP: u32 = 0x0800_CDBC;
/// app+0x324: preset index requested by FUN_080D7058, 0x472 once FUN_080DD626 has loaded it.
const NONE_PENDING: u32 = 0x472;
/// Descriptor table 0x1190173C[effect * 4 + variant] (pointers; desc+8 apply callback,
/// desc+0xC pattern steps).
const DESCRIPTORS: u32 = 0x1190_173C;

/// (requested index, effect app+0x244, variant app+0x248, selected descriptor index app+0x310)
fn snapshot_preset(m: &Machine) -> (u32, u32, u32, u8) {
    (
        m.read_u32(APP + 0x324),
        m.read_u32(APP + 0x244),
        m.read_u32(APP + 0x248),
        m.read_u8(APP + 0x310),
    )
}

/// Runs blocks until the pending preset load is done (app+0x335 cleared). A load completes
/// 12 000 samples after the request once the engine has faded out, or after 96 001 samples
/// (the power-up load, ~2 s).
fn settle(m: &mut Machine) -> usize {
    for n in 0..7_000 {
        if m.read_u8(APP + 0x335) == 0 {
            return n;
        }
        process_block(m, &[[0; 2]; 16]).unwrap();
    }
    panic!("preset load still pending after 7000 blocks");
}

/// Manual p.20: PC #21 (program 20) = MOSAIC A, PC #37 (program 36) = PATTERN A. The firmware
/// boots with preset 20 requested (FUN_080DE74E), so the test first moves to PATTERN A (a PC
/// during the pending power-up load replaces its target), then back.
#[test]
fn program_change_changes_preset_state() {
    let mut m = boot();
    assert_eq!(snapshot_preset(&m).0, 20, "power-up preset request");
    midi::send(&mut m, &[0xC0, 36]).unwrap();
    settle(&mut m);
    assert_eq!(snapshot_preset(&m), (NONE_PENDING, 9, 0, 36)); // PATTERN A
    let a = snapshot_preset(&m);
    midi::send(&mut m, &[0xC0, 20]).unwrap();
    run_blocks(&mut m, 10);
    assert_ne!(snapshot_preset(&m), a);
    assert_eq!(snapshot_preset(&m).0, 20);
    let n = settle(&mut m);
    assert!(n < 800, "MIDI preset load took {n} blocks");
    assert_eq!(snapshot_preset(&m), (NONE_PENDING, 5, 0, 20)); // MOSAIC A
    let desc = m.read_u32(DESCRIPTORS + 4 * 20);
    assert_eq!(m.read_u32(desc + 8), 0x8C04_8D94); // MOSAIC A apply (preset_registrations.tsv)
    assert_eq!(m.read_u32(desc + 0xC), 8); // 8-step pattern
}

/// A 1 s burst of plucks (decaying 220 Hz + 330 Hz notes every 250 ms) on both channels.
fn plucks() -> Vec<[i32; 2]> {
    (0..48_000)
        .map(|n| {
            let t = (n % 12_000) as f64 / 48_000.0;
            let w = |f: f64| (2.0 * std::f64::consts::PI * f * t).sin();
            let v = (0.3 * w(220.0) + 0.2 * w(330.0)) * (-t * 8.0).exp();
            let s = (v * 2_147_483_648.0) as i32;
            [s, s]
        })
        .collect()
}

/// Fully wet, knobs at mid (Activity, Shape, Filter, Time, Repeats, Space = 64), preset
/// `program` loaded, then the burst.
fn render_preset(program: u8) -> Vec<[i32; 2]> {
    let mut m = boot();
    for cc in [9, 6, 7, 8, 10, 11, 12] {
        midi::send(&mut m, &[0xB0, cc, if cc == 9 { 127 } else { 64 }]).unwrap();
    }
    midi::send(&mut m, &[0xC0, program]).unwrap();
    settle(&mut m);
    assert_eq!(m.read_u8(APP + 0x310), program);
    let input = plucks();
    let mut out = Vec::new();
    for chunk in input.chunks(16) {
        out.extend(process_block(&mut m, chunk.try_into().unwrap()).unwrap());
    }
    out
}

#[test]
fn different_presets_render_differently() {
    let (mosaic, pattern) = std::thread::scope(|s| {
        let a = s.spawn(|| render_preset(20));
        let b = s.spawn(|| render_preset(36));
        (a.join().unwrap(), b.join().unwrap())
    });
    for (name, o) in [("MOSAIC A", &mosaic), ("PATTERN A", &pattern)] {
        assert!(o.iter().any(|f| f[0] != 0), "{name} silent");
        // the wet path is stereo; the dry path is identical on both channels
        assert!(o.iter().any(|f| f[0] != f[1]), "{name} not stereo");
    }
    assert_ne!(mosaic, pattern);
}

/// CC 9 = 0 (Mix fully dry): once the dry gain has ramped up (~1500 blocks), the output is the
/// dry path of re/findings/audio-io.md: the second input word through the 35-tap input FIR
/// (taps at 0x11902F08, 17 samples late), negated, on both channels. Within 2^-20 FS of the
/// float model (the firmware's rounding is pinned exactly by tests/audio.rs).
#[test]
fn mix_zero_is_dry() {
    let mut m = boot();
    midi::send(&mut m, &[0xB0, 9, 0]).unwrap();
    run_blocks(&mut m, 1_600);
    let taps: Vec<f64> = (0..35)
        .map(|i| m.read_u32(0x1190_2f08 + 4 * i) as i32 as f64 / 2f64.powi(31))
        .collect();
    // deterministic pseudo-random input, +-0.4 FS
    let mut seed = 0x1234_5678u32;
    let x: Vec<i32> = (0..64 * 16)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed as i32) / 5) & !0xFF
        })
        .collect();
    let mut out = Vec::new();
    for c in x.chunks(16) {
        let block: Vec<[i32; 2]> = c.iter().map(|&s| [0x1234_5600, s]).collect();
        out.extend(process_block(&mut m, block.as_slice().try_into().unwrap()).unwrap());
    }
    let tol = 2f64.powi(-20);
    for (n, f) in out.iter().enumerate() {
        let model: f64 = -(0..35)
            .filter(|&k| k <= n)
            .map(|k| taps[k] * x[n - k] as f64 / 2f64.powi(31))
            .sum::<f64>();
        for y in f {
            let y = *y as f64 / 2f64.powi(31);
            assert!((y - model).abs() <= tol, "sample {n}: {y} vs {model}");
        }
    }
    assert!(out.iter().any(|f| f[0].unsigned_abs() > 0x1000_0000));
}

/// The byte parser handles running status, real-time bytes inside a message, and any channel
/// (the firmware boots in omni mode).
#[test]
fn byte_parser_running_status_realtime_and_channel() {
    let mut m = boot::boot(&elf()).unwrap();
    let raw = |m: &Machine, knob: u32| m.read_u8(m.read_u32(knob) + 2);
    // Mix (knob 0x0800410C) = 64, then Repeats (0x08004104) = 100 by running status with a
    // MIDI clock byte in the middle of the message, then Space (0x08004114) on channel 5.
    midi::send(&mut m, &[0xB0, 9, 64, 11, 0xF8, 100, 0xB4, 12, 33]).unwrap();
    assert_eq!(raw(&m, 0x0800_410C), 64);
    assert_eq!(raw(&m, 0x0800_4104), 100);
    assert_eq!(raw(&m, 0x0800_4114), 33);
    // midi::cc is the same path
    midi::cc(&mut m, 9, 5).unwrap();
    assert_eq!(raw(&m, 0x0800_410C), 5);
    // a Program Change requests the preset at once (loaded later by the control tick)
    midi::pc(&mut m, 36).unwrap();
    assert_eq!(m.read_u32(APP + 0x32C), 36); // target of the pending load (DAT_0800d0e8)
}

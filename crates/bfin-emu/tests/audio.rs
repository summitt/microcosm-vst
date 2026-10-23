//! One audio block in, one block out (re/findings/audio-io.md).

use bfin_emu::audio::process_block;
use bfin_emu::{boot, Machine};
use std::path::{Path, PathBuf};

fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

fn cc(m: &mut Machine, num: u8, val: u8) {
    bfin_emu::midi::cc(m, num, val).unwrap();
}

/// The post-boot firmware is bypassed (true-bypass relay, DSP output muted), so it outputs
/// silence for any input (`post_boot_state_is_bypassed`). The fixture engages the effect
/// (CC 102 = 127) and sets Mix fully dry (CC 9 = 0; also the power-up value, re/findings/
/// midi-input.md) through the firmware's MIDI input, so the dry path is audible.
fn boot() -> Machine {
    let mut m = boot::boot(&elf()).unwrap();
    cc(&mut m, 102, 127);
    cc(&mut m, 9, 0);
    m
}

#[test]
fn silence_in_silence_out() {
    let mut m = boot();
    for _ in 0..100 {
        assert_eq!(process_block(&mut m, &[[0; 2]; 16]).unwrap(), [[0; 2]; 16]);
    }
}

#[test]
fn impulse_produces_output() {
    // impulse 0.5 FS, then 3000 silent blocks (1 s); some output sample is non-zero
    let mut m = boot();
    let mut imp = [[0; 2]; 16];
    imp[0] = [0x4000_0000; 2];
    let mut any = process_block(&mut m, &imp)
        .unwrap()
        .iter()
        .any(|f| f[0] != 0);
    for _ in 0..3000 {
        any |= process_block(&mut m, &[[0; 2]; 16])
            .unwrap()
            .iter()
            .any(|f| f[0] != 0);
    }
    assert!(any);
}

#[test]
fn block_cost_is_bounded() {
    let mut m = boot();
    let c0 = m.insn_count();
    process_block(&mut m, &[[0; 2]; 16]).unwrap();
    assert!(m.insn_count() - c0 < 200_000);
}

/// Without the fixture's CCs (pedal bypassed) the output is silent even for a full-scale input.
#[test]
fn post_boot_state_is_bypassed() {
    let mut m = boot::boot(&elf()).unwrap();
    let loud = [[0x4000_0000, -0x4000_0000]; 16];
    for _ in 0..64 {
        assert_eq!(process_block(&mut m, &loud).unwrap(), [[0; 2]; 16]);
    }
}

/// Each block advances the firmware's sample clock (0x11B00968, read by the voice engines) by
/// 16, as the SPORT TX interrupt FUN_11a05a10 does, and the ring index 0x11902B80 by one (the
/// callback advances it itself).
#[test]
fn block_advances_sample_clock_and_ring_index() {
    let mut m = boot();
    let (clk, idx) = (m.read_u32(0x11b0_0968), m.read_u8(0x1190_2b80));
    for _ in 0..20 {
        process_block(&mut m, &[[0; 2]; 16]).unwrap();
    }
    assert_eq!(m.read_u32(0x11b0_0968), clk + 20 * 16);
    assert_eq!(m.read_u8(0x1190_2b80), (idx + 20) & 0xf);
}

/// Rounds `v / 2^sh` to nearest, ties to even.
fn rne(v: i64, sh: u32) -> i64 {
    let (q, rem, half) = (v >> sh, v & ((1 << sh) - 1), 1i64 << (sh - 1));
    q + (rem > half || (rem == half && q & 1 == 1)) as i64
}

/// Collects `blocks` output blocks for `first` followed by silence.
fn response(m: &mut Machine, first: &[[i32; 2]; 16], blocks: usize) -> Vec<[i32; 2]> {
    let mut out = process_block(m, first).unwrap().to_vec();
    for _ in 1..blocks {
        out.extend(process_block(m, &[[0; 2]; 16]).unwrap());
    }
    out
}

/// The dry path in the fixture state, once the dry gain has ramped from 0 to unity (FUN_11a027f0,
/// about 1500 blocks): input mode +0x50 = 0 is mono from the second word of each frame (the first
/// is ignored), the 35-tap linear-phase FIR at 0x11902F08 filters it (centre tap 17 samples late),
/// and the output, the same on both channels, is its negation (the callback negates on input and
/// not on output). Exact to the codec LSB: in firmware terms (input negated) the FIR result `z` is
/// rounded to nearest-even and then passes a unity gain (0x7FFFFFFF) through a truncating
/// multiply, so positive `z` lose one LSB (`floor(z * (1 - 2^-31))`).
#[test]
fn dry_path_is_negated_fir_of_second_input() {
    let mut m = boot();
    for _ in 0..1600 {
        process_block(&mut m, &[[0; 2]; 16]).unwrap();
    }
    let taps: Vec<i64> = (0..35)
        .map(|i| m.read_u32(0x1190_2f08 + 4 * i) as i32 as i64)
        .collect();
    let mut imp = [[0; 2]; 16];
    imp[0] = [0x4000_0000, 0];
    assert!(response(&mut m, &imp, 4).iter().all(|f| *f == [0, 0]));
    imp[0] = [0, 0x4000_0000]; // 0.5 FS = codec word 0x400000
    let out = response(&mut m, &imp, 4);
    for (n, f) in out.iter().enumerate() {
        let z = taps.get(n).map_or(0, |&h| rne(-h * 0x40_0000, 31)); // firmware sees -x
        let y = (z * 0x7fff_ffff) >> 31 << 8;
        assert_eq!(*f, [y as i32; 2], "sample {n}");
    }
    assert_eq!(out[17][0] as u32, 0xc86d_6400); // centre tap 0x6F253900 / 2, negated
}

/// `process_block_checked` tells a block the callback produced (`Some`) from one it did not
/// (`None`, silence from `process_block`): with the audio-enable byte 0x11901940 cleared the
/// task skips the callback.
#[test]
fn checked_block_reports_skipped_callback() {
    let mut m = boot();
    let x = [[0x1000_0000; 2]; 16];
    assert!(bfin_emu::audio::process_block_checked(&mut m, &x)
        .unwrap()
        .is_some());
    m.write_bytes(0x1190_1940, &[0]);
    assert_eq!(
        bfin_emu::audio::process_block_checked(&mut m, &x).unwrap(),
        None
    );
    assert_eq!(process_block(&mut m, &x).unwrap(), [[0; 2]; 16]);
}

/// After boot and engage the dry gain fades in (0.5 s) and the power-up load is pending, so the
/// gains are not settled; they settle only after the load (which fades the gains down and back
/// up) has completed, and then stay settled on silence.
#[test]
fn gains_settle_after_power_up_load() {
    use bfin_emu::{audio::gains_settled, midi::preset_load_pending};
    let mut m = boot();
    assert!(!gains_settled(&m).unwrap());
    let mut n = 0;
    while preset_load_pending(&m).unwrap() || !gains_settled(&m).unwrap() {
        process_block(&mut m, &[[0; 2]; 16]).unwrap();
        n += 1;
        assert!(n < 9_000, "never settled");
    }
    assert!(n > 5_900, "settled before the power-up load: {n}");
    assert_eq!(bfin_emu::midi::loaded_preset(&m).unwrap(), 20);
    for _ in 0..100 {
        process_block(&mut m, &[[0; 2]; 16]).unwrap();
        assert!(gains_settled(&m).unwrap());
    }
}

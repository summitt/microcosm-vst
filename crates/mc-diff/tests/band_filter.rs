//! The band filter (`mc_dsp::chain::band_filter`) against the firmware's FUN_11a06d34 and its
//! setters FUN_11a06e9a / FUN_11a06ee4 / FUN_11a06e12 / FUN_11a06f2e
//! (re/findings/chain-filters.md §1–2).
//!
//! Every call of FUN_11a06d34 in the audio callback is captured with its state struct and its
//! input and output buffers, sorted by state pointer (one instance per call site) and replayed in
//! Rust from the decoded before-state: the output buffer and the after-state must match bit for
//! bit. The setters are called directly on the fixture machine over the port protocol's sweep.

use bfin_emu::{Machine, Reg};
use mc_diff::decode::{decode_band_filter, BAND_FILTER_LEN};
use mc_diff::{assert_words_eq, capture_calls, mosaic_a, noise_block, read_i32s, region};
use mc_dsp::chain::band_filter::BandFilter;
use mc_dsp::fixed::Fr32;

const BAND_FILTER: u32 = 0x11A0_6D34;
const SET_HIGHPASS: u32 = 0x11A0_6E9A;
const SET_LOWPASS: u32 = 0x11A0_6EE4;
const SET_CUTOFFS: u32 = 0x11A0_6E12;
const SET_BANDWIDTH: u32 = 0x11A0_6F2E;
const AUDIO_OBJ: u32 = 0x0800_4780;
/// The five instances, by audio-object offset: the input filter (main process step 5), the
/// granular engine's input and output filters, and the two in the reverb stage FUN_11a02c94.
const SITES: [(&str, u32); 5] = [
    ("input obj+0x164C", 0x164C),
    ("granular in obj+0x1700", 0x1700),
    ("granular out obj+0x173C", 0x173C),
    ("reverb obj+0x154C", 0x154C),
    ("reverb obj+0x1588", 0x1588),
];
/// One buffer: 16 words of the left channel, then 16 of the right.
const BUF: u32 = 0x80;
/// Scratch RAM for the setter calls' stack.
const SCRATCH: u32 = 0x6000_0000;
const SCRATCH_LEN: u32 = 0x1_0000;
const SETTER_BUDGET: u64 = 50_000;

fn halves(b: &[u8]) -> ([Fr32; 16], [Fr32; 16]) {
    let w = read_i32s(b);
    (
        std::array::from_fn(|i| w[i]),
        std::array::from_fn(|i| w[16 + i]),
    )
}

/// Captures every band-filter call of `blocks` blocks and replays it; returns the number of
/// calls per site (in [`SITES`] order).
fn check(
    m: &mut Machine,
    what: &str,
    blocks: usize,
    input: impl FnMut() -> [[i32; 2]; 16],
) -> [usize; 5] {
    let records = capture_calls(
        m,
        BAND_FILTER,
        3,
        |a| vec![(a[0], BAND_FILTER_LEN as u32), (a[1], BUF), (a[2], BUF)],
        blocks,
        input,
        usize::MAX,
    )
    .expect("capturing FUN_11a06d34");
    let mut per_site = [0; 5];
    for (i, r) in records.iter().enumerate() {
        let (state, inp, out) = (r.args[0], r.args[1], r.args[2]);
        let site = SITES
            .iter()
            .position(|&(_, off)| AUDIO_OBJ + off == state)
            .unwrap_or_else(|| panic!("{what}: call {i}: unknown state pointer {state:#010x}"));
        per_site[site] += 1;
        let what = format!("{what}: {}", SITES[site].0);

        let before = region(&r.before, state, BAND_FILTER_LEN);
        let after = region(&r.after, state, BAND_FILTER_LEN);
        let mut f = decode_band_filter(before);
        let (mut l, mut rr) = halves(region(&r.before, inp, BUF as usize));
        f.process(&mut l, &mut rr);

        let (el, er) = halves(region(&r.after, out, BUF as usize));
        assert_words_eq(&format!("{what}: out L"), i, &el, &l);
        assert_words_eq(&format!("{what}: out R"), i, &er, &rr);
        let expected = decode_band_filter(after);
        assert_words_eq(&format!("{what}: state"), i, &expected.state, &f.state);
        assert_eq!(expected, f, "{what}, call {i}: after-state");
        assert_eq!(
            &before[0x28..],
            &after[0x28..],
            "{what}, call {i}: bytes +0x28.. are not written"
        );
    }
    per_site
}

/// Port protocol capture: 64 blocks of noise on MOSAIC A, every instance as the preset sets it
/// (the granular filters are bypassed there).
#[test]
fn band_filter_matches_firmware_at_every_site() {
    let mut m = mosaic_a();
    let mut seed = 0xBA4D_F117_u64;
    let n = check(&mut m, "mosaic-a", 64, || noise_block(&mut seed));
    for (site, &count) in SITES.iter().zip(&n) {
        assert!(count >= 64, "{}: {count} calls", site.0);
    }
}

/// Every instance filtering (bypass cleared) with its own cutoffs, set through the firmware's
/// setters; and full-scale input for the saturating paths.
#[test]
fn band_filter_matches_firmware_with_every_site_active() {
    let mut m = setter_machine();
    let cutoffs = [
        (0.2f32, 0.8f32),
        (0.0, 1.0),
        (0.45, 0.55),
        (0.9, 0.1),
        (1.0, 1.0),
    ];
    for (&(_, off), &(hp, lp)) in SITES.iter().zip(&cutoffs) {
        let obj = AUDIO_OBJ + off;
        m.write_bytes(obj + 0x28, &[0]);
        m.call(
            SET_CUTOFFS,
            &[obj, hp.to_bits(), lp.to_bits()],
            SETTER_BUDGET,
        )
        .unwrap();
    }
    let mut seed = 0x0A11_5173_u64;
    let n = check(&mut m, "all active", 64, || noise_block(&mut seed));
    for (site, &count) in SITES.iter().zip(&n) {
        assert!(count >= 64, "{}: {count} calls", site.0);
    }
    let mut seed = 0xF5_u64;
    let mut k = 0;
    check(&mut m, "full scale", 16, || {
        let mut b = noise_block(&mut seed);
        for s in b.iter_mut().flatten() {
            k += 1;
            *s = match k % 5 {
                0 => i32::MIN,
                1 => 0x7FFF_FF00,
                _ => s.wrapping_mul(2) & !0xFF,
            };
        }
        b
    });
}

/// A fixture machine with scratch RAM for the setters' stack.
fn setter_machine() -> Machine {
    let mut m = mosaic_a();
    m.map_ram(SCRATCH, SCRATCH_LEN).unwrap();
    m.set_reg(Reg::SP, SCRATCH + SCRATCH_LEN - 64);
    m
}

/// The port protocol's setter sweep: all 128 CC values `i / 127` plus 0.25, 0.5 and 0.75.
fn sweep() -> Vec<f32> {
    (0..=127)
        .map(|i| i as f32 / 127.0)
        .chain([0.25, 0.5, 0.75])
        .collect()
}

/// Calls a firmware setter on the input filter's struct and the Rust setter on its decoded
/// copy, then compares the whole struct.
fn check_setter(name: &str, func: u32, args: &[f32], rust: impl Fn(&mut BandFilter)) {
    thread_local! {
        static M: std::cell::RefCell<Option<Machine>> = const { std::cell::RefCell::new(None) };
    }
    M.with(|cell| {
        let mut cell = cell.borrow_mut();
        let m = cell.get_or_insert_with(setter_machine);
        let obj = AUDIO_OBJ + 0x164C;
        let mut f = decode_band_filter(&m.read_bytes(obj, BAND_FILTER_LEN));
        let mut call_args = vec![obj];
        call_args.extend(args.iter().map(|a| a.to_bits()));
        m.call(func, &call_args, SETTER_BUDGET).unwrap();
        rust(&mut f);
        let fw = decode_band_filter(&m.read_bytes(obj, BAND_FILTER_LEN));
        assert_eq!(
            (
                fw.highpass_coef,
                fw.lowpass_coef,
                fw.highpass.to_bits(),
                fw.lowpass.to_bits()
            ),
            (
                f.highpass_coef,
                f.lowpass_coef,
                f.highpass.to_bits(),
                f.lowpass.to_bits()
            ),
            "{name}({args:?}): (hp coef, lp coef, hp, lp)"
        );
        assert_eq!(fw, f, "{name}({args:?})");
    });
}

#[test]
fn set_highpass_matches_firmware() {
    for x in sweep() {
        check_setter("set_highpass", SET_HIGHPASS, &[x], |f| f.set_highpass(x));
    }
}

#[test]
fn set_lowpass_matches_firmware() {
    for x in sweep() {
        check_setter("set_lowpass", SET_LOWPASS, &[x], |f| f.set_lowpass(x));
    }
}

#[test]
fn set_cutoffs_matches_firmware() {
    for x in sweep() {
        for (hp, lp) in [(x, 1.0 - x), (x, x)] {
            check_setter("set_cutoffs", SET_CUTOFFS, &[hp, lp], |f| {
                f.set_cutoffs(hp, lp)
            });
        }
    }
}

#[test]
fn set_bandwidth_matches_firmware() {
    for x in sweep()
        .into_iter()
        .chain([-0.5, 0.009, 0.01, 0.011, 1.5, 3.0])
    {
        check_setter("set_bandwidth", SET_BANDWIDTH, &[x], |f| f.set_bandwidth(x));
    }
}

/// `BandFilter::new()` is the struct the setters give for "full band", as the fixture's
/// granular filters hold it (hp 0, lp 1).
#[test]
fn new_matches_firmware_full_band() {
    let m = mosaic_a();
    let mut fw = decode_band_filter(&m.read_bytes(AUDIO_OBJ + 0x1700, BAND_FILTER_LEN));
    assert_eq!(
        (fw.highpass, fw.lowpass),
        (0.0, 1.0),
        "fixture obj+0x1700 settings"
    );
    fw.state = [0; 8];
    fw.bypass = false;
    assert_eq!(fw, BandFilter::new());
}

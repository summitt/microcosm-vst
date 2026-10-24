//! `MicrocosmEngine` behaviour the firmware comparison does not cover (Review Focus 2, 4, 5):
//! preset switching mid-audio, the decay of the tails after loud input, and the render speed.

use std::time::Instant;

use mc_dsp::{
    Actions, BlockContext, ControlState, Engine, MicrocosmEngine, PresetId, BLOCK, PRESET_COUNT,
};

const CTX: BlockContext = BlockContext {
    tempo_bpm: 120.0,
    beat: 0.0,
    playing: false,
    jumped: false,
};
const RATE: usize = 48_000;

/// A deterministic noise source (uniform, peak `amp`).
struct Noise(u64);

impl Noise {
    fn next(&mut self, amp: f32) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let u = (self.0 >> 40) as f32 / (1u64 << 24) as f32;
        amp * (2.0 * u - 1.0)
    }
}

/// The effect fully in: Mix wet, the effect's knobs up, a long reverb.
fn wet_controls() -> ControlState {
    ControlState {
        mix: 0.8,
        activity: 0.7,
        repeats: 0.7,
        space: 0.6,
        ..ControlState::default()
    }
}

/// Runs `blocks` blocks of `input(block, frame)` (mono, both channels), calling `each` on every
/// output block.
fn run(
    e: &mut MicrocosmEngine,
    c: &ControlState,
    blocks: usize,
    mut input: impl FnMut(usize) -> f32,
    mut each: impl FnMut(&MicrocosmEngine, &[[f32; 2]; BLOCK]),
) {
    for _ in 0..blocks {
        let mut io: [[f32; 2]; BLOCK] = std::array::from_fn(|_| {
            let x = input(0);
            [x, x]
        });
        e.process_block(&mut io, &CTX, c, Actions::empty());
        each(e, &io);
    }
}

/// Past the power-up preset load (about 2 s) and its fades.
fn booted(c: &ControlState) -> MicrocosmEngine {
    let mut e = MicrocosmEngine::new();
    run(&mut e, c, 3 * RATE / BLOCK, |_| 0.0, |_, _| {});
    e
}

#[test]
fn preset_switch_storm_stays_bounded() {
    let mut c = wet_controls();
    let mut e = booted(&c);
    let mut noise = Noise(0x5707_3E5E);
    let mut pick = Noise(0x0009_E5E7);
    let blocks_per_switch = RATE / 10 / BLOCK;
    let mut peak = 0.0f32;
    let mut most_voices = 0;
    let (mut loads, mut loaded) = (0, e.layer.loaded);
    for k in 0..100 {
        let p = ((pick.next(1.0) + 1.0) * 0.5 * f32::from(PRESET_COUNT)) as u8;
        c.preset = PresetId(p.min(PRESET_COUNT - 1));
        // Every fourth switch lands on MOSAIC, so voices are running when the next one comes.
        if k % 4 == 0 {
            c.preset = PresetId(20 + (k / 4 % 4) as u8);
        }
        run(
            &mut e,
            &c,
            blocks_per_switch,
            |_| noise.next(0.9),
            |e, io| {
                for &x in io.iter().flatten() {
                    assert!(x.is_finite(), "switch {k}: non-finite output");
                    peak = peak.max(x.abs());
                }
                most_voices = most_voices.max(e.grain.count_active());
                assert!(
                    e.grain.count_active() <= e.grain.voice_budget.max(1),
                    "switch {k}: {} voices over the budget {}",
                    e.grain.count_active(),
                    e.grain.voice_budget
                );
                if e.layer.loaded != loaded {
                    loaded = e.layer.loaded;
                    loads += 1;
                }
            },
        );
    }
    eprintln!("peak {peak}, most active voices {most_voices}, {loads} preset loads");
    assert!(peak <= 1.0, "peak {peak}");
    assert!(most_voices > 0, "no voice ever ran");
    // A request while a change is pending only replaces its target, so the loads come about
    // every 250 ms (the load waits 12 000 samples), not every switch.
    assert!(loads >= 20, "{loads} loads");
}

/// dBFS of a level (1.0 = full scale).
fn dbfs(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

#[test]
fn silence_after_noise_decays() {
    let c = wet_controls();
    let mut e = booted(&c);
    let mut noise = Noise(0x000D_ECA7);
    let mut loud = 0.0f64;
    run(
        &mut e,
        &c,
        5 * RATE / BLOCK,
        |_| noise.next(0.9),
        |_, io| {
            for &x in io.iter().flatten() {
                loud = loud.max(f64::from(x.abs()));
            }
        },
    );
    assert!(dbfs(loud) > -20.0, "the effect is not running: peak {loud}");
    // 30 s of silence; then one more second, which must stay below -80 dBFS throughout.
    let mut late_peak = 0.0f64;
    let mut late_sq = 0.0f64;
    let mut n = 0usize;
    let blocks = 31 * RATE / BLOCK;
    let late = 30 * RATE / BLOCK;
    let mut b = 0;
    run(
        &mut e,
        &c,
        blocks,
        |_| 0.0,
        |_, io| {
            if b >= late {
                for &x in io.iter().flatten() {
                    late_peak = late_peak.max(f64::from(x.abs()));
                    late_sq += f64::from(x).powi(2);
                    n += 1;
                }
            }
            b += 1;
        },
    );
    let rms = (late_sq / n as f64).sqrt();
    eprintln!(
        "30 s after the input: peak {:.1} dBFS, rms {:.1} dBFS",
        dbfs(late_peak),
        dbfs(rms)
    );
    assert!(dbfs(late_peak) < -80.0, "peak {:.1} dBFS", dbfs(late_peak));
}

/// Copies a playing voice into every free slot (keeping each slot's index), so all 12 voices
/// render: the MOSAIC launcher stops at 9.
fn fill_voices(e: &mut MicrocosmEngine) {
    let Some(src) = e.grain.voices.iter().position(|v| v.active == 1) else {
        return;
    };
    let model = e.grain.voices[src].clone();
    for v in e.grain.voices.iter_mut().filter(|v| v.active == 0) {
        let index = v.index;
        v.clone_from(&model);
        v.index = index;
    }
}

#[test]
#[ignore = "timing: run in release (`cargo test --release -- --include-ignored`)"]
fn renders_ten_times_realtime() {
    let c = ControlState {
        activity: 1.0,
        repeats: 1.0,
        ..wet_controls()
    };
    let mut e = booted(&c);
    let mut noise = Noise(0xFA57);
    // Warm up until a grain plays.
    let mut warm = 0;
    while e.grain.count_active() == 0 {
        let mut io: [[f32; 2]; BLOCK] = std::array::from_fn(|_| {
            let x = noise.next(0.9);
            [x, x]
        });
        e.process_block(&mut io, &CTX, &c, Actions::empty());
        warm += 1;
        assert!(warm < 20 * RATE / BLOCK, "no grain started");
    }
    let blocks = 10 * RATE / BLOCK;
    let (mut full, mut voice_blocks) = (0, 0);
    let start = Instant::now();
    for b in 0..blocks {
        fill_voices(&mut e);
        let n = e.grain.count_active();
        full += usize::from(n == 12);
        voice_blocks += n as usize;
        // Bursts keep the onsets coming.
        let on = (b / 40) % 2 == 0;
        let mut io: [[f32; 2]; BLOCK] = std::array::from_fn(|_| {
            let x = if on { noise.next(0.9) } else { 0.0 };
            [x, x]
        });
        e.process_block(&mut io, &CTX, &c, Actions::empty());
    }
    let secs = start.elapsed().as_secs_f64();
    eprintln!(
        "10 s of audio in {secs:.3} s; 12 voices playing in {full} of {blocks} blocks, {:.1} on \
         average",
        voice_blocks as f64 / blocks as f64
    );
    assert!(full > blocks * 9 / 10, "{full} of {blocks} blocks with 12 voices");
    assert!(secs < 1.0, "{secs:.3} s");
}

/// A preset without a ported program (an unported factory preset or a user slot) runs the
/// shared chain with the grain engine silent, also right after MOSAIC.
#[test]
fn unported_presets_silence_the_grain_engine() {
    for preset in [0u8, 19, 24, 44, 59] {
        let mut c = wet_controls();
        let mut e = booted(&c);
        let mut noise = Noise(0x0DD + u64::from(preset));
        let mut voiced = 0;
        run(&mut e, &c, 3 * RATE / BLOCK, |_| noise.next(0.9), |e, _| {
            voiced += usize::from(e.grain.count_active() > 0)
        });
        assert!(voiced > 0, "MOSAIC A never played");
        c.preset = PresetId(preset);
        // The change: 250 ms, the fades, the 400 ms release.
        run(&mut e, &c, RATE / BLOCK, |_| noise.next(0.9), |_, _| {});
        let (mut grains, mut out) = (0, 0.0f32);
        run(&mut e, &c, 3 * RATE / BLOCK, |_| noise.next(0.9), |e, io| {
            grains += e.grain.count_active();
            out = io.iter().flatten().fold(out, |m, x| m.max(x.abs()));
        });
        assert_eq!(e.layer.loaded, u32::from(preset), "preset {preset} not loaded");
        assert_eq!(e.layer.callback, None, "preset {preset}: a program still runs");
        assert_eq!(grains, 0, "preset {preset}: grains played");
        assert!(out > 0.01, "preset {preset}: the chain is silent ({out})");
    }
}

#[test]
fn reports_dry_latency_and_looper_status() {
    let mut e = MicrocosmEngine::new();
    assert_eq!(e.latency(), 17);
    let c = ControlState {
        looper_on: true,
        ..ControlState::default()
    };
    let mut io = [[0.0; 2]; BLOCK];
    e.process_block(&mut io, &CTX, &c, Actions::empty());
    assert_eq!(e.status().looper, mc_dsp::LooperState::Armed);
    assert!(mc_dsp::is_ported(PresetId(20)) && mc_dsp::is_ported(PresetId(23)));
    assert!(!mc_dsp::is_ported(PresetId(19)) && !mc_dsp::is_ported(PresetId(44)));
}

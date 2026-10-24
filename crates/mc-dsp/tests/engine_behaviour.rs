//! `MicrocosmEngine` behaviour the firmware comparison does not cover (Plan 3 Review Focus 2, 4,
//! 5; Plan 4 Review Focus 1, 3): preset switching mid-audio, the decay of the tails after loud
//! input, the render speed, Hold held for a minute and Hold automated rapidly.

use std::time::Instant;

use mc_dsp::{
    Actions, BlockContext, ControlState, Engine, MicrocosmEngine, PresetId, Subdivision, BLOCK,
    PRESET_COUNT,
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

/// The output clamp of the main process (±obj+0xD0 = 0x7B876B of 2^23).
const CLAMP: f32 = 0x7B_876B as f32 / 8_388_608.0;

/// Wet only (Mix fully clockwise: the dry gain is 0), so only the effect path is heard.
fn wet_only() -> ControlState {
    ControlState {
        mix: 1.0,
        ..wet_controls()
    }
}

#[test]
fn preset_switch_storm_stays_bounded() {
    // 8X: a step every 62.5 ms, so MOSAIC builds up voices between the switches.
    let mut c = ControlState {
        activity: 1.0,
        repeats: 1.0,
        subdivision: Subdivision::Octuple,
        ..wet_controls()
    };
    let mut e = booted(&c);
    let mut noise = Noise(0x5707_3E5E);
    let mut pick = Noise(0x0009_E5E7);
    let blocks_per_switch = RATE / 10 / BLOCK;
    let (mut peak, mut clamped, mut saturated) = (0.0f32, 0, 0);
    let (mut most_voices, mut busy_switches) = (0, 0);
    let (mut loads, mut loaded) = (0, e.layer.loaded);
    // A switch every 100 ms for 10 s. Each second starts with seven switches that all land on
    // one MOSAIC variant (the same preset: no change), so voices build up, then three switches
    // to random presets, which come while they play.
    for k in 0..100 {
        if k % 10 < 7 {
            c.preset = PresetId(20 + (k / 10 % 4) as u8);
        } else {
            let p = ((pick.next(1.0) + 1.0) * 0.5 * f32::from(PRESET_COUNT)) as u8;
            c.preset = PresetId(p.min(PRESET_COUNT - 1));
            busy_switches += usize::from(e.grain.count_active() >= 3);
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
                    clamped += usize::from(x.abs() >= CLAMP);
                }
                // The effect signal before the wet gain and the output clamp.
                saturated += e
                    .grain
                    .out_l
                    .iter()
                    .chain(&e.grain.out_r)
                    .filter(|&&x| x == i32::MAX || x == i32::MIN)
                    .count();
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
    eprintln!(
        "peak {peak}, {clamped} samples at the clamp, {saturated} saturated effect samples, most \
         active voices {most_voices}, {busy_switches} switches with 3+ voices, {loads} loads"
    );
    // Effect volume 1.0 (the firmware's power-on) peaks at 0.905: below the clamp, with no
    // sample at it (asserted next).
    assert!(peak < 0.93, "peak {peak} (the clamp is {CLAMP})");
    assert_eq!((clamped, saturated), (0, 0), "the signal ran into a limit");
    assert!(most_voices >= 4, "at most {most_voices} voices");
    assert!(
        busy_switches >= 3,
        "{busy_switches} switches came while 3+ voices played"
    );
    // A request while a change is pending only replaces its target, so the loads come about
    // every 250 ms (the load waits 12 000 samples), not every switch.
    assert!(loads >= 15, "{loads} loads");
}

/// dBFS of a level (1.0 = full scale).
fn dbfs(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

/// Peak and RMS (dBFS) and the mean (codec LSBs) of one output channel's window.
#[derive(Debug, Default)]
struct Window {
    peak: f64,
    sq: f64,
    sum: f64,
    n: usize,
}

impl Window {
    fn add(&mut self, x: f32) {
        let x = f64::from(x);
        self.peak = self.peak.max(x.abs());
        self.sq += x * x;
        self.sum += x;
        self.n += 1;
    }

    fn rms_db(&self) -> f64 {
        dbfs((self.sq / self.n as f64).sqrt())
    }

    fn mean_lsb(&self) -> f64 {
        self.sum / self.n as f64 * 8_388_608.0
    }
}

#[test]
fn silence_after_noise_decays() {
    // Wet only: everything heard comes through the effect (grains, reverb, filter).
    let c = wet_only();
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
    // 41 s of silence in 1 s windows (left channel).
    let mut windows: Vec<Window> = (0..41).map(|_| Window::default()).collect();
    let per_window = RATE / BLOCK;
    let mut b = 0;
    run(
        &mut e,
        &c,
        41 * per_window,
        |_| 0.0,
        |_, io| {
            for f in io {
                windows[b / per_window].add(f[0]);
            }
            b += 1;
        },
    );
    let w = &windows;
    eprintln!(
        "after the input: rms {:.1} / {:.1} / {:.1} / {:.1} dBFS at 0 / 5 / 15 / 40 s; last \
         second peak {:.1} dBFS, mean {:.2} LSB",
        w[0].rms_db(),
        w[5].rms_db(),
        w[15].rms_db(),
        w[40].rms_db(),
        dbfs(w[40].peak),
        w[40].mean_lsb()
    );
    let levels: Vec<f64> = w.iter().map(|x| x.rms_db().round()).collect();
    eprintln!("rms per second: {levels:?}");
    assert!(w[0].rms_db() > -60.0, "no tail: {:.1} dBFS", w[0].rms_db());
    // MOSAIC replays the recorded noise for a while, so the level is not monotone; it must end
    // by 30 s and not come back (Large Hall, the firmware's power-on reverb mode, has the
    // longest tail: quiet from 26 s, settled to its DC level by 36 s).
    let quiet_from = (0..41)
        .find(|&k| w[k..].iter().all(|x| dbfs(x.peak) < -80.0))
        .unwrap_or(41);
    assert!(
        quiet_from <= 30,
        "still above -80 dBFS at second {}",
        quiet_from - 1
    );
    // What remains is a constant (DC, re/findings/engine.md §1.3), not a limit-cycle hum: in
    // each of the last 5 seconds the peak is the mean (within 1 LSB).
    for (k, x) in w.iter().enumerate().skip(36) {
        let peak_lsb = x.peak * 8_388_608.0;
        assert!(
            (peak_lsb - x.mean_lsb().abs()).abs() <= 1.0,
            "second {k}: peak {peak_lsb:.1} LSB, mean {:.1} LSB",
            x.mean_lsb()
        );
    }
    assert!(
        dbfs(w[40].peak) < -80.0,
        "peak {:.1} dBFS",
        dbfs(w[40].peak)
    );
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
    assert!(
        full > blocks * 9 / 10,
        "{full} of {blocks} blocks with 12 voices"
    );
    assert!(secs < 1.0, "{secs:.3} s");
}

/// A preset without a ported program (an unported factory preset or a user slot) runs the
/// shared chain with the grain engine silent, also right after MOSAIC.
#[test]
fn unported_presets_silence_the_grain_engine() {
    for preset in [0u8, 19, 24, 44, 59] {
        // Wet only: the output after the change is the shared effect chain alone.
        let mut c = wet_only();
        let mut e = booted(&c);
        let mut noise = Noise(0x0DD + u64::from(preset));
        let mut voiced = 0;
        run(
            &mut e,
            &c,
            3 * RATE / BLOCK,
            |_| noise.next(0.9),
            |e, _| voiced += usize::from(e.grain.count_active() > 0),
        );
        assert!(voiced > 0, "MOSAIC A never played");
        c.preset = PresetId(preset);
        // The change: 250 ms, the fades, the 400 ms release.
        run(&mut e, &c, RATE / BLOCK, |_| noise.next(0.9), |_, _| {});
        let (mut grains, mut late, mut b) = (0, 0.0f32, 0);
        let phase = e.pitch_mod.phase;
        run(
            &mut e,
            &c,
            3 * RATE / BLOCK,
            |_| noise.next(0.9),
            |e, io| {
                grains += e.grain.count_active();
                if b >= 2 * RATE / BLOCK {
                    late = io.iter().flatten().fold(late, |m, x| m.max(x.abs()));
                }
                b += 1;
            },
        );
        assert_eq!(
            e.layer.loaded,
            u32::from(preset),
            "preset {preset} not loaded"
        );
        assert_eq!(
            e.layer.callback, None,
            "preset {preset}: a program still runs"
        );
        assert_eq!(grains, 0, "preset {preset}: grains played");
        // The shared chain is open and running: the change's fades are back at unity and the
        // global pitch modulation keeps moving. Its input is the grain engine's output, so with
        // the engine silent the wet path carries only the tails (re/findings/engine.md §4):
        // wet only, the last second stays below -26 dBFS (0.05; with the firmware's power-on
        // effect volume 1.0 and Large Hall the tails peak at 0.033, -30 dBFS).
        let g = &e.gains;
        assert_eq!(
            (g.engine_in.value, g.engine_out.value, g.fx_out.value),
            (i32::MAX, i32::MAX, i32::MAX),
            "preset {preset}: the effect path is not open"
        );
        assert_ne!(
            e.pitch_mod.phase, phase,
            "preset {preset}: the pitch mod stopped"
        );
        assert!(
            late < 0.05,
            "preset {preset}: the wet path is not silent ({late})"
        );
    }
}

/// A user-slot request that comes while a factory preset's apply is still deferred (its load
/// landed in a subdivision change's mode ticks, which run no case 2) must not let that
/// program's apply run after the user slot has loaded.
#[test]
fn user_slot_after_a_deferred_apply_runs_no_program() {
    let mut c = wet_controls();
    let mut e = booted(&c);
    let subs = [Subdivision::Quarter, Subdivision::Half];
    c.preset = PresetId(21);
    let mut deferred = false;
    for b in 0..2 * RATE / BLOCK {
        // Change the subdivision every block, so the load lands in a subdivision change.
        c.subdivision = subs[b % 2];
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &CTX, &c, Actions::empty());
        if e.layer.loaded == 21 && e.layer.apply_pending {
            deferred = true;
            break;
        }
    }
    assert!(deferred, "the MOSAIC B load never left its apply deferred");
    c.preset = PresetId(44);
    let mut user_loaded = false;
    for _ in 0..2 * RATE / BLOCK {
        let mut io = [[0.0; 2]; BLOCK];
        e.process_block(&mut io, &CTX, &c, Actions::empty());
        user_loaded |= e.layer.loaded == 44;
        if user_loaded {
            assert_eq!(
                e.layer.callback, None,
                "a program runs after the user slot loaded"
            );
        }
    }
    assert!(user_loaded, "the user slot never loaded");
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

/// A digest of the grain engine's record buffer (to see whether anything was written).
fn record_digest(e: &MicrocosmEngine) -> u64 {
    let n = mc_dsp::voice::voice::RECORD_LEN;
    (0..n).fold(0xCBF2_9CE4_8422_2325u64, |h, i| {
        let (l, r) = e.grain.record.read(i);
        let w = (u64::from(l as u32) << 32) | u64::from(r as u32);
        (h ^ w).wrapping_mul(0x100_0000_01B3)
    })
}

/// Review Focus 1: Hold engaged on noise, then 60 s of silence in. The capture fades and
/// stops 0x60000 samples (8.2 s) after the engage: from then on the record buffer and the
/// record level stay as they are. The frozen grains keep playing it, finite and bounded.
#[test]
fn hold_for_a_minute_stays_frozen_and_bounded() {
    let c = wet_only();
    let mut e = booted(&c);
    let mut noise = Noise(0x401D_0060);
    let mut io = [[0.0f32; 2]; BLOCK];
    let mut feed = |e: &mut MicrocosmEngine, c: &ControlState, blocks: usize, loud: bool| {
        let mut w = Window::default();
        for _ in 0..blocks {
            for f in io.iter_mut() {
                let x = if loud { noise.next(0.5) } else { 0.0 };
                *f = [x, x];
            }
            e.process_block(&mut io, &CTX, c, Actions::empty());
            for f in &io {
                assert!(f[0].is_finite() && f[1].is_finite(), "non-finite output");
                assert!(
                    f[0].abs() <= 1.0 && f[1].abs() <= 1.0,
                    "output {f:?} past full scale"
                );
                w.add(f[0]);
            }
        }
        w
    };
    feed(&mut e, &c, 2 * RATE / BLOCK, true);
    let held = ControlState { hold: true, ..c };
    let engaged_at = e.clock.clock.sample_clock;
    feed(&mut e, &held, RATE / BLOCK, true);
    assert!(e.status().hold && e.grain.hold == 1, "Hold not engaged");
    // Silence from 1 s on; the capture ends 8.2 s after the engage.
    feed(&mut e, &held, 7 * RATE / BLOCK, false);
    let mut stopped = None;
    let mut late = Window::default();
    // After iteration `s`, `s` seconds of silence have run.
    for s in 8..=60 {
        let w = feed(&mut e, &held, RATE / BLOCK, false);
        let since = e.clock.clock.sample_clock.wrapping_sub(engaged_at);
        if since > 0x6_0000 && stopped.is_none() {
            stopped = Some((record_digest(&e), e.grain.record_level));
        }
        if s > 50 {
            late.sq += w.sq;
            late.n += w.n;
        }
    }
    let (digest, level) = stopped.expect("the hold never passed 8.2 s");
    assert_eq!(
        record_digest(&e),
        digest,
        "the record buffer changed after the capture stopped"
    );
    assert_eq!(
        e.grain.record_level, level,
        "the record level moved after the capture stopped"
    );
    // The fade's level at the stop: (1 - 1e-5)^381 216 ≈ 0.022 of full.
    let g = f64::from(level) / f64::from(i32::MAX);
    assert!((0.015..0.03).contains(&g), "record level {g} at the stop");
    assert!(e.status().hold, "Hold dropped");
    let rms = late.rms_db();
    eprintln!("held, 50-60 s of silence: RMS {rms:.1} dBFS, record level at the stop {g:.4}");
    assert!(rms > -60.0, "the frozen grains went quiet: {rms:.1} dBFS");
}

/// Review Focus 3: a host toggling Hold every 10 ms for 10 s, on noise: finite, bounded
/// output, and the engine's Hold is the last value sent.
#[test]
fn hold_toggle_storm_stays_bounded() {
    let c = wet_only();
    let mut e = booted(&c);
    let mut noise = Noise(0x401D_5707);
    let mut c = c;
    let per_toggle = RATE / 100 / BLOCK;
    let mut peak = 0.0f32;
    let mut clamped = 0usize;
    for b in 0..10 * RATE / BLOCK {
        if b % per_toggle == 0 {
            c.hold = !c.hold;
        }
        let mut io: [[f32; 2]; BLOCK] = std::array::from_fn(|_| {
            let x = noise.next(0.5);
            [x, x]
        });
        e.process_block(&mut io, &CTX, &c, Actions::empty());
        for f in &io {
            assert!(
                f[0].is_finite() && f[1].is_finite(),
                "block {b}: non-finite output"
            );
            peak = peak.max(f[0].abs()).max(f[1].abs());
            clamped += usize::from(f[0].abs() >= CLAMP) + usize::from(f[1].abs() >= CLAMP);
        }
        assert_eq!(e.status().hold, c.hold, "block {b}: status().hold");
    }
    eprintln!("toggle storm peak {peak}, {clamped} samples at the clamp");
    // The output clamp bounds every sample, so `peak <= CLAMP` cannot fail: the storm must stay
    // clear of it (measured peak 0.77), with no sample at the clamp.
    assert!(peak < 0.9, "peak {peak} (the clamp is {CLAMP})");
    assert_eq!(clamped, 0, "the storm ran into the output clamp");
}

/// `Actions::HOLD_RELEASE` (the bypass's and the copy's release, Ruling P2) drops Hold after
/// the block's control changes; an unchanged `ControlState::hold = true` does not engage it
/// again, and only its next off→on edge does.
#[test]
fn hold_release_action_drops_hold_until_the_next_edge() {
    let c = wet_only();
    let mut e = booted(&c);
    let mut noise = Noise(0x401D_0E1E);
    let held = ControlState { hold: true, ..c };
    let mut block = |e: &mut MicrocosmEngine, c: &ControlState, a: Actions| {
        let mut io: [[f32; 2]; BLOCK] = std::array::from_fn(|_| {
            let x = noise.next(0.5);
            [x, x]
        });
        e.process_block(&mut io, &CTX, c, a);
    };
    block(&mut e, &held, Actions::empty());
    assert!(e.status().hold && e.grain.hold == 1, "Hold not engaged");
    block(&mut e, &held, Actions::HOLD_RELEASE);
    assert!(
        !e.status().hold && e.grain.hold == 0,
        "the action did not release Hold"
    );
    assert!(
        !e.clock.hold.led.running || e.clock.hold.led.stop_pending,
        "the LED still blinks"
    );
    for _ in 0..100 {
        block(&mut e, &held, Actions::empty());
        assert!(
            !e.status().hold,
            "an unchanged hold = true engaged Hold again"
        );
    }
    // A control change and the release in one block: the release comes after it.
    block(&mut e, &c, Actions::empty());
    block(&mut e, &held, Actions::HOLD_RELEASE);
    assert!(
        !e.status().hold,
        "the release ran before the block's Hold change"
    );
    block(&mut e, &c, Actions::empty());
    block(&mut e, &held, Actions::empty());
    assert!(
        e.status().hold && e.grain.hold == 1,
        "off→on did not engage Hold again"
    );
}

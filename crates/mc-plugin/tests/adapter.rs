use mc_dsp::{
    Actions, BlockContext, ControlState, DryEngine, Engine, EngineStatus, LooperState, BLOCK,
};
use mc_plugin::adapter::{AdapterSettings, HostAdapter};
use mc_plugin::transport::HostTransport;
use std::f64::consts::PI;

const UNITY: AdapterSettings = AdapterSettings {
    input_gain: 1.0,
    output_gain: 1.0,
    bypass: false,
};
const NO_TRANSPORT: HostTransport = HostTransport {
    tempo: None,
    beat: None,
    playing: false,
};

/// Runs `left`/`right` through the adapter in host buffers whose sizes cycle through `sizes`.
fn run<E: Engine>(
    a: &mut HostAdapter<E>,
    left: &[f32],
    right: &[f32],
    sizes: &[usize],
    settings: &AdapterSettings,
) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (left.to_vec(), right.to_vec());
    let controls = ControlState::default();
    let (mut pos, mut i) = (0, 0);
    while pos < l.len() {
        let n = sizes[i % sizes.len()].min(l.len() - pos);
        a.process(
            &mut l[pos..pos + n],
            &mut r[pos..pos + n],
            &NO_TRANSPORT,
            &controls,
            Actions::empty(),
            settings,
        );
        pos += n;
        i += 1;
    }
    (l, r)
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        })
        .collect()
}

fn sine(n: usize, freq: f64, rate: f64) -> Vec<f32> {
    (0..n)
        .map(|i| (2.0 * PI * freq * i as f64 / rate).sin() as f32 * 0.5)
        .collect()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn adapter_48k_is_exact_delay() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    assert_eq!(a.latency_host_samples(), 16);
    let x = noise(2000, 1);
    let (l, r) = run(&mut a, &x, &x, &[100], &UNITY);
    for n in 0..2000 {
        let want = if n >= 16 { x[n - 16] } else { 0.0 };
        assert_eq!(l[n].to_bits(), want.to_bits(), "L frame {n}");
        assert_eq!(r[n].to_bits(), want.to_bits(), "R frame {n}");
    }
}

#[test]
fn adapter_mono_sums_input() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    let (l, r) = run(&mut a, &[1.0; 500], &[0.0; 500], &[64], &UNITY);
    for n in 16..500 {
        assert_eq!(l[n], 0.5, "L frame {n}");
        assert_eq!(r[n], 0.5, "R frame {n}");
    }
}

#[test]
fn adapter_44k1_impulse_lands_at_reported_latency() {
    let mut a = HostAdapter::new(DryEngine::default(), 44_100.0, 1024);
    let lat = a.latency_host_samples() as usize;
    assert!(lat <= 441, "latency {lat} > 441");
    let mut x = vec![0.0f32; 4000];
    x[1000] = 1.0;
    let (l, r) = run(&mut a, &x, &x, &[128], &UNITY);
    for out in [&l, &r] {
        let (idx, peak) =
            out.iter().enumerate().fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            );
        assert!(
            idx.abs_diff(1000 + lat) <= 1,
            "peak at {idx}, expected {}",
            1000 + lat
        );
        assert!((0.8..=1.05).contains(&peak), "peak amplitude {peak}");
    }
}

#[test]
fn adapter_odd_buffer_sizes_are_seamless() {
    let rate = 44_100.0;
    let len = 4 * 44_100;
    let x = sine(len, 1000.0, rate);
    let mut a = HostAdapter::new(DryEngine::default(), rate as f32, 1024);
    let mut b = HostAdapter::new(DryEngine::default(), rate as f32, 1024);
    let lat = a.latency_host_samples() as usize;
    let (odd, _) = run(&mut a, &x, &x, &[1, 511, 64, 1024, 17], &UNITY);
    let (even, _) = run(&mut b, &x, &x, &[256], &UNITY);
    for n in 0..len {
        assert!(
            (odd[n] - even[n]).abs() <= 1e-6,
            "frame {n}: {} vs {}",
            odd[n],
            even[n]
        );
    }
    let start = lat + 4410;
    let residual: Vec<f32> = (start..len).map(|n| odd[n] - x[n - lat]).collect();
    let db = 20.0 * (rms(&residual) / rms(&x[start - lat..len - lat])).log10();
    assert!(db < -60.0, "residual {db:.1} dB");
}

#[test]
fn adapter_96k_roundtrip_level() {
    let rate = 96_000.0;
    let len = 96_000;
    let x = sine(len, 440.0, rate);
    let mut a = HostAdapter::new(DryEngine::default(), rate as f32, 1024);
    let lat = a.latency_host_samples() as usize;
    let (l, _) = run(&mut a, &x, &x, &[480], &UNITY);
    let start = lat + 9600;
    let db = 20.0 * (rms(&l[start..]) / rms(&x[start - lat..len - lat])).log10();
    assert!(db.abs() <= 0.1, "level change {db:.3} dB");
}

#[test]
fn adapter_sanitises_non_finite_input() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    let x = noise(1500, 7);
    let (mut l_in, mut r_in) = (x.clone(), x.clone());
    l_in[500] = f32::NAN;
    r_in[700] = f32::INFINITY;
    let (l, r) = run(&mut a, &l_in, &r_in, &[128], &UNITY);
    assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    for n in 717..1500 {
        assert_eq!(l[n], x[n - 16], "L frame {n}");
        assert_eq!(r[n], x[n - 16], "R frame {n}");
    }
}

#[test]
fn adapter_bypass_is_latency_aligned() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    let bypass = AdapterSettings {
        bypass: true,
        ..UNITY
    };
    let (xl, xr) = (noise(1000, 3), noise(1000, 4));
    let (l, r) = run(&mut a, &xl, &xr, &[100], &bypass);
    for n in 0..1000 {
        let (wl, wr) = if n >= 16 {
            (xl[n - 16], xr[n - 16])
        } else {
            (0.0, 0.0)
        };
        assert_eq!(l[n], wl, "L frame {n}");
        assert_eq!(r[n], wr, "R frame {n}");
    }
}

/// Records the actions of every block it processes.
#[derive(Default)]
struct ActionRecorder {
    seen: Vec<Actions>,
}

impl Engine for ActionRecorder {
    fn reset(&mut self) {}
    fn latency(&self) -> u32 {
        0
    }
    fn process_block(
        &mut self,
        _: &mut [[f32; 2]; BLOCK],
        _: &BlockContext,
        _: &ControlState,
        actions: Actions,
    ) {
        self.seen.push(actions);
    }
    fn status(&self) -> EngineStatus {
        EngineStatus {
            looper: LooperState::Off,
            loop_pos_s: 0.0,
            loop_len_s: 0.0,
            hold: false,
            reverse: false,
        }
    }
}

#[test]
fn adapter_actions_reach_one_block() {
    let controls = ControlState::default();
    let count = |a: &HostAdapter<ActionRecorder>, act: Actions| {
        a.engine().seen.iter().filter(|s| s.contains(act)).count()
    };

    let mut a = HostAdapter::new(ActionRecorder::default(), 48_000.0, 1024);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    a.process(
        &mut l,
        &mut r,
        &NO_TRANSPORT,
        &controls,
        Actions::RECORD,
        &UNITY,
    );
    assert_eq!(a.engine().seen.len(), 4);
    assert_eq!(count(&a, Actions::RECORD), 1);

    let mut a = HostAdapter::new(ActionRecorder::default(), 48_000.0, 1024);
    let (mut l, mut r) = (vec![0.0; 1], vec![0.0; 1]);
    a.process(
        &mut l,
        &mut r,
        &NO_TRANSPORT,
        &controls,
        Actions::STOP,
        &UNITY,
    );
    for _ in 0..63 {
        a.process(
            &mut l,
            &mut r,
            &NO_TRANSPORT,
            &controls,
            Actions::empty(),
            &UNITY,
        );
    }
    assert_eq!(a.engine().seen.len(), 4);
    assert_eq!(count(&a, Actions::STOP), 1);
}

#[test]
fn adapter_context_follows_transport() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    let controls = ControlState::default();
    let beat_at = |frame: usize| 4.0 + frame as f64 * 2.0 / 48_000.0;
    let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
    for buf in 0..10 {
        let n0 = buf * 480;
        let host = HostTransport {
            tempo: Some(120.0),
            beat: Some(beat_at(n0)),
            playing: true,
        };
        a.process(&mut l, &mut r, &host, &controls, Actions::empty(), &UNITY);
        let last_block_start = ((n0 + 480) / BLOCK - 1) * BLOCK;
        let ctx = a.last_context();
        assert!(
            (ctx.beat - beat_at(last_block_start)).abs() < 1e-9,
            "buffer {buf}: {}",
            ctx.beat
        );
        assert!(ctx.playing);
        assert_eq!(ctx.tempo_bpm, 120.0);
    }
    let beat = a.last_context().beat;
    assert!(
        (4.2 - 2.0 * 16.0 * 2.0 / 48_000.0..=4.2).contains(&beat),
        "final beat {beat}"
    );
}

#[test]
fn adapter_bypass_switch_crossfades() {
    let mut a = HostAdapter::new(DryEngine::default(), 48_000.0, 1024);
    let controls = ControlState::default();
    let (mut out_l, mut out_r) = (Vec::new(), Vec::new());
    for buf in 0..50 {
        // Bypass engaged for frames 1000..3000 (buffers of 100).
        let settings = AdapterSettings {
            bypass: (10..30).contains(&buf),
            ..UNITY
        };
        let (mut l, mut r) = (vec![1.0; 100], vec![0.0; 100]);
        a.process(
            &mut l,
            &mut r,
            &NO_TRANSPORT,
            &controls,
            Actions::empty(),
            &settings,
        );
        out_l.extend(l);
        out_r.extend(r);
    }
    for n in 17..5000 {
        let (dl, dr) = (out_l[n] - out_l[n - 1], out_r[n] - out_r[n - 1]);
        assert!(
            dl.abs() <= 0.01 && dr.abs() <= 0.01,
            "click at frame {n}: {dl} {dr}"
        );
    }
    for n in 1000 + 480 + 16..3000 {
        assert_eq!(
            (out_l[n], out_r[n]),
            (1.0, 0.0),
            "frame {n} not fully bypassed"
        );
    }
    // Release: engine input fades in (480), waits latency + settle (16 + 64), output fades (480).
    for n in 3000 + 480 + 16 + 64 + 480..5000 {
        assert_eq!(
            (out_l[n], out_r[n]),
            (0.5, 0.5),
            "frame {n} not fully processed"
        );
    }
}

/// Steady 0.5 on both channels, bypass toggled on and off: the level must stay within 1 dB of
/// the steady state through both transitions (wet and dry carry the same signal here).
fn bypass_toggle_level(rate: f32, sizes: &[usize]) {
    let mut a = HostAdapter::new(DryEngine::default(), rate, 1024);
    let controls = ControlState::default();
    let total = rate as usize; // 1 s
    let (on_at, off_at) = (total / 4, total / 2);
    let (mut out, mut pos, mut i) = (Vec::new(), 0usize, 0usize);
    while pos < total {
        let n = sizes[i % sizes.len()].min(total - pos);
        let settings = AdapterSettings {
            bypass: (on_at..off_at).contains(&pos),
            ..UNITY
        };
        let (mut l, mut r) = (vec![0.5f32; n], vec![0.5f32; n]);
        a.process(&mut l, &mut r, &NO_TRANSPORT, &controls, Actions::empty(), &settings);
        out.extend(l.iter().zip(&r).map(|(l, r)| (*l, *r)));
        pos += n;
        i += 1;
    }
    let settle = a.latency_host_samples() as usize + 256;
    let lo = 0.5 * 10f32.powf(-1.0 / 20.0);
    let hi = 0.5 * 10f32.powf(1.0 / 20.0);
    let min = out[settle..].iter().map(|(l, r)| l.min(*r)).fold(f32::MAX, f32::min);
    let max = out[settle..].iter().map(|(l, r)| l.max(*r)).fold(f32::MIN, f32::max);
    eprintln!(
        "{rate} Hz: level range {:+.3} .. {:+.3} dB",
        20.0 * (min / 0.5).log10(),
        20.0 * (max / 0.5).log10()
    );
    for (n, (l, r)) in out.iter().enumerate().skip(settle) {
        let dir = if n < off_at { "engage" } else { "release" };
        assert!(
            (lo..=hi).contains(l) && (lo..=hi).contains(r),
            "{rate} Hz, {dir}: frame {n} level {l} {r} ({:.2} dB)",
            20.0 * (l.min(*r) / 0.5).log10()
        );
    }
}

#[test]
fn adapter_bypass_toggle_keeps_level_44k1() {
    bypass_toggle_level(44_100.0, &[512, 511, 1, 300]);
}

#[test]
fn adapter_bypass_toggle_keeps_level_48k() {
    bypass_toggle_level(48_000.0, &[512, 7, 128]);
}

#[test]
fn adapter_bypass_toggle_keeps_level_96k() {
    bypass_toggle_level(96_000.0, &[1024, 333]);
}

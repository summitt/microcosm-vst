use mc_dsp::{BLOCK, SAMPLE_RATE};
use mc_plugin::transport::{HostTransport, TransportClock};

fn host(tempo: f64, beat: f64) -> HostTransport {
    HostTransport {
        tempo: Some(tempo),
        beat: Some(beat),
        playing: true,
    }
}
fn step(tempo: f64) -> f64 {
    BLOCK as f64 * tempo / 60.0 / SAMPLE_RATE as f64
}

#[test]
fn advances_one_block() {
    let mut c = TransportClock::new();
    c.begin_buffer(&host(120.0, 0.0), 0.0);
    let a = c.next_block();
    let b = c.next_block();
    assert_eq!(a.beat, 0.0);
    assert!(a.jumped);
    assert!((b.beat - 16.0 * 2.0 / 48000.0).abs() < 1e-12);
    assert!(!b.jumped);
}

#[test]
fn stays_locked_across_buffers() {
    let mut c = TransportClock::new();
    let mut n = 0u64;
    for buf in 0..30u64 {
        let hb = (buf * 512) as f64 * 2.0 / 48000.0;
        c.begin_buffer(&host(120.0, hb), 0.0);
        for _ in 0..32 {
            let ctx = c.next_block();
            let want = (n * 16) as f64 * 2.0 / 48000.0;
            assert!((ctx.beat - want).abs() < 1e-9);
            assert_eq!(ctx.jumped, n == 0);
            n += 1;
        }
    }
}

#[test]
fn loop_back_reanchors() {
    let mut c = TransportClock::new();
    let mut hb = 0.0;
    while hb < 8.0 {
        c.begin_buffer(&host(120.0, hb), 0.0);
        for _ in 0..32 {
            c.next_block();
        }
        hb += 512.0 * 2.0 / 48000.0;
    }
    c.begin_buffer(&host(120.0, 0.0), 0.0);
    let ctx = c.next_block();
    assert_eq!(ctx.beat, 0.0);
    assert!(ctx.jumped);
}

#[test]
fn stopped_free_runs() {
    let mut c = TransportClock::new();
    c.begin_buffer(&host(90.0, 1.0), 0.0);
    let a = c.next_block();
    c.begin_buffer(
        &HostTransport {
            tempo: None,
            beat: None,
            playing: false,
        },
        0.0,
    );
    let b = c.next_block();
    let d = c.next_block();
    assert!(!b.playing && !d.playing);
    assert!(!b.jumped);
    assert_eq!(b.tempo_bpm, 90.0);
    assert!((b.beat - (a.beat + step(90.0))).abs() < 1e-12);
    assert!((d.beat - (b.beat + step(90.0))).abs() < 1e-12);
}

#[test]
fn no_tempo_defaults_to_120() {
    let mut c = TransportClock::new();
    c.begin_buffer(
        &HostTransport {
            tempo: None,
            beat: None,
            playing: true,
        },
        0.0,
    );
    assert_eq!(c.next_block().tempo_bpm, 120.0);
}

#[test]
fn offset_shifts_beat() {
    let mut c = TransportClock::new();
    c.begin_buffer(&host(120.0, 4.0), -0.01);
    assert!((c.next_block().beat - (4.0 - 0.02)).abs() < 1e-12);
}

#[test]
fn playing_without_position_reports_not_playing() {
    let mut c = TransportClock::new();
    c.begin_buffer(
        &HostTransport {
            tempo: Some(100.0),
            beat: None,
            playing: true,
        },
        0.0,
    );
    assert!(!c.next_block().playing);
    c.begin_buffer(
        &HostTransport {
            tempo: None,
            beat: Some(f64::NAN),
            playing: true,
        },
        0.0,
    );
    assert!(!c.next_block().playing);
}

/// Tempo automation: a ramp 60 → 240 BPM over 20 s and back. The host reports the exact beat
/// at each 512-sample buffer; every engine block's beat stays within one 1 ms control tick (48
/// samples) of the true position (R20's bound), and no block reports a jump.
#[test]
fn tempo_ramp_stays_within_one_tick() {
    const BUF: usize = 512;
    let sr = SAMPLE_RATE as f64;
    let ramp = 20.0 * sr;
    let tempo_at = |n: f64| {
        let t = n % (2.0 * ramp);
        let x = if t < ramp { t / ramp } else { 2.0 - t / ramp };
        60.0 + 180.0 * x
    };
    // The true beat at sample n: the integral of tempo / 60 / sr, sample by sample.
    let total = (40.0 * sr) as usize;
    let mut beats = Vec::with_capacity(total + 1);
    let mut b = 0.0f64;
    for n in 0..=total {
        beats.push(b);
        b += tempo_at(n as f64) / 60.0 / sr;
    }
    let mut c = TransportClock::new();
    let mut worst = 0.0f64;
    for buf in 0..total / BUF {
        let n0 = buf * BUF;
        c.begin_buffer(&host(tempo_at(n0 as f64), beats[n0]), 0.0);
        for k in 0..BUF / BLOCK {
            let n = n0 + k * BLOCK;
            let ctx = c.next_block();
            let err = (ctx.beat - beats[n]).abs() * 60.0 / tempo_at(n as f64) * sr;
            worst = worst.max(err);
            assert!(err <= 48.0, "sample {n}: {err:.1} samples off");
            assert_eq!(ctx.jumped, n == 0, "sample {n}: jump reported");
        }
    }
    eprintln!("worst error {worst:.2} samples");
}

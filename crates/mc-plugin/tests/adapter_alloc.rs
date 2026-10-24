//! `HostAdapter::process` must not allocate (real-time safety).

use assert_no_alloc::assert_no_alloc;
use mc_dsp::{Actions, ControlState, DryEngine};
use mc_plugin::adapter::{AdapterSettings, HostAdapter};
use mc_plugin::transport::HostTransport;

#[test]
fn process_does_not_allocate() {
    let controls = ControlState::default();
    let host = HostTransport {
        tempo: Some(120.0),
        beat: Some(0.0),
        playing: true,
    };
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut a = HostAdapter::new(DryEngine::default(), rate, 1024);
        let (mut l, mut r) = (vec![0.1f32; 1024], vec![-0.1f32; 1024]);
        // nih-plug's `assert_process_allocs` allocator aborts on allocation in this scope.
        assert_no_alloc(|| {
            for (i, n) in [1usize, 511, 64, 1024, 17]
                .iter()
                .cycle()
                .take(200)
                .enumerate()
            {
                let settings = AdapterSettings {
                    input_gain: 1.0,
                    output_gain: 1.0,
                    bypass: i % 40 >= 20,
                };
                a.process(
                    &mut l[..*n],
                    &mut r[..*n],
                    &host,
                    &controls,
                    Actions::RECORD,
                    &settings,
                );
            }
            a.reset();
        });
    }
}

#[test]
fn plugin_engine_does_not_allocate() {
    use mc_plugin::engine::PluginEngine;
    let host = HostTransport {
        tempo: Some(120.0),
        beat: Some(0.0),
        playing: true,
    };
    // MOSAIC with its effect up, so voices launch while the scope is checked.
    let controls = ControlState {
        mix: 0.8,
        activity: 0.9,
        repeats: 0.8,
        ..ControlState::default()
    };
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut e = PluginEngine::new(rate, 1024);
        let mut s = 1u32;
        let mut l: Vec<f32> = (0..1024)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let mut r = l.clone();
        assert_no_alloc(|| {
            for (i, n) in [1usize, 511, 64, 1024, 17]
                .iter()
                .cycle()
                .take(400)
                .enumerate()
            {
                let settings = AdapterSettings {
                    input_gain: 1.0,
                    output_gain: 1.0,
                    bypass: i % 160 >= 150,
                };
                e.process(&mut l[..*n], &mut r[..*n], &host, &controls, Actions::empty(), &settings);
                if i == 200 {
                    e.reset();
                }
            }
            e.reset();
        });
    }
}

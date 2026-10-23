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

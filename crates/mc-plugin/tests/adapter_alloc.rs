//! `HostAdapter::process` must not allocate (real-time safety).

use mc_dsp::{Actions, ControlState, DryEngine};
use mc_plugin::adapter::{AdapterSettings, HostAdapter};
use mc_plugin::transport::HostTransport;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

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
        let before = ALLOCS.with(Cell::get);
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
        assert_eq!(
            ALLOCS.with(Cell::get),
            before,
            "allocated during process at {rate} Hz"
        );
    }
}

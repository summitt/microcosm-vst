use mc_plugin::Microcosm;
use nih_plug::prelude::*;

/// Number of parameter IDs in the Task 4 table.
const PARAM_COUNT: usize = 40;

#[test]
fn plugin_metadata() {
    assert_eq!(Microcosm::NAME, "Microcosm");
    assert_eq!(Microcosm::VENDOR, "Panic Signals");
    assert_eq!(Microcosm::VST3_CLASS_ID, *b"HologramMcosmV01");
    assert_eq!(Microcosm::default().params().param_map().len(), PARAM_COUNT);
}

#[test]
fn status_atomics_round_trip() {
    use mc_dsp::{BlockContext, EngineStatus, LooperState};
    use mc_plugin::shared::Shared;
    let shared = Shared::default();
    let ctx = BlockContext {
        tempo_bpm: 97.5,
        beat: 12.25,
        playing: true,
        jumped: false,
    };
    let status = EngineStatus {
        looper: LooperState::Overdubbing,
        loop_pos_s: 1.5,
        loop_len_s: 4.0,
        hold: true,
        reverse: true,
    };
    shared.status.store_from(&ctx, &status, 123, 0b101, true);
    let s = shared.status.load();
    assert_eq!(s.tempo_bpm, 97.5);
    assert_eq!(s.beat, 12.25);
    assert!(s.playing);
    assert_eq!(s.looper, LooperState::Overdubbing);
    assert_eq!((s.loop_pos_s, s.loop_len_s), (1.5, 4.0));
    assert_eq!((s.latency, s.overridden), (123, 0b101));
    assert_eq!((s.hold, s.reverse, s.hold_sent), (true, true, true));
    assert_eq!(s.engine(), status);
    shared.status.store_from(&ctx, &EngineStatus { hold: false, reverse: false, ..status }, 0, 0, false);
    let s = shared.status.load();
    assert_eq!((s.hold, s.reverse, s.hold_sent), (false, false, false));
    assert_eq!(s.buffers, 2, "one per store");
}

/// The Hold status the editor syncs from is one word: one store, one load (no torn read of
/// Hold against `hold_sent` and the buffer count).
#[test]
fn hold_word_packs_one_consistent_status() {
    use mc_plugin::shared::HoldWord;
    for bits in 0..8u32 {
        for buffers in [0, 1, 5, (1 << 29) - 1] {
            let w = HoldWord {
                hold: bits & 1 != 0,
                reverse: bits & 2 != 0,
                hold_sent: bits & 4 != 0,
                buffers,
            };
            assert_eq!(HoldWord::unpack(w.pack()), w);
        }
    }
    // The count wraps at 2^29 without touching the flags.
    let w = HoldWord { hold: true, reverse: false, hold_sent: true, buffers: 1 << 29 };
    assert_eq!(HoldWord::unpack(w.pack()), HoldWord { buffers: 0, ..w });
}

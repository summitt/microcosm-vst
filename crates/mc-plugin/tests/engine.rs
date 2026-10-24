//! The plugin runs `MicrocosmEngine` (Task 16): latency, polarity (R27), the boot pre-roll and
//! the real-time-safe reset (R28).

use assert_no_alloc::assert_no_alloc;
use mc_dsp::{Actions, ControlState, PresetId};
use mc_plugin::adapter::AdapterSettings;
use mc_plugin::engine::PluginEngine;
use mc_plugin::transport::HostTransport;
use mc_plugin::Microcosm;
use nih_plug::prelude::*;
use std::cell::Cell;

const UNITY: AdapterSettings = AdapterSettings {
    input_gain: 1.0,
    output_gain: 1.0,
    bypass: false,
};
const STOPPED: HostTransport = HostTransport {
    tempo: Some(120.0),
    beat: None,
    playing: false,
};

/// Records what the plugin reports during `initialize`.
#[derive(Default)]
struct InitRecorder {
    latency: Cell<Option<u32>>,
}

impl InitContext<Microcosm> for InitRecorder {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Vst3
    }
    fn execute(&self, _task: ()) {}
    fn set_latency_samples(&self, samples: u32) {
        self.latency.set(Some(samples));
    }
    fn set_current_voice_capacity(&self, _capacity: u32) {}
}

/// Runs `initialize` (as on activation or a state load) and returns the latency it reported.
fn initialize(plugin: &mut Microcosm, rate: f32, max_block: u32) -> Option<u32> {
    let config = BufferConfig {
        sample_rate: rate,
        min_buffer_size: None,
        max_buffer_size: max_block,
        process_mode: ProcessMode::Realtime,
    };
    let mut ctx = InitRecorder::default();
    assert!(plugin.initialize(&Microcosm::AUDIO_IO_LAYOUTS[0], &config, &mut ctx));
    ctx.latency.get()
}

fn initialized(rate: f32, max_block: u32) -> (Microcosm, Option<u32>) {
    let mut plugin = Microcosm::default();
    let latency = initialize(&mut plugin, rate, max_block);
    (plugin, latency)
}

/// Plays `blocks` buffers of 512 frames of a signal through the plugin's engine (nih-plug's
/// `Transport` cannot be built outside nih-plug, so `Microcosm::process` cannot be driven here;
/// this is the call it makes).
fn play(plugin: &mut Microcosm, blocks: usize) {
    let e = plugin.engine_mut().expect("initialised");
    let x: Vec<f32> = (0..512 * blocks).map(|i| ((i * 7919) % 200) as f32 / 400.0 - 0.25).collect();
    run(e, &ControlState::default(), &x, 512);
}

fn sample_count(plugin: &Microcosm) -> u32 {
    plugin.engine().unwrap().adapter().engine().sample_count
}

/// Runs `input` (mono, both channels) through `e` in buffers of `n` frames.
fn run(e: &mut PluginEngine, c: &ControlState, input: &[f32], n: usize) -> Vec<f32> {
    let (mut l, mut r) = (input.to_vec(), input.to_vec());
    for (l, r) in l.chunks_mut(n).zip(r.chunks_mut(n)) {
        e.process(l, r, &STOPPED, c, Actions::empty(), &UNITY);
    }
    l
}

#[test]
fn plugin_latency_includes_engine() {
    // The adapter's 16-frame block plus the engine's 17-sample input FIR.
    let (plugin, latency) = initialized(48_000.0, 512);
    assert_eq!(latency, Some(16 + 17));
    let engine = plugin.engine().expect("initialised");
    assert_eq!(engine.adapter().latency_host_samples(), 33);
}

#[test]
fn dry_mix_is_in_phase() {
    let mut e = PluginEngine::new(48_000.0, 512);
    let latency = e.adapter().latency_host_samples() as usize;
    let dry = ControlState {
        mix: 0.0,
        ..ControlState::default()
    };
    // Let the Mix change's ramps settle on silence, then an impulse.
    run(&mut e, &dry, &vec![0.0; 48_000], 512);
    let mut x = vec![0.0; 4096];
    x[0] = 0.5;
    let y = run(&mut e, &dry, &x, 512);
    let (peak_at, peak) = y
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, v)| (i, *v))
        .unwrap();
    assert_eq!(
        peak_at, latency,
        "the impulse comes out at the reported latency"
    );
    assert!(peak > 0.25, "dry impulse in phase with the input: {peak}");
}

#[test]
fn first_block_plays_the_loaded_preset() {
    let mut e = PluginEngine::new(48_000.0, 512);
    let check = |e: &PluginEngine| {
        let m = e.adapter().engine();
        assert!(!m.boot.scan_pots && !m.boot.engage, "boot finished");
        assert_eq!(m.layer.loaded, 20, "MOSAIC A loaded");
        assert!(!m.layer.change_pending);
        assert_eq!(
            m.layer.callback,
            Some(PresetId(20)),
            "MOSAIC A's program active"
        );
    };
    check(&e);
    // The first host block (16 frames: one engine block) runs the loaded program.
    run(&mut e, &ControlState::default(), &[0.0; 16], 16);
    check(&e);
}

#[test]
fn reset_swaps_in_the_booted_spare_without_allocating() {
    let mut e = PluginEngine::new(48_000.0, 512);
    let booted = e.adapter().engine().sample_count;
    let c = ControlState::default();
    let noise: Vec<f32> = (0..24_000)
        .map(|i| ((i * 7919) % 200) as f32 / 400.0 - 0.25)
        .collect();
    run(&mut e, &c, &noise, 512);
    let played = e.adapter().engine().sample_count;
    assert_ne!(played, booted);

    // nih-plug's `assert_process_allocs` allocator aborts on allocation in this scope.
    assert_no_alloc(|| e.reset());
    assert_eq!(
        e.adapter().engine().sample_count,
        booted,
        "a freshly booted engine"
    );
    assert_eq!(e.adapter().engine().layer.loaded, 20);

    // No booted spare left: a second reset keeps the engine's state, still without allocating.
    run(&mut e, &c, &noise, 512);
    let before = e.adapter().engine().sample_count;
    assert_no_alloc(|| e.reset());
    assert_eq!(e.adapter().engine().sample_count, before);
    // Processing after the resets stays allocation-free too.
    let mut buf = vec![0.1f32; 512];
    let mut buf_r = buf.clone();
    assert_no_alloc(|| {
        for _ in 0..20 {
            e.process(&mut buf, &mut buf_r, &STOPPED, &c, Actions::empty(), &UNITY);
        }
    });
}

#[test]
fn reset_before_any_audio_keeps_the_spare() {
    let mut e = PluginEngine::new(48_000.0, 512);
    // Hosts reset right after activation: nothing played yet, nothing to swap.
    assert_no_alloc(|| e.reset());
    assert!(e.has_booted_spare());
    run(&mut e, &ControlState::default(), &[0.1; 1024], 512);
    assert_no_alloc(|| e.reset());
    assert!(!e.has_booted_spare());
}

#[test]
fn plugin_reset_does_not_allocate() {
    let (mut plugin, _) = initialized(44_100.0, 1024);
    assert_no_alloc(|| plugin.reset());
    // After audio: the swap path, the preset session's and the trigger edges' resets.
    play(&mut plugin, 20);
    assert_no_alloc(|| plugin.reset());
    assert!(!plugin.engine().unwrap().has_booted_spare(), "the spare was swapped in");
    play(&mut plugin, 20);
    assert_no_alloc(|| plugin.reset());
}

#[test]
fn reinitialize_with_same_config_keeps_the_engine() {
    // nih-plug re-runs `initialize` (then `reset`) on every state load while active, possibly
    // on the audio thread: it must not re-boot, and the playing engine keeps its state.
    let (mut plugin, _) = initialized(48_000.0, 512);
    let id = plugin.engine().unwrap().id();
    play(&mut plugin, 20);
    let played = sample_count(&plugin);
    let latency = initialize(&mut plugin, 48_000.0, 512);
    assert_eq!(latency, Some(33), "the latency is reported again");
    let e = plugin.engine().unwrap();
    assert_eq!(e.id(), id, "same engine, no re-boot");
    assert!(e.has_booted_spare(), "the spare is left alone");
    assert_eq!(sample_count(&plugin), played);
    // The state load's reset keeps the playing engine too.
    assert_no_alloc(|| plugin.reset());
    assert_eq!(sample_count(&plugin), played);
    assert!(plugin.engine().unwrap().has_booted_spare());
}

#[test]
fn reinitialize_at_a_new_rate_rebuilds() {
    let (mut plugin, latency) = initialized(48_000.0, 512);
    assert_eq!(latency, Some(33));
    let id = plugin.engine().unwrap().id();
    let latency = initialize(&mut plugin, 44_100.0, 512);
    let e = plugin.engine().unwrap();
    assert_ne!(e.id(), id, "rebuilt for the new rate");
    let expected = PluginEngine::new(44_100.0, 512).adapter().latency_host_samples();
    assert_ne!(expected, 33);
    assert_eq!(latency, Some(expected), "the new latency is reported");
    assert_eq!(e.adapter().latency_host_samples(), expected);
    // A new buffer size rebuilds too.
    let id = e.id();
    initialize(&mut plugin, 44_100.0, 1024);
    assert_ne!(plugin.engine().unwrap().id(), id);
}

#[test]
fn deactivate_reboots_the_spare() {
    let booted = mc_plugin::engine::booted_engine().sample_count;
    let (mut plugin, _) = initialized(48_000.0, 512);
    play(&mut plugin, 20);
    plugin.reset();
    assert!(!plugin.engine().unwrap().has_booted_spare());
    // The engine plays on, then the host deactivates. Deactivation is not real time: the
    // spare is booted again there.
    play(&mut plugin, 20);
    plugin.deactivate();
    assert!(plugin.engine().unwrap().has_booted_spare());
    let id = plugin.engine().unwrap().id();
    // Re-activation with the same config keeps the pair; its reset starts the fresh engine.
    initialize(&mut plugin, 48_000.0, 512);
    assert_eq!(plugin.engine().unwrap().id(), id);
    assert_no_alloc(|| plugin.reset());
    assert_eq!(sample_count(&plugin), booted, "a freshly booted engine after re-activation");
}

/// The plugin counts as active (a further `initialize` is a state load that keeps the engine)
/// only once the engine has played since the last activation: nih-plug's VST3 wrapper also
/// runs `initialize` (then `reset`) for a state load while the plugin is inactive, which must
/// not make the next activation keep the engine.
#[test]
fn an_inactive_state_load_is_not_an_activation() {
    let (mut plugin, _) = initialized(48_000.0, 512);
    assert!(!plugin.engine().unwrap().is_live(), "activated, not yet played");
    play(&mut plugin, 20);
    assert!(plugin.engine().unwrap().is_live());
    plugin.deactivate();
    assert!(!plugin.engine().unwrap().is_live(), "deactivated");
    // A state load while inactive: `initialize`, then `reset`.
    initialize(&mut plugin, 48_000.0, 512);
    assert_no_alloc(|| plugin.reset());
    assert!(!plugin.engine().unwrap().is_live(), "a state load is not an activation");
    // The activation that follows resets the engine (its reset is not skipped).
    initialize(&mut plugin, 48_000.0, 512);
    assert!(!plugin.engine().unwrap().is_live());
    assert_no_alloc(|| plugin.reset());
    let booted = mc_plugin::engine::booted_engine().sample_count;
    assert_eq!(sample_count(&plugin), booted, "a freshly booted engine after re-activation");
    // A state load once the engine plays keeps it.
    play(&mut plugin, 20);
    let played = sample_count(&plugin);
    initialize(&mut plugin, 48_000.0, 512);
    assert_no_alloc(|| plugin.reset());
    assert_eq!(sample_count(&plugin), played, "a state load while playing keeps the engine");
}

#[test]
fn spare_can_be_rebooted_after_a_swap() {
    let mut e = PluginEngine::new(48_000.0, 512);
    run(&mut e, &ControlState::default(), &[0.1; 2048], 512);
    e.reset();
    assert!(!e.has_booted_spare());
    e.reboot_spare();
    assert!(e.has_booted_spare());
    // Booting the spare does not touch the playing engine.
    let before = e.adapter().engine().sample_count;
    e.reboot_spare();
    assert_eq!(e.adapter().engine().sample_count, before);
}


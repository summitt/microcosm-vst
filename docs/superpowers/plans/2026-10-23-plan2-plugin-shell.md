# Plan 2 — Microcosm VST3 plugin shell and pedal-face UI — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A loadable "Microcosm" VST3 (vendor "Hologram") with every pedal control as a DAW parameter, host-tempo and transport lock, user preset slots, host-rate ↔ 48 kHz / 16-sample block plumbing with correct latency reporting, and the option-B pedal-face editor — running a placeholder dry engine that Plans 3+ replace with the real DSP.

**Architecture:** `mc-dsp` (pure library, no plugin deps) defines the engine contract every later plan implements: 48 kHz, 16-sample stereo blocks, a `ControlState` snapshot, per-block `Actions`, and a `BlockContext` carrying host tempo and beat position. `mc-plugin` is a thin nih-plug wrapper around testable plain-Rust modules (transport clock, resampler, host adapter, user presets, gesture state machines) plus an egui editor module. The plugin language is Rust, so later DSP plans can test `mc-dsp` against `mc-ref` in the same workspace.

**Tech Stack:** Rust 1.99 (Homebrew, arm64 macOS), nih-plug + nih_plug_egui (egui 0.31) at git rev `de421011f41a6d10fc8c7a6084e4f4dee0143683`, nih_plug_xtask for bundling, rubato for resampling, serde/serde_json for state, crossbeam-queue for UI→audio commands, pluginval (Tracktion) for validation.

**Spec:** `docs/superpowers/specs/2026-10-22-microcosm-vst3-design.md`. Facts also come from `re/findings/controls.md` (CC list, curves), `re/findings/presets.md` (preset order), the manual (`MC_manual_WEB.pdf`, pp. 4–6, 13–17, 20–21) and the approved mockup `.superpowers/brainstorm/22698-1792724716/content/ui-direction.html` (option B).

## Global Constraints

- Platform: macOS arm64 only, native-arch build; no signing, notarisation or installer (personal use only, never shared).
- Licence: GPL-3.0-or-later (workspace default).
- Plugin identity: name `Microcosm`, vendor `Hologram`, VST3 class id `*b"HologramMcosmV01"`, subcategories `Fx`, `Delay`, `Reverb`. Full Hologram/Microcosm branding is allowed.
- Formats: export **VST3 only** (`nih_export_vst3!`). A standalone binary (`nih_export_standalone`) exists only for development screenshots.
- nih-plug, nih_plug_egui and nih_plug_xtask are pinned to git rev `de421011f41a6d10fc8c7a6084e4f4dee0143683`, which is already in the local cargo cache.
- `baseview` is patched to `vendor/baseview` (copied from `~/Desktop/lemondrop-rs/vendor/baseview`, MIT/Apache). It fixes a macOS crash when the editor gains focus before it is attached to a window.
- **Anti-goal:** no firmware code, binary data or ROM contents in `mc-dsp` or `mc-plugin`. Neither crate may depend on `bfin-emu` or `mc-ref`. Facts from `re/findings` (names, CC numbers, curves) are re-expressed in our own code.
- The engine runs at **48 000 Hz in 16-sample blocks** (`mc_dsp::SAMPLE_RATE`, `mc_dsp::BLOCK`). When the host runs at 48 kHz, no resampling happens.
- Real-time safety: no allocation, locking or I/O on the audio thread. The `assert_process_allocs` nih-plug feature is on. The single exception is `Mutex::try_lock` for user-preset copy/save/load, and a failed lock retries on the next buffer.
- Parameter IDs in the Task 4 table are permanent (DAW automation and session recall depend on them). Never rename or reuse one.
- Continuous parameters are normalised 0..1, matching the pedal's `CC/127`.
- Host tempo replaces the pedal's tap tempo and Tempo mode. Effect timing comes only from host tempo × subdivision.
- `cargo test -p mc-dsp -p mc-plugin` must pass without firmware files and without a display.
- Work on branch `plan2-plugin-shell`, with one commit or more per task. End commit messages with the `Co-Authored-By` line from the session's attribution reminder.

## Review Focus

1. **Odd host buffers and rates.** Under 44.1 kHz or 96 kHz, buffer sizes that aren't multiples of 16 (1 frame, 511 frames, max-size), and sizes that change between calls, output is glitch-free and latency is constant. → Task 3 `adapter_*` tests.
2. **Transport edge cases.** If the host gives no tempo, the clock uses 120 BPM. If the transport stops, the clock runs freely at the last tempo. If the host loops back (beat position jumps backwards), the clock re-anchors and flags `jumped`. → Task 2 tests.
3. **Non-finite input.** A NaN or ±inf input sample must not poison the resampler or engine state. Output stays finite and recovers immediately. → Task 3 `adapter_sanitises_non_finite_input`.
4. **Broken saved state.** Corrupt or older saved state loads as defaults without panicking. A valid state round-trips user presets exactly. → Task 4 `user_presets_*` tests.
5. **Trigger parameters at buffer resolution.** A trigger parameter left high fires only once. A UI click within one buffer is never lost. Switching presets every buffer is safe. → Task 4 `actions_*` and Task 5 gesture tests.

---

## File Structure

```
Cargo.toml                         workspace: + crates/mc-dsp, crates/mc-plugin, xtask; [patch] baseview; [profile.release]
.cargo/config.toml                 alias xtask = "run --package xtask --release --"
bundler.toml                       [mc-plugin] name = "Microcosm"
.gitignore                         + tools/pluginval/
vendor/baseview/                   patched baseview (copied)
xtask/{Cargo.toml,src/main.rs}     nih_plug_xtask::main()
crates/mc-dsp/src/
  lib.rs                           SAMPLE_RATE, BLOCK, re-exports
  presets.rs                       Effect, Category, PresetId (0..59), names, selector order
  controls.rs                      ControlState + enums + looper-speed curve
  engine.rs                        Engine trait, BlockContext, Actions, EngineStatus, LooperState
  placeholder.rs                   DryEngine
crates/mc-plugin/src/
  lib.rs                           nih-plug Plugin/Vst3Plugin impl (thin)
  main.rs                          standalone dev binary
  params.rs                        MicrocosmParams (all parameters) + ControlState extraction
  transport.rs                     TransportClock
  resample.rs                      StreamResampler (rubato wrapper, fixed latency)
  adapter.rs                       HostAdapter (trim, mono sum, sanitise, rate convert, block FIFO, bypass, latency)
  user_presets.rs                  UserPresets store, ControlResolver, trigger edge detection
  gestures.rs                      Footswitch / Selector / Shift press-hold state machines
  shared.rs                        UiCommand queue + StatusAtomics (audio → UI)
  editor/mod.rs                    create_editor, frame loop
  editor/theme.rs                  colours, fonts, sizes
  editor/layout.rs                 every control's rect (pure, testable)
  editor/assets.rs                 embedded PNG logos → egui textures
  editor/knob.rs                   knob drag math + drawing
  editor/format.rs                 hover and status-strip strings (pure)
  editor/panel.rs                  selector, LEDs, indicator bars, looper panel, footswitches, strip
crates/mc-plugin/assets/           microcosm_logo.png, hologram_logo.png (cropped from manual p.1)
re/tools/extract_art.sh            reproducible crop of the logos from the manual
```

Deviation from the spec's crate list, allowed because the spec leaves crate boundaries to the builder: the editor is a module of `mc-plugin`, not a separate `mc-ui` crate. A separate crate would need the parameter type, which would create a dependency cycle.

---

### Task 1: Workspace scaffold and the `mc-dsp` engine contract

**Files:**
- Modify: `Cargo.toml` (members + `[profile.release] lto = "thin"`, `strip = "symbols"`), `.gitignore`
- Create: `crates/mc-dsp/Cargo.toml`, `crates/mc-dsp/src/{lib,presets,controls,engine,placeholder}.rs`, `crates/mc-dsp/tests/contract.rs`

**Interfaces — Produces** (used by every later task and by Plans 3+):
- `pub const SAMPLE_RATE: u32 = 48_000; pub const BLOCK: usize = 16;`
- `presets.rs`:
  - `enum Effect { Arp, Interrupt, Blocks, Glide, Seq, Mosaic, Haze, Tunnel, Strum, Pattern, Warp }`, in this order: index = PC order.
  - `Effect::name(self) -> &'static str` returns upper case, e.g. `"MOSAIC"`.
  - `Effect::category(self) -> Category`.
  - `enum Category { MicroLoop, Granules, Glitch, Multidelay }` with `name()` → `"MICRO LOOP"`, `"GRANULES"`, `"GLITCH"`, `"MULTIDELAY"`.
  - Membership: Micro Loop = Mosaic, Seq, Glide. Granules = Haze, Tunnel, Strum. Glitch = Blocks, Interrupt, Arp. Multidelay = Pattern, Warp. The USER bank is not an `Effect`.
  - `struct PresetId(u8)`, valid 0..=59. `FACTORY_COUNT = 44`, `USER_SLOTS = 16`, `PRESET_COUNT = 60`.
  - `PresetId::effect(self) -> Option<Effect>` (`idx / 4` when < 44), `variant(self) -> u8` (`idx % 4`, 0 = A), `is_user(self) -> bool`, `user_slot(self) -> Option<u8>` (`idx − 44`).
  - `PresetId::name(self) -> String`: `"ARP A"`, …, `"WARP D"`, then `"USER 1-A"` … `"USER 4-D"` (bank = slot/4 + 1, letter = slot % 4).
  - `PresetId::DEFAULT = PresetId(20)` (MOSAIC A, the firmware's power-up preset).
- `controls.rs`:
  - `enum Subdivision { Quarter, Half, Tap, Double, Quad, Octuple }`, with labels `"1/4","1/2","TAP","2X","4X","8X"` and `fn rate(self) -> f64` = {0.25, 0.5, 1, 2, 4, 8} (multiplier on the quarter-note beat).
  - `enum ReverbMode { BrightRoom, DarkMedium, LargeHall, Ambient }`, labels `"Bright Room","Dark Medium","Large Hall","Ambient"`.
  - `enum FadeShape { InOut, InOnly, OutOnly }`, `enum LoopOrder { RecPlayDub, RecDubPlay }`, `enum HoldStyle { Toggle, Momentary }`.
  - `struct ControlState` (Copy, serde, PartialEq), fields:
    - knobs: `activity, shape, filter, mix, repeats, space, loop_level: f32`; `subdivision: Subdivision`
    - shift layer: `mod_rate, resonance, fx_volume, mod_depth, loop_fade, looper_speed: f32`; `looper_speed_stepped: bool`; `reverb_mode: ReverbMode`
    - toggles: `looper_on, looper_reverse, looper_pre_fx, looper_only, looper_burst, looper_quantize, reverse, hold: bool`
    - global config: `fade_shape: FadeShape, loop_order: LoopOrder, hold_style: HoldStyle`
    - `preset: PresetId`
  - `ControlState::default()` uses the defaults column of the Task 4 table.
  - `pub fn looper_speed_ratio(x: f32, stepped: bool) -> f32`:
    - Continuous (CC17 curve from `controls.md`): `x<0.05 → 0.25`; `0.05≤x<0.5 → 0.25+(x−0.05)·0.75/0.45`; `0.5≤x≤0.65 → 1.0`; `0.65<x<0.85 → 1.0+(x−0.65)·3.0/0.2`; `x≥0.85 → 4.0`. The exact boundaries are a deliberate continuous simplification of the firmware's "no change" points.
    - Stepped: table `[0.25, 0.5, 1.0, 2.0, 4.0, 4.0][min(floor(x·5), 5)]`. Label this an inference in a doc comment.
- `engine.rs`:
  - `struct BlockContext { tempo_bpm: f64, beat: f64, playing: bool, jumped: bool }`. `beat` is in quarter-note beats at the block's first sample.
  - `struct Actions(u16)` with associated consts `TAP, REC_PLAY_DUB, RECORD, PLAY, OVERDUB, STOP, ERASE, UNDO, BURST_PRESS, BURST_RELEASE`, plus `empty()`, `insert(&mut self, Actions)`, `contains(self, Actions) -> bool` and `is_empty()`.
  - `enum LooperState { Off, Armed, Recording, Playing, Overdubbing, Stopped }`.
  - `struct EngineStatus { looper: LooperState, loop_pos_s: f32, loop_len_s: f32 }`.
  - The engine contract:
    ```rust
    pub trait Engine: Send {
        fn reset(&mut self);
        /// Extra delay the engine adds, in 48 kHz samples (constant).
        fn latency(&self) -> u32;
        fn process_block(&mut self, io: &mut [[f32; 2]; BLOCK], ctx: &BlockContext,
                         controls: &ControlState, actions: Actions);
        fn status(&self) -> EngineStatus;
    }
    ```
- `placeholder.rs`: `pub struct DryEngine`, which implements `Engine` as follows:
  - `io` is left unchanged and latency is 0.
  - Status is `Armed` when `controls.looper_on`, else `Off`, with zero positions.

- [ ] **Step 1: Write the failing tests** in `crates/mc-dsp/tests/contract.rs`:
  - `preset_names`: `PresetId(0).name()=="ARP A"`, `PresetId(21).name()=="MOSAIC B"`, `PresetId(43).name()=="WARP D"`, `PresetId(44).name()=="USER 1-A"`, `PresetId(59).name()=="USER 4-D"`. Also `PresetId(20).effect()==Some(Effect::Mosaic)` with `variant()==0`, and `PresetId(44).is_user()` with `user_slot()==Some(0)`.
  - `categories_cover_all_effects`: each of the 11 effects appears in exactly one category; Mosaic→MicroLoop, Arp→Glitch, Warp→Multidelay.
  - `looper_speed_curve`: continuous: 0.0→0.25, 0.275→0.625 (±1e-6), 0.5→1.0, 0.6→1.0, 0.75→2.5, 1.0→4.0. Stepped: 0.0→0.25, 0.3→0.5, 0.5→1.0, 0.7→2.0, 0.9→4.0, 1.0→4.0.
  - `subdivision_rates`: `Tap.rate()==1.0`, `Octuple.rate()==8.0`; labels as above.
  - `actions_bitset`: inserting `RECORD` and `STOP` makes `contains(RECORD)` true, `contains(PLAY)` false, and `empty().is_empty()` true.
  - `dry_engine_passes_through`: a block with values `i as f32 * 0.01` is unchanged after `process_block`, `latency()==0`, and status is `Armed` with `looper_on` true.
  - `control_state_serde_roundtrip`: `ControlState::default()` → serde_json → back gives an equal value.
- [ ] **Step 2: Run** `cargo test -p mc-dsp`. Expected: compile failure (crate or items missing).
- [ ] **Step 3: Implement** the Interfaces above. Add the workspace members `crates/mc-dsp`, `crates/mc-plugin` and `xtask` (the last two get placeholder crates in Tasks 2 and 6; add only `mc-dsp` now if the others would break the build). Deps: `serde` with derive. Dev-dep: `serde_json`.
- [ ] **Step 4: Run** `cargo test -p mc-dsp`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(mc-dsp): engine contract, presets, controls, dry placeholder engine`.

### Task 2: Transport clock (host tempo + beat lock)

**Files:**
- Create: `crates/mc-plugin/Cargo.toml` (lib only for now, no nih-plug yet), `crates/mc-plugin/src/lib.rs`, `crates/mc-plugin/src/transport.rs`, `crates/mc-plugin/tests/transport.rs`

**Interfaces:**
- Consumes: `mc_dsp::{BlockContext, BLOCK, SAMPLE_RATE}`.
- Produces:
  - `pub struct HostTransport { pub tempo: Option<f64>, pub beat: Option<f64>, pub playing: bool }`, sampled at the first frame of a host buffer.
  - `pub struct TransportClock`:
    - `new() -> Self`
    - `begin_buffer(&mut self, host: &HostTransport, next_block_offset_s: f64)`: `next_block_offset_s` is the time from the host buffer's first input sample to the first input sample of the next engine block. It may be negative, and the adapter computes it from the input resampler delay and the frames already queued in the block FIFO.
    - `next_block(&mut self) -> BlockContext`, called once per engine block, in order.
  - `pub const DEFAULT_TEMPO: f64 = 120.0;` `pub const JUMP_TOLERANCE_BEATS: f64 = 0.01;`

**Behaviour:**
- **Anchoring.** When the host is playing and gives a beat position, the next block's beat is anchored at `host.beat + next_block_offset_s · tempo/60`. This means an engine block sees the host beat of its first *input* sample. With host delay compensation, that aligns effect rhythms with the grid at the output.
- **Jumps.** Re-anchor whenever the anchored beat differs from the clock's own prediction by more than `JUMP_TOLERANCE_BEATS`, and set `jumped = true` on the first block after a re-anchor.
- **Advancing.** Beat advances by `BLOCK · tempo / 60 / SAMPLE_RATE` per block.
- **Stopped or no position.** Keep advancing at the last known tempo (free-run), with `playing = false`.
- **No tempo.** Use the last known tempo, else `DEFAULT_TEMPO`.
- **Tempo source.** Tempo always comes from the host. There is no tap tempo.

- [ ] **Step 1: Write the failing tests** (`tests/transport.rs`):
  - `advances_one_block`: at 120 BPM, playing, beat 0.0, delay 0 → the first block has beat 0.0 and `jumped` true, and the second has beat `16·2/48000` (±1e-12) and `jumped` false.
  - `stays_locked_across_buffers`: 30 buffers of 512 host frames at 48 kHz, each `begin_buffer` with the exact host beat. Every block's beat equals the analytic value within 1e-9, and `jumped` is true only on block 0.
  - `loop_back_reanchors`: after advancing to beat ≈ 8, the host reports beat 0.0. The next block has beat 0.0 and `jumped` true.
  - `stopped_free_runs`: playing at 90 BPM, then `playing:false, beat:None, tempo:None` → beats keep increasing at 90 BPM and `playing` is false.
  - `no_tempo_defaults_to_120`: a fresh clock given `tempo: None` reports `tempo_bpm == 120.0`.
  - `offset_shifts_beat`: offset −0.01 s at 120 BPM → the first beat is `host.beat − 0.02`.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test transport`. Expected: FAIL (missing items).
- [ ] **Step 3: Implement** `TransportClock`.
- [ ] **Step 4: Run** the tests. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-plugin): transport clock locked to host beat position`.

### Task 3: Resampler and host adapter

**Files:**
- Create: `crates/mc-plugin/src/resample.rs`, `crates/mc-plugin/src/adapter.rs`, `crates/mc-plugin/tests/adapter.rs`
- Modify: `crates/mc-plugin/Cargo.toml` (add `rubato = "0.16"`; if 0.16's API differs, use the newest 0.x and note it in the report).

**Interfaces:**
- Consumes: `mc_dsp::{Engine, ControlState, Actions, BlockContext, BLOCK, SAMPLE_RATE}` and `TransportClock`/`HostTransport` (Task 2).
- Produces:
  - `pub struct StreamResampler`:
    - `new(from_hz: u32, to_hz: u32, channels: usize) -> Self`
    - `push(&mut self, frames: &[[f32; 2]])`
    - `pop(&mut self, out: &mut [[f32; 2]]) -> usize`
    - `delay_frames(&self) -> f64` (group delay in *output* frames)
    - `reset()`
    - Fixed latency, preallocated, no allocation after `new`.
  - `pub struct AdapterSettings { pub input_gain: f32, pub output_gain: f32, pub bypass: bool }` (linear gains).
  - `pub struct HostAdapter<E: Engine>`:
    - `new(engine: E, host_rate: f32, max_block: usize) -> Self` (allocates everything)
    - `latency_host_samples(&self) -> u32`
    - `reset(&mut self)`
    - `engine(&self) -> &E`
    - `process(&mut self, left: &mut [f32], right: &mut [f32], transport: &HostTransport, controls: &ControlState, actions: Actions, settings: &AdapterSettings)` (in place)
    - `last_context(&self) -> BlockContext`
    - `status(&self) -> EngineStatus`

**Behaviour:**
- **Signal chain:**
  1. Multiply by `input_gain`.
  2. Replace non-finite samples with 0.
  3. Sum to mono `(L+R)/2` written to both channels. This is the pedal's factory mono input and matches `mc-ref`.
  4. Convert host rate → 48 kHz.
  5. Collect 16-frame blocks; for each block, call `clock.next_block()` and then `engine.process_block`. `actions` are accumulated and delivered to the next engine block processed: never dropped (e.g. in a 1-frame buffer where no block completes) and never duplicated.
  6. Convert 48 kHz → host rate.
  7. Multiply by `output_gain`.
- **Same rate.** When `host_rate == 48000.0`, both resamplers are skipped, and processing is bit-exact apart from the block FIFO.
- **Constant latency.** Latency is fixed at construction: the 16-frame FIFO, both resampler delays rounded up to whole host frames, plus `engine.latency()`, all converted to host frames. The output FIFO is pre-filled with that much silence, so each call returns exactly the requested frames whatever the host buffer size. At 48 kHz with `DryEngine`, latency is exactly 16.
- **Bypass.** Output = input (after input gain, before mono sum) delayed by exactly `latency_host_samples`, so the host's delay compensation stays aligned. Switching crossfades over 480 host samples with a linear ramp. The engine keeps receiving silence while bypassed (pedal default buffered bypass: effects stop).
- **Resampler.** rubato `SincFixedIn` with chunk 64 input frames, `sinc_len` 128, cutoff 0.95, oversampling 256, linear interpolation and a BlackmanHarris2 window. These are Claude's call; polish is spec milestone 8.
- **Latency budget.** Total latency must be ≤ 10 ms at 44.1 kHz (≤ 441 samples).
- **Transport offset.** Pass `next_block_offset_s = −(input resampler delay + frames already queued in the 48 kHz FIFO) / rate` to `clock.begin_buffer`. At 48 kHz with k frames pending, this is `−k/48000`.

- [ ] **Step 1: Write the failing tests** (`tests/adapter.rs`, using `DryEngine`):
  - `adapter_48k_is_exact_delay`: 48 kHz, latency must be 16. Feeding 2000 random frames (stereo, L==R) in host buffers of 100 frames gives output[n] == input[n−16] bit-exactly.
  - `adapter_mono_sums_input`: 48 kHz, L=1.0, R=0.0 constant → after latency, both outputs are 0.5.
  - `adapter_44k1_impulse_lands_at_reported_latency`: 44.1 kHz with an impulse at frame 1000. The output peak's index equals 1000 + `latency_host_samples()` ± 1, the peak amplitude is within [0.8, 1.05], and latency ≤ 441.
  - `adapter_odd_buffer_sizes_are_seamless`: 44.1 kHz, a 1 kHz sine of 4 seconds, processed once in host buffers cycling [1, 511, 64, 1024, 17] and once in fixed 256-frame buffers. Both outputs are identical within 1e-6, and the steady-state residual against an ideal delayed sine is < −60 dB.
  - `adapter_96k_roundtrip_level`: 96 kHz sine 440 Hz → output RMS within ±0.1 dB of input RMS after latency.
  - `adapter_sanitises_non_finite_input`: 48 kHz, one NaN and one +inf among normal samples. All outputs are finite, and the samples after the bad ones equal the delayed input.
  - `adapter_bypass_is_latency_aligned`: 48 kHz, bypass held true from the start → output[n] == input[n−16] (no mono sum: give L≠R and check each channel).
  - `adapter_actions_reach_one_block`: a test engine records the `Actions` it sees. One `process` call of 64 frames carrying `RECORD` results in exactly one engine block seeing it. Likewise, a 1-frame call carrying `STOP` followed by 63 empty frames is delivered exactly once.
  - `adapter_context_follows_transport`: 48 kHz, 120 BPM, host beat advancing analytically from 4.0, 4800 frames in 480-frame buffers. `last_context().beat` equals the host beat of that block's first input sample within 1e-9, and lies in [4.2 − 2·16·2/48000, 4.2].
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test adapter`. Expected: FAIL.
- [ ] **Step 3: Implement** `StreamResampler` and `HostAdapter`.
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-plugin): host adapter with 48 kHz block engine, resampling, bypass and latency`.

### Task 4: Parameters, user presets and trigger edges

**Files:**
- Create: `crates/mc-plugin/src/params.rs`, `crates/mc-plugin/src/user_presets.rs`, `crates/mc-plugin/tests/params.rs`
- Modify: `crates/mc-plugin/Cargo.toml` (add `nih_plug` at the pinned rev, features `assert_process_allocs`, `standalone`; plus `serde`, `serde_json`)

**Parameter table.** IDs are permanent. "f" = FloatParam 0..1 linear, displayed as a percentage unless noted. CC = the pedal's MIDI CC (manual p.20).

| id | name | type | default | CC / note |
|---|---|---|---|---|
| `preset` | Preset | Int 0..59, display `PresetId::name` | 20 | Program Change |
| `activity` | Activity | f | 0.5 | 6 |
| `shape` | Shape | f, display `Shape 1`–`Shape 4` by quarter | 0.5 | 7 |
| `filter` | Filter | f | 1.0 | 8 |
| `mix` | Mix | f | 0.5 | 9 |
| `subdivision` | Time | Enum `Subdivision` | Tap | 5 / 10 |
| `repeats` | Repeats | f | 0.5 | 11 |
| `space` | Space | f | 0.3 | 12 |
| `loop_level` | Loop Level | f | 0.75 | 13 |
| `mod_rate` | Mod Rate | f | 0.5 | 14 (Shift + Shape) |
| `resonance` | Resonance | f | 0.0 | 15 (Shift + Filter) |
| `fx_volume` | Effect Volume | f | 0.75 | 16 (Shift + Mix) |
| `looper_speed` | Looper Speed | f, display `looper_speed_ratio` as `0.25x`…`4.00x` | 0.575 | 17 / 18 (Shift + Time) |
| `looper_speed_stepped` | Looper Speed Stepped | Bool | true | stepped (18) vs continuous (17) |
| `mod_depth` | Mod Depth | f | 0.0 | 19 (Shift + Repeats) |
| `reverb_mode` | Reverb Mode | Enum `ReverbMode` | Bright Room | 20 (Shift + Space) |
| `loop_fade` | Loop Fade | f | 0.0 | 21 (Shift + Loop Level) |
| `looper_on` | Phrase Looper | Bool | false | 22 |
| `looper_reverse` | Looper Reverse | Bool | false | 23 |
| `looper_pre_fx` | Looper Pre-FX | Bool | false | 24 |
| `looper_only` | Looper Only | Bool | false | 25 |
| `looper_burst` | Looper Burst | Bool | false | 26 |
| `looper_quantize` | Looper Quantize | Bool | false | 27 |
| `trig_record` / `trig_play` / `trig_overdub` / `trig_stop` | Looper Record / Play / Overdub / Stop | Bool trigger | false | 28 / 29 / 30 / 31 |
| `trig_erase` / `trig_undo` | Looper Erase / Undo | Bool trigger | false | 34 / 35 |
| `trig_copy` / `trig_save` | Copy Preset / Save Preset | Bool trigger | false | 45 / 46 |
| `reverse` | Reverse Effect | Bool | false | 47 |
| `hold` | Hold Sampler | Bool | false | 48 |
| `trig_tap` | Tap | Bool trigger | false | 93 (no tempo effect) |
| `bypass` | Bypass | Bool, `.make_bypass()` | false | 102 (inverted) |
| `fade_shape` | Loop Fade Shape | Enum `FadeShape`, non-automatable | In/Out | global config |
| `loop_order` | Looper Order | Enum `LoopOrder`, non-automatable | Rec>Play>Dub | global config |
| `hold_style` | Hold Style | Enum `HoldStyle`, non-automatable | Toggle | global config |
| `input_trim` | Input Trim | Float −24..+12 dB, skewed for dB, default 0 | 0 dB | spec "analog front end" |
| `output_trim` | Output Trim | Float −24..+12 dB | 0 dB | |

Defaults are Claude's call, chosen so that a fresh instance is audible and open. Plan 4 replaces any default for which the firmware has a power-on value.

**Interfaces — Produces:**
- `pub struct MicrocosmParams`, deriving nih-plug `Params`, with the fields above plus:
  - `#[persist = "editor-state"] editor_state: Arc<EguiState>`. Add this in Task 6 when nih_plug_egui is added; here, reserve the field name.
  - `#[persist = "user-presets"] user_presets: Arc<Mutex<UserPresets>>`.
- `MicrocosmParams::controls(&self) -> ControlState`: plain values.
- `MicrocosmParams::trim_gains(&self) -> (f32, f32)`: linear gains.
- `user_presets.rs`:
  - `#[derive(Serialize, Deserialize, Default, Clone, PartialEq)] pub struct UserPresets { pub slots: [Option<UserPreset>; 16], #[serde(default)] pub version: u32 }`.
  - `pub struct UserPreset { pub effect_preset: PresetId, pub controls: ControlState }`. `effect_preset` is the factory preset (< 44) that was active when copied. Loop audio is added in Plan 6.
  - Corrupt or unknown JSON must deserialize to `UserPresets::default()` without panicking. Implement this as a custom `PersistentField`/deserialise fallback, or `serde(default)` plus nih-plug's error path, whichever the pinned nih-plug supports. Test it either way.
  - `pub struct ControlResolver` reproduces the pedal behaviour "knob position does not necessarily reflect the actual settings when using saved presets … turn the knob and the setting will be updated" (manual p.19). It has:
    - `load(&mut self, saved: &ControlState, knobs: &ControlState)`
    - `resolve(&mut self, knobs: &ControlState) -> ControlState`: each continuous/enum field takes the saved value until the knob value differs from the value captured at `load`; from then on it follows the knob. Toggles and global config follow the saved values only at load.
    - `clear(&mut self)`: on loading a factory preset, everything follows the knobs.
    - `overridden_mask(&self) -> u32`: bit per knob field still on its saved value, in `ControlState` field order of the knob + shift-layer fields.
  - `pub struct TriggerEdges`, with `update(&mut self, params: &MicrocosmParams) -> (Actions, PresetOps)`. It yields an action only on a false→true transition of each `trig_*` param.
  - `pub struct PresetOps { pub copy: bool, pub save: bool }`.
  - Copy/save semantics (pedal p.18–19):
    - **Copy:** snapshot `{current factory effect preset, controls}` into a pending slot.
    - **Save:** if a copy is pending and the current preset is a USER slot, write the snapshot there and clear the pending copy.
    - **Load:** selecting a USER slot that holds a preset calls `ControlResolver::load`, and the resolved `ControlState.preset` becomes the saved `effect_preset`, so the engine always receives a factory preset (< 44). An empty USER slot keeps the previously active factory effect.

- [ ] **Step 1: Write the failing tests** (`tests/params.rs`):
  - `param_ids_are_stable`: collect `param_map()` IDs and assert they equal exactly the ID column above (sorted comparison). This guards against renames.
  - `defaults_match_table`: `controls()` of a default instance == `ControlState::default()`, preset 20, filter 1.0, subdivision Tap.
  - `user_presets_roundtrip`: two filled slots → serialize → deserialize gives an equal value.
  - `user_presets_corrupt_state_defaults`: deserialising `"{not json"` and `{"slots":"x"}` each yields `UserPresets::default()` and no panic.
  - `resolver_saved_until_knob_moves`: load with saved mix 0.2 and knob 0.8 → resolve gives 0.2. Then knob 0.81 → 0.81. Mask bit for mix is set, then cleared.
  - `actions_trigger_fires_once`: set `trig_record` true and call `update` 3× → `RECORD` exactly once. Set it false, then true → fires again.
  - `copy_then_save_into_user_slot`: on preset 21 with mix 0.3: copy, switch to preset 46, save → slot 2 holds `{effect_preset: 21, mix 0.3}`. Saving again without a fresh copy changes nothing.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test params`. Expected: FAIL.
- [ ] **Step 3: Implement.** Display formatters use `mc_dsp` names and labels; the stepped/continuous looper-speed display uses `looper_speed_ratio`.
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-plugin): parameters mirroring the pedal CC list, user presets, trigger edges`.

### Task 5: Gesture state machines (footswitches, selector, shift)

**Files:**
- Create: `crates/mc-plugin/src/gestures.rs`, `crates/mc-plugin/tests/gestures.rs`

**Interfaces:**
- Consumes: `mc_dsp::{Actions, ControlState, HoldStyle, LooperState}`.
- Produces:
  - `pub const HOLD_MS: u64 = 800;`. This is Claude's call; Plan 6 replaces it with the firmware's value if found.
  - `pub enum Gesture { Down, Up }`. Every call takes the time `now_ms: u64`, so tests use simulated time.
  - `pub enum UiOutput { Actions(Actions), Toggle(ToggleTarget, bool), PresetOp(PresetOpKind) }`, where `ToggleTarget = { Bypass, Hold, Reverse }` and `PresetOpKind = { Copy, Save }`.
  - `pub struct Footswitches`:
    - `left(&mut self, g, now_ms, c: &ControlState) -> Option<UiOutput>`
    - `middle(&mut self, g, now_ms, bypass: bool)`, `right(&mut self, g, now_ms, c: &ControlState)`
    - `tick(&mut self, now_ms, c) -> Option<UiOutput>`: fires hold actions while the switch is still held.
  - `pub struct Selector`:
    - `press(&mut self, g, now_ms, current: PresetId, copy_pending: bool, reverse: bool) -> Option<UiOutput>`
    - `tick(..)`
    - `rotate(&mut self, current: PresetId, detents: i32) -> PresetId`: wraps 0..59 (the circle layout; clockwise = increasing PC order, which matches the panel's ARP→…→WARP→USER ring).
  - `pub struct Shift`:
    - `button(&mut self, g, now_ms)`
    - `active(&self, keyboard_shift: bool) -> bool`: true while the on-screen SELECT/SHIFT is held or the keyboard Shift is down.
    - Tapping SELECT does nothing beyond a brief flash, because the Tempo mode is replaced by host tempo (spec goal 4).

**Mapping** (manual pp. 6, 14, 17). Footswitch actions fire on **Down**; hold actions fire once `HOLD_MS` elapses while held; the selector's tap fires on **Up** only when released before `HOLD_MS`.
- **Left, looper off:** Down → `TAP` (no tempo effect).
- **Left, looper on:**
  - Burst off: Down → `REC_PLAY_DUB`; held ≥ `HOLD_MS` → `UNDO`.
  - Burst on: Down → `BURST_PRESS`, Up → `BURST_RELEASE`.
- **Middle:** Down → `Toggle(Bypass, !bypass)`.
- **Right, looper off:**
  - Toggle style: Down → `Toggle(Hold, !hold)`.
  - Momentary style: Down → `Toggle(Hold, true)`, Up → `Toggle(Hold, false)`.
- **Right, looper on:** Down → `STOP`; held ≥ `HOLD_MS` → `ERASE`.
- **Selector:**
  - Tap → `Toggle(Reverse, !reverse)`.
  - Hold → `PresetOp(Save)` if `copy_pending && current.is_user()`, else `PresetOp(Copy)`.

- [ ] **Step 1: Write the failing tests:**
  - `left_records_on_press_and_undoes_on_hold`: looper on, Down@0 → `REC_PLAY_DUB`; `tick`@799 → None; `tick`@800 → `UNDO`; `tick`@900 → None (fires once); Up@1000 → None.
  - `left_tap_when_looper_off`: Down → `TAP`.
  - `burst_press_release`: burst on, Down → `BURST_PRESS`, Up → `BURST_RELEASE`.
  - `right_stop_then_erase`: Down → `STOP`; `tick`@800 → `ERASE`.
  - `right_hold_toggle_vs_momentary`: Toggle style: Down gives `Toggle(Hold,true)` when hold is false. Momentary: Down → true, Up → false.
  - `selector_tap_vs_hold`: Down@0, Up@300 → `Toggle(Reverse, true)`. Down@0, `tick`@800 → `PresetOp(Copy)` and the following Up → None. With `copy_pending` on preset 50 → `PresetOp(Save)`.
  - `selector_rotate_wraps`: `rotate(PresetId(59), 1) == PresetId(0)`, `rotate(PresetId(0), -1) == PresetId(59)`, `rotate(PresetId(20), 3) == PresetId(23)`.
  - `shift_from_button_or_keyboard`: `active(false)` is false; after `button(Down)` it is true; after `Up`, `active(true)` is true.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test gestures`. Expected: FAIL.
- [ ] **Step 3: Implement** `gestures.rs`.
- [ ] **Step 4: Run** the tests. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-plugin): footswitch, selector and shift gesture state machines`.

### Task 6: nih-plug plugin, bundling and validation

**Files:**
- Create: `crates/mc-plugin/src/shared.rs`, `crates/mc-plugin/src/main.rs`, `xtask/Cargo.toml`, `xtask/src/main.rs`, `.cargo/config.toml`, `bundler.toml`, `vendor/baseview/` (copy), `crates/mc-plugin/src/editor/mod.rs` (stub editor: an empty window 900×660 with the background colour only)
- Modify: `Cargo.toml` (`[patch."https://github.com/RustAudio/baseview.git"] baseview = { path = "vendor/baseview" }`), `crates/mc-plugin/Cargo.toml` (`crate-type = ["cdylib", "lib"]`, `[[bin]] name = "microcosm"`, `nih_plug_egui`, `crossbeam-queue`), `crates/mc-plugin/src/lib.rs`, `.gitignore` (`tools/pluginval/`)

**Interfaces — Produces:**
- `shared.rs`:
  - `pub enum UiCommand { Actions(Actions), PresetOp(PresetOpKind) }`.
  - `pub struct Shared`:
    - `commands: ArrayQueue<UiCommand>` (capacity 64)
    - `status: StatusAtomics`
    - `copy_pending: AtomicBool`
  - `StatusAtomics` holds f32 values as `AtomicU32` bits:
    - `tempo_bpm`, `beat`
    - `playing: AtomicBool`
    - `looper: AtomicU8` (`LooperState as u8`)
    - `loop_pos_s`, `loop_len_s`
    - `latency: AtomicU32`
    - `overridden: AtomicU32`
  - It also has `store_from(&BlockContext, &EngineStatus, …)` and `load() -> StatusSnapshot`.
- `lib.rs`:
  - `pub struct Microcosm { params: Arc<MicrocosmParams>, shared: Arc<Shared>, adapter: Option<HostAdapter<DryEngine>>, edges: TriggerEdges, resolver: ControlResolver }`.
  - `initialize` builds the adapter for `buffer_config.sample_rate` and `max_buffer_size`, and calls `context.set_latency_samples(adapter.latency_host_samples())`.
  - `process`:
    1. Read the host transport (`tempo`, `pos_beats()`, `playing`).
    2. Drain `shared.commands`.
    3. Merge in `TriggerEdges` output.
    4. Apply preset ops and loads via `user_presets` with `try_lock`.
    5. Resolve the controls.
    6. Call `adapter.process` on channels 0/1.
    7. Store the status.
  - IO layout: stereo in / stereo out (main), plus mono in → stereo out as an alternative layout.
  - `Vst3Plugin` details: `VST3_CLASS_ID = *b"HologramMcosmV01"`, subcategories `[Fx, Delay, Reverb]`.
  - `nih_export_vst3!(Microcosm)`.
- `main.rs`: `nih_export_standalone::<Microcosm>()`.
- `xtask/src/main.rs`: `nih_plug_xtask::main()`.

- [ ] **Step 1: Write the failing test** `crates/mc-plugin/tests/plugin.rs::plugin_metadata`: `Microcosm::NAME == "Microcosm"`, `VENDOR == "Hologram"`, `VST3_CLASS_ID == *b"HologramMcosmV01"`, and `Microcosm::default().params().param_map().len()` equals the Task 4 table's ID count.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test plugin`. Expected: FAIL.
- [ ] **Step 3: Implement** the Interfaces. Copy `~/Desktop/lemondrop-rs/vendor/baseview` into `vendor/baseview` unchanged, and add a `vendor/baseview/PATCHED.md` that names the three changes in `src/macos/view.rs` (nil-window guards in `accepts_first_responder` and the key-window notification; deferred key-window event).
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS. Then run `cargo xtask bundle mc-plugin --release`. Expected: `target/bundled/Microcosm.vst3` exists.
- [ ] **Step 5: Validate.**
  - Download pluginval: `mkdir -p tools/pluginval && curl -L -o tools/pluginval/pluginval.zip https://github.com/Tracktion/pluginval/releases/latest/download/pluginval_macOS.zip && unzip -o -q tools/pluginval/pluginval.zip -d tools/pluginval`.
  - Run `tools/pluginval/pluginval.app/Contents/MacOS/pluginval --strictness-level 5 --validate-in-process --skip-gui-tests --validate target/bundled/Microcosm.vst3`. Expected: `SUCCESS`.
  - If pluginval cannot run, stop and report BLOCKED with its output.
- [ ] **Step 6: Commit** `feat(mc-plugin): nih-plug VST3 wrapper, bundling, pluginval-clean`.

### Task 7: Branding assets and the editor frame

**Files:**
- Create: `re/tools/extract_art.sh`, `crates/mc-plugin/assets/{microcosm_logo.png,hologram_logo.png}`, `crates/mc-plugin/src/editor/{theme,layout,assets}.rs`, `crates/mc-plugin/tests/layout.rs`
- Modify: `crates/mc-plugin/src/editor/mod.rs`

**Interfaces — Produces:**
- `theme.rs`: colour constants taken from the mockup:
  - panel gradient `#e9edf2`→`#cfd6df`, ink `#1b2440`, secondary label `#5d6780`
  - bank outline `#2b3a7a`, LED off `#2b2f6e`, LED amber `#ffd23d`
  - indicator bar white `#f4f6fa` with glow `#9fc4ff`, active bar `#ffb347`
  - strip background `#141a2c`, strip text `#cfe0ff`, progress green `#4fd18b`
  - `WINDOW_W = 900.0`, `WINDOW_H = 660.0`, `STRIP_H = 36.0`.
- `layout.rs`:
  - `pub enum Control { Knob(KnobId), SelectorKnob, BankLed(Effect), UserLed, Bar(u8), LooperButton, LooperReverseButton, LooperOptLed(LooperOpt), ShiftButton, Footswitch(FootId), Strip }`.
  - `KnobId = { Activity, Shape, Filter, Mix, Time, Repeats, Space, LoopLevel }`, in the mockup's 4×2 order: top row Activity, Shape, Filter, Mix; bottom row Time, Repeats, Space, Loop Level.
  - `LooperOpt = { PreFx, LooperOnly, Burst, Quantize }`; `FootId = { Left, Middle, Right }`.
  - `pub fn rect(c: Control) -> egui::Rect` (logical pixels) and `pub fn hit(pos: egui::Pos2) -> Option<Control>`.
  - Positions follow the mockup (`ui-direction.html`): knobs grid at left, selector with four bank boxes at right, looper panel under the banks, SELECT/SHIFT row, four indicator bars centred, three footswitches along the bottom, strip on top.
- `extract_art.sh`: `pdftoppm -r 300 -f 1 -l 1 -png` of the manual, then crop the MICROCOSM logo (top-left) and the HOLOGRAM wordmark (top-right) to `crates/mc-plugin/assets/`, with a transparent background where possible (ImageMagick `magick` if installed, otherwise Python Pillow via `python3 -I`). The script documents the crop boxes.
- `assets.rs`: `include_bytes!` both PNGs, decoded once (`image` crate, png feature) into egui textures on first frame.

- [ ] **Step 1: Write the failing tests** (`tests/layout.rs`):
  - `all_controls_inside_window`: every `Control` rect lies within `WINDOW_W × WINDOW_H`.
  - `no_overlaps`: no two interactive rects intersect (Strip excluded).
  - `hit_returns_control_at_centre`: for every control, `hit(rect(c).center()) == Some(c)`.
  - `knob_order_matches_pedal`: the top-left knob is Activity and the bottom-right knob is LoopLevel.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test layout`. Expected: FAIL.
- [ ] **Step 3: Implement** `theme`, `layout` and `assets`, run `re/tools/extract_art.sh`, and make the editor draw the background panel, logos, bank boxes with labels and the empty strip (no interaction yet).
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS.
- [ ] **Step 5: Visual check.**
  - Run `cargo run -p mc-plugin --release --bin microcosm -- --backend dummy &`, wait 3 s, then `screencapture -x <scratch>/ui-task7.png`, then kill the process.
  - Look at the screenshot and compare it with the mockup. If screen capture is denied (no Screen Recording permission), say so in the report and the controller will ask the user for a visual check.
- [ ] **Step 6: Commit** `feat(mc-plugin): branded editor frame and control layout`.

### Task 8: Knobs, shift layer and hover values

**Files:**
- Create: `crates/mc-plugin/src/editor/{knob,format}.rs`, `crates/mc-plugin/tests/knob_format.rs`
- Modify: `crates/mc-plugin/src/editor/mod.rs`

**Interfaces — Produces:**
- `knob.rs`:
  - `pub const SWEEP_DEG: f32 = 270.0;` with min at −135° and max at +135° (0° = up).
  - `pub fn angle_for(value: f32) -> f32`.
  - `pub fn drag_value(start: f32, dy_px: f32, fine: bool) -> f32`: 200 px for a full sweep, 1000 px when `fine` (Cmd held); clamped 0..1; dragging up increases.
  - `pub fn knob_param(k: KnobId, shift: bool) -> &'static str`, which returns the param ID:
    - primary: activity, shape, filter, mix, subdivision, repeats, space, loop_level
    - shift: activity→activity (no shift function), shape→mod_rate, filter→resonance, mix→fx_volume, subdivision→looper_speed, repeats→mod_depth, space→reverb_mode, loop_level→loop_fade.
  - Enum params (subdivision, reverb_mode) map drag onto their steps through the normalised value.
  - Interactions: double-click resets to default; scroll wheel = 1/100 per notch. Use `ParamSetter` `begin/set/end_set_parameter` around a drag.
- `format.rs`:
  - `pub fn knob_label(k: KnobId) -> (&'static str, Option<&'static str>)`: the primary and grey secondary labels from the mockup (`ACTIVITY`/–, `SHAPE`/`MOD FREQ`, `FILTER`/`RESONANCE`, `MIX`/`EFFECT VOLUME`, `TIME`/`1/4 · 1/2 · TAP · 2X · 4X · 8X`, `REPEATS`/`MOD DEPTH`, `SPACE`/`REVERB TIME`, `LOOP LEVEL`/`FADE TIME`).
  - `pub fn hover_text(primary: (&str, String), shift: Option<(&str, String)>, preset_override: bool) -> String`, formatted as `"MIX 62% · Shift: EFFECT VOLUME 75%"`, with the suffix `" · preset value"` when `preset_override`.
  - Values come from each param's own display formatter (`normalized_value_to_string`). Real units (dB, Hz) arrive when DSP plans learn the curves.
- Drawing: a black radial-gradient knob cap with a light pointer at `angle_for`. While shift is active, secondary labels are emphasised and the pointer shows the shift parameter. The tooltip appears on hover.

- [ ] **Step 1: Write the failing tests** (`tests/knob_format.rs`):
  - `angle_mapping`: `angle_for(0.0) == -135`, `angle_for(0.5) == 0`, `angle_for(1.0) == 135`.
  - `drag_math`: `drag_value(0.5, -100.0, false) == 1.0` (up 100 px = +0.5); `drag_value(0.5, 100.0, false) == 0.0`; `drag_value(0.5, -100.0, true) == 0.6`; clamping holds.
  - `shift_mapping`: `knob_param(Mix, true) == "fx_volume"`, `knob_param(Time, true) == "looper_speed"`, `knob_param(Activity, true) == "activity"`.
  - `hover_strings`: `hover_text(("MIX", "62%".into()), Some(("EFFECT VOLUME", "75%".into())), false) == "MIX 62% · Shift: EFFECT VOLUME 75%"`, and with override true it ends with `" · preset value"`.
  - `labels_match_panel`: `knob_label(Space) == ("SPACE", Some("REVERB TIME"))`.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test knob_format`. Expected: FAIL.
- [ ] **Step 3: Implement** `knob.rs` and `format.rs`, and wire the 8 knobs into the editor.
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS.
- [ ] **Step 5: Visual check** as in Task 7 (`ui-task8.png`), with shift both off and on if it can be shown (e.g. a debug env var `MC_UI_FORCE_SHIFT=1` read only in the standalone binary).
- [ ] **Step 6: Commit** `feat(mc-plugin): pedal knobs with shift layer and hover values`.

### Task 9: Selector, LEDs, looper panel, footswitches and status strip

**Files:**
- Create: `crates/mc-plugin/src/editor/panel.rs`, `crates/mc-plugin/tests/panel_logic.rs`
- Modify: `crates/mc-plugin/src/editor/{mod,format}.rs`

**Interfaces:**
- Consumes: `gestures::{Footswitches, Selector, Shift, UiOutput}`, `shared::{Shared, UiCommand, StatusSnapshot}`, `layout`, `format`.
- Produces in `format.rs`:
  - `pub fn strip_text(preset: PresetId, s: &StatusSnapshot, sub: Subdivision, effect_reverse: bool) -> StripText`.
  - `StripText` has the fields:
    - `preset` (e.g. `"MOSAIC B"`)
    - `tempo` (`"♩ 120.0 BPM (host)"`, or `"♩ 120.0 BPM (free)"` when the transport is stopped)
    - `subdiv` (`"SUBDIV TAP"`)
    - `looper` (`"LOOP —"` when Off/Armed with no length, else `"LOOP 0:07 / 0:18"`)
    - `progress: f32` (0..1)
    - `direction` (`"FWD"`/`"REV"`)
    - `dsp_note`: the fixed text `"DSP: placeholder (dry)"` until Plan 3 replaces the engine.
  - `pub fn bar_states(preset: PresetId, reverse: bool, looper: LooperState) -> [BarLook; 4]`:
    - The active variant's bar is amber and the others are white.
    - When the looper is Recording/Playing/Overdubbing, all bars take red/green/yellow respectively (manual p.14).
    - A USER preset shows its slot's bank colour (Red/Yellow/Green/Blue for banks 1–4) on the active bar.

**Behaviour:**
- **Selector knob:** vertical drag of 24 px or one wheel notch = one detent → `Selector::rotate`, set via `ParamSetter` on `preset`. Press/hold go through `Selector::press`/`tick`.
- **Bank LEDs:** clicking an effect name selects that effect, keeping the current variant. Clicking USER selects slot 1-A.
- **Indicator bars:** clicking a bar selects that variant.
- **Phrase Looper button:** click toggles `looper_on`. The LED pulses when Armed and is solid when a loop exists (from `StatusSnapshot.looper`).
- **REVERSE button:** toggles `looper_reverse`.
- **Looper option LEDs** (PRE-FX, LOOPER ONLY, BURST, QUANTIZE): clickable, toggling the corresponding params. This replaces the pedal's hold-to-configure menu (Claude's call: a direct toggle is the plugin-native equivalent).
- **SELECT/SHIFT:** press-and-hold = shift. The SUBDIV LED is lit; the TEMPO LED is greyed with a tooltip "Tempo follows DAW".
- **Footswitches:** mouse down/up → `Footswitches`, called every frame for hold timing. `UiOutput::Actions` → `shared.commands.push`. `Toggle` → `ParamSetter`. `PresetOp` → push.
- **Strip:** draw `StripText` as in the mockup, with the progress bar.
- **Repaint:** request a repaint every frame at ≥ 30 fps while the editor is open (status animation).

- [ ] **Step 1: Write the failing tests** (`tests/panel_logic.rs`):
  - `strip_for_mosaic_b`: `strip_text(PresetId(21), snapshot{tempo 120, playing, looper Off}, Tap, false)` gives preset `"MOSAIC B"`, tempo `"♩ 120.0 BPM (host)"`, subdiv `"SUBDIV TAP"`, looper `"LOOP —"`, direction `"FWD"`.
  - `strip_loop_time`: looper Playing, pos 7.4 s, len 18.0 s → `"LOOP 0:07 / 0:18"`, progress ≈ 0.411.
  - `strip_free_tempo_when_stopped`: `playing:false` → the tempo text ends with `"(free)"`.
  - `bars_follow_variant_and_looper`: preset 22 (variant C) → bar 2 amber, others white. Looper Recording → all red.
  - `user_bar_colour`: preset 52 (USER 3-A) → bar 0 green.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test panel_logic`. Expected: FAIL.
- [ ] **Step 3: Implement** `panel.rs` and the format functions, and wire everything into the editor.
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS.
- [ ] **Step 5: Visual check** as in Task 7 (`ui-task9.png`).
- [ ] **Step 6: Commit** `feat(mc-plugin): preset selector, indicator bars, looper panel, footswitches, status strip`.

### Task 10: Install, validate with editor, and acceptance checklist

**Files:**
- Create: `docs/plugin.md` (build, install, uninstall, what works now, placeholder-DSP note, parameter table pointer)
- Modify: `re/NOTES.md` is not touched. Nothing else.

- [ ] **Step 1: Bundle** `cargo xtask bundle mc-plugin --release`. Expected: success.
- [ ] **Step 2: Full validation including GUI** `tools/pluginval/pluginval.app/Contents/MacOS/pluginval --strictness-level 5 --validate-in-process --validate target/bundled/Microcosm.vst3`. Expected: `SUCCESS`. A GUI-test failure is a bug to fix in this task.
- [ ] **Step 3: Install**
  - `rm -rf ~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3 && cp -R target/bundled/Microcosm.vst3 ~/Library/Audio/Plug-Ins/VST3/`. This touches only that one bundle path.
  - Verify with `ls ~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3/Contents/MacOS/`.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: all pass (the Plan 1 suites included).
- [ ] **Step 5: Write `docs/plugin.md`.** Include an acceptance checklist for the user to run in Ableton Live 11:
  1. Rescan plugins; "Microcosm" by Hologram appears under audio effects.
  2. Insert it on a track; the pedal face opens and the strip shows the Live tempo with "(host)".
  3. Change Live's tempo; the strip follows.
  4. Stop the transport; the strip shows "(free)".
  5. Turn knobs; hover shows values; Shift (hold SELECT or keyboard Shift) shows the secondary functions.
  6. Rotate the selector through all 60 positions; names match the PC chart.
  7. Automate Mix and Preset from the arrangement; the UI follows.
  8. Save and reopen the Live set; parameters and user presets are restored.
  9. Close and reopen the editor 5×; no crash.
  10. Audio passes through dry (placeholder) with no clicks at 44.1 kHz and 48 kHz.
- [ ] **Step 6: Commit** `docs: plugin build/install guide and acceptance checklist`.

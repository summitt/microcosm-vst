# Plan 3 — Shared signal chain, grain engine and MOSAIC — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The plugin makes the pedal's sound for MOSAIC A–D. The input stage, the filters, the pitch modulation, the reverb, the Mix/Space gains and the 12-voice grain engine are written fresh in Rust, and every piece is proven bit-exact against the real firmware running in the Plan 1 emulator.

**Architecture:**
- **Oracle:** a test-only crate, `mc-diff`, drives the firmware in `bfin-emu`. It captures real calls of a firmware function during audio blocks, so each Rust port can be run from the identical state and compared byte for byte.
- **Ports:** they live in `mc-dsp`, which stays a pure library. `MicrocosmEngine` composes them in the firmware's main-process order and replaces `DryEngine` in the plugin.
- **Clean room:** every port first writes a findings note (`re/findings/*.md`) that documents the algorithm. The Rust is written from that note. No firmware bytes or code are copied into `mc-dsp` or `mc-plugin`.

**Tech Stack:** Rust 1.99, the existing workspace (`bfin-emu`, `mc-ref`, `mc-dsp`, `mc-plugin`), and Ghidra exports in `re/ghidra_export/` (`decomp.c`, `asm.tsv`; query with `re/tools/fn.sh ADDR` and `re/tools/ghq.sh`).

**Spec:** `docs/superpowers/specs/2026-10-22-microcosm-vst3-design.md`. Facts come from `re/NOTES.md` and `re/findings/` (`voice_engine.md`, `controls.md`, `presets.md`, `audio-io.md`, `rom-routines.md`, `emulator-selfcheck.md`, `engine_accessors.txt`, `preset_registrations.tsv`). Plan 1's ledger is `docs/superpowers/plans/2026-10-22-plan1-ledger.md` (Ruling 18).

## Global Constraints

- **Anti-goal (spec):** no firmware code, binary data or ROM contents in `mc-dsp` or `mc-plugin`. Constants and tables learned by reverse engineering are re-expressed in our own code.
- `mc-dsp` and `mc-plugin` must never depend on `bfin-emu`, `mc-ref` or `mc-diff`. `mc-diff` is a test-only crate (`publish = false`, no library consumers).
- The engine runs at 48 000 Hz in 16-sample blocks in **1.31 fixed point with saturating arithmetic** wherever the firmware does. Processing state uses `i32` (1.31) and the firmware's own widths, not floats, except where the firmware uses (soft) float.
- **Proof standard:** every ported function is **bit-exact** against the emulator on captured real calls (the "port protocol" below). Any tolerance must be justified in the task's findings note and listed in the task report.
- **Real-time safety in `process_block`:** no allocation, locking or I/O. Everything is preallocated in `new()`. This includes the record buffer of 0x180000 samples.
- Each preset carries a confidence label (spec): emulator-matched, partially verified or unverified. MOSAIC A–D must reach **emulator-matched**.
- Plugin identity stays as on `plan2-plugin-shell`: name `Microcosm`, vendor `Panic Signals`, VST3 class id `*b"HologramMcosmV01"`. Parameter IDs are permanent.
- Work on branch `plan3-engine-mosaic`, created from `plan2-plugin-shell` at `c189d44`. Commit messages end with the session's `Co-Authored-By` line.

## Port protocol (every port task follows it)

For a target firmware function `F` with state struct `S`:

1. **Read.** Read `F` with `re/tools/fn.sh <addr>` (decompile) and `re/tools/ghq.sh asm re/ghidra_export <addr>` (instructions), plus the callers and callees you need.
2. **Note.** Write or extend the task's findings note `re/findings/<module>.md`. Cover the algorithm in plain words and math, the struct field map (offset → meaning → type), constants with the address each was read from, and the power-on (constructor) state. This note is the clean-room spec.
3. **Test.** Write the differential test in `crates/mc-diff/tests/<module>.rs`. Use `mc_diff::capture_calls` (Task 3) to record **at least 64 real calls** of `F` from fixture blocks, with the fixture and knobs the task names. For each call:
   - decode the before-state into the Rust struct, using a decoder `pub fn decode_<type>(bytes: &[u8]) -> <Type>` added to the shared `crates/mc-diff/src/decode.rs` (Task 15 reuses every decoder);
   - run the Rust port on the captured inputs;
   - assert that every output buffer and every field of the after-state are **bit-exact**.
   On a mismatch, the assertion message names the call index, the field or sample index, and the expected and actual values (`mc_diff::assert_words_eq`).
4. **Setters.** Coefficient and parameter setters are tested by direct `Machine::call` on a fixture machine. Sweep `x` over `{0, 1/127, …, 127/127}` (all 128 CC values) plus `{0.25, 0.5, 0.75}`, and compare the struct fields the setter writes.
5. **Implement.** Write the Rust port in `mc-dsp`, from the note.
6. **Prove.** Run the test (`cargo test -p mc-diff --release --test <module>`) until it is bit-exact. A remaining mismatch is a bug to find, not a tolerance to add. If the cause is an emulator HLE ROM routine whose semantics are uncertain, record that in the note and in `re/findings/rom-routines.md`, and stop with DONE_WITH_CONCERNS.

## Review Focus

1. **Over-full-scale input.** Floats beyond ±1.0, e.g. a 2.0 square wave from the DAW, must saturate the way the converter and firmware would, never wrap. → Task 4, test `input_saturates_beyond_full_scale`.
2. **Preset switching mid-audio.** Switching every 100 ms for 10 s must keep the output finite and bounded (|x| ≤ 1.0) and free of runaway voices. → Task 15, test `preset_switch_storm_stays_bounded`.
3. **Host tempo extremes and changes.** At 20 BPM, 300 BPM, and with a jump from 60 to 240 BPM mid-play, grain lengths stay within the firmware clamps (≥ 1200 samples, ≤ 0x180000) and nothing panics. → Task 13, test `tempo_extremes_stay_in_firmware_ranges`.
4. **Long silence after loud input.** The reverb and grain tails decay. Output is below −80 dBFS 30 s after the input stops, with no limit-cycle hum above that. → Task 15, test `silence_after_noise_decays`.
5. **CPU.** `MicrocosmEngine` with 12 voices must render 10 s of audio in under 1 s in a release build on this Mac (arm64). → Task 15, test `renders_ten_times_realtime` (`#[ignore]`, release only).

---

## File Structure

```
crates/mc-diff/                      test-only oracle crate (publish = false)
  Cargo.toml                         deps: bfin-emu, mc-ref, mc-dsp, anyhow
  src/lib.rs                         Fixture, capture_calls, CallRecord, noise/test signals, assert_words_eq, byte helpers
  src/decode.rs                      snapshot-bytes → mc-dsp state decoders, one per ported type (grown by each port task)
  tests/*.rs                         one differential test file per port task
crates/mc-dsp/src/
  fixed.rs                           1.31 primitives (saturating add/sub, fractional multiply, 40-bit acc helpers, conversions)
  rom.rs                             our re-expression of the ROM DSP routines the firmware calls (fir, mean, sin, vector ops)
  chain/mod.rs                       shared chain modules (re-exports)
  chain/input.rs                     input stage: f32 ↔ codec word, negate, FIR35 dry path, input mode, clamp
  chain/band_filter.rs               FUN_11A06D34 band filter
  chain/envelope.rs                  envelope follower / onset level
  chain/gains.rs                     ramped gain vectors, Mix/Space laws, dry/fx/loop gains, bypass fade
  chain/lowpass.rs                   resonant low-pass (Filter / Resonance)
  chain/pitch_mod.rs                 modulated delay FUN_11A08298
  chain/reverb.rs                    reverb FUN_11A02C94, 4 modes
  voice/mod.rs, voice/rng.rs, voice/window.rs, voice/voice.rs, voice/engine.rs
  control/mod.rs, control/knobs.rs, control/tick.rs
  presets/mod.rs, presets/mosaic.rs
  microcosm.rs                       MicrocosmEngine: implements Engine in main-process order
re/findings/                          one note per module (named in each task)
```

---

### Task 1: Fix the slow selector drag that can save over a USER slot (Plan 2 residual)

**Files:** Modify `crates/mc-plugin/src/editor/panel.rs` (selector wiring) and `crates/mc-plugin/src/gestures.rs` if a helper fits there. Test: `crates/mc-plugin/tests/gestures.rs`.

**Background:**
- Plan 2's final re-review found that the panel feeds `Selector::motion` only from `resp.drag_delta()` once egui reports `dragged()`. egui 0.31 does that only after the pointer has moved more than 6 px from the press origin.
- As a result, a slow 4–8 px drag within 800 ms, while a copy is pending on a USER slot, still fires Save.

**Interfaces — Produces:** `pub fn press_travel(origin: (f32, f32), now: (f32, f32)) -> f32` in `gestures.rs`: the Euclidean distance between the two points.

- [ ] **Step 1: Write failing tests.**
  - `press_travel_is_distance`: `press_travel((0.,0.),(3.,4.)) == 5.0`.
  - `selector_small_drag_cancels_hold`:
    1. `Selector::press(Down)` at t=0.
    2. Feed `motion(press_travel(origin, pointer))` with total travel growing to 4 px by t=500.
    3. `tick(800)` with `copy_pending` on a USER slot → no `PresetOp`.
    4. The following `press(Up)` → no `Toggle(Reverse, …)`.
- [ ] **Step 2: Run** `cargo test -p mc-plugin --test gestures`. Expected: FAIL (missing `press_travel`).
- [ ] **Step 3: Implement.**
  - Add `press_travel`.
  - In `panel.rs`, while `resp.is_pointer_button_down_on()`, compute the travel from `resp.interact_pointer_pos()` relative to the press origin recorded on Down. Feed the travel increase each frame into `Selector::motion`, whether or not egui says `dragged()`.
  - Keep the existing detent rotation from `drag_delta`.
- [ ] **Step 4: Run** `cargo test -p mc-plugin`. Expected: PASS. Then bundle (`cargo xtask bundle mc-plugin --release`) and run pluginval strictness 5 with GUI tests (`tools/pluginval/pluginval.app/Contents/MacOS/pluginval --strictness-level 5 --validate-in-process --validate target/bundled/Microcosm.vst3`). Expected: `SUCCESS`.
- [ ] **Step 5: Commit** `fix(mc-plugin): any selector movement cancels the hold, even below egui's drag threshold`.

### Task 2: Emulator self-check for all 11 effects (Plan 1 Ruling 18)

**Files:** Modify `crates/bfin-emu/tests/differential.rs` and `re/findings/emulator-selfcheck.md`. Modify bfin-emu SLEIGH/source only if a divergence is found.

**Background:**
- `callback_matches_ghidra_pcode_emulator` (`#[ignore]`) compares one audio callback for MOSAIC A between bfin-emu and Ghidra's PcodeEmulator (method in `re/findings/emulator-selfcheck.md`).
- Ruling 18 requires the same check for every effect before its references count as authoritative.

**Interfaces — Produces:** a test `callback_matches_ghidra_for_each_effect`, `#[ignore]`, with one case per program `[0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40]` (variant A of each effect). Each case:
1. Boots, engages, sends `pc:<n>` and CC 6, 7 and 11 (Activity, Shape, Repeats) = 64, and CC 9 (Mix) = 64.
2. Pre-rolls until the preset is loaded.
3. Runs 32 noise warm-up blocks, plus 1 024 more blocks so the step patterns are running.
4. Snapshots at the callback entry and compares one callback between the two emulators.

- [ ] **Step 1:** Add the parameterised test, reusing the existing single-case machinery. Keep the MOSAIC A test unchanged.
- [ ] **Step 2: Run** `cargo test -p bfin-emu --release --test differential -- --ignored callback_matches_ghidra_for_each_effect`. Expected: 11 cases identical. It is slow (Ghidra headless per case); run it in the background.
- [ ] **Step 3:** For any divergence:
  1. Find the instruction.
  2. Fix bfin-emu (SLEIGH or HLE).
  3. Add a focused regression test to `crates/bfin-emu/tests/decode.rs` or `rom.rs`, citing the PRM.
  4. Re-run.
- [ ] **Step 4:** Extend `re/findings/emulator-selfcheck.md` with a per-effect results table: instruction count, HLE calls, result.
- [ ] **Step 5: Commit** `test(bfin-emu): emulator matches Ghidra p-code for all 11 effects`.

### Task 3: The `mc-diff` oracle crate, fixed-point primitives and ROM routines

**Files:**
- Create: `crates/mc-diff/{Cargo.toml, src/lib.rs, tests/rom.rs}`, `crates/mc-dsp/src/{fixed.rs, rom.rs}`.
- Modify: the workspace `Cargo.toml` (member `crates/mc-diff`; `[profile.dev.package.mc-diff] opt-level = 2`), `crates/mc-dsp/src/lib.rs`.

**Interfaces — Produces:**
- `mc_diff::elf() -> PathBuf`: `re/build/mc_app.elf`, located relative to `CARGO_MANIFEST_DIR`.
- `pub struct Knobs(pub Vec<(u8, u8)>)`: CC number/value pairs sent after the preset load.
- `pub fn fixture(name: &str, program: u8, knobs: &Knobs, warmup_blocks: usize) -> Machine`:
  1. Boot, engage (CC 102 = 127) and send `pc:program`.
  2. Pre-roll silent blocks until `!midi::preset_load_pending` and `audio::gains_settled` (cap 9 000).
  3. Send the knobs, then run `warmup_blocks` of `noise_block`.
  4. Snapshot to `target/mc-diff/fixtures/<name>-<elf sha256 prefix>/`. If that directory exists, load it instead (`Machine::load_snapshot`).
- `pub fn noise_block(seed: &mut u64) -> [[i32; 2]; 16]`: deterministic white noise at about −6 dBFS in 1.31, with the codec's 24-bit quantisation (low 8 bits zero).
- `pub struct CallRecord { pub args: Vec<u32>, pub before: Vec<(u32, Vec<u8>)>, pub after: Vec<(u32, Vec<u8>)> }`.
- `pub fn capture_calls(m: &mut Machine, func: u32, nargs: usize, regions: impl Fn(&[u32]) -> Vec<(u32, u32)>, blocks: usize, input: impl FnMut() -> [[i32; 2]; 16], max_calls: usize) -> anyhow::Result<Vec<CallRecord>>`:
  1. For each block, call `audio::begin_block`.
  2. Repeatedly `run_until_any(&[func, CALLBACK_RETURN])`. On each hit of `func`, read `nargs` arguments (R0–R2, then the stack per the ABI in `bfin_emu::call`).
  3. Dump the `regions(args)` address ranges, run to the caller's RETS, and dump them again.
  4. Finish the block with `audio::finish_block`.
  `CALLBACK_RETURN = 0x080E0AB6` (the audio callback's return address, from `emulator-selfcheck.md`). Stop at `max_calls`.
- `pub fn assert_words_eq(what: &str, call: usize, expected: &[i32], actual: &[i32])`: panics with the first mismatching index and both values in hex.
- `pub fn read_i32s(bytes: &[u8]) -> Vec<i32>` and `pub fn region<'a>(r: &'a [(u32, Vec<u8>)], addr: u32, len: usize) -> &'a [u8]`: byte-decode helpers.
- In `mc-dsp`:
  - `fixed.rs`: `pub type Fr32 = i32;` plus the saturating and fractional primitives the ports need. Examples: `add_sat`, `sub_sat`, `mul_fr` (Blackfin fractional multiply with the firmware's rounding mode), `abs_sat`, `neg_sat`. Each is unit-tested with PRM edge cases, e.g. `mul_fr(i32::MIN, i32::MIN) == i32::MAX` and `add_sat(i32::MAX, 1) == i32::MAX`.
  - `rom.rs`: our re-expression of every ROM routine the DSP path calls, taken from `re/findings/rom-routines.md` and our own HLE code in `crates/bfin-emu/src/rom/`. That HLE code is ours, so porting it is allowed. Examples: `fir_fr32`, `mean_fr32`, `sin_fr32`, `cos_fr32`, the vector helpers used by the main process and voice render, and `f_to_fr32`. Same names as the findings doc, with Rust signatures on slices.

- [ ] **Step 1: Write failing tests** in `crates/mc-diff/tests/rom.rs`. For each ROM routine in `rom.rs`, call the ROM address on a fixture machine through `Machine::call` (the HLE answers), with at least 256 seeded random input vectors including edge values (0, ±full scale, i32::MIN). Assert the Rust result is bit-exact. Also add `fixture_is_cached` (a second `fixture` call loads from disk; it must be ≥ 10× faster than the first) and `capture_sees_band_filter_calls` (capturing `0x11A06D34` over 4 MOSAIC A blocks returns ≥ 4 records whose before and after regions differ).
- [ ] **Step 2: Run** `cargo test -p mc-diff --release --test rom`. Expected: compile failure.
- [ ] **Step 3: Implement** `mc-diff` and `fixed.rs`/`rom.rs`.
- [ ] **Step 4: Run** `cargo test -p mc-diff --release` and `cargo test -p mc-dsp`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-diff): firmware oracle; feat(mc-dsp): fixed-point and ROM routine re-expressions`.

### Task 4: Input stage, dry path and output words

**Files:** Create `crates/mc-dsp/src/chain/{mod,input}.rs`, `crates/mc-diff/tests/input.rs`, `re/findings/chain-input.md`.

**Background:** `re/findings/audio-io.md` documents the stage:
- input words are negated on read and clamped to ±`audio+0xD0`;
- `fir_fr32` with 35 taps at `0x11902F08` gives a 17-sample delay;
- input mode `audio+0x50` (0 = mono from the second word, 3 = zero R);
- the dry gain ramp (`obj+0x1DC`, target `+0x21C`) and the truncation one stage later;
- the output words `obj+0x10AC`/`+0x106C`.

The main process is `FUN_11A02F48` (`re/findings/main_process_11a02f48.c`), steps 1–3 and 10.

**Interfaces — Produces:**
- `pub struct InputStage` with `new()` (power-on state) and `process(&mut self, words: &[[i32; 2]; 16], out_l: &mut [Fr32; 16], out_r: &mut [Fr32; 16])`: input codec words → negated, clamped, FIR'd, mode-applied channels.
- `pub fn f32_to_word(x: f32) -> i32`: 24-bit codec word, saturating at ±(2²³−1).
- `pub fn word_to_f32(w: i32) -> f32`.
- `pub const DRY_LATENCY: u32 = 17;`

- [ ] **Step 1: Write failing tests:**
  - The port-protocol capture of the input section on fixture `mosaic-a` (program 20, Mix CC9 = 0, 32 warm-up blocks): compare the after-FIR channel buffers at the point the main process hands them on.
  - `input_saturates_beyond_full_scale`: `f32_to_word(2.0) == 0x7FFFFF`, `f32_to_word(-2.0) == -0x800000`, and NaN → 0.
  - `dry_impulse_delay_is_17`: an impulse through `InputStage` peaks at sample index 17.
- [ ] **Step 2: Run** the tests. Expected: FAIL.
- [ ] **Step 3: Implement** from the note. The FIR taps are re-expressed as a Rust const array in the note's documented form.
- [ ] **Step 4: Run** `cargo test -p mc-diff --release --test input` and `cargo test -p mc-dsp`. Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): input stage and dry path, bit-exact`.

### Task 5: Band filter and envelope follower

**Files:** Create `crates/mc-dsp/src/chain/{band_filter,envelope}.rs`, `crates/mc-diff/tests/{band_filter,envelope}.rs`, `re/findings/chain-filters.md`.

**Background:**
- `FUN_11A06D34(state, in, out)` (`voice_engine.md` § Band filter) is used at three sites: `audio+0x164C`, `+0x1700` and `+0x173C`. Port it together with its coefficient setters.
- The envelope follower is main-process step 6: two one-pole stages on |x|, coefficient pairs `audio+0x710/714/718` and `+0x740/744/748`, and a `mean_fr32` reduction giving the onset level. It also covers the detector at `0x0800D078` with its attack/release setters `FUN_080C0BE8`/`FUN_080C0C28` (powf-based).

**Interfaces — Produces:**
- `pub struct BandFilter`: `new()`, `process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16])`, and setters named after what they set (e.g. `set_highpass`, `set_lowpass`), one per firmware setter.
- `pub struct EnvelopeFollower`: `new()`, `process(&mut self, l: &[Fr32; 16], r: &[Fr32; 16]) -> Fr32` returning the onset level, plus `set_attack(f32)`/`set_release(f32)` mirroring the firmware setters' units.

- [ ] **Step 1: Write failing tests:** captures of `0x11A06D34` at all three sites (distinguish them by the state pointer) and of the envelope stage, plus setter sweeps per the port protocol.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the `band_filter` and `envelope` tests. Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): band filter and envelope follower, bit-exact`.

### Task 6: Gains, Mix/Space laws and the global knob layer

**Files:** Create `crates/mc-dsp/src/chain/gains.rs`, `crates/mc-dsp/src/control/{mod,knobs}.rs`, `crates/mc-diff/tests/{gains,knobs}.rs`, `re/findings/chain-gains.md`.

**Background** (`re/findings/controls.md`):
- ramp targets in 1.31, ramped linearly over 256 samples with step `|Δ| >> 8` (`FUN_11A01E2A`/`FUN_11A01E56`);
- the Mix law (`FUN_11A01E82`) and the Space law (`FUN_11A01F4A`, 32-step quantisation, < 0.01 → 0, reverb-send `min(x/0.3, 1) × table[mode]`);
- loop level `FUN_11A0179A`, effect volume `FUN_080DB5EA` and the bypass/engage fade on `audio+0x94` (`FUN_11A01B46`).

The knob entry point is `FUN_080D9900(app, raw, knob)` → `FUN_080DF7BE(knob_id, x)`, with shift functions per the table in `controls.md`.

**Interfaces — Produces:**
- `pub struct Ramp`: `new(value)`, `set_target(Fr32)`, `next_block(&mut self) -> [Fr32; 16]`.
- `pub struct Gains`: dry, wet, fx volume, loop level, reverb send, engage fade. Methods `new()`, `set_mix(f32)`, `set_space(f32)`, `set_fx_volume(f32)`, `set_loop_level(f32)`, `set_reverb_mode(u8)`, `set_engaged(bool)`, plus `block(&mut self) -> GainBlock` (the ramped vectors for one block).
- `pub struct KnobLayer`: `apply(&mut self, c: &ControlState, prev: &ControlState, out: &mut KnobTargets)`. It maps `ControlState` fields (0..1 floats, which equal CC/127) through the firmware curves. `KnobTargets` holds every engine-facing target: filter cutoff, resonance, mod rate, mod depth, Space, Mix, reverb mode, loop level, fx volume, subdivision. Field names come from the note.

- [ ] **Step 1: Write failing tests:**
  - setter sweeps of each gain and law function via `Machine::call`;
  - a capture of the gain-ramp application in the main process;
  - `knob_layer_matches_firmware`: for every knob id and both shift layers, for all 128 raw values, call `FUN_080D9900` on the fixture and compare the app/audio fields it writes with the Rust targets.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): gain stages, Mix/Space laws and knob layer, bit-exact`.

### Task 7: Resonant low-pass filter (Filter and Resonance)

**Files:** Create `crates/mc-dsp/src/chain/lowpass.rs`, `crates/mc-diff/tests/lowpass.rs`, `re/findings/chain-lowpass.md`.

**Background:**
- The Filter knob writes `app+0x4760` (`FUN_080DB20C`: `x<0.5 → 0.74x/0.5`, else `0.74 + (x−0.5)·0.26/0.5`).
- Resonance comes from `FUN_080DB4D0` (`min(0.9x, 0.9)`).
- The filter object's API is `FUN_11A078A8` (cutoff), `FUN_11A077FE` (resonance) and `FUN_11A06B9C` (mode). That object is also used per voice (`voice+0x4EC`).
- First, find where the global filter is applied in the chain: trace the readers of `app+0x4760` and of the filter object. Record that in the note.

**Interfaces — Produces:** `pub struct ResonantFilter`: `new()`, `set_cutoff(f32)`, `set_resonance(f32)`, `set_mode(u8)`, `process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16])`. The same type is reused per voice in Task 11.

- [ ] **Step 1: Write failing tests:** captures of the filter's process function with the Filter knob at CC 0, 32, 64, 96, 127 and Resonance at 0, 64, 127 (one fixture per combination, or knob changes between captures), plus setter sweeps.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): resonant low-pass filter, bit-exact`.

### Task 8: Pitch-modulation delay

**Files:** Create `crates/mc-dsp/src/chain/pitch_mod.rs`, `crates/mc-diff/tests/pitch_mod.rs`, `re/findings/chain-pitch-mod.md`.

**Background:** `FUN_11A08298(audio+0x238, L, R, …, +0x140000)` is the modulated delay (inferred). Its parameter setters are Mod depth `FUN_080D55AA` (`app+0x476C`) and Mod rate `FUN_080DB556`. Confirm the role, the LFO shape, and the delay buffer size and placement.

**Interfaces — Produces:** `pub struct PitchMod`: `new()` (allocates the delay line), `set_depth(f32)`, `set_rate(f32)`, `process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16])`.

- [ ] **Step 1: Write failing tests:** captures with Mod depth (Shift+Repeats, CC19) at 0, 64, 127 and Mod freq (CC14) at 0, 64, 127. Compare the output buffers, the LFO phase and the delay-line write region touched by each call.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): pitch-modulation delay, bit-exact`.

### Task 9: Reverb (4 modes)

**Files:** Create `crates/mc-dsp/src/chain/reverb.rs`, `crates/mc-diff/tests/reverb.rs`, `re/findings/chain-reverb.md`.

**Background:** The candidate is `FUN_11A02C94(audio, …)` (690 bytes), with tables at `0x8C000054`/`0x8C000060` (stride 40 bytes per mode) and the band filter at `audio+0x173C`. The four modes are Bright Room, Dark Medium, Large Hall and Ambient (manual p.12), selected by `clamp(int(4x), 0, 3)`. Confirm the topology (delays, all-passes, damping, modulation), the buffer sizes, and how Space and the mode reach it.

**Interfaces — Produces:** `pub struct Reverb`: `new()` (allocates the delay lines), `set_mode(u8)`, `set_time(f32)` if the firmware has a continuous control, and `process(&mut self, l: &mut [Fr32; 16], r: &mut [Fr32; 16])`. The exact send/return split goes in the note.

- [ ] **Step 1: Write failing tests:** captures in all 4 modes (CC20 = 0, 40, 80, 127) with Space (CC12) at 64 and 127. Compare the output buffers and all reverb state the call writes.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): reverb with 4 modes, bit-exact`.

### Task 10: Random generator, grain windows and voice trigger

**Files:** Create `crates/mc-dsp/src/voice/{mod,rng,window}.rs` and the trigger half of `voice/voice.rs`, plus `crates/mc-diff/tests/voice_trigger.rs` and `re/findings/voice-trigger.md`.

**Background** (`voice_engine.md` § Voice, `voice_render_080b8c68.c`):
- **Random generator:** `FUN_080E2D58`, including its power-on seed and every caller's use.
- **Trigger:** `FUN_080B8C68`. It latches the length, start, direction, speed mode, window shape and fades (`+0x310 = 400`, `+0x318 = 200`, …), enforces the length clamps (min 1 200; ≥ 4 800 at 2×; ≥ 9 600 at 4×; reset to 12 000 if > 0x180000) and handles onset lag and repeat-interval modes.
- **Window shapes:** 0 flat, 1 decay, 2 triangle, 3 rise, 4 sine, 10 trapezoid.
- **Kaiser β = 15 risk:** the `gen_window` window has a low-confidence ROM label. If the window tables come from it, the test against the HLE proves only our own assumption. Mark this in the note.

**Interfaces — Produces:**
- `pub struct Rng`: `power_on()`, `next(&mut self) -> u32`, plus the range helper the firmware uses, e.g. `range(&mut self, lo, hi)`.
- `pub enum WindowShape { Flat, Decay, Triangle, Rise, Sine, Trapezoid }` and `pub fn window_block(shape, phase, …) -> [Fr32; 16]`.
- `pub struct Voice` with every field the trigger and render use, named after the note's field map. Includes `Voice::new(index: u8)` and `Voice::trigger(&mut self, ctx: &TriggerCtx, rng: &mut Rng)`, where `TriggerCtx` carries the engine-level values the trigger reads.

- [ ] **Step 1: Write failing tests:**
  - a capture of `FUN_080B8C68` over MOSAIC A blocks (≥ 64 triggers), comparing the full 0x748-byte voice after each trigger plus the RNG state;
  - `rng_matches_firmware`: 10 000 draws from the power-on state, compared with repeated `Machine::call` of `FUN_080E2D58`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): random generator, grain windows and voice trigger, bit-exact`.

### Task 11: Voice render

**Files:** Complete `crates/mc-dsp/src/voice/voice.rs`. Create `crates/mc-diff/tests/voice_render.rs` and `re/findings/voice-render.md`.

**Background:**
- `FUN_080B93DC(voice, …)` (`voice_render_080b93dc.c`): the inner sample loop at 1×, 2× and 4×, and the fractional rate via the 40-bit helpers `0x0402287C`/`0x04020E98`, with the rate at `+0x450/+0x454` (`FUN_080B8068`).
- Window application, the L/R gains `+0x130/+0x134` (via `rom_vec_0401eb70`), and the per-voice filter (`+0x4DC`, the `ResonantFilter` from Task 7).
- Find the bit-crusher if the render contains it, and document it either way.

**Interfaces — Produces:** `Voice::render(&mut self, record: &RecordBuffer, out_l: &mut [Fr32; 16], out_r: &mut [Fr32; 16])`. `RecordBuffer` is the 0x180000-sample circular buffer type defined here (`new()` allocates; `write_block`; `read(pos)`), owned by the engine in Task 12.

- [ ] **Step 1: Write failing tests:** a capture of `FUN_080B93DC` (≥ 64 calls, all 12 voices). The before-state includes the voice and the record-buffer window the voice reads. Compare the voice after-state and the output accumulators bit-exact.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): voice render, bit-exact`.

### Task 12: Grain engine process and engine setters

**Files:** Create `crates/mc-dsp/src/voice/engine.rs`, `crates/mc-diff/tests/grain_engine.rs`, `re/findings/grain-engine.md`.

**Background:**
- `FUN_080BA72C(engine, buf)` covers voice stealing (`FUN_080BA556`, the oldest idle voice by `+0x468`/`+0x46C`) and the gain ramp `engine+0x120 → +0x124` with step `+0x11C` (`FUN_080BA6F6`).
- It keeps a 32-slot onset history (`+0x595C` times, `+0x59DC` ages, `+0x5ADC` valid flags, wrapping at 86 400 000) and writes the record buffer.
- It applies the active-voice budget `DAT_080065E0` and calls `FUN_080B93DC` for each voice.
- The setters are listed in `engine_accessors.txt` (`FUN_080BF916` reset, `FUN_080BB6BA` lag, `FUN_080BB3E8`, `FUN_080BEFDE`, `FUN_080BC1DC`, `FUN_080BB440`, `FUN_080BC03C`, `FUN_080BB31A` speed mode, …). Port every setter the MOSAIC apply callbacks and step callbacks call (Task 14 lists them); the others can wait for their presets.

**Interfaces — Produces:**
- `pub struct GrainEngine`: `new()`, `process(&mut self, input_l: &[Fr32; 16], input_r: &[Fr32; 16], onset: Fr32, out_l: &mut [Fr32; 16], out_r: &mut [Fr32; 16])`, and `pub fn set_voice_budget(&mut self, n: u8)`.
- One method per firmware setter, named after the note, e.g. `reset_defaults`, `set_onset_lag(u8)`, `set_speed_mode(voice: usize, mode: u8)`, `set_repeat_mode(u8)`.

- [ ] **Step 1: Write failing tests:**
  - a capture of `FUN_080BA72C` (≥ 64 calls) comparing the engine struct, all 12 voices, the onset history and the record-buffer region written that block;
  - setter tests by `Machine::call` with the values the MOSAIC callbacks use.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): grain engine process and setters, bit-exact`.

### Task 13: Control tick, step clock and host tempo

**Files:** Create `crates/mc-dsp/src/control/tick.rs`, `crates/mc-diff/tests/tick.rs`, `re/findings/control-tick.md`.

**Background:**
- The firmware's 1 ms FreeRTOS tick (timer callback `FUN_080E0BF0`) runs every 48 samples, i.e. every 3 blocks.
- The normal-mode tick `FUN_080DED5C` sets the voice budget `min(DAT_0800D450 + 1, 13 − load)`.
- Step clock `FUN_080E06B6`: when `tick % div == 0`, `step = (tick / div) % desc.steps` (`app+0x314`).
- `FUN_080E087C` syncs the modules to the tempo (engine length = tempo × 24 × k).
- The pedal's tempo comes from tap or MIDI clock; ours comes from the host (spec goal 4). Find the firmware's tempo representation (period in ticks or samples) and its power-on default, and record both in the note.

**Interfaces — Produces:** `pub struct ControlClock`:
- `new()`
- `set_tempo_bpm(f64)`
- `align_to_beat(&mut self, beat: f64)`: sets the tick phase so that step boundaries fall on host subdivision boundaries (spec: lock to the transport). It is called when `BlockContext.jumped` is set or playback starts.
- `block(&mut self, sub: Subdivision) -> TickEvents`: called once per 16-sample block. Returns whether a 1 ms tick fired, the step index if it changed, and the voice budget.

Firmware parity holds when the tempo equals the firmware default and the alignment is untouched. That is how the tests run.

- [ ] **Step 1: Write failing tests:**
  - `tick_sequence_matches_firmware`: over 3 000 blocks of the MOSAIC A fixture, the Rust tick, step and budget sequence equals the firmware's (read `app+0x314` and `DAT_080065E0` after every block).
  - `tempo_extremes_stay_in_firmware_ranges`: at 20 BPM, 300 BPM and a 60→240 BPM jump, every engine-facing length stays within [1200, 0x180000] and the step index stays below the step count.
  - `beat_alignment_puts_steps_on_grid`: at 120 BPM, subdivision `TAP`, aligned at beat 0, step changes happen within one block of each beat.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-dsp): control tick, step clock and host-tempo lock`.

### Task 14: MOSAIC A–D presets

**Files:** Create `crates/mc-dsp/src/presets/{mod,mosaic}.rs`, `crates/mc-diff/tests/mosaic.rs`, `re/findings/preset-mosaic.md`.

**Background:**
- The MOSAIC apply callbacks are A `0x8C048D94`, B `0x8C048F40`, C `0x8C048FE4` and D `0x8C049088` (`presets.md`, `preset_callbacks.c`). Step counts are 8, 8, 8 and 2.
- Each apply registers a per-step callback, like ARP's `FUN_080D5660(app, &…, cb)`. Find MOSAIC's step function and port it.
- Activity sets the number of active loopers. Speed sets are A normal+double, B normal+half, C all double, D half/normal/double/quad (manual p.7).
- Preset change sequence (`presets.md` steps 3–5): the gain fade to 0 (`FUN_11A01A90`/`11A01AA4` with `0x51EB85`), engine fade `FUN_080BA5FC(engine, 400.0)`, then the apply on the next tick.

**Interfaces — Produces:**
- `pub trait PresetProgram { fn apply(&mut self, e: &mut GrainEngine, k: &KnobTargets); fn step(&mut self, step: u32, e: &mut GrainEngine, c: &ControlState, rng: &mut Rng); fn steps(&self) -> u32; }`
- `pub fn program_for(preset: PresetId) -> Option<Box<dyn PresetProgram>>`, which returns `Some` for 20–23 only. Programs are allocated at engine construction, not in `process`.

- [ ] **Step 1: Write failing tests:** for each of programs 20–23, with Activity and Repeats at CC 0, 64 and 127:
  - after the preset load, the engine and voice state equals the firmware's;
  - over 1 000 blocks, the engine state after every step callback equals the firmware's, captured at the step callback's return.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS, bit-exact.
- [ ] **Step 5: Commit** `feat(mc-dsp): MOSAIC A–D presets, bit-exact`.

### Task 15: `MicrocosmEngine` and block-level proof

**Files:** Create `crates/mc-dsp/src/microcosm.rs`, `crates/mc-diff/tests/engine_blocks.rs`, `crates/mc-dsp/tests/engine_behaviour.rs`. Modify `crates/mc-dsp/src/lib.rs` to export `MicrocosmEngine`.

**Background:**
- `MicrocosmEngine` composes Tasks 4–14 in the order of `FUN_11A02F48` (`voice_engine.md` § Main block process): engage fade → input → band filter → envelope → grain engine → wet band filter → pitch mod → reverb path → gains/mix → output.
- The looper (Plan 6), Hold and Reverse (Plan 4) are inactive: model their "off" paths exactly, and leave their "on" paths as unimplemented branches that pass audio through.
- The engine takes `ControlState`, `BlockContext` and `Actions`. Knobs map through `KnobLayer`, tempo and beat through `ControlClock`, and the preset through `program_for`.
- A preset without a program (not ported yet) runs the full shared chain with the grain engine silent.

**Interfaces — Produces:** `pub struct MicrocosmEngine` implementing `mc_dsp::Engine`:
- `new()` gives the power-on state with preset 20 loaded the way the firmware loads it after boot.
- `latency()` returns `DRY_LATENCY` (17).
- `process_block` converts f32 ↔ codec words with `f32_to_word`/`word_to_f32`, so a DAW signal at 1.0 is converter full scale.
- `status()` reports Off/Armed from `looper_on`.

`pub fn is_ported(preset: PresetId) -> bool` returns true for 20–23.

- [ ] **Step 1: Write failing tests:**
  - `engine_blocks_match_firmware_from_snapshot` (mc-diff):
    - load every Rust module's state from the `mosaic-a` fixture snapshot (each task's decoder);
    - run 3 000 blocks of noise in both;
    - change knobs every 500 blocks (CC 6/7/8/9/11/12 to fresh seeded values, mirrored into `ControlState` as v/127);
    - the outputs must be bit-exact.
  - `engine_cold_start_matches_mc_ref` (mc-diff):
    - `MicrocosmEngine::new()` against the firmware from boot, both fed the same silent pre-roll plus 10 s of test signal (seeded noise bursts, a sine sweep and decaying plucks generated in the test);
    - the outputs must be bit-exact.
    - If a boot-state source that cannot be modelled is found (e.g. a timer-seeded RNG), document it in `re/findings/engine.md`. Then require the RMS error to be at least 60 dB below the signal over the last 9 s, and print the error.
  - `preset_switch_storm_stays_bounded`, `silence_after_noise_decays` and `renders_ten_times_realtime` (`#[ignore]`) in `crates/mc-dsp/tests/engine_behaviour.rs`, per the Review Focus.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** Compose the per-type decoders in `crates/mc-diff/src/decode.rs` into `decode_engine(snapshot) -> MicrocosmEngine`. They construct the `mc-dsp` types through their public fields or constructors. `mc-dsp` gains no dependency on the decoder.
- [ ] **Step 4: Run** `cargo test -p mc-diff --release --test engine_blocks` and `cargo test -p mc-dsp --release --test engine_behaviour -- --include-ignored`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-dsp): MicrocosmEngine, bit-exact against the firmware for MOSAIC A`.

### Task 16: The plugin plays MOSAIC

**Files:** Modify `crates/mc-plugin/src/lib.rs` (engine type), `crates/mc-plugin/src/editor/format.rs` and `panel.rs` (the DSP note), `docs/plugin.md`, and the tests that name `DryEngine` or the placeholder note.

**Interfaces — Consumes:** `MicrocosmEngine`, `is_ported`.

**Behaviour:**
- **Engine:** `Microcosm` uses `HostAdapter<MicrocosmEngine>`. Latency becomes the adapter latency plus 17 engine samples (reported to the host).
- **Polarity** (Claude's call, recorded as a ruling): the firmware's dry path inverts polarity (`out = −FIR(in)`, `audio-io.md`), and the analogue stages' polarity is unknown. The plugin multiplies the engine output by −1 at the plugin boundary, so a Mix-at-zero signal comes out in phase with the DAW input. Engine parity tests stay on the firmware's polarity.
- **Strip DSP note:**
  - `"DSP: emulator-matched"` for presets where `is_ported` is true;
  - `"DSP: <EFFECT> not ported yet"` otherwise, e.g. `"DSP: ARP not ported yet"`;
  - USER slots show the note for their saved effect.
- **Docs:** `docs/plugin.md` gains a "Sound status" section listing each preset's confidence label. The checklist gains a listening step: MOSAIC A–D change the sound, and Mix at 0 passes dry audio, in phase.

- [ ] **Step 1: Write failing tests:**
  - `plugin_latency_includes_engine`: at 48 kHz the reported latency is 16 + 17 = 33.
  - `strip_note_by_port_status`: 20 → "DSP: emulator-matched", 0 → "DSP: ARP not ported yet".
  - `dry_mix_is_in_phase`: through the full adapter + engine at 48 kHz with Mix = 0, an impulse comes out positive at the reported latency.
- [ ] **Step 2: Run** `cargo test -p mc-plugin`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS. Then run `cargo tree -p mc-plugin | grep -E "bfin-emu|mc-ref|mc-diff"` (expected: no output), bundle, run pluginval strictness 5 with GUI tests (expected: `SUCCESS`), and reinstall only `~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3`.
- [ ] **Step 5: Commit** `feat(mc-plugin): plays MOSAIC A–D through the bit-exact engine`.

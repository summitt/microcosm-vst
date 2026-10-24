# Plan 4 — Hold, Reverse, power-on values and the shared back end's loose ends — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Hold and Reverse behave in the plugin exactly as on the pedal, proven bit-exact against the firmware emulator for MOSAIC A–D. The plugin starts from the firmware's power-on values. The oracle's fixture cache can no longer serve captures from an outdated emulator. This completes spec milestone 4 (shared back end).

**Architecture:**
- **Engine side (already ported):** Plan 3 ported the grain engine's Hold machinery (`GrainEngine::set_hold`, the record fade, the onset freeze, the voice latches) and MOSAIC's branches on Hold and Reverse. What is missing is the **application layer** that turns a control into those engine calls:
  - Hold: FUN_080D7BE0, gated on engaged app+0x66C;
  - Reverse: FUN_080DB372 (app+0x47D0, and every voice's +0x370 via FUN_080BB390);
  - the release calls in the engage, bypass and copy paths.
  `MicrocosmEngine` gains these and drives them from `ControlState::hold` / `reverse`, which it ignores today.
- **Proof:** new mc-diff tests send the firmware CC 48 (Hold) and CC 47 (Reverse) through `bfin_emu::midi::cc` and mirror the same change into `ControlState`, then compare output words and engine state every block.
- **Plugin:** the editor's existing Hold/Reverse toggles already write the `hold` / `reverse` params. The engine now reports what the firmware actually did (`EngineStatus`), and the editor follows it, so the LEDs never lie.

**Tech Stack:** Rust 1.99; the existing workspace (`bfin-emu`, `mc-ref`, `mc-dsp`, `mc-diff`, `mc-plugin`); Ghidra exports in `re/ghidra_export/` (`re/tools/fn.sh ADDR`, `re/tools/ghq.sh`).

**Spec:** `docs/superpowers/specs/2026-10-22-microcosm-vst3-design.md` (milestone 4: "Shared back end: … Hold, Reverse"). Facts come from `re/findings/hold-reverse-survey.md` (the survey for this plan), plus `preset-mosaic.md`, `engine.md`, `control-tick.md` and `grain-engine.md`.

## Global Constraints

- **Anti-goal (spec):** no firmware code, binary data or ROM contents in `mc-dsp` or `mc-plugin`. Constants learned by reverse engineering are re-expressed in our own code.
- `mc-dsp` and `mc-plugin` never depend on `bfin-emu`, `mc-ref` or `mc-diff`. `mc-diff` stays test-only (`publish = false`).
- **Proof standard:**
  - Every firmware behaviour ported here is bit-exact against the emulator, over real blocks driven through the firmware's own input paths (MIDI CC / PC), on output words and on engine state.
  - Any tolerance must be justified in the task's findings note.
  - The port protocol of Plan 3 (`docs/superpowers/plans/2026-10-23-plan3-engine-mosaic.md`, "Port protocol") applies to every ported function.
- **Real-time safety** in `process_block` and in the plugin's `process`/`reset`: no allocation, locking, I/O or reachable panics.
- **Test MIDI:** tests never resend an unchanged CC 48 = 127 while Hold is held, because that re-arms the capture in the firmware. `ControlState` changes are edge-triggered.
- **Plugin identity:** name `Microcosm`, vendor `Panic Signals`, VST3 class id `*b"HologramMcosmV01"`. Parameter IDs are permanent.
- **Branch:** `plan4-hold-reverse`, from `main` at `6770cbb`. Commit messages end with the session's `Co-Authored-By` line.

## Review Focus

1. **Hold held for a long time.** With Hold on for 60 s, recording fades and stops at 0x60000 samples (8.2 s). The frozen grains keep playing the captured audio, and output stays finite and bounded. → Task 3, `hold_for_a_minute_stays_frozen_and_bounded`.
2. **Preset change while held.** Switching MOSAIC A→B→C→D with Hold on keeps Hold engaged, because the load skips the release while Hold is on, and stays bit-exact. → Task 3, part of `hold_matches_firmware_across_mosaic`.
3. **Hold automated rapidly.** A host toggling Hold every 10 ms for 10 s: no panic, finite bounded output, and the engine's Hold state equals the last value sent. → Task 3, `hold_toggle_storm_stays_bounded` (mc-dsp).
4. **Reverse flipped while grains play.** Grains already playing keep their direction and new grains take the new one, with no extra clicks beyond the firmware's. Bit-exact. → Task 4, part of `reverse_matches_firmware_across_mosaic`.
5. **Session recall with Hold or Reverse on.** Loading a session saved with Hold on engages Hold after the boot, capturing fresh input, the way pressing Hold on a powered pedal does. It never panics or plays stale audio from another instance. → Task 6, `restored_hold_engages_after_boot`.

---

### Task 1: Key the fixture cache on the emulator

`target/mc-diff/fixtures/<name>-<elf sha>/` ignores the emulator, so a fix to `bfin-emu` can silently reuse old captures. Plan 3's final review asked for this first.

**Files:** Create `crates/mc-diff/build.rs`. Modify `crates/mc-diff/src/lib.rs` (`fixture_dir`) and `crates/mc-diff/Cargo.toml`.

**Interfaces — Produces:**
- `pub const EMU_HASH: &str`: a 16-hex-digit hash, exported by `mc_diff`.
- The cache directory becomes `<name>-<elf sha prefix>-<EMU_HASH>/`.

- [ ] **Step 1: Write the failing test** `fixture_dir_changes_with_the_emulator` in `crates/mc-diff/src/lib.rs` (unit test):
  - `fixture_dir("x")` ends with `format!("-{}", EMU_HASH)`;
  - `EMU_HASH.len() == 16`;
  - it is hex.
- [ ] **Step 2: Run** `cargo test -p mc-diff --lib fixture_dir`. Expected: FAIL (`EMU_HASH` not defined).
- [ ] **Step 3: Implement** `build.rs`:
  - Hash, in sorted path order, the contents of every file under `crates/bfin-emu/src/` and `crates/bfin-emu/sleigh/`, plus `crates/bfin-emu/Cargo.toml` and `crates/mc-diff/src/lib.rs`. These are the code that produces fixtures.
  - Use the SHA-256 the crate already uses for the ELF; if it isn't available to build scripts, add `sha2` as a build-dependency.
  - Emit `cargo:rerun-if-changed` for each of those directories and files, and `cargo:rustc-env=MC_DIFF_EMU_HASH=<first 16 hex>`.
  - `EMU_HASH = env!("MC_DIFF_EMU_HASH")`.
- [ ] **Step 4: Run** `cargo test -p mc-diff --release`. Expected: PASS. The first run rebuilds every fixture.
  - Then append a comment to a bfin-emu source file and confirm that `fixture_dir` changes.
  - Revert the comment.
- [ ] **Step 5: Commit** `fix(mc-diff): fixture cache keyed on the emulator sources`.

### Task 2: Firmware power-on values replace the plugin's defaults

The survey's power-on table (§5) finds three differences, all from the application constructor FUN_080DB666:

| Setting | Plugin default | Firmware power-on |
|---|---|---|
| `mod_rate` | 0.5 | 0.0 |
| `fx_volume` | 0.75 | 1.0 |
| `reverb_mode` | Bright Room | Large Hall (request 2) |

Plan 3 ruling R25 made the parity tests pass the firmware's values instead. This task removes that workaround.

**Files:** Modify:
- `crates/mc-dsp/src/controls.rs` (`ControlState::default`);
- `crates/mc-diff/src/decode.rs` (`decode_engine`);
- `crates/mc-diff/tests/engine_blocks.rs`, removing the firmware-value overrides;
- `re/findings/engine.md` §6;
- any plugin test that pins the old defaults.

Plugin params already derive their defaults from `ControlState::default()` (`params.rs:157`).

**Interfaces — Produces:**
- `ControlState::default()` equals the firmware's power-on for every field the firmware has a constant for.
- Fields whose firmware value comes from saved settings or the pots (`hold_style`, the looper toggles, the knobs) keep the current defaults. Each such field's doc comment names the source.

- [ ] **Step 1: Write the failing test** `defaults_match_firmware_power_on` in `crates/mc-diff/tests/engine_blocks.rs`. Boot the firmware with `boot::boot`, and decode `KnobTargets` and the Shift-layer state.
  - Assert `ControlState::default()` maps through `KnobLayer` to the same targets: `mod_rate` 0.0, `fx_volume` 1.0, and reverb mode request 2.
  - Assert `MicrocosmEngine::new()` with `ControlState::default()` makes no control change in its first block (no glide started, no reverb mode sequence).
- [ ] **Step 2: Run** `cargo test -p mc-diff --release --test engine_blocks defaults`. Expected: FAIL.
- [ ] **Step 3: Implement.** Change the three defaults, drop R25's overrides in the parity tests, and update the hand-off in `engine.md` §6.
  - The plugin's "fresh instance is audible and open" goal (Plan 2) still holds: Mix 0.5, Activity 0.5 and Space 0.3 are unchanged.
- [ ] **Step 4: Run** `cargo test --workspace --release`. Expected: PASS, with every parity test still bit-exact and no overrides left.
- [ ] **Step 5: Commit** `feat(mc-dsp): defaults are the firmware's power-on values`.

### Task 3: Hold, bit-exact through `MicrocosmEngine`

**Files:**
- Create `crates/mc-diff/tests/hold_reverse.rs` (Task 4 extends it) and `crates/mc-dsp/src/control/hold.rs`.
- Modify `crates/mc-dsp/src/microcosm.rs` (`apply_controls`, `engage`, `select_preset` path), `crates/mc-dsp/src/engine.rs` (`EngineStatus`) and `re/findings/hold-reverse-survey.md`, which becomes the clean-room note.

**Background (survey §1):**
- **The setter.** FUN_080D7BE0(app, on) sets app+0x58 and calls `GrainEngine::set_hold(on)`. It only engages while engaged (app+0x66C).
- **What releases Hold:**
  - the engage FUN_080DBEEC;
  - the bypass FUN_080DC198 (wired in Task 6);
  - CC 45 copy FUN_080D999A (wired in Task 6);
  - the looper-settings apply (Plan 6).
- **Preset loads.** The factory-preset load runs its release only while Hold is off, so Hold survives preset changes.
- **Trigger and how Hold behaves.**
  - CC 48 turns Hold on at a value of 64 or more.
  - While held, recording stays at full level for 12 000 samples, then fades (about 2.1 s) and stops at 0x60000 samples.
  - Onsets and triggers are refused after the settle.
  - Release snaps the record level back to full.
- **Open questions to settle in this task:** survey §7 Q1 (are voice +0x1E0 / +0x1E4 ever read?) and Q2 (is engine `hold == 2` reachable?). Record the answers in the note. Remove dead state only if it is proven unread.

**Interfaces:**
- **Consumes:** `GrainEngine::set_hold(on: bool, clock)` (Plan 3 Task 14), `MicrocosmEngine::apply_controls(&ControlState)`.
- **Produces:**
  - `pub struct HoldControl { pub on: bool }` in `control/hold.rs`, holding app+0x58, with `pub fn set(&mut self, on: bool, engaged: bool, engine: &mut GrainEngine, clock: u32) -> bool`. It ports FUN_080D7BE0 and returns the resulting state.
  - `pub fn release(&mut self, engine: &mut GrainEngine, clock: u32)`.
  - `EngineStatus` gains `pub hold: bool` (the firmware's app+0x58).
  - `apply_controls` calls `HoldControl::set` on a change of `ControlState::hold` only (edge-triggered), so an unchanged value never re-arms.

- [ ] **Step 1: Write the failing tests:**
  - **`hold_matches_firmware_across_mosaic`** (mc-diff). Start from the `mosaic-a` snapshot at 8X with Activity at full. Script CC 48 = 127 / 0 into the firmware and mirror it in `ControlState::hold`. The script covers:
    - engaging Hold with voices playing;
    - holding for 10 s, past the 0x60000 stop;
    - releasing, then re-engaging;
    - Program Change A→B→C→D while held;
    - a release with no voices active, so the forced launch fires;
    - noise bursts while held, so triggers are refused.

    Assert bit-exact output words, the grain engine RNG and `grain_engine_field_bits` every block, plus app+0x58 against `status().hold`. Assert that each listed branch point from survey §3 was reached at least once, using counters read from firmware state.
  - **`hold_setter_matches_firmware`** (mc-diff). Use direct `Machine::call` of FUN_080D7BE0 for each of `on ∈ {0,1}`, `engaged ∈ {0,1}` and prior state `∈ {0,1}`, at clocks near the 86 400 000 wrap, and compare app+0x58 and the engine Hold fields.
  - **`hold_for_a_minute_stays_frozen_and_bounded`** (mc-dsp, `engine_behaviour.rs`, Review Focus 1). Feed noise, engage Hold, then run 60 s of silence in. Assert:
    - `|x| ≤ 1.0` and the output is finite;
    - the output RMS over 50–60 s is above −60 dBFS, because the frozen grains still play;
    - the engine's record level is 0 after 8.2 s.
  - **`hold_toggle_storm_stays_bounded`** (mc-dsp, Review Focus 3). Toggle `ControlState::hold` every 10 ms for 10 s. Assert finite, bounded output, and that `status().hold` equals the last value sent.
- [ ] **Step 2: Run** `cargo test -p mc-diff --release --test hold_reverse hold` and `cargo test -p mc-dsp --release --test engine_behaviour hold`. Expected: FAIL.
- [ ] **Step 3: Implement**, following the port protocol:
  - port FUN_080D7BE0 into `HoldControl`;
  - add the release to `engage`;
  - make the preset-load path skip its release while held (check the existing `ProgramLayer` load against survey §1);
  - add `status().hold`.
  - Update `docs`: `microcosm.rs`'s module comment no longer lists Hold as unported.
- [ ] **Step 4: Run** the Step 2 commands, then `cargo test -p mc-diff --release --test engine_blocks --test mosaic`. Expected: PASS, with the earlier proofs unchanged.
- [ ] **Step 5: Commit** `feat(mc-dsp): Hold, bit-exact against the firmware`.

### Task 4: Reverse, bit-exact through `MicrocosmEngine`

**Files:** Create `crates/mc-dsp/src/control/reverse.rs`. Modify `crates/mc-diff/tests/hold_reverse.rs`, `crates/mc-dsp/src/microcosm.rs`, `crates/mc-dsp/src/engine.rs` and `re/findings/hold-reverse-survey.md`.

**Background (survey §2):**
- FUN_080DB372 stores app+0x47D0 and sets every voice's +0x370 through FUN_080BB390. Triggers are CC 47 (≥ 64 = on) and a short selector press.
- Already ported:
  - every preset apply resets the direction;
  - MOSAIC re-applies app+0x47D0 every tick (`PresetControl::reverse`);
  - the direction latches into voice +0x374 when a grain starts, so a playing grain keeps its direction, with no crossfade.
- Nothing writes `PresetControl::reverse` today.

**Interfaces — Produces:**
- `pub struct ReverseControl { pub on: bool }`, with `pub fn set(&mut self, on: bool, engine: &mut GrainEngine, presets: &mut ProgramLayer)`. It ports FUN_080DB372.
- `EngineStatus` gains `pub reverse: bool`.
- `apply_controls` calls it on a change of `ControlState::reverse` only.

- [ ] **Step 1: Write the failing tests:**
  - **`reverse_matches_firmware_across_mosaic`** (mc-diff, Review Focus 4). Script CC 47 = 127 / 0 into the firmware, mirrored in `ControlState::reverse`. Cover:
    - flips while grains play;
    - flips during a preset load;
    - Program Change A→B→C→D with Reverse on;
    - Reverse combined with Hold (both orders).

    Assert bit-exact output words, the RNG and the engine fields every block, and that `status().reverse` equals app+0x47D0. Assert that at least one grain started in each direction under each preset.
  - **`reverse_setter_matches_firmware`.** Use direct `Machine::call` of FUN_080DB372 for `on ∈ {0,1}`, with voices in mixed states, and compare app+0x47D0 and voice +0x370 for all 12 voices.
- [ ] **Step 2: Run** `cargo test -p mc-diff --release --test hold_reverse reverse`. Expected: FAIL.
- [ ] **Step 3: Implement**, following the port protocol.
- [ ] **Step 4: Run** `cargo test -p mc-diff --release --test hold_reverse --test engine_blocks --test mosaic`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mc-dsp): Reverse, bit-exact against the firmware`.

### Task 5: Plan 3 leftovers

These are the small items Plan 3's reviews parked, plus the survey's corrections. Each is independent; one commit per item is fine.

**Files:** as named per item.

- [ ] **Notes.**
  - `re/findings/engine.md` §1: state that a Program Change and a CC 10 (Time) in the same block shift the preset load by at most one 1 ms tick, and name the plugin paths that hit it (USER recall, state load, simultaneous automation).
  - `re/findings/voice_engine.md`: `audio+0x91` is the mute, not a Hold freeze.
  - `preset-mosaic.md` and the port: rename `hold_off_on_load` (app+0xBB5) to `normal_mode_ready`, since it is the normal-mode-initialised flag, not a saved setting.
- [ ] **Test gap: knob and Program Change in the same block.** Add `knobs_and_program_change_in_one_block_match_firmware` to `engine_blocks.rs`. In the same gap, send knob CCs 6/7/8/9/11/12 together with a PC, both orders, and assert bit-exact. This covers the USER-recall path, `microcosm.rs:298-301`.
- [ ] **MOSAIC test strength** (`crates/mc-diff/tests/mosaic.rs`), Task 14 items M6, M7 and M8:
  - include the engine RNG in the per-block comparison;
  - add a 131-value direct-call sweep of Activity and Repeats through the window formula, so it reaches `0 < rep < 0.5` and `sites == 1`;
  - compare NaN-safe bit patterns instead of Debug strings.
- [ ] **De-duplication** (Task 14 M3, M4, M11; final-review m-3):
  - one source for the MOSAIC step counts;
  - one `recency` formula;
  - `call` delegates to `call_observed` in `bfin-emu/src/call.rs`;
  - one wrap helper, plus shared `elapsed`, `below_zero`, `acc40` and `variant_index` helpers in `mc-dsp`.

  Pure refactors: all parity tests stay bit-exact.
- [ ] **Plugin minors (Task 16):**
  - `active` is only set by `setActive(true)`, not by an inactive state-load `initialize` (`mc-plugin/src/lib.rs:166`);
  - `deactivate()` skips the spare reboot when the next `initialize` will rebuild anyway (`lib.rs:206`). If the rate isn't known at deactivate time, document why it stays.
- [ ] **Run** `cargo test --workspace --release` and `cargo clippy --workspace --all-targets`. Expected: PASS, clean.

### Task 6: The plugin's Hold and Reverse follow the pedal

**Files:** Modify:
- `crates/mc-plugin/src/lib.rs`;
- `crates/mc-plugin/src/editor/panel.rs`;
- `crates/mc-plugin/src/adapter.rs`, if the bypass edge lives there;
- `crates/mc-plugin/tests/engine.rs`;
- `crates/mc-plugin/tests/panel_logic.rs`;
- `docs/plugin.md`.

**Behaviour (Claude's calls, recorded as rulings):**
- **Source of truth.** The engine's `status().hold` and `status().reverse` are authoritative. When the engine drops Hold (on engage, or on bypass or copy below), the editor sets the `hold` param to match through its `ParamSetter` on the GUI thread. Then the LED and the param never disagree with the sound. The audio thread never writes params.
- **Bypass releases Hold**, as the firmware's FUN_080DC198 does: a rising edge of the plugin's bypass releases Hold in the engine. Reverse is untouched by bypass.
- **COPY releases Hold**, as the firmware's FUN_080D999A does: a `PresetOpKind::Copy` releases Hold.
- **Momentary style.** Already produced by `gestures.rs`; it now acts on the sound.
- **Session recall (Review Focus 5).** A restored `hold = true` reaches the engine as an edge after the boot pre-roll, so Hold captures fresh input. No engine state is ever restored.
- **Gesture timings.** They stay as Plan 2 set them (`HOLD_MS` = 800). This is UI-only and not bit-exact (survey §7 Q6).

- [ ] **Step 1: Write the failing tests:**
  - **`hold_param_freezes_the_sound`** (`tests/engine.rs`). Play noise through the full plugin, set `hold`, then feed silence. Assert the output after 2 s is above −60 dBFS and `status().hold` is true. With `hold` off, the same run decays below −80 dBFS by 30 s, as Plan 3's decay test showed.
  - **`bypass_releases_hold`.** With Hold on, toggle bypass on and then off. Assert `status().hold` is false, and that the editor's sync helper (`fn sync_from_status(status: &EngineStatus, params) -> Option<(ToggleTarget, bool)>` in `panel.rs`) returns `(Hold, false)`.
  - **`copy_releases_hold`.** The same as `bypass_releases_hold`, through a Copy preset op.
  - **`restored_hold_engages_after_boot`** (Review Focus 5). Restore a state with `hold = true`, run 1 s of noise, and assert `status().hold` is true and the output is finite.
  - **`reverse_param_reaches_engine`.** Set `reverse`, run 1 s, and assert `status().reverse` is true.
- [ ] **Step 2: Run** `cargo test -p mc-plugin`. Expected: FAIL.
- [ ] **Step 3: Implement.** Then update `docs/plugin.md`:
  - remove "Hold and Reverse (Plan 4)" from the not-ported line;
  - add the listening checklist steps: Hold freezes MOSAIC; Reverse flips new grains; bypass and COPY release Hold.
- [ ] **Step 4: Run** `cargo test --workspace --release` and clippy. Then:
  - run `cargo tree -p mc-plugin | grep -E "bfin-emu|mc-ref|mc-diff"`. Expected: no output.
  - bundle;
  - run pluginval at strictness 5 with GUI tests. Expected: `SUCCESS`. Keep the log in the SDD workspace.
  - reinstall only `~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3`.
- [ ] **Step 5: Commit** `feat(mc-plugin): Hold and Reverse act on the sound and follow the pedal`.

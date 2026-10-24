# Hold and Reverse (Plan 4)

This note started as the survey for Plan 4's implementation plan. It traces Hold (the "hold
sampler") and Reverse (the effect's playback direction) from each trigger to the audible effect.
It says what the Rust port models, how the emulator drives both, and which plugin defaults
differ from the firmware's power-on values. Since Task 3 it is also the clean-room spec of the
Hold port: the app-level setter (§1.1), the Hold LED's draws from the shared random generator
(§8), the answers to the open questions (§7) and the proof (§9). Since Task 4 it is the spec of
the Reverse port too: the setter (§2.1), the Reverse LED, which takes the Hold LED's draws while
it is the newer animation (§2.5), and the proof (§2.6).

Every claim is tagged **[O]** (observed: seen in the decomp, asm, xrefs, a fixture snapshot or
the Rust code) or **[I]** (inferred). The note describes behaviour, offsets and addresses only.

Names used below:
- app = the application object 0x0800CDBC;
- obj = the audio object 0x08004780;
- engine = the grain engine 0x08006450;
- voice k = engine+0x1F0 + 0x748·k;
- UI = the LED/UI object 0x0800418C;
- clock = the sample clock 0x11B00968.

Absolute aliases that appear in the decomp: app+0x58 is not used absolutely; 0x0800CE18 =
app+0x5C; 0x0801158C = app+0x47D0; 0x0800D971 = app+0xBB5; 0x0800D428 = app+0x66C;
0x0800D044 = app+0x288; 0x080114C4 = app+0x4708; 0x0800D0F1 = app+0x335.

## 0. Summary

- **Task 3 ported Hold end to end** (`mc-dsp/src/control/hold.rs`, `MicrocosmEngine`): the
  setter FUN_080D7BE0, the engage's release, the CC 48 path from `ControlState::hold` and the
  Hold LED's random draws (§8, which the survey missed). It is bit-exact through
  `MicrocosmEngine` (§9). The rest of this summary is the survey's starting point.
- **The engine's Hold is already ported and differential-tested** [O]. This covers the setter
  FUN_080BB59A, the per-voice request FUN_080B8358, the frozen-record branch and onset ageing
  in FUN_080BA72C, the record_onset gate in FUN_080BA4A8, the voices' hold latches in the
  trigger and the render, and every MOSAIC Hold branch. What is missing is the **application
  layer**:
  - the app-level setter **FUN_080D7BE0**;
  - its triggers (CC 48, the engage, the bypass, the footswitch);
  - the plumbing from `ControlState::hold` to it.

  `ControlState::hold` is never read by `MicrocosmEngine` [O].
- **Task 4 ported Reverse end to end** (`mc-dsp/src/control/reverse.rs`, `MicrocosmEngine`):
  the setter FUN_080DB372, the CC 47 path from `ControlState::reverse`, and the Reverse LED's
  lifetime, which decides when the Hold LED draws (§2.5). It is bit-exact through
  `MicrocosmEngine` (§2.6). The next bullet is the survey's starting point.
- **Reverse is the same**. The engine-side `set_direction_all` (FUN_080BB390 → FUN_080B8392,
  voice +0x370) and the trigger's direction latch (+0x370 → +0x374, `dir_step`, start offset)
  are ported and tested [O]. Not ported:
  - the app-level setter **FUN_080DB372**, which stores app+0x47D0 and applies the direction at
    once;
  - its triggers (CC 47, the selector's short press).

  `ControlState::reverse` and `PresetControl::reverse` are never written by the engine. MOSAIC's
  per-tick `set_direction_all(reverse)` therefore always passes 0 [O].
- **Drive it with MIDI**. CC 48 is Hold and CC 47 is Reverse in the firmware's own CC table, and
  a value ≥ 64 means on [O]. `bfin_emu::midi::cc` is the existing injection helper [O].
- **`audio+0x91` is not a Hold freeze.** It is the mute state, whose request is obj+0x90
  (FUN_11A02450). No caller on the Hold path sets it [O]. `voice_engine.md` item 4 is wrong
  there; engine.md §2 already treats it as the muted branch.
- **app+0xBB5 is not a saved setting** (correction to preset-mosaic.md §2 step 13 and §8). It is
  the "normal mode initialised" flag: 0 in the constructor (0x080DBCF4), set to 1 at the end of
  the first normal-mode entry FUN_080DE74E (0x080DEA50) [O]. It is 1 for the rest of the run.

## 1. Hold, end to end

### 1.1 The app-level setter FUN_080D7BE0(app, on)

[O] (asm 0x080D7BE0–0x080D7C2E):
- `on == 0`: B[app+0x58] = 0; FUN_080BB59A(engine, 0); UI FUN_080C7830(UI, 0) (LED, sets UI
  byte +0x65).
- `on != 0`: only if B[app+0x66C] (onsets enabled, i.e. engaged) != 0: B[app+0x58] = 1;
  FUN_080BB59A(engine, 1); FUN_080C7830(UI, 1) (LED blink via FUN_080C170E). **While bypassed,
  Hold cannot engage** and the request is dropped. The engine setter gets exactly 1 (asm
  0x080D7C04: `R1 = 1`), whatever non-zero `on` was.
- Nothing else. It writes no gains, no fades and no clock. **But the LED call is not UI only**:
  the blink it starts draws from the shared random generator (§8).

Port (`HoldControl::set(on, engaged, engine, clock) -> bool`, `control/hold.rs`):
```
if !on:          on_flag = false; engine.set_hold(false, clock); led.stop()
else if engaged: on_flag = true;  engine.set_hold(true, clock);  led.start(clock)
return on_flag
```
`engaged` is `ProgramLayer::control.onsets_enabled` (app+0x66C). `HoldControl::release` is
`set(false, …)`, the call the engage, the bypass and the "copy preset" control make.
`HoldControl` replaces the old `ControlClock::hold: bool` (the same app+0x58), so the clock wrap,
the preset load and MOSAIC read the flag the setter writes.

Wiring (`MicrocosmEngine`):
- `apply_controls`: knobs, then Hold, then Reverse (§2.1), then a preset change. Hold runs
  only when `ControlState::hold` differs from the last applied value (edge-triggered), at the clock
  between blocks (`ControlClock::clock.sample_clock`, the firmware's clock when the MIDI
  handler runs). An unchanged value never re-arms the capture.
- `engage` (FUN_080DBEEC): onsets enabled, then `if on: release`, then the onset clear, in the
  firmware's order (asm 0x080DBEF6–0x080DBF08).
- `status().hold` is app+0x58. A request dropped by the gate leaves `ControlState::hold` on and
  `status().hold` off, and since only an edge runs the setter, Hold stays off until the host
  turns it off and on again. `MicrocosmEngine` engages at the boot's block 94; the plugin runs
  the boot during `initialize`, so a host block always finds it engaged. A request can then be
  dropped only while bypassed (Task 6) or by a `ControlState` given during the boot blocks, e.g.
  a restored session (§7 Q4; Task 6 makes the plugin follow `status()`).
- Preset loads: the factory branch's release runs only while Hold is off
  (`ProgramLayer::select`, `normal_mode_ready && !hold`; checked against FUN_080DCE78
  0x080DD5BE–0x080DD5D2: `if app+0xBB5 == 1 && app+0x58 == 0: FUN_080D7BE0(app, 0)`). Task 3
  routes it through `HoldControl::release` (`LayerClock::hold` is now `&mut HoldControl`), so
  the load also stops the LED (a pending stop the next UI update consumes), as the firmware's
  setter does.
- Test harnesses that drive the layers directly mirror the same calls: `mosaic.rs` sets the UI
  variant after its preset request (`HoldLed::show_preset`), `tick.rs` releases Hold on its
  bypass event (FUN_080DC198 always calls FUN_080D7BE0(app, 0)).

### 1.2 Triggers (every caller of FUN_080D7BE0, from xrefs)

| Caller | When | Argument | Port status |
|---|---|---|---|
| FUN_080DE076 (MIDI), CC **48**, case 0x080DE526 | any CC 48 | `on = (data2 >> 6) != 0` → 0–63 off, 64–127 on (asm 0x080DE09E: R5 = data2 >> 6) [O] | **ported** (Task 3): `ControlState::hold` → `HoldControl::set` in `apply_controls`, edge-triggered |
| FUN_080DEA88 (normal-mode footswitch slot +8), switch 2, event 0 (press), footswitch mode app+0x678 == 4 | hold style app+0x5C == 0 (toggle): `on = !app+0x58` (0x080DEC2A–0x080DEC36); style 1 (momentary): `on = 1` (R1 still 1 from the style compare, 0x080DEC1E–0x080DEC24) [O] | toggle / on | plugin gesture only (`mc-plugin/src/gestures.rs` maps it to `ControlState::hold`) [O] |
| FUN_080DEA88, switch 2, event 3 (release), mode 4, style 1 | momentary release | 0 | plugin gesture only |
| FUN_080DBEEC (engage; CC 102 ≥ 64, footswitch 1) | if app+0x58 == 1 | 0 (R0 still app, 0x080DBF06) [O] | **ported** (Task 3): `MicrocosmEngine::engage` calls `HoldControl::release` when Hold is on. Not reachable from the plugin (the engage runs only at the boot, when Hold cannot be on). **Proven** (Task 6, `engage_while_held_matches_firmware`): the CC handler runs the engage on every CC 102 ≥ 64, engaged or not (FUN_080DE076 case 0x080DE53A), so CC 102 = 127 while held reaches the release. CC 102 off→on cannot reach it: the bypass releases first |
| FUN_080DC198 (bypass; CC 102 < 64, footswitch 1) | always | 0 [O] | the release only (Task 6): the plugin's bypass rising edge sends `Actions::HOLD_RELEASE`, and so does a `hold` rising edge while bypassed. That models the 0x66C gate's drop: the request engages and is released in the same gap, which differs from the firmware only in the engine's re-armed capture. The rest of FUN_080DC198 is not ported (app+0x66C = 0, the gains' bypass FUN_11A01BA2, the reverb state, the grain fade FUN_080B79B0 and FUN_080B7B66): the plugin bypasses in its host adapter. So there is no parity case for it: CC 102 = 0 drives it in the emulator, but the Rust side has nothing to compare against |
| FUN_080DCE78 (preset load), factory branch, step 13 | if app+0xBB5 == 1 and app+0x58 == 0 | 0 [O] | **ported** (`ProgramLayer::select`, `normal_mode_ready && !hold.on → HoldControl::release`, the full FUN_080D7BE0(app, 0) with the LED stop) |
| FUN_080DCE78, user-slot branch (idx ≥ 44) | same condition: only while Hold is **off** (`if app+0xBB5 == 1 && app+0x58 == 0`, guarding the calls at 0x080DD100) | FUN_080BB59A(engine, 0) called **12 times** directly; app+0x58 and the LED are not touched [O] | not ported as such. A USER recall never releases an engaged Hold (Ruling P6, revised in Task 6; `user_slot_load_keeps_hold` in mc-plugin). With Hold off, the engine's load of the slot's effect releases (the factory branch) when that effect differs from the running one; when it is already running nothing loads and the setter does not run. That re-arm gap is inaudible with Hold off, and unproven (no SD-card presets in the emulator) |
| FUN_080D999A (CC 45 "copy preset"; selector long press, event 1, when app+0x4708 == 0) | always | 0 [O] | the release (Task 6): the plugin's COPY sends `Actions::HOLD_RELEASE`. **Proven** on MOSAIC A (`copy_while_held_matches_firmware`): CC 45 while held against the action, bit-exact for 3000 blocks after it, then Hold off and on again. The copy's save state (app+0x4708, FUN_080C73C2) changes neither the sound nor the random generator in that run |
| FUN_080D7D40 (looper-settings apply; from the config/user-preset loads) | if the looper is enabled (config byte 0 == 1) | 0. Otherwise it sets the footswitch mode app+0x678 = 4 (Hold) [O] | Plan 6 |

So **a preset load releases nothing while Hold is on**. Hold persists across a factory preset
change. With Hold off, the load re-runs the engine setter with 0 [O]. That re-arms
hold_settle_until and hold_until and sets record_level to 0. Recording returns to full level on
the next sample (§1.4).

The footswitch path, in more detail [O]:
- FUN_080D66C0 runs in mode-tick case 2, i.e. every 1 ms tick (control-tick.md §2.6).
- It polls the level bytes 0x119033FC (switch 0), 0x11903420 (switch 1, bypass/engage on
  release) and 0x11903444 (switch 2, the right switch: Hold or the looper). Level 0 means
  pressed and 1 means released [I from the branches]. All three are 1 in the fixture snapshot
  [O].
- It dispatches FUN_080D5C90(app, switch, event) to the mode's slot +8 (FUN_080DEA88).
- Events: 0 = press; 1 = held longer than 0xB6D0 = 46 800 samples (975 ms); 3 = release. A
  flag bit in app+0x27C is set after 36 000 samples.
- The levels are written only by the IO-handler debouncers FUN_11A0B458, FUN_11A0B5F8 and
  FUN_11A0B954. These never run in the emulator [O; boot.rs: the IO Handler task never runs].

### 1.3 The engine setter FUN_080BB59A(engine, on) (already in Rust: `GrainEngine::set_hold`)

[O] (asm 0x080BB59A–0x080BB660; preset-mosaic.md §6; `voice/setters.rs:639`). The setter:
1. sets B[engine+0x1D8] (`hold`) = on;
2. if on, sets engine+0x1E4 (`hold_time`) = clock;
3. sets engine+0x1E8 (`hold_settle_until`) = wrap(clock + 12 000);
4. sets engine+0x1DC (`hold_until`) = wrap(clock + 0x60000);
5. sets engine+0x1E0 (`record_level`) = on ? 0x7FFFFFFF : 0;
6. sets B[voice+0x1DD] (`hold_req`) = on in all 12 voices (FUN_080B8358).

Tested: `mosaic.rs`'s `hold_setter_matches_firmware` (200 calls near the clock wrap). The
app-level setter FUN_080D7BE0 is `hold_reverse.rs`'s `app_hold_setter_matches_firmware`.

No other writer of engine+0x1D8 was found [O]. FUN_080B7F70 writes voice+0x1D8 (the interval
mode), not the engine. The engine process also handles `hold == 2` (no write, no advance). No
code sets 2: §7 Q2.

### 1.4 What changes while Hold is on (all ported; grain-engine.md §3, voice-trigger.md, voice-render.md)

- **Recording**, FUN_080BA72C step 10 [O]. With `hold == 1`:
  - while `clock < hold_until` (unsigned), each sample becomes `rec = x·g·g + rec·(1 − g)`, with
    `g = record_level`;
  - `g` stays at full for the first 12 000 samples (the buffer is still overwritten with live
    input);
  - after that, `g` decays per sample by `smooth(g, 0, 1e-5)`: `g ← g·(1 − c)`, with c =
    f_to_fr32(1e-5);
  - after hold_until (0x60000 = 393 216 samples ≈ 8.19 s) nothing is written;
  - `write_pos` keeps advancing in every case.

  [I] So the capture is a cross-fade that starts 0.25 s after engage and has a ≈ 2.1 s time
  constant. It ends hard at 8.2 s, when g is about e^−3.8 ≈ 0.02. Near the clock wrap, hold_until
  can wrap below clock, so the mix stops at once (unsigned compare) [I].
- **Release** [O]: record_level is 0, and the `hold == 0` branch's `smooth` toward 1.0 snaps at
  once (the rising rule `v − c < target → v = target`). So recording returns at full level on the
  first sample after release, with no fade-in.
- **Onsets** [O]:
  - FUN_080BA4A8 (`record_onset`) refuses new onsets while `hold != 0` and `clock ≥
    hold_settle_until`. FUN_080D6C96's trigger and FUN_080D6308's timed onset both depend on
    it, so **no new triggers fire once the hold has settled**.
  - The onset ageing advances every slot's time by 16 per block and engine `hold_clock`
    (0x8C0001D4) by 16 per block, so ages and MOSAIC's hold_clock-relative windows stay frozen.
  - Window-change and clear-onsets purges are skipped while held.
- **Voices** [O]:
  - The render's entry latch and the trigger's step 13 copy `hold_req` into `hold` (+0x1DC).
    They latch `hold_pos` (+0x1E0) = write_pos, `hold_count` (+0x1E4) = 0, `hold_len` (+0x24) and
    `hold_start` (+0x1E8) = start. This happens when the request changes and, during the
    12 000-sample settle, on every pass.
  - Trigger step 19: with `hold == 1` after the settle, a grain that did not hit a valid onset
    (or does not follow onsets) restarts at `hold_start`.
  - Trigger step 5: the random, ranged and synced length draws are skipped while held, so the
    grain length stays fixed.
  - [I] Together this is "voices loop over the frozen buffer": fixed starts or frozen onset
    positions, a fixed length, and a buffer no longer overwritten.
  - `hold_pos` and `hold_count` are written but not read, by the port or by the firmware (§7 Q1,
    settled by Task 3).
- **Fades** [O]: Hold itself moves no gain ramp (FUN_080D7BE0 and FUN_080BB59A touch none). The
  only level change is the record cross-fade above.
- **Control layer** [O]:
  - The clock wrap (FUN_080DED5C preamble) skips clearing the trigger times and onsets and
    zeroing the five launchers while app+0x58 is set. This is ported (`ControlClock::hold`,
    `tick.rs:714`).
  - The load FUN_080DD626 skips `request_clear_onsets` while held. This is ported
    (`layer.rs:179`).

### 1.5 The `audio+0x91` branch: not Hold

[O] obj+0x91 is the muted state and obj+0x90 the mute request. Only FUN_11A02450,
FUN_11A02C94, FUN_11A03D6A and FUN_11A043B4 write them. The mute's callers (FUN_080D88F2,
FUN_080DA4E8/520/816/8B4, FUN_080DB02C, FUN_080DD6B2/7AA, FUN_080DED5C, FUN_080E15FC) do not
include FUN_080D7BE0, FUN_080BB59A or FUN_080DEA88. In FUN_11A02F48 the muted branch
(0x11A03112–0x11A031E6) zeroes the output and returns (engine.md §2, `Gains::mute_step`). Plan 4
has nothing to do here.

### 1.6 Rust status (Hold)

| Piece | Status | Where |
|---|---|---|
| FUN_080BB59A, FUN_080B8358 | ported, tested | `voice/setters.rs:639` |
| frozen record, onset ageing, record_onset gate, voice latches | ported, tested (engine `hold` 0/1/2 perturbed) | `voice/engine.rs:398, 505–553, 605–628`; `voice/voice.rs:736–745, 834–840, 920–925, 963–969` |
| MOSAIC Hold branches (`ctx.hold` = app+0x58) | ported, tested with app+0x58 poked only | `presets/mosaic.rs:239, 280, 295, 409, 416, 440, 450` |
| wrap and load gating | ported | `control/tick.rs:714`, `presets/layer.rs:179, 212` |
| FUN_080D7BE0 (app+0x58 + engine + 0x66C gate) | **ported** (Task 3) | `control/hold.rs` `HoldControl::set`; the flag is `ControlClock::hold.on` |
| `ControlState::hold` → setter (CC 48 semantics) | **ported**, edge-triggered | `microcosm.rs` `apply_controls` |
| engage releases Hold | **ported** | `microcosm.rs` `engage` |
| the Hold LED's random draws (FUN_080C7830 → the blink, §8) | **ported** | `control/hold.rs` `HoldLed`, `control/tick.rs` `ControlClock::block` |
| `status().hold` | **ported** (app+0x58) | `engine.rs` `EngineStatus::hold` |
| user-slot load's 12 × FUN_080BB59A(0) (Hold off only) | not needed for an engaged Hold; the Hold-off re-arm when the slot's effect is already running is a documented gap (§1.2) | `presets/layer.rs` `select` else-branch |
| bypass FUN_080DC198, copy FUN_080D999A releases | **ported** (Task 6): `Actions::HOLD_RELEASE` → `MicrocosmEngine::release_hold` (`HoldControl::release`), after the block's control changes; copy proven, bypass not provable (§1.2) | `engine.rs`, `microcosm.rs` `process_words_with`; `mc-plugin/src/lib.rs` |
| `hold_style` | UI only: firmware uses it only in FUN_080DEA88; the plugin's `Footswitches::right` already turns press/release into `hold` levels | `mc-plugin/src/gestures.rs:101–118` |

## 2. Reverse, end to end

### 2.1 The app-level setter FUN_080DB372(app, on, quiet)

Ghidra loses `app`; this description is from the asm 0x080DB372–0x080DB3C0 [O]:
1. B[0x0801158C] = B[app+0x47D0] = `on` (stored raw; 0x080DB37C);
2. if `on == 1`: FUN_080BB390(engine, 1), else FUN_080BB390(engine, 0) (0x080DB37A `CC = R1 ==
   1`; R0 = the engine 0x08006450);
3. unless `quiet` (R2): the LED, FUN_080C78D4 for on, FUN_080C787E for off (R0 = the UI
   0x0800418C). Both start the same animation (§2.5).

There is nothing else: no fade, no voice release, and no engage gate (unlike Hold, it applies
while bypassed). The CC 47 handler (0x080DE518–0x080DE520) passes `on = (data2 >> 6) != 0` and
`quiet = 0`, on every CC 47, so a repeated CC 47 re-runs the setter and restarts the LED.

Port (`ReverseControl::set(on, engine, presets, clock)`, `control/reverse.rs`):
```
presets.control.reverse = on                 // app+0x47D0
engine.set_direction_all(on as u32)          // every voice's +0x370
led.start(clock)                             // FUN_080C170E: start pending, +0x50 = clock
```
`PresetControl::reverse` is the one copy of app+0x47D0 (Task 5: `ReverseControl::on`, a second
copy, was removed). MOSAIC's per-tick callback and `status().reverse` both read it, and the
setter is its only writer. The
`quiet` path (user-preset loads) is not modelled. `ReverseControl` lives in
`ControlClock::reverse`, beside `ControlClock::hold`, because the UI update needs both LEDs.

Wiring (`MicrocosmEngine`):
- `apply_controls`: knobs, Hold, Reverse, then a preset change. Reverse runs only when
  `ControlState::reverse` differs from the last applied value (edge-triggered), at the clock
  between blocks, as Hold does. Unchanged, it never restarts the LED.
- `status().reverse` is app+0x47D0.

FUN_080BB390(engine, dir) loops over the 12 voices calling FUN_080B8392(voice, dir), which stores
voice+0x370 (requested direction) [O]. Rust: `GrainEngine::set_direction_all`
(`voice/setters.rs:535`).

### 2.2 Triggers (every caller of FUN_080DB372)

| Caller | When | Argument | Port status |
|---|---|---|---|
| FUN_080DE076, CC **47**, case 0x080DE518 | any CC 47 | `on = (data2 >> 6) != 0`, quiet 0 [O] | **ported** (Task 4): `ControlState::reverse` → `ReverseControl::set` in `apply_controls`, edge-triggered |
| FUN_080DFD46 (normal-mode slot +0x24, the selector button), event 3 (release) | if not a long press (bit 3 of app+0x288 clear), app+0x6A4 (0x0800D460) != 1, no change pending (app+0x335 == 0), app+0x4708 == 0 | toggles: B[app+0x47D0] = !B[app+0x47D0], then FUN_080DB372(app, new, 0) (0x080DFDEE–0x080DFDFC) [O] | plugin gesture only (`Selector::press`) |
| FUN_080DC56E (user-preset load) | always | the stored preset's byte +0x344, quiet 1 [O] | not modelled (user presets) |
| FUN_080DCE78, user-slot branch, restore path (0x11900F95 set) | always | B[app+0xEFC], quiet 1 [O] | not modelled |

The selector button is polled in FUN_080D66C0 from level byte 0x119034D4 [O]:
- press → event 0;
- held longer than 0x79E0 = 31 200 samples (650 ms) → event 1, and bit 3 of app+0x288 is set;
- release → event 3, after which bit 3 is cleared.

FUN_080D5B64 dispatches the events to slot +0x24. **There is no per-preset Reverse for factory
presets** [O]: only the user-preset loads restore it.

Per-preset resets [O]:
- `reset_defaults` FUN_080BF916 (called by every factory apply, MOSAIC included) calls
  FUN_080BB390(engine, 0). Rust: `setters.rs:242`.
- The MOSAIC per-tick callback FUN_8C0498B0 calls `set_direction_all(B[app+0x47D0] == 1)` every
  tick (0x8C049FBA; preset-mosaic.md §7), so the reset is undone within the same FUN_080D6C96
  call (the apply runs before the callback).
- Twenty-odd other preset callbacks also call FUN_080BB390 (xrefs: FUN_8C04247E, FUN_8C04521C,
  …, FUN_8C054AC4). They are Plan 5.

### 2.3 How the direction reaches playback (ported; voice-trigger.md step 17, voice-render.md)

[O] At each grain start the trigger latches `dir` (+0x374) = `dir_req` (+0x370) (`voice.rs:745`):
- `dir == 0`: `dir_step` (+0x0) = 1;
- `dir == 1`: `start_offset` (+0x8) = len − 1 and `dir_step` = −1;
- a reversed grain that follows an onset applies the "reverse rule" against the onset or fixed
  time (voice-trigger.md step 18).

The render steps the read position by `dir_step`.

[I] A grain already playing keeps its direction until its next trigger. There is no crossfade
specific to Reverse. The grain's own window and edge fades (+0x310 to +0x31C) apply unchanged.
Tested at voice level (`voice_trigger.rs`, `voice_render.rs`: forward and reverse).

### 2.4 Rust status (Reverse)

| Piece | Status |
|---|---|
| FUN_080BB390 / FUN_080B8392, direction latch, reverse rule, reversed render | ported, tested |
| MOSAIC per-tick `set_direction_all(ctx.control.reverse)` | ported; run with reverse = 1 through `MicrocosmEngine` since Task 4 (§2.6) |
| `PresetControl::reverse` (B[app+0x47D0]) | written by `ReverseControl::set` (Task 4) |
| FUN_080DB372, CC 47 / `ControlState::reverse` → setter | **ported** (Task 4): `control/reverse.rs` `ReverseControl::set`, `microcosm.rs` `apply_controls` |
| the Reverse LED's lifetime (FUN_080C78D4 / FUN_080C787E → the animation, §2.5) | **ported**: `ReverseLed`, run by `ControlClock::block` before the Hold LED |
| `status().reverse` | **ported** (app+0x47D0) |
| the `quiet` setter calls of the user-preset loads (FUN_080DC56E, FUN_080DCE78's restore path) | not modelled (user presets) |

### 2.5 The Reverse LED and the Hold LED's draws

[O] FUN_080C78D4 (on) and FUN_080C787E (off) differ only in the direction byte they set:
- the colours 0x840026C4 = 0xFF and 0x840026C8 = 0xFF00 (UI only);
- FUN_080CA54A(obj, 0 for on / 1 for off): obj+0xF4, the sweep's direction (UI only);
- FUN_080C170E(obj, 0x1C2, 4.2, 2, 0xF), obj = 0x84002660: a start pending (+0x34 = 1), +0x50 =
  clock, period 450 ms, count 2, priority +0x48 = 0xF. That is the Hold LED's group (0xF).

The object is entry 4 of the UI's animation list 0x11800D98 (FUN_080C1990 registers in
construction order; read from the fixture), class FUN_080C328C (vtable 0x11B01EB8), 10 steps
(FUN_080C178C(·, 10)). Its step handler FUN_080C32C2 only moves lights (FUN_080CA62E,
FUN_080CA7DA, its own counter +0x30): **it makes no random draw**. The Hold LED is entry 32.

Its lifetime is the generic one (FUN_080C1A2A, §8.2) with 10 steps of 2160 samples (45 ms) and a
count of 2:
- a start initialises at the next UI update: step 0, count +0x0C = 0, cycle start = +0x50,
  +0x38 = +0x50 (the priority clock), running;
- each update past step 10: count += 1; below 2 it restarts (step 0, cycle start = the update's
  clock); at 2 it sets a stop pending (FUN_080C1A18), which the next update's first loop takes.

So one Reverse flip runs the animation for a little over 2 × 11 steps (about 1 s).

**Why it matters** [O, FUN_080C7C3C 0x080C80C4–0x080C8296]: the first loop resets UI+0 = 0 and,
for each running object of the list in order with +0x40 < 0x10, enables (+0x15 = 1) the one
whose +0x38 is greater than UI+0 (unsigned, strict), stores its +0x38 in UI+0 and disables the
previous winner (except a previous winner at index 0, an off-by-one the firmware has; index 0 is
an animation of group 0x3FF0, never a candidate). The step FUN_080C1A2A calls the handler only
if +0x15 is set (or the group is ≥ 0x10). So:
- Reverse flipped while Hold is on (the Reverse LED is newer): the Hold LED keeps stepping but
  makes no draw until the Reverse LED stops. A variant change seen meanwhile draws at the first
  enabled step.
- Hold engaged while the Reverse LED runs (Hold's is newer): the Hold LED draws as usual.
- Equal start clocks: the Reverse LED (earlier in the list) wins. Firmware-proven by
  `hold_and_reverse_in_one_block_match_firmware` (Task 5): CC 48 and CC 47 between the same two
  blocks, in both orders, start both animations at the same clock, and the Hold LED makes no
  draw while the Reverse LED runs. With the tie given to Hold (`rival <= requested_at`), it
  fails at `CC 48, CC 47 on, block 214: the random generator differs: 1 draw in Rust, 0 in the
  firmware`.

Port: `ReverseLed::ui_update(clock)` takes a pending start, then a pending stop, and returns
the start clock while it runs (0 otherwise), before its own step. `HoldLed::ui_update(clock,
rival, engine)` runs the handler only if `rival < requested_at` (the Hold LED's +0x38 equals its
+0x50 whenever it runs: a new request is a pending start that the same update consumes before
the selection). `ControlClock::block` runs them in list order. The other group-0xF animations of
the fixture are 0x840032E8 (entry 17, started at clock 1008 by the boot, 4 cycles: it stops long
before any test engages Hold) and 0x840036E8 (entry 21, not running).

Decoder: `mc_diff::decode::decode_reverse_led` (the object; asserts 10 steps, period and count
0 or 450 / 2) and `decode_control_clock` (`ControlClock::reverse`).

### 2.6 Proof (Task 4)

`cargo test -p mc-diff --release --test hold_reverse`, from the `mosaic-a` snapshot. Every block
is bit-exact on what Task 3 checks (output words, the random generator, every grain-engine
field, the Hold LED, the UI counter, app+0x58), and also on the Reverse LED and on app+0x47D0
against `status().reverse` and `PresetControl::reverse`:
- `reverse_matches_firmware_across_mosaic` (Review Focus 4): 8X, Activity full.
  - Reverse flipped 6 times while voices play (asserted at each flip).
  - Reverse on through PC 21, 22, 23 and 20. During the loads of 22 and 20 (app+0x335 set) it
    flips off and on again. Under each preset it plays reversed, then forward, then reversed.
  - Hold, then Reverse on and off while held, then release. Then Reverse on, Hold 300 blocks
    later, Reverse off while held, release.

  Counted from the firmware's state and asserted:

  | Counter | Count | What it shows |
  |---|---|---|
  | `starts` | A 113 / 65, B 9 / 8, C 9 / 8, D 9 / 8 | grains started forward / reversed under each MOSAIC variant |
  | `kept` | 11 374 | blocks with a playing grain whose direction differs from the request |
  | `flips_playing` | 24 | flips with voices playing |
  | `flips_loading` | 4 | flips during a preset change |
  | `hold_led_preempted` | 7 596 | blocks with both LEDs running and only Reverse's enabled (no Hold draws) |
  | `reverse_led_superseded` | 3 348 | blocks with both running and Hold's enabled |

  With the pre-emption removed from the port (rival forced to 0) the run fails at `held,
  reversed, block 29: the random generator differs: 1 draw in Rust, 0 in the firmware`.
- `reverse_setter_matches_firmware`: FUN_080DB372(app, on, 0) by `Machine::call`. It covers
  `on` and the prior state in {0, 1}, two complementary patterns of requested (+0x370) and
  latched (+0x374) directions (0x5A5 and 0xA5A, Task 5: every voice is driven 0 → 1 and 1 → 0,
  asserted), and 8 clocks, each after 50 noise blocks (64 calls; all 64 have both playing and
  idle voices, asserted). It checks app+0x47D0, every voice's +0x370, the Reverse LED and
  every grain-engine field.
- `hold_and_reverse_in_one_block_match_firmware` (Task 5): Hold and Reverse on, then off,
  between the same two blocks, CC 48 first and then CC 47 first (the equal-clock tie above).
- `leds_power_on_match_a_cold_boot`: `boot::boot` against `MicrocosmEngine::new()` after the
  same boot blocks, then each block through CC 102, the power-up load of MOSAIC A and 3000
  blocks more. It checks both LEDs (including 0x119037F0 and UI+0x80) and app+0x47D0. All are
  the power-on values `HoldLed::new()` and `ReverseLed::new()` give.

## 3. MOSAIC code paths that branch on Hold or Reverse

All are in FUN_8C0498B0 and FUN_8C049134 (preset-mosaic.md §5, §7), ported in
`presets/mosaic.rs` [O]. Columns: is the path covered by `crates/mc-diff/tests/mosaic.rs` today?
Those runs poke only app+0x58 (`Run::set_hold`, blocks 1000–2000 of each variant's CC-127 run),
with the engine's own Hold off.

The last column is Task 3's coverage through `MicrocosmEngine` with the engine's Hold truly
engaged (CC 48), from `crates/mc-diff/tests/hold_reverse.rs`. Each count is read from the
firmware's state after each block (`Seen`) and asserted non-zero; the numbers are those of
`hold_matches_firmware_across_mosaic` (37 000 held blocks).

| Path | Branch | `mosaic.rs` (app+0x58 poked) | Task 3 (`Seen` field: count) |
|---|---|---|---|
| B–D apply: `site_time` base = clock if Hold else hold_clock | FUN_8C049134 (`mosaic.rs:239`) | **no**: every apply runs with Hold off | `applies_held`: 3 (B, C, D applied held) |
| step change: hold_clock refreshed only if `!hold` | `mosaic.rs:409` | yes [I] | `steps_held`: 183 |
| `forced = 1` if Hold and `active_voices == 0` | `mosaic.rs:416` | not asserted | `forced_held`: 4 (a grain started held in a block that began with no voice: the held preset changes release every voice) |
| sites 2 and 3: `(!r || hold)` | `mosaic.rs:440, 450` | yes [I] | `multi_site_held`: 186 blocks (launches from launcher 1, which only sites 2 and 3 use: its `last_time` changed in a held block) |
| `after(n)`: clock + 2·sp when held | `mosaic.rs:280` | yes [I] | `launches_held`: 277 |
| target pass: speed-mode gain scaling only if `!hold` | `mosaic.rs:295` | yes [I] | `callback_held`: 33 996 blocks with the callback running held |
| `set_direction_all(app+0x47D0 == 1)` | `mosaic.rs:502` | reverse = 1 **never** | Task 4, `reverse_matches_firmware_across_mosaic`: run with app+0x47D0 = 1 under A–D, and grains start in both directions under each (§2.6) |
| the trigger (FUN_080D6C96) refused by the frozen engine (`record_onset`) | `presets/control.rs`, `voice/engine.rs:398` | **no** | `settled_noise`: 8 700 noise blocks after the settle, the trigger time app+0x1F8 unchanged in every one (asserted); `unheld_triggers`: 6 (the same input does trigger when not held) |
| load with Hold on (no clear-onsets, no release) | `layer.rs:179, 212` | no | `loads_held`: 4, and `status().hold` stays on (asserted) |
| clock wrap with Hold on | `tick.rs:714` | no | `wraps_held`: 1 (`hold_across_the_clock_wrap_matches_firmware`) |

Engine-only coverage: `grain_engine.rs::process_matches_firmware_over_modes` covers engine Hold
0/1/2, with hold_until and hold_settle_until perturbed near the clock (mixing, fading, held).
`voice_trigger.rs` and `voice_render.rs` cover the hold latch and "hold restore". 
`mosaic.rs`'s `hold_setter_matches_firmware` covers FUN_080BB59A [O].

## 4. Driving Hold and Reverse in the emulator

- **The MIDI injection helper** is `bfin_emu::midi::cc(m, num, val)` (`crates/bfin-emu/src/midi.rs:65`)
  over `midi::send` [O]. It feeds the firmware's own UART receive path, which runs the running
  status, the channel filter and FUN_080DE076. Callers:
  - mc-ref schedules `--midi cc:<n>=<v>` events through it (`mc-ref/src/main.rs:130`,
    `render.rs:30`);
  - the mc-diff fixtures use it (CC 102 = 127 engage, PC, knob CCs).
- **CC table** (controls.md, the switch table 0x1190126C) [O]:
  - **CC 47 = Reverse** → FUN_080DB372(app, on, 0);
  - **CC 48 = Hold** → FUN_080D7BE0(app, on);
  - `on` = data2 ≥ 64 for both.
- **Recommended: CC 48 and CC 47** [I]. They reach the same setters as the pedal's controls,
  between blocks, which is exactly where `MicrocosmEngine::apply_controls` applies a
  `ControlState` change. That gives one-to-one timing with no new emulator code: `ControlState
  { hold: true }` on the Rust side and `cc(48, 127)` on the firmware side.
  - It does not exercise the footswitch's toggle/momentary logic (FUN_080DEA88). In the plugin
    that logic is UI (`gestures.rs`), so the engine only ever sees levels.
  - It does not exercise the selector's reverse toggle and its gates (§2.2).
- **A GPIO/footswitch event** is possible: write 0 then 1 to the level byte 0x11903444 (or
  0x119034D4 for the selector) and run ticks.
  - The poll FUN_080D66C0 then runs inside the timer tick (mode-tick case 2, before FUN_080D6C96),
    so Hold changes after the block's audio. Rust has no such hook.
  - It needs app+0x678 == 4. That holds: the constructor sets 4 and, with no config.d, nothing
    changes it; the fixture snapshot shows 4 [O].
  - Use it only for a dedicated test of FUN_080DEA88 or FUN_080DFD46, if Plan 4 wants one.
- **A direct call** (`Machine::call(0x080D7BE0, [app, on])`) is a fallback for unit-level
  checks. mosaic.rs's raw poke of app+0x58 is **not** equivalent: it does not engage the engine.
- **Test-side rules** [I]:
  - A repeated CC 48 = 127 while held re-runs FUN_080BB59A(1). That re-arms hold_time,
    hold_settle_until and hold_until and resets record_level to full, i.e. a fresh capture.
    `ControlState` de-duplicates (`c == self.controls` returns early), so the tests must not
    resend an unchanged CC, the same rule engine.md §7 found for knob CCs.
  - CC 48 before the engage (CC 102) is dropped by the app+0x66C gate.

## 5. Power-on values: plugin defaults against the firmware

Sources:
- the application constructor FUN_080DB666 (decomp lines 32844–33178; the app+0xBB5 store is at 0x080DBCF4);
- `MicrocosmEngine::power_on` (`microcosm.rs:195`);
- the `mosaic-a` fixture snapshot (`target/mc-diff/fixtures/mosaic-a-*/mem_08002000.bin`, read
  after boot, engage, PC 20 and CC 9 = 0).

"Pot" means the firmware value comes from the pot position at the first scan (block 93), with no
constant; in the emulator every pot reads 0. "Saved" means it comes from config.d or a user
preset (absent in the emulator).

| `ControlState` field | Plugin default | Firmware power-on | Source | Note |
|---|---|---|---|---|
| activity, shape, filter, mix, repeats, space, loop_level | 0.5, 0.5, 1.0, 0.5, 0.5, 0.3, 0.75 | pot (emulator 0) | knob +8 at the first scan | no firmware constant; `keep_knobs` holds them until the scan |
| subdivision | Tap | pot (Time knob); app+0x301/+0x302 = 0xFD until the scan (constructor) [O] | FUN_080DA472 at the scan | no constant |
| **mod_rate** | 0.5 | **0.0** (app+0x4B28 = 0, constructor writes app+0x4B24..+0x4B30 = 0; snapshot 0) [O] | FUN_080DB666 | differs |
| resonance | 0.0 | 0.0 (app+0x4784 = 0 in the constructor; app+0x4B20 = 0 in the snapshot) [O] | FUN_080DB666 | same |
| **fx_volume** | 0.75 | **1.0** (FUN_080DB5EA(app, 1.0) in the constructor; app+0x4B34 = 1.0) [O] | FUN_080DB666 | differs |
| mod_depth | 0.0 | 0.0 (app+0x476C, snapshot) [O]; not written by the constructor [I: static zero] | — | same |
| loop_fade | 0.0 | 0.0 (app+0x4788, snapshot) [O] | — | same (Plan 6) |
| looper_speed (0.575, stepped) | ratio 1.0 | 1.0 (app+0x4798 = 1.0 in the constructor) [O] | FUN_080DB666 | same as a ratio |
| looper_speed_stepped | true | no constant found; stepped vs continuous follows the Time knob's SUBDIV/TEMPO mode [I] | knob handler case 3 | open |
| **reverb_mode** | Bright Room (0) | **Large Hall, request 2** (app+0x4B1C = 2.0, app+0x478C = 2 in the constructor) [O] | FUN_080DB666 | differs |
| looper_on, looper_reverse, looper_pre_fx, looper_only, looper_burst, looper_quantize | all false | looper config (7 bytes at app+0x234, saved; all 0 in the snapshot → looper off, footswitch mode app+0x678 = 4) [O] | FUN_080D7D40 from config | Plan 6; saved |
| reverse | false | 0: B[app+0x47D0] = 0 in the snapshot; the constructor does not write it [O]; user presets restore it (saved) | — | same |
| hold | false | 0: B[app+0x58] = 0 in the constructor [O] | FUN_080DB666 | same |
| hold_style | Toggle | app+0x5C = 0 (toggle) [O snapshot]. **Saved**: FUN_080DBFB4 sets it from config word app+0x704 (in the 0x34-byte block app+0x6F8 read from config.d by FUN_080DC134). The constructor's default block app+0x72C has 0 at the same index (+0x738) [O] | config.d | same; saved |
| fade_shape, loop_order | InOut, RecPlayDub | config (saved) [I] | FUN_080DBFB4 | Plan 6 |
| preset | 20 | 20: the first mode tick requests MOSAIC A [O]. On the pedal the config load re-selects a preset from config (FUN_080DBFB4 → FUN_080D5BD6) [I] | FUN_080DED5C start-up | same; saved on the pedal |

| `KnobTargets` field | `Default` (derive) | `power_on` override | Firmware |
|---|---|---|---|
| looper_speed | 0.0 | 1.0 | 1.0 (app+0x4798) [O] |
| fx_volume | 0.0 | 1.0 | 1.0 (app+0x4B34) [O] |
| reverb_mode | 0 | 2 | 2 (app+0x4B1C) [O] |
| mod_rate, resonance, mod_depth, loop_fade | 0 | — | 0 [O] |
| shape | 0 | — | app+0x60 = 0 (constructor) [O] |
| filter_cutoff | 0 | — | pot; the cutoff glide app+0x475C starts at 1.2 (control-tick.md §3) |
| activity, repeats, space, mix, loop_level, subdivision | 0 | — | pot |

Other plugin-only values with no firmware counterpart: `bypass` false, which matches the engage
the port runs at block 94; `input_trim` and `output_trim`. `decode_engine` (`mc-diff/src/decode.rs`)
builds its `ControlState` from `ControlState::default()`, so its shift-layer fields carry the
plugin defaults (0.75, 0.5, Bright Room), not the decoded app fields [O]. Plan 4 should switch
it to the firmware values, plus app+0x58 and app+0x47D0.

## 6. Size estimate

New firmware functions to port (everything else is already ported):

| Function | What | Size |
|---|---|---|
| FUN_080D7BE0 | app+0x58, the 0x66C gate, FUN_080BB59A | trivial (≈ 15 instructions) |
| FUN_080DBEEC's Hold check | `if app+0x58 == 1 → FUN_080D7BE0(0)` inside `engage` | one line |
| FUN_080DB372 | app+0x47D0, FUN_080BB390 (the LED's lifetime turned out to matter: §2.5) | trivial (≈ 20 instructions) |
| `apply_controls` wiring | CC 48 / CC 47 semantics from `ControlState::{hold, reverse}` | small |
| optional: FUN_080DC198's release, FUN_080D999A's release, the user-slot 12 × FUN_080BB59A(0) | — | trivial each |
| not needed in the engine: FUN_080DEA88 case 4, FUN_080DFD46 event 3, FUN_080D66C0 | UI, already modelled as plugin gestures | — |

[I] **Hold**: 1 function plus 2 call-site additions. **Reverse**: 1 function plus a call site.
Both are low complexity. The real cost is the proof:
- an end-to-end mc-diff run (engine_blocks style, from `mosaic-a`) with CC 48 and CC 47 toggled
  on both sides, comparing every block, including more than 8.2 s held, a release, and a held
  preset change;
- a mosaic.rs variant with the engine Hold truly engaged and Reverse on.

Reverse is small enough to share a task with Hold.

## 7. Open questions

1. Does the firmware read voice `hold_pos` (+0x1E0) or `hold_count` (+0x1E4) anywhere?
   **Settled (Task 3): never read** [O]. Every instruction in the export with the displacement
   0x1E0 or 0x1E4 (asm.tsv, all 112 749 lines, firmware and preset overlay):
   - voice writes only: FUN_080B8C68 (the trigger) 0x080B8E52 / 0x080B8E56, FUN_080B93DC (the
     render) 0x080B943A / 0x080B943E;
   - engine+0x1E0 (`record_level`) and engine+0x1E4 (`hold_time`): FUN_080BA72C, FUN_080BB59A,
     and the reads in FUN_8C04D266 / FUN_8C04F44A, whose base is the engine 0x08006450
     (0x8C04F4B6 `P1 = R6` with R6 = 0x08006450);
   - 0x8C052020 `R1 = 0x1E0` is a time constant added to a clock, not a field.

   No voice address is formed another way: the 0x1E0 immediate in FUN_080BA72C (0x080BAA70) is
   `engine + 0x1E0`. So the two fields are write-only state. The port keeps them: the voice
   decoders and the voice tests compare them bit-exact as a check of the latch timing, and they
   cost nothing.
2. Engine `hold == 2`: handled by the process, but no writer was found. Unreachable?
   **Settled: unreachable** [O]. The only store to the byte engine+0x1D8 is FUN_080BB59A's
   (0x080BB5A8, `B[P1 + 0x1D8] = R1`, R1 = its argument). Its callers (xrefs, all direct calls,
   no data references) pass only 0 or 1: FUN_080D7BE0 (0x080D7C0A with `R1 = 1`, 0x080D7C22 with
   `R1 = 0`) and the user-slot load (0x080DD100, `R1 = 0`, twelve times). Other stores at +0x1D8
   are to other objects: FUN_080B7F70 (a voice, the interval mode), FUN_11A027F0 / FUN_11A03D6A
   (the audio object's dry gain). The engine process's `hold == 2` branch stays ported (it is
   the firmware's and tested by the engine test's perturbations), but no input reaches it.
3. FUN_080D5998, the switches' time source: assumed to be the sample clock. That matters only for
   the long-press thresholds, which are UI.
4. Plugin policy when the host turns Hold on before the engage (block < 94) or the firmware drops
   it: `ControlState::hold` would say on while app+0x58 is 0. Re-apply after the engage, or
   mirror the firmware and drop it? **Engine side (Task 3)**: mirrors the firmware: dropped,
   and `status().hold` reports off (§1.1). **Plugin (Task 6)**: the plugin boots on the default
   controls (Hold off), so a restored Hold reaches the engaged engine as an edge on the first
   host block and engages (`restored_hold_engages_after_boot`). A dropped or released Hold with
   the param still on is turned off by the editor (`sync_from_status`, on the GUI thread,
   gated on the audio thread having processed the current param); with the editor closed the
   param stays on (Ruling P8).
5. **Settled (Task 6).** The plugin's COPY releases Hold (FUN_080D999A, proven against CC 45) and
   its bypass rising edge does (FUN_080DC198, the release only). A save does not.
6. The plugin's gesture thresholds (`HOLD_MS` = 800) differ from the firmware's footswitch (975 ms
   event, 750 ms flag) and selector (650 ms). This is UI only, not bit-exact.
7. The selector reverse toggle's gates app+0x6A4 (0x0800D460) and app+0x4708 (0x080114C4) are not
   identified (a menu or edit-state flag?). They matter only if the plugin models them.
8. **Settled (Task 5).** preset-mosaic.md called app+0xBB5 `hold_off_on_load` and "a saved
   setting". It is the normal-mode-initialised flag (§0); the port's field, its decoder and the
   notes now call it `normal_mode_ready`. Its behaviour (always 1 after the first tick) is
   unchanged.

## 8. The Hold LED draws from the shared random generator

Found by Task 3's first parity run: with Hold engaged, the firmware's random generator drew
once more than the port about 70 ms after the engage, with every engine field still equal.
Tracing every call of the draw FUN_080F3B94 (`HOLD_TRACE` in `hold_reverse.rs`) gave the chain
FUN_080E0BF0 (the timer callback) → FUN_080D77DC (the UI update) → FUN_080C7C3C (the UI's LED
pass) → FUN_080C1A2A (an animation's step) → FUN_080C3C26 (its step handler) → FUN_080E2D58
(`range(300, 600)`) → FUN_080F3B94 [O]. The generator is the one the grain engine and the presets
use (re/findings/voice-trigger.md §1), so the Hold LED's blink changes every later random choice
of the engine. It changes nothing else: the drawn value is an LED fade time.

### 8.1 Where it runs

- FUN_080E0BF0 (every 1 ms timer tick): the tempo clock with the mode tick, then, when the counter
  0x08012148 is 0, FUN_080D77DC; then the counter += 1, back to 0 past 11 [O] (decomp; control-
  tick.md §2.1). So the UI update runs on every 12th tick, after that tick's mode tick. The
  counter is 0 at power-on; it is state, not derived from the clock (a moved clock keeps it).
- FUN_080D77DC → FUN_080C7C3C(UI) runs the LED animations of the list 0x11800D98 (count byte
  0x11B01C80) in two loops (decomp of FUN_080C7C3C, the block at 0x080C80C4–0x080C8296):
  1. for each object: a pending start (byte +0x34) runs FUN_080C1A2A (initialise); a pending
     stop (byte +0xED) sets byte +0xEC = 1 (not running) and clears +0xED; +0x40 = +0x44; the
     handler enable byte +0x15 = 0; then, if running (+0xEC == 0) and +0x40 < 0x10, the object
     with the greatest +0x38 (the clock of its start request) gets +0x15 = 1 (the newest
     animation of that group), and an object with +0x40 ≥ 0x10 takes its step at once;
  2. if any animation runs (the mask 0x118010B8/0x118010BC is non-zero), FUN_080C1A2A for each
     running object (its step).
  After the loops it sets the Hold LED's +0xF8 = UI+0x80 (FUN_080CA53A at 0x080C8388).

### 8.2 The Hold LED's animation (object 0x8400417C)

The UI constructor makes it mode 2 (FUN_080C3B28(·, 2): +0xF0 = 2) with 8 steps
(FUN_080C178C(·, 8): +0x20 = 8). It is the only mode-2 object (the others of its class, at
0x840032E8, 0x840033E4, 0x840036E8 and 0x84004278, are modes 0, 5, 6 and 6) [O].

| Offset | Meaning | Type | Port (`HoldLed`) |
|---|---|---|---|
| +0x15 | step handler enabled (loop 1) | byte | taken as 1 while running (below) |
| +0x18 | the current cycle's start clock | u32 | `cycle_start` |
| +0x20 | steps per cycle (8) | i32 | `BLINK_STEPS` |
| +0x24 | samples per step (period·48 / steps) | i32 | `BLINK_STEP` = 3360 |
| +0x2C | the step reached | i32 | `step` |
| +0x34 | start pending | byte | `start_pending` |
| +0x40 / +0x44 | priority group (0xF: below 0x10) | i32 | — |
| +0x48 | +0x44's value from the start (0xF) | i32 | — |
| +0x4C | period, ms (0x230 = 560) | i32 | `BLINK_CYCLE` = 560·48 |
| +0x50 | clock of the start request | u32 | `requested_at` |
| +0x58 | cycle count (0x400: repeat forever) | i32 | always restarts |
| +0xEC | not running | byte | `!running` |
| +0xED | stop pending | byte | `stop_pending` |
| +0xF0 | mode (2) | i32 | — |
| +0xF8 | the preset variant last seen | i32 | `variant` |
| 0x119037F0 | the variant light last shown (global) | i32 | `shown` |
| UI 0x0800418C+0x80 | the preset variant the UI shows (A–D = 0–3) | i32 | `ui_variant` |

Start and stop, from FUN_080C7830(UI, on) (the end of FUN_080D7BE0):
- on: FUN_080C170E(obj, 0x230, 1.6, 0x400, 0xF): +0x34 = 1, +0x50 = clock, period 560 ms,
  count 0x400, +0x48 = 0xF [O]. A start while running re-initialises at the next update.
- off: FUN_080C1A18 → FUN_080C1856(obj, 1): +0xED = 1 [O].

The step, FUN_080C1A2A(obj, clock) [O]:
- initialise (+0x34 set): step length = period·48 / steps = 3360 samples; step = 0; cycle start
  = the request's clock (+0x50), not the update's; +0x34 = 0; running (FUN_080C17AE(obj, 0)).
  Loop 1 does this, so loop 2 then takes a step in the same update (with `since` small: no
  handler).
- running: `since = clock − cycle_start` wrapped once into 0..86 400 000 (FUN_080C00F6);
  `n = since / 3360`. If `step < n`: the handler (when +0x15 is set), then `step = n`. Then if
  `8 < step`: cycle count += 1 and, with the count 0x400, a restart: step = 0, cycle start =
  the update's clock.

The mode-2 handler, FUN_080C3C26 (reads the step before it is updated) [O]:
- steps 0–7: one `range(300, 600)` (a light's fade time), then the light update (FUN_080CA7DA,
  no draw); step 8: nothing;
- then, if +0xF8 ≠ 0x119037F0: one more `range(300, 600)`, and 0x119037F0 = +0xF8;
- the light FUN_080CA62E (no draw).

So while Hold is on the generator advances once per 70 ms step (at the 12 ms update grid; none
for the eighth step), plus once at the first step after a preset change of variant.

UI+0x80 is written by the preset selection FUN_080DF6FC (`idx & 3`, 0x080DF796–0x080DF79E, on
the Program Change) and the preset load FUN_080DCE78 (app+0x248, the loaded preset's variant;
the same value for factory presets) through FUN_080C66D0 [O]. The port sets it in
`MicrocosmEngine::select_preset` from the requested index.

### 8.3 Port

`HoldLed` (`control/hold.rs`) holds the fields above; `HoldControl::set` starts or stops it;
`ControlClock::block` counts the ticks (`ui_ticks`, 0x08012148) and runs `HoldLed::ui_update`
on the tick that finds the counter 0, after the tempo clock. `ui_update` does loop 1's start
and stop in the firmware's order (a start and a stop pending together leave it stopped), then
loop 2's step, then the variant copy.

**Priority** [O since Task 4; §2.5]: the handler runs only while the Hold LED is the newest
running animation of the candidates (+0x40 < 0x10): its start clock strictly above every earlier
list entry's and not below a later one's. The engine models one other candidate, the Reverse
LED (entry 4, §2.5): `HoldLed::ui_update` takes its start clock as `rival`. In every tested path
no third animation starts while held: Program Changes, every knob and the Time knob, rapid
toggles, the clock wrap, Reverse (`hold_reverse.rs`). The only other running candidate in the
fixture, 0x840032E8 (entry 17, started at clock 1008 by FUN_080C7728, 4 cycles), is older and
stops early. Task 6: the copy (CC 45) with Hold on stays bit-exact, generator included, for
3000 blocks (`copy_while_held_matches_firmware`). Its release stops the Hold LED, and its save
state's UI makes no draw in that run. The bypass also releases Hold first, so it cannot pre-empt
the Hold LED's draws. Whether its own animations draw from the generator is a **known gap**: the
plugin does not run the firmware's bypass path (§1.2), so nothing after a plugin bypass is
claimed bit-exact. Still not covered: the preset save and the menus. A task that ports such a path while
Hold can be on must model that animation's lifetime too (as a further `rival`), or prove it
starts none. Near the clock wrap, a Hold started just after the wrap would lose to a candidate
started just before it (the compare is on raw clocks); with only the Reverse LED as a rival
that needs a Reverse flip within about 1 s before the wrap and Hold just after. This is
untested.

Decoder: `mc_diff::decode::decode_hold_led` (the object, 0x119037F0 and UI+0x80; asserts mode 2
and 8 steps) and `decode_control_clock` (the counter).

## 9. Proof (Task 3)

`cargo test -p mc-diff --release --test hold_reverse`, all from the `mosaic-a` snapshot, every
block bit-exact on: the output words, the grain engine's random generator, every grain-engine
field (`grain_engine_field_bits`), the Hold LED's state, the UI-update counter, and app+0x58
against `status().hold`:
- `hold_matches_firmware_across_mosaic`: 8X, Activity full; 1200 blocks, CC 48 = 127 with voices
  playing, 10 s held with noise bursts (past the 0x60000 stop), release, 1200 blocks, engage,
  PC 21, 22, 23, 20 while held (1600 blocks each), release. The record buffer is compared at
  the phase ends. The release's first block has the record level at full. §3 lists the branch
  counts.
- `hold_across_the_clock_wrap_matches_firmware`: the fixture's clock moved to 1.5 s before the
  wrap (same phase in the 1 ms grid; every module decoded after the move), Hold engaged 1.3 s
  before the wrap, held 6 s through it: the record deadline wraps below the clock, and the wrap
  keeps the onsets and launchers.
- `hold_toggled_rapidly_matches_firmware`: 6000 blocks, Hold toggled every 5–40 blocks.
- `hold_with_knob_moves_matches_firmware`: held, every knob (CC 6, 7, 8, 9, 11, 12) and the Time
  knob moved every 250 blocks.
- `app_hold_setter_matches_firmware`: FUN_080D7BE0 by `Machine::call`, `on`, engaged (app+0x66C)
  and the prior state in {0, 1}, at 10 clocks around the wrap (80 calls): app+0x58, the return
  value, the Hold LED and every grain-engine field.
- `ui_counter_phase_matches_a_cold_boot`: the counter 0x08012148 is `(clock / 48 + 1) mod 12`
  after a block both in the firmware (fixture) and in `MicrocosmEngine::new()` over 3000
  blocks, so a port booted cold blinks on the firmware's grid.

No tolerance. `mc-dsp` behaviour (`engine_behaviour.rs`):
- `hold_for_a_minute_stays_frozen_and_bounded` (Review Focus 1): after the 0x60000 stop the
  record buffer and the record level never change again; the level stays at 0.0221 of full
  ((1 − 1e-5)^381 216, §1.4), not 0: the fade never reaches 0 before the stop, which only ends
  the writes. The output RMS over 50–60 s of silence is −22 dBFS; the output is finite and within
  ±1.
- `hold_toggle_storm_stays_bounded` (Review Focus 3): toggled every 10 ms for 10 s, peak 0.77
  (below the clamp 0.966), `status().hold` equal to the last value every block.

## 10. Proof (Task 6)

`cargo test -p mc-diff --release --test hold_reverse`, the same per-block checks as §9:
- `engage_while_held_matches_firmware`: Hold on by CC 48, then CC 102 = 127 while engaged and
  held (Rust: `MicrocosmEngine::engage` in the same gap). The engage's `if app+0x58 == 1`
  release runs on both sides. Then CC 48 off and on again engages Hold. The record buffer is
  compared at the phase ends.
- `copy_while_held_matches_firmware`: CC 45 while held against `Actions::HOLD_RELEASE`, 3000
  blocks, then CC 48 off and on again.
- `reverse_before_the_engage_matches_a_cold_boot` (carried from Task 4): on a cold boot not yet
  engaged (app+0x66C = 0), CC 47 = 127 sets app+0x47D0 at once: Reverse has no engage gate in
  the firmware either. Then the engage and the power-up load: app+0x47D0, app+0x66C, the
  Reverse LED and every voice's +0x370 match `ControlState::reverse` given to
  `MicrocosmEngine::new()` on the block of its own engage. In the plugin the boot pre-roll runs
  on the default controls, so a restored Reverse applies on the first host block, not during
  the pre-roll.

No tolerance. Behaviour (`mc-dsp` `engine_behaviour.rs`
`hold_release_action_drops_hold_until_the_next_edge`; `mc-plugin` `tests/engine.rs`): the
action releases Hold after the block's control changes. An unchanged `hold = true` does not
engage Hold again; the next off→on edge does. Bypass and COPY release Hold through the plugin,
and a save does not. A USER recall keeps Hold. The editor's sync helper turns the param off
after a release.

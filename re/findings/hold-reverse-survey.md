# Hold and Reverse: survey for Plan 4

This survey is the input for Plan 4's implementation plan. It traces Hold (the "hold sampler")
and Reverse (the effect's playback direction) from each trigger to the audible effect. It says
what the Rust port already models, how the emulator can drive both, and which plugin defaults
differ from the firmware's power-on values.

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

- **The engine's Hold is already ported and differential-tested** [O]. This covers the setter
  FUN_080BB59A, the per-voice request FUN_080B8358, the frozen-record branch and onset ageing
  in FUN_080BA72C, the record_onset gate in FUN_080BA4A8, the voices' hold latches in the
  trigger and the render, and every MOSAIC Hold branch. What is missing is the **application
  layer**:
  - the app-level setter **FUN_080D7BE0**;
  - its triggers (CC 48, the engage, the bypass, the footswitch);
  - the plumbing from `ControlState::hold` to it.

  `ControlState::hold` is never read by `MicrocosmEngine` [O].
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
  Hold cannot engage** and the request is dropped.
- Nothing else. It writes no gains, no fades and no clock.

### 1.2 Triggers (every caller of FUN_080D7BE0, from xrefs)

| Caller | When | Argument | Port status |
|---|---|---|---|
| FUN_080DE076 (MIDI), CC **48**, case 0x080DE526 | any CC 48 | `on = (data2 >> 6) != 0` → 0–63 off, 64–127 on (asm 0x080DE09E: R5 = data2 >> 6) [O] | not ported |
| FUN_080DEA88 (normal-mode footswitch slot +8), switch 2, event 0 (press), footswitch mode app+0x678 == 4 | hold style app+0x5C == 0 (toggle): `on = !app+0x58` (0x080DEC2A–0x080DEC36); style 1 (momentary): `on = 1` (R1 still 1 from the style compare, 0x080DEC1E–0x080DEC24) [O] | toggle / on | plugin gesture only (`mc-plugin/src/gestures.rs` maps it to `ControlState::hold`) [O] |
| FUN_080DEA88, switch 2, event 3 (release), mode 4, style 1 | momentary release | 0 | plugin gesture only |
| FUN_080DBEEC (engage; CC 102 ≥ 64, footswitch 1) | if app+0x58 == 1 | 0 (R0 still app, 0x080DBF06) [O] | **not ported**: `MicrocosmEngine::engage` skips it (harmless while Hold cannot be on) |
| FUN_080DC198 (bypass; CC 102 < 64, footswitch 1) | always | 0 [O] | not ported (the plugin is never bypassed through the firmware path) |
| FUN_080DCE78 (preset load), factory branch, step 13 | if app+0xBB5 == 1 and app+0x58 == 0 | 0 [O] | **ported** (`ProgramLayer::select`, `hold_off_on_load && !hold → set_hold(false)`) |
| FUN_080DCE78, user-slot branch (idx ≥ 44) | same condition | FUN_080BB59A(engine, 0) called **12 times** directly; app+0x58 and the LED are not touched [O] | not ported (user slots run no program) |
| FUN_080D999A (CC 45 "copy preset"; selector long press, event 1, when app+0x4708 == 0) | always | 0 [O] | not ported (plugin copy/save) |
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

Tested: `hold_setter_matches_firmware` (200 calls near the clock wrap).

No other writer of engine+0x1D8 was found [O]. FUN_080B7F70 writes voice+0x1D8 (the interval
mode), not the engine. The engine process also handles `hold == 2` (no write, no advance), but
no code was found that sets 2 [I: unreachable].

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
  - `hold_pos` and `hold_count` are written but not read by the port. Whether the firmware reads
    them is open.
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
| FUN_080D7BE0 (app+0x58 + engine + 0x66C gate) | **missing** | the only app-level Hold flag is `ControlClock::hold` (feeds `LayerClock`/`ProgramCtx`) |
| `ControlState::hold` → setter (CC 48 semantics) | **missing**: `apply_controls` ignores it | `microcosm.rs:285` |
| engage releases Hold | **missing** (comment "Plan 4: off") | `microcosm.rs:306–322` |
| user-slot load's 12 × FUN_080BB59A(0) | missing | `presets/layer.rs:220` else-branch |
| bypass FUN_080DC198, copy FUN_080D999A releases | missing (no firmware bypass/copy in the engine) | — |
| `hold_style` | UI only: firmware uses it only in FUN_080DEA88; the plugin's `Footswitches::right` already turns press/release into `hold` levels | `mc-plugin/src/gestures.rs:101–118` |

`microcosm.rs:17` says the Hold and Reverse "on" paths pass the audio through unchanged. In fact
the flags are simply ignored [O].

## 2. Reverse, end to end

### 2.1 The app-level setter FUN_080DB372(app, on, quiet)

Ghidra loses `app`; this description is from the asm 0x080DB372–0x080DB3C0 [O]:
1. B[0x0801158C] = B[app+0x47D0] = `on` (stored raw);
2. if `on == 1`: FUN_080BB390(engine, 1), else FUN_080BB390(engine, 0);
3. unless `quiet`, the LED (FUN_080C78D4 for on, FUN_080C787E for off).

There is nothing else: no fade and no voice release.

FUN_080BB390(engine, dir) loops over the 12 voices calling FUN_080B8392(voice, dir), which stores
voice+0x370 (requested direction) [O]. Rust: `GrainEngine::set_direction_all`
(`voice/setters.rs:535`).

### 2.2 Triggers (every caller of FUN_080DB372)

| Caller | When | Argument | Port status |
|---|---|---|---|
| FUN_080DE076, CC **47**, case 0x080DE518 | any CC 47 | `on = (data2 >> 6) != 0`, quiet 0 [O] | missing |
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
| MOSAIC per-tick `set_direction_all(ctx.control.reverse)` | ported, only ever run with reverse = 0 |
| `PresetControl::reverse` (B[app+0x47D0]) | field and decoder exist (`presets/control.rs:356`, `decode.rs` `flag_byte(app[0x47D0])`); **nothing writes it** |
| FUN_080DB372, CC 47 / `ControlState::reverse` → setter | **missing** |

## 3. MOSAIC code paths that branch on Hold or Reverse

All are in FUN_8C0498B0 and FUN_8C049134 (preset-mosaic.md §5, §7), ported in
`presets/mosaic.rs` [O]. Columns: is the path covered by `crates/mc-diff/tests/mosaic.rs` today?
Those runs poke only app+0x58 (`Run::set_hold`, blocks 1000–2000 of each variant's CC-127 run),
with the engine's own Hold off.

| Path | Branch | Covered? |
|---|---|---|
| B–D apply: `site_time` base = clock if Hold else hold_clock | FUN_8C049134 (`mosaic.rs:239`) | **no**: every apply runs with Hold off |
| step change: hold_clock refreshed only if `!hold` | `mosaic.rs:409` | yes (steps occur in the held stretch; `seen.held > 0` asserted) [I for this branch specifically] |
| `forced = 1` if Hold and `active_voices == 0` | `mosaic.rs:416` | not asserted; needs a held stretch with no voice playing |
| sites 2 and 3: `(!r || hold)` | `mosaic.rs:440, 450` | yes, in the held stretch [I] |
| `after(n)`: clock + 2·sp when held | `mosaic.rs:280` | yes [I] |
| target pass: speed-mode gain scaling only if `!hold` | `mosaic.rs:295` | yes [I] |
| `set_direction_all(app+0x47D0 == 1)` | `mosaic.rs:502` | reverse = 1 **never** |
| the trigger (FUN_080D6C96) refused by the frozen engine (`record_onset`) | `presets/control.rs`, `voice/engine.rs:398` | **no** in MOSAIC (engine Hold off); yes in `grain_engine.rs` direct calls |
| load with Hold on (no clear-onsets, no release) | `layer.rs:179, 212` | no |
| clock wrap with Hold on | `tick.rs:714` | no (the wrap is 30 min in) |

Engine-only coverage: `grain_engine.rs::process_matches_firmware_over_modes` covers engine Hold
0/1/2, with hold_until and hold_settle_until perturbed near the clock (mixing, fading, held).
`voice_trigger.rs` and `voice_render.rs` cover the hold latch and "hold restore". 
`hold_setter_matches_firmware` covers FUN_080BB59A [O].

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
| FUN_080DB372 | app+0x47D0, FUN_080BB390 (LED skipped) | trivial (≈ 20 instructions) |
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

1. Does the firmware read voice `hold_pos` (+0x1E0) or `hold_count` (+0x1E4) anywhere? The port
   only writes them; a grep of the voice render for those offsets would settle it.
2. Engine `hold == 2`: handled by the process, but no writer was found. Unreachable?
3. FUN_080D5998, the switches' time source: assumed to be the sample clock. That matters only for
   the long-press thresholds, which are UI.
4. Plugin policy when the host turns Hold on before the engage (block < 94) or the firmware drops
   it: `ControlState::hold` would say on while app+0x58 is 0. Re-apply after the engage, or
   mirror the firmware and drop it?
5. Should the plugin's Copy/Save Preset action release Hold (FUN_080D999A) and should its bypass
   release Hold (FUN_080DC198)? Both are firmware behaviour, outside the engine today.
6. The plugin's gesture thresholds (`HOLD_MS` = 800) differ from the firmware's footswitch (975 ms
   event, 750 ms flag) and selector (650 ms). This is UI only, not bit-exact.
7. The selector reverse toggle's gates app+0x6A4 (0x0800D460) and app+0x4708 (0x080114C4) are not
   identified (a menu or edit-state flag?). They matter only if the plugin models them.
8. preset-mosaic.md calls app+0xBB5 `hold_off_on_load` and "a saved setting". It is the
   normal-mode-initialised flag (§0). The port's field could be renamed. Its behaviour (always 1
   after the first tick) is unchanged.

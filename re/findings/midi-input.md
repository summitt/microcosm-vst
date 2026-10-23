# MIDI input: from UART bytes to preset and knob state (Task 7)

Implemented in:
- `crates/bfin-emu/src/midi.rs`: `midi::send`, plus `midi::cc` and `midi::pc` built on it;
- `crates/bfin-emu/src/boot.rs`: `boot::timer_tick`, the power-up pot scan, and
  `boot::run_task_iteration`;
- `crates/bfin-emu/src/audio.rs`: `process_block` now runs the 1 ms timer tick;
- `crates/mc-ref/src/midi.rs`: parsing and scheduling for `--midi`.

Tests:
- `crates/bfin-emu/tests/midi.rs`;
- `crates/mc-ref/tests/cli.rs`;
- `crates/mc-ref/src/midi.rs` (unit tests).

Unless marked otherwise, every address below was confirmed by running the emulator: the tests
read these variables.

## 1. Byte path (UART RX)

| Step | Code | What it does |
|---|---|---|
| UART RX interrupt | FUN_080e144e, case 0x080E147A | The UART driver has already written one byte to `RX_RING[wr]`. The ring is at 0x080F0030, 1 024 bytes, and `wr` is the u32 at 0x11901A60. **Unless the byte is 0xFE** (active sensing): it increments the u32 count at 0x11901A58, stores the sample clock (0x11B00968) to `RX_STAMPS[wr]` (u32 array at 0x080F0430), sets `wr = (wr + 1) & 0x3FF`, and gives the counting semaphore at `*0x080120DC` (max 0x40). It then re-arms a one-byte UART read into `RX_RING[wr]` (FUN_080ed3ec). |
| `UART_RX_H` task | FUN_080f0000 (prio 6), loop top 0x080F000C | Takes that semaphore, increments 0x08012138 and calls the parser FUN_080e15fc(0). One iteration consumes one byte. |
| **Byte consumer** | FUN_080e15fc | Reads `RX_RING[rd]`, where `rd` = 0x118031B0, then sets `rd = (rd + 1) & 0x3FF`. See the parser state below. |
| **Message dispatch** | FUN_080e111a(chan, type, data) | For type 0xB0 or 0xC0 it calls FUN_080d5a7e(app, chan, d1, d2), which calls the current mode's MIDI slot `+0x3C`. In normal mode that slot is **FUN_080DE076**, the CC/PC dispatcher (`controls.md`). |
| MIDI thru | FUN_080e1274 | Called when 0x11901A4A != 0. It is **1 after boot**. Each complete message is queued to the TX ring at 0x080F1430 (64 × 16 bytes, index 0x1180319C, count byte 0x11803136) and the semaphore at `*0x080120E0` is given. The UART_TX task is not emulated, so nothing is sent. Once the queue fills, the gives fail without blocking (timeout 0); this has no effect on audio. |

### Parser state (FUN_080e15fc)

| Address | Holds |
|---|---|
| 0x11802EA8 | bytes received of the current message |
| 0x11802EB4 | expected length: 3 for 0x80/0x90/0xA0/0xB0/0xE0, 2 for 0xC0/0xD0 (tables 0x11901B34 / 0x11901BD4) |
| 0x11802EB0.. | message bytes |
| 0x11802EAC | running status |
| 0x11802EA4 | inside SysEx |

How the parser treats each kind of byte:
- **Real-time bytes** (0xF8, 0xFA-0xFC, 0xFF) inside a message are passed through on their own, and
  the partial message is kept.
- **The channel** passed on is `(status & 0x0F) + 1` (FUN_080e1220), so it is 1-based.
- **The channel filter** in FUN_080DE076 accepts the message if `chan == *0x0800D108`, or if
  0x0800D108 = 0 (omni). The value is **0 after boot**, so every channel is accepted.
- **SysEx** (0xF0..0xF7) goes to FUN_080e1bae, the firmware updater and dump path. The emulator
  does not exercise it.

The CC table (CC 9 Mix, CC 102 bypass/engage, CC 5 Subdiv, and so on) and the knob objects are in
`controls.md`.

**Knob state after a CC.** FUN_080d9900 writes these knob-object fields:
- `+2` = raw value;
- `+8` = raw / 127;
- `+0x24` = raw;
- `+0x28` = the time of the CC;
- `+0x30` = 1 ("set by MIDI").

It then calls the mode's knob slot. For Mix, that slot calls FUN_11a01e82, which writes:
- obj+0x10 = m;
- the dry gain target, obj+0x21C;
- the wet gain target, obj+0x190.

### What `midi::send` does (layer)

For each byte, `midi::send(m, bytes)` does the following:
1. It writes the byte to `RX_RING[wr]`.
2. Unless the byte is 0xFE, it does the interrupt's bookkeeping (count, stamp, `wr`).
3. It runs one iteration of the **firmware's own `UART_RX_H` task loop**, on that task's stack.
   The `xQueueSemaphoreTake` in that loop is already hooked to succeed.

The semaphore give is skipped, because the hooked take ignores the semaphore count. Everything
from the ring onwards is firmware code:
- running status;
- the channel filter;
- dispatch;
- MIDI thru;
- the CC and PC handlers.

How the convenience functions use it:
- `midi::cc(m, num, val)` = `send([0xB0, num, val])`, on channel 1. Since Task 7 it no longer
  calls FUN_080DE076 directly.
- `midi::pc(m, program)` = `send([0xC0, program])`.

A complete message is handled during the `send` call itself. A knob therefore changes at once.
A Program Change only *requests* a preset (see §2).

## 2. Program Change → preset

1. FUN_080DE076 handles PC `p < 60` by calling FUN_080D5BD6(app, p + 0x80), which calls
   FUN_080DF6FC (`presets.md`).
2. FUN_080DF6FC removes the 0x80 offset again. **For MIDI it does not remap the preset index**:
   the 0x8F0560D8 table is applied only to the front-panel index and the display byte
   0x0800D8D2. An index above 59 becomes 20. It then calls FUN_080D7058(app, idx), but **only if
   no load is pending**: app+0x335 (0x0800D0F1) must be 0. In every case it stores the target
   in app+0x32C (0x0800D0E8).
3. FUN_080D7058 records the request:
   - app+0x335 = 1;
   - app+0x324 = idx (0x0800D0E0);
   - app+0x330 = the request time (app+0x1C, the sample clock at the last tick).

   It then fades the engine and global gains towards 0.
4. **The load runs on a later control tick** (see §3). The normal-mode tick FUN_080DED5C calls
   FUN_080DD626 once **both** of these hold:
   - app+0x324 != 0x472;
   - `now - app+0x330 > 12 000` samples.

   It must also wait out the fade: if the fade gain (obj+0x170) is not 0, or 0x08006570 != 0,
   the load waits until `now - app+0x330 >= 96 001` samples.
5. FUN_080DD626 calls FUN_080DCE78(app, *0x0800D0E8), which writes:
   - app+0x244 = effect;
   - app+0x248 = variant;
   - via FUN_080E0640, preset object app+0x30C: +4 = descriptor index, +5 = 1.

   Then FUN_080DD626 sets app+0x324 = 0x472 and app+0x335 = 0, and ramps the gains back up.
   The descriptor's apply callback runs on the next tick.

**Observed in the emulator** (`program_change_changes_preset_state`):

| PC program byte | Manual | app+0x324 → | app+0x244 effect | app+0x248 variant | app+0x310 descriptor | descriptor `0x1190173C[i]` |
|---|---|---|---|---|---|---|
| 20 | PC #21 MOSAIC A | 20 → 0x472 | **5** | **0** | 20 | apply +8 = 0x8C048D94, steps +0xC = 8 |
| 36 | PC #37 PATTERN A | 36 → 0x472 | **9** | **0** | 36 | |
| 0 | PC #1 ARP A | | 0 | 0 | 0 | |
| 43 | PC #44 WARP D | | 10 | 3 | 43 | |

Observed timing:
- A MIDI load completes **752 blocks (12 032 samples) after the PC** when the engine is engaged.
- The power-up load (below) completes at about 2.0 s, **5 910 blocks after boot**.

So MIDI program `p` selects index `p` and descriptor `p`, with `(effect, variant) = divmod(p, 4)`.
The descriptor for 20 carries the apply callback and the 8-step pattern that
`preset_registrations.tsv` lists for its 6th group.

**Whether the 6th registered group is the one the manual calls MOSAIC** is still the
registration-order inference in `presets.md`. The emulator confirms the index mapping, not the
names. Nothing contradicts the inference, so `presets.md` is unchanged.

## 3. The control tick (RTOS timer) and power-up

Nothing in the emulator ran the control layer before Task 7. `main` (FUN_080e1008) creates the
FreeRTOS software timer "AutoReload" (handle `*0x080120B4`) with a period of 1 tick, and Init_Task
starts it. Its callback **FUN_080e0bf0** runs when 0x11901940 != 0. It does two things:
- every tick it calls `(*0x11901960)(*0x11901950, 4)`. That pointer is the thunk 0x080DA384
  (`R2 = R1; R1 = R0`), which leads to FUN_080DA01E(app, _, 4), the tempo clock. The clock
  derives its phase from the sample clock and calls the mode tick FUN_080D5BFA(app, 2), which
  is FUN_080DED5C in normal mode. app+0x2EC counts the ticks.
- every 12th tick it calls `(*0x08012134)()`, which is FUN_080D77DC.

**Tick rate.** FUN_080e4558 programs the core timer with TPERIOD = TCOUNT = 400 000 core cycles.
At the BF70x's 400 MHz that is **1 ms, 48 samples**. CONFIDENCE medium: CCLK comes from the LDR
init block, which the emulator does not run.
- `boot::TICK_SAMPLES = 48`.
- `process_block` runs `boot::timer_tick` after the audio iteration whenever the sample clock
  reaches a multiple of 48. That is every third block.
- The tick only affects control granularity, because the clock math uses the sample clock.
- At the 30-minute sample-clock wrap, two ticks fall 16 samples apart. This is negligible.

The timer service task does not exist, because the scheduler never starts. The callback
therefore runs on the Audio_Process task's stack below its initial frame, where nothing is live
between that task's iterations.

**Power-up (the first tick) and the first pot scan, now part of `boot::boot`:**
- **Tick 1 enters normal mode.** FUN_080DED5C sees 0x11802D78 = 0 and calls the mode enter
  FUN_080DE74E. That function:
  - fills the panel remap table 0x8F0560D8;
  - **requests preset 20** (FUN_080D7058(app, 0x14));
  - calls MOSAIC A's apply callback FUN_8C048D94 directly;
  - sets Mix from the Mix knob's `+8` value.

  So the pedal's power-up preset is index 20. The fade gain does not reach 0 at power-up, so
  this load takes the 96 001-sample path: about 2.0 s. A PC sent before then only replaces the
  target (step 2 above) and is loaded at that point.
- **Pot scan.** Every 11 ticks the mode tick runs FUN_080D93B8, which calls FUN_080D8F94 for
  each knob. That function reads the pot (FUN_11a0b32c, from the IO Handler's ADC table) into
  `+0x20`. A pot never read before (`+0x22 = 0x472`) counts as moved, so **the first scan sets
  every knob to its pot position**. It would overwrite a CC sent before it. That is harmless on
  the pedal, where the scan happens about 30 ms after power-up.
- **What `boot::boot` does.** After Init_Task it runs the first tick, then silent blocks until
  all eight knobs have `+0x22 != 0x472`. That takes **93 blocks**, and the sample clock ends at
  1488.
- **Pots in the emulator.** The IO Handler task never runs, so every pot reads 0 and every knob
  ends fully counter-clockwise. In particular **Mix = 0, which is fully dry**: after CC 102 = 127
  the output is the dry path with no MIDI at all.
- **Later scans** see the pot unchanged (`|0 - 0|` ≤ threshold app+0x31C), so MIDI-set knobs
  stay as set.

Post-boot (`boot::boot`) state, therefore:
- bypassed (obj+0x10F4 = 0);
- Mix fully dry;
- all knobs at 0;
- normal mode;
- preset 20 requested (app+0x324 = 20, app+0x335 = 1) but not yet loaded;
- sample clock 1488;
- 32 timer ticks run.

This differs from the post-Init_Task state in `audio-io.md` §5, which had Mix fully wet from the
constructor and no mode entered.

## 4. `mc-ref --midi`

**Syntax.** A comma-separated list of `pc:<0-127>` and `cc:<controller>=<value>`, each optionally
prefixed with `@<seconds>:`. The default is `@0:`.

**Order of events.**
- Events are sorted by time. Events at the same time keep their order.
- An event at `t` is sent before the block containing sample `round(t * 48000)`, so timing is to
  **block granularity (16 samples)**.
- The engage CC 102 = 127, which is sent unless `--no-engage`, goes first.
- An event at or after the end of the render is an error.

**Channel.** Everything is sent on MIDI channel 1 (status 0xB0/0xC0) through `midi::send`.

**Pre-roll (review fix 1, made unconditional in the final review fix).** Unless
`--no-preroll` is given, mc-ref does the following whether or not the list has a `pc` event:
1. After boot and engage, it sends the events scheduled for block 0. A PC among them replaces the
   target of the pending power-up load (§2 step 2); CCs there set their knobs before the gains
   are checked.
2. It runs silent pre-roll blocks until `midi::preset_load_pending` (app+0x335) has cleared
   **and** `audio::gains_settled` holds: every gain ramp the callback advances (dry gain obj+0x1D8
   at its target, wet obj+0x18C, the preset-load fade gains obj+0x170 / obj+0x17C, the engine
   output gain 0x08006450+0x120) has reached its target. These blocks are not written to the
   output. There are at most 9 000 blocks; beyond that it is an error.
3. It prints `pre-roll: N silent blocks (… s …) until the power-up preset load completed and the
   gains settled; preset P loaded` to stderr. P is `midi::loaded_preset`, app+0x310: the
   descriptor index FUN_080DCE78 writes when the load is performed (not the requested index
   app+0x324).
4. Only then does input sample 0 go in, so the preset is loaded and the output is at its steady
   gain from output sample 0. Without a `pc`, that is the power-up preset 20.

Observed: the gains settle by block ~5 000 after boot (the engine output gain ramps up last), so
the pre-roll ends when the load completes, at 5 910 blocks (1.97 s) when engaged, with or without
a `pc`, and also with `--no-engage`. It deviates from "apply the @0 PC right after pre-roll" on
purpose: a PC sent after the power-up load would start a fresh load of about 0.25 s, so the
preset would not be in place at output sample 0.

**Input channels.** A stereo input is summed to mono, (L + R) / 2 (controller ruling 17), because
the firmware's mono input mode reads only the second word of each frame (audio-io.md).

**Skipped blocks.** If the firmware's audio callback does not run for a block (muted or audio
disabled; `audio::process_block_checked` returns `None`), the block is silent and mc-ref prints
`warning: the firmware's audio callback did not run for N of M blocks …` to stderr. No render
observed so far triggers it.

Tests:
- `preset_render_is_audible`: stderr says preset 20 loaded, and the output is wet, stereo audio.
- `no_midi_render_starts_with_preset_loaded_and_full_dry`: no `--midi`; preset 20 loaded and the
  output is the full-gain, inverted, 17-sample-late input from the start.
- `no_preroll_disables_preroll`.
- `stereo_is_summed_to_mono`; `render::tests::counts_blocks_without_callback`.

`mc-ref render --help` describes the power-up state:
- without `--midi`, the output is the dry signal at full gain from the start (the pre-roll
  waits out the 0.5 s dry fade-in; ~~fading in over the first 0.5 s~~ was the behaviour before
  the pre-roll was made unconditional);
- with `--no-engage`, the output is silent;
- an effect needs `cc:9=…` (Mix towards wet) and knob CCs, plus a `pc` for a preset other than
  the power-up preset 20. With the pre-roll, the preset is already loaded when the input starts;
- the input is summed to mono, the firmware inverts the output polarity, and the word -> jack
  mapping is CONFIDENCE low.

## 5. Wet path: first evidence

The effect's output was audible for the first time here. The setup:
- the effect engaged;
- `cc:9=127`;
- CCs 6, 7, 8, 10, 11 and 12 = 64;
- the preset loaded;
- a sustained 220 + 330 Hz tone as input.

Results over 1 s:

| Preset | Output |
|---|---|
| ARP A (pc 0) | stereo, not silent |
| INTERRUPT A (pc 4) | stereo, not silent |
| PATTERN A (pc 36) | stereo, not silent from the first block |
| MOSAIC A (pc 20) | silent for 0.5 s, then rising (it records before it plays) |

No ROM routine failed on these paths. Whether the wet output is correct (it has not been compared
with hardware) is Plan 3's job.

## 6. Open points

- **CCLK = 400 MHz** sets the 1 ms tick. CONFIDENCE medium.
- **Pots read 0.** There is no model of the IO Handler or ADC. Real power-up pot positions would
  change the initial knobs.
- **Not emulated:** SysEx, MIDI clock-driven tempo (0xF8 reaches FUN_080e106c → FUN_080DA01E(…,
  1)), the Control Events task (event group 0x08012108: footswitches and similar) and the UART TX
  task.
- **The power-up fade path** (why obj+0x170 does not fade to 0 at power-up, which forces the 2 s
  wait) was observed, not traced.

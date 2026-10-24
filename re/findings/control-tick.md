# Control tick, step clock, voice governor and host tempo (Plan 3 Task 13)

Port: `crates/mc-dsp/src/control/tick.rs` (`ControlClock`, `Clock`, `Governor`,
`LooperSpeedGlide`, `ReverbSequence`, `TickModules`, `PresetLayer`, `TickEvents`) and the engine
setter `GrainEngine::set_tempo_length` (`crates/mc-dsp/src/voice/setters.rs`). Proof:
`crates/mc-diff/tests/tick.rs`. Decoder: `decode_control_clock` in `crates/mc-diff/src/decode.rs`.
Background: `midi-input.md` §3 (the timer and the boot), `presets.md` (descriptors, the step
clock), `chain-pitch-mod.md` §5 (the depth step), `chain-lowpass.md` (the cutoff glide),
`chain-reverb.md` §2.7/§2.8 (the reverb's control-layer sequence and modulation rule),
`grain-engine.md` §8 (the governor's engine interface), `rom-routines.md` (u2f/f2i/f_ge).

app = the application object 0x0800CDBC; obj = the audio object 0x08004780; engine =
0x08006450; looper = 0x0800C480; `clock` = the sample clock 0x11B00968.

## 1. Where it is

| What | Code | Called from |
|---|---|---|
| sample clock | inline in the SPORT handler FUN_11A05A10 (case 0x80): `clock += 16; if clock > 86 400 000 { clock = 0; wrapped (0x11902FF8) = 1 }` | every block, before the audio callback |
| 1 ms timer callback | FUN_080E0BF0 | FreeRTOS "AutoReload" timer, period 1 tick (emulator: after a block whose clock is a multiple of 48) |
| tempo clock | FUN_080DA01E(app, period, kind) via the thunk 0x080DA384, kind 4 | the timer callback, every tick |
| mode tick (normal mode) | FUN_080DED5C(case) via FUN_080D5BFA(app, case) | the tempo clock: cases 1, 0, 2 (kind 4) or 1, 0, 3, 1 (other kinds) |
| tempo setter | FUN_080D7734(app, mode, period) | tempo clock (MIDI clock), mode enter (24000), tap tempo, tempo knob, preset load |
| subdivision setter | FUN_080DA472(app, sub, force) | Time knob (subdivision mode), preset load |
| step clock | FUN_080E06B4(preset object app+0x30C, phase) | mode tick case 0 |
| voice governor | inline in FUN_080DED5C, 0x080DEE86-0x080DF038 (+ 0x080DF1CC-0x080DF2EC) | every mode-tick call |
| depth step | same, 0x080DEF96-0x080DEFE2 + 0x080DF1CC-0x080DF270 (`DepthControl`, Task 8) | every mode-tick call |
| reverb modulation rule | same, 0x080DEE34-0x080DEE86 (`Reverb::follow_mod_depth`, Task 9) | every mode-tick call |
| reverb sequence | FUN_080D70DE(app) | every mode-tick call (first thing after the start-up checks) |
| reverb sequence state change | FUN_080DBEB4(app, state) | mode request FUN_080DC3B2, bypass FUN_080DC198 (3/5), engage FUN_080DBEEC (6), FUN_080DC2DA (3), start-up end (2) |
| reverb mode request | FUN_080DC3B2(app, mode) | Shift+Space / CC 20, preset load |
| cutoff glide | FUN_080DB28E(app) (`CutoffGlide`, Task 7) | mode tick case 2 |
| tempo sync of the engine | FUN_080E087C() | the preset apply callbacks only (every effect's apply, Task 14) |
| tempo-length setter | FUN_080BF0A8(engine, x) | FUN_080E087C, mode enter FUN_080DE74E |

## 2. Algorithm

### 2.1 The timer callback (FUN_080E0BF0)

If the handle matches and the callback pointer 0x11901960 and the enable byte 0x11901940 are set
(always, after the boot): `FUN_080DA01E(app, ·, 4)`; every 12th tick (counter 0x08012148,
0..11) `FUN_080D77DC()` (voice level meters for the display, 0x0800C95C..: UI, not ported).

**Tick rate.** 1 ms = 48 samples (`midi-input.md` §3). The emulator runs the callback after every
block whose clock (after the block's advance) is a multiple of 48: every third block, at the end
of the block (after the audio callback). On the pedal the timer's phase against the audio is
arbitrary; the port keeps the emulator's grid.

### 2.2 The tempo clock (FUN_080DA01E, internal clock)

Inputs: `kind` (4 = the timer tick; 2 = from the subdivision setter; 3 = tempo knob; 1 = MIDI
clock; 0 = tap). The function first services four pending one-shot requests (app+0x4734,
+0x4748, +0x4744, +0x760: preset save/copy/UI, gated on the audio object's fade having ended;
not ported) and stores `app+0x1C = clock`. Then by clock source app+0x3A4 (1 = internal, the
constructor's value; 0 = MIDI clock, entered by MIDI clock bytes, left after 3 s without them).
The plugin has no MIDI clock: **only the internal path is ported.**

```
if kind != 4: FUN_080D7734(app, kind, period)            (re-anchor, §2.3)
phase = i_mod(f2i(u2f(app+0x1C - origin) / pulse), 384)   (u2f of the 32-bit difference)
if phase != last_phase:
    beat = i_mod(i_div(phase, 24), 4)                     (byte app+0x40)
    if beat != last_beat and kind != 0:
        app+0x294 = app+0x290; app+0x290 = app+0x1C;
        app+0x28C = wrap(app+0x1C + app+0x298)            (beat timestamps for the looper; not ported)
        mode_tick(1)
    if phase != last_phase: mode_tick(0)
last_phase = phase; last_beat = beat (byte copy; beat itself is only rewritten when the phase changed)
if kind == 4: mode_tick(2); ticks (app+0x2EC) += 1
else:          mode_tick(3); mode_tick(1)
scaled_period (app+0x2F8) = u2f(period) * multiplier
scaled_period_ms (app+0x2FC) = scaled_period / 48
```

`phase` counts **clock pulses at 24 per beat** (MIDI-clock resolution) and wraps every 384 pulses
= 16 beats. The step clock and every tempo-driven effect derive from it.

Arithmetic as in the firmware: the difference is a 32-bit wrap, converted unsigned (u2f,
0x040218A0, RNE), divided in binary32, truncated with saturation (f2i, 0x04020FD8), C remainder
(i_mod). At the sample-clock wrap (every 30 minutes) the clock restarts at 0 while `origin` does
not: the difference becomes ~2^32, `phase` jumps and then advances in steps of the binary32
spacing at 2^32 (512 samples) until the next re-anchor. That is the firmware's behaviour and the
port reproduces it (test `tick_matches_firmware_across_the_clock_wrap`); see §7.

### 2.3 Tempo representation and the tempo setter (FUN_080D7734)

**The firmware's tempo is the beat period in samples**, an integer, app+0x2F0, valid
`0 < period < 0x2BF200` (2 880 000 samples, 60 s; anything else is ignored). From it:

| Field | Offset | Value |
|---|---|---|
| `period` | app+0x2F0 | samples per beat (u32) |
| `pulse` | app+0x48 | `u2f(period) / 24.0`, samples per clock pulse (binary32) |
| `pulse_samples` | app+0x44 | `period / 24` (unsigned, the 0xAAAAAAAB >> 36 division) |
| (copies) | app+0x298, +0x29C, +0x34 | `period`, `u2f(period)`, `period - 1` (MIDI clock / tap only; not ported) |
| `origin` | app+0x28 | sample clock at pulse 0 |

`FUN_080D7734(app, mode, period)`: if the period is valid, `period` is stored; mode 1 (MIDI
clock) then only runs mode_tick(3); otherwise the pulse fields are recomputed and the origin set
by mode: 0 = app+0x30 (tap's first tap), 2 = `app+0x1C` (restart the phase at 0 now), 3 =
`app+0x1C - phase · pulse_samples` (keep the current pulse; the knob path). Modes 2 and 3 are
the ones reachable without MIDI clock or tap.

**Power-on default.** The constructor calls FUN_080D7734(app, 2, 500); the normal-mode enter
FUN_080DE74E (first tick) calls it with **24 000**, i.e. **120 BPM**, `pulse = 1000.0` samples.
Nothing else sets it unless the user taps, turns the Time knob in tempo mode, sends MIDI clock or
loads a user preset with a saved tempo. The MOSAIC A fixture: `period 24000`, `pulse 1000.0`,
`origin 1488` (the boot's last subdivision set, §2.4), clock source 1 (internal).

BPM ↔ period: the tempo knob's table FUN_080D5EC2 computes `f2u(60000.0 / bpm · 48.0)`
(30-400 BPM, FUN_080D5F0C). Tap: intervals over 240 000 samples (5 s) restart the tap.

### 2.4 Subdivision (FUN_080DA472)

`FUN_080DA472(app, sub, force)`: `app+0x302 = sub`; if `sub != app+0x301` or `force == 1`:

```
multiplier (app+0x304) = MULTIPLIERS[sub]           (0x11901068: 4, 2, 1, 0.5, 0.25, 0.125)
divider   (app+0x30C) = DIVIDERS[sub]               (0x11900FB8: 96, 48, 24, 12, 6, 3)
app+0x3A0 = LED pattern for divider (FUN_080D5828; UI, not ported)
FUN_080DA01E(app, period, 2)                         → FUN_080D7734(app, 2, period): origin = now,
                                                       phase 0, mode ticks (1), 0, 3, 1
app+0x301 = sub
```

`sub` 0..5 = 1/4, 1/2, TAP, 2X, 4X, 8X. `multiplier` scales the beat period (1/4 = four beats per
step); `divider = 24 · multiplier` is the step length in clock pulses. Both tables are written by
a constructor (zero in the ELF image); read from the fixture's memory and re-expressed as
`4 / 2^sub` and `24 · 4 / 2^sub`. Every divider divides 384, so the step grid repeats every 16
beats.

So a subdivision change **restarts the phase** (and the step index, via case 0) at the moment of
the change. The plugin calls it when `ControlState::subdivision` changes (the Time knob).

### 2.5 The step clock (FUN_080E06B4, mode-tick case 0)

Preset object P = app+0x30C: `+0 divider`, byte `+4` descriptor index (0xFD = user preset, whose
descriptor is `*0x119017EC`), byte `+5` apply pending, `+8 step` (app+0x314).

```
if i_mod(phase, divider) == 0:
    step = i_mod(i_div(phase, divider), descriptor.steps)       (descriptor +0xC)
```

Because `phase < 384`, `step < 384 / divider`: at 1/4 a preset sees steps 0-3 only, at 1/2 0-7,
at TAP 0-15 (then `% steps`). Firmware behaviour, kept. Case 0 also sends MIDI clock out and
updates the tempo LED (not ported).

**The per-step callback is not called here.** A preset's apply registers its callback with
FUN_080D5660(app, app+0xB60, cb), which stores it at app+0xB60+0x2C = app+0xB8C, and the mode tick's case 2 calls it **every
tick** from FUN_080D6C96, with the onset-trigger flag of that tick and the detector output
app+0x2B8; the callback reads the step index app+0x314 itself. MOSAIC A's callback 0x8C048D82 =
`FUN_8C0498B0(variant 0, trigger)`. FUN_080D6C96 (pending apply via FUN_080E0734, the input-level
tracking, the onset detector 0x0800D078, the trigger hold-off generator app+0x4D8 and the
generator objects app+0x3A8/+0x3F4/+0x440/+0x48C/+0x614/+0x640, record_onset, the callback) is
**not ported in this task** (§6): the port gives it its place in the order (`PresetLayer::control_tick`).

### 2.6 The mode tick (FUN_080DED5C), per call

Every call runs the same preamble, then the case. A tick whose phase changed therefore runs the
preamble two or three times (cases 1, 0, 2), and so do the counters inside it (depth step, looper
glide): the port reproduces this.

```
(start-up: first call enters normal mode, FUN_080DE74E + MOSAIC A's apply; MIDI-clock timeout)    not ported
FUN_080D70DE(app)                                  reverb sequence, §2.8
if wrapped (0x11902FF8):
    if hold (app+0x58) == 0: engine request_clear_trigger_times, request_clear_onsets;
                             the five launchers (engine+0x5C40, 0x70 bytes each) zeroed
    wrapped = 0; (UI timers 0x0800D05C, FUN_080C67B2, 0x0800BDA4/A8: not ported)
pending preset load (app+0x324 != 0x472 ...) → FUN_080DD626                     Task 14/15 (PresetLayer::pending_load)
(app+0x6A4 20 s timer: UI)                                                        not ported
reverb.follow_mod_depth(applied depth, reverb mode)                              §2.8 of chain-reverb.md
governor, §2.7 (including the depth step and the looper-speed glide)
(start-up flag 0x0800D0F2 path; app+0x4708 tempo-LED timer)                      not ported
case 0: step clock §2.5
case 1: looper beat sync (0x118026C8)                                             Plan 6, not ported
case 2: pot scan (every 11), LEDs, footswitches FUN_080D66C0                      not ported (the plugin has no pots/footswitches)
        FUN_080D6C96                                                              PresetLayer::control_tick (§2.5)
        cutoff glide FUN_080DB28E(app)                                            CutoffGlide::tick(knob target app+0x4760, global filter)
case 3: if engine+0x5E74: engine delay FUN_11A06982(engine+0x5E78, f2u(u2f(period)·mult) ×2)
        tap history 0x11901450; generator app+0x640 FUN_080C0E48(·, clock, ·, f2u(scaled_period))   not ported (§6)
```

### 2.7 The voice governor

Load score `load` (0x0800D44C, i32), maximum voice index `max_index` (0x0800D450, written by the
preset applies: 10 for MOSAIC, 11 for most others). `budget` is engine+0x190 (= 0x080065E0),
`active` engine+0x5FD4 (counted by the last engine process). Comparisons signed.

```
load = 0
if looper.speed == speed_target (f_eq; target = app+0x4798, the looper speed knob) and not start-up:
    if bits(looper.speed) != 1.0 and looper recording flag (0x0800C7AD) and load < 4: load += 4
else:
    load += 4
    if active <= budget:                                      (looper speed glide, 0x0800D58C)
        v = glide
        if v < target:   v = v · 1.0025 + 0.0001; if target < v: v = target
        elif target < v: v = 0.9975 · v - 0.0001; if v < target: v = target
        glide = v; glide_ticks (0x11802DA8) += 1
        if glide_ticks == 2: looper.speed = v (FUN_11A0871C); looper filter cutoff from the
                             looper (FUN_11A08D90 → FUN_11A078A8(looper+0x3E8)); glide_ticks = 0
if looper mode (app+0x67C) == 2 and 0x0800C7AD: load += 3
if 1800.0 >= scaled_period (f_ge, 0x040217D0):  load += 2          (fast steps: ≤ 37.5 ms)
if applied depth != depth target (f_eq) or start-up:
    load += 1; DepthControl step (chain-pitch-mod.md §5) with under_budget = active < budget
load += 2; if any of 0x0800C7AD/AE/AF: load += 2                  (looper record/play/overdub)
load = min(load, 8)
budget = min(13 - load, max_index + 1)
```

Constants (binary32): 1.0025 = 0x3F8051EC, 0.9975 = 0x3F7F5C29, 0.0001 = 0x38D1B717, 1800 =
0x44E10000. Looper speed: the looper stores it as a 40-bit accumulator (FUN_11A0871C,
f_to_40bit) and reads it back with FUN_11A0873A (exact for the speeds the knob produces,
0.25..4, and 0 for 0); the port keeps it as a binary32 (`LooperSpeedGlide::speed`, power-on 1.0
from the constructor, glide 1.0). The looper's own update (speed and filter cutoff every second
glide tick) belongs to the looper (Plan 6) and is not ported; the glide value, its counter and
its load term are. The looper flags are inputs (`LooperFlags`, all clear until Plan 6).

With nothing moving: `load = 2`, budget `min(11, max_index + 1)`: MOSAIC A 11 (the fixture).
A Mod-depth change adds 1 until applied (≥ 10 mode-tick calls); a looper-speed change adds 4
until the looper reaches the target; a step shorter than 37.5 ms adds 2.

### 2.8 Reverb sequence (FUN_080D70DE, R12)

State app+0x33C (`state`), copy app+0x340 (`prev`); sub-state app+0x24C (`phase`, 0x0800D008),
timestamp app+0x250 (`since`, 0x0800D00C); requested mode app+0x4B1C (float 0..3); trails step
app+0x670 (5.2083333e-6 = 0x36AEC33E = 1/192000 in binary32, constructor). Reverb flags (`Reverb`): `fading_out`
obj+0x229, `fade_in_pending` obj+0x22A, `faded_in` obj+0x230. `elapsed(t)` = `clock - t` wrapped
into [0, 86 400 000). Steps: 0.01 = 0x3C23D70A, 0.05 = 0x3D4CCCCD, 0.025 = 0x3CCCCCCD.

```
prev = state
state 0: if !faded_in: fade_out(0.01)
state 1: if !faded_in: fade_in(0.05)
state 2: if not start-up and clock > 48000:
           if phase == 1: fading_out = 1
           elif phase == 2 and elapsed(since) > 4000: phase = 0; fade_in_pending = 1; since = clock
           if !fading_out:
               if fade_in_pending and elapsed(since) > 12000:
                   fade_in(0.025); if faded_in: state = prev = 1
           else:
               fade_out(0.01)
               if !fading_out: since = clock; phase = 2; faded_in = 0; set_mode(requested)
state 3: fade_out(0.05); if faded_in: state = prev = 0
state 4: fade_in(0.01);  if faded_in: state = prev = 1
state 5: fade_out(trails step); if faded_in: state = prev = 0
state 6: fade_in(0.01);  if faded_in: state = prev = 1
```

`set_state(s)` (FUN_080DBEB4): `if state != 2 and s == 2: phase = 1`; `state = s`; `if s != prev:
faded_in = 0`. `request_mode(m)` (FUN_080DC3B2): the mode clamped to 0..3 (a negative one to 0);
if it differs from the requested mode it is stored, and if start-up is over and `clock > 48000`:
`phase = 1` and `set_state(2)` (the LED and the copy app+0x4780 are not ported). Power-on:
`state = 0`, requested 2.0, phase 0, trails step as above.

So a mode change fades the reverb out at 0.01 per mode-tick call, switches mode (the gain block
then cross-fades the room size), waits 4000 samples, sets `fade_in_pending`, waits 12000 more,
then fades in at 0.025 per call until complete, and finally state 1. The bypass handlers (Task 15)
call `set_state(3)`/`(5)` and engage `(6)`.

### 2.9 Tempo sync of the engine (FUN_080E087C) and the tempo-length setter (FUN_080BF0A8)

```
FUN_11A01742(looper); FUN_11A01742(engine)          (byte +0x20 = 1: "enable" requests that the
                                                     main process FUN_11A01714 turns into +0x3D = 1;
                                                     Task 15, not ported here)
x = pulse · 24.0 · multiplier                        (binary32, in that order)
engine.set_tempo_length(x)                           FUN_080BF0A8
engine.set_interval_all(f2i(u2f(period) · multiplier))   FUN_080BB440 (Task 12)
```

FUN_080BF0A8(engine, x): if `x >= 393216.0` (f_ge): halve until `|x| < 393216` (bit test on the
magnitude, NaN stops, +inf would never stop); then engine+0x5FDC.. = `x/32, x/16, x/8, x/4, x/2`,
+0x5FF0 = `x`, +0x5FF4 = `x·2`, +0x5FF8 = `x·4`, +0x1A0 (`random_len_max`) = `x`; then the
length resync FUN_080BF058 (Task 12 `resync_lengths`). With `x < 393216`, `x·4 < 0x180000`, the
record buffer.

**Only preset applies call it**: a tempo or subdivision change does not resync the grain lengths
until the next apply (presets may read the tempo in their step code).

## 3. State (field map) and power-on

| Port (`ControlClock`) | Firmware | Type | Power-on (`new()`) |
|---|---|---|---|
| `clock.sample_clock` | 0x11B00968 | u32 | 0 |
| `clock.wrapped` | 0x11902FF8 | flag | 0 |
| `clock.clock_at_tick` | app+0x1C | u32 | 0 |
| `clock.origin` | app+0x28 | u32 (wrapping) | 0 |
| `clock.period` | app+0x2F0 | u32 | 24 000 |
| `clock.pulse_samples` | app+0x44 | u32 | 1000 |
| `clock.pulse` | app+0x48 | f32 | 1000.0 |
| `clock.phase`, `last_phase` | app+0x38, +0x3C | i32 | 0, 0 |
| `clock.beat`, `last_beat` | bytes app+0x40, +0x41 | u8 | 0, 0 |
| `clock.ticks` | app+0x2EC | u32 | 0 |
| `clock.scaled_period`, `scaled_period_ms` | app+0x2F8, +0x2FC | f32 | 24000.0, 500.0 |
| `clock.subdivision` | app+0x301 (applied; +0x302 the requested copy) | Option<u8> | None (applied by the first `begin_block`) |
| `clock.multiplier` | app+0x304 | f32 | 1.0 |
| `clock.divider` | app+0x30C | i32 | 24 |
| `clock.steps` | descriptor +0xC | i32 | 1 (the preset program sets it) |
| `clock.step` | app+0x314 | i32 | 0 |
| `governor.load` | 0x0800D44C | i32 | 0 |
| `governor.max_index` | 0x0800D450 | i32 | 11 |
| `looper_glide.value`, `.ticks`, `.speed` | 0x0800D58C, 0x11802DA8, looper+0x214 | f32, i32, f32 | 1.0, 0, 1.0 |
| `looper` (`LooperFlags`) | 0x0800C7AD/AE/AF, app+0x67C | inputs | clear, 0 |
| `depth` (`DepthControl`) | app+0x4B24, 0x11802DB0 | | 0.0, 0 |
| `cutoff` (`CutoffGlide`) | app+0x475C, 0x080120A8 | | 1.2, 0 |
| `reverb` (`ReverbSequence`) | app+0x33C, +0x340, +0x24C, +0x250, +0x4B1C, +0x670 | | 0, 0, 0, 0, 2, 5.2083333e-6 |
| `hold` | app+0x58 | flag | 0 (Plan 4) |

Not modelled: the start-up flag 0x0800D0F2 (1 only during the boot; 0 in every fixture and in the
plugin), the clock source (always internal), the MIDI-clock/tap fields, the UI timers and LEDs.

## 4. Order of one block (what `ControlClock` does)

Firmware, per block: [MIDI handler between blocks: knob/CC changes] → SPORT: clock += 16 → audio
callback (reads `clock`) → if `clock % 48 == 0`: timer tick (end of the block). The port:

- `begin_block(sub, m, layer) -> clock`: a subdivision change (§2.4, with its mode ticks), then
  the clock advance; returns the clock the block's audio uses;
- `block(m, layer) -> TickEvents`: after the audio, the timer tick if due (§2.1, §2.2, §2.6).

`TickEvents { tick, step, budget }`: whether the tick ran, the step index if it differs from the
last one reported, and the engine's voice budget after the block.

## 5. Host tempo and transport (ours, not firmware)

The plugin replaces tap tempo / MIDI clock with the host. Its effect is confined to the
firmware's tempo representation (`period`, `pulse_samples`, `pulse`, `origin`) :

- **`set_tempo_bpm(bpm)`**: `bpm` clamped to **20..300 BPM**, `period = round(2 880 000 / bpm)`
  (120 → 24 000 exactly, the firmware default; 20 → 144 000; 300 → 9600). If the period changes:
  the pulse fields as FUN_080D7734 computes them, and the origin moved so that the **fractional**
  pulse position at `clock_at_tick` is kept (`origin = clock_at_tick - round(pos · pulse_new)`,
  `pos` = the position in pulses under the old tempo, reduced modulo 384). The firmware's mode 3
  keeps only the whole pulse (`phase · pulse_samples` with the truncated `period / 24`), which
  steps the phase back by one when the period is not a multiple of 24; the host can change the
  tempo every block, so the port does not use it. The grain lengths are not resynced (§2.9), as
  with a tap on the pedal.
  - Why 20..300: 300 BPM is the fastest tempo at which the shortest engine-facing length (8X:
    `period / 8`) stays at the length draw's 1200-sample floor (300 → 1200); 20 BPM at 1/4 gives
    576 000 samples (the sync halves it below 393 216). The pedal's tempo knob spans 30-400 BPM
    and tap reaches 12 BPM; host tempos outside 20..300 are clamped.
- **`align_to_beat(beat)`** (`beat` = host quarter-note position of the next block's first
  sample): `p = (24 · beat) mod 384` pulses (16 beats; beat 0 → pulse 0, step 0) and `origin =
  sample_clock - round(p · pulse)`. Nothing else changes: the 1 ms grid keeps the emulator's
  phase and the step index is not rewritten (it follows at the next step boundary).
- **`follow_host(tempo_bpm, beat, playing)`: what the engine calls, every block, before
  `begin_block`, with `BlockContext.tempo_bpm / beat / playing`.** It sets the tempo and, while
  playing, re-anchors with `align_to_beat(beat)` **every block**. This is needed because the
  period is a whole number of samples. At 140 BPM, for example, the period is 20 571 against the
  host's 20 571.43, so a free-running phase gains up to 0.5 sample per beat: 16 samples after
  about 37 beats and some 300 samples after 5 minutes. Nothing in the plugin would notice: the
  transport clock's `jumped` compares the host with its own f64 prediction, not with this phase.
  Re-anchored every block, the phase error stays below one sample (the anchor's rounding plus
  16 samples of the period's relative error). Stopped (`playing` false), the clock runs on
  freely at the last tempo (spec). `BlockContext.jumped` needs no separate handling.
- **The lock's bound.** A step change happens at the first 1 ms tick at or after the host step
  boundary, within the anchor's rounding: from less than 1 sample early to less than 48 + 1
  samples late. Ticks come every 48 samples, so a step can land up to 2 blocks after the block
  holding its boundary. That granularity is the firmware's control rate. Re-phasing the tick
  grid would change the timing of everything the tick drives, which is not tempo
  representation, so it is not done. When the boundaries fall on block starts on the default
  grid (120 BPM aligned at a block start), the change lands within one block.
- **The sample-clock wrap.** Once `follow_host` has run (`Clock::host_driven`), the 30-minute
  wrap shifts `origin` and `clock_at_tick` with the clock, so `clock - origin` is unchanged and
  the firmware's phase glitch (§2.2) does not happen. Without the host, as in the parity tests,
  the firmware's behaviour is kept.
- Firmware parity holds while the tempo is the default (120 BPM) and `align_to_beat` has not been
  called (the firmware's own origin).

## 6. Not ported here (hand-offs)

- **FUN_080D6C96** (mode-tick case 2): pending apply (FUN_080E0734 → descriptor +8), input-level
  tracking (app+0x74/+0x78/+0x2AC/+0xE0..+0x118, from the audio-side level DAT_08004ED8), the float
  onset detector 0x0800D078 (FUN_080C0C68, output app+0x2B8), the trigger hold-off generator
  app+0x4D8 (FUN_080C06D0/FUN_080C0428/FUN_080C0632), five more generator objects (FUN_080C06D0 at
  app+0x3A8/+0x3F4/+0x440/+0x48C, FUN_080C0F58 at +0x614/+0x640), `record_onset`, and the
  **per-tick call of the preset's callback with the trigger flag**. The MOSAIC step code reads the
  trigger (FUN_8C0498B0's second argument), so MOSAIC parity in Tasks 14/15 needs it. The port
  calls `PresetLayer::control_tick` at its place; Task 14 (or a dedicated task) implements it.
- Pending preset load FUN_080DD626 in the preamble: `PresetLayer::pending_load` at its place
  (Tasks 14/15 own the preset change).
- Mode-tick case 3's engine-delay sync (only when engine+0x5E74 is set: 0 in MOSAIC) and its
  generator app+0x640; case 1 (looper sync); the looper's speed/cutoff update; the start-up path.
- FUN_080E087C's enable requests (Task 15, with FUN_11A01714 in the main process).

## 7. Risks

- **Sample-clock wrap** (30 min): reproduced only while the clock is not host-driven (parity);
  with `follow_host` the wrap keeps the phase (§5).
- The timer's phase against the audio is the emulator's choice (`midi-input.md` §3).

## 8. Proof

`cargo test -p mc-diff --release --test tick` (fixture `mosaic-a`), 10 tests. The sequence tests
run the firmware block by block and stop each block at the audio callback's return (before the
timer tick). The modules the tick touches (engine, gains, reverb, the global pitch modulation
and filter, the knob targets) are decoded from that state, the Rust tick runs on them, and the
result is compared with the firmware after the tick: the whole `ControlClock` (decoded with
`decode_control_clock`), the gains, the reverb (fades, flags, filters, gains, modulation, and the
whole struct), both pitch modulations, the filter, the Mod depth target, and the engine's budget
and requests. The `ControlClock` and the engine's voice budget are decoded once from the start
state and then **carried in Rust** through the whole run (the budget is also checked against
the firmware before every tick). Control changes go through MIDI in the firmware and through the
matching entry in Rust between the same two blocks (`begin_block`'s subdivision,
`request_reverb_mode`, `set_reverb_state`, the knob targets); after a change the state is
compared again at the audio callback's entry. Input: noise, 200 blocks on / 200 off.

- `tick_sequence_matches_firmware`: 3000 blocks of MOSAIC A as built (1/4, 120 BPM): the
  per-block (tick ran, step, budget) sequence equals the firmware's (`app+0x314`,
  `DAT_080065E0`), 1000 ticks, a step change, budget 11 throughout; plus the full comparison above.
- `tick_matches_firmware_through_control_changes`: 4200 blocks with Time → TAP, Mod depth CC 19
  = 100 (load 3 until applied), Looper speed CC 17 = 127 (load 6 while gliding), reverb mode CC 20
  = 0 (states 2 → 1 through the whole fade out / mode change / wait / fade in), Time → 8X, bypass
  (state 3 or 5) and engage (6), Time → 1/2.
- `tick_matches_firmware_at_a_fast_tempo`: period 9600 (300 BPM) set with the firmware's
  FUN_080D7734, then 8X (step period 1200 ≤ 1800: load 4, budget 9) and 2X; 900 blocks.
- `tick_matches_firmware_across_the_clock_wrap`: the clock 720 blocks before the wrap and a reverb
  mode change at the start; with the preset's per-tick callback pointer cleared (it launches
  grains) the launchers are compared too. Covers the wrap's requests and launcher reset, the
  phase glitch (§2.2), the sequence's one-second start condition after the wrap and its wrapped
  elapsed times; 5600 blocks.
- `set_tempo_length_matches_firmware`: FUN_080BF0A8 by `Machine::call` for 146 lengths (around
  the halving limit, the clock's extremes, 1e9, 3e38, NaN, and 128 values up to 600 000) with six
  voices tempo-synced to divisions 0-5: every engine field. Lengths ≤ 0 are left out: a synced
  voice's length setter FUN_080B8616 doubles a short length until 1200, which never ends for 0
  or a negative length (the emulator ran out of budget; the clock never produces one).
- `sync_engine_matches_firmware`: FUN_080E087C at 20, 120 and 300 BPM × the 6 subdivisions:
  every engine field.
- `tempo_extremes_stay_in_firmware_ranges` (Rust only): 20 BPM, 300 BPM and 60 → 240 BPM at every
  subdivision, about 180 000 blocks: the tempo sync's length, `random_len_max`, the interval and the
  step period within [1200, 0x180000], `4x` within 0x180000, the step below the step count.
- `host_lock_holds_at_non_integer_tempos` (Rust only): `follow_host` every block at 140, 97.3
  and 173 BPM, TAP and 8X, 520 beats from beat 0.37. Every step change comes at the first tick
  at or after its host boundary (−1..49 samples), carries the host's step, and no boundary is
  missed. Aligning only once instead fails at 140 BPM within 16 beats.
- `host_lock_holds_across_the_clock_wrap` (Rust only): the same check at 140 BPM across the wrap,
  for 24 start beats × TAP and 8X. Without the wrap shift it fails: the jumped phase lands on a
  step boundary.
- `beat_alignment_puts_steps_on_grid` (Rust only): 120 BPM, TAP, `align_to_beat(0)` at blocks 0,
  1, 2 and 1001: 20 step changes in 20 beats, each within one block of its beat, counting 1, 2, ...
  modulo 8.

Unit tests in `mc-dsp`: the subdivision tables, the host-tempo periods, the wrapped elapsed time,
the clock wrap, the halving (`voice::setters`).

Mutations (each made a test fail): the looper glide's 1.0025 → 1.0026; i2f instead of u2f for the
phase difference (fails across the wrap); the governor once per tick instead of once per
mode-tick call; the fast-step threshold; the fade-in wait 12000 → 12048; no launcher reset at the
wrap; no case-1 call on a beat change. Equivalent (survives): recomputing the beat byte when the
phase did not change.

## 9. Notes for Tasks 14 and 15

- Per block: `follow_host(ctx.tempo_bpm, ctx.beat, ctx.playing)`, then `begin_block(sub, …)`
  before the audio (use the clock it returns), then `block(…)` after it. `TickModules` lends the modules; `PresetLayer` is the preset program's
  hook (both methods default to nothing).
- `KnobTargets::looper_speed` must hold the firmware's app+0x4798 (power-on 1.0): a 0.0 (the
  struct's `Default`) makes the governor glide the looper speed to 0, costing 4 voices meanwhile.
- `set_steps` with the program's step count on every preset load; `Governor::max_index` is what
  the apply writes to 0x0800D450 (MOSAIC: 10).
- `request_reverb_mode` when `KnobTargets::reverb_mode` changes; `set_reverb_state` from the
  bypass (3, or 5 with trails) and engage (6) handlers.
- `sync_engine` from each preset apply (FUN_080E087C).
- The per-tick preset callback with its onset trigger (FUN_080D6C96, §6) is not ported yet.

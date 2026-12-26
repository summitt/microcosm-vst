# STRUM A–D (presets 32–35): first static reading

Status: **first static reading, not emulator-checked, nothing ported.** Read from Ghidra's C
(`re/tools/fn.sh`) and, for every call whose arguments matter, from the instructions
(`re/ghidra_export/asm.tsv`). Items marked *(guess)* are interpretations; items marked
*(literal)* are what the code does even though it looks odd.

Names: app = 0x0800CDBC, engine = 0x08006450, obj = 0x08004780, `clock` = 0x11B00968,
`onset_clock` = 0x8C0001D4 (MOSAIC's `hold_clock`), `period` = app+0x2F0 (samples per beat, int),
`sp` = app+0x2F8 (scaled period, samples, float), `ms` = app+0x2FC (`sp / 48`), `shape` =
app+0x60 (window code from the Shape knob, FUN_080D57F8), `hold` = byte app+0x58 (FUN_080D5818),
`reverse` = byte app+0x47D0 (0x0801158C), `mix` = obj+0x10 (FUN_11A01A26), `space` = obj+0x118C
(0x0800590C), `act` / `rep` = Activity / Repeats knob values (`*(0x080040FC)+8`,
`*(0x08004104)+8`), `kc(n, x)` = FUN_080E2B04 = `min(f2i((n-1)·x + 0.5), n-1)`,
`rand(lo, hi)` = FUN_080E2D58, `elapsed(c, t)` = `c - t` wrapped once into 0..86 400 000.
`budget` = engine+0x190 (governor: `min(max_voice_index + 1, 13 - load)`).

## 1. Entry points and STRUM-specific code

The descriptor's `cbA` callbacks (0x8C04FCF4, 0x8C05044C, 0x8C051178, 0x8C051B34) are **empty**
(`LINK 0; UNLINK; RTS`). The real per-tick code is the function each apply registers with
FUN_080D5660 (app+0xB8C), called every 1 ms tick by FUN_080D6C96 with `(trigger, app+0x2B8)`.

| Preset | Apply | Per-tick step (registered) | Other |
|---|---|---|---|
| A | 0x8C04FCFE–0x8C04FEE6 | FUN_8C04FEE8 (–0x8C05044A) | |
| B | 0x8C0505AA–0x8C050724 | FUN_8C050726 (–0x8C0510F2) | FUN_8C050456 (–0x8C0505A8): finish and start one voice |
| C | 0x8C051182–0x8C0512DA | FUN_8C0512DC (–0x8C051AAE) | |
| D | 0x8C051B3E–0x8C051C10 | FUN_8C051C12 (–0x8C0527F2) | |

Shared helpers (0x8C05285C–0x8C052F42):

| Address | What |
|---|---|
| FUN_8C052DB2(rep) | window: `window_ms = powf(0.5, (1 - rep)·8)·24200 + 800` (894.5 ms at rep 0, 25 000 ms at rep 1); `window = window_ms·48`; `set_onset_window(f2u(window))`. Called by A, B, D. C computes the same inline with 23800 and 1200. |
| FUN_8C052E5A() | `recency = 1 - (clock < onset_clock + f2u(window) ? frac : 1.0)`, negative → 0, where `frac` = FUN_080E2C46(onset_clock, f2u(window)) = elapsed / window. So 1.0 at an onset, falling linearly to 0 at `window` after it. Called by all four. |
| FUN_8C052920() | voice-gain pass, every 2nd call (A and C only), §3. |
| FUN_8C052AAE() | **no caller found** (no xref). A per-voice cutoff glide (cutoff[12] at 0x8C00022C toward 0x8C052EEC, chosen by `shape`: 0 → 1.0; 1 → 0.65 + 0.35·(1 − t); 2 → 0.65 + 0.35·triangle(t); 3 → t; t = elapsed(onset_clock)/min(window/4, 96000)), every 2 calls, ±15 %. Dead code as far as the cross references show. |
| FUN_8C05285C() | **no caller found** (one data reference). Writes three UI floats at app+0x7DC (0x0800D598). |

`0x8C052EF0` is written every tick with a per-preset constant (A 0.5, B 0.33, C 0.6, D 0.5) and
never read (only writers in the cross references).

## 2. Engine calls STRUM uses that the other notes do not cover

| Address | Meaning |
|---|---|
| **FUN_080BDDAE** | simple launcher, 13 arguments, A and C. See §2.1. |
| **FUN_080BE104** | launcher that sets a voice up but does **not** start it; returns 1 if it did; B. See §2.2. (Ghidra's C for it is right; the "start at once" tail belongs to a third launcher at 0x080BDF48 that STRUM does not call.) |
| FUN_080BB06A(engine) | first voice (0..11) with `active == 0` and state 4 if `count_active() < budget`, else 0x472. |
| FUN_080BB0CE(engine, first, end) | the same over `first..end` (already described in grain-engine.md §6.3 step 5). |
| FUN_080BB144(engine, i) | voice i idle? (C calls it for all voices and ignores the result.) |
| FUN_080B7BCA(engine, lo, hi, on) | every voice: `len_min` (+0x350) = lo, `len_max` (+0x354) = hi, `random_len_range` (+0x34E) = on → grain length `rand(lo, hi)` at each trigger. |
| FUN_080BC0A4(engine, x) | every voice `random_lag` (+0x1EC) = x → `lag = rand(0, lag_req)` at each trigger. |
| FUN_080BC10C(engine, m) | every voice `onset_mode` (+0x334) = m. |
| FUN_080BC03C(engine, x) / FUN_080BC018(engine, i, x) | `onset_follow` (+0x32C) for all / voice i. |
| FUN_080B7FD0(voice, n) | `onset_offset` (+0x330) = n. |
| FUN_080BB422(engine, i, x) | voice i interval maximum (FUN_080B8784, by `interval_mode`; mode 0: `x`; mode 4: 0). |
| FUN_080BB1AE(engine, i, n) | voice i length request = n through the length helper FUN_080B8616 (floor 1200). |
| FUN_080BB696(engine, i, n) | voice i `lag_req` (+0x1EE) = n. |
| FUN_080BC288(engine, i, w) | voice i `window_req` (+0x428) = w. |
| FUN_080BC340(engine, i) | voice i gain (+0x358) as float. |
| FUN_080BA2F0(voice) | start: state = 0 if `count_active() < budget - 1`. |
| FUN_080B81B0(voice) | `releasing` (+0x434) = 1. |
| FUN_080CC040(engine) | `budget`. |
| FUN_080E2C46(t, n) | `e = elapsed(clock, t)`; `e > n` → 1.0; else `t <= clock` → `e / n`; else 0.0. |
| FUN_080C0D90(lfo, beats, samples) | LFO +0x28 = beats, rate (+8) = `1 / ((samples / beats) / 48)` per tick; phase kept. |
| FUN_080C0E48(lfo, clock, beats, samples) | the same and phase (+0xC) = 0, byte +4 = 1 (`Lfo::set_period`). |
| FUN_080C0BCA(det, x) | detector byte +0x14 = x. |
| FUN_080C12DC(mode, x) | envelope shape function (only in the uncalled FUN_8C052AAE). |
| FUN_080C96D2, FUN_080C65D6, ring buffer *(0x08004120), 0x0800D5F8..0x0800D600 | UI meters / LEDs; not described. |

The LFO is the generator at app+0x640 (0x0800D3FC; out = app+0x65C = 0x0800D418), ticked by
FUN_080D6C96 before the callback. STRUM uses mode 1: `phase += rate; out = (1 - phase)·depth;
phase >= 1 → 0`, i.e. a **falling ramp 1 → 0** that restarts every `samples / beats` samples.

### 2.1 FUN_080BDDAE(engine, window, first, end, len, onset_offset, mult, (unused 0.65), launcher, no_start, follow, keep_interval, forced)

Launcher state `L` (0x70 bytes at engine+0x5C40 + 0x70k): +0 count, +4 last_time, +8 start_time,
+0xC interval, byte +0x10 due, +0x14 last voice.
1. `count == 0` → `count = end`, `start_time = clock`.
2. `interval = f2u(mult·len)`; `due = interval < elapsed(clock, last_time)` (unsigned); `forced` → due.
3. `v` = first idle voice in `first..end` (needs `count_active() < budget`).
4. Not due or no voice → return 0. Else voice v: trigger mode 1 (one grain, then idle); if
   `keep_interval == 0`: interval mode 4 and interval maximum 0; `follow`: onset follow on,
   onset mode 0, `onset_offset` (so the grain starts at the onset `onset_offset` back; 1 = the
   latest), else follow off; `window_req = window`; length `f2u(len)`; `lag_req` = (voice byte
   +0x378 ≠ 0), which is 0 as far as I can see (only the constructor writes it) → the grain
   plays once; voice gain 1.0; if `cleared_time < clock`, `count_active() < budget - 1` and
   `no_start == 0`: start. `last_time = clock`, `L.voice = v`, `count -= 1`; return 1.

With `no_start` the voice is configured and left idle, so nothing sounds for that launch
*(literal)*.

### 2.2 FUN_080BE104(engine, window, first, end, len, onset, mult, gain, launcher, (unused), follow, keep_interval, lag, forced)

Steps 1–3 as above (byte L+0x3C = launched flag). On a launch: trigger mode 1; interval mode 4 /
interval 0 unless `keep_interval`; follow with `onset == 1` → onset mode 0, offset 1 (else mode
5 at fixed start `onset`); pan 0.5 (FUN_080B8898; the trigger recomputes the pan by pan mode
afterwards *(guess)*); `window_req`; length `f2u(len)`; voice gain only if `gain < 1.0`;
`lag_req = lag`; `last_time = clock`, `L.voice = v`, `count -= 1`. **Does not start the voice.**

## 3. What all four share

- Grains are always read from the record buffer **at the latest onset** (onset follow, mode 0):
  `read_start = onset position − 16 − interval` (voice-trigger.md §2 steps 18–20). If that onset
  slot has expired (older than `window`), the trigger falls back to the write position
  (`start = write_pos`, `interval += len`: the last `len + interval` samples, a live echo).
- Speed: nobody but D touches the speed mode → 1.0× after `reset_defaults`. Direction: every
  tick `set_direction_all(reverse == 1)` (the Reverse switch).
- Pan: `reset_defaults` leaves pan mode 3 (voices alternate left/right of centre, wider with
  the voice index) and `pan_centred` 0. STRUM never changes it.
- Trigger mode 1: a grain plays `lag + 1` times and the voice goes idle.
- **Repeats** = how long an onset stays usable: `window` from FUN_8C052DB2 (0.89 s … 25 s,
  exponential). **Shape** = the grain window code, passed straight through as `window_req`.
  **Time / subdivision and tempo** enter through `sp`, `ms`, `period` (below). **Filter** and
  **Space** are the global chain's; STRUM itself reads `space` only in D's delay level.
  `mix` (the Mix law input) switches the onset detector's attack and, in A and C, mutes the
  launch on the onset tick.
- On a trigger (an onset from FUN_080D6C96): `onset_clock = clock`.
- **Timed onsets**: when the step counter `next_step(trigger, n, 1.0)` (FUN_080D7490; one step =
  `sp` samples) moves while the level is still above the threshold (byte app+0xA5) and the menu
  flag app+0x4B3C is 0, and more than `step_period()` (FUN_080DBDD6: A, B 4 beats because their
  applies set `step_mult` = 4.0; C, D 1 beat) has passed since the last onset, the code asks for
  a new onset (FUN_080D6308 `timed_onset`), so a held note is re-sampled. Details per preset.
- The detector calls (FUN_080C0BE8 / 0C28 / 0BCA on app+0x2BC) only shape app+0x2B8, which is a
  meter value (and D's LED source); they do not change when onsets fire *(guess: from
  preset-mosaic.md §3, the trigger uses the normalised level, not the detector)*.

**Voice-gain pass FUN_8C052920** (A and C; every 2nd tick): for each voice i:
`if !hold: target[i] = recency`; if i is the last voice launched by launcher 0 or launcher 1:
`target[i] = 1.0`; `g` = the voice's gain, glided toward `target[i]` (up `1.1 g + 0.0001`, down
`0.9 g − 0.0001`, clamped at the target); `set_voice_gain(i, g)`. So the two newest grains are
at full gain and every older one follows the onset's recency (linear fade to silence over
`window`); with Hold on the targets freeze.

## 4. STRUM A

**Apply (0x8C04FCFE):** `reset_defaults`; max voice index 10; `step_mult` = 4.0; every voice
`releasing = 1`; trigger mode 1, interval mode 4, interval 0; LFO mode 1, depth 1.0,
`set_period(beats = 0.125·kc(12, 1 − act) + 0.25, samples = f2u(ms))` (phase reset; the rate is
replaced on the first tick); every voice `set_level(0.8)`; `tempo_free` = 1; detector attack
2.0; the audio object's two band filters obj+0x1700 (engine input) and obj+0x173C (engine
output) **un-bypassed** with `set_cutoffs(hp 0.3, lp 0.95)`; the delay's filter
`set_cutoffs(0.4, 0.7)` (the delay itself stays off); register; `sync_engine`.

**Every tick (FUN_8C04FEE8):**
```
set_direction_all(reverse); set_onset_lag(0); window from Repeats (FUN_8C052DB2)
if trigger: onset_clock = clock
step = next_step(trigger, 4, 1.0)
if step changed: if onset_flag and menu == 0 and step_period() < elapsed(clock, onset_clock)
                    and timed_onset(): onset_clock = clock
x = 1 − 0.0625·kc(14, act)                 # 1.0 at act 0 … 0.1875 at act 1
lfo: mode 1, FUN_080C0D90(lfo, x, f2u(sp)), depth 1    # ramp 1→0 every sp / x samples
l = lfo.out
len = max(min(sp, period), period·0.25)
no_start = (0.1 < mix) and trigger
r0 = FUN_080BDDAE(engine, shape, 0, 12, len,   1, l,     0.65, launcher 0, no_start, 1, 0, trigger)
r1 = FUN_080BDDAE(engine, shape, 0, 12, 2·len, 1, 1 − l, 0.65, launcher 1, no_start, 1, 0, trigger)
recency (FUN_8C052E5A); voice-gain pass (FUN_8C052920)
every 20 ticks: every voice set_level(0.4·level_glide())
meter (UI): r0 → 0.65, else r1 → 0.3, else −0.0009 per tick (floor 0)
```
So two strums run against each other:
- **launcher 0** starts a grain of `len` samples whenever more than `l·len` samples have passed
  since its last launch. `l` falls from 1 to 0, so the grains come **faster and faster**
  (accelerating strum) until the ramp restarts; near the end of the ramp it launches every tick
  that has an idle voice and budget.
- **launcher 1** starts a grain of `2·len` whenever more than `(1 − l)·2·len` has passed:
  **dense at the start of the ramp, slowing down**.
- **Activity** sets the ramp length: `sp / x`, from 1 step (act 0) to 5.33 steps (act 1) in 14
  positions; longer ramps mean more grains per sweep.
- Every grain: latest onset, interval 0 (reads from 16 samples before the onset position),
  1× speed, window `shape`, gain 1.0 at launch then the gain pass, voices 0–11 with budget ≤ 11.
- A trigger forces both launchers at once; with `mix > 0.1` that forced pair is configured but
  not started.

## 5. STRUM B

**Apply (0x8C0505AA):** `reset_defaults`; six words 0x8C051154..0x8C051168 = 0 (not read by the
code here); max voice index 12; `step_mult` = 4.0; onset follow on, onset mode 0, interval mode
0, trigger mode 1, `random_lag` 1, lag 0 for all; every voice `onset_offset = 1`,
`set_level(0.8)`; **delay on** (engine+0x5F94 = 1), delay times 15 ms / 15 ms, delay feedback
0.1, delay filter `set_cutoffs(0.3, 0.76)`, delay level 0.5; detector attack 10; `tempo_free`
1; register; `sync_engine`.

**Every tick (FUN_8C050726):**
```
len = max(f2u(sp − 64.0), f2u(period·0.125))            # 0x8C0510FC, samples
set_delay_feedback(0.1); set_direction_all(reverse)
if rep changed: win_ms = f2i(rep·9600 + 400); detector release = win_ms
step = next_step(trigger, 4, 1.0)
if trigger: forced = 1 (byte 0x119007AD); onset_clock = clock
if step changed:
    if onset_flag and !trigger and menu == 0 and step_period() < elapsed(clock, app+0xA0)
       and timed_onset(): onset_clock = clock; detector byte+0x14 = 1
    else: detector byte+0x14 = 0
    if app+0x6B8 == 1 and app+0x234 == 1 and looper byte 0x0800C7AD != 0: forced = 1
detector attack = 500 if 0.1 < mix else 20 (written on change)
set_onset_window(win_ms·48)            # then overwritten below by FUN_8C052DB2's value
free = max(budget − 2 − count_active(), 0)
for k in 0..4 (launchers 0..4, engine+0x5C40 + 0x70k):
    r[k] = FUN_080BE104(engine, shape, 0, 12, i2f(len), 1, 0.5, 1.0, launcher k, 1, 1, 1, 0, forced)
    if r[k] and free > 0: free −= 1 (not after k = 4); FUN_8C050456(launcher k's voice)
window from Repeats (FUN_8C052DB2); recency (FUN_8C052E5A; UI only here)
every 4 ticks: g = min(1 − 0.03125·min(count_active(), 6), 1)
               for each voice i: if !hold: target[i] = g;  set_voice_gain(i, g·target[i])
every 10 ticks: every voice set_level(0.45·level_glide())
meter (UI): +0.12 per launch, cap 0.6, −0.001 per tick
```
**FUN_8C050456(v)** (finish and start): length `len`; `lag_req = 0`;
`interval = rand(60, f2i(sp·1.25·0.33·act) + 1000)` samples (interval mode 0, so the grain
reads from `onset position − 16 − interval`: a random point 60 … 1000 + 0.4125·sp·act samples
**before** the onset position); `target[v] = 1.0`; if `cleared_time < clock` and
`count_active() < budget − 2`: start.

Reading:
- Each launcher is due every `0.5·len`; five launchers → **five grains (five random offsets)
  every half grain length**, each one grain long, i.e. about ten overlapping voices: a chord-like
  smear of the latest onset. Grain length ≈ one step minus 64 samples (at least an eighth of a
  beat).
- **Activity** widens the random offset range (more spread in time between the five).
- **Caveat *(literal)*:** `forced` (0x119007AD, 0 in the image) is set to 1 by the first trigger
  and I found **no code that clears it**. Read literally, after the first onset every launcher
  is "due" on every tick, so voices are relaunched the moment one is idle (up to `free` per
  tick), not every half length. The five-every-half-length cadence is what the arguments are
  built for *(guess)*; the emulator has to settle which one the pedal does.
- Voice gain is `g²` (0.66 with six or more voices playing) with Hold off; level 0.45.
- The 15 ms / 0.1 feedback / 0.5 level delay adds a short doubling to the engine output.

## 6. STRUM C

**Apply (0x8C051182):** `reset_defaults`; max voice index 10; lag 1 for all; voice filters
switched on (`set_filter_on_all(1)`; no cutoff is ever set, so they stay open); trigger mode 1;
interval mode 3 / interval 170, then `tempo_free` 1, interval mode 0 / interval 0 (the last
pair wins); every voice `set_level(0.8)`; LFO `set_period(1.0, period)` (phase reset), depth
1.0, mode 4, then FUN_080C0D90(lfo, 1.0, f2u(2·period)) (the tick puts it back in mode 1);
register; `sync_engine`. `step_mult` is not set (1.0 from the preset load).

**Every tick (FUN_8C0512DC):** as A with these differences:
```
if rep changed: detector release = f2i(rep·4000 + 1000)
step = next_step(trigger, 8, 1.0)
if trigger: onset_clock = clock (and 0x11802130 = clock)
delay.set_times(0.5·ms, 0.5·ms)                      # the delay is off in C: no effect
if step changed and onset_flag and !trigger and menu == 0:
    if step_period() < elapsed(clock, onset_clock): timed_onset()
    if f2u(0.5·window) <= elapsed(clock, onset_clock): if !hold: onset_clock = clock
lfo: mode 1, FUN_080C0D90(lfo, x, f2u(2.0·u2f(f2u(sp)))), depth 1     # ramp every 2·sp / x
l = lfo.out
raw = 4·sp + (0.5·sp − 4·sp)·l                       # 0.5·sp at ramp start … 4·sp at ramp end
len = max(min(raw, period), period·0.25)
k0 = kc(3, l) + 1;      if onset valid byte [onset_next − k0] == 0: k0 = 1
k1 = kc(3, 1 − l) + 1;  if onset valid byte [onset_next − k1] == 0: k1 = 1
r0 = FUN_080BDDAE(engine, shape, 0, 10, len,   k0, l,     0.65, launcher 0, no_start, 1, 0, trigger)
r1 = FUN_080BDDAE(engine, shape, 0, 10, 2·len, k1, 1 − l, 0.65, launcher 1, no_start, 1, 0, trigger)
window_ms = powf(0.5, (1 − rep)·8)·23800 + 1200; window = ·48; set_onset_window
recency; voice-gain pass (FUN_8C052920)
every 5 ticks: every voice set_level(0.4·level_glide())
```
So C is A with: a ramp twice as long; grain length that **grows along the ramp** (half a step →
four steps, clamped to a quarter beat … one beat); and grains that reach back through the
**last three onsets** — launcher 0 plays the 3rd-newest onset at the start of the ramp and the
newest at the end (`k0` = 3, 2, 1), launcher 1 the reverse (`k1` = 1, 2, 3) — falling back to
the newest when that slot is empty. Voices 0–9. (The valid-byte index is not wrapped, so with
`onset_next < k` it reads the bytes just before the valid array *(literal)*.)

## 7. STRUM D

**Apply (0x8C051B3E):** `reset_defaults`; max voice index 9; 0x8C0527FC = 2.0 (forces the
Activity block on the first tick); trigger mode 1; interval mode 0; `tempo_free` 1;
`random_lag` 1 for all; detector attack 50; every voice `set_level(0.6)`; **delay on**;
register; `sync_engine`.

**Every tick (FUN_8C051C12):**
```
set_direction_all(reverse)
if act changed (or first tick): max_ofs = f2i(5900·act + 100)
     set_delay_level(act >= 0.5 ? (act − 0.5)·(1 − space)/0.5 : 0)
if rep changed: w = f2i(rep·9400 + 600); set_onset_window(w·48); detector release = w
     set_delay_feedback(rep >= 0.5 ? (rep − 0.5)·0.4/0.5 : 0)
if trigger: onset_clock = clock (and 0x11802188 = clock)
step = next_step(trigger, 4, 1.0)
if step changed and onset_flag and menu == 0:
    if step_period() < elapsed(clock, onset_clock): timed_onset()
    if f2u(0.5·window) <= elapsed(clock, onset_clock): if hold: onset_clock = clock   (literal: Hold ON here, OFF in C)
detector attack = 70 if 0.1 < mix else 10 (on change)
doubles = number of voices with latched speed mode 1
delay.set_times(0.5·ms, 0.5·ms)
random_lag = 1 for all; every voice length range: rand(9600, f2u(max(period·0.5, sp))) per trigger
v = first idle voice (FUN_080BB06A)
if v != none and active_voices < budget and last_launch + 480 < clock:      # at most one per 10 ms
    onset follow on (mode 0, offset 1 from the reset: the latest onset)
    interval = rand(64, max_ofs); if trigger: interval = rand(32, 64)       # two draws on a trigger
    last_launch = clock
    if rand(0, 1) != 0 and doubles <= 4 and f2u(sp) < clock − onset_clock:
          window_req = 3 (rise), cutoff 0.8,  speed mode 1 (2×, an octave up)
    else: window_req = shape,    cutoff 0.96, speed mode 0
    lag_req = kc(3, act)                       # 0..2 → the grain repeats rand(0, lag_req) + 1 times
    if cleared_time < clock and active_voices < budget: start (FUN_080BA2F0)
every 3 ticks:
    b = min(level_glide(), min(1 − 0.0625·min(count_active(), 6), 1))
    q = f2u(0.25·window_ms)                    # samples: 200 … 6250
    for each voice i:
        if !hold:
            if clock < trigger_time[i] + q:    # fade-in after the voice's trigger
                target[i] = FUN_080E2C46(trigger_time[i], q); set_voice_gain(i, target[i]·b)
            else:
                c = min(2·onset_closeness(i), 1)
                target[i] glides toward c·b (up 1.05 t + 0.0001, down 0.95 t − 0.0001, clamped)
                set_voice_gain(i, target[i])
                set_voice_cutoff(i, speed mode 1 ? 0.8 + 0.15·(c − 1) : 0.96 + 0.21·(c − 1))
        set_level(i, 0.4·level_glide())
window from Repeats (FUN_8C052DB2; replaces the w·48 above from the next tick on); recency (UI)
meter (UI) from app+0x2B8
```
So D is a **free-running cloud**, not a tempo strum: whenever a voice is idle (and at most
every 10 ms) it starts a grain of random length 200 ms … max(half a beat, one step), at a random
point 64 … (100 + 5900·act) samples before the latest onset (32–64 on the onset tick itself),
repeated up to `kc(3, act) + 1` times; about half of them (once a step has passed since the
onset, and while fewer than five are already doubled) play an **octave up with a rising
window** and a darker filter. Each voice fades in over `window_ms/4` samples, then its gain and
cutoff follow `onset_closeness` (1 for the first half of the Repeats window, then down to 0:
cutoff 0.96 → 0.75, doubled voices 0.8 → 0.65). **Activity** also brings in the engine delay
(half a step, level up to `1 − space`), **Repeats** its feedback (up to 0.4). Up to 9 voices
(`budget` ≤ 10). Whether the voice filter is audible while the engine's `filter_on` switch is
0 (the reset's value; D never sets it) is not settled here — voice-render.md says the render
does not read `filter_on` *(guess: audible)*.

## 8. State

| Address | Preset | Meaning |
|---|---|---|
| 0x8C0001D4 | all | `onset_clock`: clock of the last (real or timed) onset |
| 0x8C052EE0 | all | `recency` (float 0..1) |
| 0x8C052EE4 / 0x8C052EE8 | all | `window_ms` / `window` in samples (float) |
| 0x8C052EEC | — | cutoff target of the uncalled FUN_8C052AAE (0.25 in the image) |
| 0x8C052EF0 | all | per-preset constant, written only |
| 0x8C0002EC[12] | all | per-voice gain target (float; the array MOSAIC also uses) |
| 0x8C00022C[12] | — | per-voice cutoff (uncalled FUN_8C052AAE) |
| 0x118021F0 | A, C | tick counter of the gain pass (2) |
| 0x118021E4..EC, 0x118021F4..FC | — | state of the uncalled helpers |
| 0x11802068 / 0x1180206C | A | step / step applied |
| 0x11802070 | A | level tick counter (20) |
| 0x11802074 | A | UI meter |
| 0x118020C0 | B | last Repeats value |
| 0x118020C4 / 0x118020C8 | B | step / step applied |
| 0x118020CC | B | detector attack applied (500.0 / 20.0) |
| 0x118020D0 / 0x118020D4 | B | gain tick counter (4) / level tick counter (10) |
| 0x118020D8 | B | UI meter |
| 0x8C0510F4 | B | Activity copy |
| 0x8C0510F8 | B | `win_ms` = f2i(rep·9600 + 400) |
| 0x8C0510FC | B | grain length in samples |
| 0x8C051100 | B | last random interval |
| 0x119007AD | B | `forced` byte (0 in the image; set to 1, never cleared in the code found) |
| 0x8C051154..0x8C051168 | B | six words cleared by the apply; no reader found |
| 0x11802120 | C | last Repeats value |
| 0x11802124 / 0x11802128 | C | step / step applied |
| 0x11802130 | C | clock of the last trigger (written only) |
| 0x11802134 | C | level tick counter (5) |
| 0x11802138 | C | UI meter |
| 0x8C051AB0 | C | detector release ms |
| 0x11802180 | D | last Repeats value |
| 0x11802184 | D | `last_launch` clock |
| 0x11802188 | D | clock of the last trigger (written only) |
| 0x1180218C / 0x11802190 | D | step / step applied |
| 0x11802194 | D | detector attack applied (70.0 / 10.0) |
| 0x11802198 | D | gain tick counter (3) |
| 0x1180219C | D | UI meter glide |
| 0x8C0527F4 | D | `w` = f2i(rep·9400 + 600) ms |
| 0x8C0527F8 | D | `max_ofs` = f2i(5900·act + 100) samples |
| 0x8C0527FC | D | last Activity value (2.0 after the apply) |
| 0x8C052800 | D | = 10, written only |
| engine+0x5C40 + 0x70k, k = 0..4 | A, C (0, 1), B (0..4) | launcher states; +0x14 = last voice (0x0800C0A4, 0x0800C114, 0x0800C184, 0x0800C1F4, 0x0800C264) |
| app+0x640 (0x0800D3FC), out 0x0800D418 | A, C | the ramp LFO |

(0x11802078, 0x118020DC, 0x1180213C, 0x118021A0 in `preset_registrations.tsv` are the four
descriptor objects, not step state.)

## 9. Open points for the emulator

1. B's `forced` byte: cleared anywhere? (Decides between "five grains every half length" and
   "relaunch every tick".)
2. D's timed-onset branch updates `onset_clock` only with Hold **on** (C: only with Hold off).
3. Voice byte +0x378 (the launcher's lag source in FUN_080BDDAE) is taken as always 0.
4. That the voice-gain pass really leaves only the two newest voices at 1.0 in A / C, and how
   fast `recency` makes the tail vanish at low Repeats.
5. Whether the trigger's pan (pan mode 3) overrides FUN_080BE104's pan 0.5 in B.
6. A's band filters (hp 0.3 / lp 0.95 on the engine input and output) are un-bypassed by A's
   apply only; B–D inherit whatever the common preset load left (bypassed).

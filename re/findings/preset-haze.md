# HAZE A–D (presets 24–27): first static reading

Status: **first static reading, not emulator-checked, nothing ported.** Read from Ghidra's C
(`re/tools/fn.sh`) and, for every call whose arguments matter, from the instructions in
`re/ghidra_export/asm.tsv`. Items marked *(guess)* are interpretations; unmarked statements are
what the instructions say, but none of it has been run. Names of engine calls are those of
`grain-engine.md`, `voice-trigger.md`, `voice-render.md`, `preset-mosaic.md`.

app = 0x0800CDBC, engine = 0x08006450, obj = 0x08004780, `clock` = 0x11B00968 (samples),
`hold_clock` = 0x8C0001D4 (clock of the last onset HAZE accepted), `act` / `rep` = Activity /
Repeats knob values 0..1 (`*(0x080040FC)+8`, `*(0x08004104)+8`), `space` = obj+0x118C
(0x0800590C), `det` = app+0x2B8 (0x0800D074, the float detector's output, also the callback's
second argument), `hold` = app+0x58, `reverse` = app+0x47D0 (0x0801158C), `sp` = scaled period
app+0x2F8 (samples, float), `period` = app+0x2F0 (samples, integer), `ms` = app+0x2FC,
`shape` = app+0x60 (Shape code 0..3). `elapsed(c, t)` = `c − t` wrapped once into
[0, 86 400 000). `glide(v, t, up, down)` = the firmware's multiplicative glide (`v·up + 0.0001`
upward, `v·down − 0.0001` downward, clamped at `t`).

## 1. Entry points and HAZE-specific code

| What | Address | Notes |
|---|---|---|
| constructors A–D | 0x080CFCB0, 0x080CFD32, 0x080CFDA8, 0x080CFE20 | descriptor at 0x11801CF4 / D38 / D7C / DC0, 16 steps |
| `cbA` of the registrations | 0x8C04ABF0, 0x080CFD28, 0x8C04BC20, 0x8C04BF0C | **empty (`RTS`)**; not the per-tick code |
| apply A | 0x8C04ABFA–0x8C04ACBC | registers 0x8C04ACBE |
| per-tick callback A | **FUN_8C04ACBE**(trigger, det), 0x8C04ACBE–0x8C04B94E | registered with FUN_080D5660, run by FUN_080D6C96 every 1 ms tick |
| A's constants | 0x8C04B950 (i32), 0x8C04B954 (f32), 0x8C04B958 (i32) | data after the code |
| apply B | 0x8C04B9C2–0x8C04BBC8 | registers 0x8C04B9AC |
| apply C | 0x8C04BC40–0x8C04BF0A | registers 0x8C04BC2A |
| apply D | 0x8C04BF2C–0x8C04C134 | registers 0x8C04BF16 |
| per-tick callbacks B, C, D | 0x8C04B9AC, 0x8C04BC2A, 0x8C04BF16 | each `FUN_080CFE98(variant, trigger)`, variant 0 (B), 1 (C), 2 (D) |
| step code B–D | **FUN_080CFE98**(variant, trigger), L2, 0x080CFE98–0x080D07E2 | the "cloud" launcher |
| cutoff pass | **FUN_8C04C3B2**(variant), 0x8C04C3B2–0x8C04C934 | A calls it with 0; every 4th call does the work |
| onset window from Repeats | FUN_8C04C936(rep), 0x8C04C936–0x8C04C9F6 | B–D only |
| recency | FUN_8C04C9F8(), 0x8C04C9F8–0x8C04CAA6 | all four |
| UI meters | FUN_8C04C26C (B–D), FUN_8C04C1A8 (no caller found) | LEDs only; not audio |
| A's launcher | FUN_080BD526, 0x080BD526–0x080BD6AC | shared engine code (also used by TUNNEL and others), §5 |

A is its own algorithm; B, C and D share one step function with a variant argument.

## 2. Shared helpers

**Recency FUN_8C04C9F8:** `w` = window in samples (0x8C04CAB4).
`r = clock < hold_clock + f2u(w) (unsigned) ? u2f(elapsed(clock, hold_clock)) / w : 1.0`;
`recency` (0x8C04CAAC) = `1 − r`, negative → 0. So 1 at an onset, falling linearly to 0 one
window later.

**Window FUN_8C04C936(rep)** (B–D): `rep < 0.5`: `window_ms = 10800·rep/0.5 + 1200` (1.2 s …
12 s); else `(rep − 0.5)·13000/0.5 + 12000` (12 s … 25 s). `window = window_ms·48` (0x8C04CAB0 /
0x8C04CAB4); `engine.set_onset_window(f2u(window))`.

**Cutoff pass FUN_8C04C3B2(variant)**, the body runs on every 4th call (counter 0x11801E40):
```
n = variant == 1 ? f2u(min(window, 288000)) : f2u(min(0.5·window, 96000))
ramp = FUN_080E2C46(hold_clock, n) = elapsed(clock, hold_clock) > n ? 1.0
                                     : hold_clock > clock ? 0.0 : elapsed / n
by shape (app+0x60):
  0: c = hold ? 0.825 : det·0.35 + 0.65;                       target[i] = c for all 12
  1: c = hold ? 0.825 : (1 − ramp)·0.35 + 0.65;                 step = 0.0001
  2: c = hold ? 0.825 : S(tri(ramp))·0.35 + 0.65;               step = 0.0001
  3: c = hold ? 0.825 : min(4·ramp, 1.0);                       step = 0.001
  shapes 1–3, per voice i: target[i] = (voice[i].trigger_time < hold_clock (unsigned) and !hold)
                                       ? target[i] − step : c
(0x11801E44 glides toward 0x11801E48 with 1.05 / 0.95; 0x11801E48 is never written: dead)
per voice i:
  target[i] negative → 0
  if speed(i) (latched, voice+0x380) == 1 and target[i] > 0.85: target[i] = 0.85
  if onset_follow(i) (voice+0x32C) == 1 and target[i] > 0.8:    target[i] = 0.8
  cutoff[i] = glide(cutoff[i], target[i], 1.15, 0.85)
  engine.set_voice_cutoff(i, cutoff[i])                 (FUN_080BB8C4; coefficient 0.5^(8(1−c)))
```
`tri(x)` = `2x` for `x ≤ 0.5`, `2 − 2x` above. `S(y)` = FUN_080C12DC's tail FUN_080E2DC0:
`pow(10, (1 − y)·(−96)/20)` (FUN_11A00EBC(10.0, ·), taken to be `powf` *(guess)*): a −96 dB…0 dB
curve. `target` = 0x8C04CB24 (12 floats), `cutoff` = 0x8C00022C (12 floats; the array MOSAIC
also uses). Voices triggered before the last onset therefore close slowly (−0.0001 or −0.001
per 4 ms) while new ones follow `c`. The voice filter is the plain two-pole low-pass
(`mode_flag` 1, set by the reset and again by the B/C applies), no resonance.

**Trigger / timed onset preamble** (the MOSAIC pattern): on a trigger `hold_clock = clock`.
`step = next_step(trigger, 4, 1.0)` (FUN_080D7490). When the step changes and `onset`
(app+0xA5) is set and app+0x4B3C == 0:
- A: if `u2f(step_period()) < i2f(elapsed(clock, hold_clock))` and `timed_onset()`
  (FUN_080D6308) succeeds: `hold_clock = clock`, UI, and the tick counts as a trigger (`forced`).
- B–D: if `step_period() < elapsed` (unsigned): `timed_onset()` (result unused); then if
  `f2u(0.5·window) ≤ elapsed(clock, hold_clock)`: `hold_clock = clock` unless `hold`; UI.

## 3. HAZE A

A smear of up to five long, overlapping, slightly detuned grains that replay a recent "snapshot"
position of the record buffer, with a tempo-related delay line behind it.

### 3.1 Apply (0x8C04ABFA)
`reset_defaults`; max voice index (app+0x694) = **6**; `set_trigger_mode_all(1)`;
`set_tempo_free_all(1)`; LFO app+0x614 mode 2 (triangle); `delay.on` = 1; obj+0x1700 (engine
input band filter) bypass off, `set_cutoffs(hp 0.45, lp 0.81)`; `set_interval_mode_all(4)`;
`set_interval_all(0)`; register; `sync_engine`. Not set (so reset values): filter switch 0,
pan mode 3 (spread by voice index), pan not centred, window / speeds 0, output band filter
obj+0x173C stays bypassed.

### 3.2 Every tick (FUN_8C04ACBE), in order
1. `engine.set_direction_all(reverse == 1)`.
2. Trigger / timed onset preamble (§2); `forced` = trigger or successful timed onset.
3. `snap_ticks` (0x8C04B950) = `f2i(act < 0.5 ? act·1000/0.5 : (act − 0.5)·5000/0.5 + 1000)`
   (0…1000 ms for the lower half of Activity, 1…6 s for the upper half).
   (0x8C04B958 = `f2u(5000·rep + 1000)·48` is computed and has no reader.)
4. LFO app+0x614: rate `48000/(8·sp)` Hz (FUN_080C0E18: one triangle cycle every 8 scaled
   periods), depth 0.15.
5. Every **2nd** tick (counter 0x11801CCC), for voices i = 0..8: `k = 0.005·i`,
   `lo = 1 − k·0.15`, `hi = 1 + k·0.15`, `rate = (hi − lo)·lfo.out + lo` with `lfo.out` =
   triangle(0..1)·0.15; FUN_080BBCE0(engine, i, rate) = `frac_rate = 1` and the voice rate.
   So voice i plays at `1 − 0.00075·i + 0.000225·i·tri` (voice 0 exactly 1.0, voice 4 about
   0.9970…0.9979: a few cents flat, slowly wobbling).
6. `T` = `sp` brought into range by octaves: while `< 19000` double; else while `> 40000` halve.
7. Delay times, **in samples** (FUN_11A06982, clamped at 0x7FF0 = 32752):
   `d = f2u(4·sub·T)`, left `d`, right `d + 7` (`sub` from the previous tick, step 10).
8. `set_delay_level(min(2·rep, 1)·0.5)`; `set_delay_feedback(0.4·rep)`.
9. Snapshot: `count` (0x11801CBC) += 1; if `snap_ticks ≤ count` (unsigned) or `forced`:
   unless `hold`: `snap_pos` (0x11801CB8) = `engine.write_pos`, `count = 0`; `snapped = 1`
   (else 0).
10. `sub` (0x8C04B954) from the Time control: if app+0x254 == 0 *(guess: the Time knob is in
    SUBDIV mode)* from the requested subdivision app+0x302 (0..5 = 1/4, 1/2, TAP, 2X, 4X, 8X);
    else `knob_count(6, Time knob value)`; index 0..5 → **0.5, 0.25, 0.125, 0.0625, 0.03125,
    0.015625** (other values keep the last).
11. Launch: `len = 4·sub·T` (samples: 2T, T, T/2 … T/16) and
    `FUN_080BD526(engine, window 10, first 0, end 5, len, start = snap_pos, mult = sub, 1.0,
    launcher engine+0x5C40, 0, follow = 1, keep_interval = 0, forced)` (§5): due when
    `f2u(len·sub)` samples have passed since the launcher's last launch, or `forced`; takes the
    first idle voice among **0..4**; arms it with trigger mode 1, interval mode 4 / interval 0,
    onset follow on with onset mode 5 and `fixed_start = snap_pos`, pan 0.5 (overwritten by the
    pan mode at the trigger), window code **10** (trapezoid: 1/8 rise, 1/8 fall), length `len`
    (FUN_080B8616: floor 1200), lag 0 *(guess: byte voice+0x378 is 0)*.
    If it launched and this tick had no trigger argument and `app+0xA0 + 500 < clock` (500
    samples after the last recorded onset): FUN_080BA2F0(voice) = `state = 0` (start) while
    `count_active() < voice_budget − 1`. Otherwise the armed voice stays idle and is re-armed
    at the next due launch.
12. Window (onset window / recency), **as the code has it**: `det < 0.5`:
    `window_ms = 500·rep/0.5 + 1000` (1…2 s); else `(rep − 0.5)·13500/0.5 + 1500`
    (negative below rep ≈ 0.44; 15 s at rep = 1). The test is on the detector output, not on
    Repeats — probably a firmware slip *(guess)*; with a quiet input only the first branch runs.
    `window = window_ms·48`; `set_onset_window(f2u(window))`; `recency` (§2).
13. Cutoff pass `FUN_8C04C3B2(0)` (§2). Every A voice has onset follow on, so its cutoff target
    is capped at **0.8**.
14. Every **3rd** tick (counter 0x11801CD8):
    - for each voice i, only while `hold` is off, `g` = `gain[i]` (0x8C0002EC):
      ```
      if g < recency and voice[i].trigger_time < hold_clock (unsigned):   (older than the onset)
          g = positive ? max0(0.99·g − 0.0001) : negative ? min0(1.01·g + 0.0001) : g
      else:
          g = glide(g, min(2·recency, 1.0), 1.1, 0.9)
      engine.set_voice_gain(i, g)
      ```
    - `level` (0x11801CEC) = `(1 − 0.087·active_voices)·level_glide()`; every voice
      `set_level(level)` (the setter applies ×0.75 unless the value is exactly 1.0).
15. UI only: 0x11801CE4 = 1.0 when `snapped`, else −0.001 a tick (floor 0); 0x11801CE8 glides
    (1.1 / 0.9) toward `0x11801CE4·recency`; ring buffer 0x08004120 and LED meters
    app+0x83C…+0x844 read back `200·act` and `300·act` entries.

### 3.3 What that means
- **Where a grain reads:** from `snap_pos − 16` forward (reverse: the engine's reverse rule with
  `fixed_time`). `snap_pos` is the write position at the last snapshot, so a grain started `Δ`
  after the snapshot plays the input `Δ + 16` samples late; grains started between two
  snapshots all replay the same stretch. Activity sets how often the snapshot moves (every tick
  at 0, every 6 s at 1); an onset moves it at once.
- **Length / density:** `len = 4·sub·T`, a new grain every `len·sub` samples, 5 voices at most
  (overlap `1/sub`, capped by the 5 voices). At 120 BPM, TAP: T = 24000, sub = 0.125, len =
  12000, a grain every 1500 samples.
- **Pitch:** unison with the tiny per-voice detune of step 5; direction from the Reverse switch.
- **Level:** grains started after an onset rise within a few ms to `min(2·recency, 1)` and
  follow it down as the window runs out; grains from before the onset fade (×0.99 per 3 ms).
  The engine's own level is `(1 − 0.087·active)·0.75`.
- **Delay:** time = the grain length (≤ 682 ms), level `0.5·min(2·rep, 1)`, feedback `0.4·rep`
  (both forced to 0 for the first 2 s after power-on by the setters).

## 4. HAZE B, C, D (FUN_080CFE98, variant 0 / 1 / 2)

A dense cloud: every 1–3 ms the step tries to start one more short grain on any idle voice
until `5 + 5·act` voices are playing; each grain gets a random length, a random offset back
from the write head (or from the last onset), a random number of repeats, and a gain fixed at
launch from the input level.

### 4.1 Applies

| | B (0x8C04B9C2) | C (0x8C04BC40) | D (0x8C04BF2C) |
|---|---|---|---|
| max voice index (app+0x694) | 10 | 9 | 10 |
| common | `reset_defaults`, `set_tempo_free_all(1)`, `set_trigger_mode_all(1)`, `set_interval_mode_all(3)` (random interval), `set_interval_all(8000)`, `set_filter_on_all(1)`, FUN_080BC0A4(1) = **random lag on** (voice+0x1EC), FUN_080BB806(0) = **pan mode 0** (random pan per trigger), `delay.on = 1`, `set_delay_level(0.5)`, delay filter (engine+0x5F98) high-pass 0.33 / low-pass 0.9, register, `sync_engine` | same | same |
| voice filters | each voice: `mode_flag = 1`, filter mode 0, cutoff 1.0 | the same and resonance 0 | not touched (reset values, the same) |
| speeds / directions | none (all 1x forward) | speed requests, voices 0..11: **0 1 1 0 1 1 0 1 0 1 0 0** (1 = 2x) | even voices: direction request 1 (reverse), speed 0; odd voices: speed **3** (half) |
| engine input filter obj+0x1700 (hp, lp) | 0.45, 0.81 | 0.45, 0.8 | 0.12, 0.81 |
| engine output filter obj+0x173C (hp, lp) | 0.12, 1.0 | 0.32, 1.0 | 0.5, 1.0 |
| delay times at apply (ms; overwritten every tick) | 44, 51 | 95, 103 | 95, 103 |
| delay feedback at apply (overwritten every tick) | — | 0.33 | — |
| detector app+0x2BC | release `24600·rep + 400`, attack 250 | not set here (the step sets it) | as B |
| other | | | `set_onset_lag_all(21)`; 0x8C04C13C = 0 (no reader) |

(Band-filter settings are the `k` of `chain-filters.md`: coefficient `0.5^(8(1−k))`. Both
bypass bytes are cleared.)

### 4.2 Every tick, in order
1. 0x8C04CAA8 = 1. If `rep` changed (0x11801E1C): detector release = `24600·rep + 400`; attack
   250 (once, 0x11801E20).
2. `set_direction_all(reverse == 1)`; trigger / timed onset preamble (§2).
3. `n2x` = number of voices whose latched speed (voice+0x380) is 1.
4. `max_active` (0x8C04CAC0) = `f2i(5·act + 5)` (5…10); `back_max` (0x8C04CAC4) =
   `f2i(2000·act + 1500)` samples; `rep_len` (0x8C04CAB8) = `0.49·rep + 0.06`.
5. Delay: `set_delay_level(act < 0.33 ? (1 − space)·0.75·act/0.33 : (1 − space)·0.65)`;
   `set_delay_feedback((1 − min(4·space, 1))·0.45)`; `delay.set_times(ms, ms + 7)` (ms =
   scaled period in ms; the setter clamps at 682 ms).
6. Countdown 0x8C04CAA4 −= 1; when it is ≤ 0 a **launch attempt** (4.3), after which the
   countdown = `rand(0, 2) + 1` (so an attempt every 1–3 ticks, whether or not it launched).
7. Level: B `(1 − 0.055·active_voices)·level_glide()`; C `(1 − 0.055·(active_voices + 1))·…`;
   D `(1 − 0.07·active_voices)·…` (0x11801E34); written to all voices (`set_level`, ×0.75)
   every **11th** tick (counter 0x11801E3C).
8. `recency` (§2), window from Repeats (FUN_8C04C936), cutoff pass `FUN_8C04C3B2(variant)`,
   UI meters.

### 4.3 Launch attempt
`v = first_idle(0, 12)` (FUN_080BB0CE: none if `count_active() ≥ voice_budget`). Nothing happens
unless a voice was found and `count_active() ≤ max_active`. Then, in this order (draw order as
listed):
1. `engine.set_voice_interval(v, rand(0, back_max))` (interval mode 3: at the trigger the voice
   draws `interval = rand(300, that)`).
2. Base length: `m = min(sp, 0.5·u2f(period))`; `base = rand(9600, f2u(m))` (2800.0 if the draw
   is below 2800: only when `m < 9600`); 0x8C04CAC8.
3. FUN_080BC0A4(engine, 1) (random lag on, again).
4. `len = i2f(rand(f2i(0.75·base), f2i(1.25·base)))`.
5. Direction and speed:
   ```
   if reverse switch on:  dir_req(v) = 1                                   (speed left as it is)
   else if rand(0, 1) == 1 and f2u(len) < elapsed(clock, hold_clock):       (reverse grain)
       dir_req(v) = 1
       if rand(0, 1) == 1 and n2x < 4 and variant == 1 (C): speed_req(v) = 1 (2x)
                                                              (otherwise speed left as it is)
   else:                                                                    (forward grain)
       dir_req(v) = 0
       if rand(0, 1) == 1 and n2x < 4 and variant == 1:  speed_req(v) = 0
       elif variant == 2 (D) and rand(0, 1) == 1:        speed_req(v) = 3   (half speed)
       else:                                             speed_req(v) = 0
   ```
   So: B is always 1x. C: forward grains 1x; reverse grains are 2x with 1 chance in 2 while
   fewer than four voices are at 2x, else they keep the voice's previous speed request (at
   first the apply's pattern). D: forward grains half speed with 1 chance in 2, else 1x;
   reverse grains keep the voice's previous request (at first: odd voices half speed).
   Reverse grains happen (1 in 2) only once the last onset is older than the grain length.
6. Length: FUN_080B8616(voice, len).
7. Repeats: `lag_req(v) = rand(1, f2i(rep_len·K/len))`, K = **56000** if the voice's latched
   speed is 1 (2x) else **112000**; with random lag on the trigger then draws
   `lag = rand(0, lag_req)` and the grain plays `lag + 1` times (the grain's window phase and
   its fade-out span all repeats). At rep = 0 a 12000-sample grain gets `lag_req` 0 or 1; at
   rep = 1 up to 5.
8. `set_window_all(0)` (FUN_080BC2AC(engine, 0)): **flat window on every voice**; the grains
   only have the render's 200-sample edge fades and loop cross-fades. Shape is used by the
   cutoff pass instead.
9. Start position:
   ```
   if !hold and (elapsed(clock, hold_clock) ≤ 14400 or !(0.25 < recency)):
       onset_follow(v) = 0             → the grain starts at write_pos − 16 − interval (live)
   else (also always while hold):
       onset_follow(v) = 1, onset_offset(v) = 1 (the latest onset, onset mode 0 from the reset)
       set_voice_interval(v, rand(3000, 6000))
                                       → starts interval (+16) samples before the onset position
   ```
   i.e. for the first 300 ms after an onset and once recency has dropped to 0.25 the cloud
   granulates the live input; in between it granulates the stretch around the last onset.
   (Onset-following voices also get the 0.8 cutoff cap of §2.)
10. If `engine.cleared_time (engine+0x5958) < clock` and this tick is not a trigger tick:
    FUN_080BA2F0(voice) (start while `count_active() < voice_budget − 1`). A voice set up on a
    trigger tick is not started.
11. Gain, set once here and not changed while the grain plays:
    `!hold`: `set_voice_gain(v, min(2·det, 1)·min(4·onset_closeness(v), 1))`
    (`onset_closeness` = `1 − age/onset_window` of the voice's onset slot, 0 if none);
    `hold`: `rand(80, 100)/100`.

### 4.4 What that means
- **Density:** up to `max_active + 1` = 6…11 voices (Activity), capped by the governor's budget
  (max voice index + 1: 11 for B and D, 10 for C); a new grain within ≤ 3 ms of any voice
  finishing.
- **Grain length:** 0.75…1.25 × `rand(9600, min(sp, period/2))` samples: 150 ms … about
  0.6 × the (scaled) step. Total play time `(lag + 1)·len`, Repeats raising the repeat count.
- **Position:** live grains read `16 + rand(300, rand(0, 1500 + 2000·act))` samples behind the
  write head (a 6–73 ms smear, Activity widening it); onset grains read from 3000–6000 samples
  before the last onset.
- **Gain:** input-level-dependent (`det` with attack 250 and release `400 + 24600·rep`
  samples-ish *(guess: the units of the detector's times)*) times the onset's age in the
  Repeats window (1.2 s … 25 s): the cloud dies away after the playing stops, later with more
  Repeats.
- **Filter:** per-voice low-pass 0.65…1.0 driven by Shape (§2): shape 0 follows the input
  level, 1 opens at an onset and closes over the window, 2 opens and closes (triangle through
  the dB curve), 3 opens from 0 in a quarter of the ramp. 2x voices are capped at 0.85.
- **Delay:** time = one scaled step (+7 ms right), level up to `0.75·(1 − space)`, feedback
  `0.45·(1 − min(4·space, 1))`: turning Space up removes the delay.
- **Pan:** random per grain (pan mode 0, `rand() % 100 / 100`).

Differences: **B** unison, forward and reverse; **C** adds octave-up (2x) grains, at most ~4,
on reverse grains and on voices 1, 2, 4, 5, 7, 9 until a forward grain resets them, one voice
fewer, a brighter output high-pass (0.32) and a slightly lower level; **D** adds octave-down
(half speed) grains on about half of the forward grains, a wide input band (hp 0.12), the
highest output high-pass (0.5) and a steeper level law (0.07 per voice).

## 5. State

| Address | T | Preset | Meaning |
|---|---|---|---|
| 0x11801CA0 | b | A | static-init guard (FUN_080EF4E0 / 4D8) for 0x11801CD0 |
| 0x11801CB8 | u32 | A | `snap_pos`: record position the grains start from |
| 0x11801CBC | u32 | A | ticks since the snapshot |
| 0x11801CC0 / CC4 | i32 | A | step / step last seen |
| 0x11801CCC | i32 | A | rate-update divider (2) |
| 0x11801CD0 / CD4 | i32 | A | launcher voice at first run / its last copy (UI) |
| 0x11801CD8 | i32 | A | gain-pass divider (3) |
| 0x11801CE4 / CE8 | f32 | A | UI meter target / value |
| 0x11801CEC | f32 | A | engine level |
| 0x8C04B950 | i32 | A | `snap_ticks` |
| 0x8C04B954 | f32 | A | `sub` |
| 0x8C04B958 | i32 | A | `f2u(5000·rep + 1000)·48`, unused |
| 0x8C0002EC | f32×12 | A | per-voice gain (MOSAIC's `gain_target` array) |
| 0x11801E1C / E20 | f32 | B–D | Repeats last seen / detector attack applied |
| 0x11801E24 / E28 | i32 | B–D | step / step last seen |
| 0x11801E34 | f32 | B–D | engine level |
| 0x11801E3C | i32 | B–D | level divider (11) |
| 0x11801E40 | i32 | all | cutoff-pass divider (4) |
| 0x11801E44 / E48 | f32 | all | dead glide (target never written) |
| 0x11801DF4 / DF8 / DFC | i32 | — | FUN_8C04C1A8's (uncalled UI) |
| 0x8C04CAA4 / CAA8 | i32 | B–D | launch countdown / its base (1) |
| 0x8C04CAAC | f32 | all | `recency` |
| 0x8C04CAB0 / CAB4 | f32 | all | window in ms / in samples |
| 0x8C04CAB8 | f32 | B–D | `rep_len` = 0.49·rep + 0.06 |
| 0x8C04CABC | i32 | B–D | voice of the current attempt (0x472 = none) |
| 0x8C04CAC0 / CAC4 | i32 | B–D | `max_active` / `back_max` |
| 0x8C04CAC8 | f32 | B–D | base length |
| 0x8C04CB24 | f32×12 | all | cutoff targets |
| 0x8C00022C | f32×12 | all | cutoffs (MOSAIC's `cutoff` array) |
| 0x8C0001D4 | u32 | all | `hold_clock` (shared) |
| 0x8C04C13C | i32 | D | cleared by the apply, no reader |

(The descriptors themselves occupy 0x11801C7C…0x11801DC0+; the constructors write the nine
common descriptor words.)

## 6. Shared engine / app code HAZE calls that the notes do not cover yet

| Address | Meaning |
|---|---|
| FUN_080BD526 | **A's launcher.** Stack layout read from the instructions: `(engine, window_req, first_voice, end_voice, len, start, mult, unused, launcher*, unused, follow, keep_interval, forced)`. `count == 0 → count = end_voice, start_time = clock`; `interval = f2u(len·mult)`; due if `interval < elapsed(clock, last_time)` or `forced`; `v = first_idle(first, end)`; if due and found: trigger mode 1; if `keep_interval == 0`: interval mode 4, interval 0; `follow == 0`: onset follow off; else on with (`start == 1`: onset mode 0, offset 1 | else onset mode 5, `fixed_start = start` via FUN_080B7DE6); pan 0.5 (FUN_080B8898); `window_req`; length `i2f(f2u(len))` via FUN_080BB1AE; `lag_req = (byte voice+0x378 != 0)`; launcher `+0x3C = 1`, `last_time = clock`, `voice = v`, `count −= 1`. Returns launcher byte +0x3C. Does **not** start the voice. |
| FUN_080BA2F0(voice) | `state = 0` (start at the next render) if `count_active() < voice_budget − 1` |
| FUN_080BBCE0(engine, i, rate) | `frac_rate = 1` and rate (FUN_080B7FF0 + FUN_080B8068) for voice i |
| FUN_080BB372(engine, i, d) | direction request of voice i (voice+0x370) |
| FUN_080BB696(engine, i, n) | lag request of voice i (voice+0x1EE) |
| FUN_080BC0A4(engine, x) | `random_lag` (voice+0x1EC) of every voice |
| FUN_080BB806(engine, m) | `pan_mode` (voice+0x48) of every voice |
| FUN_080BC018(engine, i, x) / FUN_080BC05A(engine, i) | set / get `onset_follow` (voice+0x32C) of voice i |
| FUN_080B7FD0(voice, n) | `onset_offset` (voice+0x330) |
| FUN_080BB422(engine, i, x) | voice i's interval maximum (FUN_080B8784) |
| FUN_080BC288(engine, i, w) | window request of voice i (voice+0x428) |
| FUN_080B7AAE(engine) | `write_pos` |
| byte voice+0x378 (FUN_080B7F00) | unknown; decides A's lag request (0 or 1) |
| FUN_11A06982(delay, l, r) | delay targets directly **in samples** (clamped 0x7FF0), `+0x118 = 0` |
| FUN_080E2C46(t, n) | ramp 0..1 of the time since `t` over `n` samples (§2) |
| FUN_080C12DC(shape, x) / FUN_080E2DC0 / FUN_11A00EBC | shape function then `10^((1 − y)·(−96)/20)`; FUN_11A00EBC taken to be `powf` *(guess)* |
| FUN_080C0DFC(lfo) | LFO depth getter (+0x14) |
| FUN_080D593C(app) | app+0x254 *(guess: Time knob mode, 0 = subdivision)* |
| FUN_080D5880(app) | app+0x302 (requested subdivision 0..5) → 7..2, default 0 |
| FUN_080D595C / 080D5988 / 080D594C / 080D5818 / 080D57F8 | getters: scaled period, period, scaled period ms, hold, shape code |
| FUN_080C96D2, FUN_080C65D6, FUN_080C626C, ring 0x08004120 | UI (LED meters); not audio |

## 7. Open points
- Nothing here was run: the launch rates, voice counts and the A window slip (§3.2 step 12)
  should be checked on the emulator before a bit-exact port.
- Voice byte +0x378 and app+0x254 are unidentified.
- How `onset_closeness` behaves for a voice whose onset follow is off (its `onset_slot` is then
  stale) decides B–D's launch gain for live grains; taken here as "the latest onset" *(guess)*.
- The units of the detector's attack / release arguments (250; 400…25000) are the envelope
  stage's (`chain-filters.md`), not re-derived here.

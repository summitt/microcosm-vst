# TUNNEL A–D (presets 28–31): first static reading

Status: **first static reading, not emulator-checked** (2026-12-26). Read from Ghidra's
decompile (`re/tools/fn.sh`) with the launch calls, the Shape switches and the argument
offsets checked against the instructions in `asm.tsv`, and constants / jump tables read from
`re/build/mc_app.elf`. Nothing here has been run in the emulator or ported. Items marked
*(guess)* are readings that the code alone does not settle.

Notation as in `preset-mosaic.md`: app = 0x0800CDBC, engine = 0x08006450, obj = 0x08004780,
`clock` = 0x11B00968 (samples, wraps at 86 400 000), `elapsed(c, t)` = `c − t` wrapped once.
`act` / `rep` = Activity / Repeats knob values 0..1 (`*(0x080040FC)+8`, `*(0x08004104)+8`).
`period` = app+0x2F0 (u32 samples per beat; 24 000 at 120 BPM; FUN_080D5988), `sp` = app+0x2F8
(float, scaled period = samples per subdivided step; FUN_080D595C), `hold` = app+0x58
(FUN_080D5818), `shape` = app+0x60 (integer 0..3 from the Shape knob; FUN_080D57F8),
`hold_clock` = 0x8C0001D4 (the clock of the last onset; shared with MOSAIC / ARP).
`glide(v, t, u, d)` = toward `t`: up `v·u + 0.0001` capped at `t`, down `v·d − 0.0001` floored
at `t`. `ramp(t0, n)` = FUN_080E2C46(t0, n): 1.0 if `elapsed(clock, t0) > n`; else 0.0 if
`clock < t0`; else `elapsed / n`.

## 1. Entry points and TUNNEL's code

The `cbA` column of `preset_registrations.tsv` (0x8C04CB54, 0x8C04D25C, 0x8C04DEE8, 0x8C04E72C)
is an **empty stub** in all four (LINK / UNLINK / RTS). The real per-tick callback is the
function that follows it, registered by the apply with FUN_080D5660 (app+0xB8C), and called by
FUN_080D6C96 every 1 ms tick with `(trigger, …)`.

| What | A | B | C | D |
|---|---|---|---|---|
| stub (`cbA`) | 0x8C04CB54 | 0x8C04D25C | 0x8C04DEE8 | 0x8C04E72C |
| per-tick callback | 0x8C04CB5E–0x8C04D066 | 0x8C04D266–0x8C04DC48 | 0x8C04DEF2–0x8C04E508 | 0x8C04E736–0x8C04EFB2 |
| apply (`cbB`) | 0x8C04D068 | 0x8C04DC4A | 0x8C04E50A | 0x8C04EFB4 |
| descriptor steps | 16 | 16 | 4 | 16 |

Shared TUNNEL helpers (0x8C04F100–0x8C04FCF2; STRUM starts at 0x8C04FCF4):

| Address | Name here | Used by | What |
|---|---|---|---|
| 0x8C04FAB0 | `window(rep)` | A B C D | `window_ms = powf(0.5, (1 − rep)·8)·23500 + 1500`; `window = window_ms·48` samples (1.59 s at rep 0, 3.0 s at 0.5, 25 s at 1) |
| 0x8C04FB3E | `recency()` | A B C D | Hold off: `1 − elapsed(clock, hold_clock)/window` while `clock < hold_clock + f2u(window)`, else 0. Hold on: `glide(recency, 1.0, 1.001, 0.999)`. Negative → 0 |
| 0x8C04F286 | `voice_gains()` | A B C D | every 2nd tick, per voice (§3.1) |
| 0x8C04F44A | `shape_filter()` | A D | Shape-driven cutoff / resonance (§3.2); B has its own inline copy (§5) |
| 0x8C04F100 | UI | A B C D | LED meters (app+0x83C.. from the mean of the 12 gains, FUN_080C626C); not audio |

Data tables: 0x11900764 (B's Shape jump table), 0x1190077C (D's subdivision jump table),
0x11901068 (step-period multipliers 4, 2, **1**, 0.5, 0.25, 0.125; TUNNEL uses index 2).

## 2. What all four have in common

**The sound source.** Every launch configures an idle voice as: trigger mode 1 (one grain,
then idle), onset follow on with onset mode 0 / offset 1 (= **start at the record position of
the most recent onset**; with no valid onset the trigger falls back to the write position and
plays the last `len` samples), pan request 0.5, a window shape, a length, lag request 0
(`voice+0x378 != 0`; that byte has no writer but the reset, so 0 — *(guess)*). The grain then
plays the first `len` samples recorded after the last onset. Launches happen at a fixed
interval much shorter than the grain, so ~7 overlapping copies of the same slice form a drone
that is refreshed at each onset. Interval mode 4 / interval 0 for all voices is re-written
every tick (no repeat delay). Speed modes are the reset's (0 = 1x) except in B.

**Launchers** (all use launcher state 0 = engine+0x5C40; `+0x00` count, `+0x04` last launch
time, `+0x0C` interval, `+0x10` due, `+0x14` voice, `+0x3C` launched flag). Stack layout
checked in asm: arguments are (engine, window, first, end, len, onset, mult, [gain], launcher,
unused, follow_onsets, keep_interval, [lag], forced).

- **FUN_080BD378** (A, B): `interval = f2u(len·mult)`; due if `interval < elapsed(clock,
  last)` or `forced`; voice = first idle voice in `first..end−1` (FUN_080BB0CE, needs
  `count_active < budget`); if due and a voice exists: set the voice up (above; `keep_interval
  == 0` also sets its interval mode 4, interval 0), length `f2u(len)` (the length setter halves
  it while > 393 216 and doubles while < 1200), **start it at once** if `cleared_time
  (engine+0x5958) < clock` and `count_active < budget − 1`; `last = clock`.
- **FUN_080BD526** (C, D idle phase): the same but does **not** start the voice; returns 1 if
  it set one up. The caller starts `launcher.voice` at the end of its tick under the same two
  conditions.
- **FUN_080BDF48** (D sweep): as BD378 plus a gain argument (applied if < 1.0) and an explicit
  lag byte.

**Per tick, all four:** `set_direction_all(app+0x47D0 == 1)` (Reverse); on `trigger`:
`hold_clock = clock`; the step counter `step = FUN_080D7560(app, trigger, 4, 2)` (4 steps, one
per `period·1.0` = one beat, restarted by a trigger). When `step` changes and the input is
still above the onset threshold (byte app+0xA5) with app+0x4B3C == 0:
```
if step_period() < elapsed(clock, hold_clock): timed_onset()        FUN_080DBDD6 / FUN_080D6308
if f2u(0.5·window) <= elapsed(clock, hold_clock): if !hold: hold_clock = clock;  (UI)
```
(`step_period` = `period · step_mult`: 2 beats in A–C, 4 beats in D.) So sustained input
re-records an onset and restarts the fade once half the window has passed. B and D also:
`if hold and recency == 1.0: hold_clock = clock`.

**Knobs not read by TUNNEL's code:** Filter, Space, Mix (they act in the global chain only).
Time / subdivision acts through `sp` (LFO rates) and, in D, the sweep length; the tempo through
`period` (step counter, D's grain length and sweep).

### 3.1 `voice_gains()` — FUN_8C04F286 (every 2nd tick; counter 0x11802020)
For each voice `i` (`t0` = voice+0x27C `trigger_time`):
```
if !hold and t0 < hold_clock (unsigned):          the grain predates the last onset
    g[i] = positive: max(g[i]·0.9 − 0.0001, 0);  negative: min(g[i]·1.1 + 0.0001, 0)
else g[i] = recency
r = voice filter resonance (float, FUN_080BBB22)
set_voice_gain(i, r is positive and finite-nonzero ? (1 − 0.35·r)·g[i] : g[i])     FUN_080BC2F0
```
`g` = 0x8C0002EC[12] (the array MOSAIC uses as `gain_target`). Net effect: everything launched
since the last onset plays at `recency` (a linear fade from 1 to 0 over `window`, i.e. 1.6–25 s
by Repeats; under Hold it climbs to 1 and stays), older grains die in ~50 ms, and resonance is
compensated by up to −35 %.

### 3.2 `shape_filter()` — FUN_8C04F44A (A and D)
```
q  = f2u(min(0.25·window, 96000))                     a quarter of the window, at most 2 s
t0 = hold ? engine.hold_time + (elapsed(clock, hold_time) / q)·q (integer divide) : hold_clock
if hold:            res_t = 0.7;  cut = 1.0
else by shape:
  0: cut = 1.0; res_t = 0
  1: x = 1 − ramp(t0, q);  res_t = 0.7·x;  cut = 0.5·x + 0.5          falls 1 → 0.5 over q
  2: if clock < hold_clock + q: cut = elapsed(clock, t0)/q            rises 0 → 1 over q
     else: e = t0 + window; if e − q < clock: cut = e < clock ? 1.0 : (e − clock)/q   falls over the window's last quarter
     res_t = 0.7·cut
  3: res_t = 0.8 − 0.8·cut (the previous cut);  cut = ramp(t0, q)      rises 0 → 1 over q
every 3rd tick (counter 0x11802024):
  res = glide(res, res_t, 1.05, 0.95);  set_resonance_all(res)          FUN_080BBAEE
  for each voice i:
    if voice i's crusher is on (FUN_080BC262 == 1): cut = (cut − 0.5)·0.49/0.5 + 0.25   (written back to the shared cut)
    if hold:                         c[i] = glide(c[i], cut, 1.025, 0.975)
    elif trigger_time(i) < hold_clock: c[i] = glide(c[i], 0.5, 1.0008334, 0.99916667)
    else:                            c[i] = glide(c[i], cut, 1.025, 0.975)
    set_voice_cutoff(i, c[i])                                            FUN_080BB8C4
```
`cut` = 0x8C04FCA0, `res_t` = 0x1180202C, `res` = 0x11802028, `c` = 0x8C00022C[12] (MOSAIC's
`cutoff` array). Cutoff is the engine's 0..1 law (`coef = 0.5^((1 − c)·8)`). The crusher is not
switched on by any TUNNEL code, so that line is dead here *(guess)*.

## 4. TUNNEL A — LFO-swept grain size

**Apply 0x8C04D068:** `reset_defaults`; max voice index (0x0800D450) = 10; `step_mult` = 2.0;
trigger mode 1; interval mode 3, interval 1000 (overwritten by the first tick); `tempo_free` =
1; LFO1 (app+0x614) mode 4, depth 1; LFO2 (app+0x640) depth 1, mode 4 (half-sine
`sin(π·phase)`), period `period / 0.125` = 8 beats, phase reset (FUN_080C0E48); band filter 1
(obj+0x1700) un-bypassed with cutoffs (hp 0.3, lp 0.94); band filter 2 (obj+0x173C)
un-bypassed with (0.3, 1.0); every voice `set_level(0.65)`; register 0x8C04CB5E; `sync_engine`.

**Tick 0x8C04CB5E:**
```
m = 0.0625·act + 0.25·(1 − act)                          0x8C04D204   (0.25 at act 0 … 0.0625 at act 1)
(0x8C04D200 = 0.25·act + 0.05·(1 − act): written, never read)
LFO1.depth = LFO2.depth = min(2·act, 1)
LFO1.rate = 48000 / (sp·8)                                (LFO1's output is not read by TUNNEL)
LFO2: period 8·sp samples (FUN_080C0D90(lfo2, 0.125, f2u(sp)): rate per tick = 48·0.125/sp)
trigger → hold_clock = clock;  step counter and the step-change block (§2)
l = LFO2.out (app+0x65C);  if sp < 6000.0: l = min(2·l, 1)   else: LFO2.mode = 4
window(rep); recency(); set_interval_mode_all(4); set_interval_all(0)
len  = l·(28800·m) + (1 − l)·20448
mult = l·m + (1 − l)/7
FUN_080BD378(engine, window 2 (triangle), first 0, end 9, len, onset 1, mult, launcher 0,
             follow 1, keep_interval 1, forced = trigger)
shape_filter()
level = level_glide()·0.75; if level != applied or step == 0: every voice set_level(level)
voice_gains(); UI
```
So with the LFO at 0 (or Activity 0): 20 448-sample (426 ms) triangle grains every 2921 samples
(61 ms), 7 overlapping, on voices 0–8. As the LFO rises (depth = 2·Activity, full from
Activity 0.5), grains shrink toward `28800·m` (7200 samples at act 0 … 1800 at act 1) and the
launch interval toward `len·m` (1800 … 112 samples), i.e. the drone turns into a fast
granular buzz and back, once per 8 steps. A trigger forces a launch at once.

## 5. TUNNEL B — two filter groups crossing, half-speed voices

**Apply 0x8C04DC4A:** `reset_defaults`; max voice index 8; lag 0; `step_mult` 2.0; LFO1 depth
1; LFO2 mode 2 (triangle), depth 1, period `period/5`; trigger mode 1; **pan mode 1 for all
voices** (FUN_080BB806: every grain centred; the other three keep the reset's pan mode 3 =
voices spread left/right by index); interval mode 4, interval 0; `tempo_free` 1;
`set_tempo_length(28800)` (FUN_080BF1AC); **speed modes for voices 0..11 = 0, 3, 0, 3, 0, 3,
0, 3, 0, 3, 3, 0** (0 = 1x, 3 = half speed / octave down); detector app+0x570 attack 200,
release 3000 (its use is unknown); every voice gain 1.0, level 0.65; band filter 2 un-bypassed
with (hp 0.4, lp 1.0); register 0x8C04D266; `sync_engine`.

**Tick 0x8C04D266:**
```
act < 0.5:  d = 0.33·act/0.5;                      rfloor = 0.7·act/0.5
else:       d = 0.33 − 0.205·(act − 0.5)/0.5;      rfloor = 0.7 + 0.2·(act − 0.5)/0.5
                                                   (d: 0 → 0.33 → 0.125; rfloor: 0 → 0.7 → 0.9)
LFO1.rate = 48000/(sp·16);  LFO2: period 16·sp samples;  lfo = LFO2.out
set_interval_mode_all(4); set_interval_all(0); trigger → hold_clock = clock; step block (§2)
if hold and recency == 1.0: hold_clock = clock
every voice set_level(level_glide()·0.75)
window(rep); recency()
FUN_080BD378(engine, window 2, first 0, end 9, len 20440.0, onset 1, mult 1/7, launcher 0,
             follow 1, keep_interval 0, forced = trigger)
q, t0 as in §3.2;  c = 1.0, r = 0
shape 1: x = 1 − ramp(t0, q);  r = 0.8·x;  c = 0.5·x + 0.5
shape 2: as §3.2's shape 2 for c (unchanged = 1.0);  r = 0.8·c
shape 3: r = 0.65 (the code multiplies the integer 3 as a float by −0.65: ≈ 0, + 0.65);  c = ramp(t0, q)
s    = glide(s, c, 1.05, 0.95)                                       0x11801EF4
res  = glide(res, max(rfloor, r), 1.05, 0.95)                        0x11801EF8
cutA = glide(cutA, (d·lfo + (1 − lfo))·s, 1.25, 0.75)                0x11801EFC
cutB = glide(cutA (the new value, not cutB), (d·(1 − lfo) + lfo)·s, 1.25, 0.75)   0x11801F00
every 4th tick: voices 0–6 cutoff = cutA; then voices 6–11 cutoff = cutB (voice 6 ends at cutB);
                set_resonance_all(res)
voice_gains(); UI
```
Constant grains: 20 440 samples (426 ms), triangle, one every 2920 samples (61 ms), voices 0–8
(5 at 1x, 4 at half speed). Hold is not special-cased in B's Shape code (it uses the periodic
`t0`). The triangle LFO (16 steps per cycle) cross-fades the two voice groups' cutoffs between
fully open and `d`; Activity sets how deep (`d`) and how resonant (`rfloor`). Because `cutB` is
computed from `cutA`, it can be at most 25 % (+0.0001) away from `cutA` in any tick — the two
groups are less independent than the formulas suggest (a firmware quirk; keep it or not).

## 6. TUNNEL C — band-pass sweep per step

**Apply 0x8C04E50A:** `reset_defaults`; max voice index 10; `step_mult` 2.0; `tempo_free` 1;
trigger mode 1; interval mode 4, interval 0; resonance all 0.55; LFO1 mode 4, depth 1; LFO2
depth 1, mode 2, period `period/5`; band filter 1 un-bypassed (hp 0.29, lp 0.94); every voice
level 0.65; every voice: **filter mode 2 (band-pass, `s0 − s1`)**, cutoff 0.64, resonance 0.8;
register 0x8C04DEF2; `sync_engine`.

**Tick 0x8C04DEF2:**
```
LFO1.rate = 48000/sp;  LFO2: period = sp samples (one step);  trigger → hold_clock; step block (§2)
if next (0x11801F50) < clock: start the envelope *(0x08004128) in mode 12 at clock (FUN_080C05FE);
                              next = clock + period·rand(6, 16)       (one draw; its output is not read here: purpose unknown)
window(rep); recency()
depth = act < 0.5 ? 0.7·act/0.5 : 0.7 + 0.3·(act − 0.5)/0.5;  LFO1.depth = LFO2.depth = depth
shape == 0: LFO1.mode = LFO2.mode = 11 (random target each period, slewed)   else: both modes = shape
            (1 = falling saw `1 − phase`, 2 = triangle, 3 = rising saw)
launched = FUN_080BD526(engine, window 10 (trapezoid), first 0, end 9, len 20440.0, onset 1,
                        mult 1/7, launcher 0, follow 1, keep_interval 1, forced = trigger)
target = (1 − LFO2.out)·0.55 + 0.2                                  0.75 (LFO 0) … 0.2 (LFO 1)
every 2nd tick, or when launched: for each voice i:
    c[i] = (i == launcher.voice) ? target : glide(c[i], target, 1.05, 0.95);  set_voice_cutoff(i, c[i])
(0x11801F60 = level_glide()·0.35 is computed and stored but no level is set: the level stays 0.65)
set_interval_mode_all(4); set_interval_all(0); voice_gains()
if launched and cleared_time < clock and count_active < budget − 1: start voice launcher.voice
UI
```
Same drone as B's (426 ms grains every 61 ms, voices 0–8, trapezoid window instead of
triangle), through per-voice resonant band-pass filters (resonance 0.8) whose centre follows an
LFO with a period of one step: Shape picks the LFO waveform (random steps / falling / triangle
/ rising), Activity its depth.

## 7. TUNNEL D — pitch-sweep burst on each onset, then the drone

**Apply 0x8C04EFB4:** `reset_defaults`; max voice index 10; `step_mult` 4.0; lag 0;
`tempo_free` 1; trigger mode 1; interval mode 4, interval 0; band filter 1 un-bypassed (hp
0.29, lp 0.94); every voice level 0.65; register 0x8C04E736; `sync_engine`.

**Tick 0x8C04E736:**
```
a = act < 0.5 ? 0.7·act/0.5 : 0.7 + 0.3·(act − 0.5)/0.5                      0x11801FB8
on trigger:
    hold_clock = sweep_start (0x11801FC0) = clock
    kind (0x11801FAC) = by rand(0, 2): 0 → 1, 1 → 3, 2 → 2                    (one draw, 1/3 each)
    beats (0x11801FB0) = by the subdivision index app+0x302: 0 → 8, 1 → 4, 2 → 2, 3 → 1, 4 → 1, 5 → 0.5
                         (FUN_080D5880 maps it to 7..2; other values leave `beats` unchanged)
    sweeping (0x11801FBC) = 1
    FUN_080BDF48(engine, window 0 (flat), first 0, end 9, len = period·0.125, onset 1, mult 0.5,
                 gain 0.65, launcher 0, follow 1, keep_interval 0, lag 1, forced 1)
step counter and step block (§2); if hold and recency == 1.0: hold_clock = clock
window(rep); recency()
if sweeping:
    p = elapsed(clock, sweep_start) / (period·beats)
    m (0x8C04F0A8) = kind 1: 0.05 + 0.09285715·p       (0.05 → 1/7: slows down)
                     kind 3: 0.25 − 0.2·p             (0.25 → 0.05: speeds up)
                     kind 2: 1/7 − 0.09285715·p       (1/7 → 0.05: speeds up)
    len (0x11801FB4) = (1 − a)·20440 + a·period·0.125
    FUN_080BDF48(engine, window 0 (flat), first 0, end 12, len, onset 1, mult = a·m + (1 − a)/7,
                 gain 0.65, launcher 0, follow 1, keep_interval 0, lag 0, forced 0)
    if elapsed(clock, sweep_start) > f2u(period·beats): sweeping = 0; sweep_start = clock
    launched = 0
else:
    m   = glide(m, 1/7, 1.0005, 0.9995);  len = glide(len, 20440, 1.0005, 0.9995)
    launched = FUN_080BD526(engine, window 2 (triangle), first 0, end 12, len, onset 1, mult m,
                            launcher 0, follow 1, keep_interval 0, forced 0)
shape_filter(); voice_gains()
every voice set_level(level_glide()·0.5)
if launched == 1 and cleared_time < clock and count_active < budget − 1: start voice launcher.voice
UI
```
After an onset, for `beats` beats, flat-windowed grains of `len` are launched every
`len·(a·m + (1 − a)/7)` samples. At Activity 1 (`a` = 1) at 120 BPM that is 3000-sample grains
every 150–750 samples (a 64–320 Hz launch rate that glides up or down over the sweep: a pitched
riser / faller, direction and range chosen at random per onset); at Activity 0 it is the plain
drone (20 440 / 2920). After the sweep, `m` and `len` drift back (0.05 % per tick) to the
drone's 1/7 and 20 440 with triangle windows on voices 0–11. The 0.65 gain of the sweep's
launches is overwritten by `voice_gains()` within 2 ticks.

## 8. State

| Address | T | Meaning |
|---|---|---|
| 0x11801E70 | b | A: C++ static-init guard (FUN_080EF4E0 / 080EF4D8) |
| 0x11801E88 | f | A: Activity at the first tick (written once, never read) |
| 0x11801E8C / +0x90 | i | A: step, step applied |
| 0x11801E94 / +0x98 | f | A: level, level applied |
| 0x8C04D200 / 0x8C04D204 | f | A: unused mix; `m` (interval multiplier from Activity) |
| 0x11801EE4 / +0xE8 | i | B: step, step applied |
| 0x11801EEC | f | B: level |
| 0x11801EF4 | f | B: `s`, smoothed Shape cutoff |
| 0x11801EF8 | f | B: `res`, smoothed resonance |
| 0x11801EFC / 0x11801F00 | f | B: `cutA` (voices 0–5), `cutB` (voices 6–11) |
| 0x11801F04 | i | B: 4-tick divider |
| 0x8C04DE90 / 0x8C04DE94 | f | B: `d` (cutoff depth), `rfloor` (resonance floor) |
| 0x11801F4C | i | C: last launched voice (copy of launcher+0x14) |
| 0x11801F50 | u | C: clock of the next envelope start |
| 0x11801F54 / +0x58 | i | C: step, step applied |
| 0x11801F5C | i | C: 2-tick divider |
| 0x11801F60 | f | C: level (stored, not applied) |
| 0x11801FAC | i | D: sweep kind 1 / 2 / 3 |
| 0x11801FB0 | f | D: sweep length in beats |
| 0x11801FB4 | f | D: grain length |
| 0x11801FB8 | f | D: `a` (Activity mapped) |
| 0x11801FBC | b | D: sweeping |
| 0x11801FC0 | u | D: sweep start clock |
| 0x11801FCC / +0xD0 | i | D: step, step applied |
| 0x11801FD4 | f | D: level |
| 0x8C04F0A8 | f | D: `m`, interval multiplier |
| 0x11802020 | i | shared: `voice_gains` 2-tick divider |
| 0x11802024 | i | shared: `shape_filter` 3-tick divider |
| 0x11802028 / 0x1180202C | f | shared: resonance, resonance target |
| 0x8C04FC94 | f | shared: `recency` |
| 0x8C04FC98 / 0x8C04FC9C | f | shared: `window_ms`, `window` (samples) |
| 0x8C04FCA0 | f | shared: Shape cutoff target `cut` |
| 0x8C00022C[12] | f | per-voice cutoff (array shared with MOSAIC) |
| 0x8C0002EC[12] | f | per-voice gain (array shared with MOSAIC) |
| 0x8C0001D4 | u | `hold_clock` (shared by all presets) |
| engine+0x5C40.. | | launcher 0 (+0x04 last, +0x0C interval, +0x14 voice, +0x3C launched) |

The registration table's "state" addresses 0x11801E9C / 0x11801F08 / 0x11801F68 / 0x11801FDC
are the four preset descriptor objects, not variables read by the tick code. All of the above
are zero in the image, and none is reset by the applies (so `m`, `len`, `cutA`… carry over
between loads; D's `len` starts at 0 and climbs to 20 440 at 0.05 % + 0.0001 per tick unless an
onset starts a sweep first — the length setter doubles anything below 1200).

## 9. Shared engine / app functions TUNNEL calls that the other notes do not cover

| Address | Meaning |
|---|---|
| FUN_080BD378 | launcher, starts the voice (§2) |
| FUN_080BD526 | launcher, returns "launched", caller starts the voice (§2) |
| FUN_080BDF48 | launcher with gain and lag arguments (§2) |
| FUN_080D7560(app, trigger, n, k) | step counter like FUN_080D7490 but with period `period · table[0x11901068][k]`; with the external clock / looper sync it returns `clock_step / table[0x11900FB8][k] mod n` |
| FUN_080E2C46(t0, n) | `ramp` (see the notation) |
| FUN_080D5880(app) | subdivision index app+0x302 → 7, 6, 5, 4, 3, 2 (else 0) |
| FUN_080C0D90(lfo, beats, samples) | LFO period `samples / beats` samples (rate per tick `1/((samples/beats)/48)`), `lfo+0x28 = beats`; no phase reset |
| FUN_080C0E48(lfo, clock, beats, samples) | the same with phase reset and `lfo+4 = 1` (already named `Lfo::set_period`) |
| FUN_080C05FE(env, clock) | start an envelope generator in mode 12 with length = the sum of its four segments |
| pointer 0x08004128 | one of the app's envelope generators (set in the constructor FUN_080DB666); which one, and who reads it for TUNNEL C: unknown |
| FUN_080BB806(engine, m) | pan mode `m` for all voices (voice+0x48) |
| FUN_080BBAEE(engine, r) | voice filter resonance for all voices |
| FUN_080BBB22(engine, i) | voice `i`'s filter resonance (float F+0xA0) |
| FUN_080BC262(engine, i) | voice `i`'s `crush_on` byte (+0x3C) |
| FUN_080BC288(engine, i, w) | voice `i`'s `window_req` (+0x428) |
| FUN_080BB1AE(engine, i, n) | voice `i`'s length through the length helper FUN_080B8616 (clamps 1200..393 216 by octaves) |
| FUN_080B7F00(voice) | byte voice+0x378 (no writer found apart from the reset) |
| FUN_080BF1AC(engine, n) | `set_tempo_length(i2f(n))` |
| FUN_080BC314(engine, x) | gain `x` for all voices |
| FUN_11A06E12 on obj+0x1700 / obj+0x173C, bytes 0x08005EA8 / 0x08005EE4 | the two band filters of the audio object: cutoffs and bypass (TUNNEL un-bypasses them; `chain-filters.md`) |
| FUN_11A06B9C(voice filter, 2) | voice filter mode 2 = band-pass output |
| app+0x570 detector (FUN_080C0BE8 / 080C0C28) | B sets attack 200 / release 3000; reader unknown |

## 10. Open points / guesses to check in the emulator

- Onset mode 0 / offset 1 is read as "the most recent onset" from MOSAIC's use of the same pair;
  the slot choice itself is in the engine process (`grain-engine.md`).
- How a half-speed voice (B, speed 3) spends its `len` (source samples vs. output samples) is
  the render's business; not re-read here.
- LFO1 (app+0x614): TUNNEL sets its rate to `48000/(sp·k)` per tick, which is far above 1 for
  ordinary tempos (e.g. 0.25 at 120 BPM in A) — it wraps every few ticks. No TUNNEL code reads
  its output; treat it as irrelevant to the sound *(guess)*.
- LFO mode 4's output is `sin(π·phase)` (0 → 1 → 0 per period), mode 2 a triangle 0 → 1 → 0,
  both times depth; the per-tick rate formula makes "period" = `samples/beats` samples.
- In A the LFO2 mode is forced back to 4 only when `sp ≥ 6000`; below that the output is
  doubled and clipped instead.
- The pan written by the launchers (0.5) is replaced at trigger time by the pan mode (3 in A,
  C, D: spread by voice index; 1 in B: centre) — from `voice-trigger.md`, not re-checked.
- The governor's budget (max voice index 10 / 8 / 10 / 10) caps the overlap: with 9 or 12
  candidate voices and 7 grains overlapping the drone fits, D's sweep and A's short-interval
  end do not (launches are simply skipped when no voice is idle or the budget is reached).

# PATTERN A–D (presets 36–39): first static reading

Status: **first static reading, not emulator-checked** (2026-12-26). Read from Ghidra's
decompile (`re/tools/fn.sh`) with every call's arguments, the compares and the table indexing
checked against the instructions in `asm.tsv`; tables read from `re/build/mc_app.elf`. Nothing
here has been run in the emulator or ported. Items marked *(guess)* are readings the code alone
does not settle.

Notation as in `preset-mosaic.md` / `preset-tunnel.md`: app = 0x0800CDBC, engine = 0x08006450,
obj = 0x08004780, `clock` = 0x11B00968, `act` / `rep` = Activity / Repeats knob values 0..1
(`*(0x080040FC)+8`, `*(0x08004104)+8`), `sp` = app+0x2F8 (float, samples per subdivided step =
`period · subdivision multiplier`; 24 000 at 120 BPM ×1; FUN_080D595C), `hold` = app+0x58
(FUN_080D5818), `shape` = app+0x60 (0..3, FUN_080D57F8), `reverse` = byte app+0x47D0
(0x0801158C), `space` = obj+0x118C (0x0800590C; the Space law's `q`, 0 below 0.01),
`budget` = engine+0x190, `kc(n, x)` = FUN_080E2B04 = `min(f2i((n−1)·x + 0.5), n−1)`,
`glide(v, t, u, d)` = toward `t`: up `v·u + 0.0001` capped at `t`, down `v·d − 0.0001` floored
at `t`.

**Summary.** PATTERN is a multi-tap delay made of **grain-engine voices 0–7 on the render's
"live path"** (`no_window = 1`: the voice plays the record buffer `interval_max + 16` samples
behind the write position; `voice-render.md` §2.4). Each voice is one tap. The four presets
share one apply and one step function and differ only in the row of an 8-entry table of tap
times (in half-steps) and in whether the per-tap low-pass is driven (A, B, C) or not (D).
Activity = number of taps (1..7), Shape = the level contour over the taps, Repeats = feedback
of the last active tap into the record buffer, Reverse = the taps become reversed half-step
grains, Hold = the taps fade out and voices 8–11 loop the frozen buffer.

## 1. Entry points and effect-specific code

| What | A | B | C | D |
|---|---|---|---|---|
| ctor (L2) | 0x080D0CE0 | 0x080D0D58 | 0x080D0DD0 | 0x080D0E48 |
| `cbA` (empty stub: LINK / UNLINK / RTS) | 0x8C052F44 | 0x8C052FE8 | 0x8C05308C | 0x8C053130 |
| per-tick callback (registered by the apply) | 0x8C052F4E | 0x8C052FF2 | 0x8C053096 | 0x8C05313A |
| apply | 0x8C052F68 | 0x8C05300C | 0x8C0530B0 | 0x8C05314C |
| variant `v` passed to the step | 0 | 1 | 2 | 3 |
| descriptor steps | 16 | 16 | 16 | 16 |

Every apply is `FUN_8C054170(); FUN_080D5660(app+0xB60, callback)`. Every callback is
`step(v, trigger)` = FUN_8C054AC4, followed in **A, B, C only** by `tap_cutoffs()` =
FUN_080D138C (D's callback does not call it; checked in asm at 0x8C05313A–0x8C05314A).

| Address | Name here | What |
|---|---|---|
| 0x8C054170 | `apply_common()` | §2 (also called by WARP's apply 0x080D1180 and by FUN_8C054060, another effect's apply) |
| 0x8C054AC4–0x8C055836 | `step(v, trigger)` | §3; also called by WARP's tick FUN_080D0ECA, presumably with `v` = 4..7 (rows 4–7 of the tap table; `v ≥ 6` use 4 taps) *(guess: WARP not read)* |
| 0x8C0543DC | `repeats(rep)` | §3.2 |
| 0x080D138C | `tap_cutoffs()` | §3.6 (A, B, C) |
| 0x8C0542AA / 0x8C054352 | window / recency helpers | present next to the step but **not called by it** (other effects) |

Data (all in L1 data, read from the ELF):

**Tap times, 0x8C055A14, float[8 variants][8 taps], in units of half a step (`sp/2`):**

| v | preset | tap 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|---|---|
| 0 | A | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
| 1 | B | 2 | 3 | 5 | 7 | 8 | 10 | 11 | 12 |
| 2 | C | 1 | 2 | 3 | 6 | 8 | 10 | 11 | 13 |
| 3 | D | 4 | 6 | 7 | 8 | 9 | 12 | 16 | 18 |
| 4–7 | (WARP) | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |

**Level contours, float[8 rows n][8 taps]; row = `n` (index of the last active tap):**

Shape 0: every target 1.0 (no table).

Shape 1, 0x8C055C14 (falling):

| n | t0 | t1 | t2 | t3 | t4 | t5 | t6 | t7 |
|---|---|---|---|---|---|---|---|---|
| 0 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| 1 | 1 | 0.5 | 0 | 0 | 0 | 0 | 0 | 0 |
| 2 | 1 | 0.66667 | 0.33333 | 0 | 0 | 0 | 0 | 0 |
| 3 | 1 | 0.75 | 0.5 | 0.25 | 0 | 0 | 0 | 0 |
| 4 | 1 | 0.8 | 0.6 | 0.4 | 0.2 | 0 | 0 | 0 |
| 5 | 1 | 0.83333 | 0.66667 | 0.5 | 0.33333 | 0.16667 | 0 | 0 |
| 6 | 1 | 0.8543 (0x3F5AB368) | 0.71429 | 0.57143 | 0.42857 | 0.28571 | 0.14286 | 0 |
| 7 | 1 | 0.875 | 0.75 | 0.625 | 0.5 | 0.375 | 0.25 | 0.125 |

Shape 2, 0x8C055B14 (hump):

| n | t0 | t1 | t2 | t3 | t4 | t5 | t6 | t7 |
|---|---|---|---|---|---|---|---|---|
| 0 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| 1 | 0.75 | 0.25 | 0 | 0 | 0 | 0 | 0 | 0 |
| 2 | 0.3333 | 1 | 0.3333 | 0 | 0 | 0 | 0 | 0 |
| 3 | 0.25 | 0.75 | 0.75 | 0.25 | 0 | 0 | 0 | 0 |
| 4 | 0.25 | 0.75 | 1 | 0.75 | 0.25 | 0 | 0 | 0 |
| 5 | 0.66667 | 0.28571 (0x3E92491B) | 1 | 1 | 0.66667 | 0.33333 | 0 | 0 |
| 6 | 0.33333 | 0.66667 | 1 | 1 | 1 | 0.66667 | 0.33333 | 0 |
| 7 | 0.28571 | 0.57143 | 0.85714 | 1 | 1 | 0.85714 | 0.57143 | 0.28571 |

(Row 5's first two entries look swapped / mistyped in the firmware; they are what the image holds.)

Shape 3, 0x8C055D14 (rising):

| n | t0 | t1 | t2 | t3 | t4 | t5 | t6 | t7 |
|---|---|---|---|---|---|---|---|---|
| 0 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| 1 | 0.66667 | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| 2 | 0.33333 | 0.66667 | 1 | 0 | 0 | 0 | 0 | 0 |
| 3 | 0.33333 | 0.66667 | 0.75 | 1 | 0 | 0 | 0 | 0 |
| 4 | 0.33333 | 0.66667 | 0.75 | 0.9 | 1 | 0 | 0 | 0 |
| 5 | 0.33333 | 0.5 | 0.66667 | 0.75 | 0.9 | 1 | 0 | 0 |
| 6 | 0.33333 | 0.5 | 0.66667 | 0.75 | 0.9 | 0.95 | 1 | 0 |
| 7 | 0.33333 | 0.5 | 0.66667 | 0.75 | 0.9 | 0.95 | 1 | 1 |

The Shape switch's jump table is 0x11900B00 = {0x8C055090 (1.0), 0x8C0557E8 (table
0x8C055C14), 0x8C0557FA (0x8C055B14), 0x8C055814 (0x8C055D14)} for shape 0, 1, 2, 3. Row 7 is
never reached by PATTERN (`n ≤ 6`, §3.3).

## 2. Apply — `apply_common()` FUN_8C054170 (identical for A–D)

In order (float arguments read from the instructions):

1. `gain_scale` (0x8C055850) = 1.0.
2. LFO app+0x614: FUN_080C0EB0(lfo, clock, 2.0): phase 0, running, rate `1/(1000/2.0)` per tick
   (2 Hz); depth 0.05 (FUN_080C0DEE). No PATTERN code reads its output *(guess: irrelevant)*.
3. `step_mult` (app+0x4B40) = 4.0 (FUN_080D54EE).
4. `reset_defaults` (FUN_080BF916): among others trigger mode 1, direction 0, speed 1x, pan
   mode 3, interval mode 4, voice filter cutoff 1 / resonance 0, feedback 0, delay off.
5. max voice index (0x0800D450, app+0x694) = 12.
6. `delay.on` (engine+0x5F94) = 0; delay / feedback band filter (engine+0x5F98)
   `set_cutoffs(hp 0.35, lp 0.8)` (FUN_11A06E12).
7. Engine **output** band filter obj+0x173C: bypass byte (0x08005EE4) = 0, `set_highpass(0.31)`
   (FUN_11A06E9A). The engine input filter obj+0x1700 is left as it is.
8. `set_trigger_mode_all(1)`; voice filter resonance 0.25 for all 12 voices (FUN_080BBAEE).
   (Whether the voice filter runs its resonant branch depends on its `mode_flag`, which the
   reset sets to 1 = plain two-pole — so the 0.25 may be inaudible *(guess)*.)
9. Voices 0–7: live path on (FUN_080B7E8A(v, 1): `no_window = 1`, `active = 1`, state 1);
   `set_level(0.65)` (stored as 0.75·0.65).
10. `hold_fade` (0x8C055858) = 1.0; `rev_fade` (0x8C05585C) = 1.0.
11. `set_interval_mode_all(0)` (FUN_080BC1DC(engine, 0)): interval maximum = the value given.
12. `sync_engine` (FUN_080E087C).

Not reset by the apply: the per-tap gains `g[8]`, the cutoffs `c[]`, the delay-level glide and
the dividers (§4) — they carry over between loads.

## 3. Tick — `step(v, trigger)` FUN_8C054AC4, every 1 ms

### 3.1 Preamble
```
if trigger: onset_clock (0x8C055840) = clock            (not read again by PATTERN)
half (0x8C055860) = sp · 0.5;  while half > 1572864.0: half *= 0.5
for i in 0..8: lag request of voice i = 0               FUN_080BB696
repeats(rep)                                            §3.2
if reverse != rev_last (0x1180248D): rev_fade = 0; rev_last = reverse
else: rev_fade = min(rev_fade + 0.01, 1.0)              (100 ms fade-in after the Reverse switch changes)
```

### 3.2 `repeats(rep)` — FUN_8C0543DC: Repeats = feedback
Two alternative feedback paths; the code fades the unused one to 0 before enabling the other:

- **voice feedback** `vfb` (engine+0x600C; setter FUN_080BF892 caps at 0.85): the output of
  voice `feedback_req` re-recorded (×2 × `vfb`, through the band filter of step 6, channels
  crossed because `pan_centred == 0`; only runs while `delay.on == 0`; `grain-engine.md` §3
  step 10);
- **engine delay feedback** `dfb` (engine+0x5F28; FUN_080BB036) with `delay.on = 1`.

```
T(k)  = k · rep · (1 − space)
fade0(x) = x > 0 ? max(0.904·x − 0.0001, 0) : (x < 0 ? min(1.096·x + 0.0001, 0) : 0)

reverse == 0 (forward):
    if dfb != 0:  delay.on = 1;  dfb = fade0(dfb)                         (delay still fading out)
    else:         delay.on = 0;
                  vfb = glide(vfb, hold ? max(0.12, T(0.85)) : T(0.55), 1.096, 0.904)
reverse == 1:
    if vfb == 0:  delay.on = 1;
                  dfb = glide(dfb, hold ? max(0.12, T(0.85)) : T(0.85), 1.096, 0.904)
    else:         vfb = fade0(vfb)                                        (delay.on unchanged)
```
So forward: voice feedback up to 0.55 at Repeats 1 (Hold: 0.12..0.85); reversed: the engine
delay with feedback up to 0.85. Space scales both down (`1 − space`; no feedback at Space 1).
Which voice / what delay time: §3.5.

### 3.3 Taps (forward, `reverse != 1`)
```
if !hold:
    hold_fade = min(hold_fade + 0.001, 1.0)
    for i in 0..8:
        pan mode of voice i = 3                                          FUN_080BB7E2
        interval_max(i) = f2i(tap[v][i] · half)                          FUN_080BB422 (cap 0x17FFF0)
        live(i) = (v < 6 or i < 4) and i < budget − 2                    FUN_080B7E8A(voice i, live)
else:                                                                    Hold
    hold_fade = max(hold_fade − 0.09, 0)
    if hold_fade == 0:
        launched = FUN_080BD526(engine, window 2 (triangle), first 8, end 12, len = sp, onset 1,
                                mult 0.5, (1.2: unused slot), launcher 0, 1, follow 1,
                                keep_interval 0, forced 0)
        if launched and count_active < budget − 1:  k = launcher.voice (engine+0x5C54)
            pan mode(k) = 1 (centre); live(k) off; set_voice_gain(k, 1.0); start voice k (FUN_080BA2F0)
        set_direction_all(0)
```
Each live tap `i` outputs the input delayed by `tap[v][i]·half + 16` samples (a change of the
delay cross-fades over ~143 samples; no pitch glide). PATTERN (`v < 6`) uses all 8 voices as
long as the governor's budget is ≥ 10.

In Hold the live taps stay on but their level targets are multiplied by `hold_fade` (§3.4), so
they fade out, and once `hold_fade` reaches 0 (12 ticks) voices 8–11 play triangle grains of
one step (`sp` samples) from the record position of the most recent onset, a new one every
`sp/2` (launcher interval `len·mult`), centred — a 2×-overlapped loop of the frozen buffer.
Leaving Hold raises `hold_fade` by 0.001 per tick (1 s).

Tap times do not follow the knobs during Hold (the `interval_max` writes are in the non-Hold
branch only).

### 3.3r Taps (reversed, `reverse == 1`)
```
for i in 0..8:
    interval_max(i) = min(f2i(tap[v][i] · half), f2i(1572864.0 − half));  live(i) off
set_direction_all(1)
if !hold:
    hold_fade = max(hold_fade + 0.001, 1.0)     ← asm 0x8C054CB2..CDA: the compare selects the
                                                  larger value, so hold_fade grows without bound
                                                  while reversed (firmware quirk; harmless here
                                                  because no voice is live)
    free = budget − count_active
    for i in 0..8:
        onset_follow(i) = 0
        if voice i idle and free > 0 and (v < 6 or i < 4) and i < budget − 2:
            length(i) = f2i(i2f(f2i(sp)) · 0.5)        (half a step; helper clamps 1200..393216)
            start voice i;  free −= 1
        if window(i) != 3: window_req(i) = 3           (3 = rising ramp)
else:
    hold_fade = max(hold_fade − 0.09, 0)
    if hold_fade == 0:
        launched = FUN_080BD526(... same arguments as forward Hold ...)
        if launched and count_active < budget − 1: pan mode(k) = 1; start voice k
```
Reversed, every tap is a one-shot grain (trigger mode 1) of half a step, played backwards with
a rising-ramp window ("reverse swell"), re-started in the tick after it ends, reading `interval
= tap[v][i]·half` behind its normal start position; pan by pan mode 3. A long `hold_fade`
(quirk above) delays the Hold loop after a long time in Reverse: it must first fall by 0.09 per
tick to 0. In reversed Hold voices 0–7 are not re-started (they finish and stop) and voices
8–11 loop as in forward Hold, but backwards (direction 1) and without the gain / live-path
writes.

### 3.4 Number of taps and levels (both directions)
```
hold_last (0x1180248C) = hold
n (0x8C055838) = kc(v < 6 ? 7 : 3, act) = min(f2i(6·act + 0.5), 6)       → 0..6: taps 0..n active (1..7 taps)
for i in 0..8: target[i] (0x8C0558B4) = shape 0: 1.0; 1: FALL[n][i]; 2: HUMP[n][i]; 3: RISE[n][i]
for i in 0..8: if voice i is live (byte voice+0x278 == 1): target[i] *= hold_fade
every 3rd tick (divider 0x11802490), for i in 0..8:
    if i > n:  g[i] = g[i] > 0 ? max(0.99·g[i] − 0.0001, 0) : (g[i] < 0 ? min(1.01·g[i] + 0.0001, 0) : g[i])
               set_voice_gain(i, g[i])
    else:      g[i] = glide(g[i], target[i], 1.01, 0.99)
               set_voice_gain(i, g[i] · gain_scale · rev_fade)            gain_scale = 1.0 in PATTERN
    set_level(voice i, (1 − 0.1·n) · level_glide())                       FUN_080BA43A (× 0.75 inside)
```
`g` = 0x8C0558E4[8]. The eighth tap (index 7) is never active in PATTERN. `level_glide()` =
FUN_080D634E (1.0 unless the looper plays). So the per-tap amplitude is `g[i] · 0.75 · (1 −
0.1 n)`: with one tap 0.75, with seven 0.30 each. Level changes are slow: 1 % per 3 ms (a tap
needs ~1 s to fade in from 0 or out to 0); the engine also ramps voice gains over each block.

### 3.5 Feedback tap, engine delay time and level
```
dly (0x8C055854) = half · tap[v][n];  while dly > 32767.0: dly *= 0.5
lvl (0x11802494) = glide(lvl, min(2·rep, 1) · 0.9 · (1 − space), 1.096, 0.904)
set_delay_level(lvl)                                                      FUN_080BA6F6
every 10th tick (divider 0x11802498):
    delay.set_times_samples(f2i(dly), f2i(dly) + 5)                       FUN_11A06982 (engine+0x5E78)
    feedback_req (engine+0x6000) = n
```
Forward: the **last active tap** (voice `n`, the longest delay) is the one fed back into the
record buffer, so the whole tap pattern repeats with a period of `tap[v][n]·half` and each
repeat is scaled by the feedback (and darkened by the hp 0.35 / lp 0.8 band filter, left and
right swapped each pass). Changing `n` cross-fades the feedback source (engine side). The fed
signal is the voice's block output after pan, before the voice gain, doubled (per
`grain-engine.md`), so the loop gain is about `2 · vfb · pan gain` — independent of the tap's
level contour *(not re-derived here)*.

Reversed: the engine delay (on the engine output) runs with both lines at the last active
tap's time (R = L + 5 samples; times above 32 767 samples are halved until they fit), level
`0.9·min(2·rep, 1)·(1 − space)` and feedback `0.85·rep·(1 − space)`. The delay level is written
in forward mode too but the delay is off there.

### 3.6 Tail (UI) and `tap_cutoffs()` — FUN_080D138C (A, B, C only)
The rest of the step writes the LED ring buffer `*(0x08004120)` and 0x0800D5F8..0x0800D604
(meters at tap times 1..3 of row `v`); not audio.

```
every 3rd tick (divider 0x1180249C), for i in 0..8:
    if !hold:  c[i] = glide(c[i], 0.83·target[i] + 0.47·(1 − target[i]), 1.001, 0.999)
    else:      c[i] = glide(c[i], 0.6, 1.0001, 0.9999)
    set_voice_cutoff(i, c[i])                                             FUN_080BB8C4
```
`c` = 0x8C00022C[] (the per-voice cutoff array shared with MOSAIC / TUNNEL); cutoff law `coef =
0.5^((1 − c)·8)`: a full-level tap gets 0.83 (coef 0.39, roughly 3.8 kHz), a silent one 0.47
(coef 0.053, roughly 400 Hz), Hold 0.6. So in A–C quieter taps are darker — in Shape 1 the
echoes get darker as they decay, in Shape 3 brighter as they swell. The glide is very slow
(0.1 % per 3 ms). `target` is the value after the `hold_fade` multiply. **D never writes the
cutoffs**: its taps keep the reset's cutoff 1.0 (fully open).

## 4. What each preset does

All four: taps `i = 0..n` at `tap[v][i] · sp/2 (+16 samples)`, `n = min(f2i(6·act + 0.5), 6)`;
1x speed, forward (unless Reverse), no modulation and no randomisation anywhere in the forward
path (the only draws are inside the launcher / trigger in Hold and Reverse).

| | A | B | C | D |
|---|---|---|---|---|
| tap times in half-steps (first 7 used) | 1 2 3 4 5 6 7 | 2 3 5 7 8 10 11 | 1 2 3 6 8 10 11 | 4 6 7 8 9 12 16 |
| at 120 BPM, subdivision ×1 (ms) | 250 … 1750, even | 500 750 1250 1750 2000 2500 2750 | 250 500 750 1500 2000 2500 2750 | 1000 1500 1750 2000 2250 3000 4000 |
| per-tap low-pass | by level (§3.6) | by level | by level | none (open) |

- **Knobs.** Activity: number of taps 1..7 (thresholds at act = 1/12, 3/12, … 11/12), which
  also sets the feedback period (last tap) and the per-tap level `0.75·(1 − 0.1 n)`. Repeats:
  feedback (§3.2) and, reversed, the delay level. Shape: level contour 0 flat / 1 falling / 2
  hump / 3 rising (§1 tables). Time / subdivision and tempo: only through `sp` (tap spacing =
  `sp/2`). Space: scales feedback and delay level by `1 − space` (plus its normal reverb law).
  Filter, Mix: not read by PATTERN's code (global chain only).
- **Pan.** Pan mode 3 is written for voices 0–7 every forward tick, but pan is only computed at
  a trigger and live taps are never triggered: a live tap keeps the pan its voice last got
  (after a Reverse pass, or from a previous preset with pan mode 3: voice `i` of 12 →
  `0.5 ∓ i/24`: 0.5, 0.542, 0.417, 0.625, 0.333, 0.708, 0.25, 0.792 for taps 0..7, alternating
  sides and widening; equal-power `gain_l = sin`, `gain_r = cos`). *(guess: treat the taps as
  spread this way.)* Hold-loop voices 8–11 are centred.

## 5. State

| Address | T | Meaning |
|---|---|---|
| 0x8C055838 | i | `n`, index of the last active tap (0..6) |
| 0x8C055840 | u | clock of the last trigger (written, not read by PATTERN) |
| 0x8C055850 | f | `gain_scale` (1.0 from the apply; WARP writes it) |
| 0x8C055854 | f | `dly`, engine delay time in samples |
| 0x8C055858 | f | `hold_fade` (1 normal, 0 in Hold; grows above 1 in Reverse) |
| 0x8C05585C | f | `rev_fade` (0 → 1 in 100 ticks after a Reverse change) |
| 0x8C055860 | f | `half` = `sp/2` |
| 0x8C0558B4[8] | f | per-tap level targets |
| 0x8C0558E4[8] | f | per-tap gains `g` |
| 0x8C00022C[8] | f | per-tap cutoffs `c` (shared array) |
| 0x1180248C | b | Hold copy (written, not read here) |
| 0x1180248D | b | last Reverse value |
| 0x11802490 | i | 3-tick divider (gains) |
| 0x11802494 | f | engine delay level glide |
| 0x11802498 | i | 10-tick divider (delay time, feedback voice) |
| 0x1180249C | i | 3-tick divider (cutoffs) |
| engine+0x600C / +0x6000 | w | voice feedback amount / requested feedback voice |
| engine+0x5F28 / +0x5F94 | w / b | engine delay feedback / `delay.on` |
| engine+0x5C40.. | | launcher 0 (Hold loop; +0x14 = voice) |
| voice+0x1CC / +0x278 | w / b | tap delay (`interval_max`) / live path flag |

0x11802234, 0x11802278, 0x118022BC, 0x11802300 (the registration table's "state") are the four
preset descriptor objects; the ctors only fill the shared fract constants at 0x11802200.. and
register. The 0x8C0558xx variables are zero in the image.

## 6. Shared engine / app functions PATTERN calls that the other notes do not cover (or only name)

| Address | Meaning |
|---|---|
| FUN_080B7E8A(voice, x) used as a tap | live path switch; with `interval_max` as the tap delay (`voice-render.md` §2.4). PATTERN is the first effect read that uses it as its sound source |
| FUN_080BC1DC(engine, 0) | interval mode 0 for all: FUN_080B8784 then stores the value as is (cap 0x17FFF0) |
| FUN_080BB7E2(engine, i, m) | pan mode of voice i (voice+0x48; FUN_080B8258) |
| FUN_080BC2CA(engine, i) | voice i's current `window` (+0x424) |
| FUN_080BF87A(engine) / FUN_080BF892(engine, x) | get / set the voice feedback amount (engine+0x600C, cap 0.85) |
| engine+0x6000 written directly | `feedback_req`: which voice is fed back |
| FUN_080BB036(engine, x) | engine delay feedback (0 during the clock's first 2 s) |
| FUN_11A06982(delay, l, r) | engine delay times in samples (cap 0x7FF0) |
| FUN_080C0EB0(lfo, clock, hz) | LFO: phase 0, run, `+0x18 = hz`, rate `1/(1000/hz)` per tick |
| FUN_11A06E9A(obj+0x173C, k) + byte 0x08005EE4 | engine output band filter: high-pass 0.31, un-bypassed |

## 7. Open points / guesses to check in the emulator

- The pan of live taps (§4): no code path sets it while the voice is live.
- The feedback loop gain and where exactly the fed-back voice signal is taken (after pan, before
  gain) are from `grain-engine.md`, not re-read.
- Reverse: the exact read position of the reversed grains (`start − start_offset − interval`
  with `onset_follow = 0`) is the trigger's business; described here only as "half-step chunk,
  `interval` back, backwards, rising window".
- `f2i` rounding (0x0402101C vs 0x04020FD8) is taken as truncation in `kc` and the tap times.
- Voice filter: resonance 0.25 is set, but whether the resonant branch is active (`mode_flag`)
  was not checked; the cutoff law is the engine's.
- Budget: with max voice index 12 the governor normally gives ≥ 10, so all 8 taps are live; under
  load taps `i ≥ budget − 2` are switched off.
- WARP's use of the same step (`v` = 4..7, `gain_scale`, 4 taps for `v ≥ 6`) is inferred from
  the `v < 6` tests and the caller FUN_080D0ECA, not read.
- Shape-2 row 5 of the contour table (0.667, 0.286, 1, 1, 0.667, 0.333) is irregular; kept as is.

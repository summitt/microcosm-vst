# WARP A–D (presets 40–43): first static reading

Status: **first static reading, not emulator-checked** (2026-12-26). Read from Ghidra's
decompile (`re/tools/fn.sh`) with every call's arguments, the launcher stack layouts and the
Shape switches checked against the instructions in `asm.tsv`; tables and jump tables read from
`re/build/mc_app.elf`. Nothing here has been run in the emulator or ported. Items marked
*(guess)* are readings that the code alone does not settle.

Notation as in `preset-mosaic.md` / `preset-tunnel.md`: app = 0x0800CDBC, engine = 0x08006450,
obj = 0x08004780, `clock` = 0x11B00968 (samples, wraps at 86 400 000), `elapsed(c, t)` = `c − t`
wrapped once. `act` / `rep` = Activity / Repeats knob values 0..1 (`*(0x080040FC)+8`,
`*(0x08004104)+8`). `sp` = app+0x2F8 (float, samples per subdivided step; FUN_080D595C),
`hold` = app+0x58 (FUN_080D5818), `shape` = app+0x60 (integer 0..3; FUN_080D57F8), `reverse` =
byte app+0x47D0 (0x0801158C), `space` = obj+0x118C (0x0800590C), `det` = app+0x2B8 (0x0800D074,
the float detector's output), `budget` = engine+0x190 (0x080065E0), `hold_clock` = 0x8C0001D4.
`glide(v, t, u, d)` = toward `t`: up `v·u + 0.0001` capped at `t`, down `v·d − 0.0001` floored
at `t`. `level_glide()` = FUN_080D634E (1.0 unless the looper plays).

## 0. What WARP is

WARP is **the PATTERN multi-tap delay engine with four add-ons**. PATTERN A–D and WARP A–D share
one apply (FUN_8C054170) and one per-tick function (**FUN_8C054AC4(mode, trigger)**, mode 0–3 =
PATTERN A–D, 4–7 = WARP A–D). The taps are **grain voices 0–7 switched to the engine's "live
path"** (`no_window = 1`, `voice-render.md` §2.4): such a voice plays the record buffer
`interval_max` samples late (no pitch, no window, cross-fading over ~143 samples when the delay
changes), then goes through its own voice filter, pan gains and gain. The repeats come from the
engine's **voice feedback** (`grain-engine.md` §3 step 10): the output of the last active tap is
written back into the record buffer. The engine delay line is **off** in forward play and used
only in Reverse. WARP's rows of the tap table are all `1..8` (evenly spaced taps, half a step
apart); PATTERN's rows are the rhythmic ones.

| Preset | Add-on on top of the taps |
|---|---|
| A | every tap's low-pass cutoff follows the input envelope (Shape = attack / release) |
| B | every tap is a band-pass with a new random cutoff and resonance each half step |
| C | 1–3 taps + grain voices 8–10 replaying the last step with a rate that glides 1 → 0.5 or 0.5 → 1 (direction flips at each onset) |
| D | 1–3 taps cross-faded by a slow LFO against grain voices 8–10 replaying the last two steps an octave up |

## 1. Entry points and code

The `cbA` column of `preset_registrations.tsv` is an **empty stub** in all four (LINK / UNLINK /
RTS). The real per-tick callback is the function that follows it, registered by the apply with
FUN_080D5660(app, app+0xB60, cb) and called every 1 ms tick with `(trigger, det)`.

| What | A | B | C | D |
|---|---|---|---|---|
| ctor | 0x080D11AC | 0x080D1224 | 0x080D129C | 0x080D1314 |
| stub (`cbA`) | 0x080D0EC0 | 0x8C053220 | 0x8C0535FC | 0x8C053BA0 |
| per-tick callback | 0x080D0ECA–0x080D117E | 0x8C05322A–0x8C053550 | 0x8C053606–0x8C053B14 | 0x8C053BAA–0x8C05405E |
| apply (`cbB`) | 0x080D1180 | 0x8C053552 | 0x8C053B16 | 0x8C054060 |
| mode passed to the shared tick | 4 | 5 | 6 | 7 |
| descriptor steps | 16 | 16 | 16 | 16 |

Shared with PATTERN:

| Address | Name here | Used by | What |
|---|---|---|---|
| 0x8C054170 | `apply_common()` | all 8 | §2.1 |
| 0x8C054AC4 | `taps_tick(mode, trigger)` | all 8 | §2.2 |
| 0x8C0543DC | `feedback(rep)` | `taps_tick` | §2.3 |
| 0x080D138C | `tap_cutoffs()` | PATTERN A–C, WARP C, D | §2.4 (not A, B: they drive the cutoffs themselves) |
| 0x8C054352 | `recency()` | WARP C | `0x8C055844 = 1 − elapsed(clock, t_on)/0x8C05584C` while inside, else 0. Written, **never read** |
| 0x8C0542AA | — | nobody (no xref) | `ms = rep < 0.5 ? 450 + 4550·rep/0.5 : 5000 + 20000·(rep − 0.5)/0.5`; dead code |

Jump tables: 0x11900B00 (`taps_tick` Shape: 0x8C055090, 0x8C0557E8, 0x8C0557FA, 0x8C055814),
0x119007E0 (A's Shape: 0x080D10FE, 0x080D112A, 0x080D1148, 0x080D1162).

### Tables (float32, read from the ELF)

Tap delay multipliers `M[mode][i]`, 0x8C055A14 + 0x20·mode + 4·i (tap delay = `M · base`, `base`
= half a step):

| mode | addr | i = 0..7 |
|---|---|---|
| 0 PATTERN A | 0x8C055A14 | 1 2 3 4 5 6 7 8 |
| 1 PATTERN B | 0x8C055A34 | 2 3 5 7 8 10 11 12 |
| 2 PATTERN C | 0x8C055A54 | 1 2 3 6 8 10 11 13 |
| 3 PATTERN D | 0x8C055A74 | 4 6 7 8 9 12 16 18 |
| 4–7 WARP A–D | 0x8C055A94, AB4, AD4, AF4 | 1 2 3 4 5 6 7 8 (all four rows) |

Tap gain targets by Shape, row `N` (the Activity index, §2.2), column = tap `i`:

Shape 0: every tap 1.0 (no table).

Shape 1, `T1` at 0x8C055C14 + 0x20·N (decaying):
```
N=0  1   0       0       0       0       0       0       0
N=1  1   0.5     0       0       0       0       0       0
N=2  1   0.6667  0.3333  0       0       0       0       0
N=3  1   0.75    0.5     0.25    0       0       0       0
N=4  1   0.8     0.6     0.4     0.2     0       0       0
N=5  1   0.8333  0.6667  0.5     0.3333  0.1667  0       0
N=6  1   0.8543  0.7143  0.5714  0.4286  0.2857  0.1429  0        (0.8543 is the firmware's value, not 0.8571)
N=7  1   0.875   0.75    0.625   0.5     0.375   0.25    0.125    (row never used: N ≤ 6)
```
Shape 2, `T2` at 0x8C055B14 + 0x20·N (swell and fade):
```
N=0  1       0       0       0       0       0       0       0
N=1  0.75    0.25    0       0       0       0       0       0
N=2  0.3333  1       0.3333  0       0       0       0       0
N=3  0.25    0.75    0.75    0.25    0       0       0       0
N=4  0.25    0.75    1       0.75    0.25    0       0       0
N=5  0.6667  0.2857  1       1       0.6667  0.3333  0       0        (0.6667, 0.2857 as stored: looks like a typo for 0.3333, 0.6667)
N=6  0.3333  0.6667  1       1       1       0.6667  0.3333  0
N=7  0.2857  0.5714  0.8571  1       1       0.8571  0.5714  0.2857   (never used)
```
Shape 3, `T3` at 0x8C055D14 + 0x20·N (rising):
```
N=0  1       0       0       0       0       0       0       0
N=1  0.6667  1       0       0       0       0       0       0
N=2  0.3333  0.6667  1       0       0       0       0       0
N=3  0.3333  0.6667  0.75    1       0       0       0       0
N=4  0.3333  0.6667  0.75    0.9     1       0       0       0
N=5  0.3333  0.5     0.6667  0.75    0.9     1       0       0
N=6  0.3333  0.5     0.6667  0.75    0.9     0.95    1       0
N=7  0.3333  0.5     0.6667  0.75    0.9     0.95    1       1        (never used)
```

## 2. The shared multi-tap engine

### 2.1 `apply_common()` — FUN_8C054170

```
duck (0x8C055850) = 1.0
LFO1 (app+0x614): phase 0, rate 1/(1000/2.0) per tick (2 Hz; FUN_080C0EB0(lfo, clock, 2.0)), depth 0.05
     (its output 0x0800D3EC is read by HAZE only: irrelevant here)
step_mult (app+0x4B40) = 4.0                                   FUN_080D54EE
reset_defaults()                                               FUN_080BF916
max voice index (0x0800D450) = 12
delay.on (0x0800C3E4) = 0
delay / feedback band filter (engine+0x5F98): set_cutoffs(hp 0.35, lp 0.8)      FUN_11A06E12
band filter 2 (obj+0x173C): un-bypass (0x08005EE4 = 0), set_highpass(0.31)      FUN_11A06E9A
set_trigger_mode_all(1)
set_resonance_all(0.25)          (a resonance > 0 also clears the filters' `mode_flag`: the voice
                                  filters become the resonant two-pole, low-pass output)
voices 0..7: live path on (FUN_080B7E8A(v, 1): no_window = 1, active = 1, state 1); set_level(0.65)
fade (0x8C055858) = 1.0;  xf (0x8C05585C) = 1.0
set_interval_mode_all(0)         (mode 0: `interval_max` = the value given to FUN_080BB422)
sync_engine()                                                  FUN_080E087C
```
A adds nothing. B: voices 0..7 filter mode 2 (band-pass, `s0 − s1`; FUN_11A06B9C on voice+0x4EC).
C: max voice index 12 again. D: max voice index 12; `tempo_free` = 1 for voices 8..11
(FUN_080BB3CA); voices 8..11 rate 2.0 with `frac_rate` = 1 (FUN_080BBCE0) and cutoff 0.7.

### 2.2 `taps_tick(mode, trigger)` — FUN_8C054AC4

```
if trigger: t_on (0x8C055840) = clock
base (0x8C055860) = 0.5·sp;  while base > 1572864.0: base *= 0.5          half a step, in samples
voices 0..7: lag_req = 0                                                   FUN_080BB696
feedback(rep)                                                              §2.3
if reverse == reverse_seen (0x1180248D): xf = min(xf + 0.01, 1)
else: xf = 0; reverse_seen = reverse                 (the taps fade in over 100 ticks after a Reverse change)

--- forward (reverse != 1) ---
if hold == 1:
    fade = max(fade − 0.09, 0)                                             12 ticks to 0
    if fade == 0:
        r = FUN_080BD526(engine, window 2 (triangle), first 8, end 12, len = sp, onset 1, mult 0.5,
                         (1.2 unused), launcher 0 (engine+0x5C40), (1), follow 1, keep_interval 0, forced 0)
        if r == 1 and count_active() < budget − 1:
            v = launcher0.voice;  pan_mode(v) = 1 (centre);  live(v) off;  set_voice_gain(v, 1.0);  start(v)
        set_direction_all(0)
else:
    fade = min(fade + 0.001, 1.0)                                          1 s back to 1
    for i in 0..8:
        pan_mode(i) = 3                                                    FUN_080BB7E2 (voice+0x48)
        set_interval_max(i, f2i(M[mode][i]·base))                          FUN_080BB422: the tap's delay
        live(i) = (mode < 6 or i < 4) ? (i < budget − 2) : 0               FUN_080B7E8A

--- reverse (reverse == 1) ---
for i in 0..8: set_interval_max(i, min(f2i(base·M[mode][i]), f2i(1572864.0 − base)));  live(i) off
set_direction_all(1)
if hold == 1:
    fade = max(fade − 0.09, 0)
    if fade == 0: the same FUN_080BD526 call; if r == 1 and count_active() < budget − 1:
                  pan_mode(v) = 1; start(v)             (no gain write, no direction change)
else:
    fade = max(fade + 0.001, 1.0)                      (as coded: snaps to ≥ 1 and keeps growing by 0.001
                                                        a tick; harmless — `fade` only scales live voices)
    free = budget − count_active()
    for i in 0..8:
        onset_follow(i) = 0
        if idle(i) and free > 0 and (mode < 6 or i < 4) and i < budget − 2:
            set_length(i, f2i(0.5·i2f(f2i(sp))));  start(i);  free −= 1    FUN_080BB1AE, FUN_080BA2F0
        if window(i) != 3: window_req(i) = 3 (rising ramp)                 FUN_080BC2CA / FUN_080BC288

--- both ---
hold_seen (0x1180248C) = hold                                              (written, never read)
N (0x8C055838) = min(f2i((n − 1)·act + 0.5), n − 1),  n = 7 if mode < 6 else 3        FUN_080E2B04
                                                       → A, B: N = 0..6;  C, D: N = 0..2
for i in 0..8: tg[i] (0x8C0558B4) = shape 0: 1.0 | 1: T1[N][i] | 2: T2[N][i] | 3: T3[N][i]
for i in 0..8: if no_window(i) == 1: tg[i] *= fade
every 3rd tick (counter 0x11802490):
    for i in 0..8:
        if i > N:  g[i] (0x8C0558E4) = toward 0 (×0.99 − 0.0001, or ×1.01 + 0.0001 if negative);  set_voice_gain(i, g[i])
        else:      g[i] = glide(g[i], tg[i], 1.01, 0.99);  set_voice_gain(i, g[i]·duck·xf)
        voice i: set_level(level_glide()·(1 − 0.1·N))
dly (0x8C055854) = base·M[mode][N];  while dly > 32767.0: dly *= 0.5
dl (0x11802494) = glide(dl, min(2·rep, 1)·0.9·(1 − space), 1.096, 0.904);  set_delay_level(dl)   FUN_080BA6F6
every 10th tick (counter 0x11802498):
    delay.set_samples(f2i(dly), f2i(dly) + 5)                              FUN_11A06982 (left, right)
    engine.feedback_req (engine+0x6000) = N                                 the tap whose output is fed back
UI: ring *(0x08004120) ← min(4·(0x0800C990), 1); app+0x83C..+0x848 LED meters read back at the first
    taps' delays (FUN_080C96D2)                                             not audio
```

So, forward and not held:
- **Taps.** Tap `i` (voice `i`) = the engine input `(i + 1)·sp/2` samples ago (WARP; `M[mode][i]·sp/2`
  in general), re-written every tick, so a tempo / subdivision change moves the taps with a
  ~3 ms cross-fade (no pitch glide). Activity selects how many sound: taps `0..N`, i.e.
  **1–7 taps in A and B (`N = round(6·act)`), 1–3 in C and D (`N = round(2·act)`)**. In C and D
  only voices 0–3 are live at all; voices 4–7 are switched to grain mode and never started.
- **Gain** of tap `i ≤ N`: the Shape table value (Shape 0 = all equal), slewed 1 % per 3 ticks
  (≈ 0.3 s), times `duck` (1.0 except in D) and the Reverse cross-fade `xf`. Taps above `N` fade
  to 0 at the same rate. Every tap's level is `0.75·level_glide()·(1 − 0.1·N)` (set_level's own
  0.75): more taps, quieter — 1.0 at N = 0 down to 0.4 at N = 6.
- **Pan**: `pan_mode` 3 is written every tick, but a live voice never triggers, and the pan gains
  are only computed by a trigger (`voice-trigger.md` §2 step 14). So the taps keep the pan gains
  the voices last had (centre after power-on; mode 3's index spread — even voices left of centre
  by `i/24`, odd voices right — once the voices have been triggered, e.g. after Reverse was used).
  *(guess: the intent is the mode 3 spread; treat the taps as alternating slightly left / right.)*
- **Filter**: each tap's voice filter (resonant two-pole low-pass, resonance 0.25 from the
  apply), cutoff from §2.4 (C, D) or from the preset (A, B).
- **Hold**: the live taps fade out (`tg·fade`, then the 1 % slew) and triangle-windowed grains of
  one step, launched every half step on voices 8–11 from the last onset (onset follow, mode 0 /
  offset 1), take over at gain 1.0, centre pan: a two-fold overlapped loop of the frozen audio.
  Releasing Hold fades the taps back in over ~1 s.
- **Reverse**: voices 0–7 (0–3 in C, D) stop being live taps and become grains: reverse
  direction, length half a step, rising-ramp window (code 3), interval = the tap delay (capped so
  that it stays inside the 1 572 864-sample record buffer), no onset follow (start = write
  position), trigger mode 1; each is restarted as soon as it goes idle. So each tap plays
  consecutive half-step chunks backwards, `M·base` late, each with a ramp-up envelope.

### 2.3 `feedback(rep)` — FUN_8C0543DC

`df` = the engine delay's feedback gain (engine+0x5F28 as float), `fb` = the engine's voice
feedback (engine+0x600C; FUN_080BF87A / FUN_080BF892, capped at 0.85).
```
forward (reverse == 0):
    if df != 0:  delay.on = 1;  df = toward 0 (×0.904 − 0.0001);  set_delay_feedback(df)     (leaving Reverse)
    else:        [hold off: delay.on = 0]
                 target = hold ? max(0.12, 0.85·rep·(1 − space)) : 0.55·rep·(1 − space)
                 fb = glide(fb, target, 1.096, 0.904);  set_feedback(fb)
reverse:
    if fb != 0:  fb = toward 0 (×0.904 − 0.0001);  set_feedback(fb)                            (entering Reverse)
    else:        delay.on = 1
                 target = hold ? max(0.12, 0.85·rep·(1 − space)) : 0.85·rep·(1 − space)
                 df = glide(df, target, 1.096, 0.904);  set_delay_feedback(df)
```
**Forward repeats** = the voice feedback of `grain-engine.md` §3 step 10 (it only runs while the
delay is off): per sample, the previous output block of voice `feedback_req = N` (after its
filter and pan gains, before its gain / level), doubled, times `fb`, through the band filter
engine+0x5F98 (hp 0.35, lp 0.8), is added to the engine input **with the channels crossed**
(`pan_centred` = 0) before it is recorded. Changing `N` cross-fades the source voice (0x346DC per
sample). Consequences: the whole tap pattern repeats every `(N + 1)·sp/2`; each pass is
multiplied by about `2·fb·pan_gain` = `1.1·rep·(1 − space)·0.707` at centre pan (≈ 0.78 at
Repeats 1, Space 0: always decays), band-limited once more and by the last tap's filter, and
swaps left / right. The Shape gains do not affect the feedback (it is taken before the voice
gain); the last tap's cutoff does. **Space reduces the feedback** (`1 − space`) on top of its
global reverb role.

**Reverse repeats** = the engine delay (`grain-engine.md` §4) on the engine output: time `dly`
= the last active tap's delay, halved until ≤ 32 767 samples (right channel 5 samples longer),
feedback `0.85·rep·(1 − space)`, level `min(2·rep, 1)·0.9·(1 − space)`. In forward play `dl` and
the delay times are still computed but the delay is off.

### 2.4 `tap_cutoffs()` — FUN_080D138C (WARP C, D; PATTERN A–C)

Every 3rd tick (counter 0x1180249C), for voices 0..7, `c` = 0x8C00022C[i] (MOSAIC's cutoff array):
```
hold off: c = glide(c, 0.83·tg[i] + 0.47·(1 − tg[i]), 1.001, 0.999)
hold on:  c = glide(c, 0.6, 1.0001, 0.9999)
set_voice_cutoff(i, c)                                    FUN_080BB8C4 (coef = 0.5^(8(1 − c)))
```
A tap's cutoff follows its gain target: 0.83 for a full-level tap down to 0.47 for a silent one
(quiet taps are darker). The slew is very slow (0.1 % per 3 ms). The array is not initialised by
the apply (it carries over from the previous preset; 0 after boot, so the taps open slowly).

## 3. The four presets

**Knobs common to all four.** Activity = number of taps (§2.2). Repeats = feedback (§2.3).
Shape = tap gain contour (tables) — and in A also the envelope follower's times. Time /
subdivision and tempo act through `sp` (tap spacing `sp/2`; C/D grain lengths; D's LFO period).
Space scales the feedback by `1 − space` (plus its global role). Filter and Mix are not read by
this code (global chain only). The step counter (FUN_080D7490) is only used for B's random
draws, D's timed onsets and LEDs.

### 3.1 WARP A — envelope-following filter on the taps

Apply 0x080D1180: `apply_common()`, register 0x080D0ECA.

Tick 0x080D0ECA:
```
taps_tick(4, trigger)
set_onset_window(f2i(N·(0.5·sp)))                                        FUN_080B79D2
if shape != shape_seen (0x11802344):                                      detector app+0x2BC (FUN_080C0BE8 / 0C28)
    shape 0: attack 30,  release 25000
    shape 1: attack 5,   release 200
    shape 2: attack 360, release 360
    shape 3: attack 200, release 20
    shape_seen = shape
duck = 1.0;  d (0x8C05583C) = det
for i in 0..8:
    c[i] (0x8C055914) = glide(c[i], 0.72·d/1.0 + 0.28, 1.1, 0.9);  set_voice_cutoff(i, c[i])
set_resonance_all(0.5)
```
The detector (`preset-mosaic.md` §4.3) follows the normalised input level once per tick;
`attack` / `release` are half-lives in ticks (gain `0.5^(1/t)`). All eight tap filters share one
cutoff, `0.28 + 0.72·det` (closed 0.28 in silence, fully open at full level), slewed 10 % per
tick, resonance 0.5: an auto-wah on the repeats. Shape: 0 = opens in 30 ms and stays open (25 s
release); 1 = fast wah (5 / 200 ms); 2 = slow swell (360 / 360 ms); 3 = slow to open, shuts
quickly (200 / 20 ms). `shape_seen` is 0 after boot and is not reset by the apply, so with Shape
0 at load the detector keeps the times it had (the common apply's 100 / 100) until Shape is
moved. `tap_cutoffs()` is not called.

### 3.2 WARP B — random band-pass per half step

Apply 0x8C053552: `apply_common()`; voices 0..7 filter mode 2 (band-pass); register 0x8C05322A.

Tick 0x8C05322A:
```
taps_tick(5, trigger)
step (0x1180238C) = FUN_080D7490(app, trigger, 4, 0.5)       4 steps of sp/2 (= one tap spacing), restarted by an onset
if step != step_seen (0x11802390):
    for i in 0..8: ct[i] (0x8C055944) = rand(15, 75)/100.0    8 draws
    for i in 0..8: rt[i] (0x8C0559A4) = rand(0, 65)/100.0     8 draws, after the cutoffs
    step_seen = step
for i in 0..8:
    c[i] (0x8C055914) = glide(c[i], ct[i], 1.05, 0.95);  set_voice_cutoff(i, c[i])
    r[i] (0x8C055974) = glide(r[i], rt[i], 1.05, 0.95);  set_voice_resonance(i, r[i])      FUN_080BBAC6
LEDs: app+0x80C + 4k = (step == k) ? 1.0 : 0.0, k = 0..3
```
Every tap is a resonant band-pass (`s0 − s1` of the two-pole) whose centre (0.15–0.75 on the
engine's cutoff law) and resonance (0–0.65) jump to new uniform random values every half step
(and at every onset), slewed 5 % per tick. Each tap gets its own pair. Shape here is only the
tap gain contour.

### 3.3 WARP C — tape-speed warp on a grain layer

Apply 0x8C053B16: `apply_common()`; max voice index 12; register 0x8C053606.

Tick 0x8C053606:
```
taps_tick(6, trigger)                                         N = 0..2; live taps on voices 0..3
0x8C055848 = N·(scaled period, ms; app+0x2FC);  0x8C05584C = N·sp;  recency()       (results never read)
step (0x118023E8) = FUN_080D7490(app, trigger, 4, 1.0)        (stored only)
if trigger:
    dir (byte 0x118023E4) = !dir
    voices 8..11: live off; pan_mode = 1; pan = 0.5 (FUN_080B8898: gains set at once)
set_onset_window(f2i(N·(0.5·sp)))
if hold == 0:
    FUN_080BD526(engine, window 0 (flat), first 8, end 11, len = sp, onset 1, mult 1.0, (1.2), launcher 1
                 (engine+0x5CB0), (1), follow 1, keep_interval 0, forced 0)          result ignored
    start(voice launcher1.voice)                              FUN_080BA2F0, **every tick**
t1 (0x118023D8) = t_on + f2i((N + 1)·(0.5·sp))
t2 (0x118023DC) = t_on + f2i((N + 2)·(0.5·sp))
p = clock < t1 ? 0 : clock >= t2 ? 1.0 : elapsed(clock, t1)/(t2 − t1)
every 2nd tick (counter 0x118023F0), for voices 8..11:
    dir == 0: rate = p > 0 ? 1.0 − 0.5·p : 1.0              1.0 → 0.5 (falls an octave)
    dir != 0: rate = p > 0 ? 0.5 + 0.5·p : 0.5              0.5 → 1.0 (rises back)
    FUN_080BBCE0(engine, i, rate)                             frac_rate = 1 (speed 4: the render glides the rate)
voices 8..11: set_voice_gain(1.0) (FUN_080BC748(engine, 8, 11, 1.0, (0.1 unused)))
voices 8..11: set_level(level_glide()·0.5)
tap_cutoffs()
app+0x80C = p (LED)
```
- **Grain layer.** Once per step (`interval = len·1.0 = sp`), the launcher sets up the first idle
  voice of 8–10 as a one-shot grain: flat window, length one step, starting at the most recent
  onset (onset follow, mode 0 / offset 1; if that onset is older than the onset window `N·sp/2`
  — always, at `N = 0` — the trigger falls back to "the last `len` samples"). Because
  `start()` is then called on that voice **every tick**, the voice is re-triggered every 1 ms and
  only ever plays the first ~48 samples of its 200-sample fade-in (practically silent,
  *guess from `voice-render.md` §2.3 step 7*) — until the launcher moves on to the next voice
  one step later. From that moment the previous voice plays its grain through once (one step of
  output), from its last re-trigger. Net effect *(guess)*: one grain per step, one step long,
  replaying the audio from the last onset on (or the previous step), launched one step late,
  centre pan, level 0.375 (0.75·0.5), unfiltered (cutoff 1.0, resonance 0.25).
  Before the first launch `launcher1.voice` is 0, so tap voice 0 is re-triggered every tick
  (harmless for a live voice; it does compute voice 0's pan). Under Hold C's launcher stops and
  the shared Hold grains (§2.2) use voices 8–11 with C's rate.
- **Warp.** The rate of voices 8–11 depends on the time since the last onset trigger `t_on`:
  unchanged until the last active tap has sounded (`(N + 1)` half steps), then a linear glide over
  the next half step, then held. Each onset flips the direction: after one onset the layer
  drops from normal speed to half speed / an octave down; after the next it starts at half speed
  and climbs back to normal. (At rate < 1 a grain covers `rate·len` of source in `len` output
  samples.)
- Taps: 1–3 (`N = round(2·act)`), cutoffs by `tap_cutoffs()`.

### 3.4 WARP D — taps cross-faded with an octave-up layer

Apply 0x8C054060: `apply_common()`; max voice index 12; voices 8..11 `tempo_free` = 1; voices
8..11 rate 2.0 (`frac_rate` 1), cutoff 0.7; register 0x8C053BAA.

Tick 0x8C053BAA:
```
taps_tick(7, trigger)                                         N = 0..2; uses `duck` from the previous tick
LFO2 (app+0x640): mode 4 (sin(π·phase));  period 8·sp samples (FUN_080C0D90(lfo2, 0.125, f2i(sp)))
set_onset_window(f2i(N·(0.5·sp)))
forced = trigger;  if trigger: hold_clock = clock
step (0x1180243C) = FUN_080D7490(app, trigger, 4, 1.0)
if step != step_seen (0x11802440):
    step_seen = step
    if input above the onset threshold (byte app+0xA5) and !trigger and app+0x4B3C == 0:
        if i2f(f2i((N + 2)·(0.5·sp))) < elapsed(clock, hold_clock) and timed_onset() (FUN_080D6308):
            forced = 1;  hold_clock = t_on = clock;  (UI FUN_080C65D6)
duck = min(LFO2.out (app+0x65C), 1.0)
r = FUN_080BD526(engine, window 0 (flat), first 8, end 11, len = 2.0·sp, onset 1, mult 1.0, (1.2),
                 launcher 1 (engine+0x5CB0), (1), follow 1, keep_interval 0, forced)
if r and count_active() < budget − 1: start(voice launcher1.voice)
every 3rd tick (counter 0x11802444):
    voices 8..11: set_voice_gain((1 − LFO2.out)·0.8)
    voices 8..11: if rate != 2.0: FUN_080BBCE0(i, 2.0);  if cutoff != 0.7: set_voice_cutoff(i, 0.7);  pan_mode = 1
voices 8..11: set_level(level_glide()·0.75)
tap_cutoffs()
```
- **LFO.** `LFO2.out = depth·sin(π·phase)`, 0 → 1 → 0 once per 8 steps, free-running (no phase
  reset here). The depth is not written by WARP or by the common apply: it is whatever the last
  preset left (1.0 after power-on) *(guess: 1.0)*.
- **Cross-fade.** The delay taps' gains are multiplied by `duck = LFO2.out`; the grain layer's
  gain is `0.8·(1 − LFO2.out)`. So the sound alternates between the plain 1–3-tap delay (LFO peak)
  and the octave-up layer (LFO trough), 8 steps per cycle.
- **Octave-up layer.** Every two steps (`interval = len = 2·sp`), and at once on every onset (and
  on a timed onset when the input is still sounding at a step boundary more than `(N + 2)` half
  steps after the last one), a one-shot grain on the first idle voice of 8–10: flat window,
  length two steps of output, rate 2.0, centre pan, cutoff 0.7 with resonance 0.25, level 0.5625
  (0.75·0.75). At rate 2 the read index wraps at `len` source samples, so the grain plays a
  two-step slice **twice** at double speed (loop cross-fade of 400 samples at the wrap). Which
  slice: per `voice-trigger.md` §2 steps 16–18, with a valid onset younger than `len` (the only
  valid case here, the onset window being ≤ one step) the slice begins `2·len` behind the write
  position; with no valid onset it is the last `len` samples *(not re-derived; emulator check
  wanted)*.
- Taps: 1–3, cutoffs by `tap_cutoffs()`. Under Hold D's launcher keeps running (voices 8–10)
  next to the shared Hold launcher (8–11); both at rate 2.

## 4. State

| Address | T | Meaning |
|---|---|---|
| 0x8C055838 | i | `N`, Activity index = last active tap (shared with PATTERN) |
| 0x8C05583C | f | A: copy of `det` |
| 0x8C055840 | u | `t_on`, clock of the last onset trigger (D also: of its timed onsets) |
| 0x8C055844 | f | C: `recency` (written, never read) |
| 0x8C055848 / 0x8C05584C | f | C: `N·period_ms`, `N·sp` (inputs of `recency`) |
| 0x8C055850 | f | `duck`, multiplier on the active taps' gains (1.0; D: `min(LFO2.out, 1)`) |
| 0x8C055854 | f | `dly`, engine delay time in samples (Reverse) |
| 0x8C055858 | f | `fade`, live-tap fade for Hold |
| 0x8C05585C | f | `xf`, fade-in after a Reverse change |
| 0x8C055860 | f | `base`, half a step in samples |
| 0x8C0558B4[8] | f | `tg`, tap gain targets |
| 0x8C0558E4[8] | f | `g`, tap gains (slewed) |
| 0x8C055914[8] | f | A, B: per-tap cutoff |
| 0x8C055944[8] | f | B: cutoff targets |
| 0x8C055974[8] | f | B: per-tap resonance |
| 0x8C0559A4[8] | f | B: resonance targets |
| 0x8C00022C[8] | f | C, D: per-tap cutoff (`tap_cutoffs`; array shared with MOSAIC / TUNNEL) |
| 0x11802344 | i | A: Shape last applied to the detector |
| 0x1180238C / 0x11802390 | i | B: step, step seen |
| 0x118023D8 / 0x118023DC | u | C: `t1`, `t2` of the rate ramp |
| 0x118023E4 | b | C: `dir` (0: 1 → 0.5, 1: 0.5 → 1), flipped at each trigger |
| 0x118023E8 | i | C: step (stored only) |
| 0x118023F0 | i | C: 2-tick divider |
| 0x1180243C / 0x11802440 | i | D: step, step seen |
| 0x11802444 | i | D: 3-tick divider |
| 0x1180248C | b | Hold last seen (written only) |
| 0x1180248D | b | `reverse_seen` |
| 0x11802490 | i | 3-tick divider (tap gains) |
| 0x11802494 | f | `dl`, engine delay level |
| 0x11802498 | i | 10-tick divider (delay time, feedback voice) |
| 0x1180249C | i | 3-tick divider (`tap_cutoffs`) |
| engine+0x5C40 / +0x5CB0 | | launcher 0 (Hold grains) / launcher 1 (C, D grain layer); `+0x14` voice |
| engine+0x6000 / +0x600C | i / fr | `feedback_req` (= N), `feedback` |
| engine+0x5F28 / +0x5E70 / 0x0800C3E4 | | engine delay feedback, level, on |

0x11802348 / 0x11802394 / 0x118023F4 / 0x11802448 are the four preset descriptor objects
(0x11802310.. their constant blocks). All of the variables above are zero in the image; the
apply resets only `duck`, `fade` and `xf`, so `g`, `tg`, the cutoff arrays, `dir`, `shape_seen`
and the dividers carry over between loads (and between PATTERN and WARP).

## 5. Shared engine / app functions WARP calls that the other notes do not cover (or only list)

| Address | Meaning |
|---|---|
| FUN_080B7E8A(voice, x) | live path switch as a **delay tap**: `no_window = x`; 1 also `active = 1`, state 1. Switching it off leaves the voice active as a grain until its (stale) grain ends |
| FUN_080BB422(engine, i, n) with interval mode 0 | `interval_max = n` (capped 0x17FFF0) = the live tap's delay in samples |
| FUN_080BB7E2(engine, i, m) | `pan_mode` (voice+0x48) of voice `i` (`i < 12`; FUN_080B8258) |
| FUN_080BC2CA(engine, i) | voice `i`'s latched `window` (+0x424) |
| FUN_080BC748(engine, lo, hi, x) | `set_voice_gain(i, x)` for `lo ≤ i ≤ hi` (a 5th stack argument is not read) |
| FUN_080BB3CA(engine, i, x) | `tempo_free` (+0x280) of voice `i` |
| FUN_080B7B78(engine, i) | voice `i`'s rate (9.31 at +0x450) as a float (0 if zero) |
| FUN_080BB9B0(engine, i) | voice `i`'s filter cutoff setting (F+0xD4) |
| FUN_080BBAC6(engine, i, r) | voice `i`'s filter resonance (FUN_11A077FE; `r > 0` clears `mode_flag`) |
| FUN_080BF87A(engine) | the voice feedback as a float (`fr32_to_f(engine+0x600C)`) |
| engine+0x6000 written directly | `feedback_req`: the voice whose output is fed back |
| FUN_080C0EB0(lfo, clock, hz) | LFO phase 0, byte +4 = 1, `+0x18 = hz`, rate per tick `1/(1000/hz)` |
| FUN_080D594C(app) | app+0x2FC, the scaled period in ms |
| FUN_080E2B04(n, x) | `min(f2i((n − 1)·x + 0.5), n − 1)`: knob → 0..n−1 |
| FUN_080BD526 argument layout | as in `preset-haze.md` §: `(engine, window, first, end, len, onset, mult, unused, launcher, unused, follow, keep_interval, forced)`; here the two unused slots hold 1.2 and 1 |

## 6. Open points / guesses to check in the emulator

- **C's every-tick `start()`** (§3.3): read literally the launched voice is re-triggered every
  millisecond until the next launch. Whether that is really near-silent (fade-in table) and what
  the released grain then plays decides how C's layer sounds; this is the least certain part.
- The pan of the live taps (§2.2): stale pan gains vs. the mode 3 spread.
- D's slice position at rate 2 and the fallbacks when the onset is outside the onset window
  (C at `N = 0` has an onset window of 0: the grains then always replay the last step).
- LFO2's depth in D (not set by WARP).
- The voice feedback's loop gain (the `×2`, the pan gain, the channel crossing and the band
  filter) is from `grain-engine.md` §3 step 10, not re-read here.
- In forward play with Hold the code never clears `delay.on`; if Hold is engaged right after
  leaving Reverse the delay stays on with feedback 0 and level `dl` (a single echo). Minor.
- Voices 4–7 in C and D are switched from live to grain mode on the first tick and play out
  whatever grain state they had, at gains that are fading to 0. Minor.
- The detector's input is the control tick's normalised level (`preset-mosaic.md` §4.3); A's
  sensitivity therefore depends on that normalisation, not on raw level.

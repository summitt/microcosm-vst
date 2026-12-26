# GLIDE A–D (presets 12–15): first static reading

Status: **first static reading, not emulator-checked, nothing ported.** Read from Ghidra's C
(`re/tools/fn.sh`) and, for every call whose arguments or result matter, from the instructions
(`re/ghidra_export/asm.tsv`); the three jump tables were read from `re/build/mc_app.elf`.
Items marked *(guess)* are interpretations; items marked *(literal)* are what the code does
even though it looks odd.

Names: app = 0x0800CDBC, engine = 0x08006450, obj = 0x08004780, `clock` = 0x11B00968 (samples,
wraps at 86 400 000), `onset_clock` = 0x8C0001D4, `period` = app+0x2F0 (samples per beat, int;
FUN_080D5988), `sp` = app+0x2F8 (scaled period = samples per subdivided step, float;
FUN_080D595C), `shape` = app+0x60 (Shape code 0..3; FUN_080D57F8), `hold` = app+0x58
(FUN_080D5818), `reverse` = app+0x47D0 (0x0801158C), `mix` = obj+0x10 (FUN_11A01A26), `act` /
`rep` = Activity / Repeats values 0..1 (`*(0x080040FC)+8`, `*(0x08004104)+8`), `step` =
app+0x314 (0x0800D0D0, the clock's step index), `elapsed(c, t)` = `c − t` wrapped once into
0..86 400 000, `glide(v, t, up, down)` = `v < t ? min(v·up + 0.0001, t) : max(v·down − 0.0001, t)`.
`trigger` = the callback's argument (an onset fired on this tick).

## 1. Entry points and GLIDE-specific code

The descriptors' `cbA` (0x8C044AF8, 0x8C044C3C, 0x8C044D80, 0x8C044ED0) are **empty**. Each
apply registers a two-instruction wrapper with FUN_080D5660 (called every 1 ms tick by
FUN_080D6C96); the wrappers all call **one shared step function with a variant number**.

| Preset | Ctor | Apply | Registered wrapper | Variant passed to FUN_8C04521C |
|---|---|---|---|---|
| A | 0x080CE884 | 0x8C044B14 | 0x8C044B02 | **1** |
| B | 0x080CE8FC | 0x8C044C58 | 0x8C044C46 | **0** |
| C | 0x080CE974 | 0x8C044D9C | 0x8C044D8A | **3** |
| D | 0x080CE9EC | 0x8C044EEC | 0x8C044EDA | **2** |

(The variant numbers are not in preset order: A = 1, B = 0, C = 3, D = 2.)

| Address | What |
|---|---|
| FUN_8C04521C(variant, trigger) (–0x8C0461C6) | the step, §3 |
| FUN_8C0450E2(rep) | onset window from Repeats: `window_ms = 1500 + 23500·powf(0.5, (1 − rep)·8)` (1591.8 ms at rep 0, 25 000 ms at rep 1); `window = window_ms·48` samples; `set_onset_window(f2u(window))` |
| FUN_8C045158() | `recency = 1 − min(elapsed(clock, onset_clock)/window, 1)` (1.0 if `clock ≥ onset_clock + window`) → 0x8C0461E0; **written only** (no reader in GLIDE) |
| FUN_8C045018(t) | the same formula for an arbitrary time `t`, returned in R0 (Ghidra shows `void`): `1 − min(elapsed(clock, t)/window, 1)`; 0 when `clock ≥ t + window`. Used with each voice's `trigger_time` |
| FUN_080CEB18(x) | `powf(0.5, (1 − x)·8)` (result in R0) |
| FUN_080CEABA(x, a, b, c, d) | linear map `(x − a)(d − c)/(b − a) + c`; a duplicate of FUN_080C0098; no call from GLIDE's step (it uses FUN_080C0098) |
| FUN_080CE872(p, n) | `p+0x694 = n` (max voice index setter; the step writes the field directly) |
| FUN_080CE820, FUN_080CEA68 | static constructors of two neighbouring parameter blocks (0x11801578, 0x11801758), same constants as every descriptor; not GLIDE logic |
| 0x8C0461D8..E4 | data: `window_ms`, `window`, `recency`, UI meter |

FUN_8C046244 / FUN_8C04624E after it belong to the next effect (descriptor 16).

## 2. Apply (all four are the same except two lines)

```
reset_defaults(engine)                         FUN_080BF916
max voice index (app+0x694) = 8                (the step rewrites it every tick)
set_tempo_free_all(1)                          FUN_080BB3E8
set_interval_mode_all(4)                       FUN_080BC1DC
set_frac_rate_all(1)                           FUN_080BBC96   → every trigger latches speed 4 (fractional rate)
set_onset_lag(0)                               FUN_080BB6BA
set_trigger_mode_all(1)                        FUN_080BEFDE   one grain, then idle
A, B, C only: set_resonance_all(0.55)          FUN_080BBAEE   (D keeps the reset's resonance 0)
LFO app+0x614: FUN_080C0EB0(lfo, clock, 0.25)  phase 0, running, +0x18 = 0.25, rate 0.00025/tick (4 s cycle); depth 1.0
register wrapper; 
D only: FUN_080D96FA(app, Activity knob, 4)    knob+0x14 = 4, knob+0x11 = 1, then re-sends the knob to the mode's knob handler (meaning not read; guess: UI/stepping of the Activity knob)
sync_engine                                    FUN_080E087C
```
Nothing in the step reads the LFO at app+0x614, so the 4 s LFO has no effect on GLIDE as far
as this code shows. The delay stays off, no band filter is touched, `set_filter_on_all` is not
called (the render runs the voice filter regardless, voice-render.md §2.6). Pan mode stays 3,
speed mode is irrelevant (fractional rate), window code is set by the launcher.

## 3. The step FUN_8C04521C(variant, trigger), every 1 ms tick

### 3.1 In order

```
set_direction_all(reverse == 1)                               FUN_080BB390
max voice index = 5 if sp <= 10000.0 else 8                   (f_ge(10000, sp))
cycle = 2·sp                         (0x11801780; descriptor steps = 2, so `step` runs 0,1,0,1…)
T = shape == 0 ? f2i(act·9580 + 20)                           samples: 20 … 9600 (0.4 … 200 ms)
               : f2i(max(cycle·0.5·act, 50))                  samples: 50 … sp (up to one step = half the cycle)
if trigger: onset_clock = clock
start = 0                                                      (R7; used by D's launcher choice)
if step != step_prev (0x1180180C):
    if step == 0:
        if onset_flag (byte app+0xA5) != 0 and menu (app+0x4B3C) == 0:        # held note: re-sample
            if step_period() < elapsed(clock, onset_clock): timed_onset()      FUN_080DBDD6 / FUN_080D6308 (result ignored)
            if f2u(0.5·window) <= elapsed(clock, onset_clock): onset_clock = clock; UI FUN_080C65D6
        t0 = clock                                             (0x11801790: start of the glide)
        start = 1
        down (0x11801794) =  shape 0: !down      (toggle)
                             shape 1: 1          (always "down")
                             shape 2: !down      (toggle)
                             shape 3: 0          (always "up")
    step_prev = step
p = FUN_080E2C46(t0, T)              = elapsed(clock, t0) > T ? 1.0 : elapsed/T     (linear 0 → 1 over T, then held)
x = down ? 1 − p : p
if not (|act| > 0.05): x = 0         (0x3D4CCCCD; Activity at or below 5 % switches the glide off)
xs[0..11] = x                        (0x118017A8; twelve copies of the same value)
len = i2f(period)

lo, hi by variant:   A: lo 0.5, hi 1.0     B: lo 0.5, hi 2.0     C: lo 1.0, hi 2.0     D: lo 0.5, hi 1.0
A, B, C:  for i in 0..11: rate[i] = glide(rate[i], lo·(1 − x) + hi·x, 1.01, 0.99)
D:        for i in 0..3:  rate[i] = glide(rate[i], lo·(1 − x) + hi·x, 1.005, 0.995)     (0.5 → 1.0 with x)
          for i in 4..7:  rate[i] = glide(rate[i], hi·(1 − x) + lo·x, 1.005, 0.995)     (1.0 → 0.5 with x: contrary motion)
          (rate[8..11] untouched)
every 2nd tick (0x11801814): for i in 0..11: FUN_080BBCE0(engine, i, rate[i])   frac_rate = 1 and the voice's rate

set_interval_mode_all(4); set_interval_all(0)

A, B, C:  r = FUN_080BE104(engine, window 10, first 0, end 8, len, onset 1, mult 0.25, gain 1.2,
                           launcher 0 (engine+0x5C40), 0, follow 1, keep_interval 0, lag 0, forced 0)
          v = launcher 0's voice
D:        if flip (byte 0x11801824) != 0 or start:
              r = FUN_080BE104(engine, 10, first 0, end 3, len, 1, 0.25, 1.2, launcher 0, 0, 1, 0, 0, 0); v = launcher 0's voice
          else:
              r = FUN_080BE104(engine, 10, first 4, end 7, len, 1, 0.25, 1.2, launcher 1 (engine+0x5CB0), 0, 1, 0, 0, 0); v = launcher 1's voice
          flip = !flip                                         (the two launchers are polled on alternate ticks)
last_voice (0x1180177C) = v

FUN_8C0450E2(rep)        window from Repeats, set_onset_window
FUN_8C045158()           recency (unused)

every 2nd tick (0x11801818): for i in 0..11:
    if !hold:
        a = FUN_8C045018(voice[i].trigger_time)                1 at the voice's trigger → 0 at `window` after it
        c = min(4·onset_closeness(i), 1)                       FUN_080B7D3A
        gain[i] = glide(gain[i], c·a, 1.01, 0.99)              (0x8C0002EC[i])
    set_voice_gain(i, gain[i])                                 FUN_080BC2F0
    voice[i].set_level(k·level_glide())                        FUN_080D634E, FUN_080BA43A; k = 0.5 (A, B, C), 0.45 (D)

every 3rd tick (0x1180181C): for i in 0..7:
    q = FUN_080B7B78(engine, i)                                the voice's current rate setting as a float (0 if the rate is zero)
    target = |q| >= 1.0 ? 1.0 − 0.25·(q − 1.0)                 1.0 at 1×, 0.75 at 2×
                        : 0.75 + 0.25·(q − 0.5)/0.5            0.75 at 0.5×, 1.0 at 1×
    cutoff[i] = glide(cutoff[i], target, 1.1, 0.9)             (0x8C00022C[i])
    set_voice_cutoff(i, cutoff[i])                             FUN_080BB8C4 (filter coefficient 0.5^(8(1 − c)))

if r == 1:
    launches += 1 (0x11801810)
    if not (0.1 < mix and trigger): start voice[last_voice]    FUN_080BA2F0
    0x11801820 = (0x11801820 + 1) mod 3                        (no reader found)
UI: meter = min(4·onset_closeness(launcher 0's voice), 1), ×0.4 unless xs[0] > 0.5; ring buffer *(0x08004120),
    LEDs 0x0800D5F8..0x0800D604, 0x08004234 = 12 / 10 by detector field 0x0800D0B4 < 7200
```

### 3.2 What that means

**Launching.** FUN_080BE104 (preset-strum.md §2.2) is due when more than `mult·len =
0.25·period` samples have passed since its last launch, and it then takes the first idle voice
in `first..end` (**`end` exclusive**: FUN_080BB0CE loops `end − first` times) while
`count_active() < budget`. It configures that voice: trigger mode 1, interval mode 4 with
interval 0, onset follow on, onset mode 0, onset offset 1 (**the grain starts at the latest
onset's position in the record buffer**), pan 0.5 (the trigger then recomputes the pan by pan
mode 3 *(guess, as in the other notes)*: even voice `0.5 − i/24`, odd `0.5 + i/24`), window
code **10** (trapezoid: 1/8 rise, 1/8 fall), length `period`, `lag_req` 0 (the grain plays once);
voice gain is left alone because 1.2 is not below 1.0. The step itself starts the voice
(FUN_080BA2F0, needs `count_active() < budget − 1`). On a tick where an onset fired and
`mix > 0.1`, the voice is configured but not started and the launcher still counts the launch
*(literal)*.

- A, B, C: **one grain of one beat (`period` samples, not scaled by the subdivision) every
  quarter beat**, voices 0–7 → four overlapping grains, all reading from the latest onset.
- D: two launchers on alternate ticks, each due every quarter beat, launcher 0 on voices
  **0–2**, launcher 1 on voices **4–6** (three voices each, since `end` is exclusive). A grain
  lasts one beat, so each group can only hold three: a launch waits for an idle voice, giving
  about three grains per beat per group, six voices in all *(guess for the resulting cadence)*.
- `budget = min(max_index + 1, 13 − load)`: 9 normally, 6 when a step is 10 000 samples or
  shorter (then at most 5 voices get started).
- If the latest onset slot has expired (older than `window`) the trigger falls back to the
  write position (voice-trigger.md §2 step 18): a live echo of the last `len` samples.

**Pitch.** There is no per-voice glide object here (FUN_080BBE34 / 080BBEB6 / 080BBEF6 are
**not** called by GLIDE). The glide is one global ramp `x`, restarted whenever the clock's step
index returns to 0, i.e. **every two subdivided steps (`2·sp` samples)**:

| Shape code | Direction of each cycle | Ramp time T |
|---|---|---|
| 0 | alternates up / down every cycle | `20 + 9580·act` samples (0.4–200 ms): practically a jump |
| 1 | always down (`x`: 1 → 0, rate hi → lo) | `max(act·sp, 50)` samples (up to one step) |
| 2 | alternates up / down every cycle | `max(act·sp, 50)` |
| 3 | always up (`x`: 0 → 1, rate lo → hi) | `max(act·sp, 50)` |

`x` is linear in time over `T` and then holds its end value until the next cycle start. With
the "always" shapes the ramp jumps back to its start value at each cycle start; with the
alternating shapes it continues from where it ended. The target rate is `lo + (hi − lo)·x`
(linear in rate, not in pitch):

| Preset | lo → hi | Musical reading |
|---|---|---|
| A | 0.5 → 1.0 | octave below ↔ unison |
| B | 0.5 → 2.0 | octave below ↔ octave above |
| C | 1.0 → 2.0 | unison ↔ octave above |
| D | voices 0–3: 0.5 → 1.0; voices 4–7: 1.0 → 0.5 | two groups in contrary motion |

Each voice's rate then follows the target through a slew, every tick: up `r·1.01 + 0.0001`,
down `r·0.99 − 0.0001`, clamped at the target (D: 1.005 / 0.995). That limits the glide to
about an octave per 70 ms (D: per 139 ms), so jumps (shape 0, the resets of shapes 1 and 3,
small Activity) come out as fast exponential swoops. The rate is written to all voices every
2 ms, playing or idle, so **all sounding grains bend together** (D: per group); inside the
render the voice's `rate_now` chases the new rate within the block (voice-render.md §2.2).
Trigger-time consequences of the rate latched at that moment (voice-trigger.md §2 steps 9, 16):
rate ≤ 1.0 → the grain starts 16 samples before the onset position; rate in (1, 2] → the start
is moved back by up to `len` so the faster read does not overtake the write head.

`act ≤ 0.05` → `x = 0`: no glide; the rate settles at `lo` (A 0.5, B 0.5, C 1.0, D 0.5 for
group 0 and 1.0 for group 1) *(literal: at Activity zero A and B sit an octave down)*.

The rate array is plain BSS (zero in the image) and no apply initialises it: on the first
GLIDE after power-up the rates climb from 0 (`0.0001`, ×1.01 per tick: about 0.4 s to reach
0.5); when switching between GLIDE presets they continue from the previous values *(literal)*.
In D `rate[8..11]` are never updated but voices 8–11 are never launched.

**Direction.** The Reverse switch → `set_direction_all` every tick. No per-voice random
direction. **No random numbers are drawn anywhere in GLIDE's own code** (the trigger's draws
are all disabled: no random length, lag or interval; pan mode 3 is deterministic).

**Gain.** Per voice, every 2 ms, unless Hold is on: target = `min(4·closeness, 1) · a`, where
`closeness = 1 − onset_age/onset_window` of the onset the voice follows (so the factor is 1.0
until the onset is 75 % of the Repeats window old, then falls linearly to 0 at the window) and
`a = 1 − (time since the voice's trigger)/window`. The gain glides ±1 % per pass. Level per
voice = `0.5·level_glide()` (D 0.45), which `set_level` scales by 0.75 → 0.375 (D 0.3375). With
Hold on the gains freeze; the levels are still written.

**Filter.** Voices 0–7, every 3 ms: cutoff target 1.0 (open) at rate 1×, falling linearly to
0.75 at 0.5× and at 2× (coefficient `0.5^(8(1−c))`: 1.0 → 0.25), glided ±10 % per pass.
Resonance 0.55 in A, B, C; 0 in D. So the tone darkens and (A–C) gets a resonant edge as the
pitch moves away from unison. The cutoff array is shared with other presets and is not reset.

**Knobs.**
- **Activity**: glide time (table above); ≤ 5 % disables the glide. Nothing else.
- **Repeats**: the onset window, 1.59 s … 25 s (exponential): how long after the last onset the
  grains keep sounding (through `closeness`, the per-voice `a`, and the engine's onset expiry).
- **Shape**: the glide pattern (not the grain window, which is always the trapezoid).
- **Time / subdivision, tempo**: `sp` sets the glide cycle (`2·sp`) and the ramp time
  (`act·sp`); `period` (the beat, independent of the subdivision) sets the grain length and
  the launch spacing (`period/4`).
- **Filter, Space**: not read by GLIDE; they act in the global chain only.
- **Mix** > 0.1: the launch that falls on an onset tick is not started.
- **Hold**: freezes the gain targets; the engine's own Hold behaviour applies.

**Onsets.** A trigger sets `onset_clock`. At each cycle start, while the input is above the
threshold (byte app+0xA5) and the menu flag is 0: if more than `step_period()` has passed since
`onset_clock`, a timed onset is requested (so a held note is re-sampled), and if at least half
the window has passed, `onset_clock = clock` (unconditionally, unlike STRUM C/D which test Hold).

## 4. State

| Address | Meaning |
|---|---|
| 0x1180167C, 0x118016C0, 0x11801704, 0x11801748 | the four descriptors (A–D); +0xC = 2 steps |
| 0x1180177C | voice index of the last launch (the voice the step starts) |
| 0x11801780 | `cycle` = 2·sp (float) |
| 0x11801784 | `T`, glide time in samples (int) |
| 0x11801790 | `t0`, clock at the last cycle start |
| 0x11801794 | `down` flag (0 = ramp rises, 1 = ramp falls) |
| 0x118017A8[12] | `xs`: the ramp value, twelve copies (float) |
| 0x118017D8[12] | `rate[i]`: slewed voice rates (float; D uses 0–7) |
| 0x11801808 / 0x1180180C | step read this tick / step applied |
| 0x11801810 | launch counter (written only) |
| 0x11801814 | tick counter of the rate write (2) |
| 0x11801818 | tick counter of the gain pass (2) |
| 0x1180181C | tick counter of the cutoff pass (3) |
| 0x11801820 | launch counter mod 3 (written only) |
| 0x11801824 | D: `flip` byte, alternates the two launchers |
| 0x8C0001D4 | `onset_clock` (shared with the other effects) |
| 0x8C0002EC[12] | per-voice gain (shared array) |
| 0x8C00022C[12] | per-voice cutoff (shared array; GLIDE uses 0–7) |
| 0x8C0461D8 / 0x8C0461DC | `window_ms` / `window` in samples (float) |
| 0x8C0461E0 | `recency` (written only) |
| 0x8C0461E4 | UI meter value |
| engine+0x5C40, +0x5CB0 | launchers 0 and 1 (+0x14 = last voice: 0x0800C0A4, 0x0800C114) |
| app+0x614 (0x0800D3D0) | LFO set to a 4 s cycle by the apply; not read by the step |
| app+0x694 (0x0800D450) | max voice index: 8, or 5 when `sp ≤ 10000` |

## 5. Shared functions GLIDE calls that the other notes do not cover

| Address | Meaning |
|---|---|
| FUN_080B7B78(engine, i) | voice i's rate setting (+0x450/+0x454, 9.31) converted to float; 0 if the rate is zero; 1.0 for `i ≥ 12`. Result in R0. |
| FUN_080C0EB0(lfo, clock, hz) | LFO: phase (+0xC) = 0, byte +4 = 1, +0x18 = hz, rate (+8) = `1/(1000/hz)` per tick. The clock argument is not used. |
| FUN_080C0098(x, a, b, c, d) | linear map `(x − a)(d − c)/(b − a) + c` (result in R0). |
| FUN_080D96FA(app, knob, n) | knob+0x14 = n, knob+0x11 = 1, then calls the current mode's knob handler (slot +0x20) with the knob's id, raw value and value. D only (and one other preset, 0x8C048994). Not understood further. |
| FUN_080BBCE0(engine, i, rate) | already in preset-tunnel.md: `frac_rate = 1` and the voice's rate. GLIDE's only pitch mechanism. |
| FUN_080BE104 | preset-strum.md §2.2 (argument layout re-checked here against the callee's frame: `[SP+0x24]` unused, `[SP+0x28]` follow, `[SP+0x2C]` keep_interval, `[SP+0x30]` lag, `[SP+0x34]` forced). |

The pitch-glide object functions FUN_080BBE34 / 080BBEB6 / 080BBEF6 are not used by GLIDE, so
they are not described here.

## 6. Open points for the emulator

1. Whether a grain of length `len` lasts `len` output samples at any rate (assumed: the window
   phase advances per output sample) — decides the overlap count when the rate is not 1.
2. D's real cadence with three voices per group and a quarter-beat launcher.
3. The pan of a launched voice (launcher's 0.5 vs pan mode 3 at the trigger).
4. The start-up behaviour of `rate[]` (from 0 after power-up, carried over between GLIDE presets).
5. Activity ≤ 5 %: A and B really resting an octave down.
6. What FUN_080D96FA(…, Activity knob, 4) changes for D (if it quantises the Activity knob to
   four positions, D's glide time has only four values).
7. The voice filter's response with resonance 0.55 (mode 1 two-pole per voice-render.md §2.6;
   how resonance enters was not re-read here).

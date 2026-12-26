# SEQ A–D (presets 16–19): first static reading

Status: **first static reading, not emulator-checked, nothing ported** (2026-12-26). Read from
Ghidra's C (`re/tools/fn.sh`) and, for every launcher call, gain / filter call and branch that
matters, from the instructions in `asm.tsv`; tables and constants from `re/build/mc_app.elf`.
Items marked *(guess)* are interpretations; items marked *(literal)* are what the code does even
though it looks odd.

Notation as in `preset-strum.md` / `preset-tunnel.md`: app = 0x0800CDBC, engine = 0x08006450,
voice i = engine+0x1F0+i·0x748, `clock` = 0x11B00968, `onset_clock` = 0x8C0001D4, `period` =
app+0x2F0 (samples per beat), `sp` = app+0x2F8 (scaled period = samples per subdivided step,
`period × {4, 2, 1, 0.5, 0.25, 0.125}` for 1/4, 1/2, TAP, 2X, 4X, 8X), `ms` = app+0x2FC,
`shape` = app+0x60 (window code 0..3 from the Shape knob), `hold` = byte app+0x58, `reverse` =
byte app+0x47D0, `mix` = FUN_11A01A26(0x08004780), `act` / `rep` = Activity / Repeats 0..1,
`kc(n, x)` = FUN_080E2B04 = `min(f2i((n−1)·x + 0.5), n−1)`, `rand(lo, hi)` = FUN_080E2D58,
`elapsed(c, t)` = `c − t` wrapped once into 0..86 400 000, `closeness(i)` = FUN_080B7D3A =
`1 − age/onset_window` of voice i's onset slot (0 for an empty or expired slot), `phase(i)` =
voice i float +0x390 (0 → 1 over the grain, including its repeats), `budget` = engine+0x190,
`cleared_time` = engine+0x5958, `L0/L1/L2` = launcher states engine+0x5C40 / +0x5CB0 / +0x5D20
(`+0x04` last launch, `+0x0C` interval, `+0x14` last voice: 0x0800C0A4 / 0x0800C114 /
0x0800C184).

## 1. Entry points and SEQ-specific code

The descriptor's `cbA` (0x8C046244, 0x8C046A64, 0x8C046C70, 0x8C0479A0) is an **empty stub** in
all four. The per-tick code is the function after it, registered by the apply with FUN_080D5660
and called every 1 ms tick with `(trigger)`.

| Preset | Apply | Per-tick callback | Other |
|---|---|---|---|
| A | 0x8C046920 | FUN_8C04624E (–0x8C04691E) | table 0x8C046A50 |
| B | 0x8C046AE6 | FUN_8C046A6E (wrapper) → **FUN_080CEE10(0, trigger)** (L2, 0x080CEE10–0x080CFA78; jump table 0x119006C8) | |
| C | 0x8C04779A | FUN_8C046C7A (–0x8C047798; jump table 0x119006B0) | |
| D | 0x8C048994 | FUN_8C0479AA (–0x8C048992, unoptimised code) | |

Shared SEQ helpers (0x8C048B5C–0x8C048D0A; MOSAIC starts at 0x8C048D78):

| Address | What |
|---|---|
| FUN_8C048C18(rep, base_ms) | window: `base = mix > 0.1 ? 2·base_ms : base_ms`; `window_ms = rep < 0.7 ? base + (5000 − base)·rep : 5000 + 20000·rep`; `window = window_ms·48` (samples, float, 0x8C048D18). Discontinuous at rep 0.7 (≈3.8 s → 19 s; 25 s at 1). The callers then `set_onset_window(f2u(window))`. base_ms: A 900, B 1200, C 400, D 900. |
| FUN_8C048B70() | `recency` (0x8C048D10) = `1 − elapsed(clock, onset_clock)/window` while `clock < onset_clock + f2u(window)`, else 0; floor 0. Read by C only (D calls it and ignores it). |
| FUN_8C048B5C, FUN_8C048B66 | empty. |

L2 neighbours: 0x080CEB58 / CEBD0 / CEC48 / CECC0 are the four descriptor constructors;
0x080CEA68 and 0x080CFA7E fill parameter blocks (GLIDE-D's and MOSAIC-A's); FUN_080CEABA =
FUN_080CEDB2 = FUN_080C0098 (linear map), FUN_080CEB18(x) = `powf(0.5, (1 − x)·8)`,
FUN_080CED86 = clamp to ≤ 1, FUN_080CED36(app, t) = `app+0xA0 = t`, FUN_080CED46..76 small
getters. Only FUN_080CEE10 and FUN_080CED36 are SEQ code.

**All four, every tick:** `set_direction_all(reverse == 1)`; on `trigger`: `onset_clock =
clock`; every 5 ticks every voice `set_level(level_glide())` (factor 1.0). Grains always start
at the **latest onset** (onset follow, mode 0, offset 1). None of them reads Filter, Space or
Mix except that `mix > 0.1` doubles the window base and suppresses the start of the grain
launched on the onset tick itself (A, B, D).

## 2. SEQ A — one filtered grain per step

**Apply 0x8C046920:** `reset_defaults`; max voice index 11; trigger mode 1; interval mode 4,
interval 0; `tempo_free` 1; envelopes app+0x3A8 and app+0x3F4 configured (FUN_080C043C: 10 ms,
1 ms, 100 ms, level 1.0, 1000 ms, mode 12; never started here); `set_filter_on_all(1)`;
register; `sync_engine`.

**Tick FUN_8C04624E:**
```
forced = trigger and internal clock (app+0x3A4 == 1)
set_lag_all(0); window(rep, 900); set_onset_window
step = next_step(trigger, 4, 1.0)                    # every sp samples; a trigger advances it
if mix > 0.1 and trigger: L0.last = clock + f2u(sp)  # leaves the launcher "due"; no other effect (guess)
if step changed:
    if onset_flag (app+0xA5) and !trigger and menu (app+0x4B3C) == 0 and step == 0
       and step_period() <= elapsed(clock, onset_clock) and timed_onset():
           onset_clock = clock; forced = 1
    random draws into 0x118018E4/E8/EC (table 0x8C046A50), 0x1180186C, 0x11801878[12],
    0x118018A8[12]  -- all write-only: dead (literal)
len = sp, mult = 1.0;   if shape == 2: len = 2·sp, mult = 0.5
r = FUN_080BEB80(engine, sp, period, window = shape, first 0, end 12, len, onset 1, mult,
                 gain 1.0, L0, rand_gain 1, follow 1, keep_interval 0, 0,
                 filt = act, res_max = f2i(85·act), 0, forced)                  (§7.1)
if r and !(mix > 0.1 and trigger) and cleared_time < clock: start voice L0.voice
for i in 0..11: set_voice_gain(i, min(4·closeness(i), 1))
engine delay set_times(ms, ms + 4.5)     # the delay is off in A: no effect
UI meters
```
- The launcher is free-running: one grain every `len·mult` = **sp samples** (not tied to the
  step counter), restarted by an onset (`forced`: launch now and release the launcher's
  previous voice over 8 ms). With Shape code 2 the grains are two steps long and overlap 50 %.
- Each grain: voices 0–11 (first idle), window `shape`, 1× speed, forward / Reverse switch,
  read from the latest onset, plays once. **Random low-pass per grain:** `cutoff = 1 − act ·
  rand(10, f2i(90 − 50·min(2·act, 1)))/100`, `resonance = rand(0, f2i(85·act))/100`. So act 0:
  open, no resonance; act 1: cutoff 0.60–0.90, resonance up to 0.85.
- The launcher's random gain (`rand(15, 100)/100`) is overwritten in the same tick: the gain
  is `min(4·closeness, 1)`: full until the onset is ¾ of `window` old, then a linear fade to 0.
  **Repeats** = `window` (how long the step repeats go on); tempo / Time = `sp`.
- Timed onset: only on step 0, when a beat (`step_period`, `step_mult` 1.0) has passed.
- Table 0x8C046A50 (5 words): **0, 1, 2, 4, 8** (index 0 lies in zero-fill just before the
  initialised block 0x8C046A54). Chosen by `rand(0, 4)` into write-only state: unused.

## 3. SEQ B — half-speed note per step, optional drone

**Apply 0x8C046AE6:** `reset_defaults`; interval mode 0, interval 0; max voice index 11;
`step_mult` 2.0; trigger mode 1; **speed mode 3 (half speed) for voices 0–3**; onset follow on
for voices 9, 10; detector app+0x2BC attack 20, release 5000; `tempo_free` 1; **pan mode 1
(centre) for voices 4–10**; register; `sync_engine`.

**Wrapper FUN_8C046A6E:** 0x11801AA0 = `kc(6, act)`; 0x8C046C1C = `kc(8, rep) + 1` (unused);
`rep_n` (0x11801AA4) = `kc(32, rep) + 1` (1..32); then FUN_080CEE10(0, trigger).

**Tick FUN_080CEE10:**
```
max voice index = sp < 10000 ? 5 : 11
by subdivision (FUN_080D5880 = 7 − sub; jump table 0x119006C8):
   8X, 4X:          len = sp,      step = next_step(trigger, 4, 1.0)
   2X:              len = sp/2,    step = next_step(trigger, 4, 0.5)
   TAP, 1/2, 1/4:   len = sp/4,    step = next_step(trigger, 4, 0.5)
forced = 0
if trigger: onset_clock = clock; countdown = rep_n; release note voice over 20 ms
            (FUN_080BA582) if any; release L0.voice over 20 ms; forced = 1
if step changed:
    start envelope *(0x08004128) (FUN_080C05FE; purpose unknown); countdown −= 1
    if onset_flag and !trigger and menu == 0 and step in {0, 2}
       and step_period() − 768 <= elapsed(clock, onset_clock) and timed_onset():
           onset_clock = clock; countdown = rep_n; forced = 1
    if countdown == 0: countdown = rep_n                 # countdown gates nothing (literal)
    v = first idle voice in 0..2 (FUN_080BB0CE(engine, 0, 3)); if found: note = v
    if note != none:
        interval max 0; lag_req 0; onset follow on, onset mode 0, offset 1
        ratio = rand(0, 100) < f2i(45·act) ? 1.0 : 0.5
        FUN_080BBEB6(engine, ratio, 10.0, 0, 1.0)        # pitch glide target for ALL 12 voices, 10 ms
        length(note) = f2u(len)
        if mix > 0.1 and trigger: countdown = min(countdown + 1, rep_n)    # no start
        elif cleared_time < clock and count_active < budget − 1: start note
window(rep, 1200); set_onset_window
every 4 ticks: FUN_080BBEF6(engine, 0, 0)                # advance the pitch glide of VOICE 0 ONLY
x = min(elapsed(clock, onset_clock) / ((2·rep_n + 1)·period), 1)
fade = min(8 · 10^(−4.8·sin(π/2·x)), 1);  if hold: fade = 1         (FUN_080C12DC(1, x)·8)
if note != none:
    FUN_080BC36E(engine, note, 0, 3, shape == 2 ? 0.005 : 0.096)     # voices 0–3 except note: g = max(g·(1−r) − 0.0001, 0)
    set_voice_gain(note, closeness(note)·fade)
alternate ticks: voices 0, 1 / voices 2, 3: filter cutoff = (1 − 0.5·phase(i))·fade
if act > 0.6:  drone (below)
every 5 ticks: levels;  UI
```
Reading:
- **One grain per step** (the note voice), of the latest onset, `len` long, window = the
  engine-wide Shape code, on voices 0–2 which are at **half speed (an octave down)**. Its
  low-pass closes from 1.0 to 0.5 over the grain. Previous notes fade at 9.6 % per tick (0.5 %
  per tick with Shape code 2: long overlapping tails).
- **Activity** = probability (`45·act` %) that a step asks for 1.0× instead of 0.5×. The glide
  target is written to all 12 voices (a 0.5 draw also sets `frac_rate` on all of them, which
  nothing clears), but only voice 0's glide is advanced, so only notes on voice 0 actually move
  between 0.5× and 1.0× (10 ms glide); voices 1, 2 stay at the rate they last latched
  *(literal; which rate that is depends on trigger order — emulator)*.
- **Repeats** = `rep_n` (1..32): the sequence fades over `(2·rep_n + 1)` beats after the onset
  (full for the first ~12 %, then −96 dB along a quarter sine), and also the onset window.
- At TAP and slower the notes are a quarter step long and come every half step.
- **Drone (act > 0.6):** `FUN_080BD378(engine, window 2 (triangle), first 4, end 10, len
  20440.0, onset 1, mult 1/6, 1.0, L0, 0, follow 1, keep_interval 0, forced)`: a 426 ms triangle
  grain of the latest onset every 3407 samples on voices 4–9 (centred), as in TUNNEL. Every 3rd
  tick, for i = 4..10: voice filter mode 1; `b = min(2·closeness(i)·env·fade, 1)·k`, `env` =
  app+0x2B8 (the input level follower), `k = 1`, or `(act − 0.6)/0.15` for act in 0.6..0.75;
  `g[i]` glides to `b` (up `1.1 g + 0.0001`, down `0.9 g − 0.0001`); `cutoff(i) = g < 0.5 ?
  0.4 + 0.48·g : 0.64 + 0.32·(g − 0.5)`; `set_voice_gain(i, g[i])`.
  *(literal)* `g[4]` is stored at 0x11801B14, the same word as the 5-tick level counter, so
  voice 4's gain never exceeds ~0.0001; `g[5..10]` lie on MOSAIC-A's parameter block
  0x11801B18–0x11801B2C.

## 4. SEQ C — three layers: crushed octave-up stutters, half-beat line, 4× sweeps

**Apply 0x8C04779A:** `reset_defaults`; interval mode 0, interval 0; max voice index 11;
trigger mode 1; onset follow on for all; **voices 0–3: crusher on (period 0, limit 0 from the
reset: no audible effect *(guess)*), voice filter mode 2 (band-pass), cutoff 0.64, resonance
0.8, speed mode 1 (2×)**; **voices 10, 11: pan mode 1, speed mode 2 (4×)**; band filter 2
(obj+0x173C) un-bypassed with (hp 0.15, lp 0.93); voices 5–9 pan mode 1; register;
`sync_engine`. (`step_mult` not set: 1.0.)

**Tick FUN_8C046C7A:**
```
set_window_all(0)                                    # flat; layer 2 gets `shape` per launch
step = next_step(trigger, 4, 1.0)
k = shape 0: 1;  1, 3: 16;  2: 32
LFO1 (app+0x614) rate 48000/(sp·k) (output unused);  LFO2 (app+0x640): period k·period samples
forced = 0
if trigger: forced = internal clock; onset_clock = clock; countdown = stale 0x11801A9C;
            release L0.voice (FUN_080BA556, zero release step); LFO1 phase reset; fresh = 1
shape == 0: LFO1, LFO2 mode 11 (random, slewed); t = 0.6·LFO2.out + 0.2
else:       LFO2 mode = shape (1 falling saw, 2 triangle, 3 rising saw); t = LFO2.out
f = glide(f, t, up 1.096 f + 0.0001, down 0.904 f − 0.0001)          # 0x118019D4
if step changed:
    if onset_flag and !trigger and menu == 0 and step_period() − 768 < elapsed(clock, onset_clock)
       and timed_onset(): onset_clock = clock; LFO1 reset; fresh = 1
    (8 random draws into 0x118019D8..F4: write-only, dead)
    if !trigger and fresh: fresh = 0
    v = first idle voice in 0..3
    if v != none and !fresh:                                         # layer 1
        interval mode 3, interval max 500; random_len on; lag_req 12; random_lag on
        if cleared_time < clock: start v
    FUN_080BF560(engine, 10, 11, len 2·sp, lag 4, follow 1, onset 1, gain 1.0, cutoff 1.0, 0, 0)   # layer 3 (§7.3)
    if external clock: forced = 1
for i in 0..4:  cutoff(i) = 0.8·f + 0.1
for i in 10, 11: cutoff(i) = phase(i)
FUN_080BE7B2(engine, window = shape, first 5, end 9, len = 0.5·period, onset 1, mult 1.0,
             gain 1.2, L0, rand_gain 0, follow 1, keep_interval 0, lag 0, cutoff 1.2, forced)    # layer 2 (§7.2)
window(rep, 400); set_onset_window; recency r (FUN_8C048B70); if hold: r = 1.0
a < 0.5: gA = 0.5,  gB = act/0.5      else: gA = 0.5 − 0.25·(act − 0.5)/0.5,  gB = 1.0
gC = min(2·act, 1)
if L0.voice != none: if it changed: releasing(previous L0 voice) = 1
                     for i in 5..9: cutoff(i) = 0.65 + 0.35·gA/0.5
voices 0–4 gain = r·gA;  5–9 gain = r·gB;  10–11 gain = r·gC      (FUN_080BC748, set directly)
```
- **Layer 1 (voices 0–3, always on, gain 0.5 … 0.25):** each step (not the onset's own step)
  an idle voice starts a grain of random length `rand(1200, sp)` repeated `rand(0, 12) + 1`
  times, read `rand(300, 500)` samples before the latest onset, at **2× speed**, flat window,
  through a resonant band-pass (0.8) whose centre `0.8·f + 0.1` follows LFO2: Shape picks the
  LFO (random per beat / falling saw over 16 beats / triangle over 32 / rising saw over 16).
- **Layer 2 (voices 5–8, gain `2·act` up to act 0.5):** a grain of the latest onset, **half a
  beat long, every half beat** (`period/2`, not `sp`), window `shape`, 1×, centred; a new
  grain releases the previous one; restarted by an onset. Cutoff 1.0, falling to 0.825 at act 1.
- **Layer 3 (voices 10, 11, gain `min(2·act, 1)`):** each step, voice 10 (else 11) if idle:
  length `2·sp`, `lag` 4 (five passes under one window), **4× speed**, centred, and the other
  voice of the pair is released; its low-pass opens with the grain's phase (0 → 1): a rising
  two-octave-up sweep.
- All three scale with `recency` (linear fade over `window`; 1.0 under Hold). **Repeats** =
  `window` only.

## 5. SEQ D — three launchers on the pattern clock: octave up, normal, crushed octave down

**Apply 0x8C048994:** `reset_defaults`; engine+0x188 = 12; voice spread 1.0 (all voices gain
1.0); trigger mode 1; `tempo_free` 1; max voice index 11; `set_filter_on_all(1)`; lag 0;
interval mode 4, interval 0; **pan mode 1 (centre) for all**; LFO2 period 4 beats, phase reset
(output unused); FUN_080D96FA(app, Activity knob, 6) (knob+0x14 = 6: UI *(guess)*); register;
`sync_engine`.

**Tick FUN_8C0479AA:**
```
rep_n (0x11801A9C) = kc(16, rep) + 1 (a countdown that gates nothing)
free = max(budget − 1 − count_active, 0)
step = app+0x314, the CLOCK's step (0..3, one per sp, not moved by onsets)
if trigger: onset_clock = clock
forced = 0
if step changed:
    m0 = rand(3, 6)·0.5  (1.5, 2, 2.5, 3);  (a second draw 0x8C048AD0 is unused)
    r2, r0, r1, r3 = four draws rand(15, 100)/100        # group gains 0x8C048ABC/C0/C4/C8
    if onset_flag and menu == 0 and step in {0, 2} and !trigger:
         forced = timed_onset();  if forced: onset_clock = clock; app+0xA0 = clock
    else forced = 1
window(rep, 900); set_onset_window
if sp < 10000: m0 = 2·m0                # every tick (literal): m0 grows without bound within a step
A = FUN_080BEB80(.., window shape, first 3, end 5, len sp,   onset 1, mult m0,  gain 1.0, L0, rand_gain 1, follow 1, keep 0, 0, filt 1.0, res_max 1, 0, forced)
if A and !(mix > 0.1 and trigger) and cleared_time < clock and free > 0: free −= 1; crusher off; start L0.voice
B = FUN_080BEB80(.., window shape, first 6, end 8, len sp,   onset 1, mult 1.0, gain 1.0, L1, .. same .., forced)
voice L1.voice: speed mode 3 (half), crush limit 0.000025 (shift 4), crusher on         # every tick
if B and cleared_time < clock and free > 0: free −= 1; start L1.voice
len2 = 2·sp; if sp < 7200: len2 = 4·sp
C = FUN_080BEB80(.., window shape, first 0, end 2, len len2, onset 1, mult 0.5, gain 1.0, L2, .. same .., forced)
voice L2.voice: crusher off, speed mode 1 (2×)                                           # every tick
if C and cleared_time < clock and free > 0: free −= 1; start L2.voice
every 2nd tick:
    i = 0..2:  cutoff = 1 − 0.5·phase(i)
    i = 3..5:  cutoff = 0.7·(1 − phase(i));  resonance = 0.65·phase(i)
    i = 6..8:  cutoff = 1 − phase(i);        resonance = 0.25 + 0.5·phase(i)
    i = 9..11: cutoff = 1 − phase(i)
gHi = 0.6·min(2·act, 1);   gMid = act < 0.5 ? 0 : 2·act − 1
voices 0–2  gain = r2 · min(4·closeness(L2.voice), 1)
voices 3–5  gain = gMid · r0 · min(4·closeness(L0.voice), 1)
voices 6–8  gain = gHi · r1 · min(4·closeness(L1.voice), 1)
voices 9–11 gain = gHi · r3                               # nothing is launched on 9–11
```
- Every **clock step** all three launchers are forced (launch now, previous voice released
  over 8 ms), so each step starts up to three grains of the latest onset:
  - **voices 0–1: 2× speed**, `2·sp` long (4·sp when sp < 7200), low-pass falling 1 → 0.5;
    always on;
  - **voices 3–4: 1× speed**, `sp` long, resonant low-pass closing from 0.7 to 0 (resonance
    rising to 0.65); comes in with Activity above 0.5. `mult` only matters through the lag:
    2.0 → the grain plays twice, 4.0 → four times (a 1-in-4 draw each step), else once;
  - **voices 6–7: half speed, hard-clipped to a square** at a very low level (limit 0.000025
    × 16), `sp` long, low-pass closing 1 → 0 with resonance 0.25 → 0.75; gain up to 0.6 from
    Activity 0 to 0.5.
- Each group gets a new random gain 0.15–1.0 every step (the "pattern"); the launcher's own
  per-grain random gain and filter are overwritten. All gains fade over the last quarter of
  `window` (**Repeats**).
- Between forced launches a launcher is also due when `len·mult` has passed since its last
  launch (L1: `sp`, L2: `sp` or `2·sp`), which can add a launch a tick before the step
  boundary *(guess: rare)*.
- When the input is still above the threshold on steps 0 and 2, a timed onset is tried with no
  elapsed-time condition; if it fails the launchers are not forced on that step.

## 6. State

| Address | Preset | Meaning |
|---|---|---|
| 0x8C0001D4 | all | `onset_clock` |
| 0x8C048D10 | C (D) | `recency` |
| 0x8C048D14 / 0x8C048D18 | all | `window_ms` / `window` (samples, float) |
| 0x8C048D1C, 0x8C048D20, 0x8C048D24 | all | base ms used; 25000.0; 5000.0 (written only) |
| 0x11801870 / 0x11801874 | A | step / step applied |
| 0x1180186C, 0x11801878[12], 0x118018A8[12], 0x118018D8..EC | A | random draws and three 1.0 constants, written only |
| 0x118018F0 | A | level tick counter (5) |
| 0x8C046A50[5] | A | table 0, 1, 2, 4, 8 (unused result) |
| 0x11801AA0 | B | `kc(6, act)` (UI only) |
| 0x11801AA4 / 0x11801A9C | B | `rep_n` / its copy (0x11801A9C is also D's `rep_n` and is read by C) |
| 0x8C046C1C | B | `kc(8, rep) + 1`, unused |
| 0x11801ABC | B | 4-tick divider (pitch glide) |
| 0x11801AC4 | B | 3-tick divider (drone gains) |
| 0x11801AC8 | B | filter toggle (voices 0, 1 / 2, 3) |
| 0x11801ACC / 0x11801AD0 | B | step / step applied |
| 0x11801AD4 | B | countdown |
| 0x11801AD8 / 0x11801ADC / 0x11801AE0 | B | note voice / previous / the one before (0x472 = none; 0 in the image, so voice 0 at first) |
| 0x11801AF0, 0x11801AF4, 0x11801AFC | B | write position at the onset, 0, a random 0.5–1.0: written only |
| 0x11801AF8 | B | `fade` |
| 0x11801B00 | B | read only (0): voice whose lag is cleared each step |
| 0x11801B14 | B | level tick counter **and** `g[4]`; `g[5..10]` at 0x11801B18..2C |
| 0x11801980 / 0x11801984 | C | step / step applied |
| 0x11801988 | C | layer-1 voice |
| 0x118019BC, 0x118019C0 | C | write position at the onset; countdown (gates nothing) |
| 0x118019CC / 0x118019F8 | C | L0.voice copy / previous |
| 0x118019D0 | C | `fresh` byte |
| 0x118019D4 | C | `f`, glided LFO value |
| 0x118019D8..F4 | C | random draws, written only |
| 0x118019FC | C | level tick counter |
| 0x11801A44 / 0x11801A48 | D | clock step / applied |
| 0x11801A4C | D | countdown |
| 0x11801A58, 0x11801A5C | D | write position at the onset, 0: written only |
| 0x11801A60 | D | filter toggle |
| 0x11801A64 | D | level tick counter |
| 0x8C048AB8 | D | = 6, written only |
| 0x8C048ABC / C0 / C4 / C8 | D | group gains r2 (voices 0–2), r0 (3–5), r1 (6–8), r3 (9–11) |
| 0x8C048ACC / 0x8C048AD0 | D | `m0` / unused twin |
| 0x8C048AD4 / 0x8C048AD8 | D | L2.voice / L1.voice copies |
| 0x8C048AE4 / 0x8C048AF8 | D | 1.0 constants (hold factor, its clamp) |
| 0x8C048AF4 | D | `free` |
| 0x8C048AFC..FE | D | launched flags |
| 0x8C048B00 | D | `len2` |
| 0x8C048B04 / 0x8C048B08 | D | `gHi` / `gMid` |

(0x118018F8, 0x1180193C, 0x11801A00, 0x11801A68 are the descriptor objects.) Everything is
zero in the image; the applies reset none of it (D clears 0x8C048AB0 / AB4 only).

## 7. Shared engine functions SEQ calls that the other notes do not cover

### 7.1 FUN_080BEB80(engine, a1, a2, window, first, end, len, onset, mult, gain, L, rand_gain, follow, keep_interval, a14, filt, res_max, a17, forced) → 0/1
Stack layout checked in asm (a1 = sp and a2 = period are not used). Launcher that sets a voice
up but **does not start it**:
1. `L.count == 0` → `L.count = end`, `L.start = clock`. `due = 0`.
2. `forced == 1` → `due`; FUN_080BA582(engine, L.voice, 8.0) (release the last voice, 8 ms).
3. `L.len (+0x28) = len`; `L.interval = f2u(len·mult)`; `elapsed(clock, L.last) > interval` → `due`.
4. `v` = first idle voice in `first..end−1` (needs `count_active < budget`). Not due or none → 0.
5. Voice v: trigger mode 1; `keep_interval == 0` → interval mode 4, interval 0; `follow`:
   onset 1 → follow on, mode 0, offset 1 (else mode 5 at fixed start `onset`), no follow → off;
   pan 0.5; `window_req = window`; length `f2u(len)`; **`lag_req` = 1 if mult == 2.0, 3 if 4.0,
   7 if 8.0**, else (voice byte +0x378 ≠ 0); `rand_gain` → gain `rand(15, 100)/100 · gain`;
   `cutoff = 1 − filt·rand(10, f2i(90 − 50·min(2·filt, 1)))/100`; `resonance = rand(0,
   res_max)/100`; `L.last = clock`, `L.count −= 1`, `L.voice = v`; return 1.

### 7.2 FUN_080BE7B2(engine, window, first, end, len, onset, mult, gain, L, rand_gain, follow, keep_interval, lag, cutoff, forced)
As 7.1 steps 1–5 without the filter draws: `forced` also releases L.voice over 8 ms;
`lag_req = lag`; cutoff set only if `< 1.0`; gain only with `rand_gain`; **starts the voice**
(FUN_080BA2F0).

### 7.3 FUN_080BF560(engine, a, b, len, lag, follow, onset, gain, cutoff, keep_interval, vary)
`v` = a if idle, else b if idle, else return. Length `f2u(len)`; onset as in 7.1; interval mode
4 / 0 unless `keep_interval`; gain; `lag_req = lag`; `vary == 0`: cutoff if `< 1.0`, else the
variation roll FUN_080BF2FE; start v; `releasing = 1` on the other voice of the pair.

### 7.4 Others
| Address | Meaning |
|---|---|
| FUN_080BC36E(engine, v, first, last, r) | voices first..last: voice v's gain toward 1.0 (`g·(1 + r) + 0.0001`), the others toward 0 (`g·(1 − r) − 0.0001`). |
| FUN_080BC748(engine, first, last, g, (unused 0.1)) | `set_voice_gain(i, g)` for first..last, no glide (the 5th argument is not read). |
| FUN_080BBEB6(engine, ratio, ms, flag, x) | FUN_080BBE34 for all 12 voices: glide target +0x2B0 = ratio (and `frac_rate` = 1 if ratio ≠ 1.0), start +0x2AC = current rate, glide object +0x2C0 restarted 0 → 1 over `ms`. |
| FUN_080BBEF6(engine, first, last) | advance those voices' glide: `rate = (1 − x)·start + x·target` (FUN_080B8068). |
| FUN_080BA556(engine, i) | release voice i with release step 0. |
| FUN_080BB700(engine, i, x) / FUN_080BC080(engine, i, x) | voice i `random_len` (+0x1F8: length `rand(1200, random_len_max = sp)` per trigger) / `random_lag` (+0x1EC). |
| FUN_080BB7E2(engine, i, m) | voice i pan mode (+0x48). |
| FUN_080BC220(engine, i, x) / FUN_080BA40A(voice, x) | voice i `crush_on` / crush limit `x` with shift 4. |
| FUN_080B7B2A(engine, n) | engine+0x188 = n (meaning unknown). |
| FUN_080C043C(env, a, b, c, level, d) | envelope segments in ms (×48), mode 12. |
| FUN_080C0E18(lfo, hz) / FUN_080C0EB0(lfo, clock, hz) | LFO rate `hz/1000` per tick / the same with phase reset. |
| FUN_080C12DC(1, x) | `S(1 − sin(π/2·x))`, `S(y)` = FUN_080E2DC0 = `10^(−4.8·(1 − y))`; mode 10 = trapezoid (1/8 rise, 1/8 fall). |
| FUN_080C006C(x) / FUN_080C0098(x, a, b, c, d) | `min(x, 1)` / linear map `(x − a)·(d − c)/(b − a) + c`. |
| FUN_080CC000 / CC010 / CC030 / CC040 | app+0x4B3C, app+0xA5, app+0x47D0, engine+0x190. |
| FUN_080D96FA(app, knob, n) | knob+0x14 = n, knob+0x11 = 1, then the knob's handler (UI *(guess)*). |

## 8. Open points for the emulator

1. B: which rate voices 1 and 2 really play at once `frac_rate` is set, and whether voice 0
   reaches 1.0× audibly; how a half-speed grain spends `len`.
2. B: `g[4]` sharing the level counter's word (voice 4 of the drone all but silent), and
   whether 0x11801AD8 = 0 at first makes voice 0 the note before any step.
3. C: that crusher-on with period 0 / limit 0 is a no-op; the level of layer 1 against 2 and 3.
4. D: `m0` doubling every tick when sp < 10000 (float overflow to +inf and `f2u` of it), and
   the audible level of the clipped half-speed layer.
5. A / D: that `min(4·closeness, 1)` is the whole gain (the launcher's random gain never
   sounds), and the jump of `window` at Repeats 0.7.
6. Whether the voice filters act with `filter_on` 0 (B and C never set it; A and D do).

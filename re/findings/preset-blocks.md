# BLOCKS A–D (presets 8–11): first static reading

Status: **first static reading, not emulator-checked, nothing ported** (2026-12-26). Read from
Ghidra's C (`re/tools/fn.sh`) with every launch call, the pitch / direction logic, the wrappers
and the applies checked against the instructions in `asm.tsv`; jump tables and pattern tables
read from `re/build/mc_app.elf`. Items marked *(guess)* are interpretations; *(literal)* marks
what the code does even though it looks odd.

Names as in the other preset notes: app = 0x0800CDBC, engine = 0x08006450, obj = 0x08004780,
`clock` = 0x11B00968 (samples), `hold_clock` = 0x8C0001D4 (clock of the last onset), `period` =
app+0x2F0 (samples per beat, FUN_080D5988), `sp` = app+0x2F8 (samples per subdivided step,
FUN_080D595C), `ms` = app+0x2FC = `sp/48` (FUN_080D594C), `shape` = app+0x60 (FUN_080D57F8;
Shape knob positions 0..3 give codes **0, 3, 2, 1** = flat, rise, triangle, fall), `hold` =
app+0x58, `reverse` = byte app+0x47D0, `mix` = obj+0x10 (FUN_11A01A26), `act` / `rep` = Activity
/ Repeats values 0..1, `kc(n, x)` = FUN_080E2B04, `rand(lo, hi)` = FUN_080E2D58,
`elapsed(c, t)` = `c − t` wrapped once into 0..86 400 000, `budget` = engine+0x190,
`glide(v, t, u, d)` = up `v·u + 0.0001` capped at `t`, down `v·d − 0.0001` floored at `t`.
`pct(x)` = "true with x % chance" = `rand(0, 100) < x`.
Scratch block = engine+0x5BAC.. (0x0800BFFC..; cleared by `reset_defaults`): percentages at
engine+0x5BEC.. (0x0800C03C..), flags at engine+0x5BBC.. (0x0800C00C..). Launcher 0 =
engine+0x5C40 (0x0800C090): +0 count, +4 last time, +0xC interval, +0x10 due, +0x11 exhausted,
+0x14 voice, +0x3C launched.

## 1. Entry points and BLOCKS-specific code

| What | A | B | C | D |
|---|---|---|---|---|
| constructor | 0x080CE63C | 0x080CE6B4 | 0x080CE72C | 0x080CE7A4 |
| `cbA` (**empty**: LINK / UNLINK / RTS) | 0x8C041A08 | 0x8C041C30 | 0x8C041E70 | 0x8C0420A0 |
| per-tick callback (registered by the apply) | 0x8C041A12 | 0x8C041C3A | 0x8C041E7A | 0x8C0420AA |
| apply | 0x8C041A8C | 0x8C041CDA | 0x8C041F08 | 0x8C04228E |

Shared:

| Address | What |
|---|---|
| **FUN_8C04247E**(variant, trigger), 0x8C04247E–0x8C044A1A | the step function, run every 1 ms tick. **The variant argument (R0 = 0..3) is not read** — R0 is overwritten at once; the trigger is R1. The four presets differ only in the percentages their callbacks write into the engine's scratch block before calling it (and D's apply value, which the tick overwrites). |
| FUN_8C042424(), 0x8C042424–0x8C04247C | max voice index (app+0x694) = `sp ≤ 10000.0 ? 5 : 11`, every tick |
| data 0x8C044A20–0x8C044AC4 | state (§5); 0x8C044A98..0x8C044AC4 (12 words) are zeroed by the applies and never read |
| jump tables 0x119005D8 (subdivision), 0x119005F0 (roll multiplier), 0x11900600 (length by division), 0x11900618 / 0x11900628 (window by shape), 0x11900638 (envelope by shape), 0x11900648 (voice group of the tick) | |
| table 0x880007A0 | `1 1 2 1 1 2 3 1` — onset offsets ("which earlier block") for A |
| table 0x8C04098C row 1 | `1 2 3 4 4 3 2 1` — onset offsets of the roll (rows 0 and 2: `1..8` and `2 1 5 2 1 4 3 1`, not used by BLOCKS) |

The L2 code at 0x080CC380–0x080CE63C is INTERRUPT's (called from 0x8C04138A.. only), not
BLOCKS's. No BLOCKS code lies outside 0x8C041A08–0x8C044AF8.

## 2. Apply (all four the same except where noted)

`reset_defaults` (FUN_080BF916: scratch percentages all 0, launchers cleared, speeds 1x, gains
1, filters open, crusher off, delay off); 0x8C044A2C = 0x8C044A30 = 0; max voice index **11**
(D: 8 — but FUN_8C042424 replaces it with 5 or 11 on every tick); `step_mult` = 2.0
(FUN_080D54EE); lag 0 for all; trigger mode 1 (one grain, then idle); interval mode 4, interval
0; `set_filter_on_all(1)`; `onset_offset = 1` on voices 0 and 1; onset mode 0 and onset follow
on for all (grains start at a recorded onset position); **A only:** `tempo_free = 1`; pan mode
**1** for all (FUN_080BB806: every grain centred); onset detector app+0x2BC attack 200, release
250 000; register the callback; `sync_engine`. No delay, no band filters, no LFO.

## 3. The per-tick callbacks: what distinguishes A–D

Each callback writes percentages, then calls the step. `c0xx` = scratch word at 0x0800C0xx.

| Scratch word | Meaning in the step | A | B | C | D |
|---|---|---|---|---|---|
| c084 (engine+0x5C34) | chance per step of a **special** (§4.5) | `f2i(25·act)` | 0 | `f2i(100·act)`, 0 if `act < 0.1` | `min(f2i(30·act), 15)` |
| c088 / c08c (+0x5C38 / +0x5C3C) | special kind: sweep % / cascade % | 0 / 0 (reset) | 0 / 0 | 0 / 60 | 25 / 15 |
| c070 (+0x5C20) | non-zero: every other grain plays an **earlier onset** | `f2i(20·act)` | 0 | 0 | 0 |
| c044 (+0x5BF4) → flag c01a | grain an **octave down** | 0 | `f2i(50·act)` | 0 | `f2i((act−0.5)·25/0.5)` if `kc(8, act) ≥ 5` (act ≥ 0.643: 7..25), else 0 |
| 0x8C044A2C → c03c (+0x5BEC) → flag c018 | grain an **octave up** (not on the first two grains after an onset) | 0 | `f2i(50·act)` | 0 | 0 |
| c078 (+0x5C28) → flag c024 | pitch **dip** to 0.891 (−2 semitones) and back | 0 | `f2i(5·act)` | 0 | 0 |
| c054 (+0x5C04) → flag c00c | **all voices** glide to half speed and back | 0 | `f2i(5·act)` | 0 | 0 |
| c058 (+0x5C08) | chance per tick that the cutoff target is the step's random value | 0 | 0 | `f2i(100·act)` | 30 |
| c05c (+0x5C0C) | chance per grain of a random resonance | 0 | 0 | 0 | `f2i(70·act)` |
| c068 (+0x5C18) | chance per step of one step of **bit-crush** | 0 | 0 | 0 | `f2i((act−0.5)·100/0.5)` if `kc(8, act) ≥ 5` (28..100), else 0 |
| c06c (+0x5C1C) → flag c021 | random division / lag (below) | 0 | 0 | 0 | `f2i(20·act)` |

D also writes 0x8C044A28 = `f2i(min(4·act, 1)·100)`, 0x8C044A24 = `f2i(75·act)`, 0x8C044A34 =
`kc(8, act)`; none of them has a reader. (D's `if act < 0.5: knob value = 0.5` sits inside the
`kc ≥ 5` branch and can never fire.)

So in words: **A** = block repeat, with older blocks mixed in and rolls as Activity rises.
**B** = block repeat with octave-up / octave-down blocks and occasional pitch dips / tape-stop
glides; no specials. **C** = block repeat with a random low-pass per block and frequent
specials (cascade 60 %, roll 40 %). **D** = block repeat with random filter + resonance, rare
specials (sweep / cascade / roll), and above Activity 0.64 octave-down blocks and bit-crushed
steps.

## 4. The step FUN_8C04247E, every tick, in order

### 4.1 Preamble
```
set_direction_all(reverse == 1)
mix > 0.1 and detector.attack != 500: attack = 500, release = 25000
mix < 0.1 and detector.attack != 5:   attack = 5,   release = 25000
max voice index = sp <= 10000 ? 5 : 11                             FUN_8C042424
n (0x8C044A20) = f2i(u2f(period·7/48)·rep / ms) + 1                = floor(7·rep·period/sp) + 1
     (TAP: 1..8, 2X: 1..15, 4X: 1..29, 8X: 1..57, 1/2: 1..4, 1/4: 1..2)
if shape == 1 and app+0x4B3C != 0: n *= 4                          (menu flag; normally 0)
step (0x118015C0) = next_step(trigger, 4, 1.0)                     FUN_080D7490: one step = sp; a trigger restarts it
if elapsed(clock, pitch_time 0x118015D8) > 720000: pitch_time = clock
if trigger:
    left (0x118015CC) = n;  hold_clock = clock;  skip (0x118015F4) = 0
    if cur (0x118015B8) != none: voice[cur].releasing = 1          (400-sample release)
    special (0x118015E8) = 0
cut_t (0x11801624) = 1.0
ec (0x118015EC) by FUN_080D5880 (subdivision): 8X, 4X, 2X, TAP: n < 3 → 4, n == 3 → 6, else 8
                                               1/2, 1/4: f2i(sp / (period·0.25))   (8, 16)
```
`fresh` (FP−0x2C) = trigger, or a successful timed onset below.

### 4.2 When the step counter changed (once per `sp` samples, and on the trigger tick)
```
(0x8C044A44 counts 0,1,2: no reader)
if onset flag (app+0xA5) and !trigger and app+0x4B3C == 0
   and elapsed(clock, hold_clock) >= f2u(sp·0.5·n):                (unsigned)
       if timed_onset():  left = n; hold_clock = clock; skip = 0; special = 0; fresh = 1  (UI)
       else fresh = 0
else detector byte +0x14 = 0
step_applied = step
if pct(c068):                                                       D: crush for one step
    start envelope *(0x08004128), mode 3, length ms (= sp samples)
    crush_period_t (0x118015F8) = rand(16, 31);  (0x118015FC = rand(16, 31): no reader)
    crush_cut (0x11801600) = rand(55, 85)/100
if pct(c084) and !fresh and elapsed(clock, special_end 0x118015E4) > 12000
   and ((left > 0 and special_end < hold_clock) or hold) and special == 0:
       start a special (§4.5)                                        (so: one per onset unless Hold)
if special == 0:
    sweep = cascade = 0
    if left > 0 or hold: normal launch (§4.3)
```
While a special runs, no normal launch happens and `left` is not counted down.

### 4.3 Normal launch (one grain per step)
```
cut_rand (0x11801604) = rand(65, 100)/100
if skip == 0: cur = first_idle(0, 12)                               FUN_080BB0CE (needs count_active < budget)
if cur == none or skip != 0:
    skip = 0; launched = 0
else:
    (2 % : start envelope *(0x0800412C), mode 2, length ms — nothing reads it)
    lag_req(cur) = 0
    c03c, c040 = (fresh or n − 1 <= left) ? 0, 0 : [0x8C044A2C], [0x8C044A30]
    variation roll FUN_080BF2FE(engine, voice, 1)                   19 draws; here: division c004 = 5, lag_req = 1
    length = f2u(sp · {0.125, 0.25, 0.5, 1, 2, 4}[c004 − 2])        c004 is always 5 in BLOCKS → length = f2u(sp)
    onset_follow(cur) = 1
    window_req(cur) = shape 0 → 0 (flat), 1 → 1 (fall), 2 → 2 (triangle), 3 → 0 (flat)
    if c070 == 0 or fresh or alt (0x118015DC) != 0:
          alt = 0; onset mode 0, onset_offset = 1                   the latest onset
    else: k = TABLE_880007A0[rand(0, 7)]  (1 1 2 1 1 2 3 1); if onset slot (onset_next − k) not valid: k = 1
          onset mode 0, onset_offset = k; alt = 1                   A: every other grain 1, 2 or 3 onsets back
    rev = flag c01b or reverse                                      c01b's percentage is 0 in BLOCKS: the switch only
    if rev and left < n:   dir_req = 1; lag_req = 1; skip = 1       reversed, played twice, next step skipped
    elif rev:              dir_req = 0; lag_req = 1; skip = 1       the first grain after an onset stays forward
    if sync_div(cur) == 6 and (c01d or c021): skip = 1              D's c021 only
    pitch (§4.4)
    advance pitch glides of voices 0..11                            FUN_080BBEF6
    res (0x11801628) = pct(c05c) ? rand(0, 70)/100 : 0
    launched = 1
    if mix > 0.1 and fresh: left += 1                               on the onset tick the grain is set up but NOT started
    elif cleared_time < clock and count_active < budget − 1: start voice cur     FUN_080BA2F0
left −= 1;  if left <= 0 and hold: left = n
```
Reading:
- After an onset the grain "the first `sp` samples after the onset" (read from 16 samples
  before the recorded onset position, 1x, forward) is started at every step, **n times**
  (`left`). With `mix > 0.1` the first one sounds one step after the onset (the dry signal
  plays the original); with `mix < 0.1` the first starts on the onset itself.
- `lag_req = 1` comes from the roll's argument (lag = 1), so every grain would play **twice**
  (2·`sp`, the window stretched over both passes), but §4.6 fades every voice except `cur`
  within ~25 ms and releases the voice three indices back, so the second pass is only heard
  when no new grain replaces it: on a skipped step (Reverse; D's c021) and after the last
  repeat (the tail, shaped by the envelope `e` of §4.6).
- D's flag c021 (`20·act` %): FUN_8C0000F4(5, 1) draws a division `rand(4, 6)`: 4 → lag 3; 6 →
  `skip = 1` (the grain holds for two steps); 5 → nothing. The length stays `sp` (the step
  code overwrites the roll's length). So about `6.7·act` % of D's grains are doubled blocks.
- Hold: `left` reloads, so the block repeats forever.

### 4.4 Pitch of the new grain
Flags from the roll: c024 (dip), c01a (down), c018 (up), c023 (never set: its percentage c074
is 0), c00c (all down).
```
want = c024 or c01a or (c018 and !fresh) or (c023 and !fresh) or c00c
if want and pitch_time + pitch_len (0x118015D4) < clock:            pitch_len is in ms but compared in samples (literal): no real limit
    if c024:   pitch_len = min(f2u(ms), 250) + 20
               glide voice cur to 0.891 over pitch_len ms, then back to 1.0 over 20 ms      FUN_080BBE34(.., 0.891, len, 1, 20.0)
    elif c00c: pitch_len = min(f2u(ms), 500) + 20
               glide ALL voices to 0.5 over pitch_len ms, then back over 20 ms              FUN_080BBEB6(0.5, len, 1, 20.0)
    elif c023 and left != n and !fresh: the same with 2.0           (unreachable in BLOCKS)
    else: ratio = c01a ? (c018 ? 1.0 : 0.5) : (c018 ? (fresh ? 1.0 : 2.0) : 1.0)
          pitch_len = f2u(ms); glide voice cur to ratio in 5 ms and stay                    FUN_080BBE34(.., ratio, 5.0, 0, 0)
    pitch_time = clock
else: glide voice cur to 1.0 in 5 ms
```
A ratio other than 1.0 sets the voice's `frac_rate` (speed mode 4, fractional rate; it stays
set afterwards). The glides advance when FUN_080BBEF6 visits the voice: all voices at a launch
and one group of three voices per tick (§4.6), i.e. every 4 ms. "Then back": when the glide's
progress passes 0.99 and its flag is set, the target becomes 1.0 with a 20 ms glide; the start
value is not refreshed, so the rate jumps back to the pre-glide rate *(literal)*.
For B at Activity 1 (percentages 50): about 25 % of grains an octave down, 25 % an octave up
(none up on the first two grains), 5 % dips, 5 % tape-stop glides.

### 4.5 Specials (one runs until it ends; all use launcher 0 and voices **1..11**)
Start (at the step change): `special = 1`; release voice `cur`; `r1 = pct(c088)`,
`r2 = pct(c08c)`; both → `rand(0, 1)` picks (0 → cascade, 1 → sweep); only r1 → sweep; only r2
→ cascade; neither → **roll**. `special_start` (0x118015F0) = clock.

**Roll** (A always; C 40 %; D ≈ 64 %): replay earlier blocks in a pattern.
```
mult (0x11801614) = rand(0, 3) == 2 ? 0.5 : 1.0
len  (0x11801618) = u2f(period)·0.25, doubled while len·mult < 2400
every tick (the first call forced, count = ec):                      FUN_080BCBBC (§6)
    window_req(cur) = by shape as in §4.3
    if clock − last launch > f2u(len·mult) (or forced) and count > 0 and a voice in 1..11 is idle:
        voice: trigger mode 1, length f2u(len), interval 0, onset follow, onset mode 0,
               onset_offset = ROW[(count − 1) mod 8], ROW = 1 2 3 4 4 3 2 1  (1 if that slot is not valid)
        count −= 1; start it if count_active < budget − 1
    when count has reached 0 (seen on the following tick): special = 0, special_end = clock
    cur = launcher voice
```
`ec` grains, one every `len·mult` samples: `ec = 4` plays onsets 4, 3, 2, 1 back; 6 → 3, 4, 4,
3, 2, 1; 8 → 1, 2, 3, 4, 4, 3, 2, 1; 16 → that twice. At 120 BPM `len` = 6000 (a 16th), so a
roll lasts 4–16 sixteenths (half that with mult 0.5, where each grain is cut off half-way by
the next). The lag of a roll voice is whatever it had (usually 1); the fade of §4.6 hides it.

**Sweep** (D: 25 % minus overlap) — the same code as TUNNEL D's sweep:
```
kind (0x11801608) = rand(0, 2): 0 → 1, 1 → 3, 2 → 2;   beats (0x11801610) = rand(1, 2)
first: FUN_080BDF48(engine, window 0, first 1, end 12, len = period·0.125, onset 1, mult 0.5,
                    gain 0.65, launcher 0, 0, follow 1, keep_interval 0, lag 1, forced 1)
every tick: p = elapsed(clock, special_start) / (period·beats)
            mult = kind 1: 0.05 + 0.2·p (slows down) | kind 3: 0.25 − 0.2·p (speeds up) | kind 2: p itself (literal)
            FUN_080BDF48(same, mult, lag 0, forced 0)
            if f2u(period·beats) < elapsed: special = 0, sweep = 0, special_end = clock
            cur = launcher voice
```
Flat grains of an eighth of a beat from the latest onset, launched every `len·mult` samples
(at 120 BPM: every 150–750 samples = a 64–320 Hz buzz that slides), for 1 or 2 beats.

**Cascade** (C: 60 %; D: 15 % minus overlap):
```
window (0x1180160C) = rand(0, 2) == 0 ? 10 (trapezoid) : 0 (flat)
mult (0x1180161C) = rand(1, 4)·(1/12)
first / every tick: FUN_080BDF48(engine, window, first 1, end 12, len = u2f(period), onset 1, mult,
                                 gain 1.0 (not applied), launcher 0, 0, follow 1, keep_interval 0,
                                 lag 2, forced 1 / 0)
if f2u(ec·sp) < clock − special_start: special = 0, cascade = 0, special_end = clock
cur = launcher voice
```
One-beat grains of the latest onset (each set to play 3 times), a new one every 1/12, 2/12,
3/12 or 4/12 of a beat, for `ec` steps. Here the old voices fade slowly (§4.6), so they pile up
into a canon / smear, limited by the voice budget.

### 4.6 Every tick, after the launches
```
p = clamp(elapsed(clock, hold_clock) / ((n + 1)·sp), 0, 1)           0x8C044A40
e (0x118015E0) by shape:
   0, 1: p < 0.875 or onset flag (input still above threshold) → 1.0; else 1 − (p − 0.875)/0.125
   2:    p < 0.875 → 1.0; else 1 − (p − 0.875)/0.125
   3:    min(2·p, 1)                                                  (fade-in over the first half, no fade-out)
   hold == 1: e = 1.0
if cur != none:
    if cascade == 0 and shape != 2:
        voice[(cur − 3) mod 12].releasing = 1
        FUN_080BC36E(engine, cur, 0, 12, 0.096)     every voice but cur: gain = max((1 − 0.096)·g − 0.0001, 0)
    else:
        FUN_080BC36E(engine, cur, 0, 12, 0.005)     the same with 0.005 (slow: ~0.5 s tails)
    set_voice_gain(cur, e)        (times app+0x2B8 if byte app+0x2E4 != 0; no writer of that byte found: taken as 0 (guess))
crusher: if envelope *(0x08004128) is running:  crush_on = 1 on all 12 voices;
             crush_period (0x11801634) moves 1 toward crush_period_t; crush period request of all voices = it;
             cut_t = crush_cut
         else: crush_on = 0 on all; if pct(c058): cut_t = cut_rand     (drawn anew every tick)
if special and cut_t > 0.8: cut_t = 0.8
if cur != none and rate(cur) > 1.0 and cut_t > 0.8: cut_t = 0.8        (octave-up grains)
if shape == 2: if cur != none: cut_t *= 0.7 + 0.3·min(2·S(tri(phase_f(cur))), 1)
else:          cut_t *= 0.7 + 0.3·e
for each voice i: crush running: (cut_t > 0.7 → cut_t = 0.7); cutoff[i] = glide(cutoff[i], cut_t, 1.1, 0.9)
                  else:                                         cutoff[i] = glide(cutoff[i], cut_t, 1.01, 0.99)
                  resonance[i] = res
one group of three voices per tick (0–2, 3–5, 6–8, 9–11 in rotation, 0x11801638):
    set_voice_cutoff(i, cutoff[i]); set voice filter resonance(i, resonance[i]); voice.set_level(level_glide())
one group per tick (0–2, 3–5, 6–8, 9–12, 0x118015AC): advance the pitch glides       FUN_080BBEF6
UI: meter 0x11801640 / 0x11801644, LEDs app+0x83C.. (FUN_080C626C / FUN_080C96D2)
```
`S(tri(x))` = FUN_080C12DC(2, x): triangle of the grain's window phase (voice+0x390; taken to
be the float grain phase *(guess)*) through the −96 dB curve `10^((1 − y)·(−96)/20)`, so with
Shape = triangle the cutoff sits at 0.7·target and opens only around the middle of each grain.
`cutoff` = 0x8C00022C[12], `resonance` = 0x8C00028C[12]. Cutoff law as elsewhere
(`coef = 0.5^(8(1 − c))`). `set_level(1.0)` is full scale (the setter applies 0.75 only for
values ≠ 1.0, i.e. while the looper pulls `level_glide` down).

Crusher (D): sample-hold with period gliding toward 16..31 samples (1.5–3 kHz rate), no clip
level (limit 0 from the reset), for one step, with the cutoff pulled to ≤ 0.7 quickly (10 % per
tick); the period starts at 0 after power-on and moves 1 per tick, so the first crushes are
mild.

### 4.7 Knobs
- **Activity**: only through §3's percentages.
- **Repeats**: `n`, the number of repeats (and with it the envelope length `(n + 1)·sp`, the
  timed-onset distance `n·sp/2`, and `ec`).
- **Shape**: grain window (flat / fall / triangle / flat-for-rise), the block envelope `e`
  (fade-out in the last eighth; rise = fade-in), the fade mode of old voices (triangle: slow
  0.5 % fade and no release, so grains overlap), and the cutoff law.
- **Time / tempo**: `sp` = step and grain length; `period` = roll / sweep / cascade lengths;
  `sp ≤ 10000` drops the voice limit to 6.
- **Mix**: only the 0.1 test (detector attack 500 / 5; grain on the onset tick or not).
- **Filter, Space**: not read by BLOCKS (global chain only). **Reverse**: §4.3. **Hold**: §4.3
  (`left` reloads, `e = 1`, specials allowed repeatedly).

## 5. State

| Address | T | Meaning |
|---|---|---|
| 0x8C044A20 | i32 | `n`, repeats per onset |
| 0x8C044A24 / A28 / A34 | i32 | D: written only |
| 0x8C044A2C / A30 | i32 | percentages copied to c03c / c040 (B: `50·act` / 0) |
| 0x8C044A40 | f32 | `p`, position in the block envelope |
| 0x8C044A44 | i32 | 0..2 step counter, no reader |
| 0x8C044A98..AC4 | 12 words | zeroed by the applies, no reader |
| 0x118015AC | i32 | voice group of the pitch-glide pass |
| 0x118015B8 | i32 | `cur`: the current voice (0x472 = none) |
| 0x118015BC / 5C0 | i32 | step applied / step |
| 0x118015C4 | u32 | write position at the last trigger (written only) |
| 0x118015C8 | f32 | detector attack applied |
| 0x118015CC | i32 | `left`: repeats left |
| 0x118015D4 / 5D8 | u32 | `pitch_len` / `pitch_time` |
| 0x118015DC | b | `alt`: the last grain used an earlier onset |
| 0x118015E0 | f32 | `e`, block envelope |
| 0x118015E4 | u32 | `special_end` |
| 0x118015E8 / E9 / EA | b | `special` running / sweep / cascade |
| 0x118015EC | i32 | `ec`, roll count / cascade length in steps |
| 0x118015F0 | u32 | `special_start` |
| 0x118015F4 | i32 | `skip`: skip the next step's launch |
| 0x118015F8 / 5FC | i32 | crush period target / unused draw |
| 0x11801600 | f32 | `crush_cut` |
| 0x11801604 | f32 | `cut_rand` |
| 0x11801608 / 610 | i32 | sweep kind / beats |
| 0x1180160C | i32 | cascade window code |
| 0x11801614 / 618 | f32 | roll multiplier / grain length |
| 0x1180161C | f32 | cascade multiplier |
| 0x11801620 | u32 | special's nominal length in samples (UI) |
| 0x11801624 | f32 | `cut_t`, cutoff target of the tick |
| 0x11801628 | f32 | `res`, resonance |
| 0x11801634 | i32 | crush period now |
| 0x11801638 | i32 | voice group of the cutoff / level pass |
| 0x11801640 / 644 | f32 | UI meter |
| 0x8C00022C[12] / 0x8C00028C[12] | f32 | per-voice cutoff / resonance |
| 0x8C0001D4 | u32 | `hold_clock` (shared by all presets) |
| engine+0x5C40 (0x0800C090) | | launcher 0: +0 count, +4 last, +0x11 exhausted (0x0800C0A1), +0x14 voice (0x0800C0A4) |
| engine+0x5BAC.. | | scratch: division +8 (0x0800C004), flags 0x0800C00C.., percentages 0x0800C03C.. |

(0x1180149C / 4E0 / 524 / 568 are the four descriptor objects.) None of the 0x118015xx state is
reset by the applies.

## 6. Shared engine / app code BLOCKS calls that the notes do not cover

| Address | Meaning |
|---|---|
| **FUN_080BF2FE**(engine, voice, lag) | variation roll. 19 draws `pct(percentage)` in this order (percentage → flag, engine offsets): 5C04→5BBC, 5C00→5BCD, 5BFC→5BCC, 5BF8→5BCB, 5BF4→5BCA, 5BEC→5BC8, 5BF0→5BC9, 5C10→5BCE, 5C14→5BCF, 5C18→5BD0, 5C1C→5BD1, 5C20→5BD2, 5C24→5BD3, 5C28→5BD4, 5C2C→5BD5, 5C30→5BD6, 5C34→5BD7, 5C38→5BD8, 5C3C→5BD9. Then: 5BCE → `lag = max(lag + 1, 1)`; division (engine+0x5BB4) = 5, or 6 if 5BCD, or 4 with `lag <<= 1` if 5BCC (both: `rand(0, 1)` picks). 5BD1: `(div, lag) = FUN_8C0000F4(division, lag)`, `sync_div = div`, length = tempo(div); else `sync_div` = division and its tempo length (FUN_080BF1F4). `lag_req = lag`. `onset_offset = 1`, or `rand(2, 4)` if the percentage 5C20 is non-zero (BLOCKS overwrites the offset afterwards). |
| FUN_8C0000F4(division, lag) → (R0 div, R1 lag) | div = `rand(5, 6)` for division 2, 3; `rand(4, 6)` for 4, 5 (and others); `rand(3, 6)` for 6, 7. lag: div 3 → `(lag + 1)·4 − 1`; 4 → `(lag + 1)·2 − 1`; 5, 6 → unchanged. |
| **FUN_080BCBBC**(engine, first, end, count, row, len, mult, launcher, rearm, forced) | pattern launcher (§4.5 roll). `interval = f2u(len·mult)`; due if `interval < elapsed(clock, last)`; `forced > 0`: `count = count arg`, due. `count < 1` → byte +0x11 = 1 and nothing else. Else voice = first idle in `first..end`; if due and found: trigger mode 1, length, interval mode 4 / maximum 0, onset follow, onset mode 0, `onset_offset = TABLE_8C04098C[row][(count − 1) mod 8]` (1 if that history slot is not valid); byte +0x3C = 1 if `cleared_time < clock`; `count −= 1`; `last = clock`; `rearm == 1` and count 0 → count reloaded; voice stored at +0x14 and +0x6C. Returns byte +0x3C; **does not start the voice** (the caller does). |
| **FUN_080BC36E**(engine, cur, first, last, r) | gain cross-fade: voice `cur`: gain below 1 → `min((1 + r)·g + 0.0001, 1)`, above 1 → down to 1; every other voice: `max((1 − r)·g − 0.0001, 0)` (negative gains up to 0). |
| FUN_080BBE34(engine, i, ratio, ms, back, back_ms) | pitch glide of voice i: `ratio != 1.0` → `frac_rate = 1`; start = the current rate (FUN_080B8086), target = ratio, easing object voice+0x2C0 restarted (FUN_080C14E8, FUN_080C14AA(obj, 1.0, 13, ms): length `ms·48` samples, curve 13 of FUN_080E2144). |
| FUN_080BBEB6(engine, ratio, ms, back, back_ms) | the same for all 12 voices. |
| FUN_080BBEF6(engine, first, last) | advance: `x` = FUN_080C15A8(obj) (0..1 eased); `x > 0.99` and `back` → target = 1.0, restart over `back_ms`; if rate ≠ target: rate = `x·target + (1 − x)·start` (FUN_080B8068). |
| FUN_080B8086(voice) / FUN_080B7B78(engine, i) | the voice's 40-bit rate as float (0 if the rate is 0). |
| FUN_080B7E3A(voice, on) / FUN_080B7F50(voice, n) | `crush_on` (+0x3C) / crush period request (+0x174). |
| FUN_080BBAC6(engine, i, x) | voice i filter resonance (FUN_11A077FE). |
| FUN_080B8318(voice, w) | `window_req` (+0x428). |
| FUN_080B83C2(voice) | `sync_div` (+0x190). |
| FUN_080BCB98(engine, i, m) / FUN_080BC1B8(engine, i, m) | voice i trigger mode / interval mode. |
| FUN_080BBC38 | empty stub (called with (engine, voice, 0 / 1)). |
| FUN_080CE490(app, n) | app+0x694 (max voice index) = n. |
| FUN_080C0BDA(det) | detector +0xC (the attack value last set). |
| FUN_080C0632(env, mode, clock, ms) on *(0x08004128) | the "crush" envelope (ARP D uses the same object); *(0x0800412C) is started by BLOCKS and read by nobody. |
| FUN_080BDF48 | launcher with gain and lag (described in preset-tunnel.md §2); BLOCKS's sweep and cascade. |
| FUN_080D5880(app) | subdivision code 7..2 for 1/4, 1/2, TAP, 2X, 4X, 8X. |

## 7. Open points for the emulator

1. That the roll's `lag = 1` really makes every normal grain two passes long, and how audible
   the second pass is under the 9.6 %-per-tick fade and the release of voice `cur − 3`.
2. Byte app+0x2E4 (gain × detector output if set): no writer found.
3. `pitch_time + pitch_len < clock` mixes ms and samples; taken literally it never blocks.
4. The "glide and back" jump of FUN_080BBEF6 (start value not refreshed) for B's dip and
   tape-stop.
5. Sweep kind 2 uses the raw `p` as the interval multiplier (TUNNEL D has a formula there).
6. How a half- / double-speed (fractional rate) grain spends its length, and whether
   `frac_rate` left set on a voice matters for later 1.0 grains.
7. The window of roll voices is set on the previous `cur`, one tick late.
8. voice+0x390 as the grain's float phase (Shape = triangle cutoff).
9. D's apply sets max voice index 8, but FUN_8C042424 overwrites it before the first launch.

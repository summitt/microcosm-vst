# INTERRUPT A–D (presets 4–7): first static reading

Status: **first static reading, not emulator-checked, nothing ported** (2026-12-26). Read from
Ghidra's C (`re/tools/fn.sh`) and, for every call whose arguments matter (all launcher calls,
all `map` calls, the gain and start logic), from the instructions in `asm.tsv`; tables and
initial values from `re/build/mc_app.elf`. Items marked *(guess)* are interpretations; items
marked *(literal)* are what the code does even though it looks odd.

Notation as in `preset-strum.md` / `preset-tunnel.md`: app = 0x0800CDBC, engine = 0x08006450,
obj = 0x08004780, `clock` = 0x11B00968 (samples), `elapsed(c, t)` = `c − t` wrapped once into
0..86 400 000, `period` = app+0x2F0 (samples per beat, FUN_080D5988), `sp` = app+0x2F8 (scaled
period = one subdivided step, float samples, FUN_080D595C), `hold` = byte app+0x58
(FUN_080D5818), `shape` = app+0x60 (0..3, FUN_080D57F8), `reverse` = byte app+0x47D0
(FUN_080CC030), `subdiv` = byte app+0x302 (0x0800D0BE, requested subdivision 0..5; *(guess)*
index into the multipliers 4, 2, 1, 0.5, 0.25, 0.125 of table 0x11901068), `mix` = obj+0x10
(Mix law input; per `chain-gains.md` 0 = wet only … 0.5 = both full … 1 = dry only), `act` /
`rep` = Activity / Repeats (`*(0x080040FC)+8`, `*(0x08004104)+8`), `kc(n, x)` = FUN_080E2B04 =
`min(f2i((n−1)·x + 0.5), n−1)`, `rand(lo, hi)` = FUN_080E2D58 (inclusive), `roll(p)` =
FUN_080CC0D4 = `rand(0, 100) < p`, `map(x; a..b → c..d)` = FUN_080C0098 = `(x − a)·(d − c)/(b −
a) + c` (**not clamped**), `glide(v, t, r)` = FUN_080CC0F2 (up `v·(1+r) + 0.0001`, down `v·(1−r)
− 0.0001`, clamped at `t`), `ramp(t0, n)` = FUN_080E2C46 (0 → 1 linearly over `n` samples from
`t0`, then 1). One tick = 1 ms = 48 samples. L0 = launcher state 0 = engine+0x5C40 =
0x0800C090 (`L0.voice` = +0x14 = 0x0800C0A4).

## 1. Entry points and INTERRUPT-specific code

| What | A | B | C | D |
|---|---|---|---|---|
| ctor (descriptor at) | 0x080CC1A0 (0x11801334) | 0x080CC218 (0x11801378) | 0x080CC290 (0x118013BC) | 0x080CC308 (0x11801400) |
| `cbA` | 0x8C041370: `0x11801320 = clock` (written only) | 0x8C0414EC empty | 0x8C04163C empty | 0x8C04178C empty |
| per-tick callback (registered by the apply, app+0xB8C) | 0x8C04138A | 0x8C0414F6 | 0x8C041646 | 0x8C041796 |
| apply | 0x8C0413A0 | 0x8C04150C | 0x8C04165C | 0x8C0417AC |

Each per-tick callback is three instructions: `FUN_080CC808(variant, trigger)` with variant 0,
1, 2, 3. All effect code is in L2 right after ARP's step:

| Address | What |
|---|---|
| **FUN_080CC808(variant, trigger)** 0x080CC808–0x080CE418 | the step, every tick (§3–§5) |
| **FUN_080CC380()** 0x080CC380–0x080CC806 | burst roll and burst start; returns 1 if it started one (§3.4) |
| FUN_080CC0D4 / 080CC0F2 | `roll`, `glide` (shared with ARP) |

State is in 0x8C041924–0x8C0419B0 (L1 data after D's apply, all 0 in the image), 0x8C00022C[12]
/ 0x8C00028C[12] (cutoff / resonance arrays, shared with MOSAIC and ARP), 0x8C0001D4
(`onset_clock`) and 0x11801434–0x11801460. The ctors also write nine descriptor words each
(identical in the four; not read by the step).

## 2. Apply (all four)

`reset_defaults` (FUN_080BF916); max voice index (0x0800D450) = 10 (the step overwrites it
every tick, §3.1); `step_mult` = 2.0 (FUN_080D54EE; so `step_period()` = 2 beats); trigger
mode 1 for all; interval mode 4, interval 0; onset mode 0 for all; onset follow on for all;
**voice 0: live path on** (FUN_080B7E8A(voice 0, 1): `no_window` = 1, active, state 1 — voice 0
plays the record buffer 16 samples late, i.e. it is the input passed through the engine,
`voice-render.md` §2.4); `tempo_free` = 1; **pan mode 1** (every grain centred, 0.5); voice 0
pan 0.5; register the callback; `sync_engine` (FUN_080E087C).

Differences: A also sets voice 0 `window_req` = 0 (FUN_080BC288) and 0x11801320 = clock. D also
sets the LFO at app+0x640 (0x0800D3FC) depth 1.0 and `set_period(clock, beats 5.0, period)`
(replaced by the first tick). No apply touches filters, delay, levels or the detector.

## 3. The step, common part

Voices: **voice 0 = the live input**, voices 1–11 = grains. The effect is a two-state machine,
byte `on` (0x8C04196D): `on = 0` the live voice sounds; `on = 1` ("interrupt") the live voice
is faded out and the newest grain voice `cur` (0x8C041978 = `on ? L0.voice : 0`) is faded in,
16 ms linear cross-fade. Inside an interrupt a second, shorter state `burst` (0x8C04197C) can
replace the normal looping grain by a stutter or a roll.

### 3.1 Order of a tick
```
1.  max voice index = 4 if elapsed(clock, app+0x330 request_time) <= 96000      # first 2 s
        else sp < 25000:  shape 2 or 3 → 9, else 10
        else:             shape 2 or 3 → 6, else 7
2.  set_direction_all(reverse == 1)
3.  launched = burst_launched = 0; timed = 0
    step = next_step(trigger, 8, 1.0)                    FUN_080D7490, one step = sp
    if step changed:
        n1 = rand(16, 31); n2 = rand(16, 31); res_d = rand(10, 80)/100      # used by D only
        if onset_flag (app+0xA5) and menu (app+0x4B3C) == 0
           and step_period() < elapsed(clock, onset_clock)
           and cycle_start + cycle_len − 768 < clock and trigger == 0
           and timed_onset() (FUN_080D6308): timed = 1
4.  per-variant burst probabilities (§4)
5.  LFO app+0x640: mode 11, FUN_080C0D90(lfo, 1.0, period)     # new random 0..1 each beat, slewed 15 %/tick
6.  if trigger > 0 or timed:                                    # an onset
        forced = 1; trig = 1; cycle_start = clock; bars = rand(1, 3)
        if roll(f2i(60·rep) + 40) or rep > 0.9:
            if rep > 0.9:    on = 1; onset_clock = clock; burst_launched = start_burst(); delayed = 0
            elif roll(33):   on = 0; burst = 0; delayed = clock + period           # start one beat late
            else:            on = 1; onset_clock = clock; burst_launched = start_burst(); delayed = 0
        else:                on = 0; delayed = 0; burst = 0; roll_kind = 0          # this onset is not interrupted
        lfo.set_period(clock, 1.0, period)                      # phase reset
7.  if hold and on == 0:
        on = 1; onset_clock = cycle_start = clock; burst_launched = start_burst(); forced = 1
8.  base = subdiv 0, 1: 2·period;  2: period;  3, 4, 5: f2u(0.5·period)
    cycle_len = f2u(bars · base)                                # 0.5 … 6 beats, recomputed every tick
    window = shape 0 → 0 (flat), 1 → 1 (decay), 2 → 4 (sine), 3 → 3 (rise)
9.  if elapsed(clock, cycle_start) < cycle_len and delayed != 0 and delayed <= clock:
        if on == 0: cycle_start = clock; burst_launched = start_burst()
        on = 1
    elif cycle_start + cycle_len − 768 < clock and !hold and !burst:
        on = 0                                                   # the interrupt ends 16 ms before the cycle
10. mult = 1.0;  if shape == 2: mult = 0.5                       # sine window → 50 % overlap
11. launch (§3.2 / §3.3 / §3.4)
12. if on changed: fade (glider 0x0800CC2C) → 1.0 if on or hold, else 0.0, over 16 ms, linear
    cur = on ? L0.voice : 0
13. per-variant voice treatment of `cur` (§4): sets cut_t, res_t, cut0_t
14. filter, gains, start, levels (§3.5)
```
So **Repeats is the probability that an onset is interrupted** (40 % at 0 … 94 % at 0.9; above
0.9 always and never delayed); one third of the accepted onsets start one beat late (only if
`cycle_len` is longer than a beat). An interrupt lasts `bars·base − 16 ms`, `bars` random 1–3.
A sustained note is re-rolled through the timed onset once the cycle has ended and 2 beats have
passed since the last onset.

### 3.2 Normal launch — FUN_080BD832 (every tick while `!burst` and `!hold`, **also when `on == 0`**)
Call (20 arguments, stack checked): `(engine, sp, i2f(period), i2f(cycle_len)*, window, first
1, end 12, sp·(1 or 2)*, 1*, v = min(2·act, 1), mult, 1.0*, L0, 0*, 1*, 0*, ofs_range,
speed_var, glide_var, forced)`; `*` = not read by the callee. `ofs_range`, `speed_var`,
`glide_var` are per variant (§4). Launcher fields: +0x04 last, +0x14 voice, +0x1C rate, +0x20
rate target, +0x24 rate glide, +0x28 len, +0x38 last speed change, +0x3C launched.
```
if forced: k = rand(0, kc(6, v))                       # v = 0: always 0;  act >= 0.45: 0..5
    len = [min(sp, period), min(2·sp, period), max(0.5·sp, 0.125·period),
           0.5·period, 0.25·period, min(sp, period)][k]
due = f2u(mult·len) < elapsed(clock, last)  or  voice L0.voice is idle  or  forced
if glide_var == 0: rate_glide = 1.0
v = first idle voice in 1..11 (needs count_active() < budget)
if due and v exists:
    trigger mode 1; interval mode 4, interval 0; onset follow on, onset mode 0
    onset_offset = 1;  if ofs_range != 0 and !forced:
        n = table 0x880000C0[rand(0, ofs_range)]       # 1 1 2 1 1 2 3 1 (1 1 2 1 …)
        if onset n back is valid: onset_offset = 1     (literal: looks inverted)
        else: walk toward newer onsets; onset_offset = the first valid one (or 1)
    crush period request = rand(0, 32); pan 0.5; window_req = window; length = f2u(len)
    if speed_var == 0: rate target = 1.0; speed mode 0
    elif elapsed(clock, last speed change) > 48000:
        rate target = [1.0, 0.5, forced ? 1.0 : 2.0, 0.5][rand(0, kc(4, speed_var))]; last speed change = clock
    rate_glide = 0.1;  if glide_var > 0 and rand(0, 100) < 50:
        rate_glide = 1 / (rand(25, f2i(90·glide_var) + 10)/100 · period/48)
    lag_req = 1, 3, 7 if mult is 2.0, 4.0, 8.0, else voice byte +0x378 != 0 (0)    # here always 0
    last = clock; launched = 1; L0.voice = v
rate = glide(rate, rate target, rate_glide)            # every tick
if speed_var != 0: FUN_080BBCE0(engine, L0.voice, rate)     # frac_rate = 1 and the voice rate
return launched                                         # does not start the voice
```
The grain therefore **loops**: a new copy is launched as soon as the last one has gone idle
(or every `0.5·len` with the sine window), each one from the record position of the latest
onset (`read_start = onset position − 16`; with no valid onset the trigger falls back to the
last `len` samples). `len` is fixed at the onset (the forced call), which runs whether or not
the onset was accepted. When `on == 0` the launcher still configures an idle voice every tick,
but the start (§3.5) goes to voice 0, so nothing new sounds *(literal)*.

### 3.3 Hold
With `hold` and no burst the launcher is skipped: `L0.voice = max(L0.voice, 1)`, `on = 1`, and
when that voice is idle and `count_active() < budget − 1` it is started again (FUN_080BA2F0)
with its old settings — the last grain repeats until Hold is released.

### 3.4 Bursts — FUN_080CC380 (`start_burst`), called where an interrupt starts
```
if !roll(P_burst) or elapsed(clock, roll_end) <= 24000 or burst: burst = 0; return 0
burst = 1; on = 1
if roll(P_roll): roll_kind = 1                         # (a third roll on scratch +0x90 is ignored)
if !roll_kind:                                          # STUTTER
    m = [0.5, (unchanged), 1.0][rand(0, 2)]             # literal: 0.0 until first set (see §8)
    q = rand(0, 4): frac, count = (0.25, 4·rand(1,2)), (0.25, 4·rand(1,2)), (0.5, 4·rand(1,2)),
                                  (0.125, 4·rand(1,2)), (1.0, 2·rand(1,2))
    blen = period·frac;  while m·blen < 2400: blen *= 2
    FUN_080BCBBC(engine, 1, 12, count, row 1, blen, m, L0, 0, forced 1);  burst_launched = 1
    burst_len = f2u(count·blen·m)
else:                                                   # ROLL
    dir = rand(0, 1) ? 3 : 1
    n = f2i([2.0, 1.0, 0.5, 0.25][rand(1, 4) − 1])      # 2, 1, 0, 0 if f2i truncates (guess)
    if cycle_len < period·n: n −= 1
    FUN_080BE104(engine, window 0, 2, 12, 0.125·period, onset 1, mult 0.5, gain 0.5, L0, 0, follow 1, 0, lag 1, forced 1)
    burst_launched = 1;  burst_len = f2u(n·period)
burst_start = clock;  return 1
```
Every tick while `burst` (instead of §3.2):
- **stutter:** `burst_launched = FUN_080BCBBC(engine, 1, 12, count, 1, blen, m, L0, 0, 0)`;
  `burst = 0` once `elapsed(clock, burst_start) > burst_len`. The launcher (§7) starts `count`
  grains of `blen`, one every `m·blen`, each from an **older onset**: `onset_offset` =
  1, 2, 3, 4, 4, 3, 2, 1 (count 8), 4, 3, 2, 1 (count 4) or 2, 1 (count 2), falling back to 1
  when that history slot is empty. It does not touch window, pan or speed.
- **roll:** `t = elapsed(clock, burst_start) / (n·period)`; `x = map(t; 0..1 → 0.05..0.25)`
  (dir 1) or `0.25..0.05` (dir 3); `burst_launched = FUN_080BE104(engine, 0, 2, 12,
  0.125·period, 1, x, 0.65, L0, 0, 1, 0, 0, 0)`: flat-window grains of an eighth of a beat from
  the latest onset, a new one every `x·len` (3 … 16 ms at 120 BPM), slowing down or speeding
  up — a buzzing roll whose rate sweeps. When `elapsed > n·period`: `burst = roll_kind = 0`,
  `roll_end = clock` (bursts are then blocked for 0.5 s). With `n = 0` the roll is a single
  eighth-beat grain played twice (lag 1) *(literal)*. `cut_t` is capped at 0.85 during a roll.

### 3.5 Filter, gains, starts (tail of every tick)
```
if len_req(cur) < 12000: cut_t = min(cut_t, map(len_req; 1200..12000 → 0.7..1.0))   # short grains darker
if roll_kind: cut_t = min(cut_t, 0.85)
for i in 1..11: cut[i] = glide(cut[i], cut_t, 0.096);  res[i] = glide(res[i], res_t, 0.096)
cut[0] = glide(cut[0], cut0_t, 0.00096)
every 3rd tick, or on an onset, or when a launch happened:
    set_voice_cutoff(i, cut[i]) for 0..11;  set resonance(i, res[i]) for 1..11 (FUN_080BBAC6)
f = fade.value()                                        # 0..1, 16 ms linear (FUN_080C15A8)
if cur == 0:  for i in 1..11: set_voice_gain(i, gain(i)·f)       # grains die with the fade
else:
    env = 1.0;  shape 3: env = min(2·ramp(cycle_start, cycle_len), 1)          # fade in over the first half
                shape 1: env = min(2·(1 − ramp(cycle_start, cycle_len)), 1)    # fade out over the second half
    FUN_080BC36E(engine, cur, 1, 12, 0.096): voices 1..11 other than cur: gain = max(0.904·gain − 0.0001, 0)
    set_voice_gain(cur, f·env)
voice 0 (live): mix < 0.5:  gain = (1 − dry_gain)·(1 − f·env)     # dry_gain = obj+0x1D8 as a fraction (= 2·mix)
                else:       gain = 0
if (launched or burst_launched) and cleared_time < clock and not (mix > 0.1 and trigger):
    start voice cur (FUN_080BA2F0)                      # cur == 0: a no-op on the live voice
if trig and on and burst and no launch this tick and cleared_time < clock and mix <= 0.1:
    start the first idle voice (FUN_080BB06A) if count_active() < budget − 1     (literal)
every 11 ticks: every voice set_level(level_glide())   (FUN_080D634E; 1.0 unless the looper lowers it)
LEDs (0x0800D5F8..) from burst / roll_kind / fade
```
So only the newest grain is audible (`f·env`); every older grain falls 10 % per tick (about
50 ms). The **dry signal**: the chain's own dry path is not touched. What is interrupted is
the copy of the input that voice 0 feeds into the wet path, at gain `1 − dry_gain`: with Mix
fully wet the input passes through voice 0 and is cross-faded out for the length of the
interrupt (a true replacement); toward the centre of Mix that copy shrinks as the dry path
grows; from the centre to full dry voice 0 is silent and the grains are simply added. On the
tick of a real trigger with `mix > 0.1` the start is skipped; the next tick relaunches (the
voice is still idle, so the launcher is due again) — a 1 ms delay.

## 4. The four presets

Common to all: grain length options grow with **Activity** (`v = min(2·act, 1)`, §3.2), window
and envelope from **Shape**, interrupt probability from **Repeats**, cycle length from the
**subdivision** and tempo, direction from Reverse. **Filter** and **Space** are not read (global
chain only). Scratch words: `P_burst` = engine scratch +0x88 (0x0800C084), `P_roll` = +0x8C
(0x0800C088), +0x90 = 0. B and D also write scratch +0x6C / +0x70 (0x0800C068 = 0 *(literal:
`map(0.5; 0.5..1 → 0..100)`)*, 0x0800C06C = `f2i(20·act)`), which only ARP's step reads.

| | A | B | C | D |
|---|---|---|---|---|
| `P_burst` % | act > 0.5: `map(act; 0.5..1 → 0..40)`, else 0 | `40·act` | `40·act` | `min(f2i(100·act), 50)` |
| `P_roll` % | act > 0.75: 25, else 0 | 0 | 0 | 50 |
| `ofs_range` | act > 0.5: `kc(8, map(act; 0.5..1 → 0..1))`, else 0 | 0 | 0 | as A |
| `speed_var` | 0 | `min(2.5·act, 1)` | 0 | 0 |
| `glide_var` | 0 | act > 0.35: `map(act; 0.35..1 → 0..1)`, else 0 | 0 | 0 |
| engine delay | off | off | **on** | off |
| crusher | off (all voices, every tick) | on `cur`, follows the rate | off (all) | on `cur` (also the live voice), LFO-driven |
| speed mode of `cur` | 0 | (fractional rate) | 0 | 0 |

**A — plain interrupt.** `cut_t = 1.0`, `res_t = 0`, `cut0_t = 1.0`. The latest onset loops at
1× for the cycle. Activity above 0.5 brings stutter bursts (up to 40 % of interrupts), above
0.75 a quarter of the bursts are rolls, and `ofs_range` lets a grain start at an older onset
(rarely, see the literal note in §3.2).

**B — tape speed.** Each launch (at most once a second) draws a rate target 1.0 / 0.5 / 2.0
(`kc(4, speed_var)`: act < 0.07 only 1.0; < 0.2 also 0.5; < 0.33 also 2.0; above that 0.5 twice
as likely); the rate glides there by 10 % per tick, or (act > 0.35, half of the launches) slowly
with a time constant of 25 … (10 + 90·g) % of a beat — tape-stop / spin-up bends. A forced
launch (the onset tick) never picks 2.0. Per tick, with `d = act > 0.5 ? map(act; 0.5..1 →
0..1) : 0` and `r` = the rate of voice `cur` (FUN_080B7B78):
```
if cur != 0 and act > 0.5 and r < 1.0:  crusher on cur; p = f2i(map(r; 0.5..1.0 → 32·d..0))
elif cur != 0 and act > 0.5 and r > 1.0: crusher on cur; p = f2i(map(r; 1.0..2.0 → 0..32·d))
else: crusher off cur; cut_t = 1.0; res_t = 0
if crusher: crush period(cur) = p; cut_t = map(p; 0..32 → 0.7..0.65); res_t = map(p; 0..32 → 0..0.7)
cut0_t = 1.0
```
So a bent grain is sample-and-held every `p` samples (up to 32 = 1.5 kHz rate), darker and more
resonant the further the pitch is from 1×. Bursts are stutters only.

**C — echo and filter sweep.** Delay switch on (byte 0x0800C3E4 = 1). With `cur == 0`: delay
level 0, `cut0_t = 1.0`. With `cur != 0`, `t = ramp(cycle_start, cycle_len/4)`:
```
delay.set_times(107.0 ms, 115.0 ms);  delay filter bandwidth 0.7 (FUN_11A06F2E on 0x0800C3E8)
act > 0.5:  delay level = map(act; 0.5..1 → 0..0.5)·t;  feedback = map(act; 0.5..1 → 0..0.4)·t
else:       delay level = 0
cut_t = burst ? 1.0 : map(t; 0..1 → 1.0..0.65);   res_t = map(t; 0..1 → 0..0.8)
```
The looping grain closes and rings over the first quarter of the cycle; Activity above 0.5
adds a slap echo that rises with it. Bursts are stutters only.

**D — bit-crush.** `P_roll` = 50. `d` as in B. Per tick:
```
if d > 0: crusher on cur
          p = map(lfo.out; 0..1 → n1·d .. n2·d)        # n1, n2 = rand(16, 31), redrawn every step
          crush period(cur) = f2i(p);  res_t = res_d    # rand(10, 80)/100 per step
else:     p = 0; crusher off cur; crush limit(cur) = 0; crush period(cur) = 0; res_t = 0
crush limit(cur) = p > 16 ? map(p; 16..31 → 0.11..0.25)·5e-5 : 0        (FUN_080BA40A; hard clip, shift 4)
cut_t = cut0_t = map(p; 0..32 → 0.94..0.8)
```
`lfo.out` is a random value 0..1 redrawn every beat (restarted at each onset) and slewed, so
the hold period wanders between two random values 16–31·d. `cur` is 0 when no interrupt is
running, so with Activity above 0.5 **the live voice is crushed too** (its cutoff follows at a
hundredth of the speed). Half of the bursts are rolls.

## 5. Knobs and tempo (summary)

| Control | Effect |
|---|---|
| Activity | grain length variety (0: always `min(sp, period)`; ≥ 0.45: six choices); burst probability; per variant: older-onset offsets (A, D), speed bends (B), crush depth (B, D), echo level and feedback (C) |
| Repeats | chance that an onset is interrupted, `40 + 60·rep` %; > 0.9: always, at once |
| Shape | 0 flat window; 1 decay window and the grain fades out over the cycle's second half; 2 sine window with 50 % overlap; 3 rise window and fade-in over the first half. 2 and 3 lower the voice cap by one |
| Time / subdivision | `sp` (grain length options, step for the timed onset and the random redraws); `subdiv` picks the cycle base 2 beats / 1 beat / half a beat |
| Tempo | `period`: grain lengths, cycle, delayed start (one beat), burst lengths, LFO period |
| Mix | below centre the live voice carries `1 − dry_gain` of the input and is what gets interrupted; above 0.1 no start on the trigger tick |
| Filter, Space | not read by this code |
| Hold | forces an interrupt and repeats the last grain |
| Reverse | direction of all voices |

## 6. State

| Address | Meaning |
|---|---|
| 0x8C04196D / 0x8C04196C | `on` / the value the fade was last set for |
| 0x8C041978 | `cur` (voice index; 0 = none) |
| 0x8C04197C | `burst` (byte) |
| 0x8C04197D | `roll_kind` (byte; 1 = roll) |
| 0x8C04197E, 0x11801454 | bytes only ever cleared (the second is passed to the launcher, unread) |
| 0x8C04198C / 0x8C04198D | `launched` / `burst_launched` this tick |
| 0x8C041998 | `cycle_start` |
| 0x8C0419A8 | `bars` (1..3) |
| 0x8C0419AC | `cycle_len` (samples) |
| 0x8C0419A4 | cycle / burst end clock (written only) |
| 0x8C04199C | `delayed` start clock (0 = none) |
| 0x8C0419B0 | window code |
| 0x8C041970 | `mult` (1.0 / 0.5) |
| 0x8C041974 | `speed_var` |
| 0x8C041984 | `burst_start` |
| 0x8C0419A0 | `burst_len` (samples) |
| 0x8C041990 | `roll_end` (clock of the last roll's end; 0.5 s burst lock-out) |
| 0x8C041958 / 0x8C041960 / 0x8C041980 | stutter `m` / `blen` / `count` |
| 0x8C041950 / 0x8C041954 | roll `dir` (1 / 3) / `n` beats |
| 0x11801434 / 0x11801438 | last stutter draws `q` / `m` index |
| 0x8C041924 / 0x8C041928 / 0x8C041930 | `cut_t` / `res_t` / `cut0_t` |
| 0x8C041968 | `d` (B, D) |
| 0x8C041938 / 0x8C04193C / 0x8C041948 | `n1` / `n2` / `res_d` (D) |
| 0x8C041994 | `env` |
| 0x8C00022C[12] / 0x8C00028C[12] | `cut[]` / `res[]` |
| 0x8C0001D4 | `onset_clock` (written when an interrupt starts at once, not on a rejected or delayed onset) |
| 0x1180144C / 0x11801450 | step / step applied |
| 0x1180145C / 0x11801460 | filter tick counter (3) / level tick counter (11) |
| 0x0800CC2C | fade glider (start +4, value +8, target +0xC, curve +0x10, length +0x14, start clock +0x20) |
| engine+0x5C40 (0x0800C090) | launcher 0 |
| app+0x640 (0x0800D3FC), out 0x0800D418 | the LFO (mode 11) |

## 7. Shared engine functions the other notes do not cover

| Address | Meaning |
|---|---|
| **FUN_080BD832** | the looping launcher with length / onset / speed variation, §3.2 (20 arguments; forced flag is the last) |
| **FUN_080BCBBC**(engine, first, end, count, row, len, mult, launcher, wrap, forced) | counted launcher: `forced > 0` → `L.count = count`, due; due also when `f2u(len·mult) < elapsed(clock, L.last)`; `L.count <= 0` → nothing (byte L+0x11 = 1). On a launch (first idle voice in `first..end`): trigger mode 1, length `f2u(len)`, interval mode 4 / 0, onset follow, onset mode 0, `onset_offset = table 0x8C04098C[row][wrap(L.count − 1, 8)]` (row 0: 1..8; row 1: 1 2 3 4 4 3 2 1), 1 if that onset slot is invalid; launched flag (L+0x3C) only if `cleared_time < clock`; `L.count −= 1`, `L.last = clock`; `wrap == 1` and count 0 → restart the count; `L.voice = v` (+0x14 and +0x6C). Does not start the voice. |
| FUN_080BE104 | as in `preset-strum.md` §2.2 (argument layout confirmed here) |
| FUN_080BC36E(engine, sel, first, last, r) | voices `first..last`: `sel` glides up to 1.0 (`(1+r)·g + 0.0001`), the others down to 0 (`(1−r)·g − 0.0001`) |
| FUN_080B7B78(engine, i) | voice i's rate as a float (0 if unset; 1.0 for i ≥ 12) |
| FUN_080BB1E2(engine, i) | voice i `len_req` (+0x184) |
| FUN_080BC220(engine, i, x) / FUN_080BC244(engine, x) / FUN_080B7E3A(voice, x) | crusher switch (+0x3C) for voice i / all / a voice |
| FUN_080B7F50 / 080B7F60(voice) | crush period request (+0x174) set / get |
| FUN_080BA40A(voice, x) | crush limit, shift 4 |
| FUN_080B8338(voice, n) | `lag_req` (+0x1EE) = n |
| FUN_080C14AA(g, target, curve, ms) / FUN_080C15A8(g) | timed glider: from the current value to `target` over `ms·48` samples through curve FUN_080E2144 (0 = linear); value |
| FUN_080E2CD0(t, n) | `elapsed(clock, t) > n` |
| FUN_080CE490(app, n) | max voice index (app+0x694) = n |
| FUN_080C006C(x) | `min(x, 1.0)` |
| FUN_080CC000 / 080CC010 / 080CC030(app) | app+0x4B3C (menu) / byte app+0xA5 (onset flag) / byte app+0x47D0 (reverse) |

## 8. Open points for the emulator

1. Stutter `m` (0x8C041958) is not written when the draw is 1; it is 0.0 in the image, so a
   first stutter with that draw runs `while 0·blen < 2400: blen *= 2` — what the soft-float
   does at overflow (and whether the pedal stalls) is not settled. A re-implementation should
   start `m` at 0.5 *(guess)*.
2. `f2i` of 0.5 / 0.25 for the roll length `n` (0 if it truncates → half of the rolls last one
   tick); `n − 1` can reach −1.
3. The inverted-looking validity test for `ofs_range` in FUN_080BD832.
4. The scale of the crush limit in D (5.5e-6 … 1.25e-5 of full scale, then ×16) against the
   voice's sample scale: how loud the clipped grain is.
5. That the live voice's gain really is `1 − dry_gain` (0x08004958 read as a fraction) and that
   nothing else mutes the chain's dry path.
6. Launcher 0's rate starts at 0 after the reset and climbs by the glide; in B the first grains
   after a preset load may start slow (only if an interrupt comes within ~0.1 s).
7. The max voice index 4 for the first 2 s after the preset request, and 6 / 7 for slow steps
   (`sp ≥ 25000`).

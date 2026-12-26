# ARP A–D (presets 0–3): first reading

Status: **in progress** (Plan 5). This note is the first pass over the decompiled code
(`arp_step_080cac9a.c`, `re/tools/fn.sh`) and what the emulator shows
(`cargo test -p mc-diff --release --test arp -- --nocapture`). Nothing here is ported or
bit-exact yet; items marked *(guess)* are readings of the code not yet checked against the
instructions.

## 1. Entry points

| What | Address | Notes |
|---|---|---|
| applies A, B, C, D | 0x8C040B6C, 0x8C040D0E, 0x8C040E68, 0x8C040FD6 | the same setters; D sets the max voice index 10, the others 11 |
| per-tick callbacks | 0x8C040B56, 0x8C040CB2, 0x8C040E52, 0x8C040FAE | each calls the step code with its variant 0–3 |
| step code | FUN_080CAC9A(variant, trigger) | L2, 0x080CAC9A–0x080CC000, every 1 ms tick |
| interval pick | FUN_8C041110(step) → R0 | Ghidra shows `void`; the result is in R0 (asm 0x8C041110–0x8C0411B0) |
| window | FUN_8C0411B2(Repeats) | `ms = 4 p + (64 p − 4 p)·rep`, `p` = FUN_080D594C(app); 0x11801244 = ms, 0x11801248 = ms·48 |
| note gain | FUN_8C041256() | 0x11801240 = `1 − elapsed(clock, onset clock) / window`, floored at 0; 1.0 when FUN_080D5818(app) ≠ 0 |

**Apply** (all four): 0x11801234 = 0x11801238 = 0; `reset_defaults` (FUN_080BF916); max voice
index; lag 0 on all voices (FUN_080BB6BA); `step_mult` = 2.0 (FUN_080D54EE); FUN_080BB3E8(1)
(`tempo_free` = 1); FUN_080BEFDE(1); interval mode 4 (FUN_080BC1DC); FUN_080BB440(0);
FUN_080BC03C(1) (onset follow on, all voices); detector attack 200, release 250 000
(FUN_080C0BE8 / FUN_080C0C28 on 0x0800D078); register the per-tick callback; `sync_engine`.

**Per-tick callbacks before the step code:** B sets scratch +0x48 (0x0800C044) =
`f2i(50·Activity)`, scratch +0x28 (0x0800C024) = 0 and 0x11801234 to the same value; D sets
scratch +0x48 = 25 and +0x6C (0x0800C068) = 25. A and C set nothing.

## 2. What the step code does (outline)

`steps = f2i(7·Activity) + 1` (0x11801230). The step counter is
`next_step(trigger, steps + 1, 1.0)` (FUN_080D7490, already ported for MOSAIC).

- **On a trigger** (an onset): the onset clock (0x8C0001D4) = clock, the onset's record
  position is taken (FUN_080B7AAE: engine+0x12C), notes left (0x11801284) = `steps`, the voice
  that was playing is asked to stop (FUN_080B81B0: voice+0x434 = 1), and a random length factor
  is drawn: `rand(window/2 .. window) / window` with window = half of detector field 0x0800D0B4.
- **When the step counter moves:** an idle voice among 0–11 is taken (FUN_080BB0CE), the
  variation roll FUN_080BF2FE(engine, voice, 1) draws 19 percentage flags into the engine's
  scratch block and sets the voice's direction / speed and lag from them, the voice's onset
  mode and offset are set (trigger step: mode 5 with the fixed start; otherwise mode 0 and the
  interval from FUN_8C041110), a pitch glide may be set up (FUN_080BBE34 / FUN_080BBEB6,
  depending on scratch flags +0x10, +0x1C, +0x1E, +0x27, +0x28), the grain length is set from
  the tempo (FUN_080D5988 × 0.25, 0.5 or 1 by detector byte 0x0800D0BE, plus 400), and the
  voice is asked to start (FUN_080BA2F0: state = 0 while under budget). On a trigger step with
  the Mix law input above 0.1 no voice starts; the note count goes up instead.
- **Every tick:** the pitch glides advance (FUN_080BBEF6), each voice's gain is set (the
  playing ARP voice gets the note gain 0x11801240, the others glide toward a quarter of
  theirs *(guess)*), every 11 ticks every voice's level is `0.8 · level_glide`, and the voice
  filter cutoff and resonance glide toward targets that depend on the variant: A from the
  voice's envelope shape (FUN_080C12DC, FUN_080C0098 mapped to 0.8–0.95), C from two random
  draws (35–100 % and 0–70 %), D from the object at 0x08004128 with a random crush period
  (16–31) and cutoff (55–70 %).
- A second launcher (FUN_080BCD4A, launcher state engine+0x5C40, table 0x8C04098C) takes over
  when the percentage at scratch +0x88 (0x0800C084) rolls true; 0x11801298 marks it running.

## 3. Shared engine code ARP needs that the port does not have yet

Small setters / getters: FUN_080B7AAE, 080B7CD8, 080B7E3A, 080B7F50, 080B7F90, 080B7FD0,
080B81B0, 080BA2F0, 080BB1AE, 080BB1E2, 080BB696, 080BB97C, 080BBAC6, 080BC018, 080BC03C,
080BC340, 080C0BCA, 080C00F6, 080CC0D4, 080CC0F2 (the glide with a rate argument).

Larger: **FUN_080BF2FE** (variation roll, 119 lines), **FUN_080BCD4A** (second launcher,
15 arguments), **FUN_080BBE34 / 080BBEB6 / 080BBEF6** (per-voice pitch glide through the
object at voice+0x2C0: FUN_080C14AA, 080C14E8, 080C15A8, and the voice rate setters
FUN_080B8068 / 080B8086 / 080B7FF0), **FUN_080C12DC / 080C0098** (envelope shape → cutoff),
the object at 0x08004128 (FUN_080C0428, 080C0512, 080C05FE, 080C0632), the tempo getters
FUN_080D594C, 080D595C, 080D5988, 080D5818, 080D57F8, and the interval tables at 0x119004EC,
0x1190052C and 0x8C04098C with the onset history bytes at engine+0x5ADC.

The voice render's fractional-rate path (speed mode 4, the rate glide) is in `voice.rs` but
has only been proven on MOSAIC's calls; ARP is the first preset to use it.

## 4. What the emulator shows (oracle check, `crates/mc-diff/tests/arp.rs`)

Programs 0–3 load and run. With Activity at CC 64, Time at 4X and a 0.2 s noise burst every
2 s, over 8 s: the step code runs 8 000 times (every tick), 4 of them with a trigger, the step
counter moves 64 times, the step code asks for a voice start 60 times (not on the 4 trigger
steps), voices 0, 1 and 2 play in turn and at most 3 play at once.

Two traps for the port's tests:
- With the power-on subdivision a step is 2 s long and a trigger restarts the step period, so
  bursts placed on the step grid never give a step without a trigger (and no voice starts).
- 0x11801294 is 0 in these runs, so the notes-left counter (0x11801284) runs below zero
  between onsets; the firmware does this, and the port must too.

## 5. Second reading: the step code from the instructions (2026-12-26)

Read from `asm.tsv` 0x080CAC9A–0x080CBFA8 and from a dump of the emulator's memory after each
preset's apply. Still not ported to `mc-dsp`; nothing here is bit-exact-proven.

**Tables** (the same for all four presets):

| Address | Contents | Used |
|---|---|---|
| 0x119004EC | 1 1 2 1 3 1 2 1 1 3 2 1 1 3 2 1 | interval when 0.15 ≤ Activity < 0.5 |
| 0x1190052C | 1 2 3 4 5 6 7 8, 1 2 3 2 1 2 3 2, 8 7 6 5 4 3 2 1 | interval when Activity ≥ 0.5 (only the first row is reachable: the index is below 8) |
| 0x8C04098C | 1..8, 1 2 3 4 4 3 2 1 | second launcher's table |

FUN_8C041110(i): `i = wrap(step counter, steps)`; Activity < 0.15 gives 1; the result is the
voice's `onset_offset` (+0x330) with onset mode 0, i.e. **how many onsets back the step plays**.
If that history slot is not valid it walks toward newer slots until one is.

**Variation percentages** (engine+0x5BEC.., scratch +0x40..) after the applies and one tick at
Activity CC 64: A and C all 0; B +0x48 = 25 (`f2i(50·Activity)`); D +0x48 = 25 and +0x6C = 25.
The second launcher's percentage (+0x88) is 0 in all four, so FUN_080BCD4A never runs in ARP
as shipped. With every flag false the variation roll leaves speed mode 5, lag 1, offset 1.

**Rate per step** (FUN_080BBE34(engine, voice, ratio, 5.0, 0, 0)): the flag byte at scratch
+0x1E (from +0x48) asks for 0.5; the one at +0x1C (from +0x40, which B loads from 0x11801234
only on a step without a trigger once notes-left is below `[0x11801294] − 1`) asks for 2.0 on a
step without a trigger; both give 1.0. A shifted ratio is taken only when the clock is past the
last one's time plus one step (0x11801258 + 0x11801254), else 1.0.

**A trigger step** restarts the step counter, sets notes-left to `steps`, stops the playing
voice, and starts no voice when the Mix law (FUN_11A01A26 on 0x08004780) is above 0.1.

**Grain length:** tempo field +0x2F0 (24 000 at 120 BPM) × 0.5 for detector byte 0x0800D0BE =
0, 1, 3, 4; × 1 for 2; × 0.25 for 5; plus 400. Step period: tempo field +0x2FC (125.0 at
120 BPM, 4X).

**Every tick:** note gain to the ARP voice; every other voice gets
`glide(gain, 0, 0.25) · note gain`. Cutoff and resonance glide by 0.0959 a tick toward: A (and
B) `map(shape(…), 0..1 → 0.8..0.95)` and 0; C `rand(35, 100)/100` and `rand(0, 70)/100`, drawn
each step; D the crush cutoff `rand(55, 70)/100` while the object at 0x08004128 runs (started
with a 25 % roll each step for 3 periods; crush period `rand(16, 31)` approached by 1 a tick).
They are written to the voices every 3rd tick (FUN_080BB97C, FUN_080BBAC6).

## 6. Pocket AMP rewrite (ahead of the Rust port)

At the user's request (2026-12-26) ARP went into the Pocket AMP firmware first, written from §5
rather than from a proven Rust port: `pocketamp/src/dsp/pd_mosaic.c` (`arp_tick`). It is an
approximation by design (see Plan 5) and has not been compared with the emulator; when the Rust
port is emulator-matched, check the rewrite against its renders.

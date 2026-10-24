# MOSAIC A–D and the program layer (Plan 3 Task 14)

Port: `crates/mc-dsp/src/presets/` — `mod.rs` (`PresetProgram`, `ProgramCtx`, `program_for`,
`DESCRIPTOR_STEPS`), `layer.rs` (`ProgramLayer`: the preset change and the per-tick callback, a
`PresetLayer` of the control tick), `control.rs` (`PresetControl`: FUN_080D6C96's state, the
envelope and LFO generators, the float detector, the step counter, the level glide), `mosaic.rs`
(`Mosaic`, `MosaicState`). Engine addition: the Hold setter `GrainEngine::set_hold` (FUN_080BB59A,
`voice/setters.rs`) and the engine field `hold_time` (+0x1E4). Proof:
`crates/mc-diff/tests/mosaic.rs`. Decoders: `decode_preset_control`, `decode_mosaic`,
`decode_program_layer`, `decode_envelope`, `decode_lfo`, `decode_callback` in
`crates/mc-diff/src/decode.rs`. Emulator support: `Machine::call_observed`,
`boot::timer_tick_observed`, `audio::finish_block_observed` (stop at chosen addresses inside the
timer tick).

app = the application object 0x0800CDBC; obj = the audio object 0x08004780; engine = 0x08006450;
P = the preset object app+0x30C; `clock` = the sample clock 0x11B00968. `*` is binary32 multiply
etc. in the order given (the ROM's soft-float, IEEE); `<` on floats is IEEE (false with NaN; the
step code's inline sign-magnitude compares are the same); `f_ge` is 0x040217D0; `f2u` 0x0402101C,
`f2i` 0x04020FD8, `u2f` 0x040218A0, `i2f` 0x04021854. `elapsed(c, t)` = `c - t` wrapped once into
[0, 86 400 000). "Negative" / "positive" are the firmware's inline bit tests (sign set and not
-0 or NaN / sign clear and not +0 or NaN).

## 1. Where it is

| What | Code | Called from |
|---|---|---|
| preset select | FUN_080DF6FC(idx) | MIDI PC (idx + 0x80), the selector |
| change request | FUN_080D7058(app, idx) | FUN_080DF6FC |
| pending-load check | inline in FUN_080DED5C's preamble | every mode-tick call |
| load | FUN_080DD626 → FUN_080DCE78(app, idx) | the check above |
| per-tick preset callback | FUN_080D6C96(app) | mode-tick case 2 (once per 1 ms tick) |
| apply | FUN_080E0734(P) → descriptor +8 | FUN_080D6C96 |
| MOSAIC A apply | 0x8C048D94 | descriptor 20 |
| MOSAIC B, C, D apply | 0x8C048F40, 0x8C048FE4, 0x8C049088 (each: 0x8C049134, register, FUN_080E087C) | descriptors 21–23 |
| MOSAIC per-tick callbacks | 0x8C048D82, 0x8C048F2E, 0x8C048FD2, 0x8C049076 = FUN_8C0498B0(variant 0–3, trigger) | FUN_080D6C96 via app+0xB8C |
| helpers | FUN_8C0496E4 (window), FUN_8C04978C (recency), FUN_8C049834 (voice recency) | FUN_8C0498B0 |
| app helpers | FUN_080E2B04 (knob count), FUN_080D7490 (step counter), FUN_080DBDD6 (step period), FUN_080D634E (level glide), FUN_080D6308 (timed onset) | the step code |
| generators | FUN_080C06D0 (envelope), FUN_080C0632 (start), FUN_080C0428 (idle), FUN_080C0F58 (LFO), FUN_080C0C68 (float detector) | FUN_080D6C96 |
| Hold setter | FUN_080BB59A(engine, on) → FUN_080B8358 per voice | FUN_080D7BE0 (from FUN_080DCE78) |

## 2. The preset change

**FUN_080DF6FC(idx)** (skipped entirely while byte app+0x320 or app+0xB9 is set: not modelled).
`idx >= 0x80` (MIDI): `idx -= 0x80`, **reload** app+0x334 = 1. `idx < 24` with app+0xD0 set is
remapped through the table 0x8F0560D8 (the selector's list layout; 0 in the fixtures; not
modelled). `idx > 59 → 20`. If no change is pending (app+0x335 = 0): FUN_080D7058(app, idx).
Always: app+0x32C (`requested`) = idx. (LEDs: UI.)

**FUN_080D7058(app, idx)**: app+0x335 = 1 (`change_pending`), app+0x324 = idx (`pending`),
app+0x330 = app+0x1C (`request_time`, the clock at the last tick); gains: obj+0x180/+0x184 =
(0, 0x51EB85) (`Gains::engine_in`), obj+0x174/+0x178 = (0, 0x51EB85) (`engine_out`); engine:
`release_all(400.0)` (FUN_080BA5FC), `set_fade(1, *0x080040E0 = 0x51EB85)` (FUN_080B79B0).

**Pending check** (FUN_080DED5C, after the wrap handling): if `pending != 0x472` and
`app+0x1C - request_time > 12000` (unsigned): unless (`obj+0x170 != 0` or engine+0x120 `!= 0`)
and `elapsed(clock, request_time) < 0x17701` (signed), FUN_080DD626.

**FUN_080DD626**: FUN_080DCE78(app, app+0x32C); `pending = 0x472`; `change_pending = 0`; if Hold
(app+0x58) is off: `request_clear_onsets` (FUN_080B7B66); `set_fade(0, *0x080040E4 = 0x147AE1)`;
`engine_in = (0x7FFFFFFF, 0x28F5C3)`, `engine_out = (0x7FFFFFFF, 0x28F5C3)`.

**FUN_080DCE78(app, idx)**, the parts the port models (asm 0x080DCE78–0x080DD624). Nothing
happens unless `idx != app+0x240` or reload (app+0x334 == 1). Then, in order:
1. UI meters app+0x83C..+0x85C = 0, 0x08004234 = 12 (UI, not modelled);
2. FUN_080D54EE(app, 1.0): app+0x4B40 (`step_mult`) = 1.0;
3. FUN_11A05E44(engine delay 0x0800C2C8): delay+0xC0 (`delay.clear`) = 1;
4. 0x0800C964 (looper) = 0, app+0x85C = 0 (not modelled); app+0x334 = 0;
5. app+0x1F4 (`smoothing`) = 0.084 (0x3DAC0831);
6. envelopes app+0x3A8/+0x3F4/+0x440/+0x48C: mode 1 (FUN_080C0650), `keep` bytes
   (+0x48: app+0x3F0, +0x43C, +0x488, +0x4D4) = 0;
7. FUN_080C1560: resets 20 objects listed at 0x8C040AA4 (they are inside voices 0–6, at
   voice+0x288, +0x2C0, +0x2E4: FUN_080C14E8 writes their +0x04..+0x20). None of those bytes is
   a modelled voice field and nothing in MOSAIC reads them: **not modelled**;
8. LFO app+0x614: mode 2 (FUN_080C0EEE), depth 1.0 (FUN_080C0DEE), rate `1 / (1000 / 5.0)`
   (FUN_080C0E18);
9. detectors app+0x570, app+0x5A0 (other presets'; not modelled) and **app+0x2BC** (the onset
   detector): attack 100, release 100 (FUN_080C0BE8 / FUN_080C0C28);
10. knob objects' +0x11 bytes (UI pickup), app+0x7DC..+0x838 (24 words) = 0 (not modelled);
11. audio-object band filters obj+0x1700 / +0x173C: bypass and bandwidth 1.0 (Task 15);
12. transitions to/from a user preset (idx ≥ 44): not modelled (factory presets only);
13. app+0x240 = idx; factory: app+0x244/+0x248 = (idx / 4, idx % 4), app+0x23D = 0; UI; **if
    app+0xBB5 (`normal_mode_ready`, the normal-mode-initialised flag) == 1 and Hold is off: FUN_080D7BE0(app, 0)** → app+0x58 = 0 and the engine's Hold
    setter FUN_080BB59A(engine, 0) (§6); looper+700 = 0 (Plan 6); FUN_080E0640(P, effect,
    variant): if `idx < count - 1` (44): P+4 (`selected`, app+0x310) = idx, P+5 (`apply_pending`,
    app+0x311) = 1 — the step clock reads the new descriptor's step count from now on
    (`Clock::steps`);
14. tail: with app+0x6B8, app+0x234, looper+0x321 set and the internal clock, the tempo follows
    the looper (FUN_080D7734): not modelled (looper, Plan 6).

**FUN_080E0734(P)**, at the start of the next FUN_080D6C96 (if app+0x322, `enabled`, is set):
if `apply_pending`: the descriptor's +8 apply; `apply_pending = 0`. The apply registers the
per-tick callback with FUN_080D5660(app, app+0xB60, cb) (app+0xB8C = cb).

## 3. The per-tick callback FUN_080D6C96

Nothing while `change_pending`. Otherwise, in order:
1. the apply (§2);
2. `tick(clock)` of the envelopes app+0x3A8, +0x3F4, +0x440, +0x48C and the hold-off app+0x4D8
   (§4.1); `tick` of the LFOs app+0x614, +0x640 (§4.2);
3. level tracking, `x = fr32_to_f(*0x08004ED8)` (the onset level, `EnvelopeFollower::level`),
   `c = app+0x1F4`, `oc = 1 - c`, states `s1 = app+0x74`, `s2 = app+0x78`:
   ```
   app+0x7C = x
   a = x*c + (oc*s1 - c*s2);  w = s2*oc;  app+0x74 = a
   v = c*a + w;  if v < 1.63808e-7 (0x342FE333): v = 0
   app+0x78 = app+0x2AC = v;  if max (app+0xE0) < v: max = v
   if v < min (app+0xE4): min = v
   mid (app+0x1E8) = (avg - min) / 2.0 + min           avg = app+0xE8
   norm (app+0x2B4) = min(v / avg, 1)                   (if 1.0 < q: 1.0)
   app+0x2B8 = detector(app+0x2BC).step(norm)           §4.3
   if norm < threshold (app+0x1EC): rearmed (byte app+0x1F0) = 1
   onset (byte app+0xA5) = threshold < norm && hold-off idle && !rearmed
   trigger = trigger_level (app+0x1FC) < norm && hold-off idle && rearmed
             && app+0x336 == 0 && app+0x66C == 1 && engine.record_onset(clock)
   if trigger: n = f2u(app+0x200); app+0xA8 = app+0x78; hold-off.start(1, clock, n + 1);
               rearmed = 0; threshold = norm * app+0x1F8; app+0xA0 = clock
   ```
4. the registered callback (app+0xB8C), arguments `(trigger, app+0x2B8)`;
5. the level history: `h` = app+0xEC..+0x118 (12 floats), `sum = 0; for k in 0..11 { h[k] =
   h[k+1]; sum = sum + h[k] }; h[11] = max; avg = max = (sum + max) / 12.0 * 0.999 (0x3F7FBE77)`;
6. W[0x0800421A] = `f2u(4094 * app+0x2B8)` (a UI meter; not modelled).

## 4. Helpers

### 4.1 Envelope FUN_080C06D0(g, clock) (object 0x4C bytes)
Fields: +0x00 mode, byte +0x04 active, +0x08 start, +0x0C len, +0x10 elapsed, +0x14 frac (f),
+0x18..+0x24 segments (mode 12), +0x28 level (f), +0x40 value (f), +0x44 value in 1.31, byte
+0x48 keep (+0x2C..+0x38 and the id byte +0x49 are not read). Idle: `if !keep: value = 0`,
`elapsed = 0`. Running: `d = clock - start` (wrapping), `x = u2f(d)`, `elapsed = d`, `frac =
x / u2f(len)`; by mode (jump table 0x11B018B0, modes < 13): 0 → 1.0; 1 → `1 - frac`; 2 → `t =
frac*2`, `f_ge(frac, 0.5) ? (1 - t) + 1.0 : t`; 3 → `frac`; 10 → `f_ge(0.125, frac) ? frac*8 :
f_ge(frac, 0.875) ? 1 - (frac - 0.875)*8 : 1.0`; 12 → quarter-sine segments (`π/2` =
0x3FC90FDB, `sinf` 0x0401CFB8): `d < s0`: `sinf(x/u2f(s0)·π/2)`; `d < s0+s1`: `s = sinf((x -
u2f(s0))/u2f(s1)·π/2)`, `level*s + (1 - s)`; `d < s0+s1+s2`: `level`; `d < … + s3`: `s =
sinf((x - (u2f(s2) + (u2f(s1) + u2f(s0))))/u2f(s3)·π/2)`, `s*0.0 + (1 - s)*level`; else 0
(segment sums wrap, compares unsigned); 4–9, 11 and ≥ 13: unchanged. Then `if len - 1 <=
elapsed` (unsigned): `active = 0`. Always `value_fr = f_to_fr32(value)`. **FUN_080C0632(g, mode,
clock, ms)**: `len = ms*48, start = clock, mode, active = 1`. **FUN_080C0428**: `active == 0`.

### 4.2 LFO FUN_080C0F58(l) (0x2C bytes)
+0x00 mode, +0x08 rate, +0x0C phase, +0x10 value, +0x14 depth, +0x1C out (+0x04, +0x18,
+0x20..+0x28 not read). `phase = rate + phase`; by mode (jump table 0x11B01C1C, < 12): 0 → 1.0;
1 → `1 - phase`; 2 → triangle as the envelope's; 3 → `phase`; 4 → `sinf(phase·π)` (0x40490FDB);
11 → `if f_ge(rate, phase): target (0x119036CC, shared) = i2f(rand(0, 100)) / 100.0` (**one
draw** of the engine's generator), then `value` glides toward `target` (up `v*1.15 + 0.0001`,
down `0.85*v - 0.0001`, clamped); 5–10, ≥ 12 unchanged. `if f_ge(phase, 1.0): phase = 0`; `out
= value * depth`. In the fixtures the LFOs are in modes 2 and 4 (no draws).

### 4.3 Float detector FUN_080C0C68(d, x) (the detector type, 0x30 bytes)
`if 1.0 < x: x = 1`. Rising (`v < x`, v = +0x00): byte +0x14 = 0, `v = (v - x)*attack_gain(+4)
+ x`; else `v = v*release_gain(+8)`, `< 5e-7 (0x350637BD) → 0`. Byte +0x28 = rising; +0x2C = v;
returns v. The setters are the envelope stage's (`Detector::set_attack/set_release`).

### 4.4 FUN_080D7490(app, trigger, n, mult) — the step counter
State app+0x2A0 (`next`), app+0x2A4 (`last`), 0x080119B0 (`step`), 0x080119AC (`time`),
0x080119A8 (`cleared`). If (byte app+0x237 == 1 and looper byte +0x32D == 1) or the clock
source app+0x3A4 == 0 (external): `step = app+0x314` (the clock's), return it. Else `now =
clock`; if `now < next` (unsigned) and `!trigger`: return `step`. Else `time = now`, `next = now
+ f2u(scaled_period * mult)` (app+0x2F8), `r = step + 1`, `cleared = 0`, `step = n == 0 ? 0 : r
< 0 ? n + r : n <= r ? r - n : r`, `last = now`, return `step`. MOSAIC calls it with `(n, mult) =
(4, 1.0)`: **MOSAIC's step is its own counter, not the clock's step app+0x314** (the internal
clock is the plugin's only source).

### 4.5 Others
- **FUN_080E2B04(n, x)**: `min(f2i(i2f(n - 1) * x + 0.5), n - 1)` (signed).
- **FUN_080DBDD6(app)**: `f2u(app+0x4B40 < 0.5 ? scaled_period : u2f(period) * app+0x4B40)`.
- **FUN_080D6308(app)**: if app+0x336 == 0, app+0x66C == 1 and `record_onset(clock)`: app+0xA0
  = clock, return 1; else 0.
- **FUN_080D634E(app)**: target app+0x21C = 1.0, unless the looper plays a loop (not (app+0x67C
  == 2 and looper+0x32D), and (looper+0x320 and looper+0x32D, or looper+0x32F)): then by
  looper+0x110 (0x0800C590) and app+0x68C: (0, 0) 0.95, (0, ≠0) or (1, 0) 0.9, (1, ≠0) 0.6.
  app+0x218 glides toward it (up `1.096 v + 0.0001`, down `0.904 v - 0.0001`, clamped);
  returns it. (Its two leading calls are getters.)

## 5. MOSAIC apply

**A (0x8C048D94)**: `reset_defaults` (FUN_080BF916); max voice index 0x0800D450 (app+0x694) =
10; `set_tempo_free_all(1)`, `set_trigger_mode_all(1)`, `set_interval_mode_all(4)`,
`set_interval_all(0)`, `set_filter_on_all(1)`, `set_sync_division_all(6)`; every voice
`set_level(0.6)`; register 0x8C048D82; `set_pan_centred_all(0)`, `set_speed_mode_all(0)`
(FUN_080BB338), `set_frac_rate_all(0)` (FUN_080BBC96); `delay.on` (engine+0x5F94) = 1;
FUN_080E087C (`Clock::sync_engine`).

**B–D (0x8C049134, then register 0x8C048F2E / 0x8C048FD2 / 0x8C049076, then FUN_080E087C)**:
the same reset and setters up to the sync division; `set_pan_centred_all(0)`; `delay.on = 1`;
every voice `set_level(0.9)`; `site_time[0]` (0x8C04AA60) = `base + 2 f2u(sp)`, `site_time[1]`
(0x8C04AA64) = `base + 4 f2u(sp)`, `base` = `hold_clock` (0x8C0001D4) with Hold off, else
`clock`; `sp` = app+0x2F8 (scaled period).

## 6. Hold setter FUN_080BB59A(engine, on) (R5 addition)

`hold` (+0x1D8) = on; on: `hold_time` (+0x1E4) = clock; `hold_settle_until` (+0x1E8) =
`wrap(clock + 12000)`; `hold_until` (+0x1DC) = `wrap(clock + 0x60000)`; `record_level` (+0x1E0) =
on ? 0x7FFFFFFF : 0; every voice's `hold_req` (+0x1DD) = on (FUN_080B8358). `wrap` adds or
subtracts 86 400 000 once (signed). The preset load calls it with 0 (§2 step 13); the Hold
footswitch (Plan 4) with 1.

## 7. MOSAIC per-tick callback FUN_8C0498B0(variant v, trigger)

From the instructions (Ghidra's C mislabels i2f/u2f and loses several register arguments).
`e` = engine, `st` = MosaicState (§8), `sp` = scaled period (app+0x2F8), `ms` = app+0x2FC,
`act` / `rep` = Activity / Repeats knob values (*(0x080040FC)+8, *(0x08004104)+8), `mix` =
obj+0x10 (the Mix law input), `space` = obj+0x118C, `hold` = app+0x58.
```
st.sites = knob_count(4, act)
if 0.1 < mix:   a = 250.0     elif mix < 0.1: a = 5.0     else: none
  if a and detector.attack (bits) != a: st.attack = a; detector.set_attack(a); set_release(25000)
st.repeats_n = knob_count(2, rep) + 1
st.step = next_step(trigger, 4, 1.0)                                    §4.4
forced = 0; if trigger: e.hold_clock = clock; forced = 1
if st.step != st.step_applied:
    st.step_applied = st.step
    for i in 0..12: e.set_speed_mode(i, SPEED_SET[v][i])                 table 0x8C04AB00
    if onset (app+0xA5) and app+0x4B3C == 0 and !trigger:
        if step_period() < elapsed(clock, e.hold_clock): timed_onset()  §4.5 (unsigned compare)
        if f2u(0.5 * st.window) <= elapsed(clock, e.hold_clock) and !hold: e.hold_clock = clock
        (UI FUN_080C65D6)
e.set_interval_mode_all(4)
if hold and e.active_voices (+0x5FD4) == 0: forced = 1
st.repeats_n = 0
len = 0.5 < rep ? sp * 4.0 : sp * 2.0
st.free = max((e.voice_budget - 1) - e.count_active(), 0)
r = launch(launcher 0 (+0x5C40), mult 1.0)
t = 0; launched = 0; if r: st.free -= 1; t = after(2); launched = 1
st.site_time[0] = t
if st.sites >= 2 and t < clock and (!r or hold) and st.free > 0: r = launch(launcher 1 (+0x5CB0), mult 0.5)
t = 0; if r: launched += 1; st.free -= 1; t = after(4)       (r may still be the first launch's)
st.site_time[1] = t
if st.sites >= 3 and t < clock and (!r or hold) and st.free > 0: r = launch(launcher 1 (+0x5CB0), mult 1.5)
st.delay_ticks += 1; if r: launched += 1                       (again possibly an earlier r)
if st.delay_ticks == 100: e.delay.set_times(2.0 * ms, ms * 2.0 + 14.0); st.delay_ticks = 0
e.set_delay_level(act < 0.4 ? 0 : (act - 0.4) * 0.7 / 0.6)
e.set_delay_feedback(rep < 0.4 ? 0 : rep < 0.7 ? (1 - space) * ((rep - 0.4) * 0.45 / 0.29999998)
                                 : (1 - min(space * 2.0, 1)) * 0.45)
st.window_ms = rep < 0.5 ? 4450 * rep / 0.5 + 550 : (rep - 0.5) * 20000 / 0.5 + 5000
st.window = st.window_ms * 48.0
st.recency = max0(recency(e.hold_clock))         negative → 0
e.set_onset_window(f2u(st.window)); e.set_direction_all(app+0x47D0 == 1)
for i in 0..12: st.gain[i] glides toward st.gain_target[i] (up 1.00192 v + 0.0001, down 0.99808 v - 0.0001)
st.target_ticks += 1; if == 5: target pass (below)
st.meter = launched > 0 ? 1.0 : (negative m: 1.005 m + 0.0001, positive → 0 | positive m: 0.995 m - 0.0001, negative → 0 | else m)
(UI: ring buffer *(0x08004120) ← 0.4 m / 1.0 · recency, LEDs FUN_080C626C, app+0x83C..+0x844: not modelled)
```
`after(n)` = Hold off: `e.hold_clock + n f2u(sp)`; Hold on: `clock + 2 f2u(sp)` (both sites).
`recency(t)` = `1 - (clock < t + f2u(window) (unsigned, wrapping) ? i2f(elapsed(clock, t)) / window
: 1.0)` (FUN_8C04978C, FUN_8C049834).

**Launch sites** (FUN_080BE45E, 19 arguments; the brief's question): sites 1, 2, 3 pass the
launcher states **engine+0x5C40, engine+0x5CB0 and engine+0x5CB0** (the third reuses the
second's: `[FP-0x10]` is set to +0x5CB0 at 0x8C049BE2 and not changed before 0x8C049D36).
Arguments (`LaunchArgs`): `interval_scale = sp`, `len_alt = u2f(period)` (app+0x2F0), 4th (not
read) `i2f(repeats_n) * len` (×2 at site 3), `window = shape` (app+0x60), first/end voice 0 /
10, `len`, `onset = 1`, `interval_mult` 1.0 / 0.5 / 1.5, `gain = 1.2`, launcher, 13th 0,
`follow_onsets = 1`, 15th 0, `lag = 2 repeats_n` (= 0), `random_len = 0.0`, `copy_speed = mix`,
`forced`.

**Target pass** (every 5 ticks), for each voice i (`t0` = voice+0x27C `trigger_time`, `s` =
`speed_mode(i)`, `hc` = `e.hold_clock`):
```
g = recency(t0); if !hold: (s == 1: g *= 0.75; s == 2: g *= 0.65)
if 0.2 < onset_closeness(i): g = onset_closeness(i) / 0.75 * g
if 1.0 < g: g = 1.0;  st.gain_target[i] = g
if t0 <= hc + 500 and hc <= t0 (unsigned, wrapping add):  cut = s in {1, 2} ? 0.8 (and 0x119006F4 += 1) : 0.97
else: target = s in {1, 2} ? g * 0.100000024 / 1.0 + 0.7 : 0.27000004 * g / 1.0 + 0.7
      cut = glide(st.cutoff[i], target, up 1.1 v + 0.0001, down 0.9 v - 0.0001)
st.cutoff[i] = cut;  e.set_voice_gain(i, st.gain[i]);  e.set_voice_cutoff(i, cut)
```
then `x = min(1.0 - i2f(min(count_active, 6)) * 0.0625, …)` (`1 < x → 1`), `level = x < g ? x :
g` with `g = level_glide()` (§4.5), `×0.9` for B and D, `st.level = level`; if `st.level_applied
!= level` (f_eq 0x04021788) or `st.step == 0`: every voice `set_level(level)`,
`st.level_applied = level`; `st.target_ticks = 0`.

**Speed sets** (0x8C04AB00, 12 words per variant; speed modes 0 normal, 1 double, 2 quad, 3
half; manual p.7): A `1,0,1,0,1,0,1,0,1,0,0,0`; B `3,0,3,0,3,0,3,0,3,0,0,0`; C all 1; D
`1,3,1,2,1,3,1,2,1,0,0,0`. Re-expressed as patterns (`SPEED_SETS`); the test pins them to the
table.

## 8. State

**MosaicState** (shared by A–D; zero in the image):

| Port | Firmware | T |
|---|---|---|
| sites, repeats_n | 0x8C04AA3C, +0x40 | i32 |
| recency, window_ms, window | 0x8C04AA48, +0x4C, +0x50 | f32 |
| site_time[0..2] | 0x8C04AA60, +0x64 | u32 |
| free | 0x8C04AA6C | i32 |
| level, level_applied, attack | 0x11801C4C, +0x50, +0x54 | f32 |
| step, step_applied | 0x11801C58, +0x5C | i32 |
| delay_ticks, target_ticks | 0x11801C64, +0x68 | i32 |
| meter | 0x11801C6C | f32 |
| cutoff[12], gain_target[12], gain[12] | 0x8C00022C, 0x8C0002EC, 0x8C00031C | f32 |
| near_count | 0x119006F4 | u32 |

`Mosaic::variant` is the variant of the registered callback.

**PresetControl** (app+…): level +0x7C, smooth +0x74/+0x78, smoothing +0x1F4, level_out
+0x2AC, level_max/min/avg +0xE0/+0xE4/+0xE8, history +0xEC..+0x118, level_mid +0x1E8,
level_norm +0x2B4, detector +0x2BC (0x30 bytes), detector_out +0x2B8, threshold +0x1EC,
rearmed b+0x1F0, threshold_factor +0x1F8, trigger_level +0x1FC, holdoff_ms +0x200, onset
b+0xA5, trigger_value +0xA8, trigger_time +0xA0, onsets_blocked b+0x336, onsets_enabled
b+0x66C, holdoff +0x4D8, envelopes +0x3A8 + 0x4C k, lfos +0x614 / +0x640, lfo_target
0x119036CC, step_counter (§4.4), looper_sync b+0x237, internal_clock (+0x3A4 == 1), step_mult
+0x4B40, level_glide/target +0x218/+0x21C, looper_level (looper+0x320, 0x0800C590, app+0x68C),
reverse b+0x47D0, menu_flag +0x4B3C.

**ProgramLayer**: loaded +0x240, selected b+0x310, apply_pending b+0x311, callback (+0xB8C:
0x8C048D82 … 0x8C049076 → presets 20–23), change_pending b+0x335, pending +0x324, requested
+0x32C, request_time +0x330, reload b+0x334, enabled b+0x322, normal_mode_ready b+0xBB5,
onset_level (input: 0x08004ED8).

**Power-on** (the application constructor FUN_080DB666 and FUN_080C065E / FUN_080C0EFC):
`PresetControl::new()` — max 7.67e-5 (0x38A0E64B), threshold 1.0, rearmed, factor 0.66, trigger
level 0.3, hold-off 150 ms, smoothing 0.084, detector 100 / 100, envelopes mode 1 (segments 100),
LFOs mode 4 depth 1, internal clock, step multiplier 1. `ProgramLayer::new()` — nothing loaded
(app+0x240 = 0, P zeroed, no callback), `enabled`, `normal_mode_ready` (app+0xBB5, the
normal-mode-initialised flag, not a saved setting: 0 in the constructor at 0x080DBCF4, 1 from
the end of the first normal-mode entry FUN_080DE74E at 0x080DEA50, so 1 for the rest of the run;
the port starts it at 1; re/findings/hold-reverse-survey.md §0). The firmware's start-up mode tick then calls MOSAIC A's apply directly (not
modelled; Task 15 loads preset 20 through `request`).

## 9. The program layer's interface (final; R17, R19)

```rust
pub trait PresetProgram: Send {
    fn steps(&self) -> u32;
    fn apply(&mut self, preset: PresetId, ctx: &mut ProgramCtx<'_>);
    fn control_tick(&mut self, trigger: bool, ctx: &mut ProgramCtx<'_>);
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
pub struct ProgramCtx<'a> { engine, clock: &Clock, governor: &mut Governor, hold, looper,
                            knobs: &KnobTargets, gains: &Gains, control: &mut PresetControl }
pub fn program_for(preset: PresetId) -> Option<Box<dyn PresetProgram>>   // Some for 20–23
```
Differences from the brief: the per-step `step(step, …, rng)` is replaced by the per-tick
`control_tick(trigger, …)`, because the firmware has no per-step call — the registered callback
runs every 1 ms tick with FUN_080D6C96's onset trigger and derives its step itself (§4.4); the
generator is `ctx.engine.rng` (R17); `apply` takes the preset (one program serves an effect's
four variants, which share the firmware's state, so the layer keeps one program per effect);
`apply` and `control_tick` get the clock, the governor, Hold, the looper flags, the gains and
the control state through `ProgramCtx` (the step code reads all of them). `ProgramLayer::new()`
allocates every program (`program_for` per effect); nothing allocates in the tick.

`ProgramLayer` implements Task 13's `PresetLayer` (whose methods now take a `LayerClock`:
clock, governor, Hold, looper flags): `pending_load` = §2's check and load, `control_tick` =
§3 (`apply_pending_preset`, `run_callback`, `finish_tick`, public so a test can stop between
them). **Hand-off to Task 15**:
- a Program Change or selector move calls `ProgramLayer::request(preset, from_midi, &clock,
  engine, gains)`;
- each block sets `layer.onset_level` to the envelope follower's level before
  `ControlClock::block`, and passes the layer to `begin_block` and `block`;
- `TickModules::knobs` must carry Activity, Repeats and Shape;
- the main process's in-place use of the engine output (engine+0x80/+0xC0 scaled by obj+0x170,
  then overwritten by the global pitch modulation's output) is the chain's;
- FUN_080E087C's two enable requests, the band filters of §2 step 11, and loading MOSAIC A at
  power-on.

## 10. Not modelled

UI (meters, LEDs, ring buffer 0x08004120, W[0x0800421A], app+0x83C..+0x85C, FUN_080C65D6,
FUN_080C626C, FUN_080C70EA, FUN_080C66D0); FUN_080DF6FC's lock flags and list remap; user
presets and the user-preset transitions in FUN_080DCE78; FUN_080C1560's voice-internal objects;
the detectors app+0x570 / +0x5A0; app+0x7DC..+0x838; the looper writes and the looper-tempo tail;
FUN_080D9BDE (0x11900F95); FUN_080D7BE0's UI. Programs of the other 40 presets: `program_for`
returns `None`, the layer then registers no callback.

## 11. Proof (`cargo test -p mc-diff --release --test mosaic`, 12 tests)

- `mosaic_{a,b,c,d}_matches_firmware`: per program, three runs from the `mosaic-a` fixture with
  Activity, Repeats and Mix at CC 0 / 64 / 127 (and Time at 1/4 / TAP / 8X, noise in bursts of
  50 / 300 blocks / a long burst after a gap). The firmware state is decoded once (engine with
  its record buffer and delay lines, control clock, program layer) and then carried in Rust
  block by block: `ControlClock::begin_block` → `GrainEngine::process` on the firmware's engine
  input → `ControlClock::block` with the `ProgramLayer`. A Program Change goes to both sides
  (MOSAIC A through D, since A is loaded). Compared: after the request (gains, engine, layer); at
  the apply's return (0x080E0790: the state after the preset load — engine, control state, MOSAIC
  state, max voice index); at the callback's return (0x080D6EF4) every tick; the engine output at
  the engine call's return every block; after every block (engine, control clock, layer, gains,
  reverb, pitch modulations, filter). 3000 blocks after the load (≥ 1000 callbacks per run),
  Hold (app+0x58) on for 1000 blocks of the CC 127 run. Coverage asserted per program: both
  launchers, triggers, timed onsets (FUN_080D6308), step changes, Hold, "near" cutoffs, both
  detector attacks.
- `speed_sets_and_steps_match_firmware`: the speed sets against 0x8C04AB00; all 44 descriptor
  step counts.
- `envelope_matches_firmware` (1400 direct calls, every mode, ≥ 64 running per mode, breakpoints),
  `lfo_matches_firmware` (2600 calls, every mode, ≥ 64 random-target draws with the generator
  compared), `float_detector_matches_firmware` (351 calls), `step_counter_matches_firmware` (400
  calls of FUN_080D7490 and FUN_080DBDD6), `level_glide_matches_firmware` (400),
  `knob_count_matches_firmware` (4 × 134), `hold_setter_matches_firmware` (200, near the wrap).

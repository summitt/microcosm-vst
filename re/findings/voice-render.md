# Grain voice render (Plan 3 Task 11)

Clean-room spec for `Voice::render`, `RecordBuffer`, `EdgeFades` and `RenderCtx` in
`crates/mc-dsp/src/voice/voice.rs` and `ResonantFilter::process_voice` in
`crates/mc-dsp/src/chain/lowpass.rs`. Proven bit-exact against the emulator by
`crates/mc-diff/tests/voice_render.rs` (§9). The trigger, the generator, the window shapes and
the trigger's field map are in `voice-trigger.md` (Task 10); this note adds the render's.

Sources: `re/tools/fn.sh 080b93dc` and the instruction listing of FUN_080B93DC
(0x080B93DC-0x080BA2C8, from `re/ghidra_export/asm.tsv`). Ghidra's C drops several blocks
("unreachable") and loses arguments of the vector calls; **the instructions are the reference
here**. `*` is the 32-bit fractional multiply `(T)` (`mul_fr_t`), `+`/`-` saturate unless marked
"wrapping", `wrap(x)` adds or subtracts 0x180000 once.

## 1. Call and signature

`FUN_080B93DC(voice, write_pos)`. Called by the engine process FUN_080BA72C for each of its
`engine+0x18C` voices whose state (+0x274) is not 4 or whose `no_window` byte (+0x278) is 1, with
`write_pos` = engine+0x12C (the record write position after this block's 16 writes). The engine
also passes R2 = 0 and a fourth argument (engine+0x148); the render never reads either (it
writes the fourth argument's stack slot, `[FP+0x14]`, before any read).

The render keeps its output in the voice (+0x3A0 left, +0x3E0 right, 16 words each); the engine
reads it from there, ramps a per-voice gain and sums the voices (Task 12). The port returns the
block in `out_l`/`out_r` too.

It triggers (FUN_080B8C68) at two sites, both with **restart = 1**:
- 0x080B9FCC, at entry when the state is 0 (`R2 = 1` at 0x080B9FCA);
- 0x080BA278, at a grain's end in trigger mode 0: the jump through table 0x11B00DB8 is taken with
  `R2 = 1` (0x080B9DD8) and nothing between it and the call writes R2. R0 = the voice
  (`[SP+0x30]`), R1 = `write_pos` (`[SP+0x3C]`, still the argument on the grain path).

So the port's signature is `render(&mut self, ctx: &RenderCtx, rng: &mut Rng, record:
&RecordBuffer, out_l, out_r)`: `RenderCtx` holds the trigger's `TriggerCtx` (its `restart` is
ignored, always true), the release step (§4) and the edge-fade tables (§5).

## 2. Algorithm

### 2.1 Entry (0x080B93DC-0x080B94E6)

1. +0xF0 = 0.
2. Bit-crush period latch: if +0x174 != +0x170, +0x170 = +0x174.
3. Hold latch: if `hold_req` (+0x1DD) != `hold` (+0x1DC), or `hold_req == 1` and clock
   (0x11B00968) < engine+0x1E8 (unsigned): `hold = hold_req`, `hold_len` (+0x24) = `len`
   (+0x138), `hold_pos` (+0x1E0) = `write_pos`, `hold_count` (+0x1E4) = 0, `hold_start` (+0x1E8)
   = `start` (+0x1A4). (The trigger's own latch differs: it latches whenever clock < deadline.)
4. State 0: trigger(voice, write_pos, 1). Otherwise, if `len_req` (+0x184) != `len`:
   - if either is > 0x180000 (unsigned): both = 12000;
   - if `len < len_req` (unsigned; the grain grows): `repeat_count` (+0x1F0) +=
     `u_mod(step_index, len)` (ROM 0x0402287C, unsigned remainder; `% 0` gives the dividend);
   - `half_len = len_req >> 1`, `fade_long` = 400, `fade_short` = 200, `fade_long_end` =
     `len_req - 400`, `fade_short_end` = `len_req - 200` (wrapping), `len = len_req`.
5. `lag` (+0x1ED) = `lag_req` (+0x1EE).
6. `start_offset` (+0x8) and `interval` (+0x1C8) are read **once** here (into `[FP-4]`,
   `[FP+0x14]`): the grain loop uses these values even after a re-trigger in the same block.

### 2.2 Rate block (0x080B94D6-0x080B9532, 0x080B9F1C-0x080B9FC8)

`rate` (+0x450, 9.31: word + sign-extended byte +0x454) is the target, `rate_now` (+0x448/+0x44C)
the rate in use, `rate_block` (+0x458 + 8i word, +0x45C + 8i byte, i < 16) the per-sample rates.

- Speed (+0x380) != 4 or `rate_now == rate`: every `rate_block[i] = rate`, `rate_now = rate`.
- Otherwise a glide: `d = rate - rate_now` (40-bit saturating), `step = accum_div(|d|, 15.0)`
  (ROM 0x04020E98; 15.0 is the 9.31 constant at 0x11B00CD0 = {0x80000000, 7}). Per sample: if
  `now != target`: if `now < target`, `now += step`; then if `now > target`, `now -= step`
  (40-bit saturating adds, signed 40-bit compares). `rate_block[i] = now`; at the end
  `rate_now = now`. A step that overshoots is taken back, so the glide can stop one step short
  of the target and stay there (a firmware quirk, reproduced).

### 2.3 Grain path (`no_window` == 0; 0x080B9A2C-0x080B9F0A), per sample i

`read_offset_now` (+0x264) = `read_offset` (+0x268). Then by `active` (+0x34D):

- **0:** `sample_l/r` (+0x4C/+0x50) = 0, `step_index` (+0x1B0) = 0, `repeat_count` = 0,
  `grain_samples` (+0x39C) = 0, `phase_f` (+0x390) = 0, `phase` (+0x100) = 0,
  `phase_block[i]` = 0, `out_l[i]` = `out_r[i]` = 0, `env_stage` (+0xA0) = 3. Next sample.
- **not 0 or 1:** nothing (the output words keep their old values). Next sample.
- **1:**
  1. `base = start - read_offset_now - start_offset - interval` (wrapping);
     `next = step_index + 1` wrapped once into `0..len` (0 if `len` = 0; signed compares);
     `read_next` (+0x254) = `wrap(base + next * dir_step)`, `read_pos` (+0x258) =
     `wrap(base + dir_step * step_index)` (32-bit wrapping multiplies).
  2. `phase_block[i]` (+0xB0) = `phase`.
  3. `f` = `frac_pos_copy` (+0x13C), `g = sat(-f + 0x7FFFFFFF)` (the negate wraps). If `f == 0`:
     `sample = rec[read_pos]`; else `sample = rec[read_next] * f + rec[read_pos] * g`
     (each channel; products truncate, the sum saturates).
  4. **Loop cross-fade**, if `fade_long_end <= step_index` (unsigned): `j = step_index -
     fade_long_end` (signed; 0 if negative, at most 399) → `xfade_index` (+0x30C);
     `m = step_index - len`; `loop_next` (+0x25C) = `wrap(base + (m + 1) * dir_step)`,
     `loop_pos` (+0x260) = `wrap(base + m * dir_step)`; `loop` (+0x54/+0x58) =
     `rec[loop_next] * f + rec[loop_pos] * g`; `sample = sample * loop_out[j] + loop *
     loop_in[j]` (§5). The grain's last 400 samples fade into the samples just after its
     start, so the loop point is seamless.
  5. `out_l[i]`/`out_r[i]` (+0x3A0/+0x3E0) = `sample`.
  6. **Advance.** If `rate_now == 1.0` (0x11B00CF0): `step_index += 1` and `frac_pos_copy` =
     low word of `frac_pos` (+0x154/+0x158, unchanged). Else `a = frac_pos + rate_block[i]`
     (40-bit saturating); if `a >= 1.0` (0x11B00CE8): repeat { `a += -1.0` (0x11B00CD8),
     `step_index += 1` } until `a < 1.0` (0x11B00CE0); `frac_pos = a`, `frac_pos_copy` = its
     low word. So any rate other than exactly 1.0 (including 2.0 and 4.0) goes through the
     fractional path; `speed_step` (+0x4) is not read. Then `step_index` is wrapped once into
     `0..len` (as in 1).
  7. **Envelope** → `e`:
     - `releasing` (+0x434) != 0: `env` (+0x5C) = `sat(env - release_step)` (the negate of
       `release_step` wraps); if `env <= 0`: `env` = 0, `active` = 0, `releasing` = 0, `state`
       = 4. `e = env`. (`env_stage` unchanged.)
     - else if `repeat_count == 0` and `grain_samples < 200` (unsigned): `e = fade_in
       [grain_samples]`, stage 0;
     - else if `repeat_count == lag` and `fade_short_end <= grain_samples` (unsigned):
       `e = fade_out[min(grain_samples - fade_short_end, 200)]`, stage 2;
     - else `e = 0x7FFFFFFF`, stage 1. In these three cases `env = e`.
  8. `grain_samples += 1`; `env_block[i]` (+0x60) = `e`; `phase = sat(phase + phase_inc)`
     (+0xFC).
  9. **Grain end**, if `len <= grain_samples` (unsigned): +0x110 = 0, `grain_samples` = 0,
     `repeat_count += 1`, then by `trigger_mode` (+0x204, jump table 0x11B00DB8, modes >= 4
     nothing), with `last = lag < repeat_count` (signed):
     - 0: if `last`: `state` = 0, trigger(voice, write_pos, 1);
     - 1: if `last`: `repeat_count` = 0, `active` = 0, `state` = 4;
     - 2: `repeat_count` = 0, `state` = 4 (`active` unchanged);
     - 3: if `state == 3`: `state` = 2; then as mode 1.

### 2.4 Live path (`no_window` != 0; 0x080B955C-0x080B971A)

`window` (+0x424) = 0, `releasing` = 0, `state` = 1, `active` = 1. If `live_delay` (+0x14) !=
`interval_max` (+0x1CC) and `live_fade` (+0x1C) == 0x7FFFFFFF: `live_fade` = 0. Per sample i:
`hold_len` = `len`; if `live_fade < 0x7FFFFFFF`: `live_fade = sat(live_fade + 0xE56042)` and if
it reaches 0x7FFFFFFF, `live_delay = interval_max`; `env_block[i]` = 0x7FFFFFFF;
`live` (+0x2C/+0x30) = `rec[wrap(i + write_pos - live_delay - 16)]`; if `live_fade <
0x7FFFFFFF`: `live_new` (+0x34/+0x38) = `rec[wrap(i + write_pos - interval_max - 16)]`, `live =
live_new * fade + live * sat(-fade + 0x7FFFFFFF)`; `out[i] = live`. The voice plays its input
`live_delay` samples late, cross-fading to a new delay over about 143 samples. Phase, envelope
and position fields are not touched.

### 2.5 Bit-crusher (0x080B9726-0x080B97AE)

Present in the render: if `crush_on` (byte +0x3C) != 0, with `limit` (+0x168), `shift` (+0x16C),
`period` (+0x170), the hold counter `crush_count` (+0x178) and the held pair (+0x40/+0x44), per
sample: if `count == 0` the held pair = `out[i]`; `count += 1`; if `period <= count` (signed)
`count = 0`; `out[i]` = held; if `limit != 0` and `limit < ABS(held)` (ABS saturates):
`out[i] = (held < 0 ? -limit : limit) << shift` (logical shift; the emulator gives 0 for
`shift >= 32`). So: sample-rate reduction by holding every `period` samples, then hard
clipping at `limit` with a gain of `2^shift`. The trigger clears `crush_count`.

### 2.6 Filter (0x080B97B2-0x080B9A10)

`ResonantFilter` at voice+0x4EC (F; struct of Task 7, `chain-lowpass.md`), always run (the
`filter_on` byte +0x4DC is not read here). By `mode_flag` (byte F+0x54):
- not 0 or 1: nothing at all;
- else `step_now = step` (F+0x2C = F+0x28), and if `bypass` (F+0x9D) != 0 nothing more;
- **1, plain two-pole**, per sample, with the coefficient ramp below: `s0 += g * (x - s0)`,
  `s1 += g * (s0 - s1)` per channel, output `s1`; after the block `last_l/r` (F+0xA4/+0xA8) =
  `s1`;
- **0, resonant two-pole**: per channel `d = s0 - s1`, `f = fb_lo * d + fb_hi * d`,
  `s0 += g * (f + (x - s0))`, `s1 += g * (s0 - s1)` (the first two poles of the global
  filter's process); output by `mode` (F+0x50): 0 `s1`, 1 `x - s1`, 2 `s0 - s1`, other values
  leave the sample unchanged. After the block `feedback_l/r` (F+0x94/+0x98) = the last `f`.

Coefficient ramp, per sample before the poles: if `coef` (F+0xB4) != `coef_target` (F+0xBC):
up `min(target, coef + step_now)`, down `max(target, coef - step_now)`, and `coef_set` (F+0xB8)
= target. After the block `coef = coef_set = target`. Poles 2 and 3 are not used.

### 2.7 Window, envelope, pan (0x080B987E-0x080BA038)

1. Window: `window` (+0x424) < 11 dispatches through 0x11B00DC8 (`voice-trigger.md` §4): codes
   1-4 and 10 turn `phase_block` into the window **in place** and multiply both channels by it
   (`vecvmlt_fr32`, rounding); 0, 5-9 and >= 11 do nothing.
2. Both channels `*= env_block` (`vecvmlt_fr32`).
3. Left `*= gain_l` (+0x130), right `*= gain_r` (+0x134) (`vecsmlt_fr32`, ROM 0x0401EB70).
4. `phase_f` (+0x390) = `fr32_to_f(phase)`.

## 3. Field map (render)

Fields of `voice-trigger.md` §3 marked R are specified here; new ones (w word, b byte, a 9.31):

| Off | Port name | T | Meaning |
|---|---|---|---|
| +0x014 / +0x01C | live_delay / live_fade | w | live path delay and cross-fade (§2.4) |
| +0x02C..+0x038 | live_l, live_r, live_new_l, live_new_r | w | live samples |
| +0x03C | crush_on | b | bit-crusher on |
| +0x040 / +0x044 | crush_l / crush_r | w | held pair |
| +0x04C / +0x050 | sample_l / sample_r | w | current grain sample |
| +0x054 / +0x058 | loop_l / loop_r | w | loop-start sample (cross-fade) |
| +0x05C | env | w | envelope value |
| +0x060 | env_block | w×16 | per-sample envelope, multiplied into the output |
| +0x0A0 | env_stage | w | 0 fade-in, 1 sustain, 2 fade-out, 3 idle |
| +0x0B0 | phase_block | w×16 | per-sample phase, then the window |
| +0x0F0 | unk_0f0 | w | cleared at entry |
| +0x110 | unk_110 | w | cleared at a grain end |
| +0x13C | frac_pos_copy | w | low word of `frac_pos`: the interpolation fraction |
| +0x154 | frac_pos | a | fractional read position |
| +0x168 / +0x16C | crush_limit / crush_shift | w | clip level, shift |
| +0x170 / +0x174 / +0x178 | crush_period / _req / crush_count | w | hold period, request, counter |
| +0x1B0 | step_index | w | sample index in the grain |
| +0x254 / +0x258 | read_next / read_pos | w | record positions read |
| +0x25C / +0x260 | loop_next / loop_pos | w | loop-start positions |
| +0x264 / +0x268 | read_offset_now / read_offset | w | extra offset back from `start` |
| +0x30C | xfade_index | w | loop cross-fade index 0..399 |
| +0x36C | (record pointer) | w | engine+0x78; the port passes `&RecordBuffer` |
| +0x390 | phase_f | f | `fr32_to_f(phase)` |
| +0x3A0 / +0x3E0 | out_l / out_r | w×16 | the voice's output block |
| +0x448 | rate_now | a | rate in use (glide) |
| +0x458 | rate_block | a×16, stride 8 | per-sample rates (bytes +5..+7 unused) |
| +0x4EC | filter | 0xEC | `ResonantFilter`; new fields F+0x94/+0x98 `feedback_l/r`, F+0xA4/+0xA8 `last_l/r` |

The render writes no engine memory and does not write the record buffer (checked on every call).

## 4. Globals and constants

| Value | Address | Use |
|---|---|---|
| release step | 0x11903344 (runtime; 0x51EB85 from FUN_080BFE14; FUN_080BA556/5D2 write 0, FUN_080BA582/5FC `f_to_fr32(0.020833334 / t)` and set `releasing` via FUN_080B81B0) | `RenderCtx::release_step` |
| 15.0 (9.31) | 0x11B00CD0 | rate glide divisor (`RATE_GLIDE_STEPS`) |
| -1.0, 1.0, 1.0, 1.0 (9.31) | 0x11B00CD8 / CE0 / CE8 / CF0 | fractional advance, rate-1.0 test |
| 0x10000000 / 0x70000000 | 0x11903350 / 0x11903354 | trapezoid window (Task 10) |
| 15.0 (binary64) | 0x11B00CF8, 0x11B00D00 | Kaiser beta of the fade windows (§5) |
| 0x346DC | 0x080040D4 (static, FUN_080DDC5C) | read as `fade_out[200]` |
| 0xE56042, 400, 399, 200, 12000, 0x180000, 16 | immediates in FUN_080B93DC | §2 |

## 5. Edge-fade tables (Kaiser: low confidence)

The engine constructor FUN_080BFB52 calls the ROM window generator 0x04018634 (`gen_window`,
HLE'd as libdsp `gen_kaiser_fr32`, **CONFIDENCE low**, `rom-routines.md` §2a) twice, beta 15:
800 points at 0x08002E14 split into `loop_in` = w[0..400] at 0x08002194 and `loop_out` =
w[400..800] at 0x080027D4; 400 points at 0x8C00034C split into `fade_in` = w[0..200] at
0x08003A94 and `fade_out` = w[200..400] at 0x08003DB4. `EdgeFades::new()` builds the same with
`rom::gen_window`. `fade_out` can be read at index 200 (§2.3 step 7: when the length shrinks
below `grain_samples` in the last repeat), which reads the word after the table, 0x080040D4 =
0x346DC; the port appends it as entry 200.

**These tables match our HLE's Kaiser assumption only.** The test pins them to the emulator's
memory after boot, which the emulator built with the same `gen_window` HLE: matching the
emulator cannot confirm the hardware's window family, beta convention or rounding. All four
fades (grain fade-in/out, loop cross-fade) depend on it.

FUN_080BA67C rebuilds the 400-point pair with a run-time beta (`f_to_f64` of its argument); it
has no static caller (none found in xrefs; possibly reached through a pointer). Not ported;
none of the MOSAIC callbacks reaches it (`grain-engine.md` §6.1).

## 6. Bit-crusher

Found in the render (§2.5). Fields +0x3C/+0x168/+0x16C/+0x174 are set by preset code outside
the render (not traced here); in MOSAIC A the crusher is off.

## 7. Power-on state and limits

Voices are BSS, then FUN_080B88D6 (`voice-trigger.md` §5): every render field above is 0 there,
the filter is FUN_11A07A40's (`ResonantFilter::new`) with mode 0 (the second filter at +0x5DC
is not used by the render). In MOSAIC A every voice's filter has `mode_flag` 1 (set by preset
code).

Not modelled:
- record positions still outside `0..0x180000` after the firmware's single wrap (possible with
  `start - offset - interval < -0x180000` or a huge `step_index`): the firmware reads memory
  beside the buffer; the port wraps again (`rem_euclid`). Captures and scenarios stay in range.
- `RecordBuffer`'s left channel is the engine's input words 0..15 and feeds `out_l`: the
  second codec word's channel (mc-dsp `l`, `grain-engine.md` §1).

## 8. Risks

- Kaiser edge fades: §5.
- `vecvmlt_fr32`/`vecsmlt_fr32` rounding (`rom-routines.md`: medium, rounding low) shape every
  output sample; `sin_fr32` (medium) the sine window and `gain_l`, `cos_fr32` (low) `gain_r`;
  `accum_div` (medium) the rate glide; `u_mod` (medium) the length change.
- The emulator's `Dreg <<= Dreg` gives 0 for shifts >= 32 (SLEIGH `INT_LEFT`); the hardware's
  behaviour for those shifts is not confirmed (crusher only).

## 9. Verification (`crates/mc-diff/tests/voice_render.rs`)

- `render_matches_firmware_over_mosaic_a`: every render call in 8 000 blocks of MOSAIC A
  (`mosaic_a()`, CC 6 Activity = 127, CC 10 Time = 127, input 50 noise / 50 silent blocks):
  33 500 calls on voices 0-6 (MOSAIC A never starts voices 7-11; MOSAIC B-D reach at most voice
  8 in 6 000 blocks), with real triggers at entry, grain ends, fade-ins and fade-outs, loop
  cross-fades, rates 1.0 and 2.0 and releases. Each call: every modelled voice field (including
  the output block and the filter), the generator, the unmodelled voice bytes, the engine
  outside the voices and the record windows unchanged. The record-buffer windows each call reads
  are captured (±160 samples around the grain position and its loop start, found from the
  voice state after the hold latch and the pending trigger, predicted with the Task 10 port;
  for the live path, around both delays) and decoded into a test `RecordBuffer`; the port runs
  twice, with two different values everywhere else, and must give the same result (it read
  nothing outside the windows).
- `render_matches_firmware_over_modes`: 4 000 direct calls, rotating over all 12 voice slots,
  on a playing voice's state with the record buffer filled with a known pattern and the fields
  set to reach every path (each feature at least 20 times): trigger at entry, live path,
  inactive voices, forward and reverse, rates 1, 2, 4 and 0.5, fractional rates and the glide,
  interpolation, the loop cross-fade, fade-in, fade-out (with entry 200), release, grain ends in
  trigger modes 0-4 (mode 0 re-triggers), grains done, length changes (and the 12 000 clamp),
  the bit-crusher (shifts 0, 1, 3, 33, 40), both filter variants with modes 0-3, bypass and
  ramps, every window code 0-12, the hold latch.
- `edge_fades_match_firmware`: `EdgeFades::new()` against 0x08002194, 0x080027D4, 0x08003A94 and
  0x08003DB4 (+ 0x080040D4).
- `constants_match_firmware`: §4's rate constants and the Kaiser betas.
- `new_matches_constructor` (in `voice_trigger.rs`) now also covers the render fields and the
  filter.

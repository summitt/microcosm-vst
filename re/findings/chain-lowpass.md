# Resonant low-pass filter: Filter and Resonance (Plan 3 Task 7)

Port: `crates/mc-dsp/src/chain/lowpass.rs` (`ResonantFilter`, `CutoffGlide`). Proof:
`crates/mc-diff/tests/lowpass.rs`. Decoder: `decode_resonant_filter` in
`crates/mc-diff/src/decode.rs`. Background: `chain-gains.md` §7 (the knob curves, Task 6),
`chain-filters.md` §4 (`powf`), `rom-routines.md` (`accum_div`, soft float), `midi-input.md` §3
(the control tick).

obj = the audio object 0x08004780; app = the application object 0x0800CDBC; F = a filter
object. The global filter is **F = obj+0x1190 = 0x08005910**. The audio object's constructor
FUN_11A03D6A builds four objects of this type, at obj+0x1190, +0x127C, +0x1368 and +0x1454
(0x11A03E6E-0x11A03E8E), so the struct is **0xEC bytes**. Each voice has one more at
voice+0x4EC (`voice_engine.md`; Task 11).

## 1. Where it is

| What | Code | Called from |
|---|---|---|
| block process (global filter) | **inline** in the main process FUN_11A02F48, 0x11A0366E-0x11A037DE | every block |
| cutoff setter | FUN_11A078A8(F, c) | the cutoff glide FUN_080DB28E (global); voice code |
| resonance setter | FUN_11A077FE(F, r) | Shift+Filter / CC 15: FUN_080DB4D0 → F = 0x08005910 directly; voice code |
| mode setter | FUN_11A06B9C(F, mode) | constructor (mode 0); voice code |
| coefficient setter | FUN_11A079A8(F, k) | filter constructor (k = 1.0); audio constructor (0x11A04292, k = 1.0, global filter) |
| filter constructor | FUN_11A07A40(F) | audio constructor (four objects); FUN_11A07AE4; voice constructor FUN_080B88D6 |
| cutoff glide | FUN_080DB28E(app) | control tick FUN_080DED5C, mode-tick case 2, i.e. **once per control tick (48 samples)** |

**Readers of app+0x4760.** The Filter knob (FUN_080DB20C, Task 6) writes the cutoff target to
app+0x4760. Its only reader is the cutoff glide FUN_080DB28E (decomp.c, two references, both in
the knob curve and the glide). The glide moves app+0x475C toward the target once per control
tick, and **every second tick** (counter at 0x080120A8) calls FUN_11A078A8(0x08005910,
app+0x475C) and then stores `fr32_to_f(F+0xB8)` at F+0xCC. So the global filter's cutoff
changes at most every 96 samples, gliding.

**Place in the chain.** The section runs after the reverb stage (FUN_11A02C94 at 0x11A035CE),
the `space_dry` scaling and the reverb-output add (0x11A035D2-0x11A03668) on the effect buffer
`*(obj+0xFD8)` (in MOSAIC A 0x0800564C = obj+0xECC; L = words 0..16, R = words 16..32), and
before the wet gain and clamp (0x11A037DE-, `chain-gains.md` §6). It filters that buffer in
place.

None of the other process routines of this type (FUN_11A06FCC, FUN_11A070F2, FUN_11A072C8,
FUN_11A074AE, FUN_11A07568, FUN_11A07666: per-sample and mono variants, some with the
mode-dependent outputs at F+0xA4..+0xB0) has a static caller, and none ran in 6 blocks of the
MOSAIC A fixture. The global filter uses only the inline code. Which one the voices use is for
Task 11.

## 2. Algorithm (the block, 0x11A0366E-0x11A037DE)

Four cascaded one-pole low-passes per channel with feedback from the difference of the first two
(Paul Kellett's resonant low-pass, extended to four poles), in saturating 1.31. `g` is the
one-pole coefficient, `fb` the feedback gain split in two words `fb_lo` + `fb_hi` (§3). `*` is
the `(T)` fractional multiply (`mul_fr_t`), `+`/`-` saturate.

```
step_now = step                                (F+0x2C = F+0x28; always, even bypassed)
if bypass (byte F+0x9D != 0): return           (buffer unchanged)
for each of the 16 samples:
    coef = ramp(coef, coef_target, step_now)   (F+0xB4 toward F+0xBC)
    g = coef
    for the left channel (s = F+0x58..+0x64), then the right (s = F+0x70..+0x7C):
        d  = s0 - s1
        f  = d*fb_lo + d*fb_hi
        s0 = s0 + (f + (x - s0)) * g
        s1 = s1 + g * (s0 - s1)
        s2 = s2 + g * (s1 - s2)
        s3 = s3 + g * (s2 - s3)
        x  = s3                                (in place)
coef = coef_target                             (F+0xB4 = F+0xBC after the loop)
```

`ramp` is the gains' linear ramp (`chain-gains.md` §2): up `min(t, x + s)`, down `max(t, x - s)`.
So after a cutoff change the first block glides 16 of the 256 steps and the coefficient then
jumps to its target.

The left channel's `f` of the last sample is stored at 0x11902DB0 and the right one's at
0x11902DB4 (0x11A037C2/0x11A037CA). Nothing reads them (xrefs: these two writes only); not
ported.

## 3. Setters

`ACCUM` = 9.31 (`rom.rs` `Accum`), `ONE` = 2^31. Soft-float operations are IEEE binary32.

**Coefficient feedback** (shared tail of the three setters below): with `q` = F+0x34 and
`g` = F+0xBC (the target, not the ramp value):

```
b  = ONE - g                       as a 40-bit accumulator (0x11B00904/91C/934: {0x80000000, 0})
fb = sat40(accum_div(q, b) + q)    (0x04020E98; A0 += A1 saturates to 40 bits)
F+0x44 = low word of fb, byte F+0x48 = its bits 32..39
if fb > ONE  (limit {0x80000000, 0} at +8/+0xC of the same table):
    fb_lo = 0x7FFFFFFF, fb_hi = sat32(fb - ONE)        (C = {0x80000000, 0xFFFFFFFF} = -ONE)
else:
    fb_lo = sat32(fb),  fb_hi = 0                       (fb = ONE gives 0x7FFFFFFF)
```

so `fb_lo + fb_hi ≈ q + q / (1 - g)` (Kellett's `fb = q + q/(1 - f)`), capped at about 2.
`sat32` is the accumulator extraction `Rn = A0` (no option: saturate to 32 bits).

- **Cutoff** FUN_11A078A8(c): if `c == F+0xD4` (`f_eq`) nothing. Otherwise F+0x00 = the
  millisecond clock 0x11B00968 (not ported: no reader found in the filter code; the port's
  decoder skips it); `k = f_to_fr32(powf(0.5, (1 - c) * 8))` (2^-8 at c = 0, 1.0 →
  0x7FFFFFFF at c = 1); F+0xD4 = c; step F+0x28 = `|k - coef| >> 8` (`R3 = R0 - R2 (S)`,
  `ABS`, `>>>= 8`; `coef` = the current ramp value F+0xB4); F+0xBC = F+0xB8 = k; the feedback.
- **Resonance** FUN_11A077FE(r): F+0xA0 = r; F+0x34 = F+0x38 = `q = f_to_fr32(r)`; the
  feedback; if `q > 0`: byte F+0x54 = 0.
- **Mode** FUN_11A06B9C(m): word F+0x50 = m; if `m != 0`: byte F+0x54 = 0. The block process
  does not read the mode (the inline code always outputs the fourth pole).
- **Coefficient** FUN_11A079A8(k): F+0xBC = F+0xB8 = `f_to_fr32(k)`; the feedback (F+0x28,
  F+0xD4 unchanged). Only the constructors call it; not exposed by the port.

**Cutoff glide** FUN_080DB28E (control tick), `v` = app+0x475C, `t` = app+0x4760:

```
if v < t:      v' = 1.002 * v + 0.0001;  if t < v': v' = t      (0x3F804189, 0x38D1B717)
else if t < v: v' = v * 0.998 - 0.0001;  if v' < t: v' = t      (0x3F7F7CEE)
else:          v' = v
app+0x475C = v'; counter (0x080120A8) += 1
if counter == 2: FUN_11A078A8(0x08005910, v'); F+0xCC = fr32_to_f(F+0xB8); counter = 0
```

Exponential with a small linear term: from 0 to 1 takes about 4 600 ticks (4.6 s); from 1 down
to 0 about 3 400. The mode enter FUN_080DE74E sets app+0x475C = 1.2 (DAT_08011518 =
0x3F99999A) at power-up, so the cutoff starts above the top and glides down to the knob.
`CutoffGlide::new()` is that state (counter 0, its value in the image).

## 4. State (field map) and power-on state

| Offset | Field (port) | Type | Power-on (FUN_11A07A40) |
|---|---|---|---|
| +0x00 | clock of the last cutoff change | word | not written (0) — not ported |
| +0x28 | `step` | fract32 | 0 |
| +0x2C | `step_now` (block copy of +0x28) | fract32 | 0 |
| +0x34 | `q` (resonance, 1.31) | fract32 | 0 |
| +0x38 | `q_copy` (written with +0x34, not read here) | fract32 | 0 |
| +0x3C, +0x40 | `fb_lo`, `fb_hi` | fract32 | 0, 0 |
| +0x44, +0x48 | `fb` (40-bit; low word, then one byte) | accum | 0 |
| +0x50 | `mode` | word | 0 |
| +0x54 | `mode_flag` (cleared by the mode/resonance setters; no reader found) | byte | 0 (image) |
| +0x58..+0x64 | `left` (four poles) | fract32 ×4 | 0 |
| +0x70..+0x7C | `right` (four poles) | fract32 ×4 | 0 |
| +0x9D | `bypass` | byte | 0 |
| +0xA0 | `resonance` | f32 | 0.0 (image) |
| +0xB4 | `coef` (ramp value) | fract32 | 0x7FDF3B64 |
| +0xB8 | `coef_set` (written with the target; per-sample variants copy the target here after their ramp) | fract32 | 0x7FFFFFFF |
| +0xBC | `coef_target` | fract32 | 0x7FFFFFFF |
| +0xCC | `coef_level` = `fr32_to_f(+0xB8)`, written by the glide | f32 | 0.0 (image) |
| +0xD4 | `cutoff` (last value given to the cutoff setter) | f32 | 0.0 (image) |

The constructor also writes fields only the other process variants use (+0x04..+0x24, +0x68,
+0x6C, +0x80..+0x90 = 0 and +0x88 = 1.0, +0x9C, +0xA4..+0xB0, +0xD8 = 1.0, +0xDC = +0xE0 =
0x7FFFFFFF); the port does not model them, and the test checks that the block process leaves them
unchanged. FUN_11A07A40 ends with FUN_11A079A8(F, 1.0) (coefficient 0x7FFFFFFF, feedback 0 since
`q = 0`) and mode 0. The audio constructor then repeats mode 0 and coefficient 1.0 for the
global filter (0x11A0428A-0x11A04292).

MOSAIC A fixture (no Filter/Resonance CC, the pot scan puts the knobs at 0): cutoff 0.0,
coefficient 0x00800000 (2^-8), step 0x21, `q` 0, not bypassed. The effect buffer is **silent**
in that fixture for at least 300 blocks (the grain engine produces nothing there), so the
differential test writes noise into the buffer at the section start (§5).

## 5. Proof

`cargo test -p mc-diff --release --test lowpass` (fixture `mosaic-a`; caches rebuilt after
072184f):

- `filter_matches_firmware_over_the_knob_grid`: Filter CC 8 = 0, 32, 64, 96, 127 by Resonance
  CC 15 = 0, 64, 127 sent by MIDI. Per combination 2 passes while the glide has just started,
  then app+0x475C set to the knob target (a test shortcut past the ~4.6 s glide; the firmware's
  own ticks then call the setter) and 6 more: 120 passes of the section 0x11A0366E-0x11A037DE
  with noise written into the effect buffer at the section start (`capture_section_with`). Both
  output channels, the whole decoded after-state and every unmodelled byte bit-exact. It also
  asserts that the knob target equals `knobs::filter_cutoff` and that the cutoff and resonance
  reached the filter.
- `filter_matches_firmware_at_full_scale_and_bypassed`: cutoff 1.0 / 0.74 / 0.2 with resonance
  0.9 (feedback above unity, `fb_hi != 0`) and 1.0 / 0.0, input alternating `i32::MIN`,
  `i32::MAX` and noise; then bypassed: 34 passes.
- Setter sweeps by `Machine::call` on the global filter (all 128 CC values plus 0.25/0.5/0.75 and
  out-of-range, ±0, NaN, repeats): `cutoff_setter_matches_firmware` (from five ramp values),
  `resonance_setter_matches_firmware` (at five cutoffs incl. 1.0, where `1 - g` is one LSB and the
  divide saturates; then the cutoff sweep at each), `mode_setter_matches_firmware`,
  `new_matches_constructor` (FUN_11A07A40 on a zeroed struct; glide counter 0 in the image),
  `cutoff_glide_matches_firmware` (FUN_080DB28E: 2 096 calls over targets, start values incl.
  NaN and both counter phases).

A mutation check (dropping the `fb_hi` product) fails both process tests, so the injected input
does exercise the feedback path.

## 6. Open points

1. The clock word F+0x00 and the byte F+0x54 have no reader found; the port does not model the
   clock and keeps the byte.
2. `accum_div` is an HLE ROM routine (`rom-routines.md`, CONFIDENCE medium); the setters depend
   on it. They match the emulator; the hardware's rounding of the divide is unverified.
3. The voices do not use the per-sample/mono variants either: the voice render runs its own inline
   two-pole variants on voice+0x4EC (`voice-render.md` §2.6, `ResonantFilter::process_voice`), which
   write F+0x94/+0x98 and F+0xA4/+0xA8. The other variants (and F+0xAC/+0xB0) still have no caller found.
4. The test settles the glide by writing app+0x475C; the glide itself is proven separately.

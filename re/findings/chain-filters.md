# Band filter and envelope follower (Plan 3 Task 5)

Ports: `crates/mc-dsp/src/chain/band_filter.rs` (`BandFilter`), `crates/mc-dsp/src/chain/envelope.rs`
(`EnvelopeFollower`, `Detector`), `crates/mc-dsp/src/rom.rs` (`powf`, the firmware's own
FUN_11A00EBC). Proof: `crates/mc-diff/tests/{band_filter,envelope}.rs`,
`crates/mc-diff/tests/rom.rs::firmware_powf_matches_rust`. Decoders: `decode_band_filter`,
`decode_detector`, `decode_envelope_follower` in `crates/mc-diff/src/decode.rs`. Background:
`voice_engine.md` § Main block process (steps 5–9), `chain-input.md` (what feeds the input filter).

obj = the audio object at 0x08004780. All fixed-point arithmetic is 1.31; `add_sat`/`sub_sat` are
the saturating `(S)` add/subtract, `mul` is the emulator's `(T)` multiply `mul_fr_t`
(`(a*b) >> 31`, floor, Ruling R6), `abs` is the saturating `ABS` (`|−1| = 0x7FFFFFFF`).

## 1. Band filter FUN_11A06D34(state, in, out)

### Algorithm

`in` and `out` are 32-word buffers: words 0..16 are the left channel, 16..32 the right (they may
be the same buffer). With `c1 = state+0x20`, `c2 = state+0x24` and the one-pole step
`op(s, x, c) = add_sat(s, mul(sub_sat(x, s), c))`, for each sample `i`:

```
xl = in[i], xr = in[16+i]
s0 = op(s0, xl, c1);  s1 = op(s1, s0, c1)          // left 2-pole low-pass, coefficient c1
s2 = op(s2, xr, c1);  s3 = op(s3, s2, c1)          // right
s4 = op(s4, sub_sat(xl, s1), c2);  s5 = op(s5, s4, c2)   // left: (x - LP) = high-pass, then 2-pole LP
s6 = op(s6, sub_sat(xr, s3), c2);  s7 = op(s7, s6, c2)   // right
out[i] = s5, out[16+i] = s7
```

i.e. a second-order high-pass made by subtracting a two-pole low-pass (`c1`), followed by a
two-pole low-pass (`c2`). Operation order and the order in which states are updated are as in the
instructions 0x11A06D60–0x11A06E0C (each sub/mul/add is a separate instruction; the parallel loads
read the old values, which the decompile and the port both reflect).

If the byte at `state+0x28` is non-zero the loop copies `in` to `out` unchanged and leaves the
states alone (0x11A06D44–0x11A06D52).

### Struct (0x3C bytes)

| Offset | Meaning | Type |
|---|---|---|
| +0x00..+0x0C | `s0..s3`: left LP (2 poles), right LP (2 poles), coefficient `c1` | fr32 ×4 |
| +0x10..+0x1C | `s4..s7`: left output LP, right output LP, coefficient `c2` | fr32 ×4 |
| +0x20 | `c1`, the high-pass's low-pass coefficient | fr32 |
| +0x24 | `c2`, the output low-pass coefficient | fr32 |
| +0x28 | bypass (byte; non-zero = copy through) | u8 |
| +0x2C, +0x30 | not used by the filter or its setters | — |
| +0x34 | low-pass setting `k` last set (0..1) | f32 |
| +0x38 | high-pass setting `k` last set (0..1) | f32 |

### Power-on

The constructor FUN_11A06BD6 is empty: the struct starts as the zeroed audio object, and the
audio setup FUN_11A03D6A then calls the setters (§2). `BandFilter::new()` is zero states, not
bypassed, high-pass setting 0 and low-pass setting 1 (`c1 = 0x00800000`, `c2 = 0x7FFFFFFF`), the
"full band" struct the setters produce for (0, 1) — what MOSAIC A's granular filters hold.

### Instances (call sites, by state pointer)

| State | Call site | in → out | Role |
|---|---|---|---|
| obj+0x164C | 0x11A0327C (or 0x11A03C56 when the pre-FX looper is routed, obj+0xFE0) | obj+0x9CC → obj+0xA4C | input filter (main process step 5); feeds the envelope stage and the dry/wet paths |
| obj+0x1700 | 0x11A0347E | obj+0xE4C in place | granular engine input (after the input is scaled into obj+0xE4C, before `vtbl[2]` of the engine) |
| obj+0x173C | 0x11A03C38 | engine+0x80 (0x080064D0) → obj+0xECC | granular engine output (obj+0xFD4 then points at obj+0xECC) |
| obj+0x154C | 0x11A02DCC in FUN_11A02C94 | obj+0xD4C in place | reverb stage, first filter |
| obj+0x1588 | 0x11A02EBC in FUN_11A02C94 | obj+0xD4C in place | reverb stage, second filter |

`voice_engine.md` named three sites; the reverb candidate FUN_11A02C94 has two more instances of
the same filter. In MOSAIC A (fixture `mosaic-a`) every block calls them in the order 0x164C,
0x1700, 0x173C, 0x154C, 0x1588; 0x1700 and 0x173C are **bypassed** (+0x28 = 1, settings hp 0 /
lp 1) (0x1700: set by the common preset apply FUN_080DCE78; MOSAIC's callbacks and the engine
never change it, only other presets' applies un-bypass it: `grain-engine.md` §6.1), 0x164C has hp 0.5 / lp 0.64, 0x154C hp 0.33 / lp 0.9, 0x1588 hp 0.33 / lp 0.84.

## 2. Band filter setters

All map a setting `k` (nominally 0..1) to a one-pole coefficient

```
coef(k) = f_to_fr32(powf(0.5, f_mul(f_sub(1.0, k), 8.0)))      // 0.5^(8(1-k))
```

from 2^-8 (`k = 0`; about 30 Hz at 48 kHz) to 1.0, saturated to 0x7FFFFFFF (`k = 1`: the one-pole
follows its input, so a high-pass at 1 removes everything and a low-pass at 1 passes everything).
`powf` is the firmware's FUN_11A00EBC (§4); `f_to_fr32` truncates (rom-routines.md).

| Function | Port | Writes |
|---|---|---|
| FUN_11A06E9A(obj, k) | `set_highpass(k)` | +0x38 = k, +0x20 = coef(k) |
| FUN_11A06EE4(obj, k) | `set_lowpass(k)` | +0x34 = k, +0x24 = coef(k) |
| FUN_11A06E12(obj, hp, lp) | `set_cutoffs(hp, lp)` | +0x38 = hp, +0x34 = lp, +0x20 = coef(hp), +0x24 = coef(lp) |
| FUN_11A06F2E(obj, w) | `set_bandwidth(w)` | `h = f_mul(0.5, w)`, `h = 0.005` unless `0.005 < h`; `hp = 0.5 − h`, replaced by +0.0 if negative (sign set, not NaN, not −0); `lp = 0.5 + h`, replaced by 1.0 if `1.0 < lp`; then FUN_11A06E12(obj, hp, lp) |

Which setter configures which site (static callers):

- obj+0x164C: FUN_11A03D6A (audio setup) `set_bandwidth(1.0)`, `set_lowpass(0.64)`,
  `set_highpass(0.5)` — the values MOSAIC A keeps.
- obj+0x1700 and obj+0x173C: FUN_11A03D6A `set_bandwidth(0)`, then `set_lowpass(0)` /
  `set_highpass(0)` (0x1700) and `set_lowpass(1.0)` / `set_highpass(0)` (0x173C); later the
  preset callbacks 0x8C04xxxx call FUN_11A06E12 / 11A06E9A / 11A06EE4 and FUN_080BF916 /
  FUN_080CC808 / FUN_080DCE78 (preset apply) call FUN_11A06F2E on effect filters. Which of
  these reach 0x1700/0x173C for MOSAIC is Task 12's (Ruling R5); in the fixture both hold
  hp 0 / lp 1 and are bypassed.
- obj+0x154C and obj+0x1588: FUN_11A03D6A (`set_highpass`/`set_lowpass` with the setup's
  constants), the reverb-mode table in FUN_11A02B68 (`set_highpass` from 0x8C000068 / 0x8C000070
  per mode) and the reverb setters FUN_11A043B4, FUN_11A045C4, FUN_11A047EA (both setters on
  both).
- FUN_080BFB52 configures another instance inside the granular engine (engine+0x5F98: lp 0.7,
  hp 0.33); not on the main process's list.

## 3. Envelope follower (main process step 6) and the detector type

### Where it is

Inline in FUN_11A02F48 from **0x11A03280** (the return address of the input band filter; both
of its call sites continue there) to **0x11A033B2** (after the level is stored at obj+0x758).
The test captures exactly this range with `capture_section`.

### Algorithm

Input: the input filter's output, `L = obj+0xA4C[0..16]`, `R = obj+0xA8C[0..16]`. Two detectors
`D1` (obj+0x6F8) and `D2` (obj+0x728) with states `e1 = D1+0x18`, `e2 = D2+0x18`:

```
obj+0x75C = 0
for i in 0..16:
    aL = abs(L[i]); aR = abs(R[i])
    obj+0xACC[i] = aL; obj+0xB0C[i] = aR
    x  = add_sat(aL >> 1, aR >> 1)                       // arithmetic shifts
    D1.rising = e1 < x;  g = D1.rising ? D1.attack_coef : D1.release_coef
    e1 = add_sat(x, mul(sub_sat(e1, x), g))              // e1 = x + (e1 - x) g
    D2.rising = e2 < e1; g = D2.rising ? D2.attack_coef : D2.release_coef
    e2 = add_sat(e1, mul(sub_sat(e2, e1), g))
    obj+0xB4C[i] = e2
D1.state = D1.out = obj+0x75C = e1
D2.state = D2.out = e2
obj+0x758 = mean_fr32(obj+0xB4C, 16)                     // the onset level
```

The coefficient is the fraction of the distance to the input that remains after one sample
(`g = 0` follows instantly). The `rising` bytes keep the last sample's comparison. Fifteen
iterations are in the hardware loop (LSETUP 0x11A032E6, LC0 = 15) and the sixteenth is peeled
(0x11A03342–0x11A0338E); the arithmetic is the same.

### Detector struct (0x30 bytes; the type of D1, D2 and 0x0800D078)

| Offset | Meaning | Type | Used by the envelope stage |
|---|---|---|---|
| +0x00 | float envelope (float routine FUN_080C0C68) | f32 | no |
| +0x04 | attack gain `powf(0.5, 1/attack)` | f32 | no (setter output) |
| +0x08 | release gain `powf(0.5, 1/release)` | f32 | no (setter output) |
| +0x0C | attack time (samples) | f32 | no (setter input) |
| +0x10 | release time (samples) | f32 | no (setter input) |
| +0x14 | retrigger flag (FUN_080C0D02, FUN_080C0BCA) | u8 | no |
| +0x18 | fixed-point envelope `e` | fr32 | yes |
| +0x1C | attack coefficient `f_to_fr32(+0x04)` | fr32 | yes |
| +0x20 | release coefficient `f_to_fr32(+0x08)` | fr32 | yes |
| +0x24 | envelope at the end of the block | fr32 | written |
| +0x28 | rising (last comparison) | u8 | written |
| +0x2C | float output (FUN_080C0C68 / FUN_080C0D02) | f32 | no |

Other audio-object fields written: obj+0xACC (|L| ×16), obj+0xB0C (|R| ×16), obj+0xB4C (`e2`
×16), obj+0x758 (onset level), obj+0x75C (`e1` at block end).

### Setters

- FUN_080C0BE8(det, t) → `Detector::set_attack(t)`: +0x0C = t; +0x04 = `powf(0.5, f_div(1.0, t))`;
  +0x1C = `f_to_fr32(+0x04)`.
- FUN_080C0C28(det, t) → `Detector::set_release(t)`: +0x10, +0x08, +0x20 likewise.

`t` is a half-life in samples: the distance to the input halves every `t` samples. `t = 0`
gives `1/0 = inf` and the firmware powf returns 2^-127 (bits 0x00400000), whose fr32 is 0.

### Power-on

FUN_11A03D6A (0x11A040DC–0x11A04114): D1 = obj+0x6F8 attack 0, release 2.36 (0x40170A3D);
D2 = obj+0x728 attack 0.48 (0x3EF5C28F), release 0.7 (0x3F333333, the setup's `[FP+0xC]`).
States, buffers and the level start zeroed. MOSAIC A keeps these (fixture: D1 coefficients
0 / 0x5F6C6400, D2 0x1E3437A0 / 0x2F8D43C0). `EnvelopeFollower::new()` is this state.

### The detector at 0x0800D078 (not part of this stage)

0x0800D078 is a third detector, the member at +0x2BC of the control object 0x0800CDBC. It is
configured by the same setters (preset callbacks 0x8C04xxxx: attack 200, release 250 000; the
arpeggiator step FUN_080CAC9A: release 25 000; FUN_080CFE98, FUN_080D0ECA, FUN_080DB666,
FUN_080DCE78 other pairs) and run by the **float** detector FUN_080C0C68 from FUN_080D6C96 in the
control tick FUN_080DED5C (not in the audio callback), on a float level clamped to 1.0. Its
outputs (+0x28 flag, +0x2C) are read by the arpeggiator FUN_080CAC9A (0x080CBBB6) and the preset
callback FUN_8C04247E. Its state did change in the MOSAIC A fixture (the control tick runs in
every preset), but nothing found on the MOSAIC audio path reads it, so it is **not ported**
here: only the setters it shares with D1/D2 are. The fixed-point detector routine FUN_080C0D02
(with the +0x14 retrigger and a floor at 0x432) has no static caller and is not the inline
stage (which has neither); also not ported.

## 4. powf (FUN_11A00EBC)

The firmware's own `powf` (not a ROM routine; it calls the ROM soft-float routines) is Cody &
Waite's POWER algorithm in binary32. `rom::powf` reproduces it operation by operation:

1. Special cases, in the firmware's order: `|y| = 0` → 1.0; `y = 1.0` (bits) → `x`; `x = ±0` →
   +0 if `y > 0` (not NaN), else +inf. A negative `x` (not NaN) continues with `|x|`; if
   `−2^31 ≤ y ≤ 2^31` (f_ge, so NaN skips this) and `y − i2f(f2i(y)) ≠ ±0` the result is the bit
   pattern 0xFFFFFFFF, otherwise the parity of `f2i(y)` makes the result negative. `|x| = inf` →
   ±inf if `y > 0`, else +0. `|x| = 1.0` → ±1.0.
2. `g` = the mantissa of `|x|` with exponent −1 (`(bits & 0x807FFFFF) | 0x3F000000`),
   `m16 = 16 (e − 126)` from the biased exponent `e = bits >>> 23`. Table index `p` = 1 or 9
   (`A1[9] ≥ g`), +4 if `A1[p+4] ≥ g`, +2 if `A1[p+2] ≥ g`; `a = A1[p+1]`.
3. `s = ((g − a) − A2[(p+1)/2]) / (g + a) · 2`, `v = s²`,
   `r = ((v · 0.012506485) + 0.083333328) · v · s`, `u2 = (s·K + (r·K + r)) + s` with
   `K = 0.44269505` (log2 e − 1), `u1 = i2f(m16 − p) · 0.0625`.
4. `REDUCE(v) = trunc(16 v) / 16` via `modff`: `y1 = REDUCE(y)`, `y2 = y − y1`,
   `w = y·u2 + y2·u1`, `w1 = REDUCE(w)`, `w2 = w − w1`, `w = y1·u1 + w1`, `w1 = REDUCE(w)`,
   `w2 = (w − w1) + w2`, `w3 = REDUCE(w2)`, `iw1 = f2i(16 (w3 + w1))`, `w2 = w2 − w3`.
5. If `16 (w3 + w1)` is NaN: +-inf ("overflow") when `(y > 0) = (1 < |x|)`. `iw1 > 2046` →
   overflow (±inf by parity). If `w2 > 0`: `w2 −= 1/16`, `iw1 += 1`. If NaN and
   `(y < 0) ≠ (1 < |x|)` → +0. `iw1 < −2015` → +0.
6. `mp = iw1/16 (+1 if iw1 ≥ 0)`, `pp = 16 mp − iw1`,
   `z = ((((w2·c5 + c4)·w2 + c3)·w2 + c2)·w2 + c1)·w2` with c5..c1 = 0x3AAB1518, 0x3C1D8D4B,
   0x3D635837, 0x3E75FDF0, 0x3F317218 (≈ ln2^k/k!), `z = z·A1[pp+1] + A1[pp+1]`, then the
   exponent field of `z` gets `+ mp` (mod 256, ADX) and the sign of step 1.

Tables at 0x11B00590 (`A1[0..18]`) and 0x11B005D8 (`A2[0..9]`; word 9 onwards is other data).
They are Cody & Waite's construction, which the port derives instead of copying:

- `A1[i] = trunc32(2^(−(i−1)/16))` for `i` in 1..=17 (`A1[0] = 0`, unused), where `trunc32`
  rounds toward zero to binary32 (so some entries are one ulp below the nearest float);
- `A2[j] = trunc32(2^(−(2j−1)/16) − A1[2j])` for `j` in 1..=8 (`A2[0] = 0`, unused): the part of
  the odd sixteenth powers that `A1[2j]` misses.

Verified at 60-digit precision (task review) and by the port: `rom::POW_A1` / `POW_A2` are
`const` tables computed in integer arithmetic (`2^−k` scaled by 2^63, four `isqrt`s rounded down,
then truncation of the exact `u128` to binary32). The computed values lie below the exact ones by
less than 2^−62; every entry's exact value is at least 0.027 binary32 ulp (A2[3], about 2^−56
absolute) above its truncation boundary, so the truncations are the exact ones. Binary64 is not
precise enough for `A2` (A2[3]'s margin is below half a binary64 ulp of 2^(−5/16)). Tests:
`rom::tests::powf_tables_are_the_truncated_powers_of_two` (A1 against a binary64 derivation, A2
against its definition) and `mc-diff` `powf_tables_match_firmware` (both tables equal the
firmware's memory).

Every comparison uses the ROM's `f_ge` (≥) / `f_lt` (<) or the inline bit tests the
firmware uses; every operation keeps the firmware's operand order.

## 5. Proof

- `cargo test -p mc-diff --release --test band_filter`: 7 tests. 64 noise blocks on `mosaic-a`
  give ≥ 64 calls at each of the five sites (2 of them bypassed in the preset), all bit-exact
  (output buffers, states, the rest of the struct unchanged); the same with all five sites
  active at five different cutoff pairs set by FUN_11A06E12, and 16 full-scale blocks. Setter
  sweeps (128 CC values + 0.25/0.5/0.75; pairs `(x, 1−x)` and `(x, x)` for FUN_11A06E12; widths
  −0.5…3 for FUN_11A06F2E) compare the whole struct.
- `cargo test -p mc-diff --release --test envelope`: 4 tests. 64 noise blocks on `mosaic-a`
  through 0x11A03280–0x11A033B2 and 96 blocks of bursts with 128-sample silences (input filter
  bypassed) at the power-on and at slow attack/release times, all bit-exact (level, buffers,
  both detectors; float fields unchanged). Setter sweeps for FUN_080C0BE8 / FUN_080C0C28 on both
  detectors: the 131 protocol values plus the times the firmware passes and −1, −0, inf, NaN.
- `cargo test -p mc-diff --release --test rom firmware_powf_matches_rust`: ~2 750 `(x, y)` pairs
  (edge-value grid, both setters' argument ranges, random) against FUN_11A00EBC, bit for bit.
- Mutation checks (reverted): a wrong coefficient in one band-filter state update, `<=` for the
  detector comparison, one ulp in a powf constant or in `w2 −= 1/16` each fail these tests.

## 6. Open points

- Which preset callbacks configure obj+0x1700 / 0x173C (and clear their bypass) for MOSAIC is
  left to Task 12 (R5). `BandFilter` exposes `bypass` as a field.
- `EnvelopeFollower` returns the onset level (obj+0x758); its consumers (granular engine onset
  logic) are later tasks'.

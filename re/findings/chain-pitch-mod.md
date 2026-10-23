# Pitch modulation: Mod depth and Mod rate (Plan 3 Task 8)

Port: `crates/mc-dsp/src/chain/pitch_mod.rs` (`PitchMod`, `DepthControl`). Proof:
`crates/mc-diff/tests/pitch_mod.rs`. Decoder: `decode_pitch_mod` in `crates/mc-diff/src/decode.rs`.
Background: `chain-gains.md` §7 (the knob curves and hand-offs, Task 6), `chain-lowpass.md`
(the cutoff glide in the same control tick), `rom-routines.md` (`sin_fr32`, soft float).

obj = the audio object 0x08004780; app = the application object 0x0800CDBC; M = a
pitch-modulation object. The global instance is **M = obj+0x238 = 0x080049B8**; the reverb has a
second one at obj+0x42C = 0x08004BAC (Task 9). The two are adjacent, so the struct is
**0x1F4 bytes**. Ghidra cannot decode the tail of the process (0x11A083A8-0x11A084E4, "bad
instruction data"); it was read with the emulator's disassembler (`Machine::disasm`) from a
scratch test that is not committed.

**Role confirmed:** a modulated delay (chorus/vibrato-style pitch modulation). A sine LFO moves
the read point of a 512-sample stereo delay line around 64 samples behind the write point, the
read is linearly interpolated, and the result is crossfaded with the dry input.

## 1. Where it is

| What | Code | Called from |
|---|---|---|
| per-sample process | FUN_11A08298(M, L, R, delay) | main process loop 0x11A03500-0x11A03560 (global, 16 calls per block); FUN_11A02C94 0x11A02D36 (reverb instance, Task 9) |
| setter | FUN_11A07B4A(M, mode, x) | mode 0 depth: control tick (below); mode 1 linear rate: constructors, reverb mode FUN_11A02B68; mode 2 rate knob: FUN_080DB556 (Shift+Shape, CC 14) |
| LFO level | FUN_11A0853A(M) | after the depth step and FUN_080DB556; feeds the Mod LED |
| constructor | FUN_11A07DFC(M) | audio constructor FUN_11A03D6A for obj+0x238 and +0x42C |
| depth step | inline in the control tick FUN_080DED5C, 0x080DEF96-0x080DEFE2 plus 0x080DF1CC-0x080DF270 | every control tick |

**The loop (0x11A03500-0x11A03560).** It runs after the grain engine and its band filter
(obj+0x1700) and after scaling the effect buffer `*(obj+0xFD4)` by obj+0x170 (two `vecsmlt`).
For i = 0..16: FUN_11A08298(M, buf[i], buf[16+i], `*(obj+0x1118) + 0x140000`), then
buf[i] = M+0x1EC, buf[16+i] = M+0x1F0. So the stage processes the effect buffer in place (L = words
0..16, R = 16..32, as for the filter). In MOSAIC A the buffer is silent; the test injects noise.

**Delay line placement.** `*(obj+0x1118)` is a large SDRAM buffer (0x815F9C90 in the MOSAIC A
fixture); the global instance's line is at +0x140000: 512 words of L, then 512 of R (0x1000 bytes,
L at `delay + 4i`, R at `delay + 0x800 + 4i`). The reverb's instance uses +0x141000. The port owns
the line (`PitchMod::delay`, boxed, allocated in `new()`).

## 2. Algorithm (FUN_11A08298, one sample)

`*` is the `(T)` fractional multiply (`mul_fr_t`); `+s`/`-s` saturate; other `+`/`-` wrap. W = 512.
`wrap(i)`: `i < 0 ? i + W : i >= W ? i - W : i` (one period, once).

```
rate_now = rate                                  (+0x2C = +0x38)
center = 0x4000                                  (+0x60; 64 samples in 1/256 sample units)
if depth_target <= 0x100:                        (wind down: depth first, then the mix)
    depth_now += sign(depth_target - depth_now)  (+0x58, by 1)
    if depth_now < 0: depth_now = 0
    if depth_now == 0: mix = max(mix -s 0x53E2, 0)
else:                                            (wind up: mix first, then the depth)
    mix = mix +s 0x53E2
    if mix == 0x7FFFFFFF: depth_now += sign(depth_target - depth_now)
delayL[write] = L; delayR[write] = R
prev_sine = sine                                 (+0x6C = +0x98)
phase = phase +s rate_now; if phase == 0x7FFFFFFF: phase = 0     (+0xAC; a period is 2^31)
s = fold(phase); phase_copy = phase              (+0x40)
lfo = prev_sine * 0x40000000 +s s * 0x3FFFFFFF   (average of this and the previous sine)
offset = (|lfo| * |depth_now|) >> 31, low 32 bits, negated (wrapping) if lfo ^ depth_now < 0
                                                 (R1:R0 = R0 * R3 (IU,NS); +0x50)
pos = offset + center                            (+0x1C; wraps)
sine = s; offset_sign = offset >>> 31            (+0x98, +0x54)
back = write - (pos >>> 8)
i0 = wrap(back); i1 = wrap(back - 1)
frac = (pos & 0xFF) << 23                        (+0x48; byte load of +0x1C)
if pos <= 0:   wetL = delayL[i0]; wetR = delayR[i0]
else:          near = 0x7FFFFFFF +s (-frac)
               wetL = delayL[i1] * frac +s delayL[i0] * near    (same for R)
dry = 0x7FFFFFFF +s (-mix)
out_r = wetR * mix +s R * dry                    (+0x1F0)
out_l = wetL * mix +s L * dry                    (+0x1EC)
write = wrap(write + 1)                          (+0x44)
```

`fold(p)` (the same fold as `rom-routines.md` gives for sin_fr32): `p < 0x20000000`:
`sin_fr32(4p)`; `p == 0x20000000`: 0x7FFFFFFF; `p < 0x60000000`: `-sin_fr32(4p)` (wrapping);
else `sin_fr32(4p)` (`4p` wraps). Since `sin_fr32(x) = sin(pi/2 x)`, `fold(p) = sin(2 pi p / 2^31)`:
**the LFO is a sine**, smoothed by averaging consecutive samples.

So the read point is `64 + depth·lfo` samples behind the write point (in 1/256 samples), between
the two neighbouring samples by linear interpolation; with the knob range (`depth_target` up to
0x4000) it stays within 0..128 samples. The `pos <= 0` branch only runs with depths beyond the
knob range (or exactly at `-0x4000`).

**Fades.** The mix moves by 0x53E2 per sample, about 2.1 s from 0 to full (global 0x11903314,
written by FUN_11A08556; the port uses the constant). The depth moves by 1/256 sample per sample:
0x4000 takes 16384 samples (0.34 s). Turning the depth on: the mix fades in first at the centre
delay, then the depth rises. Turning it off (target <= 0x100, i.e. `f2i(64 d) <= 1`): the depth
falls to 0 first, then the mix fades out. With the mix at 0 the output is `x * 0x7FFFFFFF`
(slightly below unity), not `x`.

## 3. Setters

**FUN_11A07B4A(M, mode, x)** (soft float; `f_lt` is `<`, 0x040217D0 is `>=`):

- mode 0 (depth): `+0x70 = x`; `+0x04 = f_to_fr32(x)`; `+0x34 = f2i(64.0 * x) << 8`.
- mode 1 (linear rate): `hz = x * 7.5 + (1.0 - x) * 0.05` → +0x74; `+0x38 = f_to_fr32(1.0 / (48000.0 / hz))`.
- mode 2 (rate knob): `hz = x < 0.5 ? 3.9 * x / 0.5 + 0.1 : (x - 0.5) * 3.5 / 0.5 + 4.0` → +0x74.
  Then, reading +0x74 each time: `3 < hz` → `hz < 3.25 ? 3 : hz` (stored either way); `4 < hz < 4.25`
  → 4; `6.25 < hz < 6.5` → 6.25; `0.75 < hz < 2` → 0.75. Then `0.5 >= hz` → +0x74 = 0 and
  +0x38 = 0 (LFO stopped); else `+0x38 = f_to_fr32(1.0 / (48000.0 / hz))`. So the knob gives a
  stopped LFO up to x = 0.0513 (CC 0..6), 0.5..0.75 Hz just above, 0.75 Hz over (0.083, 0.244),
  then 2..7.5 Hz with the snaps.
- any mode, then: `+0xBC = f_to_fr32(1.0 / (48000.0 / +0x74))`; `+0xD0 = 128.0 * +0x70`;
  `+0xD8 = +0x70 * 64.0` (read only by FUN_11A07E40, below).

Constants (from the instructions): 3.9 = 0x4079999A (0x11A07B7A), 0.1 = 0x3DCCCCCD, 3.5 =
0x40600000, 0.05 = 0x3D4CCCCD, 7.5 = 0x40F00000, 48000 = 0x473B8000, 64 = 0x42800000, 128 =
0x43000000.

**FUN_11A0853A(M):** `+0xC4 = fr32_to_f(+0x98)`, returned (the LFO's last sine as a float).

**Constructor FUN_11A07DFC(M):** vtable 0x11B00958 at +0x00, then mode 1 with 0.05 and mode 0 with
0. Every other field is 0 in the image. The audio constructor then calls, for the global
instance, mode 0 with 0 and mode 1 with 0.1 (rate 0.795 Hz; this is the MOSAIC A state since the
knob was never moved); for the reverb's, mode 0 with 0.5 and mode 1 with 0.08. Engine wiring
(Task 15) must make those calls after `PitchMod::new()`.

## 4. Field map (offset → meaning → type)

| Off | Field (`PitchMod`) | Type | Written by |
|---|---|---|---|
| 0x00 | vtable 0x11B00958 | ptr | constructor (not modelled) |
| 0x04 | `depth_fr` = f_to_fr32(depth) | 1.31 | mode 0 |
| 0x1C | `read_pos` = offset + center | i32, 1/256 smp | process |
| 0x2C | `rate_now` | 1.31 | process |
| 0x34 | `depth_target` | i32, 1/256 smp | mode 0 |
| 0x38 | `rate` (phase step) | 1.31 | modes 1, 2 |
| 0x40 | `phase_copy` | 1.31 | process |
| 0x44 | `write` index 0..512 | i32 | process |
| 0x48 | `frac` | 1.31 | process |
| 0x50 | `offset` | i32, 1/256 smp | process |
| 0x54 | `offset_sign` | i32 (0 / -1) | process |
| 0x58 | `depth_now` | i32, 1/256 smp | process |
| 0x60 | `center` = 0x4000 | i32 | process |
| 0x64 | `mix` (wet share) | 1.31 | process |
| 0x6C | `prev_sine` | 1.31 | process |
| 0x70 | `depth` | f32 | mode 0 |
| 0x74 | `rate_hz` | f32 | modes 1, 2 |
| 0x98 | `sine` | 1.31 | process |
| 0xAC | `phase` | 1.31 | process |
| 0xBC | `rate_alt` | 1.31 | every setter call |
| 0xC4 | `lfo_level` | f32 | FUN_11A0853A |
| 0xD0, 0xD8 | `depth_x128`, `depth_x64` | f32 | every setter call |
| 0x1EC, 0x1F0 | `out_l`, `out_r` | 1.31 | process |

Not modelled: +0x9C..+0xA8, +0xB8, +0xCC, +0xD4 and the rest, used only by FUN_11A07E40, a second
process variant of this type (an LFO with glide on +0xCC/+0xD0 and a 40-bit depth) with no static
caller; it did not run in MOSAIC A (the tests check that the process and setters leave every
unmodelled byte unchanged). Plus the delay line (§1).

## 5. Depth path (app+0x476C) — the control tick

The Mod depth target is stored at app+0x476C (FUN_080D55AA: Shift+Repeats through the knob curve,
CC 19 directly, `chain-gains.md` §7). Its only reader on the audio side is the control tick
FUN_080DED5C (decomp.c ~35364; the other references are preset save/load copies). Each tick:

```
if applied (app+0x4B24) != target (app+0x476C, f_eq) or start-up flag 0x0800D0F2 == 1:
    load score 0x0800D44C += 1                    (grain-engine voice governor; not modelled)
    if engine+0x5FD4 < engine+0x190 (signed; active voices below the voice budget, 0x0800C424 < 0x080065E0):
        ticks (0x11802DB0) += 1
        if ticks >= 10:
            applied = target
            if target is negative (sign set, <= -inf as an int, not -0): applied = target = 0
            elif 1.0 < target: applied = target = 1.0      (NaN and -0 pass)
            0x11901448 += 1                     (counter; no reader found; not modelled)
            FUN_11A07B4A(M, 0, applied); lvl = FUN_11A0853A(M)
            FUN_080C9FF0(0x0800418C, 1, lvl * applied)       (Mod LED; not modelled)
            ticks = 0
```

Ported as `DepthControl { applied, ticks }::tick(&mut target, under_budget, &mut PitchMod)`; the
caller supplies `under_budget` (the grain engine's governor, Tasks 10/12). The start-up flag is
set from the first tick until the boot sequence ends (0 in every fixture); the port leaves it out.
In the MOSAIC A fixture the counter advanced 8 times in 16 blocks after a CC 19, so a depth change
lands some 20 blocks (7 ms) later.

The rate path needs no tick: FUN_080DB556 (Task 6) calls mode 2 with the unclamped knob value and
then FUN_11A0853A (for the LED).

**For Task 9 (reverb):** earlier in the same tick (decomp.c ~35300): if the reverb instance's
depth (obj+0x42C+0x70) and the applied Mod depth are both non-zero (and not NaN), the reverb
instance gets depth 0; if the applied Mod depth is 0, it gets its reverb-mode table depth
(0x8C000054[mode·10], mode = obj+0x22C) back when that differs.

## 6. Proof

`cargo test -p mc-diff --release --test pitch_mod` (fixture `mosaic-a`), 7 tests:

- `pitch_mod_matches_firmware_over_the_knob_grid`: Mod depth CC 19 ∈ {0, 64, 127} × Mod freq
  CC 14 ∈ {0, 64, 127} through MIDI. For each: wait (blocks) until the control tick has applied
  the depth (asserted equal to CC/127, and the rate to `set_rate(CC/127)`), 3 blocks applying,
  then with the mix/depth fades moved near their ends by writing the struct, 6 blocks settling
  (depth winding up to its target, or down to 0 and the mix out) and 2 with full-scale input.
  99 blocks, 1 584 calls of FUN_11A08298. Per block: both output channels, every decoded field,
  every unmodelled byte and the whole delay line (before and after) bit-exact.
- `pitch_mod_matches_firmware_beyond_the_knob_range`: depth 0x5000/0x6000/0x4000 with a fast LFO
  (read point at and below 0: the uninterpolated branch, negative wrap) and a stopped LFO at
  sine -1. 45 blocks.
- `depth_setter_matches_firmware`, `rate_setters_match_firmware` (modes 0, 1, 2 at 3 depths):
  all 128 CC values plus 0.25/0.5/0.75, band edges, ±0, out of range, ±inf, NaN.
- `lfo_level_matches_firmware`, `new_matches_constructor` (FUN_11A07DFC on a zeroed struct; the
  depth step's counter and applied depth are 0 in the image).
- `depth_control_matches_firmware`: the control tick's depth step run in place (0x080DEF96 →
  0x080DEFE2 with P5 = app, P4 = engine, R5 = 0, [FP+0x10] = obj) over 147 targets × 4 applied
  depths × 6 counter values × 3 voice states (under, at, over budget): target, applied, counter
  and the whole struct.

Mutation checks (each made a process test fail): dropping the interpolation's `frac` term,
removing the `pos <= 0` branch, removing the mix floor at 0, the LFO coefficient 0x3FFFFFFF →
0x40000000. Setter/tick mutations (no 0.75 Hz snap, 9 ticks) failed their tests.

## 7. Open points

- The multiply forms (`(T)`, `(IU,NS)`) and `sin_fr32` follow the emulator (R6); `sin_fr32`'s
  last bits are medium confidence (`rom-routines.md`).
- The load score, 0x11901448 and the LED call in the depth step are not ported (governor and UI).
- FUN_11A07E40 (the other process variant) is unported; no caller found.

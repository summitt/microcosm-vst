# Reverb: four modes (Plan 3 Task 9)

Port: `crates/mc-dsp/src/chain/reverb.rs` (`Reverb`, `Diffuser`, `Allpass`, `Fades`, `MODES`).
Proof: `crates/mc-diff/tests/reverb.rs`. Decoder: `decode_reverb` (+ `reverb_fields`,
`reverb_line_fields`) in `crates/mc-diff/src/decode.rs`. Background: `chain-gains.md` (the send,
Space and smoother gains the reverb reads; the gain block that calls the resize), `chain-filters.md`
(the band filter), `chain-pitch-mod.md` (the modulated delay), `rom-routines.md` (the vec routines,
soft float).

obj = the audio object 0x08004780; app = the application object 0x0800CDBC; `lines` =
`*(obj+0x1118)`, the SDRAM delay memory (0x815F9C90 in the MOSAIC A fixture).

**Role confirmed:** the reverb is FUN_11A02C94. It is one feedback loop closed at block rate: the
loop's output of the previous block (the "tank", obj+0xD4C) is scaled by a feedback gain, the
effect signal is mixed in, and the sum runs through a pitch modulation, a band filter, three short
Schroeder all-passes, four long all-passes whose lengths scale with the room size, and a second
band filter. The result is both the next tank and, after the output gains, the reverb's return.
There are no comb filters and no separate damping: the band filters inside the loop do the tone
shaping, the all-pass gains (the "diffusion") and the feedback gain set the decay.

## 1. Where it is

| What | Code | Called from |
|---|---|---|
| block process | FUN_11A02C94(obj, *(obj+0x1600), *(obj+0x1608), *(obj+0x1BF4), *(obj+0xFD4), obj+0xBCC, obj+0xD4C, lines, obj+0x154C, obj+0x1588, obj+0x1780, obj+0x189C, obj+0x19B8, obj+0x1AD4) | main process 0x11A035CE, every block (both branches of the obj+0xFE6 test reach it) |
| diffuser (short all-pass) | FUN_11A06C08(D, in, out, line) | FUN_11A02C94 ×3 |
| long all-pass | FUN_11A060C2(A, in, out, line_l, line_r) | FUN_11A02C94 ×4 |
| mode change | FUN_11A02B68(obj, mode as float) | constructor (3.0); control-layer sequence FUN_080D70DE state 2 |
| resize | FUN_11A0253C(obj, size) | gain block FUN_11A027F0 when obj+0x9C ≠ obj+0x98 |
| fade out | FUN_11A045C4(obj, step) | FUN_080D70DE states 0, 2, 3, 5; footswitch handlers FUN_080DC198 / FUN_080DC2DA (trails) |
| fade in | FUN_11A047EA(obj, step) | FUN_080D70DE states 1, 2, 4, 6 |
| fade in (variant) | FUN_11A043B4(obj) | no caller found; not ported |
| modulation rule | inline in the control tick FUN_080DED5C, 0x080DEE34-0x080DEE86 (+0x080DF2EE-0x080DF32E) | every control tick |
| diffuser setters | FUN_11A06BE0 (clear), FUN_11A06CEA (gain, delay), FUN_11A06D10 (gain) | constructor; fade in |
| long all-pass init | FUN_11A06A64 | constructor |

Ghidra mis-numbers the stack arguments of FUN_11A02C94 (it drops the fourth, `*(obj+0x1BF4)`,
which the function never reads: it overwrites that slot) and cannot decode the body of
FUN_11A0253C ("bad instruction data"); both were read from the instructions, the resize with the
emulator's disassembler (`Machine::disasm`, scratch test not committed).

## 2. Algorithm

### 2.1 The block (FUN_11A02C94)

Inputs: `x` = the effect buffer `*(obj+0xFD4)` (16 L words, 16 R; read only), `fb[16]` = the gain
block's reverb-send ramp obj+0x1C7C, `g_in` = obj+0x1600 and `g_out` = obj+0x1608 (the reverb
parameter smoothers' values), `lvl[16]` = the Space reverb ramp obj+0x1BFC. All multiplies are the
emulator's `(T)` fractional multiply (`mul_fr_t`), all adds saturate.

```
t[c][i] = t[c][i] * fb[i]                         (both channels use fb)
t[c][i] = sat(x[c][i] * g_in + t[c][i])
t = pitch_mod(obj+0x42C, t)                        (FUN_11A08298 per sample, line lines+0x141000)
t = band_filter(obj+0x154C, t)
byte (obj+0x1780)+0x90 = 0
t = diffuser(obj+0x620, t); diffuser(obj+0x668, t); diffuser(obj+0x6B0, t)
t = allpass(obj+0x1780, t); allpass(obj+0x189C, t); allpass(obj+0x19B8, t); allpass(obj+0x1AD4, t)
t = band_filter(obj+0x1588, t)
out = vecvmlt(t, lvl); out = vecsmlt(out, g_out); out = vecvadd(out, out)   → obj+0xBCC / +0xC0C
```

`t` (obj+0xD4C) keeps its value to the next block. Afterwards the main process (0x11A035D2) scales
the effect buffer by the Space dry ramp's value (`vecsmlt` by obj+0x1BF8) and adds `out` to it
(saturating), then runs the global resonant filter (`chain-lowpass.md`).

**Send/return split (for Task 15).** Send: the effect signal after the global pitch modulation
and, when obj+0xFE6 = 0, the band filter obj+0x173C — i.e. `*(obj+0xFD4)` at the call. Return:
`out` above, added to the effect signal × `space_dry.value`. The reverb never writes the effect
buffer itself. The port's `Reverb::process(l, r, feedback, input_gain, output_gain, level)`
returns `out`; the caller supplies `GainBlock::reverb_send`, `reverb_params[0].value`,
`reverb_params[1].value` and `GainBlock::space_reverb`.

### 2.2 Diffuser (FUN_11A06C08), one sample

Struct D: +0x00 write index, +0x08 delay, +0x0C/+0x10 last `v·(-g)` (L/R), +0x14/+0x18 last
`d·g`, +0x44 gain `g`. Line: 512 words L, then 512 R.

```
k = write - delay;  k += 512 if k < 0, k -= 512 if k >= 512   (once)
dL = lineL[k];  dR = lineR[k]
D.back = (dL*g, dR*g);  vL = sat(dL*g + xL);  vR = sat(dR*g + xR)
write = (write + 1) & 0x1FF   (sign-extended if the sum is negative: C's %)
lineL[write] = vL;  lineR[write] = vR          (written after the increment)
D.fwd = (vL*(-g), vR*(-g))   (-g wraps: 16-bit "R0 = -R0")
yL = sat(dL + vL*(-g));  yR = sat(dR + vR*(-g))
```

An impulse leaves as `-g` at once and `1 - g²` after `delay + 1` samples.

### 2.3 Long all-pass (FUN_11A060C2), one sample

Struct A (0x11C bytes; a general delay type, the other fields belong to its other methods): +0x90
byte (cleared by the reverb on the first instance), +0xB0 gain `g`, +0xD4 / +0xEC the last resize's
step fields, +0xFC/+0x100 current delays L/R, +0x108/+0x10C new delays, +0x114 write index,
+0x118 cross-fade `x`. Rings of 0x7FFF words (in regions of 0x8000), L and R separate. `g`, `-g`
and the new delays are loaded once per block.

```
dL = lineL[wrap(write - delayL)];  dR = lineR[wrap(write - delayR)]     (wrap: ±0x7FFF once)
if x < 0x7FFCB924:
    keep = sat(-x + 0x7FFFFFFF);  n = lineL[wrap(write - newL)]
    dL = sat(n*x + dL*keep)
    dR = sat(n*x + dR*keep)         ← the right channel's new tap is read from the LEFT ring
    x = sat(x + 0x10624E)           at the left channel's new delay (firmware bug, kept)
    if x >= 0x7FFCB924: delayL = newL; delayR = newR
bL = dL*g → global 0x119032B4;  bR = dR*g → 0x119032B8
vL = sat(xL + bL);  vR = sat(xR + bR)
yL = sat(dL + vL*(-g));  lineL[write] = vL;  yR = sat(dR + vR*(-g));  lineR[write] = vR
write += 1; if write >= 0x7FFF (unsigned) write = 0
```

So the delay is exactly `delay` samples, and a resize cross-fades the output linearly from the old
taps to the new ones over 2000 samples (42 ms): step 0x10624E = ⌈2³¹/2000⌉ (global 0x11B0087C),
end 0x7FFCB924 = 2³¹ − ⌊2³¹/10000⌋. The globals 0x119032B4/B8 have no other reader; the port
keeps the last instance's last values as `Reverb::allpass_back`.

### 2.4 Resize (FUN_11A0253C, from the instructions 0x11A0253C-0x11A027EE)

`u = size / 1341.0`; for instance i with taps (mL, mR) = (210, 210), (159, 159), (563, 562),
(409, 410): `newL = min(f2i(u·mL), 0x7FFF)`, `newR = min(f2i(u·mR), 0x7FFF)`; `+0x108 = newL`,
`+0x10C = newR`, `+0x118 = 0` (fade restarts), and `+0xEC = |trunc(min(newR·256 − delayR·256,
0x7FFF00) / 10000)|` (first written with the left channel's value, then overwritten),
`+0xD4 = max(+0xEC, 1)`. The division is a multiply by 0x68DB8BAD, `>> 44` and a sign
correction (= C division by 10000; pinned by a unit test). +0xD4/+0xEC are not read by any code
read here. Delays per mode (L; R where it differs): mode 0 (8973): 1405, 1063, 3767 (3760),
2736 (2743); mode 1 (17452): 2732, 2069, 7326 (7313), 5322 (5335); modes 2, 3 (32767): 5131, 3885,
13756 (13732), 9993 (10018) — the last confirmed in the fixture's memory.

### 2.5 Mode change (FUN_11A02B68)

`mode = f2i(m)` → obj+0x22C; reverb pitch modulation `set_depth(depth)`, `set_rate_linear(rate)`;
obj+0x9C (room size, handed to the resize by the next gain block) = `size`; first filter
`set_highpass(highpass_in)`, second `set_highpass(highpass_out)`; byte obj+0xAC = 1 (no reader
found).

### 2.6 Fades (FUN_11A045C4 out, FUN_11A047EA in)

Five floats: obj+0x3C input (top 0.5), +0x40 output (top 1), +0x44 send (top `send_scale`), +0x48
diffusion (top `diffusion`), +0x4C tone (top 1). `m` = MODES[obj+0x22C].

**Fade out (step s).** input = `fr32_to_f(obj+0x1600) − s`, output = `fr32_to_f(obj+0x1608) − s`
(they restart from the smoothers' current values), send = send − s, tone = tone − s; a negative
result (sign set, not NaN, not −0) becomes +0. A starting value that is negative or NaN becomes 0
without the subtraction (for input/output/send: allowed are +0..+inf and −0; for tone only
positive values). The diffusion does not fade out. Then: smoother targets obj+0x1604 =
`f_to_fr32(input)`, +0x160C = `f_to_fr32(output)` (FUN_11A03D36 / FUN_11A03D50); reverb-send target
= `f_to_fr32(send_scale · send)` (FUN_11A01F18); filters (below). If all four are ±0: byte
obj+0x229 = 0.

**Fade in (step s).** `rise(v, top) = v < top ? min'(s + v, top) : top` (the `else` also replaces
a NaN or a value above the top). input = rise(input, 0.5); if `send_scale == send` and tone is
exactly 1.0 and `diffusion_top == diffusion`: output = rise(output, 1); send = rise(send,
send_scale); diffusion = rise(diffusion, diffusion_top); diffusers' gains = `f_to_fr32(0.7 ·
diffusion)` (FUN_11A06D10 ×3); if `send_scale == send`: tone = rise(tone, 1). Then smoother targets
as above, reverb-send target = `f_to_fr32(send)` (unscaled), the four long all-pass gains =
`f_to_fr32(diffusion)`, filters. When input is 0.5, output 1.0, send = send_scale, tone 1.0 and
diffusion = its top: bytes obj+0x228 (`Gains::reverb_ready`) = 1, obj+0x230 = 1, obj+0x22A = 0.

**Filters (both fades):** first filter `set_lowpass(lowpass_in·tone)`, `set_highpass(highpass_in·tone)`;
second `set_lowpass(tone·lowpass_out)`, `set_highpass(highpass_out·tone)`.

### 2.7 Control-layer sequence (FUN_080D70DE, app+0x33C; not ported, for Tasks 12/15)

Space's Shift layer / CC 20 calls FUN_080DC3B2(app, mode): if it differs from app+0x4B1C (and
start-up is over: 0x0800D0F2 = 0 and the sample clock 0x11B00968 > 48000) it stores it, sets
app+0x24C = 1 and FUN_080DBEB4(app, 2) (state 2). State 2 each control tick: fade out at 0.01 while
obj+0x229 is set; once it is clear, FUN_11A02B68(app+0x4B1C), obj+0x230 = 0, a timestamp; 4000
samples later obj+0x22A = 1; 12000 samples after that fade in at 0.1 per tick until obj+0x230,
then state 1 (fade in at 0.05 each tick; state 0: fade out at 0.01). States 3-6 are the
footswitch bypass/engage variants (fade out at 0.05 or app+0x670, fade in at 0.01). In the MOSAIC A
fixture a mode change takes about 1000-1500 blocks (the test waits for it).

### 2.8 Modulation rule (control tick)

With `pos(v)` = sign clear, `bits <= 0x7F800000`, `bits != 0` (a positive number or +inf): if
`pos(reverb depth (obj+0x49C))` and `pos(applied Mod depth (app+0x4B24))`: reverb
`set_depth(0)`. Else, if the applied depth is ±0 and the mode's depth ≠ the reverb's (`f_eq`):
`set_depth(mode depth)`. So turning up the global Mod depth switches the reverb's own modulation
off. Ported as `Reverb::follow_mod_depth(applied, mode)`.

## 3. State (field map) and power-on state

| Field (port) | Offsets | Type | Power-on (constructor FUN_11A03D6A) |
|---|---|---|---|
| `tank` | obj+0xD4C (L), +0xD8C (R) | 2×16 fract32 | 0 |
| `pitch_mod` | obj+0x42C (0x1F4 bytes, `chain-pitch-mod.md` §4); line lines+0x141000 | PitchMod | FUN_11A07DFC, mode 3 (depth 0.65, rate 0.07), then depth 0.5, rate 0.08 |
| `filters[0]`, `[1]` | obj+0x154C, +0x1588 | BandFilter | mode 3's high-passes (0.33, 0.32), then hp 0.33 / lp 0.92 and hp 0.33 / lp 1.0 |
| `diffusers[i]` | obj+0x620 + 0x48·i: write +0x00, delay +0x08, fwd +0x0C/+0x10, back +0x14/+0x18, gain +0x44; line lines+0x142000 + 0x1000·i | | delays 347, 113, 37; rest 0 |
| `allpasses[i]` | obj+0x1780 + 0x11C·i: flag byte +0x90, gain +0xB0, resize_step +0xD4, resize_change +0xEC, delay +0xFC/+0x100, next_delay +0x108/+0x10C, write +0x114, xfade +0x118; rings lines + 0x40000·i (L), + 0x20000 (R) | | delays 500/500, rest 0 (so the first blocks fade toward delay 0 until the first resize) |
| `allpass_back` | 0x119032B4, 0x119032B8 | 2 fract32 | 0 |
| `fades` | obj+0x3C..+0x4C | 5 f32 | 0 |
| `mode_set` | byte obj+0xAC | flag | 1 (set by the mode change) |
| `fading_out`, `fade_in_pending` | bytes obj+0x229, +0x22A | flags | 0 |
| `faded_in` | byte obj+0x230 | flag | 0 |
| output (not state) | obj+0xBCC (L), +0xC0C (R) | 2×16 fract32 | — |

Owned by `Gains` (chain-gains.md) but written by the reverb's setters: obj+0x22C (mode), +0x9C
(room size), +0x228 (`reverb_ready`), the smoother targets +0x1604/+0x160C and the reverb-send
target +0x18; the setters take `&mut Gains`.

Delay memory used: lines+0x000000..+0x100000 (rings), +0x141000 (pitch modulation),
+0x142000..+0x145000 (diffusers); +0x140000 is the global pitch modulation's. The port allocates
all of it in `Reverb::new()` (about 1 MB); nothing reallocates (the resize only moves taps within
the fixed 0x7FFF-word rings).

## 4. Constants

| Name (port) | Value | Where read |
|---|---|---|
| `MODES` | table below | constructor FUN_11A03D6A writes 0x8C000054..0x8C0000F3 (word stores; the region is zero in the ELF image) |
| `DIFFUSER_DELAYS` | 347, 113, 37 | FUN_11A03D6A → FUN_11A06CEA(0x15B / 0x71 / 0x25) |
| diffusion scale | 0.7 (0x3F333333) | FUN_11A047EA 0x11A04900 |
| `XFADE_STEP` | 0x10624E | global 0x11B0087C, read by FUN_11A060C2 0x11A06180 |
| `XFADE_DONE` | 0x7FFCB924 | FUN_11A060C2 0x11A060EE |
| size unit | 1341.0 (0x44A7A000) | FUN_11A0253C 0x11A02548 |
| `ALLPASS_TAPS` | 210, 159, 563/562, 409/410 (0x43520000, 0x431F0000, 0x440CC000/0x440C8000, 0x43CC8000/0x43CD0000) | FUN_11A0253C 0x11A02558, 0x11A025C0, 0x11A02608, 0x11A02744, 0x11A02660, 0x11A02778 |
| resize divisor | 10000 (0x68DB8BAD, >> 44) | FUN_11A0253C 0x11A0259E |

Mode records (10 words each; every value is the binary32 nearest the decimal; the 10th word, 1/0/1/1,
has no reader in the code read and is not ported):

| Mode | depth | rate | size | send_scale | diffusion | hp_in | lp_in | hp_out | lp_out |
|---|---|---|---|---|---|---|---|---|---|
| 0 Bright Room | 0.02 | 0.07 | 8973 | 0.21 | 0.46 | 0.28 | 0.87 | 0.32 | 0.90 |
| 1 Dark Medium | 0.02 | 0.07 | 17452 | 0.5 | 0.5 | 0.33 | 0.56 | 0.33 | 0.86 |
| 2 Large Hall | 0 | 0.07 | 32767 | 0.24 | 0.7 | 0.33 | 0.90 | 0.33 | 0.84 |
| 3 Ambient | 0.65 | 0.07 | 32767 | 0.6 | 0.7 | 0.33 | 0.92 | 0.32 | 0.97 |

Mode 2's depth word is not written by the constructor (zero memory). `Gains`'s
`REVERB_SEND_SCALE` is this table's `send_scale` column.

## 5. How Space and the mode reach the reverb

- **Space** (CC 12, knob 5): the Space law (chain-gains.md §4) sets the reverb-send target to
  `min(q/0.3, 1) · send_scale[mode]` when `reverb_ready`, and the Space reverb / dry targets; the
  gain block ramps them into obj+0x1C7C (the loop's feedback) and obj+0x1BFC (the output level).
  So Space raises the decay (up to q = 0.3) and the reverb's level (up to q = 0.5), then lowers the
  dry signal around it.
- **Mode** (CC 20 or Shift+Space): `clamp(f2i(4x), 0, 3)` → the control-layer sequence (§2.7):
  fade out (input, output, feedback and tone to 0), FUN_11A02B68 (modulation, room size,
  high-passes), the gain block's resize (2000-sample cross-fade of the long all-passes), fade in
  (diffusion, feedback, tone, then output). There is **no continuous time control**: the reverb
  has four fixed modes, so the port has no `set_time`.

## 6. Proof

`cargo test -p mc-diff --release --test reverb` (fixture `mosaic-a`, which starts in mode 2), 7 tests:

- `reverb_matches_firmware_across_modes_and_space`: Space CC 12 ∈ {64, 127} × reverb mode CC 20 ∈
  {0, 40, 80, 127} (modes 0, 1, 2, 3) through MIDI. For each: 2 blocks right after the CCs (fade
  out), 3 right after the mode change and resize (cross-fading, asserted early in the fade), for
  each of the 6 resizing changes 4 blocks spanning the end of the cross-fade (every long all-pass
  switches to its new delays inside a checked call: 24 switches asserted), 3 once the fade-in has
  completed; then 2 blocks with full-scale words. Noise is written into the
  effect buffer at each call. 90 captured calls of FUN_11A02C94 (each 16 samples of 3 diffusers,
  4 long all-passes, 2 filters, the pitch modulation): output, every decoded field, all 1.3 MB of
  delay memory and every other byte of the audio object compared before/after, bit-exact. Coverage
  asserted: all 90 with non-zero output, 36 cross-fading, 54 with the modulation running, 24
  cross-fade ends (each switching both channels to the new delays, checked against the firmware).
- `mode_table_matches_firmware`: `MODES` against the table at 0x8C000054.
- `set_mode_matches_firmware`: FUN_11A02B68 for 0, 1, 2, 3 and fractional floats.
- `resize_matches_firmware`: FUN_11A0253C for sizes `x · 32767` over the 128 CC values plus 0.25,
  0.5, 0.75, the mode sizes, 0, 1, 1341, 40000, 1e9, from pseudo-random current delays.
- `fades_match_firmware`: for each mode and three step pairs, fade out from the settled state to
  zero and back in to completion (smoothers following their targets in between); then single
  steps from odd positions (±0, negative, NaN, ±inf, above the top) with odd steps (0, negative,
  2, NaN). Reverb, gains fields and every other object byte compared after each call.
- `mod_depth_rule_matches_firmware`: the control tick's rule run in place (PC 0x080DEE34 →
  0x080DEE86, P5 = app, [FP+0x10] = obj) over 11 × 11 depth pairs × 4 modes.
- `new_matches_constructor`: FUN_11A03D6A on a zeroed object leaves `Reverb::new()`.

Non-vacuity (mutations, each made the named test fail): right channel's new tap from the right
ring; diffuser written before the index increment; output not doubled; `allpass_back` from the
first instance; feedback not per sample; resize field from the left channel; fade-in output
ungated; fade-out tone accepting −0; both channels switched to the left new delay
(`[next[0], next[0]]`) at the cross-fade end; the switch one sample late; modulation rule treating negatives as positive; constructor
low-pass 0.97 instead of 1.0.

## 7. Open points

1. FUN_11A043B4 (a fixed-step fade-in variant) has no caller; not ported.
2. The resize's +0xD4/+0xEC fields and the long all-pass's other fields (+0x00..+0x8C, +0x98,
   +0x9C, +0x104, +0x110) belong to methods the reverb does not call; their readers were not
   looked for beyond this code.
3. The right channel's cross-fade reads the left ring (§2.3): kept as the firmware does it; during
   a 42 ms fade after each mode change the right channel's new tap duplicates the left's.
4. Delays from a negative or NaN room size are not reachable (the sizes are the table's); the port
   assumes delays within 0..=0x7FFF (Rust indexing would panic outside).
5. The control-layer sequence (§2.7) and the trails variant of the footswitch fades are for the
   control-layer tasks.

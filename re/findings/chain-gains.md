# Gains, Mix/Space laws and the knob layer (Plan 3 Task 6)

Ports: `crates/mc-dsp/src/chain/gains.rs` (`Ramp`, `Smoother`, `approach`, `Gains`, `GainBlock`)
and `crates/mc-dsp/src/control/knobs.rs` (`KnobLayer`, `KnobTargets`, the curves). Proof:
`crates/mc-diff/tests/gains.rs`, `crates/mc-diff/tests/knobs.rs`. Decoder: `decode_gains` in
`crates/mc-diff/src/decode.rs`. Background: `controls.md` (knob table), `chain-input.md` §5 (dry
gain), `audio-io.md` §5 (bypass state), `voice_engine.md` § Main block process.

obj = the audio object 0x08004780; app = the application object 0x0800CDBC. Float operations are
the ROM soft-float routines (IEEE binary32, `rom-routines.md`); note that 0x040217D0 is `f_ge`
(`a >= b`), which Ghidra names `f_gt`.

## 1. Where it is

| What | Function | Called from |
|---|---|---|
| gain-ramp update | FUN_11A027F0(obj) | main process FUN_11A02F48, once per block, after the module housekeeping and FUN_11A01C2E/FUN_11A01C4A, before the input stage |
| mute fade | inline, FUN_11A02F48 0x11A02F6A-0x11A02F8C and 0x11A03CA0-0x11A03D1E | first thing in the main process |
| glides | FUN_11A01E2A (dry), FUN_11A01E56 (wet) | the Mix law |
| Mix law | FUN_11A01E82(obj, m) | Mix knob, FUN_11A02C18, FUN_080DE74E |
| Space law | FUN_11A01F4A(obj, q) | Space knob |
| effect volume | FUN_11A02C18(obj, v) | FUN_080DB5EA (Shift+Mix, CC 16) |
| loop level | FUN_11A0179A(obj, v) | Loop Level knob |
| reverb send | FUN_11A01F18(obj, v) | Space law; the reverb's mode fades FUN_11A043B4 / FUN_11A045C4 / FUN_11A047EA |
| effect send | FUN_11A02C6A(obj, v) (obj+0xC8) | no direct caller found |
| ramp setters | FUN_11A01A90 (obj+0x180/+0x184), FUN_11A01AA4 (+0x174/+0x178), FUN_11A01AC8 (+0x128/+0x12C): `(obj, target, step)` | footswitch FUN_080DBEEC / FUN_080DC198, preset change, mute |
| engage / bypass | FUN_11A01BCE / FUN_11A01BA2 | FUN_080DBEEC / FUN_080DC198 (CC 102) |
| mute | FUN_11A02450(obj, on) | control-layer code, e.g. FUN_080DA4E8, FUN_080D88F2, FUN_11A024A8 |
| reverb smoother targets | FUN_11A03D36 (+0x1604), FUN_11A03D50 (+0x160C) | reverb mode fades |
| knob entry | FUN_080D9900(app, raw, knob) → FUN_080D5BAE → mode slot +0x20 = FUN_080DF7BE(id, raw, x) | MIDI CC 5-13 (FUN_080DE076); the pot scan FUN_080D8F94 calls FUN_080D5BAE the same way |

## 2. Primitives

**Ramp** (every linear gain): value `x`, target `t`, step `s`, per tick

```
x < t: x = min(t, sat(x + s))
x > t: x = max(t, sat(x - s))
```

The firmware writes this three ways (a single `if/else`; two sequential `if`s; a pre-loop step
plus a 15-pass loop for the loop level); all are this formula. **Glide** (FUN_11A01E2A /
FUN_11A01E56): `t = f_to_fr32(v)`, `s = |sat(t - x)| >> 8` (`ABS` saturates: `|0x80000000|` is
0x7FFFFFFF, pinned by `glide_abs_matches_emulator_at_most_negative_difference`), so the ramp
arrives in 256 samples.

**Approach** (FUN_11A01AEC stores, FUN_11A01B46 returns), rate `r = f_to_fr32(rate)`:

```
sat(x - r) < t : x = t                         (from below, or within r above: snap)
x < t          : x = min(t, sat(x + x*r))      (only reachable through saturation)
x > t          : x = max(t, x * sat(-r + 0x7FFFFFFF))
```

Multiplies are the `(T)` fractional multiply (`mul_fr_t`). So approaching from above is
exponential, `x (1 - r)` per step; approaching from below is a jump.

Constants:

| Name | Value | Where read |
|---|---|---|
| `STEP_SLOW` | 0x3254E = trunc(9.6e-5 · 2^31) | FUN_11A027F0 0x11A0282A (and its negation 0x11A02832) |
| `STEP_FAST` | 0x51EB85 = trunc(0.0025 · 2^31) | FUN_11A027F0 0x11A02994; FUN_11A02450; the footswitch handlers |
| `DRY_STEP` | 89 478 = f_to_fr32(0x382EC33E = 4.1666666e-5) | FUN_11A027F0 0x11A029F6 (converted every block) |
| `SMOOTH_RATE` | 0x20C49B = f_to_fr32(0x3A83126F = 0.001) | FUN_11A027F0 0x11A0286A; mute fade 0x11A03CA8 |
| `RELAY_FADE_RATE` | 0x1F7510 = f_to_fr32(0x3A7BA882 = 0.00096) | FUN_11A027F0 0x11A02AB2 |
| `MUTE_FLOOR` | 0xD6 | word 0x11902B88 (written once at start-up), read at 0x11A03CF8 |
| `REVERB_SEND_SCALE` | 0.21, 0.5, 0.24, 0.6 | word 3 of each 10-word mode record at 0x8C000054 + 40·mode, written by the constructor FUN_11A03D6A |

## 3. State (field map) and power-on state

Power-on is what the constructor FUN_11A03D6A leaves; the object is all zero in the firmware
image, so fields it does not write are 0 (`new_matches_constructor` zeroes the object, runs the
constructor and compares with `Gains::new()`).

| Field | Offsets (value / target / step; buffer) | Type | Power-on |
|---|---|---|---|
| `wet_scale` | +0x00 | f32 | 1.0 |
| `dry_scale` | +0x04 | f32 | 1.0 |
| `mix` (Mix law input) | +0x10 | f32 | 0.0 |
| `reverb_send` | +0x14 / +0x18 / STEP_SLOW; +0x1C7C | fract32 | 0 / 0 |
| `mute_request`, `muted` | +0x90, +0x91 | bytes | 0, 0 |
| `mute` | +0x94 | fract32 | 0 |
| `reverb_size_applied`, `reverb_size` | +0x98, +0x9C | f32 | 0.0, 32767.0 (mode 3's record) |
| `effect_send` | +0xC4 / +0xC8 / STEP_SLOW (1 tick per block) | fract32 | unity / unity |
| `fx_out` | +0x124 / +0x128 / +0x12C; +0x130 | fract32 | 0 / 0 / STEP_FAST |
| `engine_out` | +0x170 / +0x174 / +0x178 | fract32 | 0 / 0 / STEP_FAST |
| `engine_in` | +0x17C / +0x180 / +0x184 | fract32 | 0 / 0 / 0 |
| `wet` | +0x18C / +0x190 / +0x194; +0x198 | fract32 | 0 / f_to_fr32(0.999) / that >> 8 |
| `dry` | +0x1D8 / +0x21C / +0x220; +0x1DC | fract32 | 0 / 0 / 0 |
| `reverb_ready` | +0x228 | byte | 0 |
| `reverb_mode` | +0x22C | word 0..3 | 3 |
| `relay_pending` | +0x10ED | byte | 0 |
| `engaged_out`, `engaged` | +0x10F4, +0x10F5 | bytes | 0, 0 |
| `relay_fade_state` | +0x10F8 | word: 0 rising, 1 falling, 2 up, 3 down | 0 |
| `relay_fade` | +0x10FC | fract32 | 0 |
| `bypass_mode` | +0x1100 | word | 1 |
| `loop_level` | +0x1144 / +0x1148 / STEP_FAST; +0x114C | fract32 | 0 / 0 |
| `space` | +0x118C | f32 | 0.0 |
| `reverb_params[0]`, `[1]` | +0x1600 / +0x1604, +0x1608 / +0x160C | fract32 | 0 |
| `space_reverb` | +0x1BF4 / +0x1CBC / STEP_SLOW; +0x1BFC | fract32 | 0 / 0 |
| `space_dry` | +0x1BF8 / +0x1CC0 / STEP_SLOW; +0x1C3C | fract32 | 0 / 0 |

`dry.step` (+0x220) is what the Mix law stores; FUN_11A027F0 never reads it (it ramps the dry gain
at `DRY_STEP`). The fixed-step ramps keep their step in the code, not in the object; the decoder
fills it in.

## 4. Setters

- **Mix law** FUN_11A01E82(m): `m2 = 2·m`; `obj+0x10 = m`; if `m >= 0.5`: wet glides to
  `f_to_fr32(((1 - m2) + 1) · wet_scale)`, dry to `f_to_fr32(dry_scale)`; else dry glides to
  `f_to_fr32(m2 · dry_scale)`, wet to `f_to_fr32(wet_scale)`. Both full at the centre.
- **Effect volume** FUN_11A02C18(v): `wet_scale = (0.875 v) / 1.0 + 0.125`, then the Mix law with
  the stored `m`.
- **Space law** FUN_11A01F4A(q): `space = (q < 0.01) ? 0 : q`; `send = (q < 0.3) ? q / 0.3 : 1`
  (from `q`, not the gated value); if `reverb_ready`: reverb-send target =
  `f_to_fr32(send · REVERB_SEND_SCALE[mode])`. Then with `s = space`, `s2 = s · 2`: if `s >= 0.5`:
  `space_dry.target = f_to_fr32((1 - s2) + 1)`, `space_reverb.target = unity`; else
  `space_reverb.target = f_to_fr32(s2)`, `space_dry.target = unity` (targets only, no step).
- **Loop level** FUN_11A0179A(v), **reverb send** FUN_11A01F18(v), **effect send**
  FUN_11A02C6A(v): target = `f_to_fr32(v)`.
- **Engage** FUN_11A01BCE: +0x10ED = +0x10F4 = +0x10F5 = 1. **Bypass** FUN_11A01BA2: +0x10F4 =
  +0x10F5 = 0, +0x10ED = 1. Both also call FUN_080C96A6(0x0800418C, …) (outside the audio object).
  The footswitch handlers then set `engine_in`, `engine_out`, `fx_out` to unity (engage, only once
  the sample clock is past 48 000) or to 0 (bypass), step STEP_FAST. `Gains::set_engaged` is the
  flags plus these three ramps.
- **Mute** FUN_11A02450(on): +0x90 = on; on → `fx_out` to 0 at STEP_FAST, `mute = unity`; off and
  engaged → `mute = 0`, `fx_out` to unity at STEP_FAST; off and bypassed → `fx_out` to 0,
  `mute = unity`. (The decompiler drops the object argument of FUN_11A01AC8 here; read from the
  instructions 0x11A02450-0x11A024A6.)
- **Reverb mode** (+0x22C) is written by the reverb's mode change FUN_11A02B68 (Task 9); the Space
  law only reads it. `Gains::set_reverb_mode` stores it.

## 5. The block (FUN_11A027F0)

1. If `reverb_size != reverb_size_applied` (`f_eq`): store it and call FUN_11A0253C(obj, size) (the
   reverb's resize, Task 9; Ghidra cannot decode its body). The port returns it as
   `GainBlock::reverb_resize`; the reverb state it touches is disjoint from the gains.
2. 16 samples: `reverb_send` tick → +0x1C7C[i]; both `reverb_params` approach their targets at
   SMOOTH_RATE; `space_reverb` tick → +0x1BFC[i]; `space_dry` tick → +0x1C3C[i].
3. `effect_send`: one tick per block.
4. `fx_out`: 16 ticks → +0x130; `engine_out`, `engine_in`: 16 ticks each, no buffer.
5. `loop_level`: 16 ticks → +0x114C (see §8 for the emulator fault this exposed).
6. Relay fade: state 0 → approach unity at RELAY_FADE_RATE (a jump, §2); at `>= 0x7FFFFFFE` set
   unity, state 2. Then state 1 → approach 0; at `<= 0` set 0, state 3. FUN_11A01C4A (relay
   sequencing, run by the main process before this) sets the states. No reader of +0x10FC was
   found in the main process.
7. 16 samples: `wet` tick → +0x198[i]; dry → +0x1DC[i]: engaged → ramp to its target at
   DRY_STEP; bypassed → `+DRY_STEP` (saturating) while below unity, unless `bypass_mode == 1`
   (true bypass: held).
8. The word 0x11902F9C is incremented (a block counter outside the object; not ported).

**Mute fade** (main process start), if `muted != mute_request`: requested and not muted →
`mute = approach(mute, 0, SMOOTH_RATE)`; at `<= MUTE_FLOOR`: `mute = 0`, `muted = 1`,
FUN_11A04F6E(1) (stores 1 at 0x11902FE4). Not requested and muted → `approach(mute, unity)` (a
jump); at `>= 0x7FFFFFFE`: `muted = 0`, FUN_11A04F6E(0). `Gains::mute_step` returns the notice.

## 6. How the main process applies the gains (for Task 15)

Read from the decompile and instructions; ported by Task 15.

- Effect input: `in (obj+0xF54/+0xF94) × ((fx_out.value × engine_in.value) × effect_send.value)`
  (two `(T)` multiplies of the post-block scalars) → obj+0xE4C/+0xE8C (vecsmlt).
- Grain engine output × `engine_out.value` in place (vecsmlt).
- Reverb FUN_11A02C94 gets `reverb_params[0..2].value`, `space_reverb.value` and reads the
  +0x1C7C and +0x1BFC buffers itself; afterwards the effect signal × `space_dry.value` (vecsmlt)
  plus the reverb output.
- Wet: `((x << 1) × wet[i]) >> 31` clamped to `±obj+0xD0` → obj+0x106C/+0x10AC.
- Dry into the looper path: `vecvmlt(in obj+0x9CC/+0xA0C, dry[])` → obj+0xFEC/+0x102C, plus wet.
- Looper playback × `loop_level[i]` is added to the wet (post-FX looper, obj+0xFE1).
- Wet plus loop × `fx_out[]` (vecvmlt in place).
- Output: `in × dry.value (T) + (wet + loop)`, clamped.
- While `muted != mute_request`: both outputs and both inputs × `mute` (vecsmlt). While `muted`
  the main process zeroes its buffers and returns after FUN_11A027F0.

Not modelled here: the footswitch handlers' trails variant (DAT_0800588C == 1: `engine_out` falls
at a rate from app+0x670, `fx_out` at `f_to_fr32(app+0x670)`, and the reverb fade FUN_11A045C4),
their 48 000-sample guard, the relay sequencing FUN_11A01C2E/FUN_11A01C4A and FUN_11A01BFA
(+0x1100), and FUN_080C96A6.

## 7. The knob layer

**Entry.** FUN_080D9900(app, raw, knob) stores `raw` at knob+0x2 (and +0x24; the previous one at
+0x4 when +0x30 is clear), `x = i2f(raw) / 127.0` at knob+0x8, the clock at +0x28, sets +0x30;
if knob+0x11 == 1 it runs the zone function FUN_080D64AC; then calls FUN_080DF7BE(id, raw or
zone, x) through the mode table. FUN_080DF7BE takes the **primary** layer when the shift byte
app+0x320 is 0 and the **Shift** layer otherwise. The Shift functions read knob+0xC, which only
the pot scan FUN_080D8F94 writes (`raw10 / 1023` in Shift mode, else to +0x8); a MIDI CC while
Shift is held reuses a stale +0xC. In the plugin each Shift control has its own parameter, so the
port feeds it as `x` directly.

**Plugin values.** `ControlState` fields are used as `x` (they equal the firmware's `x` for
`CC/127`). Shape's zones need the raw value: `round(127 x)`. Subdivision and reverb mode are enums
in the plugin and pass through as indices; their knob curves are separate functions.

**Curves.** `clamp` is the firmware's inline test: negative (sign set, at or below −inf, not −0)
→ 0, then `1 < v` → 1; NaN and −0 pass through. `curve(x) = clamp(1.2 x − 0.1)` (FUN_080DF7BE
cases 5/6/7 and Shift 4).

| id | Knob (struct pointer) | Primary | Shift |
|---|---|---|---|
| 0 | Activity (0x080040FC) | none; `x` read by the preset step callbacks | none |
| 1 | Shape (0x08004110) | knob+0x11 = 1; zone (below) → FUN_080D7C30: app+0x60 = [0, 3, 2, 1][zone] → FUN_080BC2AC(engine) | Mod rate FUN_080DB556: app+0x4B28 = app+0x4770 = clamp(x); FUN_11A07B4A(0x080049B8, 2, x) |
| 2 | Filter (0x08004108) | cutoff FUN_080DB20C: `0.5 >= x` ? `0.74·x/0.5` : `(x−0.5)·0.26/0.5 + 0.74` → app+0x4760 | Resonance FUN_080DB4D0: `r = 0.9 x`, clamp to [0, 0.9] → app+0x4B20, app+0x4784; FUN_11A077FE(0x08005910, r) |
| 3 | Time (0x08004100) | subdivision mode (app+0x254 = 0): zone → `min(zone, 5)`; if it differs from app+0x302 (or knob+0x10): FUN_080DA472 (app+0x302 = it, app+0x304 = period multiplier 4, 2, 1, 0.5, 0.25, 0.125; clock). Tempo mode: tap tempo from the knob (Task 13) | Looper speed → FUN_080D8070 (below) |
| 4 | Repeats (0x08004104) | none; `x` read by the preset step callbacks | Mod depth FUN_080D55AA: app+0x476C = curve(x) |
| 5 | Space (0x08004114) | `q = min(f2i(31·curve(x) + 0.5), 31) · 0.03125` → Space law | reverb mode `clamp(f2i(4x), 0, 3)` → FUN_080DC3B2(app, mode as float): app+0x4B1C (the change itself runs later, Task 9) |
| 6 | Mix (0x0800410C) | Mix law with `m = 1 − curve(x)` | Effect volume FUN_080DB5EA: app+0x4B34 = app+0x477C = clamp(x) → FUN_11A02C18 |
| 7 | Loop Level (0x08004118) | FUN_11A0179A(curve(x)) | Loop fade FUN_080D7F0A: app+0x4788 = x; looper fade setters on 0x0800C480 by fade shape (Plan 6) |

**Zones** (FUN_080D64AC). The zone is the number of thresholds below `raw` (Shape: 20, 62, 99;
Time in subdivision mode: 17, 43, 78, 98, 118 at 0x11900FE8 / 0x11901080). The knob takes it
(knob+0x1C) unless `thr[zone] − 4 <= raw <= thr[zone] + 4`, which with `raw <= thr[zone]` means
the top five values of each zone keep the previous zone; the top zone always changes (the word
after each table is 0x7270 / 6, out of reach). CC 5 sends the raw values 8, 32, 56, 88, 105, 126.

**Looper speed** (Shift+Time; plain curve, the looper is Plan 6). If the looper flags
0x0800C7AE/AF are set: 123.0 (a stop request; not modelled). Subdivision mode (`stepped`):
`[0.25, 0.5, 1, 2, 4][min(f2i(4x + 0.5), 4)]` (FUN_080E2B04(5, x)). Tempo mode: `x < 0.5`:
`0.05 < x` ? `(x − 0.05)·0.75/0.45 + 0.25` : 0.25; else `0.5 < x < 0.65`: 1.0; else `x >= 0.65`:
`x < 0.85` ? `(x − 0.65)·3.0/0x3E4CCCD0 + 1.0` : 4.0 (the divisor is 0.20000005); `x == 0.5`
leaves the speed unchanged. FUN_080D8070 stores it in app+0x4798 when `0 < s <= 8`.

**MIDI-only differences** (the CC handler calls some functions directly): CC 19 (mod depth) passes
`x` to FUN_080D55AA without the curve; CC 17/18 are the looper speed curve / table
(`controls.md`). The port follows the knobs.

`KnobLayer::apply(c, prev, out)` recomputes the targets of the controls that changed and marks
them in `out.changed`; `KnobTargets::drive_gains` calls the gain setters for those (the setters
restart glides, so they must not run every block).

## 8. Emulator fault found and fixed

The loop-level ramp (FUN_11A027F0 0x11A029C0-0x11A029DE) is a 15-pass hardware loop whose bottom
is `IF CC R0 = R7`. bfin-emu's SLEIGH skipped a false conditional move with `goto inst_next`,
which also skipped the loop-back: the loop ran once whenever the ramp rose or was settled, left
+0x1144 unchanged (the ramp never rose), wrote only 2 of the 16 buffer words and stored the ramp
value at +0x110C (`[P1 - 0x48]` with P1 two words short). Fixed in
`crates/bfin-emu/sleigh/bfin_16.sinc`; details and the other affected loops in
`emulator-selfcheck.md` §5. The port follows the hardware semantics, and the tests run on the
fixed emulator.

## 9. Proof

`cargo test -p mc-diff --release --test gains` (fixture `mosaic-a`):

- `gain_ramp_update_matches_firmware`: 88 captured calls of FUN_11A027F0 (8 settled, then 5 rounds
  of 16 after moving the gains through the firmware setters: Mix to wet / centre / dry, Space up,
  down and gated, effect volume, loop level up and down, reverb send, effect send, the smoother
  targets, bypass with `bypass_mode = 0` and the relay fade falling, engage with it rising,
  extreme steps and negative targets). All 7 buffers and the whole decoded after-state bit-exact.
- `mute_fade_matches_firmware`: the main process 0x11A02F48-0x11A02F8E over 40 blocks: muting
  from unity, reaching the floor (notice), unmuting (notice).
- Setter sweeps by `Machine::call` (all 128 CC values plus 0.25/0.5/0.75 and out-of-range values):
  `mix_law_matches_firmware` (3 scale settings, ramps moved off target, NaN), `glide_setters…`,
  `space_law_matches_firmware` (ready 0/1 × 4 modes), `value_setters…`,
  `engage_and_mute_match_firmware`, `new_matches_constructor`,
  `glide_abs_matches_emulator_at_most_negative_difference`.

`cargo test -p mc-diff --release --test knobs`:

- `knob_layer_matches_firmware`: every knob id 0-7, primary layer, then Shift layer in time mode
  0 and 1, raw 0..127 up then down (6 144 FUN_080D9900 calls on one machine, mirrored in Rust):
  every app/knob/audio-object field listed in §7 bit-exact, including the zone holds and the
  gains after the Mix/Space/loop-level/effect-volume setters.
- `looper_speed_matches_firmware_at_break_points`, `subdivision_cc_values_select_each_subdivision`.

## 10. Open points

1. The relay fade value (+0x10FC) has no reader in the main process; who uses it is not known.
2. FUN_11A0253C (reverb resize) is not readable in the Ghidra export; read from the instructions in `chain-reverb.md` §2.4 (Task 9).
3. The 0x080F… loops ending in a conditional move (§8) were not examined.
4. The trails bypass variant and the relay sequencing (§6) are for Task 15 / a later plan.

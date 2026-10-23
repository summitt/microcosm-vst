# Grain voice: random generator, trigger and window shapes (Plan 3 Task 10)

Clean-room spec for `crates/mc-dsp/src/voice/{rng,window,voice}.rs`. Proven bit-exact against the
emulator by `crates/mc-diff/tests/voice_trigger.rs` (§7). Sources: `re/tools/fn.sh` decompiles and
`asm.tsv` / `ghq.sh range` instruction listings of the functions named below; where Ghidra's C and
the instructions disagree the instructions win (noted).

## 1. Random generator

### Generator — FUN_080F3B94 (`rand()`)

State (L2, part of the image, all zero at power-on):

| Address | Meaning | Type |
|---|---|---|
| 0x080FA710 | LCG state `x` | u32 |
| 0x080FA714 | last table entry returned (unmasked) | u32 |
| 0x080FA718..0x080FA797 | shuffle table, 32 entries | u32[32] |
| 0x080FA798 | ready flag (table seeded) | u8 |

Step: `x = 0x19660D * x + 0x3C6EF35F (mod 2^32)` (1664525, 1013904223: Numerical Recipes'
`ranqd1`).

First call (ready = 0): 8 steps discarded, then 32 steps fill the table in order, ready = 1,
last = table[31]. Every call: `i = last & 31`, step, `last = table[i]`, `table[i] = x`, return
`last & 0x3FFFFFFF` (30 bits). (A Bays-Durham shuffle.) Nothing else writes the state (xrefs of
0x080FA710..0x080FA798 are all inside FUN_080F3B94), so there is no seeding: the sequence starts
from 0 at every power-on and is shared by every caller in order.

### Range helper — FUN_080E2D58(lo, hi)

`f2i(i2f(lo) + i2f(hi - lo + 1) * (i2f(rand()) / 2^30))`, single-precision soft float (ROM
`i2f` 0x04021854, `f_div` 0x040219E4 by 0x4E800000 = 2^30, `f_mul` 0x04021AC0, `f_add`
0x040218E2, `f2i` 0x04020FD8). `hi - lo` wraps as int32. Result is nominally `lo..=hi`; float
rounding can give `hi + 1` for draws just below 2^30, and `hi < lo` gives values down to `hi`.
Callers store the result as a word or a byte.

### Callers (every use of the generator)

Direct callers of FUN_080F3B94: FUN_080E2D58 (the range helper) and FUN_080B8ADE (voice pan
mode 0: `rand() % 100 / 100`).

Callers of FUN_080E2D58 (call sites per function; **bold** = on the audio path, inside the
grain engine's process):

| Function | Sites | Role |
|---|---|---|
| **FUN_080B8C68** | 5 | voice trigger (§2): random length, ranged length, random lag, interval modes 3 and 6 |
| **FUN_080B875E** | 1 | tempo-synced length division, called from the trigger |
| **FUN_080BA72C** | 1 | engine process: onset mode 2, random slot `rand(0, voice+0x330)` (Task 12) |
| FUN_080B8784 | 1 | interval-maximum setter, mode 6 `rand(4, 6)` |
| FUN_080BD832, FUN_080BE45E, FUN_080BE7B2, FUN_080BE992, FUN_080BEB80, FUN_080BF2FE, FUN_080C0F58, FUN_080C3C26 | 6, 2, 1, 1, 3, 21, 1, 9 | engine-level preset helpers (control layer) |
| FUN_080CAC9A, FUN_080CC0D4, FUN_080CC380, FUN_080CC808, FUN_080CE570, FUN_080CEE10, FUN_080CFE98 | 7, 1, 10, 4, 1, 2, 13 | preset step callbacks in L2 (ARP, …, FUN_080CFE98 MOSAIC/HAZE family) |
| FUN_8C0000F4, FUN_8C04247E, FUN_8C04624E, FUN_8C046C7A, FUN_8C0479AA, FUN_8C04DEF2, FUN_8C04E736, FUN_8C050456, FUN_8C051C12, FUN_8C05322A | 4, 19, 6, 8, 6, 1, 1, 1, 3, 2 | preset step code in DDR |

The control-layer callers draw between audio blocks, so the generator's state at a trigger
depends on the preset's step code too: the engine (Task 12) owns one generator and every port
that draws must use it in the firmware's order. Ported here: the generator, the range helper and
the draws of the trigger and its helpers. Not ported: every other caller.

## 2. Trigger — FUN_080B8C68(voice, write_pos, restart)

Called only by the render FUN_080B93DC: at 0x080B9FCC with `restart = 1` when the voice state
(+0x274) is 0 (a grain was requested), and at 0x080BA278 when a grain ends in trigger mode 0 and
its repeat count exceeds the lag (`restart` = R2 = 1 there too: `voice-render.md` §1). `write_pos` is the
render's second argument (the record buffer's write position). Steps, in order (the order of the
random draws matters):

1. `phase_f` (+0x390) = 0.
2. First-trigger latch: if guard byte 0x11903360 is 0, store the voice index at 0x11903398 and
   set the guard. 0x11903398 is never read (xrefs: this store only): a dead store, **not
   modelled**; the guard is already set in every fixture.
3. If `len_req` (+0x184) or `len` (+0x138) > 0x180000 (unsigned): both = 12000.
4. `releasing` (+0x434) = 0, `crush_count` (+0x178) = 0.
5. Length draws, each only when `hold` (+0x1DC) == 0:
   - `random_len` (+0x1F8) == 1: `len_req = rand(1200, f2i(engine+0x1A0))`;
   - `random_len_range` (+0x34E) == 1: `len_req = rand(len_min +0x350, len_max +0x354)`;
   - `sync_len` (+0x1F9) == 1 (FUN_080B875E → FUN_080B8738 → FUN_080B8616):
     `div = rand(+0x194, +0x198) & 0xFF`, `sync_div` (+0x190) = div,
     `x = tempo_length(div)` (FUN_080B7ADE: engine+0x5FDC float[div] if `div < 12` signed, else
     0.0), then the length helper (below).
6. Latch: `dir` (+0x374) = `dir_req` (+0x370); `lag` (+0x1ED) = `lag_req` (+0x1EE); `window`
   (+0x424) = `window_req` (+0x428), or 0 if `no_window` (+0x278) == 1.
7. Speed: `speed` (+0x380) = `speed_req` (+0x37C). If `frac_rate` (+0x4DD) != 0, `speed` = 4.
   Else, for speed 0-3, latch the 9.31 rate (+0x450 word, +0x454 byte) from the table at
   0x11B00C98 (jump table 0x11B00D84): 0 → 1.0, 1 → 2.0, 2 → 4.0, **3 → 0.5** (half speed; the
   earlier "1x alt" label was wrong). Speed 4+ without `frac_rate` keeps the rate.
8. Length floors: speed 2 and `len_req < 0x2580` (9600): double until ≥ 9600; then speed 1 and
   `len_req < 0x12C0` (4800): double until ≥ 4800 (unsigned compares; a zero length never leaves
   the loop in the firmware — the port skips it).
9. `rate_cap` (+0x5B4) = 0x7FFFFFFF if `filter_on` (+0x4DC) == 0. Then, comparing the 40-bit
   rate with 1.0 (0x11B00CB8 / 0x11B00CC0): rate > 1.0 → `rate_cap` = 0x60000000 (global
   0x1190331C); rate < 1.0 → `rate_cap` = rate's low word; equal → unchanged.
10. If `len_req == len`: if `restart`, clear `repeat_count` (+0x1F0), `frac_pos` (+0x154 word,
    +0x158 byte), +0x13C, +0x140. Else (new length): `len = len_req`; clear +0x13C, +0x140,
    `frac_pos`; `fade_long_end` (+0x314) = len − 400, `fade_short_end` (+0x31C) = len − 200
    (wrapping), `half_len` (+0x188) = len >> 1, `fade_long` (+0x310) = 400, `fade_short`
    (+0x318) = 200; if `trigger_mode` (+0x204) == 0, `repeat_count` = 0 if lag = 0, else
    `index − lag` if lag ≤ index, else `index`; `grain_samples` (+0x39C) = 0.
11. `random_lag` (+0x1EC) == 1: `lag = rand(0, lag_req)` (byte store).
12. Interval: `interval` (+0x1C8) = `interval_max` (+0x1CC). Mode `interval_mode` (+0x1D8):
    3 → `rand(300, interval_max)`; 5 → `max(f2u(tempo_length(clock_div +0x1D0)) * clock_mult
    (+0x1D4), 300)` (32-bit wrapping product, signed max); 6 → the same with
    `rand(0, clock_mult)` in place of `clock_mult` (the tempo length is read before the draw);
    other modes keep the maximum.
13. Hold latch: if `hold_req` (+0x1DD) != `hold`, or clock (0x11B00968) < engine+0x1E8
    (unsigned): `hold = hold_req`, `hold_pos` (+0x1E0) = write_pos, +0x1E4 = 0, `hold_len`
    (+0x24) = `len`, `hold_start` (+0x1E8) = `start` (+0x1A4).
14. `env` (+0x5C) = 0, `grain_samples` = 0; pan (FUN_080B8ADE, below).
15. Trigger mode (jump table 0x11B00D94): modes 0-3 set `active` (+0x34D) = 1. Mode 3 → `state`
    (+0x274) = 3; otherwise `state` = 1 and, if `hold` == 0, +0x1C0 = 0.
16. `step_index` (+0x1B0) = 0, `start_offset` (+0x8) = 16. Speed step (jump table 0x11B00DA4):
    speed 0, 3 → `speed_step` (+0x4) = 1; 1 → 2 and `start_offset = len`; 2 → 4 and
    `start_offset = len`; 4 → rate ≤ 1.0: 1; rate ≤ 2.0: 2 with `start_offset = len`; else 4 with
    `start_offset = len`. Speed ≥ 5: unchanged.
17. Direction: `dir` 0 → `dir_step` (+0x0) = 1; 1 → `start_offset = len − 1`, `dir_step` = −1;
    other values: unchanged.
18. `onset_hit` (+0x435) = 0, `started` (+0x398) = 1. Start position:
    - `onset_follow` (+0x32C) == 1 and `onset_mode` (+0x334) == 5: `start = fixed_start`
      (+0x1A8); reversed grains apply the reverse rule with `fixed_time` (+0x1AC).
    - `onset_follow` == 1, other modes: slot `s = onset_slot` (+0x438). If the onset history's
      valid byte (engine+0x5ADC+s) == 1 and `s != 0x473`: `onset_hit = 1`, `start = pos[s]`,
      `onset_time` (+0x43C) = `time[s]`; if `start_offset ≤ age[s]` (unsigned)
      `start_offset = 16`, else `start = wrap(start − (start_offset − age[s]))`; reversed grains
      apply the reverse rule with `onset_time`; `onset_used` (+0x338) = s. Otherwise
      `start = write_pos`, `start_offset = 16`, `interval += len`.
    - `onset_follow` != 1: if `restart`, `start = write_pos`, `start_offset = 16`.

    Reverse rule: `age = wrapc(clock − t)`; if `age < max(start_offset, half_len)` (signed)
    `start_offset = len − 1`, else `start = wrap(len − 1 + start)`.
    `wrap(x)` adds or subtracts 0x180000 once; `wrapc(x)` does the same with 86 400 000.
19. `start_copy` (+0x19C) = `start`. If `hold` == 1: clock < engine+0x1E8 → `hold_start = start`;
    else if `onset_hit == 0` or `onset_follow == 0` → `start = start_copy = hold_start`.
20. `interval` capped at 0x17FFF0 (unsigned). `read_start` (+0xF8) =
    `wrap(start − start_offset − interval)`.
21. `phase_inc` (+0xFC) = `f_to_fr32(1.0 / (i2f(lag + 1) * u2f(len)))`, `phase` (+0x100) = 0,
    `trigger_time` (+0x27C) = clock.

(Ghidra's C names `+0xFC`/`+0x100` as `param_1[0x3f]`/`[0x40]` correctly but writes `i2f(len)`;
the instruction is u2f 0x040218A0.)

### Length helper — FUN_080B8616(voice, x)

If `393216.0 < x`: halve while `> 393216` (x positive). Else if `x < 1200.0`: ±0 → 1200;
otherwise double while `< 1200`. `len_req = f2i(floorf(p))`, `len_frac` (+0x148) =
`f_to_fr32(p − u2f(len_req))`, `len_f` (+0x17C) = p. The firmware loops forever for +∞
(halving) and for negative x (doubling); the port stops those loops (unreachable from tempo
lengths, which are positive and finite).

### Pan — FUN_080B8ADE(voice), FUN_080B8898(voice, x)

`pan_centred` (+0x128) == 1 → 0.5. Else by `pan_mode` (+0x48, jump table 0x11B00D70):
0 → `i2f(rand() % 100) / 100` (signed `i_mod`); 1 → 0.5; 2 → `u2f(index) / i2f(count)`;
3 → count = 0: 0.5, else `f = u2f(index) / i2f(count) / 2`, odd index `f + 0.5`, even `0.5 − f`;
4 → only if count > 1 (signed): `f` as in 3, odd `f`, even `1 − f`; ≥ 5 → pan unchanged.
`count` = engine+0x180 (12). FUN_080B8898: `pan` (+0x12C, float) = x, `g = f_to_fr32(x)`,
`gain_l` (+0x130) = `sin_fr32(g)`, `gain_r` (+0x134) = `cos_fr32(g)` (equal-power).

## 3. Field map

### Voice (0x748 bytes; voice i at engine+0x1F0+i·0x748 = 0x08006640+i·0x748)

Fields the trigger reads or writes (type: w word, b byte, f float, a 9.31 = word + sign-extended
byte at +4). Fields marked R are otherwise the render's (Task 11 owns their meaning).

| Off | Name | T | Meaning |
|---|---|---|---|
| +0x000 | dir_step | w | read step per sample: 1 / −1 |
| +0x004 | speed_step | w | samples per output sample: 1 / 2 / 4 |
| +0x008 | start_offset | w | grain start relative to `start`: 16, `len`, `len − 1` |
| +0x024 | hold_len | w | `len` at the hold latch |
| +0x048 | pan_mode | w | §2 pan |
| +0x05C | env | w | R grain envelope value (fade tables) |
| +0x0F8 | read_start | w | first record position read |
| +0x0FC | phase_inc | w | window phase increment, 1/(len (lag+1)) in 1.31 |
| +0x100 | phase | w | window phase |
| +0x128 | pan_centred | w | ==1 forces centre |
| +0x12C | pan | f | 0..1 |
| +0x130 / +0x134 | gain_l / gain_r | w | sin / cos of π/2·pan |
| +0x138 | len | w | latched grain length |
| +0x13C, +0x140 | frac_pos_copy, unk_140 | w | R zeroed on a new length / restart |
| +0x148 | len_frac | w | fraction of the synced length |
| +0x154 | frac_pos | a | R fractional read position |
| +0x178 | crush_count | w | R bit-crush hold counter |
| +0x17C | len_f | f | synced length (float) |
| +0x184 | len_req | w | requested length |
| +0x188 | half_len | w | len / 2 |
| +0x190 / +0x194 / +0x198 | sync_div / _min / _max | w | synced-length division and its range |
| +0x19C | start_copy | w | copy of start |
| +0x1A4 | start | w | grain start, record position |
| +0x1A8 / +0x1AC | fixed_start / fixed_time | w | onset mode 5 |
| +0x1B0 | step_index | w | R sample index in grain |
| +0x1C0 | unk_1c0 | w | R cleared when not held |
| +0x1C8 / +0x1CC | interval / interval_max | w | repeat interval |
| +0x1D0 / +0x1D4 | clock_div / clock_mult | w | clocked interval |
| +0x1D8 | interval_mode | w | 3 / 5 / 6 |
| +0x1DC / +0x1DD | hold / hold_req | b | hold latched / requested |
| +0x1E0 / +0x1E4 / +0x1E8 | hold_pos / hold_count / hold_start | w | hold latch |
| +0x1EC / +0x1ED / +0x1EE | random_lag / lag / lag_req | b | onset lag |
| +0x1F0 | repeat_count | w | R grain repeats |
| +0x1F8 / +0x1F9 | random_len / sync_len | b | length modes |
| +0x204 | trigger_mode | w | 0-3 |
| +0x274 | state | w | 0 pending, 1 playing, 3 one-shot, 4 done |
| +0x278 | no_window | b | force flat window |
| +0x27A | index | b | voice index |
| +0x27C | trigger_time | w | clock at trigger |
| +0x310..+0x31C | fade_long, fade_long_end, fade_short, fade_short_end | w | 400, len−400, 200, len−200 |
| +0x32C / +0x334 / +0x338 | onset_follow / onset_mode / onset_used | b/w/w | onset start |
| +0x34D | active | b | R playing |
| +0x34E / +0x350 / +0x354 | random_len_range / len_min / len_max | b/w/w | ranged length |
| +0x370 / +0x374 | dir_req / dir | w | 0 fwd, 1 rev |
| +0x37C / +0x380 | speed_req / speed | w | 0 1x, 1 2x, 2 4x, 3 0.5x, 4 fractional |
| +0x390 | phase_f | f | R phase as float (render: `fr32_to_f(phase)`, a float store) |
| +0x398 | started | b | set by the trigger |
| +0x39C | grain_samples | w | R samples played |
| +0x424 / +0x428 | window / window_req | w | §4 |
| +0x434 | releasing | b | R release ramp running |
| +0x435 | onset_hit | b | started at a valid onset |
| +0x438 / +0x43C | onset_slot / onset_time | w | onset to start from |
| +0x450 | rate | a | playback rate 9.31 |
| +0x4DC / +0x4DD | filter_on / frac_rate | b | |
| +0x5B4 | rate_cap | w | R |

All other bytes are untouched by the trigger (checked on every captured call).

### Engine values read (engine = 0x08006450) — `TriggerCtx`

| Address | Name | Type |
|---|---|---|
| engine+0x180 (0x080065D0) | voice_count (12) | i32 |
| engine+0x1A0 (0x080065F0) | random_len_max (MOSAIC A: 96000.0) | f32 |
| engine+0x1E8 (0x08006638) | hold_settle_until (clock + 12000, set with the engine's hold flag +0x1D8 by FUN_080BB59A) | u32 |
| engine+0x595C / +0x59DC / +0x5A5C / +0x5ADC | onset history pos / age / time (i32/u32 ×32) / valid (u8 ×32) | |
| engine+0x5FDC | tempo_lengths, float ×12 (MOSAIC A: 3000·2^k, k = 0..7, rest 0) | f32 |
| 0x11B00968 | sample clock | u32 |

Onset slots ≥ 32 other than 0x473 make the firmware read past the history (pos[32] is age[0],
valid[32] the byte at +0x5AFC): **not modelled** (treated as invalid). FUN_080B7ADE with a
negative division would read before the table: not modelled (0.0).

### Constants

| Value | Source | Use |
|---|---|---|
| 1.0, 2.0, 4.0, 0.5 (9.31) | 0x11B00C98 / CA8 / CB0 / CA0 (word + byte) | speed rates 0-3 |
| 1.0 | 0x11B00CB8, 0x11B00CC0, 0x11B00CC8 | rate compares |
| 0x60000000 | 0x1190331C (FUN_080BFE14) | fast-rate cap |
| 0x10000000, 0x70000000 | 0x11903350 / 0x11903354 (FUN_080BFE14) | trapezoid breakpoints |
| 12000, 0x180000, 400, 200, 300, 0x17FFF0, 1200, 0x2580, 0x12C0, 393216.0, 0x473 | immediates in FUN_080B8C68 / FUN_080B8616 | §2 |

## 4. Window shapes (render FUN_080B93DC, 0x080B987E-0x080B9FD2)

`window` (+0x424) < 11 dispatches through 0x11B00DC8; the case rewrites the 16-word phase block
at +0xB0 in place into the window, which is then multiplied into both channel blocks
(`vecvmlt_fr32`). With `p` a phase word:

| Code | Shape | Window |
|---|---|---|
| 0, 5-9, ≥ 11 | flat | none: no multiply (the block is left as the phase) |
| 1 | decay | `sat(−p + 0x7FFFFFFF)` (negate wraps) |
| 2 | triangle | `p < 0x40000000 ? p << 1 : −2 − (p << 1)` (wrapping) |
| 3 | rise | `p` itself (block unchanged) |
| 4 | sine | `p < 2^29: sin_fr32(4p)`; `p == 2^29: 0x7FFFFFFF`; `p < 3·2^29: −sin_fr32(4p)` (wrapping negate); else `sin_fr32(4p)` (4p wraps): sin(π·p) |
| 10 | trapezoid | `p < 0x10000000 ? p << 3 : p > 0x70000000 ? −2 − (p << 3) : 0x7FFFFFFF` |

## 5. Power-on state

Voices are BSS (zero), then the constructor FUN_080B88D6 (per voice, via FUN_080EFB38 from the
engine constructor FUN_080BFB52) sets, among the modelled fields: `pan_mode` 1, `onset_used`
0x472, `clock_mult` 1, `clock_div` 5, `trigger_mode` 1, `sync_div_min` 3, `sync_div_max` 2, the
pan to 0.5 (FUN_080B8898), everything else 0. The index byte +0x27A is set by the engine
(FUN_080B844A). The generator starts all zero (§1).

## 6. Risks and open points

- **Kaiser window (`rom::gen_window`, low confidence):** none of the window shapes of §4 uses
  it. It does build the grain **edge-fade tables** the render reads: the engine constructor
  FUN_080BFB52 calls `gen_window` for an 800-point window split into 0x08002194 / 0x080027D4 and
  a 400-point window into 0x08003A94 / 0x08003DB4; the render reads 0x08003A94[grain_samples]
  while `repeat_count == 0` and `grain_samples < 200`, and 0x08003DB4[grain_samples −
  fade_short_end] (capped at 200) from `fade_short_end` on, into `env` (+0x5C). Those
  fades (lengths `fade_short` 200 and `fade_long` 400 set by this trigger) are Task 11's and
  depend on our guessed Kaiser semantics (β and the window family): a test against the HLE there
  proves only that assumption. Ported and pinned in Task 11: `voice-render.md` §5.
- `sin_fr32` (medium) shapes window 4 and `gain_l`; `cos_fr32` (low) shapes `gain_r`. The
  soft-float ops are taken as IEEE single, round to nearest even (rom-routines.md).
- Not modelled: the first-trigger latch (dead store), onset slots ≥ 32 (other than 0x473), a
  negative tempo division, and the firmware's hangs (zero length at 2x/4x, infinite or negative
  synced length).

## 7. Verification (`crates/mc-diff/tests/voice_trigger.rs`)

- `trigger_matches_firmware_over_mosaic_a`: the first 64 real triggers of MOSAIC A (`mosaic_a()`
  fixture, then CC 6 Activity = 127 and CC 10 Time = 127; input in bursts of 50 noise blocks and
  50 silent blocks, about 7 000 blocks): every modelled field, the generator state, the unmodelled
  voice bytes and the engine state unchanged. MOSAIC A's triggers use trigger mode 1, onset
  follow with a valid slot, speeds 0 and 1, pan mode 3; plain noise without silences stops
  launching grains after about 2 000 blocks, and without Time = 127 there are few grains.
- `trigger_matches_firmware_over_modes`: 6 000 direct calls on voice 0 with fields, onset history,
  tempo lengths, voice count, clock and hold deadline set to combinations reaching every branch
  above (counts asserted per branch).
- `rng_matches_firmware`: 10 000 draws of FUN_080F3B94 and 10 000 of FUN_080E2D58 over twelve
  ranges, from the power-on state.
- `window_shapes_match_firmware`: the switch run in place for codes 0-11 on edge-value and random
  phase blocks.
- `new_matches_constructor`, `constants_match_firmware`.

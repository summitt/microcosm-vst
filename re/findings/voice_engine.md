# Audio architecture, modules and the 12-voice engine

## Modules and vtables (question 1)

All three vtables have exactly three slots: `[0]` dtor, `[1]` deleting dtor, `[2]` **process(this, buf)**.

| vtable | ctor | instance | type (`+0x14`) | process | role |
|---|---|---|---|---|---|
| 0x11B006A0 | FUN_11A04C58 (base) | — | — | FUN_11A016A0 (empty) | `Module` base; registers into `0x11902CC0[]` (≤30) |
| 0x11B00C7C | FUN_080BFB52 | 0x08006450 | 0 | **FUN_080BA72C** | granular / micro-loop engine, 12 voices × 0x748 at `+0x1F0` |
| 0x11B00E74 | FUN_11A0AC40 | 0x0800C480 | 3 | **FUN_11A08F54** | **phrase looper** (CC29 Play queries `FUN_11A089FE(&0x0800C480)`; preset apply calls `FUN_11A08828/085F0/08848` on it) |

Module dispatch (`FUN_11A01D16`): type 0 → list `0x11902D38`, type 1 → `0x11902D88`, types 2/3 → in-place slot
`0x11902B4C` with flags `audio+0xFE0/+0xFE1`. The main process calls `vtbl[2]` of `0x11902D38[0]` (engine) and of
`0x11902B4C` (looper).

Static construction order (asm 0x080DDE9C–0x080DDF32): `0x08006450` engine, `0x0800C480` looper, four objects at
`0x0800CC2C/50/74/98` (`FUN_080C1510`), app `0x0800CDBC` (`FUN_080DB666`), audio core `0x08004780`.

## Main block process — `FUN_11A02F48(&0x08004780)` (16 samples, 1.31 fixed; `main_process_11a02f48.c`)

Order observed:

1. Bypass/engage fade on `audio+0x94` (`FUN_11A01B46`, rate `0x3A83126F` float ≈ 0.001).
2. Module housekeeping (`FUN_11A016E4/11A01714`), tap/clock (`FUN_11A01C2E/11A01C4A`, `FUN_11A027F0`).
3. Input: de-interleave from DMA buffer `0x11800590 + bank*0x80`, negate (codec polarity), clamp to ±`audio+0xD0`,
   `rom_vec_0401730c` block IIR on L/R (states 0x11902DC8/0x11902E68). Stereo/mono input mode `audio+0x50`
   (0 = copy L→R, 3 = zero R).
4. Mute path: if `audio+0x91` (the mute state; its request is `audio+0x90`, FUN_11A02450) is set, clears the
   buffers and returns. This is not a Hold freeze: nothing on the Hold path sets it (re/findings/hold-reverse-survey.md
   §0; engine.md §1.1 treats it as the muted branch).
5. `FUN_11A06D34(audio+0x164C, in, audio+0xA4C)` — band filter (below) on the input, or the looper processes first
   when `audio+0xFE0` (pre-FX looper routing) and is summed in.
6. Envelope follower on |x| with two one-pole stages, attack/release coefficient pairs at `audio+0x710/714/718` and
   `+0x740/744/748`; `rom_vec_0401acfc` reduction → onset level.
7. Effect: `vtbl[2](0x11902D38[0], buf)` = **granular engine `FUN_080BA72C`**, wet into `iVar29` buffer; then
   `FUN_11A06D34(audio+0x1700, …)` band filter on the wet signal.
8. `FUN_11A08298(audio+0x238, L, R, …+0x140000)` — modulated delay (pitch modulation) — confirmed, see `chain-pitch-mod.md`.
9. `FUN_11A06D34(audio+0x173C, …)` and `FUN_11A02C94(audio, …)` — reverb (four modes) — confirmed, see `chain-reverb.md`.
10. Post-FX looper (`vtbl[2](0x11902B4C, audio+0xFEC)`), loop level, mix crossfade, output gains, output DMA.

### Band filter `FUN_11A06D34` (struct: `[0..3]` LP states L, `[4..7]` second-stage states, `[8]` c1, `[9]` c2, `[10]` bypass)

Per channel: `lp = onepole(onepole(x, c1), c1)`; `y = onepole(onepole(x - lp, c2), c2)` → output.
(i.e. 2nd-order high-pass by subtraction followed by 2nd-order low-pass; all saturating 1.31.)
`onepole(s, x, c): s += (x - s) * c`.

## Granular engine process — `FUN_080BA72C(engine, buf)`

Specified in full in `grain-engine.md` (Task 12), which supersedes the summary below (the
onset history is aged by the process but written by FUN_080BA4A8; the steal releases the
oldest playing voice when the budget is exceeded; the output is engine+0x80, followed by a
delay at engine+0x5E78 that MOSAIC switches on).

* Voice count register `engine+0x18C/0x180 = 12`, active budget `DAT_080065E0` (see presets.md).
* Picks the oldest idle voice (`voice+0x468` state, `+0x46C` age) to steal when needed (`FUN_080BA556`).
* Smooths `engine+0x120 → +0x124` by step `+0x11C` (global gain ramp) → `FUN_080BA6F6`.
* Maintains a 32-slot onset/"note" history (`engine+0x595C` times, `+0x59DC` ages, `+0x5ADC` valid flags,
  wrap 86 400 000) used by STRUM/ARP-style presets; `voice+0x334` selects how a voice chooses its source onset
  (0 = relative to current, 1 = by voice index byte `+0x27A`, 2 = random, 3 = nearest valid within window, 4 = fixed).
* Calls the per-voice render `FUN_080B93DC(voice, …)` for each of the 12 voices.

## Voice (0x748 bytes) — partial field map (question 3)

The trigger's fields, the random generator and the window shapes are specified in full in
`voice-trigger.md` (Task 10), which supersedes this table where they differ (speed mode 3 is
half speed, rate 0.5; +0x0FC/+0x100 are the window phase increment and phase).

Sources: setters in `engine_accessors.txt`, trigger `FUN_080B8C68` (`voice_render_080b8c68.c`),
render `FUN_080B93DC` (`voice_render_080b93dc.c`). Offsets relative to the voice base.

| Offset | Meaning (observed / *inferred*) |
|---|---|
| +0x000 | playback direction step: 1 forward, -1 reverse (from `+0x374`) |
| +0x004 | sample increment per output sample: 1 / 2 / 4 by speed mode `+0x380` |
| +0x008 | start offset within grain (`0x10`, or `len-1` when reversed) |
| +0x0B0 | 16-sample window phase block (fract) |
| +0x130 / +0x134 | L / R output gain (pan) — applied with `rom_vec_0401eb70` |
| +0x184 | **grain length** in samples (min 1200; ≥4800 at 2×, ≥9600 at 4×; reset to 12000 if > 0x180000) |
| +0x138 | current grain length latched (`+0x184` copy); fades: `+0x310=400`, `+0x318=200`, `+0x314=len-400`, `+0x31C=len-200`, `+0x188=len/2` |
| +0x1A4 | grain start position in the 0x180000-sample circular record buffer |
| +0x1C8 / +0x1CC | repeat interval (samples, min 300) / its maximum; `+0x1D8` selects how it is derived: 3 = random 300..max, 5 = clock period(`+0x1D0`) × `+0x1D4`, 6 = clock period × rand(0..`+0x1D4`) |
| +0x1DD | trigger request flag |
| +0x1EC / +0x1EE | onset lag: start = onset history slot `voice_idx(+0x27A) - lag(+0x1ED)`; `+0x1EE` requested lag (set for all voices by `FUN_080BB6BA`), `+0x1EC` random-lag flag (`rand(0,+0x1EE)`) |
| +0x204 | trigger mode (0..3) |
| +0x27A | voice index byte |
| +0x280 | *speed/pitch selector set per preset (`FUN_080BB3E8`)* |
| +0x32C / +0x330 / +0x334 | onset-follow enable / offset / mode |
| +0x358 / +0x35C / +0x360 | gain, gain × level, level (`FUN_080BA2CA`, `FUN_080BA43A`: level = 0.75 × x) |
| +0x37C | **requested speed mode** (set per voice by `FUN_080BB31A(engine, i, mode)`), latched into `+0x380` at grain start |
| +0x374 / +0x370 | direction (0 fwd, 1 rev) latched from `+0x370` |
| +0x380 | **speed mode**: 0 = 1×, 1 = 2×, 2 = 4×, 3 = 1× alt, 4 = fractional (40-bit rate at `+0x450/+0x454`, `FUN_080B8068`) |
| +0x424 / +0x428 | **window / envelope shape** (latched from `+0x428`): 0 flat, 1 decay `1-φ`, 2 triangle, 3 rise `φ`, 4 sine window (`sin_fr32`, not sqrt), 10 trapezoid (×8 slopes, thresholds `DAT_11903350/54`) |
| +0x4DC / +0x4DD | per-voice filter enable / fractional-rate enable (`FUN_080BA326` resets the filter at +0x4EC) |
| +0x4EC | per-voice filter object (`FUN_11A078A8` cutoff, `FUN_11A077FE` res, `FUN_11A06B9C` mode) |

Record buffer: 0x180000 samples (≈32.8 s @ 48 kHz) circular; sample clock `DAT_11B00968` wraps at 86 400 000.

The render `FUN_080B93DC` (inner sample loop, fractional rates and their glide, loop cross-fade, edge fades,
bit-crusher, per-voice filter variants, live path) is specified in `voice-render.md` (Task 11). Still open: the
exact meaning of `+0x280`.

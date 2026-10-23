# Preset selection and the 44 effect presets

## Path from Program Change to DSP

1. `FUN_080DE076` (MIDI) PC `p < 60` → `FUN_080D5BD6(app, p + 0x80)` → current mode table
   `0x11900F6C[app[0x308]]` slot `+0x1C`. Mode structs are built by `FUN_080D5DF8` from a static ctor
   (asm 0x080DDF36–0x080DE056); normal mode = `0x08011904`:
   `+4 0x080DE74E, +8 0x080DEA88, +0xC 0x080DE73A, +0x10 0x080DE730, +0x14 0x080DE726, +0x18 0x080DED5C (tick),
   +0x1C 0x080DF6FC (preset select), +0x20 0x080DF7BE (knob), +0x24 0x080DFD46, +0x28 0x080DE712, +0x2C 0x080DE708,
   +0x30 0x080DFFF2, +0x34 0x080DFE7C, +0x38 0x080DE71C, +0x3C 0x080DE076 (MIDI)`.
   Second mode struct `0x08011948` (looper/config) has its own set (`+0x1C 0x080E0114`, …).
2. `FUN_080DF6FC(idx)`: `idx >= 0x80` → `idx -= 0x80` (from MIDI); `idx < 24` may be remapped through `0x8F0560D8[]`
   when `DAT_0800CE8C` (selector "list" layout?) is set; `idx > 59 → 20`. Calls `FUN_080D7058(app, idx)` and LED updates
   (`FUN_080C70EA`, `FUN_080C66D0` = UI only).
3. `FUN_080D7058`: marks pending change (`app+0x335=1`, `app+0x324=idx`), fades engine/global gains
   (`FUN_11A01A90/11A01AA4(&0x08004780, 0, 0x51EB85)`), `FUN_080BA5FC(engine, 400.0)`, `FUN_080B79B0(engine,1,…)`.
4. Later `FUN_080DD626` → `FUN_080DCE78(app, idx)` (excerpt `preset_apply_080dce78.c`): resets envelopes, filter
   objects, etc.; for `idx < 44`: `(effect, variant) = divmod(idx, 4)` → `app+0x244/+0x248`;
   looper module `FUN_11A08828(&0x0800C480, 0)`; `FUN_080E0640(app+0x30C, effect, variant)` → selects
   **descriptor `0x1190173C[effect*4 + variant]`**. `idx ≥ 44` loads a user preset (struct at `app+0xF00 + (idx-44)*0x348`).
5. Next tick (`FUN_080D6C96` → `FUN_080E0734`) calls the descriptor's `+8` **apply** callback once.
6. `FUN_080E06B6(tick)` (clock): when `tick % div == 0`, `step = (tick / div) % desc[+0xC]` stored in `app+0x314`.

Index ↔ name follows the manual's PC chart (PC#1 = index 0 = ARP-A …). The registration order (static
constructor table `0x08002064…0x0800213C`) produces exactly 11 groups of 4 in that order (+1 extra entry, index 44,
not selectable because `FUN_080E0640` requires `idx < count-1`). **Inference to verify**: group order = PC order
(corroborated so far: GLIDE group has 2-step patterns, ARP-A step count comes from Activity).

## Descriptor registration — `FUN_080E05F8(desc, steps, cbA, cbB)`

`desc+0` index byte, `+4` cbA, `+8` cbB (**apply**, called on preset load), `+0xC` steps (pattern length).
Full table with all callback addresses: `preset_registrations.tsv`; decompiled callbacks: `preset_callbacks.c`.

Each preset ctor also fills a 9-word parameter block in L1 (e.g. `0x11801140` for ARP-B). All 45 blocks start with
the same defaults: `+0 0x346DC, +4 0x60000000 (0.75), +8 0x03333334 (0.025), +0xC 0x0051EB85 (0.0025),
+0x10 0x00147AE1 (0.000625), +0x14 0x0051EB85, +0x18 0x00083126, +0x1C 0x1F09, +0x20 0x03333334`
(meaning not yet identified — likely onset-detector / envelope constants; preset code may overwrite them).

| idx | preset | steps | cbA | apply (cbB) |
|---|---|---|---|---|
| 0–3 | ARP A–D | 16, 8, 8, 8 | 8C040B48… | 8C040B6C, 8C040D0E, 8C040E68, 8C040FD6 |
| 4–7 | INTERRUPT A–D | 16, 4, 16, 8 | | 8C0413A0, 8C04150C, 8C04165C, 8C0417AC |
| 8–11 | BLOCKS A–D | 16 ×4 | | 8C041A8C, 8C041CDA, 8C041F08, 8C04228E |
| 12–15 | GLIDE A–D | 2 ×4 | | 8C044B14, 8C044C58, 8C044D9C, 8C044EEC |
| 16–19 | SEQ A–D | 4 ×4 | | 8C046920, 8C046AE6, 8C04779A, 8C048994 |
| 20–23 | MOSAIC A–D | 8, 8, 8, 2 | | 8C048D94, 8C048F40, 8C048FE4, 8C049088 |
| 24–27 | HAZE A–D | 16 ×4 | | 8C04ABFA, 8C04B9C2, 8C04BC40, 8C04BF2C |
| 28–31 | TUNNEL A–D | 16, 16, 4, 16 | | 8C04D068, 8C04DC4A, 8C04E50A, 8C04EFB4 |
| 32–35 | STRUM A–D | 16, 16, 16, 4 | | 8C04FCFE, 8C0505AA, 8C051182, 8C051B3E |
| 36–39 | PATTERN A–D | 16 ×4 | | 8C052F68, 8C05300C, 8C0530B0, 8C05314C |
| 40–43 | WARP A–D | 16 ×4 | | 080D1180, 8C053552, 8C053B16, 8C054060 |

## Anatomy of an apply callback (ARP-A, `FUN_8C040B6C`)

```c
DAT_11801234 = 0; DAT_11801238 = 0;
FUN_080bf916(engine);              // engine reset to defaults (all 12 voices)
DAT_0800d450 = 0xb;                // max voice index → up to 12 voices (see voice budget)
FUN_080bb6ba(engine, 0);           // all voices: onset lag (+0x1EE) = 0
FUN_080d54ee(app, 2.0f);           // app+0x4B40 = 2.0 (tempo multiplier?)
FUN_080bb3e8(engine, 1);           // all voices: +0x280 = 1
FUN_080befde(engine, 1);           // all voices: FUN_080B81E2(v,1)
FUN_080bc1dc(engine, 4);           // all voices: repeat-interval mode (+0x1D8) = 4
FUN_080bb440(engine, 0);           // all voices: FUN_080B8784(v,0); engine+0x1A4 = 0
FUN_080bc03c(engine, 1);           // all voices: onset-follow enable (+0x32C) = 1
FUN_080c0be8(&0x0800d078, 200.0);  // onset/envelope detector attack  = powf(0.5, 1/200)
FUN_080c0c28(&0x0800d078, 250000.0); //                     release
FUN_080d5660(app, &0x0800d91c, FUN_8c040b56); // per-step callback → FUN_080CAC9A(0, step)
FUN_080e087c();                    // sync modules to tempo: engine length = tempo*24*k
```

The per-step logic lives in large L2 functions, e.g. ARP `FUN_080CAC9A` (`arp_step_080cac9a.c`):
`steps = f2i(Activity*7) + 1` (1–8), random intervals via `FUN_080E2D58`, detector thresholds switched on
input level, etc. The other effects follow the same pattern (step callback → engine voice setters).

## Voice budget

Normal-mode tick `FUN_080DED5C`: `DAT_080065E0 = min(DAT_0800D450 + 1, 13 - load)` where `load` (0..8) grows
when the looper is recording/playing, when pitch tracking is active, and when tempo < 1800 (units TBD). So the
number of simultaneously sounding voices depends on preset *and* looper state.

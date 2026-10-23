# Controls: MIDI CC, knobs, and value curves

## MIDI dispatcher — `FUN_080DE076(status, channel, data1, data2)` (excerpt: `midi_handler_080de076.c`)

* `x = data2 / 127.0` (`i2f`, `f_div`), `on = (data2 >> 6) & 1`-style booleans (`data2 >> 6 & 0x3ff` ≠ 0).
* Channel filter: `channel == DAT_0800D108 || DAT_0800D108 == 0`.
* `0xB0` → ROM sparse switch with table `0x1190126C`:

| CC | Target (asm) | Action |
|---|---|---|
| 5 Subdiv | 0x080DE13A | time-knob → subdiv mode, then table `0x119013AC[value]` (0..5) |
| 6 Activity | 0x080DE166 | `FUN_080D9900(app, v, knob 0x080040FC)` |
| 7 Shape | 0x080DE186 | knob 0x08004110 |
| 8 Filter | 0x080DE1A6 | knob 0x08004108 |
| 9 Mix | 0x080DE1C6 | knob 0x0800410C |
| 10 Time | 0x080DE1E6 | knob 0x08004100 |
| 11 Repeats | 0x080DE206 | knob 0x08004104 |
| 12 Space | 0x080DE226 | knob 0x08004114 |
| 13 Loop Level | 0x080DE246 | knob 0x08004118 |
| 14 Mod freq | 0x080DE266 | `FUN_080DB556(app, x)` |
| 15 Resonance | 0x080DE270 | `FUN_080DB4D0(app, x)` |
| 16 Effect vol | 0x080DE27A | `FUN_080DB5EA(app, x)` |
| 17 Looper speed | 0x080DE284 | piecewise curve (below) → `FUN_080D8070(app, speed)` |
| 18 Looper speed stepped | 0x080DE3C6 | table `0x1190141C[value]` (value < 5) |
| 19 Mod depth | 0x080DE3E8 | `FUN_080D55AA(app, x)` (stores `app+0x476C`) |
| 20 Reverb time/mode | 0x080DE3F2 | `mode = clamp(f2i(4*x), 0, 3)` → table `0x1190139C[mode]` |
| 21 Loop fade | 0x080DE428 | `FUN_080D7F0A` |
| 22–27 looper toggles | 0x080DE432… | on/off, dir, routing, looper-only, burst, quantize |
| 28–31, 34, 35 | … | record, play, overdub, stop (`FUN_080D7CA4(app,0xF)`), erase, undo |
| 45 / 46 | 0x080DE500 / 0x080DE508 | copy / save preset |
| 47 | 0x080DE518 | reverse effect `FUN_080DB372(app, on, 0)` |
| 48 | 0x080DE526 | hold sampler `FUN_080D7BE0(app, on)` |
| 93 | 0x080DE532 | tap tempo `FUN_080DA39E` |
| 102 | 0x080DE53A | bypass: on → `FUN_080DBEEC`, off → `FUN_080DC198` |

* `0xC0` Program Change, `pc < 60` → `FUN_080D5BD6(app, pc + 0x80)` → normal-mode slot `+0x1C` = `FUN_080DF6FC`
  (preset select, see `presets.md`).

### Looper speed curve (CC17 and Shift+Time in TEMPO mode)

```
x < 0.05            → 0.25
0.05 ≤ x < 0.5      → 0.25 + (x - 0.05) * 0.75 / 0.45
0.5 < x < 0.65      → 1.0
0.65 < x < 0.85     → 1.0 + (x - 0.65) * 3.0 / 0.2
x ≥ 0.85            → 4.0
(x == 0.5 or 0.65 exactly: no change)
```
Stepped (SUBDIV mode, knob handler case 3): `FUN_080E2B04(5, x)` → {0.25, 0.5, 1, 2, 4, 4}.

## Knob objects

`FUN_080D9900(app, raw, knob)` (knob struct): `+0` id, `+2` raw value, `+8` = `raw/127.0`, `+0xC` value used by
the shift layer, `+0x11` "shift layer active", `+0x1C` raw used by shift functions. Then calls the current
mode's `+0x20` slot (normal mode: `FUN_080DF7BE(knob_id, x)`).

| id | Knob (ptr) | Primary (`FUN_080DF7BE`) | Shift layer |
|---|---|---|---|
| 0 | Activity (0x080040FC) | none here — read directly by preset step callbacks (`*(float*)(knob+8)`) | — |
| 1 | Shape (0x08004110) | `FUN_080D7C30(app, raw)` | Mod rate `FUN_080DB556` |
| 2 | Filter (0x08004108) | `FUN_080DB20C`: `x<0.5 → 0.74*x/0.5`, else `0.74 + (x-0.5)*0.26/0.5` → `app+0x4760` | Resonance `FUN_080DB4D0`: `min(0.9*x, 0.9)` |
| 3 | Time (0x08004100) | SUBDIV: `min(raw,5)` → `FUN_080DA472`; TEMPO: `FUN_080DA01E(app, FUN_080D5EC2(raw), 3)` | looper speed |
| 4 | Repeats (0x08004104) | read by preset callbacks | Mod depth `clamp(1.2x-0.1,0,1)` |
| 5 | Space (0x08004114) | `q = FUN_080E2B04(32, clamp(1.2x-0.1,0,1)) / 32` → `FUN_11A01F4A` (wet/dry gains, below) | reverb mode `clamp(f2i(4x),0,3)` |
| 6 | Mix (0x0800410C) | `FUN_11A01E82(audio, 1 - clamp(1.2x-0.1,0,1))` | effect volume `FUN_080DB5EA` |
| 7 | Loop Level (0x08004118) | `FUN_11A0179A`: `fr32(clamp(1.2x-0.1,0,1))` → `audio+0x1148` | loop fade time |

### Crossfade law (Mix `FUN_11A01E82`, Space `FUN_11A01F4A`)

Equal-gain "both full at centre" law: for `m∈[0,1]`
```
m < 0.5: gainA = A,               gainB = 2m * B
m ≥ 0.5: gainA = (2 - 2m) * A,    gainB = B
```
(`FUN_11A01E2A/11A01E56` store targets in 1.31 and ramp to them linearly over 256 samples: step = |Δ| >> 8.)
Space also: below 0.01 → 0; a reverb-send gain `min(x/0.3, 1) * table[mode]` (`0x8C000060 + 40*mode`).
(The comparison is `f_ge`, 0x040217D0, which Ghidra names `f_gt`. Full port and field map:
`chain-gains.md`.)

# BF70x ROM runtime routines called by the firmware

The update does not contain the L2 boot ROM (0x04000000-0x0407FFFF), so these identities are
**inferred from call sites** (argument constants, what the result is used for). Names are applied by
`ghidra_scripts/DefineRom.java`; `RomFixups.java` keeps their bodies to one halfword so adjacent entries
(f_sub/f_add) stay separate.

| Address | Name | Evidence |
|---|---|---|
| 0x04021AC0 | `f_mul(a,b)` | 1034 calls; `x*0.75`, `x*3.0` in curve code (CC17 @0x080DE2D2) |
| 0x040218E2 | `f_add(a,b)` | final `+0.25` / `+1.0` of the looper-speed curve (asm 0x080DE2F2, 0x080DE394); rand-range `a + r*n` (0x080E2DA6) |
| 0x040218E0 | `f_sub(a,b)` | entry two bytes before f_add (sign flip of R1, then add); `x-0.05`, `x-0.65` |
| 0x040219E4 | `f_div(a,b)` | `value/127.0` in MIDI handler; `/0.45`, `/0.2` |
| 0x040217FC | `f_lt(a,b)` → CC | `IF !CC` branches in CC17 curve consistent with `a < b` |
| 0x040217D0 | `f_ge(a,b)` → CC (`a >= b`; was labelled `f_gt`, see rom-routines.md) | used for the `x > 0.65` arm |
| 0x04021788 | `f_eq(a,b)` → CC | followed by `R0 = !CC` / equality-style use (inferred) |
| 0x040218A0 | `u2f` (unsigned int → float; was labelled `i2f`, see rom-routines.md) | `u2f(cc_value)` before `/127` |
| 0x04021854 | `i2f` (signed int → float; was labelled `u2f`, see rom-routines.md) | rand / byte → float |
| 0x04020FD8 | `f2i` (trunc) | `f2i(x*4)` → reverb mode 0..3 |
| 0x0402101C | `f2i_b` | float→int, second variant (rounding unknown) |
| 0x0402051C | `fr32_to_f` | 1.31 fixed → float |
| 0x040212CC | `f_to_fr32` | float → 1.31 fixed; result stored as coefficient (e.g. 0x080C0BE8) |
| 0x040213D4 / 0x040216D8 | float ↔ 40-bit accumulator | results in R0:R1(byte) pairs (`[P+0x450]`, `B[P+0x454]`) |
| 0x0402279C | `i_mod` | `rand() % 100`, `x % 2` |
| 0x0402058C | `i_div` | signed divide |
| 0x04020610 | `u_div` | unsigned divide |
| 0x04020A70 | divmod (returns quot:rem in R0:R1) | `idx/4`, `idx%4` in preset apply (0x080DCE78) |
| 0x0401CFB8 | `sinf` | called with `pi*x`, `pi/2*x` |
| 0x0401CCA4 | `sin_fr32` (`sin(pi/2 * x)`; was labelled fract sqrt, see rom-routines.md) | grain window mode 4 (a sine window) |
| 0x0401ED14 / 0x0401EB70 / 0x0401EC90 | 16-element fract32 vector ops (vec×vec, vec×scalar, vec add) | used on 16-sample blocks |
| 0x0401730C | `fir_fr32`: 35-tap FIR over a 16-sample block with delay-line state (not an IIR; see rom-routines.md) | input stage of main process, taps 0x11902F08 (states 0x11902DC8 / 0x11902E68) |
| 0x0401ACFC | `mean_fr32`: mean of a 16-element fract32 vector (see rom-routines.md) | envelope follower |
| 0x04018634 | table/window generator (400 / 200 point) | granular module ctor |
| 0x040201C4 / 0x04022EA8 | memcpy / memset | sizes 0x40, 0x94 |
| 0x04022A84 | sparse switch dispatcher | `P0` = table `{n, key[n], default, target[n]}`, key in `R0`; modelled in SLEIGH (`bfin_plus.sinc`) |

Also in firmware (not ROM):

* `FUN_080F3B94` — PRNG: LCG `x = x*0x19660D + 0x3C6EF35F` with a 32-entry shuffle table (Bays–Durham),
  returns `& 0x3FFFFFFF`.
* `FUN_080E2D58(a, b)` — random int in `[a, b]`: `f2i(a + (rand()/2^30) * (b - a + 1))`.
* `FUN_080E2B04(n, x)` — quantise `x∈[0,1]` to `0..n-1`: `min(f2i((n-1)*x + 0.5), n-1)` (round to nearest).
* `FUN_11A00EBC(x, y)` — `powf(x, y)` (log2/exp2 polynomial). One-pole coefficients are `powf(0.5, 1/t)`.

# Input stage and dry path (Plan 3 Task 4)

Port: `crates/mc-dsp/src/chain/input.rs` (`InputStage`, `f32_to_word`, `word_to_f32`,
`DRY_LATENCY`). Proof: `crates/mc-diff/tests/input.rs`. Decoder: `decode_input_stage` in
`crates/mc-diff/src/decode.rs`. Background: `audio-io.md` §2 (buffers, polarity, mono),
`rom-routines.md` §2b (`fir_fr32`), `voice_engine.md` § Main block process (step 3).

## 1. Where it is

The input stage is not a function. It is inline in the main block process FUN_11a02f48
(obj = audio object 0x08004780), between

- **0x11A0302C**, the instruction after `CALL FUN_11a027f0` (the gain-ramp update), where the
  ring index is read, and
- **0x11A030D8**, where both input-mode branches (0x11A03C60 for mode 3, 0x11A03C78 for mode 0)
  rejoin and the main process hands the two channel buffers on: `memcpy(obj+0xF54, obj+0x9CC,
  0x40)` and `memcpy(obj+0xF94, obj+0xA0C, 0x40)` (0x11A030D8-0x11A0310A).

The differential test captures exactly this range with `mc_diff::capture_section` (a general
helper: stop at a start address inside the audio callback, dump regions, run to an end address,
dump again), which later tasks can reuse for other inline stages.

## 2. Algorithm

Per block of 16 frames. `w[i] = [w0, w1]` are the first and second 24-bit codec words of frame
`i` in ring slot `idx` (0x11800590 + 0x80·idx, idx = byte 0x11902B80), `c` = obj+0xD0.

1. **Negate and clamp** (loop 0x11A03062-0x11A0308C):
   - `R[i] = max(min(-w0, c), -c)` → obj+0xA0C[i];
   - `L[i] = max(min(-w1, c), -c)` → obj+0x9CC[i].

   Negation is `R0 = -R0`, which in the emulator wraps (`-i32::MIN = i32::MIN`; pinned by
   `negation_matches_emulator_at_most_negative_word`). `-c` is `R3 = -R1 (NS)`. The first word's
   code first stores the unclamped `-w0` and then overwrites it with `c` / `-c` when out of range;
   the result is the same `max(min(x, c), -c)` (also for a negative `c`). Codec words never reach
   `i32::MIN`, so the wrap only matters for synthetic input.
2. **FIR** (0x11A030A2, 0x11A030BE): `fir_fr32(L, L, 16, &state_L)` with `state_L` at
   0x11902DC8, then `fir_fr32(R, R, 16, &state_R)` with `state_R` at 0x11902E68. In place:
   `y[n] = round(sum_j h[j] · x[n-j] / 2^31)` over the 35 taps (exact sum, one round to nearest
   even, saturating; `rom-routines.md` §2b, CONFIDENCE low for the last bit, which the emulator
   HLE and `mc_dsp::rom::fir_fr32` share).
3. **Input mode** obj+0x50 (0x11A030C6):
   - 0: `memcpy(R, L, 0x40)`: both channels carry the second word's signal (mono);
   - 3: `memset(R, 0, 0x40)`: the first word's channel is silent;
   - anything else: no change (independent channels).

   The FIR still runs on `R` in modes 0 and 3, so its delay line keeps following the first word.

Latency: the taps are symmetric about tap 17, so the stage is linear-phase with a delay of
**17 samples** (`DRY_LATENCY`). Polarity: inverted (`out = -FIR(in)`).

### Channel naming

`L` is obj+0x9CC, the channel of the **second** codec word; `R` is obj+0xA0C, the first word.
This follows the existing notes (`voice_engine.md`: "0 = copy L→R, 3 = zero R") and the firmware's
own ordering: the second-word channel is processed first everywhere (FIR, band filter
FUN_11a06d34 gets obj+0x9CC, dry gain → obj+0xFEC) and comes out at obj+0x106C → the second output
word. Which physical jack is which remains open (`audio-io.md` §8.2). `InputStage::process` takes
`words[i] = [first, second]` as the emulator's `process_block` does, so `out_l` comes from
`words[i][1]`.

## 3. Constants

| What | Value | Where it was read |
|---|---|---|
| clamp obj+0xD0 | 0x007B876B = 0.966 · 2^23 (−0.3 dBFS) | FUN_11a03d6a 0x11A03F84 (`R1 = 0x7b876b; [P5 + 0xd0] = R1`) |
| FIR taps 0x11902F08..0x11902F90 | 35 fract32, below | written as immediates by FUN_11a04d0c (an init routine reached through the pointer table at 0x08002004) |
| FIR length k | 35 (0x23) | FUN_11a03d6a 0x11A03F58-0x11A03F5E |

**Taps.** The firmware writes the 35 words one by one with immediate stores; they are symmetric,
`h[34-i] = h[i]`. We keep only `h[0..=17]` (decimal fract32, centre last) and mirror them:

```
h[0..=17] = 61648112, -1584236, -5472216, 16240279, -28711772, 39982680, -47004956,
            46442656, -35814740, 13678585, 19896190, -63078644, 112506912, -163511424,
            210797184, -249134272, 274102624, 1864710400
```

(centre h[17] = 0x6F253900 = 0.8683; sum = 1.05550, i.e. +0.47 dB at DC.)

**Design.** The set is a Parks–McClellan (equiripple) low-pass at fs = 48 kHz: pass band 0-20 kHz,
stop band 22-24 kHz, weight δp/δs = 5.7501, which is what `firpmord` gives for 1 dB peak-to-peak
pass-band ripple (δp = 0.0575) and 40 dB attenuation (δs = 0.01). `scipy.signal.remez(35, [0,
20000, 22000, 24000], [1, 0], weight=[1, 5.7501], fs=48000, grid_density=20)` reproduces every tap
to within 39 LSB of 2^-31 (1.8e-8); the measured response is 0.944-1.056 (±0.47 dB) in the pass
band and ≤ −40.3 dB from 22 kHz. The firmware's exact words (not a re-derived design) are what the
port uses: the last bits come from the design tool's arithmetic.

## 4. State (field map) and power-on state

| Address | Meaning | Type | Power-on |
|---|---|---|---|
| obj+0x50 (0x080047D0) | input mode | i32 | 0 (see below) |
| obj+0xD0 (0x08004850) | clamp `c` | i32 (codec-word units) | 0x007B876B |
| obj+0x9CC | L buffer: input, then after-FIR (in place) | 16 × fract32 | scratch |
| obj+0xA0C | R buffer | 16 × fract32 | scratch |
| obj+0xF54 / +0xF94 | copies of L / R handed on after the stage | 16 × fract32 | scratch |
| 0x11902DC8 | `fir_fr32` state of L: `{h, d, p, k, l}` | 5 words | `{0x11902F08, 0x11902DDC, 0x11902DDC, 35, 0}` |
| 0x11902DDC | L delay line | 35 × fract32 | zero (.bss) |
| 0x11902E68 | state of R | 5 words | `{0x11902F08, 0x11902E7C, 0x11902E7C, 35, 0}` |
| 0x11902E7C | R delay line | 35 × fract32 | zero (.bss) |
| 0x11902F08 | taps (shared) | 35 × fract32 | §3 |

`p` points at the delay-line word the next input goes to; the Rust `FirState::pos` is
`(p - d) / 4`. `l` is unused by `fir_fr32`.

**Input mode.** The constructor FUN_11a03d6a writes 3 to obj+0x50 (`param_1[0x14] = 3`) and then
calls the setter FUN_11a019be(obj, 0) (0x11A0436E), so the power-on value is **0** (the fixture
reads 0). The only other writer is FUN_080d95ca (via FUN_080d969a / FUN_080d96ae), which picks the
mode from two flags at app+0xBA8 / app+0xBAC (set and cleared by the events 1/2 and 4/8 of
FUN_080dfff4: jack insert/remove, by their pairing) and a setting at app+0x68 (from the global
settings via FUN_080dbfb4):

| app+0xBA8 | app+0xBAC | app+0x68 | mode | app+0x64 | FUN_080ba484(engine, ·) |
|---|---|---|---|---|---|
| 1 | 1 | 0 | 0 | 4 | 0 |
| 1 | 1 | 1 | 4 | 4 | 0 |
| 1 | 0 | 0 | 3 | 3 | 1 |
| 1 | 0 | 1 | 5 | 5 | 1 |
| 0 | 1 | - | unchanged | 2 | - |

(The decompiler drops the second argument of three of the four setter calls; the table is from
the instructions at 0x080D95CA-0x080D967C.) In the input stage only 0 and 3 do anything; 4 and 5
(and any other value) leave the channels independent. What 4/5 change elsewhere (app+0x64, the
grain engine flag) is outside this stage. The port models the mode as the firmware's raw value
(`InputStage::mode`), so a decoder can load any of them; `input_section_matches_firmware_in_every_mode`
proves 0, 1, 3, 4 and 5.

## 5. Downstream: dry path and output words (for Tasks 5 and 15)

Read from the decompile; ported and proven by the tasks that own them (`chain/gains.rs`,
`microcosm.rs`), not here.

- **Dry gain** (0x11A0386C, 0x11A03882; `main_process_11a02f48.c` line 729): `vecvmlt_fr32(obj+0x9CC, obj+0x1DC, obj+0xFEC, 16)`
  and `vecvmlt_fr32(obj+0xA0C, obj+0x1DC, obj+0x102C, 16)`: the after-FIR channels times the dry
  gain vector obj+0x1DC, which FUN_11a027f0 ramps towards the target obj+0x21C (held at 0 while
  obj+0x1100 = 1, `audio-io.md` §5). Unity is 0x7FFFFFFF.
- **Truncation one stage later**: the mixed signal reaches obj+0x106C (L) / obj+0x10AC (R) as
  `((x << 1) · g) >> 31` (a truncating fractional multiply by a gain vector) followed by the same
  `±obj+0xD0` clamp. With unity gains this is why a positive dry sample loses one LSB
  (`audio-io.md` §2).
- **Output words**: obj+0x10AC[i] → word `2i` (first) and obj+0x106C[i] → word `2i+1` (second) of
  ring slot `idx - 1` (four copy loops selected by obj+0x1100 / obj+0x10F4 / obj+0x110C, same
  layout), then `idx = (idx + 1) & 15`. So L stays on the second word end to end. The codec sends
  the low 24 bits of each word, which `word_to_f32` reproduces (sign-extended low 24 bits / 2^23).

## 6. Plugin-boundary conversions (not firmware)

- `f32_to_word(x)`: `round(x · 2^23)` saturated to [−0x800000, 0x7FFFFF] (Ruling R3); NaN → 0.
  Round-to-nearest is our choice for the converter model; no firmware code is involved.
- `word_to_f32(w)`: low 24 bits of `w`, sign-extended, / 2^23 (matches the emulator's
  `process_block`, which returns `word << 8` in 1.31).

## 7. Proof

`cargo test -p mc-diff --release --test input`, fixture `mosaic-a` (`mc_diff::mosaic_a()`:
program 20, CC 9 = 0, 32 warm-up blocks):

- `input_section_matches_firmware`: 64 consecutive blocks of `noise_block` (≈ −6 dBFS), each
  replayed from the captured ring slot and the decoded before-state; L, R and both FIR states
  (delay lines and positions), mode and clamp after the section are bit-exact. It also checks the
  captured taps against `TAPS` and the fixture's mode/clamp against `InputStage::new()`.
- `input_section_clamps_like_firmware`: 16 blocks of full-scale words including −2^23 and
  0x7FFFFF, so the clamp is exercised on both sides.
- `input_section_matches_firmware_in_every_mode`: 8 blocks each in modes 3, 4, 5, 1, 0.
- `negation_matches_emulator_at_most_negative_word`: single-steps 0x11A03068 on edge values.

Unit tests (`cargo test -p mc-dsp`): `input_saturates_beyond_full_scale`, `dry_impulse_delay_is_17`,
mode and clamp behaviour, tap symmetry, word round trip. No tolerance anywhere.

## 8. Open points

1. Negation of `i32::MIN` wraps in the emulator; the PRM's default for `Dreg = -Dreg` is not
   checked here (unreachable with 24-bit codec words).
2. `fir_fr32` rounding of the exact sum (`rom-routines.md` §2b, CONFIDENCE low): it sets the LSB
   of every dry sample. The port inherits the emulator's choice.
3. Which jack is L (the second word): `audio-io.md` §8.2.

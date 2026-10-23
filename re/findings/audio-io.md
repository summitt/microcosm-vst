# Audio I/O: one block in, one block out (Task 5)

Implementation: `crates/bfin-emu/src/audio.rs` (`audio::process_block`). Tests:
`crates/bfin-emu/tests/audio.rs`. ROM routines resolved on the way: `rom-routines.md` §2b.

## 1. Interface

`process_block(m, &[[i32; 2]; 16]) -> Result<[[i32; 2]; 16], EmuError>`: 16 frames, `[first word,
second word]` of each SPORT frame, 1.31 in and out.

The firmware itself works on **24-bit codec words**, right-justified and sign-extended in an
`i32` (full scale 2^23), not on 1.31:
- the input clamp at obj+0xD0 is 0x007B876B (FUN_11a03d6a, 0x11A03F84) = 0.966 of 2^23
  (-0.3 dBFS). In 1.31 it would be -48 dBFS, which makes no sense as a clamp;
- the SPORT setup FUN_11a05b34 writes 0x17 = 23 to the configuration field 0x1190326C before
  configuring each half (RX and TX). That is consistent with a 24-bit word length (SLEN = n - 1).
  This is CONFIDENCE medium on its own; the clamp is the decisive evidence.

`process_block` converts: codec word = `x >> 8` (arithmetic) on input, and 1.31 = `word << 8`
(wrapping) on output. The wrap is what the hardware does, since the SPORT transmits only the low 24
bits of each word. Every observed output stays inside 24 bits. So one codec LSB is 256 in 1.31,
and Ruling 5's 2^-24 FS (|x| <= 128) is half an LSB.

## 2. Discovery

### Buffers and indices

| Address | Meaning | Evidence |
|---|---|---|
| 0x11800590 | ring: 16 slots x 0x80 bytes, each slot 16 frames of `i32` L/R | FUN_11a058ca zeroes 0x200 words there at audio start |
| 0x11902B80 (byte) `idx` | slot the callback reads next | FUN_11a02f48 reads it at 0x11A03034 and writes it at 0x11A03AB0/AF6/B3A/B66 |
| 0x11902B81 (byte) | `idx - 1`: the slot the callback writes its output to | written at 0x11A03A70 |
| 0x11B00868 / 0x11B0086C | RX ISR slot `b868` and TX slot `b868 + 2` | FUN_11a05a10, FUN_11a04f4a |
| 0x11902FE4 (byte) | ring copies off (set while muted) | FUN_11a04f6e, called by the callback at 0x11A03CDA / 0x11A03D1A |
| 0x11B00968 | sample clock, +16 per block | TX ISR; read by ~300 sites in the voice engines and the looper |
| 0x11902FF8 | clock-wrapped flag | set by the TX ISR when the clock passes 86 400 000 (30 min at 48 kHz) |

### Who does what (per 16-sample period)

- **RX DMA callback** FUN_11a05a10(event 0x40, buf): if `fe4 == 0`, then `b868 = (b868+1) & 15`,
  `b86c = (b868+2) & 15`, and the buffer is copied to ring slot `b868`. It then gives the
  semaphore at `[0x080120E4]` (`xSemaphoreGiveFromISR`) and resubmits the DMA buffer.
- **TX DMA callback** FUN_11a05a10(event 0x80, buf): if `fe4 == 0`, ring slot `b86c` is copied to
  the buffer. Then `clock += 16`; if `clock > 86400000`, the flag is set and `clock = 0`.
- **Audio_Process task** FUN_080e0a74 loops forever:
  1. `xQueueSemaphoreTake([0x080120E4], 1)`.
  2. On the first pass (`[0x0801215C] == 0`) it calls the init pointer `[0x08012120]` =
     FUN_11a021f2 with 13 constant arguments: DDR buffer addresses, given to FUN_11a020aa, which
     stores them in the audio object and the modules. It then sets the flag. This takes 218
     instructions.
  3. If the audio-enable byte `[0x11901940] == 1` (set by Init_Task, 1 after boot) and the
     callback `[0x1190195C]` is non-null, it calls the callback 0x11A03D20, which calls
     FUN_11a02f48(&0x08004780).
- **Callback** FUN_11a02f48 (main block process, obj = 0x08004780):
  - Input: it reads slot `idx`, word `2i` (negated) into obj+0xA0C[i] and word `2i+1` (negated)
    into obj+0x9CC[i], each clamped to +-obj+0xD0.
  - It runs `fir_fr32` on both, then applies the input mode obj+0x50: 0 = mono, which copies the
    second word's channel over the first (`memcpy(+0xA0C, +0x9CC, 0x40)`), and 3 = first channel
    zeroed.
  - It then processes the block (envelope follower, modules, dry/wet mixing, ...).
  - Output: it writes obj+0x10AC[i] to word `2i` and obj+0x106C[i] to word `2i+1` of slot
    `idx - 1` (0x11A03A7E-0x11A03B66; there are four copy loops, depending on obj+0x1100 /
    obj+0x10F4 / obj+0x110C, all with the same layout).
  - Finally it sets `idx = (idx + 1) & 15`.
  - Muted path: while obj+0x91 != 0 (output muted after a fade of obj+0x94), the callback clears
    its state and **returns early**. It writes no output and does not advance `idx`; the ISRs stop
    copying (`fe4 = 1`).

### How the output buffer was found

I read the four tail loops above, then confirmed by running. With the effect engaged and Mix set
to dry (section 5), an impulse in slot `idx` comes back in slot `idx - 1` after the callback
returns. The output is the FIR response (`dry_path_is_negated_fir_of_second_input`), and every
other slot is unchanged. No other L1/L2 buffer receives the block: the DMA buffers
0x11800148/0x118001C8 (RX) and 0x11800390/0x11800410 (TX) are written only by the ISRs, which do
not run in the emulator.

### Negation, scaling, channels

- **Input negated, output not.** The firmware negates both input words on read and copies its
  result out unchanged, so the dry path inverts polarity: `out = -FIR(in)`.
- **Mono from the second word.** In input mode 0 (the post-boot value of obj+0x50), only the
  second word of each frame is used, and both output channels carry the same signal. An impulse
  in the first word alone produces silence. Which physical jack this corresponds to is not
  established. `mc-ref` therefore sums a stereo input file to mono as (L + R) / 2 (controller
  ruling 17) and feeds it to both input words (a mono file feeds its samples directly).
- **35-tap linear-phase low-pass FIR** at the input (taps at 0x11902F08). It delays by 17 samples
  (centre tap) and has a DC gain of 1.0555, with about +-0.5 dB ripple to 20 kHz.
- **Dry gain stage.** The dry gain (obj+0x1DC ramp vector, target obj+0x21C) multiplies by
  0x7FFFFFFF at unity. One stage downstream of the FIR then truncates, so a positive firmware-side
  sample loses one LSB.

`dry_path_is_negated_fir_of_second_input` pins all of this exactly, to the codec LSB.

### `idx` and the hardware latency

`idx` is advanced by the callback, not by the DMA ISR: `idx = (idx + 1) & 15` at the end of every
non-muted block. The ISRs keep their own slot `b868`.

At audio start, `b868 = 0`, `b86c = 2` and `idx = 0`. After the first RX interrupt, `b868 = 1`
while the callback reads slot 0. From then on:
- the callback lags one slot behind the RX ISR;
- it writes two slots behind;
- the TX ISR reads two slots ahead (`b868 + 2` = 14 behind).

An input block therefore leaves the DAC about 13 block periods after it arrives (208 samples,
4.3 ms), plus the DMA double-buffering on each side. This assumes one callback per RX interrupt
and that RX/TX interrupt order within a period does not matter. CONFIDENCE: low.

`process_block` deliberately leaves out this ring delay. It writes the input to slot `idx` and
returns slot `idx - 1` right after the callback, so the output belongs to the same block. Only the
firmware's DSP latency remains, e.g. the 17-sample FIR delay. To align a render with a hardware
capture, add the ring and DMA delay above.

## 3. What `process_block` does

1. It does the TX ISR bookkeeping: `clock += 16`, with the wrap and flag as in FUN_11a05a10.
   Both ISRs fire at the block boundary, before the lower-priority task runs, so the clock already
   includes the current block when the callback reads it.
2. RX: if `fe4 == 0`, it writes the input, as codec words, to ring slot `idx`.
3. It runs one iteration of the firmware's own Audio_Process loop, starting from the task entry
   0x080E0A74 on the task's own stack. SP is set to `stack_top - 0xC0`, below the initial FreeRTOS
   frame, so `boot::tasks` still works. Execution continues through the prologue to the loop top
   0x080E0A92 and then once more around the loop. That pass covers:
   - the semaphore take, hooked by `boot` to return pdTRUE;
   - the one-time init on the first block;
   - the enable check;
   - the callback.

   The budget is 2 000 000 instructions.
4. If `idx` advanced, it returns slot `idx - 1` as `word << 8`. Otherwise the output is silence:
   - muted (the early return), where the hardware TX buffers stop being refreshed after a fade to
     below obj+0x94 <= 0x11902B88 = 0xD6;
   - or audio disabled.

Not modelled:
- the ISR copies and `b868`/`b86c`, which are bypassed as described above;
- the semaphore count;
- DMA descriptor resubmission;
- the other tasks: IO scan, control events, UART MIDI, SD.

## 4. Peripherals and ROM on the audio path

**MMRs.** I logged every MMR access during 100 blocks and two MIDI CCs, with a recording handler
wrapping the boot `DefaultMmr`.
- The audio path itself **reads no MMR**, so no write-then-read behaviour is relied on there.
  (The write-then-read fallback of Task 4 has since been removed: only registers listed in
  `boot_mmr` read back, see emulator-boot.md.)
- The only accesses are two GPIO writes when the effect is engaged: 0x20040090 = 2, then
  0x20040094 = 1 and 3. These are the bypass relay via FUN_11a0bf46, from FUN_11a01c4a, which the
  callback calls when obj+0x10ED is set.

**ROM routines reached.** `fir_fr32` (0x0401730C) and `mean_fr32` (0x0401ACFC) run every block.
`floorf`, `accum_mul`, `u_mod` (and `sqrtf`/`cosf` in the control layer) sit on audio-path code
that the Task 5 states do not execute; they are resolved from their call sites. Details and
confidence are in `rom-routines.md` §2b.

**Decoder: Dsp32Mult with P = 1** (Blackfin+ 32x32 -> 64-bit product into a register pair). The
first block stopped with `Decode` at 0x11A025A6 in FUN_11a0253c, which runs when obj+0x9C changes,
i.e. on the first block.
- The form is `R3:2 = R0 * R6 (IS,NS)` with R6 = 0x68DB8BAD, followed by `R3 >>>= 12; R0 >>>= 31;
  R3 - R0`, which is the compiler's signed divide by 10 000.
- I added it to `sleigh/bfin_plus.sinc` for modes (IS[,NS]) (signed) and (IU[,NS]) (unsigned).
  Other modes stay undecodable.
- Firmware sites:
  - (IS,NS): 0x11A025A6, 0x11A02610, 0x11A02668, 0x11A026B6, 0x11A026F2, 0x11A02724, 0x11A02780,
    0x11A027C0, 0x11A069C0, 0x11A06A3A, 0x080DD9F8 (divide by 12 via 0x2AAAAAAB);
  - (IU,NS): 0x11A083A8, an unsigned product of magnitudes.
- Ghidra's Blackfin spec does not decode this form either. Its listing and decompilation of
  FUN_11a0253c and the functions holding the other sites **stop at the first such instruction**,
  so `decomp.c` is truncated there. Test: `mult64_register_pair`.

## 5. Post-boot control state (why the tests engage the effect)

> **Task 7 update.** This section describes the machine right after Init_Task. `boot::boot` now
> also runs the first RTOS timer tick and the first pot scan (`midi-input.md` §3). After that,
> the pedal is still bypassed, but Mix follows the pots, which read 0, so it is fully dry. The
> power-up preset (index 20) is requested and loads about 2 s later. `process_block` also runs
> the 1 ms timer tick every third block.

After `boot`, the firmware is in its power-up control state. None of the pot-scan or control tasks
has run, and there is no SD card.
- **Bypassed:** obj+0x10F4 = obj+0x10F5 = 0.
- **obj+0x1100 = 1:** the dry ramp is held at 0 (FUN_11a027f0 0x11A02A9A). This is the
  true-bypass mode, in which the relay carries the dry signal and the DSP output is silent.
- **Mix at its constructor default, fully wet:** dry target obj+0x21C = 0, wet target obj+0x190 =
  0x7FFFFFFF.
- **No preset effect running,** so the wet path is silent.

So the DSP output is **exactly zero for any input** (`post_boot_state_is_bypassed`: 64 blocks of
+-0.5 FS).

The test fixture `boot()` in `tests/audio.rs` therefore sends two MIDI CCs with `midi::cc`, i.e.
through `midi::send` and the firmware's own UART receive path and byte parser (midi-input.md);
~~it called the dispatcher FUN_080DE076(0xB0, channel 0, cc, value) directly before Task 7~~.
The machine it starts from is the `boot::boot` state of the update box above: the power-up
preset 20 has been requested and is loaded ~2 s (5 910 blocks) later.
- **CC 102 = 127, engage** (FUN_080DBEEC -> FUN_11a01bce): sets 0x10F4 = 0x10F5 = 1. The dry gain
  then follows the Mix target.
- **CC 9 = 0, Mix fully dry**: dry target 0x7FFFFFFF, wet 0. The dry gain ramps from 0 at
  f_to_fr32(4.17e-5) = 89 478 per sample, reaching unity after 24 000 samples (1 500 blocks,
  0.5 s).

~~Wet-only (CC 102 alone, default Mix) gives silence for 3 000 blocks after an impulse: the
granular engine needs a preset and its step clock, which is Task 7.~~ (Post-Init_Task state
only. Since Task 7 the boot ends with Mix fully dry from the pots, and the power-up load of
preset 20 provides the preset and step clock; a wet render needs `cc:9` towards wet.)

## 6. Silence (Ruling 5)

No deliberate non-zero output on silent input was found: no dither, noise floor or DC.
- Post-boot: exact zeros.
- Fixture state: exact zeros (`silence_in_silence_out`, 100 blocks).
- After the dry ramp: exact zeros before and after an impulse response.

The exact-zero assertion stands. This covers the states above only; preset effects (random grain
scheduling, modulation) are not exercised until Task 7.

## 7. Block cost

The cost of one `process_block` is the task prologue, the hooked semaphore take and the callback.

| State | Instructions per block |
|---|---|
| Fixture (engaged, dry), 3 000 blocks | 23 428 - 26 404 |
| Post-boot (bypassed) | about 25 000 |
| First block, extra | +218 (task init) |

FUN_11a0253c also runs on the first block. The 200 000-instruction bound of
`block_cost_is_bounded` is kept: there is no evidence to change it. The real budget is about
400 MHz / 3 kHz = 133 000 cycles per block.

## 8. Open points

1. ~~**Default control state for renders.** A render with no MIDI is silent (section 5).~~
   Resolved: `boot::boot` runs the power-up tick and pot scan (pots read 0: Mix fully dry),
   `mc-ref` engages by default (CC 102 = 127) and always pre-rolls until the power-up load of
   preset 20 has completed and the gains (dry fade-in included) have settled. A render with no
   MIDI is therefore the full-gain dry signal from output sample 0 (CLI test
   `no_midi_render_starts_with_preset_loaded_and_full_dry`). What remains open is only that real
   pot positions are not modelled.
2. **Which jack is "mono"** (the second word of the frame), and the I2S slot order. CONFIDENCE:
   low.
3. **Hardware ring latency** of about 13 blocks plus DMA, which `process_block` omits. CONFIDENCE:
   low.
4. **ROM rounding** in `fir_fr32` (round-to-nearest-even of the exact sum is chosen; this sets the
   LSB of every dry sample) and in `mean_fr32`. CONFIDENCE: low.

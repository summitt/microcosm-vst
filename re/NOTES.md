# Microcosm firmware v1.13 — reverse-engineering notes

Goal: understand the Hologram Microcosm DSP well enough to write our own
Rust DAW plugin that behaves like it (clean-room reimplementation, no copied code).

## Container

| Layer | What | Tool |
|---|---|---|
| `mc_v_1_13.syx` | MIDI Sample/File Dump (`F0 7E 7F 07 01/02 …`), name `hemfw.gz`, 205 916 bytes, 7-in-8 bit packing (MSB byte first) | `tools/syx2bin.py` |
| `hemfw.gz` → `build/hemfw.bin` | 451 306-byte ADI boot stream (LDR), 16-byte block headers `0xAD……` | `tools/ldr.py` |
| `build/mc_app.elf` | App 2 of the LDR (app 1 = 4 KB init code at 0x11A00000) unpacked to a Blackfin ELF | `tools/ldr2elf.py` |

Trailer after the LDR: ASCII hex hash `dc9d41b09e83c8ef62a2d80420bb94c9` + `\n0`.

## Target

* CPU: **ADSP-BF70x Blackfin+** (FreeRTOS 10.0.0 port `CCES/Blackfin_BF70x`, CrossCore SSLDD 2.9.2).
* Memory map used by the image:
  * `0x04000000` L2 boot ROM — **not in the update**; ~23 ROM routines are called (`CALL.A 0x0402xxxx`), e.g. `0x040201c4` (memcpy-like, `dst,src,bytes`), `0x04022ea8` (memset-like), `0x0401730c`, `0x0401acfc`, `0x04018634`.
  * `0x080B79B0–0x080FA79C` L2 SRAM code + data (`.rodata` strings near `0x080F24D0`).
  * `0x08002000–0x080B79AC` L2 BSS.
  * `0x11800000` / `0x11900000` L1 data A/B, `0x11A00000` L1 instruction (hot DSP code), `0x11B00000` L1 data (vtables live here).
  * `0x80000000–0x8F058314` DDR: mostly zero-init buffers (looper/grain memory) plus **code** at `0x8C040900–0x8C055A10` and tables at `0x8C055A14`.
* SD card / FAT32 storage with files `config.d lcf.d lcf2.d ppres.d ppres2.d sec.d sec2.d trig.d fwver.d` and `.wav` (loops/presets).

## Ghidra setup

* Ghidra 12.1.4 + [geepot/ghidra-blackfin](https://github.com/geepot/ghidra-blackfin) v1.1.0 (classic BF53x ISA), installed to
  `~/Library/ghidra/ghidra_12.1.4_PUBLIC/Extensions/Blackfin` with `extension.properties` bumped to 12.1.4.
* **Added Blackfin+ encodings** (`sleigh/bfin_plus.sinc`, included from `blackfin.slaspec`), from the ADSP-BF7xx Blackfin+
  Programming Reference rev 1.0 §Instruction Page Tables:
  * Jump32 (`0xDC00/DC01/DE00/DE01`, 64-bit: op, imm[31:16], imm[15:0], dummy)
  * LdImm (`0xDA00 | grp<<3 | reg`, 64-bit)
  * LdStAbs (`0xD800`, 64-bit; 4th word = SZ[11:10] W[9] Z[6] REG[2:0])
  * LoopSetup rev 2.0 forms (`LC = uimm10` with count = {SOFF, ext[15:10]}; LSETUPZ / LSETUPLEZ)
  * CC2Dreg `Dreg = !CC`, Dsp32Mult Mult32 (`Dreg = Dreg * Dreg` with M32MMOD1 options)
* Rebuild after editing: `support/sleigh -a <ext>/data/languages` (~3 min).
* Headless pipeline: import ELF as `Blackfin:LE:32:default`, then `SeedLinkFunctions.java` (functions at every `LINK`),
  `ExportXrefs.java`, `ExportDecomp.java`. Result: 2 418 functions, 9 remaining undecoded instructions (+ ROM stubs).
* `ghidra_project/` holds the analysed project (`microcosm.gpr`); `ghidra_export/` holds `decomp.c`, `functions.tsv`, `xrefs.tsv`.
  `tools/fn.sh <addr>` prints one function from `decomp.c`.

## Software architecture found so far

FreeRTOS tasks (created in `FUN_080e0d68`):

| Task | Entry | Notes |
|---|---|---|
| Audio_Process | `FUN_080e0a74` | waits on a semaphore, calls callback at `0x1190195C` |
| IO Handler | `FUN_080e0b28` | pots/LEDs scan (`FUN_11a0b*`) |
| Control Events | `FUN_080e0c64` | event group → callback `0x08012128` (`&DAT_080d6008`) |
| Jack Events / SD Read / UART RX/TX | `FUN_080e0cac` / `FUN_080e0cf0` / … | |

Audio:

* Audio callback `FUN_11a03d20` → **`FUN_11a02f48(&DAT_08004780)`** = main block process; init `FUN_11a021f2` → `FUN_11a020aa`.
* **16-sample blocks, 1.31 fixed point**, saturating arithmetic. Sample counter wraps at 86 400 000 (= 30 min @ 48 kHz).
* Envelope follower on the input (attack/release coefficient pairs at object offsets `0x710/0x714/0x718`, `0x740/0x744/0x748`).
* Module system: base constructor `FUN_11a04c58` (vtable `0x11B006A0`) registers up to 30 modules in `0x11902CC0[]`
  (count `0x11B0060C`). Module `+0x14` = type (0,1 → lists at `0x11902D38`/`0x11902D88`; 2,3 → in-place processor
  pointer `0x11902B4C`, called as `vtbl[2](obj, buf)` from the main process).
* Registered modules:
  * `FUN_080bfb52` — vtable `0x11B00C7C`, type 0. Owns **12 voices × 0x748 bytes** (`FUN_080efb38(this+0x1F0, 12, 0x748)`)
    → likely the granular / micro-loop engine every effect is built from.
  * `FUN_11a0ac40` — vtable `0x11B00E74`, type 3. Candidate: phrase looper or reverb.

## Next questions

1. Walk vtables `0x11B00C7C` / `0x11B00E74` → name process/param methods.
2. Find the 44-preset dispatch (Program Change handler, `CC`→parameter map from the manual) and the per-preset data
   (likely the DDR code/tables at `0x8C04xxxx`, e.g. `0x8C055A14` looks like ARP step tables).
3. Voice struct layout (0x748): playback rate, start/length, window/envelope, filter, bitcrush.
4. Reverb (4 modes), pitch modulation, resonant LPF, looper — each at the end of the chain per the manual.

## Findings (agent pass 1)

Details, excerpts and constants are in `findings/` (`voice_engine.md`, `presets.md`, `controls.md`,
`rom_helpers.md`, `preset_registrations.tsv`, `engine_accessors.txt`, `*.c` decompile excerpts).

### Toolchain changes (all reproducible)

* Pipeline (fresh import, ~5 min):
  `analyzeHeadless <proj> microcosm -import build/mc_app.elf -processor Blackfin:LE:32:default -cspec default
  -scriptPath ghidra_scripts -preScript SetLRegsZero.java -preScript DefineRom.java
  -postScript SeedLinkFunctions.java -postScript FixSplitPrologues.java -postScript RecoverRomSwitches.java
  -postScript RomFixups.java -postScript DefineRom.java -postScript ExportXrefs.java <out>
  -postScript AsmAll.java <out>/asm.tsv -postScript ExportDecomp.java <out>`
* `SetLRegsZero` (CCES ABI: L0–L3 = 0 → no circular-buffer noise), `DefineRom` (names/types ~30 ROM helpers, float
  compares return in CC, disables non-return discovery), `RomFixups` (one-halfword ROM bodies so f_add/f_sub stay
  apart), `SeedLinkFunctions` (now backs up over `Px = Ry` moves before LINK and seeds already-disassembled code →
  171 functions in the DDR preset code), `FixSplitPrologues`, `RecoverRomSwitches` (23/23 ROM sparse switches).
* SLEIGH: ROM switch helper `JUMP.A 0x04022A84` modelled as table lookup + indirect branch (`sleigh/bfin_plus.sinc`).
  cspec: stack arguments at `[SP+12]`, 64-bit return in R1:R0 (`sleigh/blackfin.cspec`, installed copy in the
  extension).
* Query tools: `tools/ghq.sh dec|asm|range|all OUT ADDR…` (read-only), `ghidra_export/asm.tsv` (every instruction).
  Note: in zsh pass address lists via `xargs` (unquoted `$var` is not word-split).

### Q1 — vtables / modules: answered

Each vtable = {dtor, deleting dtor, process}. `0x11B00C7C` → `FUN_080BA72C` = 12-voice granular engine (instance
`0x08006450`); `0x11B00E74` → `FUN_11A08F54` = **phrase looper** (instance `0x0800C480`). Reverb is not a module:
it is inside the main process (`FUN_11A02C94` candidate). Signal chain order in `voice_engine.md`.

### Q2 — preset selection: mostly answered

PC → `FUN_080DF6FC` → `FUN_080D7058` (pending) → `FUN_080DCE78` → `FUN_080E0640(effect, variant)` → descriptor
`0x1190173C[effect*4+variant]`, apply callback `desc+8` runs once; step clock `FUN_080E06B6` advances
`(tick/div) % desc.steps`. All 44 apply callbacks + step counts tabulated (`preset_registrations.tsv`); they live in
the DDR code `0x8C040900–0x8C055A10` and drive the engine through ~40 setter calls, with per-effect step logic in
L2 (e.g. ARP `FUN_080CAC9A`: steps = int(Activity·7)+1). Effect order assumed = PC chart order (inference).

### Q3 — voice struct: partially answered

Grain trigger `FUN_080B8C68` and render `FUN_080B93DC` read; field map in `voice_engine.md` (length, start,
direction, speed mode 1×/2×/4×/fractional, window shapes {flat, decay, triangle, rise, sine, trapezoid}, L/R gains,
onset-follow, repeat interval modes). Record buffer 0x180000 samples. Not yet: inner interpolation loop, bit-crusher,
per-voice filter internals.

### Q4 — knob mapping: answered for the global layer

Full CC table, knob objects, primary/shift functions and curves in `controls.md`: Filter `0.74·x/0.5` knee at 0.5,
Resonance `min(0.9x,0.9)`, Space/Mix/LoopLevel/ModDepth dead-zone `clamp(1.2x−0.1)`, Space quantised to 32 steps,
reverb mode `clamp(int(4x),0,3)`, looper speed piecewise curve, Mix/Space crossfade law, 256-sample gain ramps.
Activity and Repeats are interpreted per preset inside the step callbacks (to be read per effect).

### Open (next pass)

1. Per-effect step callbacks (11 large L2 functions + DDR helpers) → exact behaviour of Activity/Repeats/Shape per preset.
2. Reverb (`FUN_11A02C94`, tables at `0x8C000054/60` stride 40 bytes), pitch-mod delay `FUN_11A08298`, global LPF
   (`app+0x4760` → where applied), per-voice filter `0x11A07xxx`, bit-crush.
3. Voice inner loop / interpolation; onset detector `0x0800D078` (`FUN_080C0BE8/0C28` attack/release).
4. Verify effect-group order against manual-specific traits (e.g. TUNNEL-C/WARP-B band-pass, *-D bit-crush).

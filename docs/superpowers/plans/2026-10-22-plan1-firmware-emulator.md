# Plan 1 — Firmware emulator and reference renderer

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Run the Microcosm v1.13 firmware's real audio path on the Mac and render reference WAVs from input audio plus MIDI-style control messages.

**Architecture:** `bfin-emu` wraps the icicle-emu p-code VM around our Blackfin+ SLEIGH spec (the same semantics Ghidra decompiles with), loads `re/build/mc_app.elf`, stubs peripherals and the missing boot-ROM routines (HLE), and boots the firmware to its post-init state without running FreeRTOS. `mc-ref` is a CLI on top that injects MIDI bytes through the firmware's own MIDI parser, feeds 16-sample blocks into the audio DMA buffer, calls the audio callback and collects output.

**Tech Stack:** Rust 1.99 (Homebrew), macOS arm64, icicle-emu (git, Apache-2.0), `hound` (WAV), `clap` (CLI), `anyhow`/`thiserror`. Ghidra 12.1.4 headless for the differential check.

**Spec:** `docs/superpowers/specs/2026-10-22-microcosm-vst3-design.md` (milestones 1–2 and the emulator self-check). Firmware facts: `re/NOTES.md`, `re/findings/` (written by the reversing pass; read before Tasks 4–7).

Plans 2 (plugin shell + UI) and 3+ (DSP per effect) are separate documents.

## Global Constraints

- Platform: macOS arm64, Rust stable 1.99; workspace at the project root `/Users/joshsummitt/Desktop/MC_fw_v_1_13`.
- "No firmware code, binary data or ROM contents in the plugin": `bfin-emu` and `mc-ref` are local tools; no plugin crate may depend on them or `include_bytes!` anything under `re/`. The ELF path is a runtime argument (`--elf`, default `re/build/mc_app.elf`).
- Firmware audio format (observed): 48 kHz, 16-sample blocks, 1.31 fixed point, saturating.
- SLEIGH spec source of truth: `~/Library/ghidra/ghidra_12.1.4_PUBLIC/Extensions/Blackfin/data/languages/blackfin.slaspec` (+ `re/sleigh/bfin_plus.sinc`). Copy the language directory into `crates/bfin-emu/sleigh/` so the build does not depend on the Ghidra install.
- Every emulator stop on an unknown ROM address, unmapped MMR read or instruction budget must be an `Err` naming the PC and address, never a silent zero.
- Every HLE ROM routine cites its evidence (call sites, argument shapes) in a doc comment and in `re/findings/rom-routines.md`.

## Review Focus

- A ROM routine the audio path calls but we have not implemented → `EmuError::UnimplementedRom { pc, target }` (test in Task 3).
- A firmware polling loop on a peripheral flag that never becomes ready → instruction budget exhausted with the loop PC reported, not a hang (test in Task 3).
- Input WAVs that are mono, not 48 kHz, or exceed ±1.0 → mono is duplicated to both channels, non-48 kHz is rejected with a clear message, out-of-range samples saturate to the 1.31 range (tests in Task 6).
- Rendering the same input twice → byte-identical output (determinism, including any firmware PRNG state; test in Task 6).
- A long render (60 s, the looper maximum) → finishes without unbounded memory growth and reports speed (test in Task 6).

---

### Task 1: Workspace and SLEIGH-on-icicle feasibility

**Files:**
- Create: `.gitignore`, `Cargo.toml` (workspace), `crates/bfin-emu/Cargo.toml`, `crates/bfin-emu/src/lib.rs`, `crates/bfin-emu/sleigh/` (copied language dir), `crates/bfin-emu/tests/decode.rs`

**Interfaces:**
- Produces: `bfin_emu::Machine::load_elf(path: &Path) -> anyhow::Result<Machine>`; `Machine::disasm(&self, addr: u32) -> anyhow::Result<(String, u32)>` (text, length in bytes); `Machine::step(&mut self) -> Result<(), EmuError>`; `Machine::reg(&self, r: Reg) -> u32`, `Machine::set_reg(&mut self, r: Reg, v: u32)`, `Machine::pc()/set_pc()`; `enum Reg { R(u8), P(u8), SP, FP, I(u8), M(u8), B(u8), L(u8), RETS, LC0, LC1, ASTAT }`.

- [ ] **Step 1:** `git init`; `.gitignore` = `target/`, `.superpowers/`, `re/ghidra_project/`, `*.wav` outside `tests/fixtures/`. Commit the existing `docs/` and `re/` (minus ignored) as the first commit.
- [ ] **Step 2: Write the failing tests** in `crates/bfin-emu/tests/decode.rs`:

```rust
#[test] fn decodes_blackfin_plus_ldimm() {   // observed bytes da00 1190 01a4 0000
    let m = Machine::load_elf(elf()).unwrap();
    let (txt, len) = m.disasm(0x080c58ca).unwrap();
    assert_eq!(len, 8); assert!(txt.contains("R0") && txt.to_lowercase().contains("0x119001a4"));
}
#[test] fn executes_ldimm() {
    let mut m = Machine::load_elf(elf()).unwrap();
    m.set_pc(0x080c58ca); m.step().unwrap();
    assert_eq!(m.reg(Reg::R(0)), 0x119001a4); assert_eq!(m.pc(), 0x080c58d2);
}
#[test] fn decodes_link() { let m = Machine::load_elf(elf()).unwrap(); assert!(m.disasm(0x11a03d20).unwrap().0.starts_with("LINK")); }
```
`elf()` returns `env!("CARGO_MANIFEST_DIR")/../../re/build/mc_app.elf`.
- [ ] **Step 3:** Run `cargo test -p bfin-emu` → FAIL (no `Machine`).
- [ ] **Step 4:** Implement `Machine` on icicle-vm: compile the copied `blackfin.slaspec` with icicle's `sleigh` crate at build/run time, register a bare-metal Blackfin arch (32-bit LE, PC register `PC`, SP `SP`), map every ELF `PT_LOAD` segment (filesz bytes, zero to memsz).
  **Gate:** if icicle's SLEIGH compiler cannot compile the spec (unsupported `globalset`/context features, etc.) after reasonable fixes, record the error in `re/findings/emulator-backend.md` and switch backend: decode with Ghidra's C++ SLEIGH via the `sleigh-sys` crate loading the Ghidra-compiled `blackfin.sla`, and interpret the resulting p-code with a small interpreter in `crates/bfin-emu/src/pcode.rs`. The public `Machine` API above stays identical either way.
- [ ] **Step 5:** Run `cargo test -p bfin-emu` → 3 PASS.
- [ ] **Step 6:** Commit `feat(bfin-emu): load firmware ELF and execute Blackfin+ instructions`.

### Task 2: Calls, memory access and run limits

**Files:**
- Modify: `crates/bfin-emu/src/lib.rs`
- Create: `crates/bfin-emu/src/error.rs`, `crates/bfin-emu/tests/call.rs`

**Interfaces:**
- Consumes: Task 1 `Machine`.
- Produces: `Machine::read_u8(&self, a: u32) -> u8`, `Machine::read_u32(&self, a: u32) -> u32`, `write_u32`, `read_bytes(&self, a: u32, n: usize) -> Vec<u8>`, `write_bytes(&mut self, a: u32, b: &[u8])`; `Machine::call(&mut self, func: u32, args: &[u32], budget: u64) -> Result<u32, EmuError>` (Blackfin ABI: args in R0, R1, R2, rest on stack with 12-byte arg save area; RETS = sentinel `0xFFFF_FFF0`; returns R0); `enum EmuError { Budget { pc: u32, executed: u64 }, UnimplementedRom { pc: u32, target: u32 }, UnmappedRead { pc: u32, addr: u32 }, UnmappedWrite { pc: u32, addr: u32 }, Decode { pc: u32 } }`; `Machine::insn_count(&self) -> u64`.

- [ ] **Step 1: Failing tests** (`tests/call.rs`):

```rust
#[test] fn call_trivial_setter() {           // FUN_11a0177a: *(p+0x40) = v
    let mut m = load(); let obj = 0x0800_4000;
    m.call(0x11a0177a, &[obj, 0xdead_beef], 1000).unwrap();
    assert_eq!(m.read_u32(obj + 0x40), 0xdead_beef);
}
#[test] fn budget_reports_pc() {
    let mut m = load();
    let e = m.call(0x080e0fb8, &[], 5000).unwrap_err();   // contains an infinite loop
    assert!(matches!(e, EmuError::Budget { executed: 5000, .. }));
}
#[test] fn rom_call_is_error() {             // FUN_11a03d20 path calls CALL.A 0x0402xxxx eventually
    let mut m = load();
    let e = m.call(0x04022ea8, &[0x0800_4000, 0, 0x40], 100).unwrap_err();
    assert!(matches!(e, EmuError::UnimplementedRom { target: 0x04022ea8, .. }));
}
```
- [ ] **Step 2:** `cargo test -p bfin-emu --test call` → FAIL.
- [ ] **Step 3:** Implement. The ROM range `0x0400_0000..0x0408_0000` is executable-trapped: entering it looks up an HLE table (`HashMap<u32, RomFn>`, empty for now) else returns `UnimplementedRom`. Memory outside ELF segments and outside the MMR window (Task 3) → `Unmapped*`. Stack: set SP to top of L1 scratch `0x11B0_2000` minus 64 if the caller has not set it.
- [ ] **Step 4:** Tests PASS.
- [ ] **Step 5:** Commit `feat(bfin-emu): function calls, budgets, explicit errors`.

### Task 3: ROM HLE and peripheral (MMR) stubs

**Files:**
- Create: `crates/bfin-emu/src/rom.rs`, `crates/bfin-emu/src/mmr.rs`, `crates/bfin-emu/tests/rom.rs`, `re/findings/rom-routines.md`, `re/tools/rom_calls.py`

**Interfaces:**
- Consumes: Task 2.
- Produces: `pub type RomFn = fn(&mut Machine) -> Result<(), EmuError>` (reads args from R0–R2/stack, writes R0, returns to RETS); `rom::install_all(&mut Machine)`; `Machine::set_mmr_handler(Box<dyn MmrHandler>)` with `trait MmrHandler { fn read(&mut self, addr: u32, size: u8) -> Option<u32>; fn write(&mut self, addr: u32, size: u8, v: u32) -> bool; }`; `mmr::DefaultMmr` (records writes, returns configured values, unknown reads → `None` → `UnmappedRead`).

- [ ] **Step 1:** Write `re/tools/rom_calls.py` (run with `python3 -I`): from `re/ghidra_export/xrefs.tsv` list every distinct `0x040xxxxx` call target, its caller count and 3 sample call sites; run it and paste the table into `re/findings/rom-routines.md`.
- [ ] **Step 2:** For each target on the audio path (start with `0x040201c4`, `0x04022ea8`, `0x0401730c`, `0x0401acfc`, `0x04018634`), read call sites in `re/ghidra_export/decomp.c`, write the inferred contract plus evidence into `rom-routines.md`. Known inferences to verify: `0x040201c4(dst, src, nbytes)` memcpy; `0x04022ea8(dst, value, nbytes)` memset.
- [ ] **Step 3: Failing tests** in `tests/rom.rs`, one per implemented routine, asserting the contract on emulator memory, e.g.:

```rust
#[test] fn rom_memcpy() {
    let mut m = load(); rom::install_all(&mut m);
    m.write_bytes(0x0800_5000, &(0u8..64).collect::<Vec<_>>());
    m.call(0x040201c4, &[0x0800_6000, 0x0800_5000, 0x40], 100).unwrap();
    assert_eq!(m.read_bytes(0x0800_6000, 64), (0u8..64).collect::<Vec<_>>());
}
```
- [ ] **Step 4:** Implement the routines in `rom.rs`; for any whose contract is uncertain, add `// CONFIDENCE: low` and a test that pins the chosen behaviour.
- [ ] **Step 5:** Implement `DefaultMmr`: BF70x system MMRs `0x2000_0000..0x3000_0000` and core MMRs `0x1FC0_0000..0x2000_0000` are routed to the handler; the handler is told values to return for named addresses via `DefaultMmr::set(addr, value)`.
- [ ] **Step 6:** `cargo test -p bfin-emu` PASS. Commit `feat(bfin-emu): ROM HLE and MMR stubs`.

### Task 4: Boot to the post-init state

**Files:**
- Create: `crates/bfin-emu/src/boot.rs`, `crates/bfin-emu/tests/boot.rs`, `re/findings/emulator-boot.md`

**Interfaces:**
- Consumes: Tasks 2–3.
- Produces: `bfin_emu::boot::boot(elf: &Path) -> anyhow::Result<Machine>` returning a machine whose firmware objects are constructed and audio callbacks registered, with RTOS functions HLE'd.

- [ ] **Step 1: Failing test** (all values observed in `re/NOTES.md`):

```rust
#[test] fn boot_registers_audio_callback_and_modules() {
    let m = boot::boot(&elf()).unwrap();
    assert_eq!(m.read_u32(0x1190195c), 0x11a03d20);           // audio callback ptr
    assert_eq!(m.read_u8(0x11b0060c), 2);                     // module count
    assert_eq!(m.read_u32(m.read_u32(0x11902cc0)), 0x11b00c7c); // module 0 vtable (12-voice engine)
}
```
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement `boot`: run from the ELF entry `0x11A00000` (C runtime: data init, global constructors incl. the list at `0x080DDEC4`) until `main` hands off to FreeRTOS; HLE the FreeRTOS calls used by the init task (`FUN_080e67ce`/`FUN_080e6910` task create → record entry and return a handle; `FUN_080e4b2c`/`FUN_080e4a74` queue/semaphore create → handle; `FUN_080e528a` take → success; `FUN_080e72f0` delay → return); then call the Init_Task body `FUN_080e0d68` directly. Answer each peripheral poll that blocks boot by adding the needed `DefaultMmr::set` with a comment naming the register (BF70x HRM). Document every stub and the boot sequence in `re/findings/emulator-boot.md`.
- [ ] **Step 4:** Test PASS. Commit `feat(bfin-emu): boot firmware to post-init state`.

### Task 5: One audio block in, one block out

**Files:**
- Create: `crates/bfin-emu/src/audio.rs`, `crates/bfin-emu/tests/audio.rs`, `re/findings/audio-io.md`

**Interfaces:**
- Consumes: Task 4 `boot`.
- Produces: `bfin_emu::audio::process_block(m: &mut Machine, input: &[[i32; 2]; 16]) -> Result<[[i32; 2]; 16], EmuError>` (1.31 L/R frames in, out).

- [ ] **Step 1:** Discovery (record in `audio-io.md`): input is read from `0x11800590 + idx*0x80` with `idx = byte@0x11902b80` as 16 interleaved L/R `i32` pairs and negated on read (observed in `FUN_11a02f48`). Find the output buffer by running `FUN_11a03d20` once with a known input and logging writes into L1/L2 DMA-looking regions, then confirm by reading the code that writes them; note any negation/scaling and how `idx` toggles.
- [ ] **Step 2: Failing tests:**

```rust
#[test] fn silence_in_silence_out() { let mut m = boot(); for _ in 0..100 { assert_eq!(process_block(&mut m, &[[0;2];16]).unwrap(), [[0;2];16]); } }
#[test] fn impulse_produces_output() {   // impulse 0.5 FS, then 3000 silent blocks (1 s); some output sample is non-zero
    let mut m = boot(); let mut imp = [[0;2];16]; imp[0] = [0x4000_0000; 2];
    let mut any = process_block(&mut m, &imp).unwrap().iter().any(|f| f[0] != 0);
    for _ in 0..3000 { any |= process_block(&mut m, &[[0;2];16]).unwrap().iter().any(|f| f[0] != 0); }
    assert!(any);
}
#[test] fn block_cost_is_bounded() { let mut m = boot(); let c0 = m.insn_count(); process_block(&mut m, &[[0;2];16]).unwrap(); assert!(m.insn_count() - c0 < 200_000); }
```
(200 000 ≈ the BF70x cycle budget for 16 samples at 400 MHz with margin; adjust only with evidence in `audio-io.md`.)
- [ ] **Step 3:** Run → FAIL. Implement `process_block`: write input to the current input slot, call `0x11a03d20` with budget 2 000 000, read the output slot, advance `idx` the way the DMA ISR does.
- [ ] **Step 4:** Tests PASS. Commit `feat(bfin-emu): process audio blocks through firmware`.

### Task 6: `mc-ref` CLI renderer

**Files:**
- Create: `crates/mc-ref/Cargo.toml`, `crates/mc-ref/src/main.rs`, `crates/mc-ref/src/wav.rs`, `crates/mc-ref/tests/cli.rs`, `tests/fixtures/` (generated in tests, not committed audio)

**Interfaces:**
- Consumes: `boot::boot`, `audio::process_block`, Task 7's `midi::send` (wire after Task 7; until then `--midi` errors "not yet supported").
- Produces: binary `mc-ref render --elf <path> --in <in.wav> --out <out.wav> [--tail-secs <f32>=2.0] [--midi "<events>"]`; output is 48 kHz stereo 32-bit float WAV. Library fns in `wav.rs`: `f32_to_q31(x: f32) -> i32` (saturating, `x*2^31` clamped to `[i32::MIN, i32::MAX]`), `q31_to_f32(x: i32) -> f32`.

- [ ] **Step 1: Failing tests:** `f32_to_q31(1.5) == i32::MAX`, `f32_to_q31(-2.0) == i32::MIN`, `q31_to_f32(f32_to_q31(0.25)) == 0.25`; CLI: 1 s silence in → output length 1 s + 2 s tail, all zero; mono input accepted and produces 2 channels; 44.1 kHz input exits non-zero with message containing "48000"; rendering the same 2 s impulse file twice gives byte-identical outputs; a 60 s render completes and prints "realtime factor" to stderr.
- [ ] **Step 2:** Run → FAIL. Implement with `hound` and `clap`.
- [ ] **Step 3:** Tests PASS. Commit `feat(mc-ref): WAV reference renderer`.

### Task 7: Drive the firmware with MIDI

**Files:**
- Create: `crates/bfin-emu/src/midi.rs`, `crates/bfin-emu/tests/midi.rs`, `re/findings/midi-input.md`
- Modify: `crates/mc-ref/src/main.rs` (parse `--midi`)

**Interfaces:**
- Consumes: Tasks 4–6.
- Produces: `bfin_emu::midi::send(m: &mut Machine, bytes: &[u8]) -> Result<(), EmuError>`; `--midi` syntax: comma-separated `pc:<0-127>`, `cc:<num>=<val>`, each optionally prefixed `@<seconds>:` (default `@0:`); channel 1.

- [ ] **Step 1:** Discovery (record in `midi-input.md`, using `re/findings/` from the reversing pass if it already covers it): from the UART RX task `FUN_080f0000`, find the function that consumes one received MIDI byte and the function that dispatches complete CC/PC messages; find the state each writes (current preset index, knob values).
- [ ] **Step 2: Failing tests** (manual p.20–21: PC #21 = MOSAIC A is program number 20; CC 9 = Mix):

```rust
#[test] fn program_change_changes_preset_state() { let mut m = boot(); let a = snapshot_preset(&m); midi::send(&mut m, &[0xC0, 20]).unwrap(); run_blocks(&mut m, 10); assert_ne!(snapshot_preset(&m), a); }
#[test] fn different_presets_render_differently() { /* same 1 s pluck-like burst through pc 20 (MOSAIC A) and pc 36 (PATTERN A): outputs differ */ }
#[test] fn mix_zero_is_dry() { /* cc 9=0: output ≈ input (allow the fixed polarity/gain found in Task 5), every sample within 2^-20 */ }
```
`snapshot_preset` reads the preset variable found in Step 1.
- [ ] **Step 3:** Run → FAIL. Implement `send` by calling the byte consumer per byte (then the dispatcher/control-event handler the RTOS task would run). Wire `--midi` events into `mc-ref` at block granularity.
- [ ] **Step 4:** Tests PASS. Commit `feat: drive firmware presets and knobs over MIDI`.

### Task 8: Emulator self-check against Ghidra's emulator

**Files:**
- Create: `re/ghidra_scripts/RunBlockPcodeEmu.java`, `crates/bfin-emu/src/snapshot.rs`, `crates/bfin-emu/tests/differential.rs`, `re/findings/emulator-selfcheck.md`

**Interfaces:**
- Consumes: Tasks 4–5.
- Produces: `Machine::save_snapshot(&self, dir: &Path)` / `Machine::load_snapshot(elf, dir)` (registers as JSON + raw dumps of every written RAM region).

- [ ] **Step 1:** Ghidra script: given a snapshot dir, load it into Ghidra's `PcodeEmulator` (same Blackfin language), call `0x11a03d20` with ROM addresses hooked to the same HLE semantics (port the few routines on the path), write the post-call memory dump.
- [ ] **Step 2: Failing test** (`#[ignore]`-gated on Ghidra being installed, run explicitly): after boot + MIDI `pc:20` + 32 warm-up blocks, snapshot; run one block in `bfin-emu` and in Ghidra; all written memory regions are byte-identical.
- [ ] **Step 3:** Run `cargo test -p bfin-emu --test differential -- --ignored` → FAIL, implement, → PASS. Any mismatch is root-caused (icicle vs Ghidra p-code semantics) and documented in `emulator-selfcheck.md`.
- [ ] **Step 4:** Commit `test: differential check of bfin-emu against Ghidra p-code emulator`.

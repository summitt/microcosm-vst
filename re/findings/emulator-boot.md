# Emulator boot: from the ELF entry to the post-init state

Implemented in `crates/bfin-emu/src/boot.rs`: `boot::boot(elf)`, `boot::boot_with_mmr`, the
pieces `boot::prepare` and `boot::run`, `boot::boot_mmr` (peripheral answers) and `boot::tasks`
(FreeRTOS task list). Tests are in `crates/bfin-emu/tests/boot.rs`.

The result is a `Machine` in which:
- the C runtime and every global constructor have run;
- `main` has created its kernel objects and Init_Task, and stopped at `vTaskStartScheduler`;
- the Init_Task body (FUN_080e0d68) has run to completion on its own FreeRTOS stack.

No interrupt is ever taken, and no task other than Init_Task runs. Boot is deterministic: it
reads no host clock, randomness or environment. Every run takes exactly 32 444 909 instructions,
185 245 of them before vTaskStartScheduler. `boot_is_deterministic` compares two complete memory
images.

Observed state after boot:

| What | Address | Value |
|---|---|---|
| Audio callback pointer (registered by FUN_11a01df4 via FUN_080e0a04) | 0x1190195C | 0x11A03D20 |
| Module count | 0x11B0060C | 2 |
| Module 0 vtable (12-voice granular engine, ctor FUN_080bfb52) | `*[0x11902CC0]` | 0x11B00C7C |
| Crossfade tables (Kaiser beta = 15, 800 points split into two halves) | 0x08002194 / 0x080027D4 | rise[0] = 0x18B3, rise[399] = 0x7FFFA0CB |
| Grain fade tables (400 points split into two halves) | 0x08003A94 / 0x08003DB4 | |
| FatFs volume 0 (`FatFs[0]`) | 0x119037F8 | NULL (see f_mount) |

FreeRTOS tasks after boot, from `boot::tasks`, which walks pxReadyTasksLists at 0x118034C8:

| Name (10 chars) | Entry | Priority | TCB |
|---|---|---|---|
| Init_Task | 0x080E0D68 | 6 (7 clamped) | 0x08087560 |
| UART_RX_H | 0x080F0000 | 6 | 0x0808B628 |
| UART_TX_H | 0x080E0A2C | 6 | 0x0808F510 |
| Jack Even | 0x080E0CAC | 5 | 0x080933F8 |
| IO Handle | 0x080E0B28 | 4 | 0x0809C168 |
| Control E | 0x080E0C64 | 3 | 0x080A0050 |
| Audio_Pro | 0x080E0A74 | 2 | 0x080125C0 (static TCB) |
| SD Read | 0x080E0CF0 | 1 | 0x08098280 |

## Boot sequence

1. **Load.** The ELF PT_LOAD segments are mapped, except the boot ROM. All ROM HLE routines are
   installed, plus the boot hooks below and the `boot_mmr` peripheral model. PC is set to the ELF
   entry 0x11A00000.
2. **Map the rest of L1.** The ELF covers only part of L1. The startup's L1 parity scrub
   FUN_11a014b8 reads and rewrites every word of each bank, which gives the bank sizes:

   | Bank | Start | Size |
   |---|---|---|
   | Data A | 0x11800000 | 0x2000 words |
   | Data B | 0x11900000 | 0x2000 words |
   | Scratch | 0x11B00000 | 0x800 words |
   | Instruction | 0x11A00000 | 0x4000 words |

   So 0x11803800..0x11808000, 0x11903800..0x11908000 and 0x11A0C000..0x11A10000 are mapped
   as zeroed RAM. They are needed for:
   - the startup stack, `SP = 0x11803FFC`;
   - the C heap, 0x11903800 (0x7FC bytes), from the heap table at 0x11902528.
3. **Startup at entry.**
   - FUN_11a00684 clears the CPLB-enable bits in DMEM_CONTROL and IMEM_CONTROL.
   - It writes 0x2778001 to 0x1FC0A000.
   - It writes the event vector table, EVT2.. at 0x1FC02008, with EVT15 = 0x11A000CA.
   - FUN_11a014b8 runs the L1 parity scrub.
   - FUN_080efef8 and FUN_080effa8 fill the interrupt dispatch table at 0x11B00000.
4. **`RAISE 15; RETI = 0x11A000C8; RTI`** at 0x11A000BC. Interrupt entry is not emulated, so a
   hook at 0x11A000BC jumps straight to the IVG15 vector it reads from EVT15 (0x1FC0203C). The
   rest of the runtime runs from there.
5. **IVG15 code at 0x11A000CA.**
   - FUN_080fa294 installs 4 handlers.
   - It writes 0x1FC00010 and 0x1FC01010.
   - FUN_11a002a8 sets up the CPLBs: DCPLB_ADDR/DATA at 0x1FC00100 and 0x1FC00200, ICPLB at
     0x1FC01100 and 0x1FC01200.
   - FUN_080ee27c calls adi_initComponents, which returns 0.
   - FUN_080ef3bc runs the global constructors listed at `*0x1190254C`. Among them is the
     12-voice engine ctor FUN_080bfb52, which calls the window generator.
   - Then `main` (FUN_080e1fe8 -> FUN_080e20ae -> FUN_080e1008).
6. **main** creates its objects with the firmware's own FreeRTOS code:
   - two mutexes;
   - the "AutoReload" timer;
   - Init_Task (2000 words, priority 7, clamped to 6).

   It then calls vTaskStartScheduler at 0x080E686A. `boot::run` stops there and does not
   execute it.
7. **Init_Task.** `boot::run` takes pxCurrentTCB (0x11901EF4; this must be Init_Task) and
   recovers its entry and stack top from the initial frame that pxPortInitialiseStack built:
   - the frame is 0xBC bytes;
   - the entry is at `top - 0x10`.

   It then sets SP to that stack top and calls FUN_080e0d68(0). The task runs:
   - power service init, `adi_pwr(0, 25 MHz)`;
   - creation of five queues and a semaphore;
   - f_mount (hooked);
   - creation of the other seven tasks;
   - FUN_11a05b34, FUN_11a01df4 (registers the audio callback), FUN_11a0b2f0, FUN_080c011c,
     FUN_11a04f2e, FUN_080d6022/38/4e, FUN_080d5ff2 and FUN_080e1934;
   - the AutoReload timer start.

   It finally reaches `vTaskDelayUntil(&x, 0xFFFFFFFF)` (hooked: returns), after which the body
   returns.
8. **Power-up control state (Task 7).** `boot::run` then runs the first 1 ms RTOS timer tick
   (`boot::timer_tick`, which enters normal mode and requests the power-up preset 20) and silent
   audio blocks with their ticks until the control layer has scanned every pot once (93 blocks).
   Details: `midi-input.md` §3. The figures above (instruction counts, "no task other than
   Init_Task runs") describe the state before this step.

## Stubs (HLE) used by boot

Hooks can now trap any address, not only the ROM. `Machine::hook` / `hook_rom` take a handler,
`run_until` / `call` trap the hooked addresses, and the handler returns to RETS.

| Address | Replaces | Behaviour | Why |
|---|---|---|---|
| 0x11A000BC | `RAISE 15` … `RTI` | PC = `[EVT15]` | interrupt entry not emulated |
| 0x080E528A | xQueueSemaphoreTake(sem, ticks) | R0 = pdTRUE | would block and yield (`RAISE 14`) with no scheduler. Called 80 times during boot: 79 times on 0x11903124 through the OSAL SemPend FUN_080ee642 (probably the TWI/codec driver's transfer-done semaphore, which an ISR would give), and once on 0x1190302C through xSemaphoreTakeRecursive |
| 0x080E72F0 | vTaskDelayUntil | return | Init_Task's final infinite delay |
| 0x080D2A38 | FatFs f_mount(fs, "", 1) | R0 = FR_OK; FatFs[0] stays NULL | see below |
| 0x080E20E8 | vAssertCalled(file, line) | `EmuError::Firmware` "configASSERT failed at file:line" | would spin forever |
| 0x11A008F4 | fatal-error handler (saves R0-R2/RETS at 0x118037F0, then IDLE) | `EmuError::Firmware` "fatal error (r0, r1, r2)" | would idle forever (e.g. `operator new` failing in FUN_080ef210) |
| 0x080E686A | vTaskStartScheduler | boot stops here, never executed | |

**FreeRTOS objects are not stubbed (deviation from the brief).** The brief proposed HLE for
xTaskCreate (FUN_080e6910), xTaskCreateStatic (FUN_080e67ce), xQueueCreate (FUN_080e4b2c) and
xQueueGenericCreate (FUN_080e4a74), each returning a handle. Instead the firmware's own
implementations run. Before the scheduler starts they only allocate and link (pvPortMalloc, list
inserts) and never yield, so they work unchanged. They also produce genuine TCBs, queues and
semaphores, which later native code (ISRs giving semaphores, Audio_Process waiting on its
notification) can use. Fake handles would break that code. Task entries are still recorded:
`boot::tasks` reads them back from the kernel's ready lists.

**f_mount.** Init_Task loops `do { r = f_mount(&fs, "", 1); } while (r != 0)`. Mounting
identifies an SD card through the MSI host. That host is a DesignWare-style SD controller at
0x20076000, recognisable from its layout:
- CMD at +0x2C, with start bit 31 and update-clock-only bit 21 (0x80200000);
- RINTSTS at +0x44, bit 12 = HLE;
- CLKDIV at +0x08, CLKENA at +0x10.

FUN_080e8f8a polls CMD bit 31 with an LC = 0xFFFFFFFF loop. Emulating this would need a full SD
card model plus a FAT image. Instead the hook returns FR_OK without registering the volume, so
FatFs[0] stays NULL and every later FatFs call returns FR_NOT_ENABLED before it touches the disk.
The boot therefore behaves as if the SD card held no files: the presets, config and loops on the
card are absent.

## Peripheral reads (`boot_mmr`)

The list was found by booting with unknown MMR reads treated as errors and recording the PC of
each one. All values are 0 except IPEND. `DefaultMmr` records every write, but only a register
listed here reads back what the firmware wrote (narrow writes merge into the 32-bit value); a write
to any other address does not make it readable, so an unknown read always stops with
`UnmappedRead`. Write-1-to-clear status registers (W1C below) clear the bits written as 1.
Until the final review fix, every written address read back its last write: the 13 registers the
firmware writes before reading (EVT3, EVT15, 0x20004000, TWI_MSTRCTL / MSTRSTAT, the 0x2004E000
pair, SPI CTL / RXCTL / TXCTL, 0x2005F004 / 0x2005F010, 0x20074000, the two DMA STATs) were
found with a probe handler and are now listed explicitly. The two W1C registers that differ
(TWI_MSTRSTAT read 0x3E, DMA STAT read 7, i.e. "all flags set") now read 0; renders before and
after the change are byte-identical (final-fix-report.md).

| Register (inferred) | Address | Value | Read by / evidence |
|---|---|---|---|
| DMEM_CONTROL | 0x1FC00004 | 0 | FUN_11a00684, CPLB setup (core MMR layout) |
| IMEM_CONTROL | 0x1FC01004 | 0 | same |
| EVT3 / EVT15 | 0x1FC0200C / 0x1FC0203C | 0 | written by the startup; EVT15 read by `enter_ivg15`, EVT3 by the vector-install helper FUN_080efe6a (returns the old vector) |
| IPEND | 0x1FC02108 | 0x8000 | critical-section helpers FUN_080edfc0 / FUN_080ee004 test `IPEND & ~0x8010` for "task level"; the runtime runs at IVG15 |
| (L1 parity control?) | 0x20000060 | 0 | FUN_11a014b8: bit 16 clear means scrub L1 |
| CGU0_STAT | 0x20002008 | 0 | FUN_080f79f4: bit 0 clear means PLL off, so every clock equals CLKIN (25 MHz). The CGU0 base 0x20002000 is the descriptor at 0x119029D4; CTL MSEL is 0x7F00, DIV holds CSEL/SYSSEL/S0SEL/S1SEL/DSEL/OSEL |
| (control, name unknown) | 0x20004000 | 0 | FUN_080f91aa sets / clears bit 0 |
| SEC0_GCTL / SEC0_GSTAT | 0x20004400 / 0x20004404 | 0 | FUN_080f8c5a / FUN_080f8b58 |
| SEC0_SCTL[n], n = 1, 26, 32-35, 41-43, 48, 60, 62 | 0x20004800 + 8n | 0 | FUN_080f8d2c (core target, bits 24-27) and FUN_080f8f20 (enable, bit 0) when interrupts are installed (n < 0x6B) |
| PORTA_DATA | 0x2004000C | 0 | FUN_080ee9ce, called from the IO code at 0x11A0AF24: all inputs read low |
| PORTA/B/C_INEN | 0x20040024 / 0x200400A4 / 0x20040124 | 0 | FUN_080eed74 (ports at stride 0x80) |
| TWI_CTL / TWI_FIFOCTL | 0x2004A004 / 0x2004A028 | 0 | TWI reset FUN_080ebfb2 / FUN_080ebf60 (16-bit registers: IMSK +0x24, MSTRSTAT +0x18 = 0x3E W1C, ISTAT +0x20 = 0xFF W1C) |
| TWI_MSTRCTL | 0x2004A014 | 0 | read-modify-written by FUN_080ebd3c |
| TWI_MSTRSTAT (W1C) | 0x2004A018 | 0 | FUN_080ec19a; no transfer runs, so no error / busy flags |
| TWI_FIFOSTAT | 0x2004A02C | 0 (TX FIFO empty) | polled 70 times by the I2C byte loop at 0x080EBDDE |
| (name unknown) +0x0 / +0x4 / +0x20 | 0x2004E000 and 0x2004E080 | 0 | FUN_080eb252 / FUN_080eb090 |
| SPI_CTL / RXCTL / TXCTL | 0x20056004 / 0x20056008 / 0x2005600C | 0 | FUN_080e997c / FUN_080e94a6 / FUN_080e991c |
| SPI_STAT | 0x20056040 | 0 | adi_spi transfer start FUN_080ea488 (register block at 0x20056004) |
| (name unknown) | 0x2005F004 / 0x2005F010 | 0 | FUN_080ed34e |
| CTL of the peripheral at 0x20074000 | 0x20074000 | 0 | FUN_080e7f74 |
| status of the peripheral at 0x20074000 (W1C) | 0x2007400C | 0 | FUN_080e8014 (CTL = 0x2029, +8 = 0x2FFFF; +0xC written back to clear it); name unknown |
| DMA channel STAT (W1C bits 0-2, RUN bits 8-10) | 0x2007E030 / 0x2007F030 | 0 (idle) | SPORT driver FUN_080f522e before queueing a buffer |

Confidence:
- **medium**: SEC0, the GPIO ports, TWI, CGU0 and the core MMRs. Each access pattern matches the
  ADI register layout.
- **medium**: SPI CTL / RXCTL / TXCTL and the DMA STAT registers (ADI layouts).
- **low**: the L1 parity register, the 0x20004000, 0x2004E000, 0x2005F000 and 0x20074000
  blocks, and the choice of 0 as the "reset"
  value everywhere.

The BF70x HRM is not available locally, so register names come from usage. The real CGU setting
is programmed by the LDR's first block (the 4 KB init code), which the emulator does not run.
This only affects the firmware's clock bookkeeping, not the audio arithmetic.

## ROM routines resolved on the boot path

The boot stopped at each of these; details are in `rom-routines.md` §2a.
- **0x04022340 shl64**: medium.
- **0x04020E98 accum_div**: medium; rounding is low.
- **0x0401ADEC modff**: medium.
- **0x04018634 gen_window, implemented as Kaiser**: low (family).
- **Correction: 0x04021854 is the signed int-to-float conversion and 0x040218A0 the unsigned
  one.** Task 3 had them swapped. With the old labels, the firmware powf returned infinity for
  every base below 1.

## CPU (SLEIGH) fixes needed by boot

All of these are in `crates/bfin-emu/sleigh` and covered by `tests/decode.rs`. The test
`firmware_decodes_like_ghidra` checks all 112 034 instructions that Ghidra disassembled: before
the fixes 2151 mismatched; now 0 mismatch (formatting differences aside).

1. **LdStAbs (0xD800, 64-bit absolute load/store) took SZ/W/Z/REG from the wrong halfword.**
   - Cause: icicle's matcher does not advance the parent's offset past a subtable whose pattern
     is a `;` sequence (ABS32).
   - Example: `[0x1FC0A000] = R0` decoded as `W[..] = R0.H`.
   - Fix: the address halves are now matched inline.
2. **`[--SP] = RETS / A0.W / A1.W` did not decode.** The icicle SLEIGH compiler dropped these
   cases when they appeared as extra `|` terms. They are now separate constructors.
3. **LSETUPZ / LSETUPLEZ zero-trip loops ran the body once.**
   - The firmware depends on the skip: the CCES heap lookup FUN_080ef1ac(0) uses `LSETUPLEZ ...
     LC0 = P1` with P1 = 0. Without the skip it returned NULL, and `operator new` raised a fatal
     error during the constructors.
   - Fix, following PRM 8-132: a zero-trip setup sets LTn bit 0 and branches to the loop bottom.
     The bottom sees the bit, clears it, and skips the bottom instruction.
4. **AddSubAC0 (Dsp32Alu AOPC 25, rev 2.0) was missing.** These are `Rd = Rs + Rt + AC0` and
   `Rd = Rs - Rt + AC0 - 1`, used in 64-bit arithmetic at 0x11A079D6.
5. **Dsp32Mac MAC0 results and every Dsp32Mult MUL0 failed to decode, or decoded as the
   accumulate-only form.** Cause: icicle misreads the fields after `;` in a group that starts with
   a subtable. Affected sites include `R2 = A0` (0x11A07A24, on the boot path) and
   `R0 = R0.L * R1.L (FU)`. The fix starts those groups with a plain field.

Emulator limitation found along the way: icicle does not support self-modifying code. Rewriting
bytes it has already translated fails with SelfModifyingCode, which surfaces as `UnmappedWrite`.
Its translator also decodes ahead through zeroed memory, which reads as NOPs. Host code that
writes test programs must therefore use a fresh page for each program. The firmware never
modifies its own code during boot.

## Open points

- The SD card is absent in effect, so preset, config and loop files are missing. For
  card-dependent behaviour, an SD/FAT model or an HLE at the FatFs diskio layer is the next step.
- Interrupt-driven completions (TWI codec writes, SPI) are faked by the semaphore hook. Any data
  the firmware reads back from peripherals is zero.
- The window family of 0x04018634 (Kaiser vs Gaussian) is unconfirmed. The emulated tables
  change every grain crossfade and fade, so a hardware capture of one grain edge would settle it.
- `boot::tasks` reports Init_Task's entry and stack top as garbage after boot, because its
  initial frame has been overwritten by running it.

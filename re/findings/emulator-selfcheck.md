# Emulator self-check: bfin-emu against Ghidra's p-code emulator

Task 8 checks that bfin-emu executes the firmware the way Ghidra's own p-code emulator
(`ghidra.pcode.emu.PcodeEmulator`, Ghidra 12.1.4) does. Both run the same audio block from the
same snapshot. Their outputs are then compared byte for byte.

**Result: no difference.** One audio callback is 31 572 instructions and 93 HLE ROM calls. Every
register and every byte of every written memory page comes out identical in the two
emulators. Both run the same number of instructions and the same HLE calls. There was no
mismatch, so no bfin-emu fix and no regression test were needed.

What this proves: icicle and Ghidra execute the **same SLEIGH spec** the same way. It does not
prove that the spec matches the silicon. Spec correctness rests on the PRM-cited decode and
semantics tests in `crates/bfin-emu/tests/` (Ruling 16).

## 1. What runs

`crates/bfin-emu/tests/differential.rs`, `callback_matches_ghidra_pcode_emulator` (`#[ignore]`).

1. Setup. Boot, then engage (CC 102 = 127, as mc-ref does). Send MIDI `pc:20`. Run the silent
   pre-roll until the preset load completes (5 910 blocks; preset 20, MOSAIC A, is loaded). Then
   run 32 warm-up blocks of deterministic white noise at about -6 dBFS.
2. Start the next noise block with `audio::begin_block`. It writes the input into the ring and
   runs the `Audio_Process` task up to the entry of the audio callback 0x11A03D20 (PC =
   0x11A03D20, RETS = 0x080E0AB6). Save a snapshot there (`Machine::save_snapshot`).
3. bfin-emu runs from the snapshot point to RETS. The resulting state is saved as a second
   snapshot.
4. Ghidra runs `re/ghidra_scripts/RunBlockPcodeEmu.java` headless. The script loads the first
   snapshot into a `PcodeEmulator`, runs to RETS and writes its own snapshot.
5. The two result snapshots are compared. PC and every register are compared by name. Memory is
   compared on every page dumped by either side, where a page one side did not dump reads as
   zero there.

Snapshot format (`crates/bfin-emu/src/snapshot.rs`):
- `registers.json` holds every register in the spec's register space, as `name`, spec
  `offset`, `size` and hex `value`, excluding the decode context `contextreg`.
- `memory.json` plus `mem_XXXXXXXX.bin` hold the raw bytes of every *written* page, meaning
  every page icicle has backed with physical memory. That is the loaded ELF image, the
  firmware's writes and the L1 stacks: 3.3 MiB in 18 regions, not the sparse multi-GiB DDR
  space.
- Pages that the ELF maps only in part, at segment edges, are dumped byte-exact without their
  unmapped bytes. `Machine::load_snapshot(elf, dir)` maps whatever the ELF does not declare and
  restores everything. `snapshot_round_trip_reproduces_a_block` checks that a loaded snapshot
  runs the callback to the same state as the original machine.

## 2. Same semantics on both sides

### SLEIGH spec

Ghidra executes the emulator's own spec (`crates/bfin-emu/sleigh`), not the installed Blackfin
extension (Ruling 16). The installed extension lacks the emulator's fixes: loops returning
through LT0/LT1, LC1-first priority, CALL at a loop bottom, Blackfin+ 32x32 multiply and the
Task 4 decode fixes. It also models the switch helper inside SLEIGH.

The test builds a temporary language:

- It copies `sleigh/` and renames the language id to `BlackfinEmu:LE:32:default`.
- It compiles the copy with Ghidra's `support/sleigh`.
- It installs the result as an extension under a private Ghidra user-settings root. The root
  lives in `XDG_CONFIG_HOME`, under `target/tmp/differential/settings`, which Ghidra 12 honours
  on macOS too.

The headless run sees only this language. The installed extension and `re/ghidra_project` are
not touched.

Ghidra's SLEIGH compiler rejects two constructs that icicle's compiler needs. The copy is
therefore rewritten mechanically. Each rewrite is semantically neutral, and the test asserts
that each one still applies:

| Construct in `sleigh/` | Ghidra form | Why it is the same |
|---|---|---|
| `(xdr3 >> 16):2` (16 sites in `bfin_dspalu.sinc`) | `xdr3(2)` | Both are bytes 2..3 of a 4-byte value. icicle cannot parse `x(2)`; Ghidra cannot parse `(expr):2`. |
| MAC0/MUL0 constructors `is (op; …) & ACCR0 & … & D0` (4 in `bfin_dsp.sinc`) | `is (ACCR0 & …; …) & D0` | Same fields, same constraints, only grouped differently. icicle's matcher misreads fields after `;` in a group that starts with a subtable (Task 4). Ghidra rejects the icicle order as "mismatched pattern sizes". |

### Hardware loops: decode context

The spec marks a loop bottom with the context bits `lbot0`/`lbot1`, which LSETUP sets through
`globalset(LENDA, …)`.

- **icicle** records each `globalset` per address in its decoder (`future_context_mods`). The
  mark is applied whenever that address is decoded afterwards, and it is never removed.
- **Ghidra's emulator** decodes with `Disassembler.pseudoDisassembleBlock`. Context set by
  `globalset` survives only inside the one pseudo-disassembled block. After any branch, a loop
  bottom decodes without its mark, so the loop does not loop.

`RunBlockPcodeEmu` therefore sets the decode context of every instruction from the loop
registers, as the hardware defines a loop bottom: `lbot0 = (PC == LB0)`, `lbot1 = (PC == LB1)`,
`par = 0`.

This rule is not a copy of icicle's mechanism. It is the hardware rule, and it differed from
icicle's when a stale icicle mark was left at an address that is no longer LB0/LB1 while LC0/LC1
is non-zero. No such case occurs in this block: the two emulators agree.

**Final review fix:** bfin-emu now applies the hardware rule too. The loop-bottom root
constructors (`bfin_loop.sinc`) and `callret` (`bfin_macros.sinc`) service Loop Unit n only if
`LBn == inst_start`, so an icicle mark whose LBn has moved does nothing (`decode.rs`
`stale_loop_bottom_mark_is_ignored`). The zero-trip skip of an inner LSETUPZ at a bottom shared
with loop 0 now falls into LC0 servicing (`zero_trip_inner_loop_at_shared_bottom_services_lc0`).
Re-run after the change (output below, unchanged: 31 572 instructions on both sides); mc-ref
renders before and after are byte-identical. Control run: without
the per-instruction context, Ghidra runs only 22 155 instructions instead of 31 572, because
loops end after one pass.

### HLE ROM routines

The callback reaches 10 ROM routines. Counts are per block, identical on both sides:

| Routine | Calls |
|---|---|
| f_eq | 1 |
| fr32_to_f | 1 |
| f_to_fr32 | 33 |
| memcpy | 3 |
| sin_fr32 | 32 |
| vecvmlt_fr32 | 8 |
| vecsmlt_fr32 | 10 |
| vecvadd_fr32 | 2 |
| fir_fr32 | 2 |
| mean_fr32 | 1 |

They are ported to Java in `RunBlockPcodeEmu.java` with the same arithmetic as
`crates/bfin-emu/src/rom/`:

- binary32 ops for the soft-float routines;
- binary64 truncation with saturation for `f_to_fr32` (Java's `(int)` cast saturates and maps
  NaN to 0, exactly like Rust's `as`);
- ties-to-even fract rounding for `mul_fr32` and the FIR accumulator, with an exact
  (`BigInteger`) sum of 35 products;
- truncating division for the mean;
- `f64::round` (ties away from zero, not Java's `Math.round`) for `sin_fr32`.

The control flow matches `Machine::run_until`. A hooked address runs the handler and then
returns to RETS, unless the handler moved PC. Any other boot-ROM address is an error.

The Java side has one known source of possible noise: `sin_fr32` uses Java's
`StrictMath.sin` (fdlibm), while Rust uses the platform libm. They can differ by one ulp,
which changes the fract32 result only if `sin * 2^31` lies within about 2^-22 of a .5 boundary.
That did not happen in this block. If it ever does, it shows up as a 1-LSB difference at a
`sin_fr32` result.

The routines are ported, not shared, so a port error would show up as a difference.
Control run: changing only the rounding of the Java `mul_fr32` port (truncate instead of
ties-to-even) gives 55 differing bytes in the audio object (0x080055D0 onwards).

### Not part of the comparison

- **MMRs.** The callback makes no MMR access: its MMR handler logs nothing during the block.
  Ghidra reads unmapped memory as zero where bfin-emu would fault, but bfin-emu did not fault.
- **icicle-only registers** (`NEXT_PC`) and the decode context are not machine state.

## 3. Run record

Command, with the Ghidra install at the default path
`/Volumes/extended/Code/ghidra_12.1.4_PUBLIC`; override it with `GHIDRA_INSTALL_DIR` and
`JAVA_HOME`:

```
cargo test -p bfin-emu --test differential -- --ignored --nocapture
```

Output (2026-10-23; identical before and after the final review fix):

```
bfin-emu: 31572 instructions
INFO  RunBlockPcodeEmu.java> RunBlockPcodeEmu: 31572 instructions, stopped at 0x080e0ab6; HLE calls {f_eq=1, f_to_fr32=33, fir_fr32=2, fr32_to_f=1, mean_fr32=1, memcpy=3, sin_fr32=32, vecsmlt_fr32=10, vecvadd_fr32=2, vecvmlt_fr32=8}; 30 pages written (GhidraScript)
pages changed by the block (bfin-emu): 10
test callback_matches_ghidra_pcode_emulator ... ok
```

"30 pages written" counts the pages that Ghidra stored to, including stores of unchanged
values such as stack spills. "10 pages changed" counts the pages whose content differs from
the snapshot. The run takes about 3 minutes: about 2 minutes of bfin-emu pre-roll and about
40 s of Ghidra start-up and emulation.

## 4. Every effect (Plan 1 Ruling 18)

`callback_matches_ghidra_for_each_effect` (`#[ignore]`, same file) repeats the check for
variant A of each of the 11 effects, MIDI programs 0, 4, …, 40. Each case:

1. Boots and engages (CC 102 = 127). Before the pre-roll it sends `pc:<n>`, then CC 6, 7 and 11
   (Activity, Shape, Repeats) = 64 and CC 9 (Mix) = 64.
2. Runs the silent pre-roll until the preset load completes, and asserts that preset `n` is
   loaded.
3. Runs 32 + 1 024 = 1 056 noise blocks, so the step patterns are running.
4. Stops at the callback entry of block 1 056 and compares one callback as in §1.

All cases share one temporary language build. Every case runs and prints its row before the
test fails on any mismatch.

**Result: all 11 identical.** In every case the registers, every written page, the instruction
count and the HLE call counts agree. No bfin-emu fix and no regression test were needed.

| Program | Effect | Instructions | Pages changed | HLE calls | Result |
|---|---|---|---|---|---|
| 0 | ARP A | 27 729 | 11 | f_eq 1, f_to_fr32 33, fir_fr32 2, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 8, vecvadd_fr32 2, vecvmlt_fr32 6 | identical |
| 4 | INTERRUPT A | 34 330 | 24 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 3, mean_fr32 1, memcpy 3, sin_fr32 64, vecsmlt_fr32 14, vecvadd_fr32 2, vecvmlt_fr32 16 | identical |
| 8 | BLOCKS A | 28 838 | 14 | f_eq 1, f_to_fr32 33, fir_fr32 2, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 8, vecvadd_fr32 2, vecvmlt_fr32 6 | identical |
| 12 | GLIDE A | 39 735 | 24 | accum_div 3, f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 3, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 14, vecvadd_fr32 2, vecvmlt_fr32 18 | identical |
| 16 | SEQ A | 27 482 | 9 | f_eq 1, f_to_fr32 33, fir_fr32 2, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 8, vecvadd_fr32 2, vecvmlt_fr32 6 | identical |
| 20 | MOSAIC A | 31 930 | 10 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 1, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 10, vecvadd_fr32 2, vecvmlt_fr32 10 | identical |
| 24 | HAZE A | 32 779 | 10 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 1, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 10, vecvadd_fr32 2, vecvmlt_fr32 10 | identical |
| 28 | TUNNEL A | 49 562 | 26 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 7, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 22, vecvadd_fr32 2, vecvmlt_fr32 34 | identical |
| 32 | STRUM A | 47 027 | 26 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 7, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 22, vecvadd_fr32 2, vecvmlt_fr32 34 | identical |
| 36 | PATTERN A | 40 126 | 23 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 8, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 24, vecvadd_fr32 2, vecvmlt_fr32 22 | identical |
| 40 | WARP A | 41 406 | 25 | f_eq 1, f_to_fr32 33, fir_fr32 2, fr32_to_f 8, mean_fr32 1, memcpy 3, sin_fr32 32, vecsmlt_fr32 24, vecvadd_fr32 2, vecvmlt_fr32 22 | identical |

The HLE counts come from Ghidra's `stats.json`. A separate bfin-emu-side count gave the same
figures for every program. The effect names follow `presets.md`.

Program 20 here (31 930 instructions) differs from the §3 run (31 572) because the knobs are at
mid travel and the patterns have run for 1 024 more blocks.

### accum_div ported to the Java side

GLIDE A is the only case that reaches a ROM routine the MOSAIC A block does not:
`accum_div` (0x04020E98, 3 calls). The first run therefore stopped in Ghidra with
`unported ROM routine 0x04020e98 (called from 0x080b9f7c)`, which is the voice-render parameter
ramp. This was a harness gap, not a divergence. `RunBlockPcodeEmu.java` now ports it with the
same arithmetic as `rom/fract.rs` `accum_div`:

- both operands are 40-bit;
- the result is `(a << 31) / b` in `BigInteger`, truncated toward zero like Rust's `i128` `/`;
- the result is clamped to the 40-bit range;
- `b = 0` gives MIN when `a < 0` and MAX otherwise.

The contract itself is unchanged and keeps its rom-routines.md confidence, medium.

Control run on the GLIDE A snapshot: adding 1 LSB to the Java `accum_div` result gives 39 155
instructions instead of 39 735. It also gives 59 differing bytes in 0x08002000.. and two
differing registers. So the port is exercised, and a port error shows up.

The test now asserts that the script produced its `stats.json`. analyzeHeadless exits 0 when the
script throws, so without the check a script error showed up only as a missing `memory.json`.
The assertion prints the script's ERROR lines.

### Run record

```
cargo test -p bfin-emu --release --test differential -- --ignored callback_matches_ghidra_for_each_effect
```

Output (2026-10-23): the table above, then

```
test callback_matches_ghidra_for_each_effect ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 503.16s
```

That is about 45 s per case in release: pre-roll, 1 056 blocks and Ghidra start-up.

## 5. Limits

- §1 covers one block in one state: preset 20, engaged, pots at 0, noise input. §4 adds one
  block per effect (variant A, knobs at 64). Neither exercises code paths those blocks do not
  reach, such as variants B–D, other knob positions, the looper, the boot path or the control
  tick. The harness is reusable for any of them: take a snapshot at any call entry and pass the
  stop address as the script's third argument.
- Both sides share every HLE contract. A wrong contract, such as the CONFIDENCE-low choices in
  rom-routines.md, is invisible here by construction.
- **Open emulator-vs-hardware risk: the 32-bit fractional multiply (Plan 3 Ruling R6).** The
  SLEIGH `Dreg = Dreg * Dreg` (`crates/bfin-emu/sleigh/bfin_plus.sinc:138`, Mult32: "Saturation
  corner cases are not modelled") gives the default, `(T)` and `(M,T)` forms the same semantics:
  the sign-extended 64-bit product, arithmetic shift right by 31, low 32 bits. Two corners
  presumably differ from the hardware (PRM):
  - `-1 * -1` (`0x80000000 * 0x80000000`) wraps to `0x80000000`; the hardware saturates to
    `0x7FFFFFFF`;
  - the default form (no option; 14 sites in the firmware, all in L1 code such as FUN_11a08f54)
    truncates; the hardware presumably rounds.
  The Ghidra p-code side uses the same spec, so the self-check cannot see this. The emulator is
  the accuracy reference, so mc-dsp ports reproduce it with `fixed::mul_fr_t` (proven against
  the emulator executing the firmware's own instructions at 0x11A06D8C `(T)` and 0x11A09A24
  (default) by `mul_fr_t_matches_emulator_mult32` in `crates/mc-diff/tests/rom.rs`);
  `fixed::mul_fr` keeps the PRM's saturating corner for reference only. Resolving the risk
  needs hardware or the PRM's Mult32 rounding table.
- **Fixed (Plan 3 Task 6): a conditional move at a hardware-loop bottom ended the loop.** The
  SLEIGH for `IF CC Dreg = Dreg` / `IF !CC ...` (`crates/bfin-emu/sleigh/bfin_16.sinc`) skipped
  the move with `goto inst_next`; built inside a loop-bottom root constructor
  (`bfin_loop.sinc`), that branch also skipped the loop-back, so the loop ended on the first
  pass whose condition was false. On the hardware the sequencer loops back at LBn whatever the
  bottom instruction does. The move now branches to a label of its own. Five loops in the
  firmware end in a conditional move (bottoms 0x080D64EA, 0x080D65C8, 0x080F1E2C, 0x080F39A4,
  0x11A029DE). The two in FUN_080d64ac (knob zones) give the same result either way (monotone
  thresholds); 0x11A029DE is the loop-level ramp in FUN_11a027f0, which ran one pass instead of
  15 while the ramp rose or was settled: it left obj+0x1144 unchanged, wrote only 2 of the 16
  words of obj+0x114C, and stored the ramp value into obj+0x110C (the output-copy selector) every
  block (re/findings/chain-gains.md §8). The 0x080F… loops were not examined. Both sides of this
  self-check build the same spec, so it could not see the fault; the regression test is
  `false_conditional_move_at_loop_bottom_loops_back` in `crates/bfin-emu/tests/decode.rs` (the
  firmware loop itself). After the fix `callback_matches_ghidra_pcode_emulator` still passes
  (Ghidra compiles the new construct) and the mc-diff fixtures were rebuilt (Tasks 4–5 still
  bit-exact).

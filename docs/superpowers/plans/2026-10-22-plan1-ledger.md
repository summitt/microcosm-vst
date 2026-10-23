# SDD ledger — plan: docs/superpowers/plans/2026-10-22-plan1-firmware-emulator.md

Spec: docs/superpowers/specs/2026-10-22-microcosm-vst3-design.md (reachable). Branch: plan1-emulator, MERGE_BASE 26c735d.

## Pre-flight scan

| Rows | Produces / consumes | Finding |
|---|---|---|
| T1↔T2 | T1 `Machine` (load_elf, disasm, step, reg, pc) → T2 extends same struct in lib.rs | consistent |
| T2↔T3 | T2 ROM trap "looks up HashMap<u32, RomFn>"; `RomFn` type is defined in T3 | ordering gap → Ruling 2 |
| T3↔T4 | T3 `rom::install_all`, `DefaultMmr::set` → T4 boot | consistent |
| T4↔T5 | `boot::boot` → `audio::process_block` | consistent |
| T5↔T6 | `process_block` → mc-ref | consistent |
| T6↔T7 | T6 "consumes Task 7 midi::send" before T7 exists | plan states the stub; Ruling 3 |
| T4↔T8, T5↔T8 | snapshot after boot/blocks | consistent |
| T1 self | Step 1 git init + baseline commit | already done by controller (26c735d) → Ruling 1 |
| T2 self | budget test uses FUN_080e0fb8 (calls RTOS helpers before its loop) | may fail with Unmapped*/UnimplementedRom before hitting budget → Ruling 4 |
| T3 self | tests per routine; uncertain routines pinned | consistent |
| T4 self | test reads u8 count, vtable via read_u32 (read_u8 added to T2 interface) | consistent |
| T5 self | silence→silence assumes no dither/noise in firmware | Ruling 5 |
| T6 self | 60 s render inside `cargo test` may be very slow in debug | Ruling 6 |
| T7 self | `mix_zero_is_dry` tolerance 2^-20 after polarity/gain from T5 | consistent |
| T8 self | Ghidra-gated test `#[ignore]` | consistent |

Ruling 1: Task 1 Step 1 (git init, .gitignore, baseline commit) is already done by the controller on branch plan1-emulator — implementer skips it — cost if wrong: none.
Ruling 2: Task 2 defines `pub type RomFn = fn(&mut Machine) -> Result<(), EmuError>` and the empty HLE table + `Machine::hook_rom(addr, RomFn)`; Task 3 only fills it — keeps T2 compilable — cost if wrong: trivial rename.
Ruling 3: Task 6 ships `--midi` returning an error "not yet supported" until Task 7 wires it, as the plan says — cost: none.
Ruling 4: Task 2's budget test may use any firmware address that is a pure self-loop (e.g. a `JUMP` to itself) if FUN_080e0fb8 stops with another error first; the assertion (Budget with executed == budget) stays — cost if wrong: weaker test of budget.
Ruling 5: If the firmware deliberately emits non-zero output on silent input (dither, noise floor, LFO-modulated DC), Task 5 documents the evidence in audio-io.md and replaces exact-zero with |sample| ≤ 2^-24 FS; otherwise exact zero stands — cost if wrong: masks a tiny emulator bug.
Ruling 6: Task 6's 60 s render test runs as an `#[ignore]` test executed explicitly in release mode (`cargo test --release -p mc-ref -- --ignored`); all other Task 6 tests run in the default suite — cost: long-render regressions caught only when run explicitly.

## Progress
Task 1: dispatched (BASE 26c735d, implementer opus)
Ruling 7: Task 1 Important #1 (boot-ROM PT_LOAD mapped as zero RWX) vs brief "zero to memsz" — the global constraint (unknown ROM must Err) wins: segments inside 0x04000000..0x04080000 are not mapped, so execution there faults until Task 2's trap — cost if wrong: none, Task 2 replaces the fault with a typed error.
Task 1: minor (deferred): loop-bottom marks never cleared — guard with LB0/LB1 == inst_start (bfin_loop.sinc:11-35)
Task 1: minor (deferred): loop bottom lifted before its LSETUP never loops — document in re/findings
Task 1: minor (deferred): icicle "unsolved conflict"/"same pattern" warnings in bfin_16/bfin_dsp — check constructor choice vs Ghidra (Task 8 differential should catch)
Task 1: minor (deferred): merged ranges mapped RWX; code writes may not invalidate lifted blocks
Task 1: minor (deferred): disasm probes byte-wise, uses initial context
Task 1: minor (deferred): EmuError only Exit{pc,VmExit} — Task 2 adds typed variants
Task 1: fix round 1/5 (1 addressed, 0 open; commits 82b4241..5539e7f)
Task 1: minor (deferred): ROM skip checks start address only, not overlap (loader.rs:58-62)
Task 1: minor (deferred): rom_range_is_unmapped asserts is_err only, not PC in message
Task 1: complete (commits 26c735d..5539e7f, review clean)
Task 2: dispatched (BASE 5539e7f, implementer sonnet)
Note: RE pass 1 committed separately (0db1512). Task 3 must use re/findings/rom_helpers.md (≈30 ROM helpers named, PRNG decoded, switch helper 0x04022A84). The RE agent modelled 0x04022A84 inside re/sleigh/bfin_plus.sinc for Ghidra only; the emulator's sleigh copy must NOT take that change — emulate it as HLE instead.
Task 2: review dispatched (BASE 5539e7f, HEAD cc7ef4a)
Task 2: minor (deferred): ROM trap not counted against budget — handler returning into ROM could loop forever (call.rs:120-129)
Task 2: minor (deferred): ReadPerm/WritePerm reported as "unmapped" (call.rs:148-153)
Task 2: minor (deferred): RED not observed (TDD evidence gap)
Task 2: minor (deferred): stale R0-R2 when call() passes <3 args
Task 2: fix round 1 dispatched (FIX_BASE cc7ef4a): UnimplementedRom.pc semantics; fallible try_read/try_write
Ruling 8: Task 3 Steps 1–2 build on re/findings/rom_helpers.md (RE pass 1 already identified ~30 routines); rom-routines.md = that table + call counts/sample sites from rom_calls.py. Scope widens from the plan's 5 starter routines to every routine in that table with a derivable contract (float arith/compare/convert, int div/mod/divmod, memcpy/memset, switch dispatcher 0x04022A84, sinf, fract sqrt, 16-element vector ops); 0x0401730C (block IIR), 0x0401ACFC (reduction) and 0x04018634 (table generator) are implemented only if call sites pin the contract, else listed as open for Task 5 — why: Tasks 4–5 will hit them anyway — cost if wrong: Task 3 grows; Tasks 4–5 shrink.
Ruling 9: soft-float HLE uses host IEEE-754 binary32 ops (round-to-nearest-even); denormal handling is an open question recorded in rom-routines.md with CONFIDENCE low — cost if wrong: tiny numeric drift in float-coefficient paths, caught only by listening/self-check.
Task 2: fix round 1/5 (2 addressed, 0 open; commits cc7ef4a..74dc710)
Task 2: minor (deferred): try_* map all memory errors (incl. permission) to "unmapped"; pc inside HLE = ROM target
Task 2: complete (commits 5539e7f..74dc710, review clean)
Task 3: dispatched (BASE 74dc710, implementer opus)
Task 3: implementer DONE_WITH_CONCERNS (a61cd47): 31 ROM routines HLE; OPEN on audio path: 0x0401730C 0x0401ACFC 0x04022680 0x04020E98 0x040175A4 (Task 5 must resolve); SLEIGH fix: CALL at loop bottom returns to loop top; relabels 0x040217D0=f_ge, 0x0401CCA4=sin_fr32. Review dispatched (opus).
Task 3: minor (deferred): unbounded host allocation from guest lengths in memset/memcpy/vec_op (mem.rs, fract.rs)
Task 3: minor (deferred): DefaultMmr narrow writes overwrite whole 32-bit value
Task 3: minor (deferred): firmware-originated unknown MMR load → UnmappedRead path untested via step_raw
Task 3: minor (deferred): UnimplementedRom pc=RETS misleading for JUMP-entered targets
Task 3: minor (deferred): stale labels f_gt/"fract sqrt" in rom_helpers.md, voice_engine.md, NOTES.md (true: f_ge, sin_fr32)
Task 3: fix round 1 dispatched (FIX_BASE a61cd47): loop priority LC1 before LC0
Task 3: fix round 1/5 (1 addressed, 0 open; commits a61cd47..d98ed7e)
Task 3: complete (commits 74dc710..d98ed7e, review clean)
Ruling 10: Task 4 boot will reach OPEN ROM routines (e.g. 0x04018634 table/window generator in the granular ctor FUN_080bfb52). Task 4 owns resolving any OPEN routine on the boot path: infer the contract from callers and from how the output is consumed, implement it with evidence + test + CONFIDENCE label, and add it to rom-routines.md — why: boot cannot complete otherwise — cost if wrong: wrong tables (e.g. grain window) skew reference audio; flagged by CONFIDENCE label for Plan 3.
Task 4: dispatched (BASE d98ed7e, implementer opus)
Task 4: implementer DONE_WITH_CONCERNS (b3d7b7f): boot OK deterministic; SD f_mount HLE = empty card; 0x04018634 = Kaiser β=15 (CONFIDENCE low, affects grain windows → must be re-verified in Plan 3); i2f/u2f swap fixed; 5 SLEIGH decode bugs fixed + 112k-insn Ghidra cross-check; peripheral reads default 0 (to be judged vs global constraint). Review dispatched (opus).
Task 4: minor (deferred): DefaultMmr write-then-read fallback bypasses unknown-read Err; wrong for W1C regs (mmr.rs:51-54) — watch in Task 5
Task 4: minor (deferred): determinism test skips L1 data A and CPU registers
Task 4: minor (deferred): shared-bottom skip1 path doesn't service LC0 — unverified
Task 4: minor (deferred): hook/hook_rom duplicate public aliases
Task 4: minor (deferred): f_mount HLE ≠ mounted empty card (FatFs calls fail FR_NOT_ENABLED)
Task 4: complete (commits d98ed7e..b3d7b7f, review clean)
Ruling 11: Task 5 also corrects the stale ROM labels in re/NOTES.md and re/findings/rom_helpers.md, voice_engine.md (f_gt→f_ge 0x040217D0; "fract sqrt"→sin_fr32 0x0401CCA4; i2f/u2f: 0x04021854 signed i2f, 0x040218A0 unsigned u2f) — why: later reversing tasks read those files — cost: none.
Task 5: dispatched (BASE b3d7b7f, implementer opus)
Task 5: implementer DONE_WITH_CONCERNS (b219ff2): FIR35 + mean ROM resolved; silent after boot w/o MIDI (fixture sends CC102=127, CC9=0); 32x32 mult added to emu SLEIGH; review dispatched
Task 5: minor (deferred): Mult64 SLEIGH accepts odd dst (wraps DP1) — constrain to even (bfin_plus.sinc)
Task 5: minor (deferred): Mult64 doesn't clear ASTAT V
Task 5: minor (deferred): output word<<8 wraps silently if >24 bits — add check
Task 5: minor (deferred): rom_helpers.md:31-32 stale (0x0401730C is FIR35, 0x0401ACFC mean); :15 evidence text "x > 0.65"
Task 5: complete (commits b3d7b7f..b219ff2, review clean)
Ruling 12: Power-up control state. The firmware boots bypassed with no preset (audio-io.md §5). Task 6 moves the test fixture's direct dispatcher call into library API `bfin_emu::midi::cc(m: &mut Machine, num: u8, val: u8) -> Result<(), EmuError>` (calls the firmware MIDI dispatcher 0x080DE076 exactly as tests/audio.rs does) and mc-ref engages the effect at start (CC102=127) unless `--no-engage`; tests/audio.rs fixture switches to midi::cc. Task 7 adds byte-level `midi::send` (PC + CC) through the firmware's own parser and wires --midi — why: otherwise every mc-ref render is silent — cost if wrong: an extra API Task 7 may fold into send().
Task 6: dispatched (BASE b219ff2, implementer sonnet)
Task 6: implementer DONE_WITH_CONCERNS (f0cbd0f): 0.15x realtime release; engage alone silent (mix wet, no preset); review dispatched
Ruling 13: Task 6 Important "all CLI tests render silence (determinism/mono/saturation unproven on audio)" conflicts with plan sequencing (Mix/preset control arrives with Task 7's --midi). Ruling: carried into Task 7 as a hard requirement — Task 7 converts tests/cli.rs determinism, mono-duplication and saturation tests to audible renders (e.g. --midi "cc:9=0" dry path, and one preset render) and mentions the no-MIDI silence in --help — cost if wrong: Task 6 merged with weak tests until Task 7 lands (same branch, minutes later).
Task 6: minor (deferred): as_chunks drops trailing odd sample silently (wav.rs:296)
Task 6: minor (deferred): huge --tail-secs allocates unbounded memory
Task 6: minor (deferred): hound duplicated in dev-dependencies
Task 6: minor (deferred): whole-file buffering (not streaming)
Task 6: complete (commits b219ff2..f0cbd0f, review approved; Important carried to Task 7 by Ruling 13)
Task 7: dispatched (BASE f0cbd0f, implementer opus)
Task 7: implementer DONE_WITH_CONCERNS (7e199aa): send via UART RX task+parser; 1ms tick every 48 samples; PC20=MOSAIC A verified; boot ends after power-up (defaults to preset 20, pots=0 → dry); PCs load only after ~2s power-up timeout; review dispatched
Ruling 14: Task 7 help text says "dry without MIDI, silent with --no-engage" instead of Ruling 13's "silent" — accepted: it matches observed firmware power-up (preset 20 pending, pots 0 → dry) — cost if wrong: none (doc text).
Task 7: minor (deferred): midi::cc/pc silently mask args with &0x7F (midi.rs:414,420)
Task 7: minor (deferred): block_cost_is_bounded no longer measures tick/PC-load blocks (worst case)
Task 7: minor (deferred): schedule accepts events past `frames` inside last partial block (mc-ref/src/midi.rs:823-833)
Task 7: minor (deferred): saturation CLI test can't distinguish wrap vs saturate
Task 7: minor (deferred): audio-io.md §5 stale bullets (mix wet / no preset)
Task 7: minor (deferred): opt-level=2 for bfin-emu dev profile (outside brief, harmless)
Task 7: fix round 1 dispatched (FIX_BASE 7e199aa): mono duplication test; preset pre-roll
Ruling 15: Task 7 fix sends @0 events before pre-roll (PC becomes target of the pending power-up load) instead of after — accepted: meets the requirement (preset loaded at output sample 0) where the ruled order would not — cost if wrong: none
Task 7: fix round 1/5 (2 addressed, 0 open; commits 7e199aa..e082696)
Task 7: minor (deferred): pre-roll with only a later (@t>0) pc may end after 0 blocks; stderr still says "preset N loaded"
Task 7: minor (deferred): pre-roll cap/bail path untested; "within 0.1 s" checked via stderr string only
Task 7: complete (commits f0cbd0f..e082696, review clean)
Task 8: dispatched (BASE e082696, implementer opus)
Ruling 16: Task 8 differential uses the emulator's own SLEIGH (crates/bfin-emu/sleigh) compiled into a temporary Ghidra language for Ghidra's PcodeEmulator, so both sides share semantics; installed extension untouched; fallback = installed extension with divergences documented — cost if wrong: differential checks icicle-vs-Ghidra execution of one spec, not spec correctness (spec correctness rests on PRM-cited tests).
Task 8: implementer DONE_WITH_CONCERNS (ed7ddf2): one block byte-identical vs Ghidra PcodeEmulator on emulator's spec; control runs bite; review dispatched
Task 8: minor (deferred): icicle never clears stale loop-bottom marks (latent divergence; consider debug assert PC==LB on taken loop-back)
Task 8: minor (deferred): finish_block gets fresh BLOCK_BUDGET (2x guard)
Task 8: minor (deferred): high-half rewrite count not asserted despite doc claim (differential.rs:323-333)
Task 8: minor (deferred): Java harness edge cases return empty/zero where Rust errs (off-path)
Task 8: minor (deferred): machine-specific default Ghidra/JAVA paths in differential.rs (env overridable)
Task 8: complete (commits e082696..ed7ddf2, review clean)
Final review: dispatched (MERGE_BASE 26c735d, opus)
Final review: With fixes — Important #1 pre-roll only with pc; #2 stereo left channel dropped silently; #3 DefaultMmr write-back breaks unknown-read Err (+W1C); #4 loop marks not checked vs LB0/LB1 (+skip1 path); #5 differential covers one block/state.
Ruling 17: Final fix wave = Important #1–#4 + doc staleness (rom_helpers.md:31-32, audio-io.md §5/§8) + mc-ref stderr count of muted blocks. Stereo input (#2): mc-ref sums to mono as (L+R)/2 into the firmware's mono input word, matching the spec's "mono input summed from the plugin's input"; --help documents it plus output polarity inversion and the low-confidence word→channel mapping — cost if wrong: −6 dB vs a hypothetical L-only pedal input; documented.
Ruling 18: Final-review Important #5 (differential per effect, 11 cases) is deferred to the start of Plan 3 as its first task, before any non-MOSAIC-A reference is treated as authoritative — why: it needs the per-effect control setup Plan 3 defines anyway; ~hours of Ghidra runs — cost if wrong: references for other effects unverified until then (labelled).
Final fix wave: dispatched (FIX_BASE ed7ddf2, opus)
Final fix wave: re-review all addressed (commits ed7ddf2..73a1503); residual minors: emulator-boot.md register count 13 vs 18; pre-roll blocks not counted as skipped (cap still errors); MMR lookup readable within aligned word; unaligned cross-word write updates first word only.
Final review: clean.

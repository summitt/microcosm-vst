# The whole engine: main block process, control tick and boot (Plan 3 Task 15)

Port: `crates/mc-dsp/src/microcosm.rs` (`MicrocosmEngine`, `is_ported`, `Routing`, `Relay`,
`FxBuffer`, `Boot`). Additions to earlier ports: `GrainEngine::set_window_all` (FUN_080BC2AC),
`GrainEngine::apply_module_requests` and the module request bytes `enable_request` /
`disable_request` / `started` (engine+0x20..+0x22); `Clock::startup` (0x0800D0F2),
`ControlClock`'s start-up phase, `PresetLayer::mode_tick_start` and `PresetLayer::tempo_sync`,
`Lfo::set_period` (FUN_080C0E48), `ProgramLayer::apply_now`,
`ProgramLayer::chain_filters_reset`, `DepthControl::step`; `Clock::restart_period` made
public. Proof: `crates/mc-diff/tests/engine_blocks.rs` (firmware) and
`crates/mc-dsp/tests/engine_behaviour.rs` (behaviour). Decoder: `decode_engine` in
`crates/mc-diff/src/decode.rs`, composed from every earlier decoder. Emulator support:
`bfin_emu::boot::run_init` (the boot up to Init_Task's end, before the first tick).

obj = the audio object 0x08004780; app = 0x0800CDBC; engine = 0x08006450; looper = 0x0800C480.
Instructions: `re/tools/ghq.sh asm re/ghidra_export 0x11a02f48` (the Ghidra C of FUN_11A02F48
drops several reachable blocks as "unreachable": read the instructions).

## 1. One block

What `MicrocosmEngine::process_words` does, in the firmware's order (the plugin entry
`Engine::process_block` converts `f32` ↔ codec words around it):

1. **Controls** (the firmware's MIDI handler runs between blocks): the knob curves of what
   changed since the last block ([`KnobLayer::apply`], Task 6) and their setters: the gains'
   Mix / Space / effect volume / loop level, Shape → `set_window_all` (FUN_080D7C30 →
   FUN_080BC2AC: voice+0x428 of all 12 voices), Resonance → the filter, Mod rate →
   FUN_11A07B4A mode 2, reverb mode → the reverb sequence's request; Filter cutoff, Mod depth,
   looper speed, Activity and Repeats are read by the tick and the programs. A new preset →
   `ProgramLayer::request` (a Program Change).
2. `ControlClock::follow_host`, `ControlClock::begin_block` (subdivision change, clock +16).
   So within one block a preset change comes before a subdivision change, as a MIDI PC sent
   before the Time CC (the order matters for the change's request time, `app+0x1C`, which
   the subdivision change resets to the sample clock).
   **A Program Change and a CC 10 (Time) in the same block shift the preset load by at most
   one 1 ms tick.** The PC's request time (app+0x330) is app+0x1C. With the PC first (the
   port's order), that is the clock of the last tick. With the Time CC first, the subdivision
   setter FUN_080DA472 has already set app+0x1C to the current sample clock, which is less than
   48 samples later. The pending check (FUN_080DED5C, `app+0x1C - request_time > 12000`, at
   each tick) then fires at the same tick or the next one, so the load starts at most one tick
   (48 samples) later than in the port. Nothing else changes. The plugin hits this case when
   both change in one block: a USER preset recall (the stored knobs, Time among them, and the
   preset, `MicrocosmEngine::apply_controls`), a state load (`setState` restores every
   parameter at once), and host automation of Time and the preset at the same moment. The
   proofs send the PC and the Time CC in separate gaps.
3. **Main block process FUN_11A02F48** (below).
4. The envelope follower's level → `ProgramLayer::onset_level`; `ControlClock::block` (the
   1 ms tick when the clock is a multiple of 48, with the program layer at its places).
5. After 2 and after 4: `ProgramLayer::chain_filters_reset` (§3.6).

### 1.1 FUN_11A02F48

| Step | Code | Port |
|---|---|---|
| mute fade when `muted != mute_request` | 0x11A02F6A-0x11A02F8C, 0x11A03CA0-0x11A03D1E | `Gains::mute_step` |
| `B[obj+0xFE2] = B[obj+0xFE3]` (looper bytes) | 0x11A02F92 | not modelled (no audio reader) |
| module housekeeping: for each module (count byte 0x11B0060C = 2: engine, looper) FUN_11A016E4 (byte +0x21 set: +0x3D = 0, clear +0x21), then FUN_11A01714 (byte +0x20 set: +0x22 = 1 if 0, clear +0x20, +0x3D = 1) | 0x11A02F8E-0x11A02FDE | `GrainEngine::apply_module_requests` (the looper's bytes are Plan 6's) |
| relay timer: if obj+0x10EC, `t = obj+0x10F0 + 1200` wrapped once into 0..86 400 000; if `t < obj+0x234` (unsigned) FUN_11A01C2E (GPIO, +0x10EC = 0) | 0x11A02FE0-0x11A03018, 0x11A03C96 | `relay_tick` |
| relay sequencing FUN_11A01C4A if obj+0x10ED (below) | 0x11A0301C, 0x11A03C8E | `relay_tick` |
| gain ramps FUN_11A027F0 | 0x11A03028 | `Gains::block`, its resize → `Reverb::resize` |
| input: negate, clamp, FIR, input mode; copies obj+0xF54 / +0xF94 | 0x11A0302C-0x11A0310A | `InputStage::process` (Task 4) |
| muted (obj+0x91): zero `[obj+0xFD4]`, `[obj+0xFD8]`, `[obj+0xFDC]`, obj+0xBCC, obj+0x106C / +0x10AC, obj+0x9CC; obj+0x234 += 16 (per sample, wrapping); return without output | 0x11A03112-0x11A031E6 | the muted branch: the grain engine's output block is zeroed when it was the effect buffer; output silence |
| pre-effect looper (obj+0xFE0): looper process, its output added to the input | 0x11A031F8-0x11A0326E | "on" path, Plan 6: not run |
| band filter obj+0x164C, input → obj+0xA4C | 0x11A03C44-0x11A03C56 | `input_filter` (Task 5) |
| envelope follower → onset level obj+0x758 | 0x11A03280-0x11A033B2 | `EnvelopeFollower` (Task 5) |
| obj+0xFE4: looper output × loop level added to the effect input copy | 0x11A033B2-0x11A03424 | "on" path, Plan 6: not run |
| effect send `g = (fx_out · engine_in) · effect_send` (`(T)` multiplies of the scalars obj+0x124, +0x17C, +0xC4); `vecsmlt` obj+0xF54/+0xF94 → obj+0xE4C/+0xE8C | 0x11A03426-0x11A0346C | `vecsmlt_fr32` |
| band filter obj+0x1700 in place on the engine input | 0x11A03474-0x11A0347E | `engine_filter` |
| grain engine vtbl[2](0x11902D38[0], obj+0xE4C) | 0x11A03482-0x11A034A4 | `GrainEngine::process` (Task 12) |
| effect buffer `obj+0xFD4` = obj+0xF54 if B[obj+0xFE6] == 1 and B[obj+0xFE4] == 1, else engine+0x80 | 0x11A034A6-0x11A034C8 | `Routing`, `FxBuffer` |
| `vecsmlt` by `engine_out.value` (obj+0x170) in place | 0x11A034CC-0x11A034F8 | |
| pitch modulation FUN_11A08298 per sample, in place (+0x424 / +0x428) | 0x11A03500-0x11A0355E | `PitchMod::process` (Task 8) |
| if B[obj+0xFE6] == 0: band filter obj+0x173C, buffer → obj+0xECC, which becomes the effect buffer | 0x11A03560, 0x11A03C2A-0x11A03C40 | `post_filter`, `Routing::skip_post_filter` |
| reverb FUN_11A02C94 | 0x11A0356C-0x11A035CE | `Reverb::process` (Task 9) |
| effect × `space_dry.value` (obj+0x1BF8, `vecsmlt`), plus the reverb output (saturating) | 0x11A035D2-0x11A03668 | |
| resonant filter obj+0x1190 in place | 0x11A0366E-0x11A037DE | `ResonantFilter::process` (Task 7) |
| wet: `clamp((x << 1) ·T wet[i], ±obj+0xD0)` → obj+0x106C / +0x10AC (`<<` wraps) | 0x11A037DE-0x11A03834 | |
| obj+0xFE0 set: looper output added to the input (0x0401EC90) | 0x11A03BE0-0x11A03C28 | "on" path, Plan 6 |
| looper input obj+0xFEC / +0x102C = `vecvmlt(in, dry[])` + wet | 0x11A0383E-0x11A038BE | not modelled (only the looper reads it) |
| obj+0xFE1: looper process, wet += looper output ·T loop_level[i] | 0x11A038C6-0x11A03956 | the looper is not ported; stopped its output block (looper+0x80 / +0xC0) is silence, which adds nothing: the test asserts that block is zero every block |
| wet × fx_out[] (`vecvmlt`, obj+0x130) in place | 0x11A03958-0x11A03994 | |
| output: `clamp(sat(in ·T dry.value + wet), ±obj+0xD0)` per channel (`R0 = R0 * R3`: the default fractional multiply, `mul_fr_t`); input mode 5: `L = sat(L ·T g + R ·T g)`, `R = 0` with g = 0x11902B60 = 0x40000000; obj+0x234 += 1 per sample, 0 past 86 400 000 | 0x11A0399C-0x11A03A50 | |
| mute fading (`muted != mute_request`): out and in × obj+0x94 (`vecsmlt`) | 0x11A03B72-0x11A03BD8 | outputs only (the inputs are scratch) |
| output words: word `2i` = obj+0x10AC[i], word `2i+1` = obj+0x106C[i] (four copy loops by obj+0x1100 / +0x10F4 / +0x110C, all the same layout); ring index | 0x11A03A5E-0x11A03B70 | |

Differences from the brief's order: the "wet band filter" (obj+0x1700) is on the grain engine's
**input**, not after it, and the post filter obj+0x173C sits between the pitch modulation and
the reverb; the firmware's order rules.

**FUN_11A01C4A** (relay sequencing): `bypass_mode` (obj+0x1100) 1: engaged-out byte 0 →
relay state (obj+0x10F8) 3 (passing 1), else → state 0 and relay fade obj+0x10FC = 0; both:
+0x10ED = 0, +0x10F0 = obj+0x234 (FUN_11A019CE), +0x10EC = 1. `bypass_mode` 0: not engaged →
+0x10ED = 0, state `relay_fade == 0 ? 3 : 1`; engaged → state 0, fade 0, +0x10ED = 0. The GPIO
writes (FUN_11A0BF46) are not modelled.

### 1.2 Channels and words

The firmware's `L` is the second codec word's channel (obj+0x9CC; the mono input in input mode
0), `R` the first's (obj+0xA0C). **The DAW's left channel is the firmware's `L` in and out, the
right channel `R`.** In the power-on input mode 0 the right input is ignored and both outputs
carry the mono path (the pedal is mono-in). `f32_to_word` (round to nearest, saturate to
[-0x800000, 0x7FFFFF], R3) in, `word_to_f32` (low 24 bits, sign-extended) out: 1.0 is converter
full scale. The output words never exceed the 24-bit range here: they are clamped to ±obj+0xD0
(0x7B876B) by the main process.

### 1.3 The silence floor

After loud input and about 20 s of silence the output settles on a constant: with Mix fully wet,
about 125 codec LSBs (-96.5 dBFS) of DC, peak equal to mean (`silence_after_noise_decays`).
It is the reverb loop and the resonant filter resting on non-zero fixed points of the
truncating 1.31 one-poles (`mul_fr_t` floors): the reverb's tank holds a few LSBs (46 in 1.31
word units), its band filters' states a few tens, the resonant filter's four poles about 90-99,
and the wet gain's `(x << 1) · wet` doubles that. Bit-exact with the firmware, so the pedal
does the same; no hum, and below Review Focus 4's -80 dBFS.

## 2. State the main process keeps besides its modules

| Port | Firmware | Power-on | Note |
|---|---|---|---|
| `Routing::pre_fx_looper` | B[obj+0xFE0] | 0 | |
| `Routing::post_fx_looper` | B[obj+0xFE1] | 1 | |
| `Routing::looper_into_fx` | B[obj+0xFE4] | 0 | |
| `Routing::skip_post_filter` | B[obj+0xFE6] | 0 | |
| `Relay::settling`, `since` | B[obj+0x10EC], obj+0x10F0 | 0, 0 | |
| `sample_count` | obj+0x234 | 0 | |
| `fx_buffer` | the pointer obj+0xFD4 | Scratch (null) | Engine when it is engine+0x80 |
| `GrainEngine::enable_request` / `disable_request` / `started` | engine+0x20 / +0x21 / +0x22 | 0 | not in the engine field list of the earlier tests |
| (constant) | word 0x11902B60 | 0x40000000 | input mode 5's gain |

## 3. The boot

The firmware's power-on is what Init_Task leaves (`boot::run_init`); then, in order (sample
clocks in brackets):

### 3.1 Power-on (`MicrocosmEngine::power_on`)

Each module's constructor state, plus what the constructors and Init_Task's set-up write after
them (observed post-Init state, compared field by field):
- the audio constructor FUN_11A03D6A's band filters (0x11A042EE-0x11A04338): obj+0x1700
  bandwidth 0, low-pass 0, high-pass 0; obj+0x173C bandwidth 0, low-pass 1.0, high-pass 0;
  obj+0x164C bandwidth 1.0 (R5), low-pass 0.64, high-pass 0.5;
- the global pitch modulation: `set_depth(0)`, `set_rate_linear(0.1)` (the audio constructor);
- the gains: effect volume 1.0 (FUN_11A02C18, which re-applies the Mix law with the stored
  m = 0: the wet ramp's target unity, step 0x7FFFFF);
- the grain engine: the onset-clear request (FUN_080B7B66 from the application constructor
  FUN_080DB666);
- the application object (FUN_080DB666): tempo period 500, pulse 20 / 20.833334, scaled period
  0, step length 6 pulses, no subdivision (0xFD), descriptor 0 (16 steps), looper mode 3
  (app+0x67C), program layer disabled (app+0x322 = 0), onsets disabled (app+0x66C = 0), the
  Filter cutoff target 0, effect volume 1.0, mod rate 0, reverb mode request 2, looper speed
  1.0;
- the knobs (0x0800D860...): value 0, never read (+0x22 = 0x472).

Not decoded at power-on: pointers set by the Audio_Process task's one-time init on the first
block (the delay memory, the record buffer).

### 3.2 The first tick (clock 0, before the first block; in `MicrocosmEngine::new`)

The first mode-tick call FUN_080DED5C sees 0x11802D78 = 0:
1. **FUN_080DE74E** (normal-mode entry), the parts that reach the engine: FUN_080D7734(app, 2,
   24000) (tempo restart, twice), FUN_080D7058(app, 20) (**preset 20 requested**, from the
   selector: no reload), the engine's tempo length `i2f(period) · multiplier` (FUN_080BF0A8)
   and repeat interval `f2i` of it (FUN_080BB440), every voice's state (+0x274) = 0
   (FUN_080B8426), the Filter knob's cutoff target (FUN_080DB20C), the Mix law from the Mix
   knob (`1 - curve(x)`), the Shape code from the Shape knob's zone (FUN_080D7C30). Not
   modelled: the panel remap table, the looper's speed setters and enable request, the tempo
   knob table FUN_080D5F0C, the time-mode setter FUN_080D58E2 (subdivision mode: knob flags
   only), UI;
2. the start-up flag 0x0800D0F2 = 1 (**the same byte as app+0x336, "onsets blocked"**:
   `PresetControl::onsets_blocked` follows `Clock::startup` at the start of every mode tick);
3. **MOSAIC A's apply 0x8C048D94, directly** (`ProgramLayer::apply_now`; it registers the
   per-tick callback; the change pending keeps it from running);
4. app+0x322 = 1 (the program layer enabled);
5. FUN_11A02450(obj, 1): **mute** (the effect output fades to 0, the mute fade starts at unity).

### 3.3 The start-up phase (`ControlClock`, clocks 0..1008)

While the flag is set, every mode-tick call (FUN_080DED5C after the governor):
- the governor takes its looper-glide branch (load + 4, the glide steps) and its depth step
  (load + 1, `DepthControl::step`) whatever the targets;
- the onsets are cleared (FUN_080B7B66) and the call returns before its case (no step clock,
  no preset tick, no cutoff glide, no pot scan);
- the first call at clock ≥ 1000 (the tick at 1008): FUN_080D5D42 (every knob "never read"
  again), unmute (FUN_11A02450(obj, 0)), engine input / output and effect output gains to
  unity at 0x83127, the engine fade in at 0x83126 (0x118026B8), reverb sequence state 2
  (FUN_080DBEB4), the looper's request (Plan 6), flag 0.

### 3.4 The first pot scan (clock 1488, block 93)

Mode-tick case 2 counts its calls (0x11802D98) and runs the pot scan FUN_080D93B8 when the
count passes 10. The first scan after the start-up finds every knob moved and applies all eight
in its order (Activity, Space, Filter, Time, Repeats, Shape, Mix, Loop Level). The port applies
the host's knob values there (`BootLayer::scan_pots`); before it, `apply_controls` keeps the
knob fields at their power-on values (the Shift layer and toggles apply as usual). The Time
knob's subdivision (FUN_080DA472, run by the firmware inside the scan) is applied by the next
block's `begin_block`: same clock (`clock_at_tick` = the sample clock, which only advances in
`begin_block` after the subdivision), and nothing between depends on it (the preset's tick is
off while the power-up change is pending). Later scans see unchanged pots and do nothing (the
plugin's knobs arrive as `ControlState` changes, applied as MIDI CCs are).

In the emulator the pots read 0: every knob fully counter-clockwise, Time at 1/4. `boot::boot`
stops after this block.

### 3.5 The engage (before block 94)

The firmware boots bypassed; mc-ref and the fixtures send CC 102 = 127 right after
`boot::boot`. The plugin is always engaged, so the port engages at the same point
(`MicrocosmEngine::engage`, FUN_080DBEEC): onsets enabled (app+0x66C), Hold released, onsets
cleared, the engaged flags (FUN_11A01BCE); the reverb state 6, the three ramps and the engine
fade only past clock 48 000 (not at boot).

### 3.6 The power-up load (about 2 s)

The change requested at clock 0 loads once 12 000 samples have passed and the engine's fades are
done, or after 96 001 samples (the engine-out gain is not 0 at power-up): FUN_080DD626 at the
tick of block 6003 (`ProgramLayer`, Task 14). Its FUN_080DCE78 step 11 bypasses the band
filters obj+0x1700 and +0x173C and sets their bandwidth 1.0 (`chain_filters_reset`; the
engine applies it right after the tick, before the next block's audio). The next tick applies
MOSAIC A again (now through the descriptor), and its tempo sync's enable request enables the
grain engine at the next block's housekeeping.

Not found in this boot: a timer-seeded or otherwise unmodellable state. The 3 s clock-source
switch in the mode-tick preamble (app+0x3A4 == 0 → 1, phase 0x181, beat 4) does not happen:
app+0x3A4 is already 1 after Init_Task.

### 3.7 Mode-tick case 3

A subdivision change (FUN_080DA472) runs mode-tick case 3, which sets the second LFO
(app+0x640) to one step period: FUN_080C0E48(lfo, clock, app+0x668 = 1.0, f2u(scaled period))
→ `rate = 1 / ((u2f(n) / 1.0) / 48)`, phase 0 (`ProgramLayer::tempo_sync`). Its engine-delay
sync (engine+0x5E74, 0 in MOSAIC) and tap history (0x11901450) are not modelled.

## 4. Presets without a program

`is_ported(p)` is true for 20–23. Another factory preset loads through the same change (the
fades, the release, the control-state reset, its descriptor's step count) and registers no
callback: the grain engine gets no launches and falls silent. A user slot (44–59) in the
firmware loads a preset stored on the SD card (not modelled: no card in the emulator); the
port's load registers no callback either (`select` clears it, and clears a factory apply still
deferred by a load in a subdivision change's mode ticks), so the shared chain runs with the
grain engine silent, as for an unported factory preset. The wet chain's input is the grain
engine's output, so with the engine silent the wet path carries only the tails of what played
before; the dry path is unchanged.

## 5. Not modelled (and why it is safe here)

- The looper (Plan 6): its process, its input obj+0xFEC / +0x102C, its routing bytes' "on"
  paths, its enable request, B[obj+0xFE2/3]. Stopped, its output is silence (asserted).
- Hold and Reverse (Plan 4): the engage's Hold release and the load's Hold setter run with Hold
  off.
- The mute's ring-copy flag 0x11902FE4 (FUN_11A04F6E): it stops the emulator's ring copies
  while muted; nothing in the plugin needs it.
- GPIO, UI, LEDs, the relay hardware.
- The footswitch's trails variant (DAT_0800588C) and bypass.

## 6. Hand-offs (Task 16)

- The boot takes about 2 s of audio before MOSAIC A is loaded (5 910 blocks after the pot
  scan); the plugin may want to run it silently on activation (as mc-ref's pre-roll does).
- `Engine::reset` re-creates the engine (allocates): not for the audio thread.
- The Shift-layer defaults of `ControlState` are the firmware's power-on values (effect volume
  1.0, mod rate 0, reverb mode request 2 = Large Hall; Plan 4 Task 2, hold-reverse-survey.md
  §5), so they make no change in the first block, and the parity tests use
  `ControlState::default()` without overrides. `defaults_match_firmware_power_on` proves it.
  Fields without a firmware constant keep the plugin's defaults and name their source (pot or
  saved) in their doc comment.
- Input mode 0 (mono) ignores the DAW's right input.
- **Polarity.** The firmware negates its input and not its output (audio-io.md), so the dry path
  is inverted: `out = -FIR(in) · dry + wet`. Faithful, but the pedal's analog stages probably
  compensate; mixed with the dry track (a parallel bus, the host's dry/wet) the dry parts
  cancel. A negation at the plugin boundary (both directions, or the output only) would not
  touch the bit-exact core: a Task 16 decision.

## 7. Proof

`cargo test -p mc-diff --release --test engine_blocks`:

- `engine_blocks_match_firmware_from_snapshot`: `decode_engine` on the `mosaic-a` fixture,
  3000 blocks of noise (bursts of 300 blocks with 300-block gaps), the knobs CC 6, 7, 8, 9, 11,
  12 set to seeded values every 500 blocks (MIDI on the firmware, `v / 127` in `ControlState`):
  every output word bit-exact, the looper's output silent; with `ENGINE_DEEP=0` also every
  module state after every block (gains, the three band filters, envelope, resonant filter,
  pitch modulation, every grain-engine field, control clock, preset control state, program
  layer fields, MOSAIC state, input FIR states, reverb with its lines; not the knob targets,
  the record buffer or the engine-level routing/relay/counter). Coverage:
  over 1000 blocks with effect output and with voices playing.
- `engine_cold_start_matches_mc_ref`: `MicrocosmEngine::new()` against `boot::boot` (93 blocks,
  both silent), the engage (CC 102), Mix 80, Activity 64, Repeats 70, Space 50, Filter 100 on
  both sides, the silent pre-roll until the power-up load has completed and the gains settled
  (5 910 blocks, preset 20 loaded), then 10 s of test signal (noise bursts, a 50 Hz-8 kHz sine
  sweep, decaying plucks): every output word **bit-exact** (no RMS fallback needed). About
  2.5 minutes in release (the emulator).

- `engine_program_changes_match_firmware`: from the `mosaic-a` snapshot, Time to 8X (CC 10),
  then Program Changes 21 → 22 → 23 → 20, each held 1600 blocks with knob changes and noise
  bursts; MIDI PC on the firmware, `ControlState::preset` in Rust (`apply_controls` →
  `select_preset` → the change, the load with `chain_filters_reset`, the apply). Output words
  and the grain engine's random generator equal every block; with `ENGINE_DEEP=0` every
  compared module too. About 850 blocks with voices under each of B, C, D and A. Two test-side
  rules found here: a knob CC repeating the knob's value is not mirrored (the firmware's
  handler re-runs the setter, restarting the Mix and Space glides; a `ControlState` or a pot
  sees no change), and the Time change gets its own block (§1 step 2).

The boot was matched step by step against the firmware from `boot::run_init` (every decoded
module after the first tick and after blocks 1, 20-22, 30-31, 92-95, 200, 1000, 3000 and
5000). Two steps were found only by the cold-start comparison: FUN_080DCE78's step 11 (the
record buffer was the only state that differed: the engine's input filter) and case 3's LFO.

`cargo test -p mc-dsp --release --test engine_behaviour -- --include-ignored`:
`preset_switch_storm_stays_bounded` (8X, Activity and Repeats full; a switch every 100 ms for
10 s, each second seven onto one MOSAIC variant, then three random over all 60: finite, peak
0.84 with nothing at the output clamp and no saturated effect sample, voices within the
budget, up to 5 voices, 15 switches landing while 3+ played, 19 loads),
`silence_after_noise_decays` (wet only: 5 s of noise into MOSAIC A with Space 0.6, then 31 s
of silence: a tail (-21 dBFS in the first second), MOSAIC's replays until about 16 s, below
-80 dBFS from 17 s on and constant DC, §1.3), `renders_ten_times_realtime` (12 voices playing
in every block: 10 s in about 0.21 s on an M-series Mac, release),
`unported_presets_silence_the_grain_engine` (wet only; presets 0, 19, 24, 44, 59 after MOSAIC
A: loaded, no program, no grain, the effect path open and the pitch modulation running),
`user_slot_after_a_deferred_apply_runs_no_program` (MOSAIC B's load lands in a subdivision
change, then preset 44: no program runs after it loads), `reports_dry_latency_and_looper_status`.

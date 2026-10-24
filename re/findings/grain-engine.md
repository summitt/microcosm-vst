# Grain engine: process, delay and setters (Plan 3 Task 12)

Clean-room spec for `crates/mc-dsp/src/voice/{engine,delay,setters}.rs` (`GrainEngine`,
`GrainDelay`, `Launcher`, `LaunchArgs`) and `BandFilter::process_sample`. Proven bit-exact
against the emulator by `crates/mc-diff/tests/grain_engine.rs` (§9). The voice's trigger and
render are in `voice-trigger.md` and `voice-render.md`; this note adds the engine around them.

Sources: `re/tools/fn.sh` decompiles and the instruction listings (`re/ghidra_export/asm.tsv`;
`Machine::disasm` where Ghidra stopped at an undecoded instruction, FUN_11A069E0) of the
functions named below. Ghidra's C loses most register-passed arguments of the setters' calls
and models the zero-length circular buffers (`L` registers) as "in_B0" arithmetic; **the
instructions are the reference**. `*` is `mul_fr_t`, `+`/`-` saturate unless marked wrapping,
`wrap(x, m)` adds or subtracts `m` once.

## 1. Object and call

The engine is the module at 0x08006450 (vtable 0x11B00C7C, constructor FUN_080BFB52), size
0x6030 (the last field read is +0x6024; the constructor writes +0x6018 and +0x602C, unmodelled).
The main process calls `vtbl[2]` = **FUN_080BA72C(engine, buf)** once per 16-sample block with
`buf` = the audio object's +0xE4C: words 0-15 come from obj+0xF54 ← obj+0x9CC, the **second
codec word's channel** (mc-dsp `l`), words 16-31 from obj+0xF94 ← obj+0xA0C (`r`). So the record
buffer's left channel, the voices' `out_l` and the engine output's first half are all mc-dsp
`l` (closes Task 11's question). The engine's output is its own +0x80 (left) / +0xC0 (right),
which the main process reads (and band-filters at obj+0x173C).

The process does **not** take the onset level: onsets are recorded by FUN_080BA4A8 (§5), which
the control layer calls (FUN_080D6308 / FUN_080D6C96, when its detector fires). It reads the
sample clock 0x11B00968. The port's signature is therefore `process(input_l, input_r, clock,
out_l, out_r)` (the brief's `onset` argument is dropped, `clock` added).

## 2. Field map (engine offsets; w word, b byte, f float, a 9.31 word + byte)

| Off | Port name | T | Meaning |
|---|---|---|---|
| +0x3D | enabled | b | module enabled (FUN_11A016D4 reads it); 0 → the process passes its input through. The module constructor FUN_11A04C58 sets 0; the boot enables it (fixture: 1) |
| +0x78 | (record pointer) | w | DDR record buffer, 0x180000 left words then 0x180000 right (`RecordBuffer`) |
| +0x80, +0xC0 | out_l, out_r | w×16 | output block |
| +0x100 | steal_voice | w | voice released for being over budget this block, else 0x472 |
| +0x104, +0x110 | unk_104, unk_110 | b | cleared by the reset; not read here |
| +0x108, +0x10C | length_voice, length_scaled | w | FUN_080BF8CC: `f2u(u2f(voice[+0x108].len_req) * x)` |
| +0x118 / +0x11C / +0x120 / +0x124 | fade_out / fade_step / gain / gain_target | b/w/w/w | engine fade (FUN_080B79B0; §3 step 3) |
| +0x12C | write_pos | w | record write position |
| +0x144 | initialized | b | first process done (§3 step 9) |
| +0x148..+0x178 | (pointers) | | copies of +0x78..+0xA8 written by the first process; not modelled |
| +0x17C / +0x184 / +0x188 | voice_spread / voice_spread_count / unk_188 | f/w/w | FUN_080BC9FC; constructor 1.0 / 0x472 / 0x472 |
| +0x180 / +0x18C | voice_count / render_count | w | 12 / 12 (written each process; constructor 1 / 12) |
| +0x190 | voice_budget | w | playing-voice budget (DAT_080065E0), written by the control tick's governor |
| +0x19C | current_voice | w | voice being rendered / summed |
| +0x1A0 | random_len_max | f | longest random grain length |
| +0x1A4 | interval_arg | w | last argument of FUN_080BB440 |
| +0x1D8 / +0x1DC / +0x1E0 / +0x1E8 | hold / hold_until / record_level / hold_settle_until | b/w/w/w | Hold (§3 step 10) |
| +0x1E4 | hold_time | w | clock Hold was last engaged at (written by the Hold setter FUN_080BB59A only; Task 14) |
| +0x1EC | next_index | b | next voice index for the first process |
| +0x1F0 + 0x748 i | voices[i] | | the 12 voices (`voice-trigger.md` §3, `voice-render.md` §3, and §2a below) |
| +0x5950 | pan_centred | w | FUN_080BA484's value; 0 crosses the feedback channels (§3 step 10) |
| +0x5954 / +0x5958 | cleared / cleared_time | b/w | set by the clear FUN_080BA642; the launcher reads +0x5958 |
| +0x595C / +0x59DC / +0x5A5C / +0x5ADC | onsets pos / age / time / valid | w×32 ×3, b×32 | onset history |
| +0x5AFC / +0x5B00 / +0x5B04 / +0x5B08 / +0x5B0C / +0x5B10 | onset_next / onset_window / onset_window_req / onset_window_changed / onset_window_time / last_onset | w/w/w/b/w/w | onset ring index and window |
| +0x5B14, +0x5B60 | | | two objects (FUN_080C065E); not read here, not modelled |
| +0x5BAC | scratch | b×0x94 | per-preset scratch the reset clears (bytes and words of other presets' code) |
| +0x5C40 + 0x70 i | launchers[0..5] | 0x70 | grain launcher states (§6.3) |
| +0x5E70 | delay_level | w | FUN_080BA6F6's level (also written to the delay's target) |
| +0x5E78 | delay | 0x120 | `GrainDelay` (§4) |
| +0x5F94 | delay.on | b | the delay runs (= delay+0x11C; **DAT_0800C3E4**, which the MOSAIC applies set to 1) |
| +0x5F98 | delay.filter | 0x3C | `BandFilter` in the delay's feedback (constructor: low-pass 0.7, high-pass 0.33); +0x2C/+0x30 = delay.filter_out |
| +0x5FD4 | active_voices | w | playing voices counted at the start of the last process (DAT_0800C424, the governor's input) |
| +0x5FD8 / +0x5FD9 | clear_onsets / clear_trigger_times | b | requests (FUN_080B7B66 / FUN_080B7B54) |
| +0x5FDC | tempo_lengths | f×8 | tempo lengths, divisions 0-7 |
| +0x5FFC / +0x6000 / +0x6004 / +0x6008 / +0x600C | feedback_from / feedback_req / feedback_voice / feedback_xfade / feedback | w | voice feedback (§3 step 10) |
| +0x6024 | voice_gain_step | w | step of the per-voice gain ramps |

**The tempo table and the feedback words overlap.** FUN_080B7ADE (tempo length of division
`i`) accepts `i < 12` and reads engine+0x5FDC + 4i, so divisions 8-11 read the four feedback
words as floats; FUN_080BF058/FUN_080BF024 index unchecked, so division 12 reads +0x600C. The
port stores 8 tempo lengths and builds the 12-entry table (`tempo_table()`) the trigger reads
from them (a modes-test scenario with the feedback set found this). In MOSAIC the feedback
words are 0, so divisions 8-11 read 0.0.

Globals the engine owns: **0x11903344** release step (`release_step`; the render's
`RenderCtx::release_step`), **0x8C0001D4** onset clock while frozen (`hold_clock`; the MOSAIC
step reads it), **0x119032C4/C8** the delay's feedback pair (`delay.fb_l/fb_r`). The delay lines
are DDR **0x8C00098C** and **0x8C02098C**, 0x8000 words each.

### 2a. Voice fields added (offsets from the voice)

| Off | Port name | T | Meaning |
|---|---|---|---|
| +0x280 | tempo_free | w | non-zero: FUN_080BF058 does not resync this voice's length (MOSAIC: 1) |
| +0x284 | unk_284 | b | cleared by the reset |
| +0x2B0 | unk_2b0 | f | set to 1.0 by the reset (inside the object at +0x288) |
| +0x330 | onset_offset | w | onset modes 0/4: slots back / the slot; mode 2: random range |
| +0x34C | retrigger | b | set with `active` by trigger modes 0 and 2 |
| +0x358 / +0x360 / +0x35C | gain / level / gain_level | w | `gain_level = level * gain`, the target of the output ramp |
| +0x364 | gain_now | w | the output gain in use (ramped by the process) |
| +0x4E0 | rate_init | a | 1.0, written with `frac_rate` |
| +0x5D8 | unk_5d8 | b | cleared by the reset |

## 3. Process — FUN_080BA72C

1. `active = count_active()` (FUN_080B7C20: voices `i < render_count` — the **old** +0x18C —
   with `active == 1` and `no_window == 0`). `render_count = voice_count = 12`,
   `steal_voice = 0x472`, `active_voices = active`.
2. If `voice_budget < active` (signed): among voices with `active == 1`, `no_window == 0`, the
   one with the smallest `trigger_time` below the clock (unsigned, strict; ties keep the first)
   → `steal_voice`; if found, FUN_080BA556: `release_step = 0`, and if `< 12`, `releasing = 1`.
3. Voices with `state == 4` and `no_window == 0`: `out_l/out_r` = 0.
   Engine gain: if `gain < gain_target`: `gain = min(target, gain + fade_step)`; if above:
   `gain = max(target, gain - fade_step)` (the negate wraps); after a change FUN_080BA6F6
   (`set_delay_level(fr32_to_f(gain))`, §6.2).
4. Onset window: if `onset_window_changed`: slots with `onset_window < age` (unsigned) and
   `hold == 0` are emptied (`pos = age = 0x180001`, `valid = 0`); `changed = 0`,
   `onset_window = onset_window_req`.
5. `clear_onsets` and `hold == 0`: every slot emptied, flag cleared. `clear_trigger_times`:
   every voice's `trigger_time = 0`, flag cleared.
6. Every slot: if `hold == 1`, `time += 16` (minus 86 400 000 if above it, unsigned);
   `age = wrap(clock - time, 86 400 000)`; `valid = 1`; if `hold == 0` and (`onset_window <
   age` or `pos == 0x180001`): `age = 0x180001`, `valid = 0`. Then if `hold == 1`:
   `hold_clock = wrap(hold_clock + 16, 86 400 000)`.
7. Onset slots, for each of the 12 voices with `onset_follow == 1` (jump table 0x11B00DF4), into
   `onset_slot` (+0x438): mode 0 `wrap(onset_next - onset_offset, 32)`; 1 `wrap(onset_next -
   index, 32)`; 2 `wrap(onset_next - 1 - rand(0, onset_offset), 32)` (**one draw**, FUN_080E2D58);
   3 the last of slots **0-11** with `interval < write_pos - pos` (unsigned, wrapping) and
   `valid != 0`, else 0x473; 4 `onset_offset`; 5 and above 0x473.
8. If `enabled == 0`: output = input; return.
9. If `initialized == 0`: each voice's `index = next_index++` (and pointer copies, not
   modelled); `initialized = 1`; return (output unchanged).
10. Per sample `i`: `x_r = in_r * gain`, `x_l = in_l * gain`.
    **Voice feedback** (only if `feedback > 0` and the delay is off): with `a = feedback_req`,
    `c = feedback_voice`, `f = feedback_from`: if `a == c` and `f == c`: voice `f`, amount
    `feedback`; if `a == c`, `f != c`: voice `c`, amount `feedback * xfade`, then `xfade +=
    0x346DC`, and when `xfade == 0x7FFFFFFF`, `f = c`; if `a != c`: voice `f`, amount
    `feedback * xfade`, then `xfade -= 0x346DC`, and below 0: `xfade = 0`, `c = a`. The voice's
    previous output sample `i`, doubled (wrapping shift) and times the amount, goes through the
    delay's band filter (FUN_080B8544 = one `BandFilter` sample; outputs kept at filter
    +0x2C/+0x30) and is added: `pan_centred == 0` crosses (`x_l += out_r`, `x_r += out_l`),
    else straight. (Not used by MOSAIC: its delay is on.)
    **Record** by `hold`: 0 → if `record_level < 0x7FFFFF80`: `smooth(record_level, 1.0, 1e-5)`
    and write `x * record_level`, else write `x`; `write_pos = wrap(write_pos + 1, 0x180000)`.
    1 → if `clock < hold_until` (unsigned): if `hold_settle_until < clock`,
    `smooth(record_level, 0, 1e-5)`; `g = record_level`; `rec = x*g*g + rec*(1 - g)`;
    then advance `write_pos` (also when not mixing). Other values: no write, no advance.
    `smooth(v, target, r)` = FUN_11A01AEC with `c = f_to_fr32(r)`: if `v - c < target` → `v =
    target` (so rising to 1.0 snaps at once); else if `v < target` `v = min(target, v + v*c)`;
    else if above `v = max(target, v * (1 - c))`.
11. Render: for `i < render_count`: `current_voice = i`; if `state != 4` or `no_window == 1`:
    FUN_080B93DC(voice, write_pos) (`voice-render.md`), with the trigger context from this
    engine (`tempo_table()`, onsets, `voice_count`, `random_len_max`, `hold_settle_until`,
    the clock) and `release_step`.
12. Sum: `out = 0`; for each voice `i < render_count`: if `gain_now != gain_level`,
    `voice_gain_step = |gain_level - gain_now| >> 4` (saturating subtract and abs, arithmetic
    shift); per sample `current_voice = i`, `gain_now` steps toward `gain_level` by the step
    (clamped), `out[j] += voice.out[j] * (gain_now * gain)` — **the sum wraps** (no `(S)`);
    after the block `gain_now = gain_level`.
13. If `delay.on`: the delay (§4) on the output block.

## 4. Delay — FUN_11A064A2(delay, out, out, line_l, line_r, filter)

Called with `out` (engine+0x80) as both input and accumulating output, the lines and the band
filter at engine+0x5F98. Per block, before the samples:
- if `clear` and `level == 0`: both lines zeroed, `clear = 0`;
- `level` steps toward `level_target` by 0x51EB85, clamped;
- state machine (jump table 0x11B008D8), 9.31 constants at 0x11B00880..D0 (`ONE` = 1.0,
  `SETTLE_STEP` = 0x20C49C, `XFADE_STEP` = 0xE56042): 0 (settle down): if `settle >= 0`:
  `settle -= SETTLE_STEP`; if `settle <= 0`: `settle = 0`, `xfade = 0`, `count += 1`, and above
  250: `count = 0`, state 1. 1: `settle = count = 0`. 2: `count += 1`; if `settle < 1.0` and
  `count >= 250`: `count = 250`, `settle += SETTLE_STEP`, above 1.0: `settle = 1.0`, state 3.
  3: `settle = 1.0`; if a delay differs from its target: state 0, `count = 0`. 4+: nothing.
  (`settle` is not used by the audio.)
- the targets are read once.

Per sample: in state 1, `xfade += XFADE_STEP`; above 1.0: state 2, delays = targets, `xfade =
1.0`. `w = (write + 1) & 0x7FFF`; `read_r = (w - delay_r) & 0x7FFF`, `read_l = (w - delay_l)
& 0x7FFF`; `y = line[read]`; if `xfade < 1.0`: `y = line[(w - target) & 0x7FFF] * xfade.lo +
y * (1 - xfade.lo)`. `fb = y * gain` (globals 0x119032C4/C8); `(f_l, f_r)` = the band filter
on `fb`; `d = out + f` written at `w`; `o = (y + d * (-gain)) * level` (the negate wraps),
kept at +0xE4/+0xE8; `out += o`.

Setter FUN_11A069E0(delay, l_ms, r_ms) (`set_times`): `target = min(f2u(ms) * 48, 0x7FF0)`;
`xfade_len = max(|min((target_l << 8) - (delay_l << 8), 0x7FFF00) / 10000|, 1)` (a multiply
by 0x68DB8BAD and shift by 44); `+0x118 = 0`. Constructor FUN_11A06A64: `+0x00 =
0x7FFFFFFF`, `settle = 1.0`, delays 500, everything else 0.

## 5. Onset record — FUN_080BA4A8 (`record_onset`)

If `hold == 0` or `clock < hold_settle_until` (unsigned): slot `s = onset_next`: `age = 0`,
`valid = 1`, `pos = write_pos`, `time = clock`; `last_onset = s`; `onset_next = wrap(s + 1,
32)`; returns 1. Else returns 0. Callers: FUN_080D6308 (app: if `app+0x336 == 0` and
`app+0x66C == 1`, and on success `app+0xA0 = clock`; the MOSAIC step calls it) and FUN_080D6C96
(the control tick).

## 6. Setters (R5)

### 6.1 Which setters MOSAIC calls

Read from the apply callbacks A 0x8C048D94 and the shared 0x8C049134 (B 0x8C048F40, C
0x8C048FE4, D 0x8C049088 each call 0x8C049134, register their step callback with
FUN_080D5660 and call FUN_080E087C) and the step function 0x8C0498B0 (called with variant 0-3
by the per-step callbacks 0x8C048D82, 0x8C048F2E, 0x8C048FD2, 0x8C049076; its helpers
0x8C049834, 0x8C04978C and 0x8C0496E4 call no engine setter):

| Firmware | Port | Called by (value) |
|---|---|---|
| FUN_080BF916 | `reset_defaults(clock)` | A, B-D |
| FUN_080BB3E8 | `set_tempo_free_all(x)` | A, B-D (1) |
| FUN_080BEFDE | `set_trigger_mode_all(m)` | A, B-D (1) |
| FUN_080BC1DC | `set_interval_mode_all(m)` | A, B-D, step (4) |
| FUN_080BB440 | `set_interval_all(x)` | A, B-D (0) |
| FUN_080BB86E | `set_filter_on_all(x)` | A, B-D (1) |
| FUN_080BF6F6 | `set_sync_division_all(div)` | A, B-D (6) |
| FUN_080BA43A | `Voice::set_level(x)` | A (0.6), B-D (0.9), step |
| FUN_080BA484 | `set_pan_centred_all(x)` | A, B-D (0) |
| FUN_080BB338 | `set_speed_mode_all(m)` | A (0) |
| FUN_080BBC96 | `set_frac_rate_all(x)` | A (0) |
| byte 0x0800C3E4 | `delay.on` | A, B-D (1), written directly |
| FUN_080BB356 | `speed_mode(i)` | step |
| FUN_080BB31A | `set_speed_mode(i, m)` | step |
| FUN_080B7D3A | `onset_closeness(i)` | step |
| FUN_080BB036 | `set_delay_feedback(x, clock)` | step |
| FUN_080BA6F6 | `set_delay_level(x, clock)` | step (also the process) |
| FUN_11A069E0 | `delay.set_times(l_ms, r_ms)` | step (on 0x0800C2C8 = engine+0x5E78) |
| FUN_080BE45E | `launch_grain(l, &LaunchArgs, clock)` | step (3 sites) |
| FUN_080BC2F0 | `set_voice_gain(i, x)` | step |
| FUN_080BB8C4 | `set_voice_cutoff(i, c)` | step |
| FUN_080BB390 | `set_direction_all(dir)` | step |
| FUN_080B7C20 | `count_active()` | step |
| FUN_080B79D2 | `set_onset_window(x, clock)` | step |
| FUN_080BA4A8 | `record_onset(clock)` | step via FUN_080D6308 |
| FUN_080BB59A | `set_hold(on, clock)` | the preset load (FUN_080DCE78 → FUN_080D7BE0(app, 0), when app+0xBB5 is set; Task 14, re/findings/preset-mosaic.md §6) |

Task 13 added FUN_080BF0A8 `set_tempo_length(x)` (the tempo sync FUN_080E087C, which every apply calls; re/findings/control-tick.md §2.9). Also ported, for the preset change and the constructor: FUN_080B79B0 `set_fade`, FUN_080BA582
`release_voice`, FUN_080BA5FC `release_all`, FUN_080BA556 `release_voice_now`, FUN_080BF892
`set_feedback`, FUN_080BC9FC `set_voice_spread`, FUN_080BB6BA `set_onset_lag`, FUN_080B7B66 /
FUN_080B7B54 `request_clear_onsets` / `request_clear_trigger_times`. Not ported (no MOSAIC
caller): FUN_080BA642 (clear), FUN_080BA5D2, FUN_080BA67C (run-time edge-fade rebuild: no
static caller, and none of the MOSAIC callbacks reaches it), and the other accessors of
`engine_accessors.txt`.

The MOSAIC callbacks also write DAT_0800D450 = 10 (the governor's maximum voice index, Task 13)
and do not touch the audio object's band filter at obj+0x1700 (byte 0x08005EA8): the common
preset apply FUN_080DCE78 bypasses it (`= 1`, full band, `preset_apply_080dce78.c` l.66) and
only other presets' applies (HAZE, TUNNEL, …) un-bypass it, so in MOSAIC it stays bypassed. The
engine itself never touches it.

### 6.2 Semantics

Voice setters: FUN_080B81E2 trigger mode `m` (+0x204; jump table 0x11B00D08): 0 → state 0,
`retrigger = active = 1`; 1, 3 → `retrigger = active = 0`, state 4; 2 → `retrigger = active =
1`, state 0; others only store. FUN_080BA43A level: `level = x == 1.0 ? 0x7FFFFFFF :
f_to_fr32(0.75 x)`, `gain_level = level * gain`. FUN_080BA2CA gain: `gain = f_to_fr32(x)`,
`gain_level = level * gain`. FUN_080BA326 filter switch: stores, and 0 opens the filter
(cutoff 1.0, resonance 0). FUN_080B7FF0: `rate_init = 1.0` (0x11B00C88), `frac_rate = x`.
FUN_080B8068 rate: `f_to_accum(x)`. FUN_080BA40A: `crush_limit = f_to_fr32(x) * 0x7FFFFFFF`,
`crush_shift = 4`. FUN_080B7E8A: `no_window = x`, and 1 also `active = 1`, state 1.
FUN_080B7DE6 fixed start: a new value records the clock in `fixed_time`. FUN_080B8784
interval maximum by `interval_mode` (jump table 0x11B00D50): 0, 3 `x`; 1 `x/2 + index (x/2)`
(division truncates); 2 `x + index x`; 4 0; 5 `max(clock_mult * f2u(tempo(clock_div)), 300)`;
6 `max(f2u(tempo(clock_mult * rand(4, 6))), 300)` (**one draw**); 7+ unchanged; then
`>= 0x180000` → 0x17FFF0 (signed). FUN_080B885A random length: switching off while on sets
the length to `random_len_max`. FUN_080B8738 synced division: `sync_div = d`, length =
`tempo(d)` (FUN_080B8616).

Engine setters: `*_all` apply the voice setter to the 12 voices (FUN_080BB440 also stores
`interval_arg`; FUN_080BF6F6 then runs the resync FUN_080BF058: voices with `tempo_free == 0`
take `tempo[sync_div]` again). FUN_080BBD0E rate for all: a rate other than 1.0 also sets
`frac_rate = 1`. FUN_080BB036 / FUN_080BA6F6: `f_to_fr32(x)` if `clock > 96 000` else 0, into
the delay's gain / into `delay_level` and the delay's level target. FUN_080BF892 feedback:
`f_to_fr32(x < 0.85 ? x : 0.85)`. FUN_080B79D2 onset window: a new value sets the request,
`changed = 1` and the clock. FUN_080B7D3A: for voice `i`'s `onset_slot`, `age` = the history's
age; 0.0 if `age == 0x180001` or `onset_window < age`, else `1 - u2f(age) / u2f(window)`.
FUN_080B79B0 fade: `fade_out = f`, `fade_step = s`, `gain_target = f ? 0 : 0x7FFFFFFF`.
FUN_080BA582 / 5FC release: `release_step = f_to_fr32((1/48) / t)` (0x3CAAAAAB / t), and
`releasing = 1` for voice `i` (if `< 12`) / all. FUN_080BC9FC voice spread `x`: `s = 1 /
i2f(render_count - 1)`, `n = f2i(x / s)`, voices `0..=n` gain 1.0, `n + 1` gain `x - n s`, the
rest 0; `voice_spread = x`, `voice_spread_count = n`.

**Reset FUN_080BF916**, in order: `release_step = 0x51EB85`; trigger mode 1 for all;
`unk_104 = unk_110 = 0`; FUN_080BF8CC(1.0); onset window 0x180000; `tempo_free = 0` for all;
per voice: FUN_080BF22C (direction 0, `unk_284 = 0`; the voice named by its index byte gets
division 5 and its tempo length twice (FUN_080BF1F4, FUN_080BF024); speed 0; filter cutoff 1,
resonance 0; rate 1.0; 17 scratch bytes/words cleared; random length off; lag 0; crush period
request 0; `onset_offset = 1`; crusher off), filter mode 0, resonance 0, cutoff 1, filter
`mode_flag = 1` (voice+0x540), crush limit 0, crush period request 0, live path off,
`unk_5d8 = 0`, level 1.0, `unk_2b0 = 1.0`, `read_offset = 0`; crusher off for all; the delay
filter's bandwidth 1.0 (FUN_11A06F2E); delay level 0; delay feedback 0; delay off; feedback 0;
onset follow 0, onset mode 0, gain 1.0 for all; filter switch 0; fractional rate 0; rate 1.0;
lag 0; direction 0; speed 0; trigger mode 1; window 0; random lag 0; synced division 5 (and
resync); `pan_centred` 0; pan mode 3; interval mode 4; interval 0; random length off; length
range 0, 0, off; synced length off; the scratch block (memset 0x94) and the five launchers
(FUN_080B7C72; bytes +0x12, +0x13, +0x3D..+0x3F of each are not cleared) cleared. (Several of
these arguments are passed in registers left over from the previous call; the reading above is
the one the differential test confirms.)

### 6.3 Grain launcher FUN_080BE45E (`launch_grain`)

19 arguments (engine; then `LaunchArgs` fields 2-19 as listed in `setters.rs`; the 4th, 13th
and 15th are not read; the 12th is the launcher state, 0x70 bytes at engine+0x5C40 + 0x70 k).
Steps:
1. `count == 0` → `count = end_voice`, `start_time = clock`.
2. `due = interval < wrap(clock - last_time, 86 400 000)` (unsigned).
3. If `forced` or `len_arg != len` (float compare): `due = 1`; if `0.4 < random_len`: `r =
   rand(0, 6)` (**one draw**) picks `len` (jump table 0x11B00E34): 0 `x < 2y ? x : 2y`; 1
   `2x < y ? 2x : y`; 2 `2y < x/2 ? x/2 : 2y`; 3 `x`; 4 `y`; 5 `x < y ? x : y` (x = `len`, y =
   `len_alt`), 7 (rounding) keeps it; else `len = x`. Then `len_arg = x`.
4. `interval = f2u(len * interval_mult)`.
5. `v` = FUN_080BB0CE(first_voice, end_voice): if `count_active() < budget` and `first <
   end`, the first voice in the range with `active == 0` and state 4; else 0x472.
6. Not `due`, or no voice, or `count_active() >= 9` → return 0.
7. Voice `v`: trigger mode 1; interval mode 0; interval `f2i(interval_scale)` if `forced`,
   else `f2u(i2f(rand(0, 1)) * interval_scale)` (**one draw**); onset follow: off if
   `follow_onsets == 0`, else on with mode 0 / offset 1 if `onset == 1`, else mode 5 at fixed
   start `onset`; window `window`; length `f2u(len * (4 at speed 2, 2 at speed 1, else 1))`
   via `u2f`; if `forced`, speed 0 and `0.1 < copy_speed`: speed request = voice 0's speed;
   if `gain < 1.0`: gain; lag request = `lag` (byte); if the last onset's slot is valid,
   `cleared_time < clock`, `active_voices < budget - 1` and `count_active() < budget - 1`:
   state 0 (start at once).
8. `last_time = clock`, `voice = v`, `count -= 1`; return 1.

## 7. Power-on (constructor FUN_080BFB52)

Zeroed memory, then: module base (vtable, +0x3D = 0 disabled), the 12 voice constructors
(`Voice::new`), two objects at +0x5B14/+0x5B60, the delay constructor, the delay filter with
low-pass 0.7 and high-pass 0.33, +0x6018 = 0xCCCCCD0, `voice_budget = 13`, onset window and
request 0x180000, +0x3E = 0x67, `voice_spread = 1.0`, +0x184 = +0x188 = 0x472, `voice_count =
1`, the edge-fade tables (`EdgeFades`), +0x3C = 0, +0x08 = `f_to_fr32(0.999)`, the voice
spread 12.0 (FUN_080BC9FC reads `render_count` = 0 there: `s = -1`, `n = -12`, every voice gain
0), interval 15 300 (voices: mode 0 → `interval_max = 15300`), `render_count = 12`.
`GrainEngine::new()` is this state (`new_matches_constructor`). The generator is the power-on
`Rng`. The boot then enables the module and loads a preset.

## 8. Interface for Task 13 (control tick, governor)

The governor (in FUN_080DED5C) reads `active_voices` (engine+0x5FD4 = DAT_0800C424, counted at
the start of each process) and writes `voice_budget` (engine+0x190 = DAT_080065E0 =
`min(DAT_0800D450 + 1, 13 - load)`); the load score 0x0800D44C is the tick's own. The port
exposes `active_voices()`, `voice_budget` / `set_voice_budget(n)`, `under_budget()` (=
`active_voices < voice_budget`, what the pitch modulation's depth control takes) and
`count_active()` (the live count, FUN_080B7C20, which the step code uses), and
`request_clear_onsets()` / `request_clear_trigger_times()` (the tick calls FUN_080B7B66 /
FUN_080B7B54). The tempo sync FUN_080E087C writes `tempo_lengths` (Task 13).

For Task 14: the engine owns the generator (`GrainEngine::rng`): a `PresetProgram::step` that
draws must use `e.rng` (the plan's separate `rng` argument would alias it). The step reads
`hold_clock` (0x8C0001D4) and the launchers are `e.launchers[0..5]`. (Task 14: the MOSAIC step's
three launch sites pass the launcher states +0x5C40, +0x5CB0 and +0x5CB0 —
re/findings/preset-mosaic.md §7.)

## 9. Not modelled, limits, risks

- Onset slots >= 32 other than 0x473 (Task 10's question): the process produces them only for
  mode 2 with `onset_offset >= 31` or mode 0/4 offsets outside 0..32. MOSAIC's launcher sets
  modes 0 (offset 1) and 5 only, so they are unreachable in MOSAIC. FUN_080B7D3A with such a
  slot reads outside the history: not modelled (0.0).
- Record positions outside the buffer after the render's single wrap (Task 11): not proven
  unreachable (long grains with long intervals could get there); never seen in the captures;
  the port wraps again (accepted, as in Task 11).
- The first process's pointer copies (+0x148.., voice+0x368), the voice filter's clock word
  (F+0x00, written by the cutoff setter, no reader: `chain-lowpass.md`), engine +0x00..+0x3C
  (module base), +0x5B14..+0x5BAC and the launchers' unused bytes are not modelled; the tests
  check that the firmware leaves every other unmodelled byte unchanged.
- Divisions above 12 in FUN_080BF058 read past +0x600C: not modelled (0.0).
- `f2u`/`f2i` out of range (`rom-routines.md`, low confidence) shape the launcher's lengths and
  intervals for extreme arguments; the tests use MOSAIC-like magnitudes.

## 10. Verification (`crates/mc-diff/tests/grain_engine.rs`)

- `process_matches_firmware_over_mosaic_a`: every engine process call in 3 000 blocks of MOSAIC
  A (`mosaic_a()` + CC 6 = 127, CC 10 = 127, input 50 noise / 50 silent blocks): 3 000 calls.
  Each: every modelled engine field (12 voices with their filters, onset history, launchers,
  scratch, delay with its filter), the generator, the globals, the output, the unmodelled engine
  bytes unchanged, the 32 record samples and the delay samples written (the whole lines after a
  clear). The record buffer (12 MB) and the delay lines are read once and mirrored by the port;
  at the end they still match in full. Reached: delay on in every call, delay states 0-3 (8
  cross-fades), 29 triggers, voice gain ramps, onset-following voices.
- `process_matches_firmware_over_modes`: 3 000 direct calls on the engine as the previous call
  left it, perturbed to reach (each at least 20 times): disabled, first call, Hold 1 (mixing,
  fading, held) and 2, record-level smoothing, the voice feedback (fading in, out, crossed and
  straight), voice stealing, gain up and down, onset-window change, both clear requests, onset
  modes 0-7, delay settle down, cross-fade start and end, settled, time change, state 4 and the
  clear.
- `engine_setters_match_firmware` (1 398 calls): the A and B-D apply sequences, 20 resets from
  varied states, and sweeps (the protocol's 131 values for float setters; every mode value for
  the mode setters; interval modes 0-8 × 9 values with random clock divisions and multipliers;
  divisions 0-12).
- `voice_setters_and_getters_match_firmware` (2 000 calls): speed getter/setter, onset
  closeness, active count, onset record, on randomised voice and onset states (return values
  compared).
- `launch_grain_matches_firmware` (3 000 calls): MOSAIC-like arguments and variations; launched
  and not, forced, random lengths, no onset follow, fixed starts, gain, immediate start, 2x and
  4x lengths (each at least 20 times).
- `new_matches_constructor`, `constants_match_firmware` (the delay's 9.31 constants and the
  rate reset value); unit tests in mc-dsp pin the float immediates.

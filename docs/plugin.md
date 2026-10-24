# Microcosm VST3 plugin

A personal Rust VST3 recreation of the Hologram Microcosm pedal (crate `crates/mc-plugin`, nih-plug + egui). macOS arm64 only, unsigned, for personal use.

## Build

```sh
cargo xtask bundle mc-plugin --release
# -> target/bundled/Microcosm.vst3
```

Validate (including GUI tests):

```sh
tools/pluginval/pluginval.app/Contents/MacOS/pluginval \
  --strictness-level 5 --validate-in-process --validate target/bundled/Microcosm.vst3
```

## Install

```sh
rm -rf ~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3
cp -R target/bundled/Microcosm.vst3 ~/Library/Audio/Plug-Ins/VST3/
```

## Uninstall

```sh
rm -rf ~/Library/Audio/Plug-Ins/VST3/Microcosm.vst3
```

## What works now

- VST3 effect "Microcosm" by Panic Signals, stereo in/out, with the egui pedal-face editor. The host adapter sums the input to mono, (L+R)/2, before the engine: stereo width collapses and hard-panned material comes through 6 dB down.
- The engine is the port of the pedal's firmware (`mc_dsp::MicrocosmEngine`). It runs in the firmware's power-on input mode, mono: it reads only its left input (the pedal's mono jack) and ignores its right one, as the firmware does. The engine is not changed to sum; the adapter's sum above is what reaches its left input.
- All pedal parameters exposed for host automation, plus the 60-position preset selector and user presets (saved with the host session).
- Host tempo drives effect timing (strip shows "(host)" while playing, "(free)" when the transport is stopped).
- The engine runs at 48 kHz in 16-sample blocks; the host adapter resamples for other rates and handles odd buffer sizes.
- Reported latency: the adapter's 16-sample block plus the engine's 17-sample input filter, 33 samples at 48 kHz (more at other rates, for the resamplers).
- On activation the plugin runs the firmware's boot (about 2 s of engine audio, on silence, in a few hundredths of a second) so the first block already plays MOSAIC A. A second engine is booted beside it: a host reset swaps it in without allocating. Further resets keep the engine's state (tails included) until deactivation, which boots the spare again. A state load while active (preset browsing, undo) keeps the playing engine and boots nothing, unless the sample rate or buffer size changed; the restored preset loads as a normal preset change.
- Polarity: the firmware's dry path is inverted (`out = −FIR(in)`, `re/findings/audio-io.md`); the plugin multiplies the engine's output by −1, so the dry signal (Mix at 0) is in phase with the DAW's input. The bypass path is not inverted.

## Sound status

Each preset carries a confidence label; the strip's DSP note shows it for the effect the engine runs (`DSP: emulator-matched`, or `DSP: <EFFECT> not ported yet`).

| Presets | Label | What plays |
|---|---|---|
| MOSAIC A–D (20–23) | emulator-matched | The whole engine, bit-exact against the firmware in the emulator. `cargo test -p mc-diff --release --test engine_blocks`: MOSAIC A from a firmware snapshot with knob changes and from a cold boot through 10 s of test signal, and the Program Changes A → B → C → D → A through the plugin's preset path (each preset held for 1600 blocks at 8X with knob changes; output words and the grain engine's random generator equal every block). `--test mosaic`: each program's per-tick code and apply against the firmware's, state compared every tick. |
| ARP, INTERRUPT, BLOCKS, GLIDE, SEQ A–D (0–19) | unverified (not ported) | The shared chain (input, filters, pitch modulation, reverb, Filter, Mix) with the grain engine silent: dry plus reverb, no effect. |
| HAZE, TUNNEL, STRUM, PATTERN, WARP A–D (24–43) | unverified (not ported) | As above. |
| USER 1-A … 4-D (44–59) | the label of the effect saved in the slot | The saved effect with the saved controls; an empty slot keeps the effect already running. |

Not ported in any preset yet: the looper (Plan 6); its controls pass audio through unchanged.

## Hold and Reverse

Hold (the right footswitch, or the `hold` param) and Reverse (a click on the selector, or the `reverse` param) are the firmware's, bit-exact on MOSAIC A–D (`cargo test -p mc-diff --release --test hold_reverse`; `re/findings/hold-reverse-survey.md`). The engine is the source of truth: the HOLD light and the strip's FWD/REV show the engine's state (`status().hold`, `status().reverse`), not the params.

- Hold engages on the `hold` param's off→on edge and freezes what MOSAIC plays: the capture keeps recording for 0.25 s at full level, fades, and stops 8.2 s after the press. A repeated "on" never re-arms the capture.
- Like the pedal, these release Hold: the engage (not reachable from the plugin), the **bypass** (its rising edge; the pedal's FUN_080DC198; a Hold request while bypassed is dropped), and **COPY** (a selector long press; the pedal's FUN_080D999A, bit-exact against CC 45). Reverse is untouched by both. A save does not release Hold. Preset changes keep Hold, factory or USER (the firmware releases on a load only while Hold is off).
- After such a release the editor turns the `hold` param off (on the GUI thread; the audio thread never writes params). Until it does, the param reads on while Hold is off; turning it off and on again engages Hold.
- **Editor closed:** nothing turns the param off after a release. A host lane or generic UI can show Hold on after a bypass or COPY until the editor opens or the param is toggled (Ruling P8). That stale `hold` = on is saved with the session, so recalling the session engages Hold. A host reset that swaps in the spare engine also sees the param as an edge and engages Hold again.
- **Automation:** the editor's write that turns the param off is a parameter change like a click. In hosts such as Live, if it happens while a `hold` automation lane plays, it counts as a user override and can disable the lane until automation is re-enabled.
- Momentary Hold style: Hold is on while the footswitch is held. The gesture timings (`HOLD_MS` = 800) are the plugin's, not the firmware's (UI only).
- Session recall: the boot runs with Hold and Reverse off. A session saved with Hold on engages Hold on the first block the host plays. It captures whatever the track feeds when the session opens, which is often silence; a saved Reverse applies on that block too. No engine state is restored.
- Differences from the pedal:
  - The plugin's bypass is the host adapter's crossfade, not the firmware's bypass path. The engine stays engaged, so a Hold request while bypassed engages it and the plugin releases it again in the same block. The HOLD light stays off and the editor turns the param off, as the pedal drops the request. Unlike the pedal's drop, the engine's capture is re-armed (inaudible: its input is silent while bypassed).
  - A USER slot recall with Hold off: the pedal re-runs the engine's Hold-off setter (12 times, which re-arms the capture). The plugin does the same only when the slot's effect differs from the one running (the engine then loads it, and that load releases). When the effect is already running, the engine loads nothing and the setter does not run. Nothing audible changes with Hold off. This is unproven: the emulator has no SD-card presets.

## Parameters

Parameter IDs are permanent. See the parameter table in
`docs/superpowers/plans/2026-10-23-plan2-plugin-shell.md` (Task 4).

## Acceptance checklist (Ableton Live 11)

1. Rescan plugins; "Microcosm" by Panic Signals appears under audio effects.
2. Insert it on a track; the pedal face opens and the strip shows the Live tempo with "(host)".
3. Change Live's tempo; the strip follows.
4. Stop the transport; the strip shows "(free)".
5. Turn knobs; hover shows values; Shift (hold SELECT or keyboard Shift) shows the secondary functions.
6. Rotate the selector through all 60 positions; names match the PC chart.
7. Automate Mix and Preset from the arrangement; the UI follows.
8. Save and reopen the Live set; parameters and user presets are restored.
9. Close and reopen the editor 5×; no crash.
10. Audio plays with no clicks at 44.1 kHz and 48 kHz.
11. Listening: MOSAIC A, B, C and D each change the sound (repeats and grains with Activity and Repeats up); the strip shows "DSP: emulator-matched". Another effect (e.g. ARP A) shows "DSP: ARP not ported yet".
12. Listening: with Mix at 0 the audio passes dry; duplicate the track without the plugin and flip one track's phase in Live (Utility): the sum is much quieter than either track (it cancels; the input filter's band limit leaves a residue). Louder than one track alone would mean the dry path is inverted.
13. Listening: on MOSAIC A with Activity up, play a phrase and press HOLD; stop playing. The grains keep playing the frozen phrase (well past 10 s) and the HOLD light stays on; press HOLD again and the sound decays.
14. Listening: click the selector (FWD/REV); new grains play backwards and the strip shows REV; grains already playing finish in their direction.
15. With Hold on, press BYPASS twice: Hold is off afterwards (light and param). With Hold on, long-press the selector (COPY): Hold is off. Reverse stays as it was.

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

Not ported in any preset yet: the looper (Plan 6), Hold and Reverse (Plan 4); their controls pass audio through unchanged.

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

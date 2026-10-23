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

- VST3 effect "Microcosm" by Panic Signals, stereo in/out, with the egui pedal-face editor. The input is summed to mono, (L+R)/2, like the pedal: stereo width collapses and hard-panned material comes through 6 dB down.
- All pedal parameters exposed for host automation, plus the 60-position preset selector and user presets (saved with the host session).
- Host tempo drives effect timing (strip shows "(host)" while playing, "(free)" when the transport is stopped).
- The engine runs at 48 kHz in 16-sample blocks; the host adapter resamples for other rates and handles odd buffer sizes.

## Placeholder DSP

The audio path is currently a **dry pass-through**. The Microcosm effect algorithms are not implemented yet; knobs, presets and automation work but do not change the sound.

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
10. Audio passes through dry (placeholder) with no clicks at 44.1 kHz and 48 kHz.

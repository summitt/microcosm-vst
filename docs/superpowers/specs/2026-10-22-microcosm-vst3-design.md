# Microcosm-style VST3 plugin — design

Date: 2026-10-22
Status: approved by the user 2026-10-22

## Intent

The user wants the sound of the Hologram Microcosm pedal inside their DAW. They do not own the pedal.
The plugin is a Rust VST3 that recreates all of the pedal's effects so that **each of the 44 effect presets
sounds like the pedal**, driven by a UI that looks like the pedal face.

Because there is no hardware to compare against, the pedal's own firmware (v1.13, already unpacked and
loaded into Ghidra — see `re/NOTES.md`) is both the specification and the reference: we run its real DSP
code in an emulator to produce reference audio, and the plugin is tested against that.

## Goals

1. All 11 effects × variations A–D (44 presets): ARP, INTERRUPT, BLOCKS, GLIDE, SEQ, MOSAIC, HAZE, TUNNEL,
   STRUM, PATTERN, WARP — matching the firmware's behaviour.
2. The shared signal chain from the manual: input envelope follower, Activity / Repeats / Shape macro
   controls, Time subdivision, Hold sampler, Reverse (effect direction), pitch modulation (depth/rate),
   resonant low-pass filter, stereo reverb with 4 modes (Bright Room, Dark Medium, Large Hall, Ambient),
   Mix and effect volume.
3. The 60-second stereo phrase looper with its options: Pre-FX / Post-FX routing, Quantize, Burst, Looper Only,
   playback speed (stepped and continuous, ¼×–4×), reverse, loop level, fade time and fade shape
   (in/out, in only, out only), Rec>Play>Dub and Rec>Dub>Play order, undo overdub, stop, erase.
4. Tempo always follows the DAW host tempo; the Time knob selects only the subdivision
   (¼, ½, TAP(=1×), 2×, 4×, 8×). The pedal's Tempo mode and tap tempo are not used for effect timing.
5. UI = replica of the pedal face (option **B** chosen in the mockup session): 8 knobs with Shift
   secondary functions, preset selector with bank LEDs and the A–D indicator bars, Select/Shift, Phrase
   Looper and Reverse buttons, looper option LEDs, and 3 clickable footswitches (Tap/Rec-Play-Dub,
   Bypass, Hold/Stop-Erase). Plus a thin status strip on top showing preset name, host tempo, subdivision,
   looper position/length and direction; hovering a knob shows its exact value including its Shift
   function.
6. Every knob/button is a DAW automation parameter, mirroring the pedal's MIDI CC list (manual p.20).
7. A firmware emulator that runs the pedal's real audio code to generate reference audio, and an automated
   comparison suite (plugin DSP vs emulator) per preset.

## Non-goals

* Hardware-only features: true/buffered bypass relays, input level and mono/stereo jumpers, expression
  pedal input, MIDI clock out / MIDI thru, global-configuration menu, SD card, firmware update.
* Formats other than VST3 (CLAP/AU may come for free from the framework but are not required or tested).
* Recreating the pedal's own tap-tempo / Tempo-knob behaviour for effect timing (host tempo replaces it).

## Anti-goals (failure even if it "works")

* Shipping or embedding any firmware code, binary data or ROM contents in the plugin. The plugin is written
  fresh from what the reverse engineering teaches us; constants and tables we learn are re-expressed in our
  own code. The emulator and firmware stay local tools in `re/`, never part of the plugin build.
* Presets that "sort of" resemble the pedal: anything not verified against the emulator counts as unfinished.

## Constraints and facts we already know

* Target platform: macOS (the user's machine; Apple Silicon assumed — builder to confirm with `uname -m`).
* Firmware facts (observed, `re/NOTES.md`): ADSP-BF70x Blackfin+, FreeRTOS. Audio runs in **16-sample
  blocks at 48 kHz in 1.31 fixed point with saturating arithmetic**; main process `FUN_11a02f48`;
  a module system with a 12-voice engine (`FUN_080bfb52`, voices of 0x748 bytes) and a second, type-3
  module (`FUN_11a0ac40`). Calls ~23 routines in the BF70x boot ROM that is not in the update.
* Ghidra 12.1.4 with the geepot Blackfin extension plus our Blackfin+ additions (`re/sleigh/bfin_plus.sinc`)
  decompiles the image; the decompile and xrefs are exported in `re/ghidra_export/`.
* A background reverse-engineering pass is documenting vtables, preset dispatch, the voice struct and
  knob mappings into `re/NOTES.md` and `re/findings/`.

## Decided "how"

* Plugin format: VST3. Language: the user later handed this to Claude ("use whatever language is best"). Emulator/reference tools are Rust (icicle-emu); the plugin language is decided in Plan 2 (Rust/nih-plug or C++/JUCE).
* Framework: `nih-plug` (VST3 export), with an immediate-mode GUI via `nih_plug_egui` *(Claude's call — the
  user accepted the nih-plug default; GUI toolkit is the builder's choice if egui can't do the knob art well)*.
* Accuracy reference: a Blackfin+ emulator running the firmware's audio path (user approved).

## Architecture (Claude's proposal)

Cargo workspace in the project folder:

| Crate | Role |
|---|---|
| `bfin-emu` | Blackfin+ instruction-set interpreter in Rust, loads `re/build/mc_app.elf`. Implements the instructions the audio path actually executes (incl. Blackfin+ 64-bit forms, hardware loops, circular DAG addressing, 40-bit accumulators, multi-issue packets). The missing boot-ROM routines are implemented as high-level stubs (HLE) keyed by address, each documented with the evidence for its semantics. Peripherals are stubbed; FreeRTOS is bypassed by calling the init and audio callbacks directly. |
| `mc-ref` | CLI harness on top of `bfin-emu`: sets the firmware's parameter state (preset, knob values, tempo/subdivision, hold, reverse, looper actions) at the layer where the control task writes them, feeds a WAV through the 16-sample audio callback, writes the output WAV. |
| `mc-dsp` | The plugin's DSP engine, written fresh. Runs internally at **48 kHz in 16-sample blocks, mirroring the firmware's fixed-point formats and saturation** wherever they shape the sound, so it can be compared sample-for-sample where the firmware is deterministic. Pure library, no plugin dependencies, real-time safe (no allocation/locking in `process`). |
| `mc-plugin` | nih-plug VST3: parameters, host-tempo sync, state save/restore (including looper audio and the 16 user preset slots), resampling host rate ↔ 48 kHz, latency reporting, bypass. |
| `mc-ui` | Pedal-face editor (option B). |

Verification: `mc-ref` renders reference WAVs for a fixed test matrix (each preset × a few knob settings ×
test signals: impulses, sine sweeps, plucked-guitar DI, silence). `mc-dsp` renders the same matrix; a test
compares them. Where the firmware uses pseudo-random numbers, `mc-dsp` reproduces the same generator and
seeding so outputs stay comparable. Pass criteria per case (builder to tune): bit-exact or within a tiny
error for deterministic paths; otherwise level/spectral error under a threshold, with deviations listed.

## Suggested milestones

1. Emulator boots the audio path: init + callback run, dry signal passes through with Mix at 0.
2. Firmware state map: where preset/knob/tempo/hold/reverse/looper state lives, so `mc-ref` can drive it.
3. One preset end to end (e.g. MOSAIC A) in `mc-dsp`, matching the emulator; establishes the shared voice
   engine and test pipeline.
4. Shared back end: pitch modulation, filter, reverb (4 modes), mix/volume, Hold, Reverse.
5. Remaining 43 presets, effect by effect.
6. Phrase looper.
7. Plugin shell + UI (can start in parallel with 3–6 using placeholder DSP).
8. Polish: resampling quality, CPU, automation smoothing, state recall.

## Decided by the user after the builder check

* **Personal use only — never shared or distributed.** No signing/notarization, no installer, native-arch
  build only; GPLv3 (nih-plug's VST3 bindings) is fine. **Full Hologram / Microcosm branding** (user's decision, personal use): the plugin is named
  "Microcosm" (vendor "Panic Signals" — user's decision 2026-10-23; originally "Hologram") and the UI reproduces the pedal's names, logos, colours and panel graphics.
  Artwork may be taken from the user's copy of the manual or redrawn; it stays in this personal build.
* **Lock to the DAW transport, not just tempo.** Effect rhythms (ARP, SEQ, PATTERN, STRUM, delay taps,
  subdivision grid) are phase-aligned to the host's beat position; looper Quantize snaps to host beats.
  When the transport stops, effects and looper keep running freely at the last tempo (pedal-like).
  The emulator has no song position, so `mc-ref` comparisons start at a beat boundary with matching phase.

## Calls made after the builder check (Claude's calls — user to review)

* **Trust in the reference.** No recordings of the real pedal are available (user has no pedal) and the BF70x
  boot ROM is not obtainable from the update. Mitigations: (a) every HLE ROM stub must cite evidence for its
  semantics (call-site argument patterns, ADI runtime-library conventions) and gets its own unit tests;
  (b) the emulator gets a self-check milestone (between 1 and 3): known DSP blocks (filters, envelope
  follower, reverb impulse response) are checked against the decompiled math independently of the
  emulator; (c) public demo audio is used only as a sanity listen, never as a pass/fail test.
  Each preset carries a confidence label (emulator-matched / partially verified / unverified).
* **Release gating.** Work lands effect by effect; nothing waits for all 44, but a preset only counts as done
  when it is emulator-matched.
* **Analog front end.** DAW 0 dBFS = the converter's full scale (1.31 value ±1.0). The plugin gets input and
  output trim (default 0 dB) so the user can approximate instrument-level drive. Firmware global settings
  that may affect sound (input mode, etc.) are fixed at factory defaults: **mono input** summed from the
  plugin's input (stereo input as an option if the firmware treats it differently), stereo output.

## Left to the builder

* Exact crate boundaries, test thresholds, resampler choice, GUI toolkit details and knob art.
* How user presets are presented in the UI (pedal-style USER bank with 16 slots is the default).

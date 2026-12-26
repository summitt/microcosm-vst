# Flashing the Microcosm firmware onto a Pocket AMP

This installs the Microcosm firmware (`Microcosm-pocketamp-X.fwsc`) on an M-VAVE Pocket AMP over its USB port. No
extra hardware is needed.

> **At your own risk.** This firmware has passed its tests on a computer and in the browser simulator, but it has
> **not yet been run on a real Pocket AMP**. The install path is Pendel's, which is released and in use, and it can
> put the official firmware back (below). Unofficial; not affiliated with M-VAVE, JieLi or Hologram.

## What you need

- An M-VAVE Pocket AMP and a USB cable that carries data, plugged **directly** into the computer (no hub).
- A computer with Python 3.
- The firmware package: `Microcosm-pocketamp-X.fwsc` from the repository's
  [Releases](https://github.com/summitt/microcosm-vst/releases) page, or the `Microcosm-pocketamp-firmware`
  artifact of a CI run (Actions tab), or your own build (`build/pa/pendel.fwsc`, see [FORK.md](FORK.md)).
- The official firmware file, `Pocket AMP.fwsc`, from [M-VAVE's download page](https://www.m-vave.com/download).
  Get it **before** you start: it is the way back.

## Install

1. Get the installer. It is a script in this directory:

   ```sh
   git clone https://github.com/summitt/microcosm-vst.git
   cd microcosm-vst/pocketamp
   python3 -m pip install mido python-rtmidi
   ```

2. Connect the Pocket AMP by USB and switch it on. Close other programs that hold its MIDI port (a DAW, the M-VAVE
   app, a browser tab with a MIDI installer).

3. Check that the installer sees the unit. This prints what it is running now and changes nothing:

   ```sh
   python3 tools/pa_install.py --info
   ```

4. Install the package:

   ```sh
   python3 tools/pa_install.py /path/to/Microcosm-pocketamp-X.fwsc
   ```

   It asks once before writing. **Do not unplug or switch off the unit while it writes.** The install has two steps:
   the running firmware checks the package and starts the package's update loader, then the loader writes the app and
   the unit restarts. It works from the official firmware and over Pendel or an earlier Microcosm build.

5. The unit restarts into the Microcosm home screen (twelve squares). `tools/pa_install.py --info` now shows the new
   identity.

If more than one MIDI device is connected, pick the unit with `--port NAME`.

## If the install is cut off

The unit stays in update mode. Connect it again and run the same install command again; the write continues.

## Going back to the official firmware

Install the **unmodified** official file the same way:

```sh
python3 tools/pa_install.py "/path/to/Pocket AMP.fwsc"
```

The installer accepts that file only if its checksum matches M-VAVE's release. Pendel's
[web installer](https://hugelton.github.io/Pendel/) (Chrome or Edge) has the same function under "Return to the
official firmware", if you would rather not use the command line. The Microcosm firmware keeps no settings on the
unit, so there is nothing to save first.

## If the unit does not start

A crash or a firmware that never gets going drops the unit into the chip's USB boot loader, and it can be written
from there. That route needs [jl-uboot-tool](https://github.com/kagaimiq/jl-uboot-tool) and is described step by step
in [BUILDING.md](BUILDING.md), "Through the boot loader". If you are comfortable with it, take the full-flash backup
it describes before the first install: that file restores your unit exactly.

## Using it

| Control | What it does |
|---|---|
| LEFT / RIGHT | move between the squares |
| Knob | change the square in focus |
| Knob push | on the effect square: next preset (A–D of MOSAIC, ARP, INTERRUPT, BLOCKS, GLIDE, SEQ, HAZE, TUNNEL, STRUM, PATTERN, WARP in turn); on TEMPO: tap; on HOLD: toggle |
| VOL+ | looper: record, then play, then overdub |
| VOL− | looper: stop; tap again to play; hold 2 s to erase |
| HOME | menu: master volume, colour, version |

### MIDI over USB

The unit appears to the computer as a USB MIDI device and follows the Microcosm pedal's numbers, on any channel:

| Message | Does |
|---|---|
| CC 5 | subdivision, value 0–5 (1/4, 1/2, 1X, 2X, 4X, 8X) |
| CC 6 / 7 / 8 / 9 | Activity / Shape / Filter / Mix |
| CC 10 / 11 / 12 / 13 | Time / Repeats / Space / Loop Level |
| CC 48 | Hold (64 and up: on) |
| CC 93 | tap tempo (two within 2 s set the beat) |
| Program Change | ARP 0–3, INTERRUPT 4–7, BLOCKS 8–11, GLIDE 12–15, SEQ 16–19, MOSAIC 20–23, HAZE 24–27, TUNNEL 28–31, STRUM 32–35, PATTERN 36–39, WARP 40–43 |
| MIDI clock | sets the tempo (to the whole BPM), 40–240 BPM |

### The effects

All eleven of the pedal's effects are here, four presets each. They are written from readings of the pedal's code and
sized to this hardware (mono, 3.85 s of memory), so they follow the pedal's behaviour without matching it sample for
sample. INTERRUPT shows as INTRPT on its square.

- ARP, BLOCKS and INTERRUPT work on the notes they hear: a note restarts their clock. With TIME at 1X and a note on
  every beat there is no step left between the notes for ARP or BLOCKS to play in; set TIME to 2X or faster.
- PATTERN and WARP are delays of up to seven taps. A row that is longer than the memory plays at double time.
- INTERRUPT passes your playing through and replaces it with loops; turn MIX fully up to hear the replacement, or
  leave it at the middle to have the loops added.

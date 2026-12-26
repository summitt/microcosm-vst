# Microcosm on the Pocket AMP

This directory is a modified copy of [Pendel](https://github.com/hugelton/Pendel) (GPL-3.0-only) at commit
`be86aeb`, with its board support package [pendel-bsp](https://github.com/hugelton/pendel-bsp) (MPL-2.0) as the
submodule `firmware/bsp`. Pendel's own files keep their licence and notices (`LICENSE`, `LICENSES/`, `LICENSING.md`).

Changed or added here:

- `src/dsp/pd_mosaic.[ch]`: the pedal's eleven effects (MOSAIC, ARP, INTERRUPT, BLOCKS, GLIDE, SEQ, HAZE, TUNNEL, STRUM,
  PATTERN, WARP), A–D each (new). Written from the readings in `re/findings/preset-*.md`; approximations.
- `src/app/microcosm.c`: a Microcosm-only app, built in place of `src/app/app.c`, with the pedal's MIDI map (new).
- `firmware/pa/main.c`: MIDI clock and the other real-time messages reach the app.
- `tests/test_mosaic.c`, `tests/mc_render.c`, `sim/microcosm.html` (new).
- `src/ui/ui.[ch]`: a twelve-card grid page. `Makefile`, `firmware/pa/build.sh`: targets and an app switch.

Build: `make` (host tests), `make mc` (screens), `make mc-sim` (simulator), and for the firmware
`PENDEL_APP=src/app/microcosm.c PENDEL_CFLAGS=-DPD_LOOPER_SECONDS=6 firmware/pa/build.sh` with the JieLi toolchain
(see `BUILDING.md`). CI does all of this: `.github/workflows/build.yml` in the repository root.

Installing on a unit: [FLASHING.md](FLASHING.md).

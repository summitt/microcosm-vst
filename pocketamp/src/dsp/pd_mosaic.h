/* SPDX-License-Identifier: GPL-3.0-only */
/* MOSAIC: overlapping grains of what was just played, at several speeds, launched on a tempo grid from the newest
 * note onset. A rewrite in Pendel's fixed point of the MOSAIC A-D programs of the mc-dsp engine (the control step, the
 * grain launchers, the speed sets, the gain and cutoff glides), sized to the Pocket AMP: mono, the grain memory and
 * everything after it at half the sample rate, a few seconds of memory instead of 32. It follows that engine's
 * behaviour and is not bit-exact with it.
 *
 *   in -> [half rate] -> record memory -> up to 9 grains -> echo -> low-pass -> room -> [full rate] -> mix with in
 *
 * PRESET   A normal and double speed, B normal and half, C double, D half, normal, double and quad
 * ACTIVITY how many launchers run (1..3), and above 40% the echo's level
 * REPEATS  how long an onset stays in play (0.55 s .. the memory), the grain length (2 or 4 steps), the echo's feedback
 * SHAPE    the grain's window: flat, rise, triangle, decay
 * FILTER   a low-pass on the effect, SPACE the room, TIME the step (1/4 .. 8X of a beat), MIX dry to wet
 * The beat is pd_mosaic_tempo's (120 BPM until it is called). */
#ifndef PD_MOSAIC_H
#define PD_MOSAIC_H

#include "pd_dsp.h"

enum { PD_MOS_PRESET, PD_MOS_ACTIVITY, PD_MOS_REPEATS, PD_MOS_SHAPE, PD_MOS_FILTER, PD_MOS_SPACE, PD_MOS_TIME,
       PD_MOS_MIX, PD_MOS_EFFECT, PD_MOS_PARAMS };
enum { PD_MOS_PRESETS = 4, PD_MOS_SHAPES = 4, PD_MOS_TIMES = 6, PD_MOS_EFFECTS = 11 };
enum { PD_MOS_FX_MOSAIC, PD_MOS_FX_ARP, PD_MOS_FX_INTERRUPT, PD_MOS_FX_BLOCKS, PD_MOS_FX_GLIDE, PD_MOS_FX_SEQ, PD_MOS_FX_HAZE,
       PD_MOS_FX_TUNNEL, PD_MOS_FX_STRUM, PD_MOS_FX_PATTERN, PD_MOS_FX_WARP };   /* PD_MOS_EFFECT's choices: MOSAIC, then the pedal's order; A .. D each */

/* bytes of grain memory, at half the sample rate: two a sample (16-bit linear, the default) or, with PD_MOS_REC8, one
 * (8-bit mu-law: twice the time, with its noise). 170000 is 3.85 s, or 7.7 s in 8 bits: what the Pocket AMP's pool has
 * left beside a 6 s looper (src/app/microcosm.c) */
#ifndef PD_MOS_REC_BYTES
#define PD_MOS_REC_BYTES 170000u
#endif
/* the echo's line: the sample rate / this, in samples at half the rate (4: half a second; a longer echo is halved) */
#ifndef PD_MOS_ECHO_DIV
#define PD_MOS_ECHO_DIV 4u
#endif

extern const PendelDSP PD_FX_MOSAIC;

void pd_mosaic_tempo(void *state, uint32_t bpm10);      /* the beat, in 1/10 BPM (400 .. 2400); divides: between blocks */
void pd_mosaic_hold(void *state, int on);               /* freeze the memory and the newest onset: the grains go on */
int pd_mosaic_held(const void *state);
unsigned pd_mosaic_voices(const void *state);           /* grains playing now */
unsigned pd_mosaic_onsets(const void *state);           /* onsets detected since init / reset */

#endif

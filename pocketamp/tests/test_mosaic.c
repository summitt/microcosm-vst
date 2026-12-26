/* SPDX-License-Identifier: GPL-3.0-only */
/* MOSAIC (src/dsp/pd_mosaic.c) on the host: what it must never do (overflow, run without input, depend on the block
 * size), what it should do with plucked notes (find them, play grains of them, die away), what it costs.
 *   test_mosaic [WAV_DIR]   with a directory: its renders, one a preset */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "pd_mosaic.h"
#include "wav.h"

static int fails, checks;
#define CHECK(cond, ...)                                                                     \
    do {                                                                                     \
        checks++;                                                                            \
        if (!(cond)) {                                                                       \
            fails++;                                                                         \
            printf("  FAIL %s:%d: ", __FILE__, __LINE__);                                    \
            printf(__VA_ARGS__);                                                             \
            printf("\n");                                                                    \
        }                                                                                    \
    } while (0)

static uint8_t pool[360 * 1024];
static pd_arena arena;

static pd_node make(void)
{
    pd_node n;
    pd_arena_init(&arena, pool, sizeof pool);
    if (pd_node_make(&n, &arena, &PD_FX_MOSAIC, PD_FS)) {
        printf("no room for MOSAIC in the pool\n");
        exit(1);
    }
    return n;
}

static void set(pd_node *n, unsigned id, int32_t v) { n->dsp->set_param(n->state, id, v); }
static int32_t choice(int i, int of) { return ((2 * i + 1) * 32768) / (2 * of); }

/* plucked notes, one every `every` seconds for `notes` notes: a decaying tone with two overtones, about -9 dBFS */
static void plucks(int16_t *x, unsigned n, double every, unsigned notes)
{
    static const double HZ[8] = { 196.0, 246.94, 293.66, 392.0, 329.63, 246.94, 220.0, 293.66 };
    for (unsigned i = 0; i < n; i++) {
        double t = (double)i / PD_FS, k = floor(t / every), u = t - k * every, f, a;
        if (k >= notes) {
            x[i] = 0;
            continue;
        }
        f = HZ[(unsigned)k % 8];
        a = exp(-u * 4.0) * (1.0 - exp(-u * 800.0));
        x[i] = (int16_t)(11000.0 * a * (sin(2 * M_PI * f * u) + 0.4 * sin(4 * M_PI * f * u) + 0.2 * sin(6 * M_PI * f * u)) / 1.6);
    }
}

/* runs x through the node in blocks of `block` frames; returns the largest |sample| before the 16-bit limit */
static int32_t run(pd_node *n, const int16_t *x, int16_t *y, unsigned frames, unsigned block)
{
    pd_sample in[PD_BLOCK], out[PD_BLOCK];
    int32_t peak = 0;
    for (unsigned i = 0; i < frames; i += block) {
        unsigned c = frames - i < block ? frames - i : block;
        for (unsigned j = 0; j < c; j++)
            in[j] = x[i + j];
        n->dsp->process(n->state, in, out, c);
        for (unsigned j = 0; j < c; j++) {
            int32_t a = out[j] < 0 ? -out[j] : out[j];
            if (a > peak)
                peak = a;
            y[i + j] = (int16_t)pd_sat16(out[j]);
        }
    }
    return peak;
}

static double rms(const int16_t *x, unsigned from, unsigned to)
{
    double s = 0;
    for (unsigned i = from; i < to; i++)
        s += (double)x[i] * x[i];
    return sqrt(s / (to > from ? to - from : 1));
}
static double db(double v) { return 20 * log10(v > 1e-9 ? v / 32768.0 : 1e-9 / 32768.0); }

static void write_wav(const char *dir, const char *name, const int16_t *y, unsigned n)
{
    char path[512];
    pd_wav w;
    if (!dir)
        return;
    snprintf(path, sizeof path, "%s/%s.wav", dir, name);
    if (pd_wav_open(&w, path, PD_FS, 1) == 0) {
        pd_wav_write(&w, y, n);
        pd_wav_close(&w);
    }
}

int main(int argc, char **argv)
{
    const char *dir = argc > 1 ? argv[1] : NULL;
    const unsigned S = PD_FS, N = 16 * S;
    int16_t *x = calloc(N, sizeof *x), *y = calloc(N, sizeof *y), *y2 = calloc(N, sizeof *y2);
    pd_node n;
    static const char *const NAMES[4] = { "A", "B", "C", "D" };

    printf("MOSAIC at %u Hz\n", PD_FS);
    n = make();
    printf("  memory: %zu B of state and lines (%u B of grain memory, %.2f s)\n", arena.used, PD_MOS_REC_BYTES,
#ifndef PD_MOS_REC8
           (double)PD_MOS_REC_BYTES / 2 / (PD_FS / 2));
#else
           (double)PD_MOS_REC_BYTES / (PD_FS / 2));
#endif
    CHECK(arena.used <= 336u * 1024u, "MOSAIC takes %zu B", arena.used);

    /* silence in, silence out: nothing plays by itself */
    set(&n, PD_MOS_MIX, PD_PARAM_MAX);
    CHECK(run(&n, x, y, 4 * S, PD_BLOCK) == 0, "sound from silence");
    CHECK(pd_mosaic_onsets(n.state) == 0, "onsets in silence");

    /* MIX 0 passes the input bit for bit */
    plucks(x, N, 0.5, 16);
    n = make();
    set(&n, PD_MOS_MIX, 0);
    run(&n, x, y, 4 * S, PD_BLOCK);
    CHECK(memcmp(x, y, 4 * S * sizeof *x) == 0, "MIX 0 changes the sound");

    /* ARP: the same notes, steps of a quarter beat: notes come back between the played ones, one at a time */
    for (int p = 0; p < 4; p++) {
        char name[32];
        int32_t peak = 0;
        unsigned most = 0, sounding = 0;
        double in_rms, wet_rms, tail;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_ARP, PD_MOS_EFFECTS));
        set(&n, PD_MOS_PRESET, choice(p, 4));
        set(&n, PD_MOS_ACTIVITY, 24000);
        set(&n, PD_MOS_REPEATS, 8000);
        set(&n, PD_MOS_TIME, choice(4, PD_MOS_TIMES));
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        for (unsigned i = 0; i < N; i += S / 100) {
            int32_t pk = run(&n, x + i, y + i, i + S / 100 <= N ? S / 100 : N - i, PD_BLOCK);
            unsigned v = pd_mosaic_voices(n.state);
            peak = pk > peak ? pk : peak;
            most = v > most ? v : most;
            sounding += v != 0 && i < 8 * S;
        }
        in_rms = rms(x, 0, 8 * S);
        wet_rms = rms(y, 3 * S, 8 * S);
        tail = rms(y, 15 * S, 16 * S);
        printf("  ARP %s: %u onsets, at most %u voices, a voice in %u%% of the playing, in %.1f dB, effect %.1f dB, peak %.1f dB, tail %.1f dB\n",
               NAMES[p], pd_mosaic_onsets(n.state), most, sounding / 8, db(in_rms), db(wet_rms), db(peak), db(tail));
        CHECK(most >= 1 && most <= 3, "ARP %s: %u voices", NAMES[p], most);
        CHECK(sounding / 8 >= 40, "ARP %s: a voice in only %u%% of the playing", NAMES[p], sounding / 8);
        CHECK(peak < 32768, "ARP %s: the effect clips (%d)", NAMES[p], peak);
        CHECK(db(wet_rms) > db(in_rms) - 16 && db(wet_rms) < db(in_rms) + 6, "ARP %s: the effect's level", NAMES[p]);
        CHECK(db(tail) < -60, "ARP %s: it does not die away (%.1f dB)", NAMES[p], db(tail));
        snprintf(name, sizeof name, "arp_%s", NAMES[p]);
        write_wav(dir, name, y, N);
    }
    /* HAZE: A smears what follows each note; B, C and D are clouds of grains */
    for (int p = 0; p < 4; p++) {
        char name[32];
        int32_t peak = 0;
        unsigned most = 0;
        double in_rms, wet_rms, tail;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_HAZE, PD_MOS_EFFECTS));
        set(&n, PD_MOS_PRESET, choice(p, 4));
        set(&n, PD_MOS_ACTIVITY, 24000);
        set(&n, PD_MOS_REPEATS, 8000);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        for (unsigned i = 0; i < N; i += S / 100) {
            int32_t pk = run(&n, x + i, y + i, i + S / 100 <= N ? S / 100 : N - i, PD_BLOCK);
            unsigned v = pd_mosaic_voices(n.state);
            peak = pk > peak ? pk : peak;
            most = v > most ? v : most;
        }
        in_rms = rms(x, 0, 8 * S);
        wet_rms = rms(y, 3 * S, 8 * S);
        tail = rms(y, 15 * S, 16 * S);
        printf("  HAZE %s: at most %u voices, in %.1f dB, effect %.1f dB, peak %.1f dB, tail %.1f dB\n", NAMES[p], most,
               db(in_rms), db(wet_rms), db(peak), db(tail));
        CHECK(p == 0 ? most >= 2 && most <= 5 : most >= 4 && most <= 9, "HAZE %s: %u voices", NAMES[p], most);
        CHECK(peak < 32768, "HAZE %s: the effect clips (%d)", NAMES[p], peak);
        CHECK(db(wet_rms) > db(in_rms) - 16 && db(wet_rms) < db(in_rms) + 6, "HAZE %s: the effect's level", NAMES[p]);
        CHECK(db(tail) < -50, "HAZE %s: it does not die away (%.1f dB)", NAMES[p], db(tail));
        snprintf(name, sizeof name, "haze_%s", NAMES[p]);
        write_wav(dir, name, y, N);
    }
    /* TUNNEL and STRUM: every preset sounds, stays in range and dies away; full-scale noise bursts do not clip */
    for (int fx = PD_MOS_FX_INTERRUPT; fx < PD_MOS_EFFECTS; fx++) {
        static const char *const FXN[PD_MOS_EFFECTS] = { "MOSAIC", "ARP", "INTERRUPT", "BLOCKS", "GLIDE", "SEQ", "HAZE", "TUNNEL", "STRUM", "PATTERN", "WARP" };
        const char *fxn = FXN[fx];
        if (fx == PD_MOS_FX_HAZE)
            continue;
        for (int p = 0; p < 4; p++) {
            char name[32];
            int32_t peak = 0;
            unsigned most = 0;
            uint32_t seed = 11;
            double in_rms, wet_rms, tail;
            n = make();
            set(&n, PD_MOS_EFFECT, choice(fx, PD_MOS_EFFECTS));
            set(&n, PD_MOS_PRESET, choice(p, 4));
            set(&n, PD_MOS_ACTIVITY, 24000);
            set(&n, PD_MOS_REPEATS, 8000);
            set(&n, PD_MOS_MIX, PD_PARAM_MAX);
            if (fx == PD_MOS_FX_BLOCKS)                    /* a note a beat: the blocks need steps between the notes */
                set(&n, PD_MOS_TIME, choice(4, PD_MOS_TIMES));
            for (unsigned i = 0; i < N; i += S / 100) {
                int32_t pk = run(&n, x + i, y + i, i + S / 100 <= N ? S / 100 : N - i, PD_BLOCK);
                unsigned v = pd_mosaic_voices(n.state);
                peak = pk > peak ? pk : peak;
                most = v > most ? v : most;
            }
            in_rms = rms(x, 0, 8 * S);
            wet_rms = rms(y, 3 * S, 8 * S);
            tail = rms(y, 15 * S, 16 * S);
            printf("  %s %s: at most %u voices, in %.1f dB, effect %.1f dB, peak %.1f dB, tail %.1f dB\n", fxn, NAMES[p], most,
                   db(in_rms), db(wet_rms), db(peak), db(tail));
            CHECK(fx >= PD_MOS_FX_PATTERN ? most <= 9 : most >= (fx == PD_MOS_FX_INTERRUPT ? 1u : 2u) && most <= 9, "%s %s: %u voices", fxn, NAMES[p], most);
            CHECK(peak < 32768, "%s %s: the effect clips (%d)", fxn, NAMES[p], peak);
            CHECK(db(wet_rms) > db(in_rms) - 18 && db(wet_rms) < db(in_rms) + 6, "%s %s: the effect's level (%.1f dB)", fxn, NAMES[p], db(wet_rms));
            CHECK(db(tail) < -50, "%s %s: it does not die away (%.1f dB)", fxn, NAMES[p], db(tail));
            snprintf(name, sizeof name, "%s_%s", fxn, NAMES[p]);
            write_wav(dir, name, y, N);
            n = make();
            set(&n, PD_MOS_EFFECT, choice(fx, PD_MOS_EFFECTS));
            set(&n, PD_MOS_PRESET, choice(p, 4));
            set(&n, PD_MOS_SHAPE, choice(p, 4));
            set(&n, PD_MOS_ACTIVITY, PD_PARAM_MAX);
            set(&n, PD_MOS_REPEATS, PD_PARAM_MAX);
            set(&n, PD_MOS_MIX, PD_PARAM_MAX);
            for (unsigned i = 0; i < 8 * S; i++) {
                seed = seed * 1664525u + 1013904223u;
                y2[i] = i % (S / 3) < S / 10 ? (int16_t)(seed >> 16) : 0;
            }
            CHECK(run(&n, y2, y, 8 * S, PD_BLOCK) <= 32768, "%s %s: noise bursts leave the range", fxn, NAMES[p]);
        }
    }
    /* PATTERN's taps: a burst comes back half a step times the row's numbers late (A: 1, 2 ..; B: 2, 3, 5 ..) */
    for (int p = 0; p < 2; p++) {
        double at1, at2, at4;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_PATTERN, PD_MOS_EFFECTS));
        set(&n, PD_MOS_PRESET, choice(p, 4));
        set(&n, PD_MOS_TIME, choice(2, PD_MOS_TIMES));
        set(&n, PD_MOS_ACTIVITY, PD_PARAM_MAX);
        set(&n, PD_MOS_REPEATS, 0);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        for (unsigned i = 0; i < 8 * S; i++)
            y2[i] = i >= 3 * S && i < 3 * S + S / 50 ? (int16_t)(8000 * sin(i * 0.2)) : 0;
        run(&n, y2, y, 8 * S, PD_BLOCK);
        at1 = rms(y, 3 * S + S / 4, 3 * S + S / 4 + S / 25);
        at2 = rms(y, 3 * S + S / 2, 3 * S + S / 2 + S / 25);
        at4 = rms(y, 3 * S + S, 3 * S + S + S / 25);
        printf("  PATTERN %s taps: %.1f dB at 1, %.1f dB at 2, %.1f dB at 4 half steps\n", NAMES[p], db(at1), db(at2), db(at4));
        CHECK(p == 0 ? db(at1) > -40 : db(at1) < -70, "PATTERN %s: the tap at one half step (%.1f dB)", NAMES[p], db(at1));
        CHECK(db(at2) > -40, "PATTERN %s: the tap at two half steps (%.1f dB)", NAMES[p], db(at2));
        CHECK(p == 0 ? db(at4) > -40 : db(at4) < -50, "PATTERN %s: the tap at four half steps (%.1f dB)", NAMES[p], db(at4));
    }
    /* INTERRUPT: with no note to set one off, the playing passes at its own level (a tone too soft to be an onset) */
    {
        double in_rms, out_rms;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_INTERRUPT, PD_MOS_EFFECTS));
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        for (unsigned i = 0; i < 4 * S; i++)
            y2[i] = (int16_t)(120 * sin(i * 0.05));
        run(&n, y2, y, 4 * S, PD_BLOCK);
        in_rms = rms(y2, S, 4 * S);
        out_rms = rms(y, S, 4 * S);
        printf("  INTERRUPT, nothing to interrupt: in %.1f dB, out %.1f dB, %u onsets\n", db(in_rms), db(out_rms), pd_mosaic_onsets(n.state));
        CHECK(fabs(db(out_rms) - db(in_rms)) < 1.5, "INTERRUPT: the playing does not pass (%.1f dB for %.1f dB)", db(out_rms), db(in_rms));
    }
    /* BLOCKS: more blocks of a note with Repeats (one note, 4X: the second after it) */
    {
        double few, many;
        for (unsigned i = 0; i < 6 * S; i++)
            y2[i] = i >= S && i < S + S / 8 ? (int16_t)(9000 * sin(i * 0.06) * (1.0 - (double)(i - S) / (S / 8))) : 0;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_BLOCKS, PD_MOS_EFFECTS));
        set(&n, PD_MOS_TIME, choice(4, PD_MOS_TIMES));
        set(&n, PD_MOS_ACTIVITY, 0);
        set(&n, PD_MOS_REPEATS, 0);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        run(&n, y2, y, 6 * S, PD_BLOCK);
        few = rms(y, S + S / 2, 3 * S);
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_BLOCKS, PD_MOS_EFFECTS));
        set(&n, PD_MOS_TIME, choice(4, PD_MOS_TIMES));
        set(&n, PD_MOS_ACTIVITY, 0);
        set(&n, PD_MOS_REPEATS, PD_PARAM_MAX);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        run(&n, y2, y, 6 * S, PD_BLOCK);
        many = rms(y, S + S / 2, 3 * S);
        printf("  BLOCKS, one note: %.1f dB after it at Repeats 0, %.1f dB at Repeats full\n", db(few), db(many));
        CHECK(db(many) > db(few) + 6 && db(many) > -45, "BLOCKS: Repeats does not add blocks (%.1f dB, %.1f dB)", db(few), db(many));
    }
    /* ARP C with full-scale noise: the resonant filter stays in range */
    {
        uint32_t seed = 7;
        n = make();
        set(&n, PD_MOS_EFFECT, choice(PD_MOS_FX_ARP, PD_MOS_EFFECTS));
        set(&n, PD_MOS_PRESET, choice(2, 4));
        set(&n, PD_MOS_TIME, choice(5, PD_MOS_TIMES));
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        for (unsigned i = 0; i < 8 * S; i++) {
            seed = seed * 1664525u + 1013904223u;
            y2[i] = i % (S / 3) < S / 10 ? (int16_t)(seed >> 16) : 0;
        }
        CHECK(run(&n, y2, y, 8 * S, PD_BLOCK) < 32768, "ARP C: noise bursts clip");
    }

    /* notes for 8 s, then 8 s of nothing: each preset, the effect alone */
    for (int p = 0; p < 4; p++) {
        char name[32];
        int32_t peak;
        unsigned most = 0;
        double in_rms, wet_rms, tail;
        n = make();
        set(&n, PD_MOS_PRESET, choice(p, 4));
        set(&n, PD_MOS_ACTIVITY, 24000);
        set(&n, PD_MOS_REPEATS, 20000);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        peak = 0;
        for (unsigned i = 0; i < N; i += S / 10) {
            int32_t pk = run(&n, x + i, y + i, i + S / 10 <= N ? S / 10 : N - i, PD_BLOCK);
            unsigned v = pd_mosaic_voices(n.state);
            peak = pk > peak ? pk : peak;
            most = v > most ? v : most;
        }
        in_rms = rms(x, 0, 8 * S);
        wet_rms = rms(y, 3 * S, 8 * S);
        tail = rms(y, 15 * S, 16 * S);
        printf("  %s: %u onsets of 16 notes, at most %u grains, in %.1f dB, effect %.1f dB, peak %.1f dB, 7 s after the last note %.1f dB\n",
               NAMES[p], pd_mosaic_onsets(n.state), most, db(in_rms), db(wet_rms), db(peak), db(tail));
        CHECK(pd_mosaic_onsets(n.state) >= 14 && pd_mosaic_onsets(n.state) <= 18, "%s: %u onsets", NAMES[p], pd_mosaic_onsets(n.state));
        CHECK(most >= 2 && most <= 9, "%s: %u grains", NAMES[p], most);
        CHECK(peak < 32768, "%s: the effect clips (%d)", NAMES[p], peak);
        CHECK(db(wet_rms) > db(in_rms) - 14 && db(wet_rms) < db(in_rms) + 6, "%s: the effect's level", NAMES[p]);
        CHECK(db(tail) < -50, "%s: it does not die away (%.1f dB)", NAMES[p], db(tail));   /* (the memory keeps a note 5.7 s) */
        snprintf(name, sizeof name, "mosaic_%s", NAMES[p]);
        write_wav(dir, name, y, N);
    }

    /* HOLD: the notes stop, the grains of the last ones go on; released, they die away */
    {
        n = make();
        set(&n, PD_MOS_REPEATS, 20000);
        set(&n, PD_MOS_MIX, PD_PARAM_MAX);
        run(&n, x, y, 6 * S, PD_BLOCK);                    /* notes */
        pd_mosaic_hold(n.state, 1);
        memset(y2, 0, N * sizeof *y2);
        run(&n, y2, y, 10 * S, PD_BLOCK);                  /* 10 s of silence in, held */
        printf("  HOLD: 9 s into it %.1f dB", db(rms(y, 9 * S, 10 * S)));
        CHECK(pd_mosaic_held(n.state) && db(rms(y, 9 * S, 10 * S)) > -40, "held, the grains stop (%.1f dB)", db(rms(y, 9 * S, 10 * S)));
        pd_mosaic_hold(n.state, 0);
        run(&n, y2, y, 16 * S, PD_BLOCK);
        printf(", 15 s after its release %.1f dB\n", db(rms(y, 15 * S, 16 * S)));
        CHECK(db(rms(y, 15 * S, 16 * S)) < -60, "released, it does not die away");
    }

    /* the block size does not matter (1, 7 and 32 frames give the same samples) */
    for (unsigned b = 1; b <= 7; b += 6) {
        n = make();
        set(&n, PD_MOS_PRESET, choice(3, 4));
        run(&n, x, y, 6 * S, PD_BLOCK);
        n = make();
        set(&n, PD_MOS_PRESET, choice(3, 4));
        run(&n, x, y2, 6 * S, b);
        CHECK(memcmp(y, y2, 6 * S * sizeof *y) == 0, "blocks of %u frames sound different", b);
    }

    /* every corner of the values, loud noise in: bounded, and no sanitizer trap (short grains, long ones, 40 and 240 BPM) */
    {
        uint32_t r = 1;
        int32_t worst = 0;
        for (unsigned i = 0; i < N; i++) {
            r = r * 1664525u + 1013904223u;
            x[i] = (int16_t)((i / (S / 3)) % 2 ? (int32_t)(r >> 16) - 32768 : 0);
        }
        for (unsigned c = 0; c < 48; c++) {
            int32_t pk;
            n = make();
            pd_mosaic_tempo(n.state, c & 1 ? 400 : 2400);
            set(&n, PD_MOS_TIME, choice((int)(c % 6), 6));
            set(&n, PD_MOS_PRESET, choice((int)(c / 6 % 4), 4));
            set(&n, PD_MOS_SHAPE, choice((int)(c % 4), 4));
            set(&n, PD_MOS_ACTIVITY, c & 2 ? PD_PARAM_MAX : 0);
            set(&n, PD_MOS_REPEATS, c & 4 ? PD_PARAM_MAX : 0);
            set(&n, PD_MOS_SPACE, c & 8 ? PD_PARAM_MAX : 0);
            set(&n, PD_MOS_FILTER, c & 16 ? PD_PARAM_MAX : 3000);
            set(&n, PD_MOS_MIX, 16384);
            pk = run(&n, x, y, 8 * S, PD_BLOCK);
            worst = pk > worst ? pk : worst;
        }
        printf("  corners: peak %.1f dB with full-scale noise in, dry and wet both full\n", db(worst));
        CHECK(worst < 4 * 32768, "the output runs away (%d)", worst);
    }

    /* the cost */
    {
        struct timespec t0, t1;
        plucks(x, N, 0.25, 64);
        n = make();
        set(&n, PD_MOS_PRESET, choice(3, 4));
        set(&n, PD_MOS_ACTIVITY, PD_PARAM_MAX);
        set(&n, PD_MOS_SPACE, 20000);
        clock_gettime(CLOCK_MONOTONIC, &t0);
        run(&n, x, y, N, PD_BLOCK);
        clock_gettime(CLOCK_MONOTONIC, &t1);
        printf("  %.1f ns a sample on the host (D, three launchers, the room; with the sanitizers)\n",
               ((double)(t1.tv_sec - t0.tv_sec) * 1e9 + (double)(t1.tv_nsec - t0.tv_nsec)) / N);
    }

    printf("%d of %d checks failed\n", fails, checks);
    free(x);
    free(y);
    free(y2);
    return fails != 0;
}

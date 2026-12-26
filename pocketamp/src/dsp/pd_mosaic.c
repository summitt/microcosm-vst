/* SPDX-License-Identifier: GPL-3.0-only */
/* MOSAIC (pd_mosaic.h). Everything between the two rate converters runs at half the sample rate ("a sample" below is
 * one of those unless it says otherwise); the control step runs every TICK samples, about 1 ms, as the engine's does,
 * so its per-step glides keep the engine's constants. No floating point, no 64-bit multiplies; the divisions are in
 * the setters and once a grain (its window's phase step). */
#include "pd_mosaic.h"

#define VOICES 11u             /* the launchers search voices 0..10 */
#define VOICE_CAP 9u           /* no launch with this many playing */
#define TICK 22u               /* samples a control step: 0.997 ms at 22059 Hz */
#define FADE_BITS 7u           /* a grain's fade in and out: 128 samples, 5.8 ms */
#define FADE (1u << FADE_BITS)
#define XF_BITS 7u             /* a looping grain's cross-fade into what lies before its start */
#define XF (1u << XF_BITS)
#define MARGIN 32u             /* samples kept between a grain and the write position */
#define ONSET_PRE 66u          /* a grain starts this far before its onset was seen: the attack */
#define ONSET_FLOOR 200        /* the level an onset must pass, about -44 dBFS */
#define ONSET_HOLDOFF 120u     /* steps between onsets */
#define NEAR_ONSET 10u         /* steps: a grain triggered this soon after the onset clock is "near" it */
#define TARGET_PERIOD 5u       /* steps between gain and cutoff target passes */
#define DELAY_PERIOD 100u      /* steps between looks at the echo's time */
#define MIN_LEN 512u           /* the shortest grain */
#define ARP_HIST 8u            /* onsets ARP keeps: its patterns reach 8 back */
#define ARP_NONE 255u
#define WET_TRIM 32768         /* Q15: the grains' sum as it is (level with the engine on the same notes) */

enum { SP_NORMAL, SP_DOUBLE, SP_QUAD, SP_HALF };
enum { W_FLAT, W_RISE, W_TRIANGLE, W_DECAY };

/* each preset's speed per voice, as the engine's speed sets (A normal and double, B normal and half, C double, D half,
 * normal, double and quad; voices 9 and 10 normal except in C) */
static const uint8_t SPEED_SET[PD_MOS_PRESETS][VOICES] = {
    { SP_DOUBLE, SP_NORMAL, SP_DOUBLE, SP_NORMAL, SP_DOUBLE, SP_NORMAL, SP_DOUBLE, SP_NORMAL, SP_DOUBLE, SP_NORMAL, SP_NORMAL },
    { SP_HALF, SP_NORMAL, SP_HALF, SP_NORMAL, SP_HALF, SP_NORMAL, SP_HALF, SP_NORMAL, SP_HALF, SP_NORMAL, SP_NORMAL },
    { SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE, SP_DOUBLE },
    { SP_DOUBLE, SP_HALF, SP_DOUBLE, SP_QUAD, SP_DOUBLE, SP_HALF, SP_DOUBLE, SP_QUAD, SP_DOUBLE, SP_NORMAL, SP_NORMAL },
};

/* the engine's cutoff law: a pole's coefficient is 0.5^(8 (1 - c)) a sample at 48 kHz (c = 0.7: 1.6 kHz, 0.8: 3 kHz,
 * 0.97: 14 kHz, 1: open). Here the same pole at 22059 Hz, 1 - (1 - k)^(48000 / 22059), Q15, 17 points:
 * VOICE_K for c = 0.5 .. 1.0 (the voices' cutoffs), FILTER_K for c = 0 .. 1 (the FILTER value). Two poles each. */
static const uint16_t VOICE_K[17] = { 4293, 5069, 5977, 7034, 8263, 9681, 11309, 13161, 15246, 17562, 20086, 22769, 25517,
                                      28174, 30503, 32168, 32768 };
static const uint16_t FILTER_K[17] = { 278, 393, 554, 783, 1104, 1555, 2187, 3069, 4293, 5977, 8263, 11309, 15246,
                                       20086, 25517, 30503, 32768 };

/* the room: four damped combs and two all-passes (lengths for about 22 kHz: 51 .. 71 ms, 16 and 5 ms) */
#define COMBS 4u
#define APS 2u
static const uint16_t COMB_LEN[COMBS] = { 1117, 1277, 1423, 1559 };
static const uint16_t AP_LEN[APS] = { 347, 113 };
#define ROOM_SAMPLES (1117u + 1277u + 1423u + 1559u + 347u + 113u)
#define ROOM_DAMP 13107        /* Q15: the combs' low-pass */

#ifndef PD_MOS_REC8
typedef int16_t rec_t;
#else
typedef uint8_t rec_t;
#endif
#define REC_LEN (PD_MOS_REC_BYTES / (unsigned)sizeof(rec_t))

typedef struct {
    uint8_t active, speed, window, loops;
    uint32_t base;             /* the source's first sample in the memory */
    uint32_t len_src;          /* the source's length: the read position wraps here */
    uint32_t out_len, n;       /* the grain's length and how much of it has played */
    uint32_t step, frac, rate; /* the read position in the source (frac and rate: 16 fraction bits) */
    uint32_t phase, phase_inc; /* 0 .. 2^31 over the grain: the window's */
    int32_t lp, lp2, lpk;      /* the voice's low-pass: two poles */
    int32_t g15;               /* Q15: gain * the voices' level, set each step */
    int32_t gain, target;      /* Q23: glides between grains too */
    int32_t cutoff;            /* Q15 */
    uint32_t trig;             /* the step it was last triggered at */
    int32_t q;                 /* Q15: the low-pass's resonance (ARP C) */
    uint8_t bp;                /* the low-pass as a band-pass (TUNNEL C) */
    uint8_t rev, seg;          /* read backwards; fade every pass of the source (the grains that repeat) */
    uint32_t finv;             /* 2^20 / the fade's length, for seg */
} mvoice;

typedef struct {
    uint32_t last, interval;   /* steps */
    uint32_t len_arg, len;     /* samples */
} launcher;

typedef struct {
    rec_t *rec;
    int16_t *dly, *room;
    uint32_t fs2, dly_len;
#ifdef PD_MOS_REC8
    int16_t ulaw[256];
#endif
    /* the values as set, and what they come to */
    int32_t p[PD_MOS_PARAMS];
    uint32_t bpm10;
    uint8_t variant, shape, sites;
    uint32_t sp;               /* the step: samples */
    uint32_t len;              /* the grain length the launchers are given */
    uint32_t win, inv_win;     /* the onset window, steps, and 2^23 / it: what the gains fade over */
    uint32_t win_keep;         /* how long an onset stays in play: the window, or what the memory holds */
    uint32_t dly_want;         /* the echo's time */
    int32_t dly_level, dly_fb, room_send, room_fb, flt_k, dry_g, wet_g;
    /* the rate converters */
    int32_t dec[7];
    int32_t up[4];
    int32_t odd;
    uint8_t ph;
    /* the clock, the onsets */
    uint32_t wp, tick_n, now, rng;
    int32_t env_f, env_s;
    uint32_t onset_tick, onset_pos, hold_tick, onsets;
    uint8_t onset_valid, hold;
    uint32_t target_n, delay_n;
    unsigned nactive;
    int32_t level;             /* Q15: the voices' level, from how many play */
    launcher ln[2];
    mvoice v[VOICES];
    /* ARP: the onsets it plays back, newest last written; its step, its note, its filter and D's crush */
    uint8_t effect;
    uint32_t h_pos[ARP_HIST], h_tick[ARP_HIST];
    uint8_t h_w, h_n;
    uint32_t a_next, a_count, a_glide_at, a_crush_until;
    uint32_t a_win, a_inv_win; /* the note window, steps: 4 .. 64 of ARP's steps with Repeats; and 2^23 / it */
    int32_t a_left;
    uint8_t a_voice, a_crush, a_crush_want, a_hold_n;
    int32_t a_cut, a_cut_want, a_q, a_q_want, a_held;
    uint8_t a_flt_n;
    /* the granules (HAZE ..): the beat in samples, a slow follower of the input's level, their own clocks */
    uint32_t beat;
    int32_t det;
    uint32_t g_next, g_last, g_snap, g_snap_tick;
    int32_t g_cut;
    uint8_t g_n, g_kind, g_newest[2];
    uint32_t g_ph, g_last2, g_sweep_t0, g_len, g_m;
    int32_t g_res, g_rnd_from, g_rnd_to;
    /* the echo, the filter, the room */
    uint32_t dw, dtime;
    int32_t dlp, f1, f2;
    uint32_t cw[COMBS], aw[APS];
    int32_t clp[COMBS];
} mosaic_t;

static const char *const MOS_NAMES[PD_MOS_PARAMS] = { "Preset", "Activity", "Repeats", "Shape", "Filter", "Space",
                                                      "Time", "Mix", "Effect" };

/* ------------------------------------------------------------ memory --- */

#ifndef PD_MOS_REC8
static inline void rec_put(mosaic_t *m, uint32_t i, int32_t s) { m->rec[i] = (int16_t)s; }
static inline int32_t rec_get(const mosaic_t *m, uint32_t i) { return m->rec[i]; }
#else
/* G.711 mu-law without the final inversion, so that the pool's zeros are silence: sign, 3 bits of exponent, 4 of
 * mantissa */
static inline void rec_put(mosaic_t *m, uint32_t i, int32_t s)
{
    uint32_t sign = 0, e = 7, mask = 0x4000u, a;
    if (s < 0) {
        sign = 0x80u;
        s = -s;
    }
    a = (uint32_t)(s > 32635 ? 32635 : s) + 0x84u;
    while (!(a & mask) && e) {
        e--;
        mask >>= 1;
    }
    m->rec[i] = (uint8_t)(sign | (e << 4) | ((a >> (e + 3u)) & 15u));
}
static inline int32_t rec_get(const mosaic_t *m, uint32_t i) { return m->ulaw[m->rec[i]]; }
#endif

static size_t mos_mem(uint32_t sr)
{
    return ((size_t)PD_MOS_REC_BYTES + 7u) / 8u * 8u + ((size_t)sr / PD_MOS_ECHO_DIV + ROOM_SAMPLES) * sizeof(int16_t);
}

/* ----------------------------------------------------------- setters --- */

static inline int32_t lut17(const uint16_t *t, int32_t x)   /* x 0 .. 32767 over the 17 points */
{
    int32_t i = x >> 11, f = x & 2047;
    return (int32_t)t[i] + ((((int32_t)t[i + 1] - (int32_t)t[i]) * f) >> 11);
}

static int32_t voice_k(int32_t cutoff)                      /* Q15 cutoff; below 0.5 as 0.5 */
{
    int32_t x = (pd_clamp(cutoff, 16384, 32767) - 16384) * 2;
    return lut17(VOICE_K, x);
}

/* everything the values and the tempo decide (divides: called from the setters, never inside a block) */
static void derive(mosaic_t *m)
{
    static const uint8_t SHAPES[PD_MOS_SHAPES] = { W_FLAT, W_RISE, W_TRIANGLE, W_DECAY };
    int32_t act = m->p[PD_MOS_ACTIVITY], rep = m->p[PD_MOS_REPEATS], space = m->p[PD_MOS_SPACE], mix = m->p[PD_MOS_MIX];
    uint32_t period = m->fs2 * 600u / m->bpm10, sub = (uint32_t)(m->p[PD_MOS_TIME] * PD_MOS_TIMES) >> 15;
    uint32_t cap, win, t, rec_ms = REC_LEN / (m->fs2 / 1000u);
    int32_t k;

    m->beat = period;
    m->variant = (uint8_t)((uint32_t)(m->p[PD_MOS_PRESET] * PD_MOS_PRESETS) >> 15);
    m->effect = (uint8_t)((uint32_t)(m->p[PD_MOS_EFFECT] * PD_MOS_EFFECTS) >> 15);
    m->shape = SHAPES[(uint32_t)(m->p[PD_MOS_SHAPE] * PD_MOS_SHAPES) >> 15];
    k = (3 * act + 16384) >> 15;                           /* the engine's count(4, Activity) */
    m->sites = (uint8_t)(k > 3 ? 3 : k);

    /* the step: 1/4, 1/2, 1X, 2X, 4X, 8X of a beat; a grain is 2 steps, or 4 with Repeats past half */
    m->sp = sub < 2u ? period << (2u - sub) : period >> (sub - 2u);
    if (m->sp < MIN_LEN / 2u)
        m->sp = MIN_LEN / 2u;
    m->len = rep > 16384 ? m->sp * 4u : m->sp * 2u;

    /* the onset window, as the engine's: 0.55 s, 5 s at Repeats' middle, 25 s at its end. The gains fade over it; an
     * onset stays in play that long too, or as long as the memory holds it (the memory less 0.6 s) */
    win = rep < 16384 ? 550u + ((4450u * (uint32_t)rep) >> 14) : 5000u + ((20000u * (uint32_t)(rep - 16384)) >> 14);
    cap = rec_ms > 1800u ? rec_ms - 600u : 1200u;
    m->win = win * (m->fs2 / 100u) / (TICK * 10u);
    m->inv_win = (1u << 23) / m->win;
    m->win_keep = (win < cap ? win : cap) * (m->fs2 / 100u) / (TICK * 10u);

    /* the echo: two steps long, halved until it fits its line; level 0 below Activity 0.4 then up to 0.7; feedback 0
     * below Repeats 0.4, up to 0.45 at 0.7, less with Space */
    t = m->sp * 2u;
    while (t >= m->dly_len - 1u)
        t >>= 1;
    m->dly_want = t;
    m->dly_level = act < 13107 || m->effect == PD_MOS_FX_ARP ? 0 : ((act - 13107) * 38229) >> 15;
    if (rep < 13107) {
        m->dly_fb = 0;
    } else if (rep < 22938) {
        int32_t ramp = ((rep - 13107) * 3) / 2;            /* 0 .. 0.45 */
        m->dly_fb = ((32767 - space) * ramp) >> 15;
    } else {
        int32_t s2 = space > 16383 ? 32767 : space * 2;
        m->dly_fb = ((32767 - s2) * 14746) >> 15;
    }

    t = m->sp / TICK < 8u ? 8u : m->sp / TICK;
    m->a_win = 4u * t + (((60u * t >> 4) * (uint32_t)rep) >> 11);
    m->a_inv_win = (1u << 23) / m->a_win;

    if (m->effect == PD_MOS_FX_TUNNEL || (m->effect == PD_MOS_FX_STRUM && (m->variant == 0 || m->variant == 2))) {
        m->dly_level = m->dly_fb = 0;
    } else if (m->effect == PD_MOS_FX_STRUM && m->variant == 1) {   /* B: a 15 ms echo */
        m->dly_want = m->fs2 * 15u / 1000u;
        m->dly_level = 16384;
        m->dly_fb = 3277;
    } else if (m->effect == PD_MOS_FX_STRUM) {             /* D: half a step; in with Activity, fed back with Repeats */
        t = m->sp / 2u;
        while (t >= m->dly_len - 1u)
            t >>= 1;
        m->dly_want = t < 64u ? 64u : t;
        m->dly_level = act < 16384 ? 0 : ((act - 16384) * 2 * (32767 - space)) >> 15;
        m->dly_fb = rep < 16384 ? 0 : ((rep - 16384) * 26214) >> 15;
    }
    if (m->effect == PD_MOS_FX_HAZE) {                     /* its echo: a step long; A's with Repeats, the cloud's less with Space */
        t = m->sp;
        while (t >= m->dly_len - 1u)
            t >>= 1;
        m->dly_want = t;
        if (m->variant == 0) {
            m->dly_level = rep > 16383 ? 16384 : rep;
            m->dly_fb = (rep * 13107) >> 15;
        } else {
            int32_t s4 = space > 8191 ? 32767 : space * 4;
            m->dly_level = ((32767 - space) * (act < 10813 ? (act * 24576) / 10813 : 21299)) >> 15;
            m->dly_fb = ((32767 - s4) * 14746) >> 15;
        }
    }

    m->flt_k = lut17(FILTER_K, m->p[PD_MOS_FILTER]);
    m->room_send = (space * 19661) >> 15;                  /* up to 0.6 */
    m->room_fb = 25559 + ((space * 5243) >> 15);           /* 0.78 .. 0.94: about 1.5 .. 6 s */
    m->wet_g = mix > 16383 ? 32768 : mix * 2;              /* both full at the middle; MIX 0 passes the input bit for bit */
    m->dry_g = mix < 16384 ? 32768 : (32767 - mix) * 2;
}

static void mos_set(void *st, unsigned id, int32_t v)
{
    mosaic_t *m = st;
    if (id >= PD_MOS_PARAMS)
        return;
    m->p[id] = pd_clamp(v, 0, PD_PARAM_MAX);
    derive(m);
}

void pd_mosaic_tempo(void *st, uint32_t bpm10)
{
    mosaic_t *m = st;
    bpm10 = bpm10 < 400u ? 400u : bpm10 > 2400u ? 2400u : bpm10;
    if (bpm10 != m->bpm10) {
        m->bpm10 = bpm10;
        derive(m);
    }
}

void pd_mosaic_hold(void *st, int on) { ((mosaic_t *)st)->hold = (uint8_t)(on != 0); }
int pd_mosaic_held(const void *st) { return ((const mosaic_t *)st)->hold; }
unsigned pd_mosaic_voices(const void *st) { return ((const mosaic_t *)st)->nactive; }
unsigned pd_mosaic_onsets(const void *st) { return ((const mosaic_t *)st)->onsets; }

static void mos_reset(void *st)
{
    mosaic_t *m = st;
    uint32_t i;
    for (i = 0; i < REC_LEN; i++)
        m->rec[i] = 0;
    for (i = 0; i < m->dly_len; i++)
        m->dly[i] = 0;
    for (i = 0; i < ROOM_SAMPLES; i++)
        m->room[i] = 0;
    for (i = 0; i < 7; i++)
        m->dec[i] = 0;
    for (i = 0; i < 4; i++)
        m->up[i] = 0;
    for (i = 0; i < COMBS; i++) {
        m->cw[i] = 0;
        m->clp[i] = 0;
    }
    for (i = 0; i < APS; i++)
        m->aw[i] = 0;
    for (i = 0; i < VOICES; i++) {
        mvoice z = { 0 };
        m->v[i] = z;
    }
    for (i = 0; i < 2; i++) {
        launcher z = { 0 };
        m->ln[i] = z;
    }
    m->odd = 0;
    m->ph = 0;
    m->wp = m->tick_n = m->now = 0;
    m->rng = 0x4D4F5341u;
    m->env_f = m->env_s = 0;
    m->onset_tick = m->onset_pos = m->hold_tick = m->onsets = 0;
    m->onset_valid = m->hold = 0;
    m->target_n = m->delay_n = 0;
    m->nactive = 0;
    m->level = 32768;
    for (i = 0; i < ARP_HIST; i++)
        m->h_pos[i] = m->h_tick[i] = 0;
    m->h_w = m->h_n = 0;
    m->a_next = m->a_count = m->a_glide_at = m->a_crush_until = 0;
    m->a_left = 0;
    m->a_voice = ARP_NONE;
    m->a_crush = m->a_crush_want = m->a_hold_n = m->a_flt_n = 0;
    m->a_cut = m->a_cut_want = 29491;
    m->a_q = m->a_q_want = m->a_held = 0;
    m->det = 0;
    m->g_next = m->g_last = m->g_snap = m->g_snap_tick = 0;
    m->g_cut = 29491;
    m->g_n = m->g_kind = 0;
    m->g_newest[0] = m->g_newest[1] = ARP_NONE;
    m->g_ph = m->g_last2 = m->g_sweep_t0 = m->g_len = m->g_m = 0;
    m->g_res = m->g_rnd_from = m->g_rnd_to = 0;
    m->dw = 0;
    m->dtime = m->dly_want;
    m->dlp = m->f1 = m->f2 = 0;
}

static void mos_init(void *st, void *mem, uint32_t sr)
{
    static const int32_t DEF[PD_MOS_PARAMS] = { 4096, 16384, 12000, 4096, 32767, 12000, 13653, 16384, 0 };
    mosaic_t *m = st;
    unsigned i;
    m->rec = mem;
    m->dly = (int16_t *)(void *)((uint8_t *)mem + ((size_t)PD_MOS_REC_BYTES + 7u) / 8u * 8u);
    m->dly_len = sr / PD_MOS_ECHO_DIV;
    m->room = m->dly + m->dly_len;
    m->fs2 = sr / 2u;
#ifdef PD_MOS_REC8
    for (i = 0; i < 256; i++) {
        int32_t mag = (int32_t)(((((uint32_t)i & 15u) << 3) + 0x84u) << ((i >> 4) & 7u)) - 0x84;
        m->ulaw[i] = (int16_t)(i & 0x80u ? -mag : mag);
    }
#endif
    m->bpm10 = 1200;
    for (i = 0; i < PD_MOS_PARAMS; i++)
        m->p[i] = DEF[i];
    derive(m);
    mos_reset(m);
}

/* ------------------------------------------------------- control step --- */

/* 1 at age 0 falling to 0 at the onset window, Q15 (the engine's recency) */
static inline int32_t recency(const mosaic_t *m, uint32_t age)
{
    return age >= m->win ? 0 : 32768 - (int32_t)((age * m->inv_win) >> 8);
}

static inline uint32_t back(uint32_t wp, uint32_t d) { return wp >= d ? wp - d : wp + REC_LEN - d; }

/* start a grain of `len` samples on voice k, `interval` samples before where it would start. A voice at double or
 * quad speed plays two or four times the source, over and over (as the engine: twice, four times); half speed plays
 * the first half of it. The source starts at the newest onset while there is one, else `len` back; it is then moved so
 * that the grain never reaches the write position nor falls off the memory's end, and halved while it cannot fit. */
static void start_voice(mosaic_t *m, unsigned k, uint32_t len, uint32_t interval)
{
    mvoice *v = &m->v[k];
    unsigned speed = SPEED_SET[m->variant][k];
    uint32_t len_src, out_len, lead, far, d, dmin, dmax;
    for (;;) {
        /* lead: how far the read position gains on the write position in one pass; far: how far it falls behind */
        if (speed == SP_DOUBLE) {
            len_src = out_len = len * 2u;
            lead = far = len;
        } else if (speed == SP_QUAD) {
            len_src = out_len = len * 4u;
            lead = far = len * 3u;
        } else {
            len_src = out_len = len;
            lead = 0;
            far = speed == SP_HALF ? len / 2u : 0;
        }
        if (lead + far + XF + 2u * MARGIN <= REC_LEN || len <= MIN_LEN)
            break;
        len >>= 1;
    }
    dmin = lead + MARGIN;
    dmax = REC_LEN - far - XF - MARGIN;
    if (m->onset_valid)
        d = (m->wp >= m->onset_pos ? m->wp - m->onset_pos : m->wp + REC_LEN - m->onset_pos) + interval;
    else
        d = len + interval;
    d = d < dmin ? dmin : d > dmax ? dmax : d;

    v->speed = (uint8_t)speed;
    v->loops = (uint8_t)(lead != 0);
    v->rate = speed == SP_DOUBLE ? 2u << 16 : speed == SP_QUAD ? 4u << 16 : speed == SP_HALF ? 1u << 15 : 1u << 16;
    v->base = back(m->wp, d);
    v->len_src = len_src;
    v->out_len = out_len;
    v->n = v->step = v->frac = 0;
    v->phase = 0;
    v->phase_inc = 0x80000000u / out_len;
    v->window = m->shape;
    v->lp = v->lp2 = 0;
    v->q = 0;
    v->rev = v->seg = v->bp = 0;
    v->trig = m->now;
    v->active = 1;
    m->nactive++;
}

/* the engine's grain launcher: due when its interval has passed or the length changed; it takes the lowest idle
 * voice. The interval is the length times mult2 / 2. */
static int launch(mosaic_t *m, unsigned l, uint32_t len, uint32_t mult2)
{
    launcher *lr = &m->ln[l];
    int due = lr->interval < m->now - lr->last;
    unsigned k;
    if (lr->len_arg != len) {
        due = 1;
        lr->len = lr->len_arg = len;
    }
    lr->interval = lr->len * mult2 / (2u * TICK);
    if (!due || m->nactive >= VOICE_CAP)
        return 0;
    for (k = 0; k < VOICES && m->v[k].active; k++) {
    }
    if (k == VOICES)
        return 0;
    m->rng = m->rng * 1664525u + 1013904223u;
    start_voice(m, k, lr->len, m->rng & 0x10000u ? m->sp : 0);
    lr->last = m->now;
    return 1;
}

/* every 5 steps: each voice's gain target from how recent its trigger and the newest onset are, its cutoff, and the
 * level all voices share (lower with more of them playing) */
static void targets(mosaic_t *m)
{
    int32_t close = m->onset_valid ? recency(m, m->now - m->onset_tick) : 0, lv;
    for (unsigned k = 0; k < VOICES; k++) {
        mvoice *v = &m->v[k];
        int32_t t = recency(m, m->now - v->trig), cut, want;
        int fast = v->speed == SP_DOUBLE || v->speed == SP_QUAD;
        if (v->speed == SP_DOUBLE)
            t = (t * 3) >> 2;
        else if (v->speed == SP_QUAD)
            t = (t * 21299) >> 15;
        if (close > 6554) {                                /* t * close / 0.75 */
            int32_t tc = (t * close) >> 15;
            t = (tc * 43691) >> 15;
        }
        if (t > 32768)
            t = 32768;
        v->target = t << 8;
        if (v->trig - m->hold_tick <= NEAR_ONSET) {
            cut = fast ? 26214 : 31785;                    /* 0.8, 0.97 */
        } else {
            want = 22938 + ((t * (fast ? 3277 : 8847)) >> 15);   /* 0.7 + 0.1 t, 0.7 + 0.27 t */
            cut = v->cutoff;
            if (cut < want) {
                cut += cut / 10 + 3;
                if (cut > want)
                    cut = want;
            } else if (cut > want) {
                cut -= cut / 10 + 3;
                if (cut < want)
                    cut = want;
            }
        }
        v->cutoff = cut;
        v->lpk = voice_k(cut);
    }
    lv = 32768 - (int32_t)(m->nactive > 6u ? 6u : m->nactive) * 2048;
    if (m->variant == 1 || m->variant == 3)
        lv = (lv * 29491) >> 15;
    m->level = lv;
}


/* -------------------------------------------------------------- ARP --- */

/* ARP, from the firmware's step code (re/findings/preset-arp.md in the Microcosm project): every step one voice plays
 * one of the notes that were played, chosen by the step's place in a pattern; the note before it is faded out. The
 * pattern counts onsets back from the newest: always the newest below Activity 0.15, the first table below 0.5, the
 * second (1 2 3 .. 8) above. Activity also sets how many steps the pattern has (1 .. 8). An onset starts the pattern
 * again. The notes fade to nothing over a window after the last onset: 4 steps .. 64 steps with Repeats.
 *   A: the notes as played.
 *   B: with Activity, notes an octave down, and (once the pattern has run past its notes) an octave up.
 *   C: every step a new cutoff and resonance for the voices' filter.
 *   D: a quarter of the notes an octave down; a quarter of the steps start three steps of sample-holding. */
static const uint8_t ARP_LOW[16] = { 1, 1, 2, 1, 3, 1, 2, 1, 1, 3, 2, 1, 1, 3, 2, 1 };

static uint32_t rnd(mosaic_t *m, uint32_t lo, uint32_t hi)     /* lo .. hi - 1 */
{
    m->rng = m->rng * 1664525u + 1013904223u;
    return lo + ((m->rng >> 16) * (hi - lo) >> 16);
}

/* how many of the newest onsets can still be played: in the memory, and with `need` samples after them */
static unsigned arp_valid(const mosaic_t *m, uint32_t need)
{
    unsigned i;
    for (i = 0; i < m->h_n; i++) {
        unsigned s = (m->h_w + ARP_HIST - 1u - i) % ARP_HIST;
        uint32_t d = m->wp >= m->h_pos[s] ? m->wp - m->h_pos[s] : m->wp + REC_LEN - m->h_pos[s];
        uint32_t age = (m->now - m->h_tick[s]) * TICK;
        if (age + 2u * MARGIN >= REC_LEN || d < need + MARGIN)
            break;
    }
    return i;
}

static void arp_start(mosaic_t *m, unsigned k, uint32_t pos, uint32_t len, uint32_t rate)
{
    mvoice *v = &m->v[k];
    uint32_t d = m->wp >= pos ? m->wp - pos : m->wp + REC_LEN - pos, src;
    /* the read position must stay behind the write position: at double speed the grain is as long as that allows */
    if (rate > (1u << 16)) {
        uint32_t room = d > 2u * MARGIN ? d - 2u * MARGIN : 0;
        if (len > room)
            len = room;
    }
    if (len < 2u * FADE)
        return;
    src = (rate == 1u << 15 ? len >> 1 : rate == 2u << 16 ? len << 1 : len) + 2u;
    v->speed = SP_NORMAL;
    v->loops = 0;
    v->rate = rate;
    v->base = pos;
    v->len_src = src;
    v->out_len = len;
    v->n = v->step = v->frac = 0;
    v->phase = 0;
    v->phase_inc = 0x80000000u / len;
    v->window = m->shape;
    v->lp = v->lp2 = 0;
    v->lpk = voice_k(m->a_cut);
    v->q = m->a_q;
    v->rev = v->seg = v->bp = 0;
    v->gain = 0;
    v->trig = m->now;
    v->active = 1;
    m->nactive++;
}

static void arp_tick(mosaic_t *m, int onset)
{
    int32_t act = m->p[PD_MOS_ACTIVITY], ng;
    uint32_t period = m->sp / TICK, sub = (uint32_t)(m->p[PD_MOS_TIME] * PD_MOS_TIMES) >> 15;
    uint32_t steps = ((uint32_t)act * 7u >> 15) + 1u, win, age, beat, len;
    unsigned k;
    if (period < 8u)
        period = 8u;

    if (onset) {                                           /* the pattern starts again; the note sounding stops */
        m->a_count = 0;
        m->a_next = m->now + period;
        m->a_left = (int32_t)steps;
        m->a_voice = ARP_NONE;
        m->a_crush_want = 0;
        m->a_crush_until = m->now;
    } else if ((int32_t)(m->now - m->a_next) >= 0 || (int32_t)(m->a_next - m->now) > (int32_t)period) {
        uint32_t idx, back_n, rate = 1u << 16, r;
        unsigned nv;
        int down = 0, up = 0;
        m->a_next = m->now + period;
        m->a_count = (m->a_count + 1u) % (steps + 1u);
        idx = m->a_count % steps;
        back_n = act < 4915 ? 1u : act < 16384 ? ARP_LOW[idx] : idx + 1u;

        /* a grain: half a beat (a beat at 1X, a quarter at 8X) */
        beat = sub < 2u ? m->sp >> (2u - sub) : m->sp << (sub - 2u);
        len = sub == 2u ? beat : sub == 5u ? beat >> 2 : beat >> 1;
        if (len > REC_LEN / 2u)
            len = REC_LEN / 2u;

        if (m->variant == 1) {
            r = (uint32_t)act * 50u >> 15;
            down = rnd(m, 0, 100) < r;
            up = m->a_left < -1 && rnd(m, 0, 100) < r;
        } else if (m->variant == 3) {
            down = rnd(m, 0, 100) < 25u;
            if (rnd(m, 0, 100) < 25u) {                    /* three steps of crush, a new period and cutoff */
                m->a_crush_until = m->now + 3u * period;
                m->a_crush_want = (uint8_t)rnd(m, 8, 16);
                m->a_cut_want = (int32_t)rnd(m, 55, 71) * 327;
            }
        } else if (m->variant == 2) {
            m->a_cut_want = (int32_t)rnd(m, 35, 101) * 327;
            m->a_q_want = (int32_t)rnd(m, 0, 71) * 327;
        }
        if ((down || up) && m->now - m->a_glide_at > period) {   /* never two shifted notes in a row */
            rate = down && up ? 1u << 16 : down ? 1u << 15 : 2u << 16;
            m->a_glide_at = m->now;
        }

        nv = arp_valid(m, len < 4u * FADE ? len : 4u * FADE);
        if (nv) {
            unsigned s;
            if (back_n > nv)
                back_n = nv;
            s = (m->h_w + ARP_HIST - back_n) % ARP_HIST;
            for (k = 0; k < VOICES && m->v[k].active; k++) {
            }
            if (k < VOICES && m->now - m->onset_tick < m->a_win) {
                uint32_t d = m->wp >= m->h_pos[s] ? m->wp - m->h_pos[s] : m->wp + REC_LEN - m->h_pos[s];
                if (rate <= (1u << 16) && len + MARGIN > d)    /* not past what has been recorded */
                    len = d - MARGIN;
                arp_start(m, k, m->h_pos[s], len, rate);
                if (m->v[k].active && m->v[k].trig == m->now)
                    m->a_voice = (uint8_t)k;
            }
        }
        if (m->a_left > -100)
            m->a_left--;
    }

    /* the note's gain: 1 at the onset, 0 a window later; the voice in play has it, the others fall away */
    win = m->a_win;
    age = m->now - m->onset_tick;
    ng = m->h_n && age < win ? 32768 - (int32_t)((age * m->a_inv_win) >> 8) : 0;
    for (k = 0; k < VOICES; k++) {
        mvoice *v = &m->v[k];
        if (k == m->a_voice)
            v->gain += ((ng << 8) - v->gain) >> 2;         /* a few steps up: no click */
        else
            v->gain = (v->gain >> 2) * 3;
        v->g15 = ((v->gain >> 8) * 26214) >> 15;           /* the voices' level: 0.8 */
        if (k != m->a_voice && v->active && v->gain < 256 && m->now - v->trig > 4u)
            v->active = 0;
    }

    /* the voices' filter: A opens with the note's level; C and D glide to what the step drew */
    if (m->variant == 0 || m->variant == 1) {
        m->a_cut_want = 26214 + ((ng * 4915) >> 15);       /* 0.8 .. 0.95 */
        m->a_q_want = 0;
    } else if (m->variant == 3) {
        m->a_q_want = 0;
        if ((int32_t)(m->a_crush_until - m->now) <= 0) {
            m->a_crush_want = 0;
            m->a_cut_want = 29491;
        }
    }
    if (m->a_crush < m->a_crush_want)
        m->a_crush++;
    else if (m->a_crush > m->a_crush_want)
        m->a_crush--;
    m->a_cut += ((m->a_cut_want - m->a_cut) * 3142) >> 15;
    m->a_q += ((m->a_q_want - m->a_q) * 3142) >> 15;
    if (++m->a_flt_n >= 3u) {
        int32_t lk = voice_k(m->a_cut);
        m->a_flt_n = 0;
        for (k = 0; k < VOICES; k++) {
            m->v[k].lpk = lk;
            m->v[k].q = m->a_q;
        }
    }
    if (++m->delay_n >= DELAY_PERIOD) {
        m->delay_n = 0;
        m->dtime = m->dly_want;
    }
}

/* --------------------------------------------------------- granules --- */

#define H(x) ((uint32_t)(x) * 147u / 320u)                 /* the firmware's sample counts (48 kHz) at the half rate */

/* a grain for the granules: `len_src` samples from `base`, read at `rate` (16 fraction bits) forwards or backwards,
 * over and over for `out_len` samples; `fade` samples of fade at both ends of every pass */
static void gv_start(mosaic_t *m, unsigned k, uint32_t base, uint32_t len_src, uint32_t out_len, uint32_t rate, int rev,
                     uint32_t fade, int32_t gain)
{
    mvoice *v = &m->v[k];
    if (len_src < 64u || out_len < 64u)
        return;
    if (fade > len_src / 2u)
        fade = len_src / 2u;
    v->speed = rate > (1u << 16) ? SP_DOUBLE : SP_NORMAL;
    v->loops = 0;
    v->rate = rate;
    v->base = base;
    v->len_src = len_src;
    v->out_len = out_len;
    v->n = v->step = v->frac = 0;
    v->phase = 0;
    v->phase_inc = 0;
    v->window = W_FLAT;
    v->lp = v->lp2 = 0;
    v->lpk = voice_k(m->g_cut);
    v->q = 0;
    v->bp = 0;
    v->rev = (uint8_t)(rev != 0);
    v->seg = 1;
    v->finv = (1u << 20) / fade;
    v->gain = gain;
    v->trig = m->now;
    v->active = 1;
    m->nactive++;
}

static unsigned idle_voice(const mosaic_t *m, unsigned n)
{
    unsigned k;
    for (k = 0; k < n && m->v[k].active; k++) {
    }
    return k;
}

/* the voices' cutoff as HAZE sets it, by Shape: with the input's level; closing after an onset; a dip then back;
 * opening from nothing after an onset */
static void granule_cutoff(mosaic_t *m, int32_t det, uint32_t ramp_len)
{
    uint32_t age = (m->now - m->onset_tick) * TICK;
    int32_t ramp = !m->onset_valid || age >= ramp_len ? 32767 : (int32_t)((age >> 4) * 32767u / ((ramp_len >> 4) + 1u));
    int32_t want, tri;
    unsigned k;
    switch (m->shape) {
    case W_RISE: want = 21299 + (((32767 - ramp) * 11469) >> 15); break;
    case W_TRIANGLE:
        tri = ramp < 16384 ? 32767 - ramp * 2 : ramp * 2 - 32767;      /* 1 at the ends, 0 in the middle */
        tri = (tri * tri) >> 15;
        want = 21299 + ((((tri * tri) >> 15) * 11469) >> 15);
        break;
    case W_DECAY: want = ramp > 8191 ? 32767 : ramp * 4; break;
    default: want = 21299 + ((det * 11469) >> 15); break;
    }
    if (m->hold)
        want = 27034;
    if (m->g_cut < want) {
        m->g_cut += m->g_cut / 7 + 3;
        if (m->g_cut > want)
            m->g_cut = want;
    } else if (m->g_cut > want) {
        m->g_cut -= m->g_cut / 7 + 3;
        if (m->g_cut < want)
            m->g_cut = want;
    }
    for (k = 0; k < VOICES; k++)
        m->v[k].lpk = voice_k(m->v[k].speed == SP_DOUBLE && m->g_cut > 27853 ? 27853 : m->g_cut);
}

/* HAZE, from the firmware's code (re/findings/preset-haze.md in the Microcosm project; a first reading).
 *   A: a snapshot of where the memory is being written, taken again every 0 .. 6 s (Activity) and at every onset; up to
 *      five voices play the sound that follows it, each a little flat of the last, a new one every part of a grain.
 *   B, C, D: a cloud. Every 1 .. 3 steps a grain starts while fewer than 5 + 5 Activity play: 0.2 s to half a beat
 *      long, repeated more with Repeats, from just behind the write position (soon after an onset, or long after one)
 *      or from just before the last onset; half of them backwards once the onset is older than the grain. B at speed;
 *      C's backward grains at double speed half of the time; D's forward ones at half speed half of the time. */
static void haze_tick(mosaic_t *m, int onset)
{
    int32_t act = m->p[PD_MOS_ACTIVITY], rep = m->p[PD_MOS_REPEATS];
    int32_t det = m->det > 4095 ? 32767 : m->det * 8, lv;
    uint32_t age = m->now - m->onset_tick, sub = (uint32_t)(m->p[PD_MOS_TIME] * PD_MOS_TIMES) >> 15;
    unsigned k, n = m->nactive;

    if (m->variant == 0) {
        uint32_t T = m->beat, len, every, N, win, d;
        int32_t rec, want;
        while (T < H(19000))
            T <<= 1;
        while (T > H(40000))
            T >>= 1;
        len = (4u * T) >> (sub + 1u);
        if (len < 256u)
            len = 256u;
        every = (len >> (sub + 1u)) / TICK;
        if (every < 2u)
            every = 2u;
        /* the snapshot: as old as Activity lets it be, and never so old that the memory has gone round */
        N = act < 16384 ? ((uint32_t)act * 2000u) >> 15 : 1000u + (((uint32_t)(act - 16384) * 10000u) >> 15);
        d = m->wp >= m->g_snap ? m->wp - m->g_snap : m->wp + REC_LEN - m->g_snap;
        if (onset || m->now - m->g_snap_tick >= N || d + len + 4u * MARGIN >= REC_LEN || !m->g_snap_tick) {
            if (!m->hold || !m->g_snap_tick) {
                m->g_snap = m->wp;
                m->g_snap_tick = m->now ? m->now : 1u;
                d = 0;
            }
        }
        if ((onset || m->now - m->g_last >= every) && (k = idle_voice(m, 5)) < 5u && (m->onset_valid || m->hold)) {
            gv_start(m, k, back(m->wp, d + 16u), len + 2u, len, (1u << 16) - 49u * k, 0, len / 8u, 0);
            m->g_last = m->now;
        }
        /* the gains: to twice the onset's recency (its window 1 .. 2 s with Repeats) */
        win = 1000u + (((uint32_t)rep * 1000u) >> 15);
        rec = m->onset_valid && age < win ? 32767 - (int32_t)(age * 32767u / win) : 0;
        want = (rec > 16383 ? 32767 : rec * 2) << 8;
        if (m->hold)
            want = 32767 << 8;
        for (k = 0; k < VOICES; k++)
            m->v[k].gain += (want - m->v[k].gain) >> 5;
        lv = ((32768 - (int32_t)(n > 8u ? 8u : n) * 2851) * 3) >> 2;
    } else {
        if ((int32_t)(m->now - m->g_next) >= 0) {
            unsigned most = 5u + (unsigned)(((uint32_t)act * 5u) >> 15);
            m->g_next = m->now + 1u + rnd(m, 0, 3);
            if (most > VOICE_CAP - 1u)
                most = VOICE_CAP - 1u;
            if (!onset && n <= most && (k = idle_voice(m, VOICES)) < VOICES && (m->onsets || m->hold)) {
                uint32_t hi = m->sp < m->beat / 2u ? m->sp : m->beat / 2u, b, len, lag, reps, rate = 1u << 16, off, d, base;
                uint32_t win = rep < 16384 ? 1200u + (((uint32_t)rep * 21600u) >> 14) : 12000u + (((uint32_t)(rep - 16384) * 26000u) >> 15);
                int rev, live, n2 = 0;
                int32_t g, rw;
                unsigned j;
                b = rnd(m, H(9600), hi > H(9600) ? hi : H(9600) + 1u);
                len = rnd(m, b - b / 4u, b + b / 4u);
                if (len > REC_LEN / 4u)
                    len = REC_LEN / 4u;
                rev = age * TICK > len && rnd(m, 0, 2);
                if (m->variant == 2) {
                    for (j = 0; j < VOICES; j++)
                        n2 += m->v[j].active && m->v[j].speed == SP_DOUBLE;
                    if (rev && n2 < 4 && rnd(m, 0, 2))
                        rate = 2u << 16;
                } else if (m->variant == 3 && !rev && rnd(m, 0, 2)) {
                    rate = 1u << 15;
                }
                /* how often it repeats: more with Repeats, fewer for long grains */
                lag = ((1966u + (((uint32_t)rep * 16056u) >> 15)) * (H(112000) / (len >> 4))) >> 19;
                if (rate > (1u << 16))
                    lag >>= 1;
                reps = rnd(m, 0, rnd(m, 1, lag + 2u) + 1u) + 1u;
                while (reps > 1u && reps * len > 3u * m->fs2)
                    reps--;

                rw = m->onset_valid && age < win ? 32767 - (int32_t)(age * 32767u / win) : 0;
                live = (age < 300u || rw <= 8191 || !m->onset_valid) && !m->hold;
                d = (m->wp >= m->onset_pos ? m->wp - m->onset_pos : m->wp + REC_LEN - m->onset_pos)
                    + rnd(m, H(300), rnd(m, H(3000), H(6000)));
                if (!live && d + len + 4u * MARGIN >= REC_LEN)
                    live = 1;
                off = 7u + rnd(m, H(300), H(300) + 1u + rnd(m, 0, H(1500) + ((H(2000) * (uint32_t)act) >> 15)));
                if (live)
                    d = off;
                if (rev && d < len + MARGIN)                 /* backwards: all of it already in the memory */
                    d = len + MARGIN + off;
                base = back(m->wp, d);
                g = m->hold ? (int32_t)rnd(m, 80, 101) * 327 : ((det > 16383 ? 32767 : det * 2) * (rw > 8191 ? 32767 : rw * 4)) >> 15;
                gv_start(m, k, base, len, rate == 1u << 15 ? reps * len * 2u : rate == 2u << 16 ? reps * len / 2u : reps * len,
                         rate, rev, FADE, g << 8);
            }
        }
        k = m->variant == 3 ? 2294u : 1802u;
        lv = ((32768 - (int32_t)((n + (m->variant == 2)) * k)) * 3) >> 2;
    }
    if (lv < 4096)
        lv = 4096;
    m->level = lv;
    if (++m->g_n >= 4u) {
        uint32_t win = 1000u + (((uint32_t)rep * 1000u) >> 15);
        m->g_n = 0;
        granule_cutoff(m, det, (m->variant == 0 ? win / 2u : 2000u) * (m->fs2 / 1000u));
    }
    for (k = 0; k < VOICES; k++)
        m->v[k].g15 = ((m->v[k].gain >> 8) * m->level) >> 15;
    if (++m->delay_n >= DELAY_PERIOD) {
        m->delay_n = 0;
        m->dtime = m->dly_want;
    }
}

/* how far behind the write position a grain starts that reads the onset `back_n` back (1: the newest), `extra`
 * samples before it; when that onset is not in the memory any more, `extra` behind the write position (the live sound) */
static uint32_t onset_dist(const mosaic_t *m, unsigned back_n, uint32_t extra)
{
    unsigned nv = m->onset_valid || m->hold ? arp_valid(m, 0) : 0, s;
    uint32_t d;
    if (!nv)
        return extra + 16u;
    if (back_n > nv)
        back_n = 1;
    s = (m->h_w + ARP_HIST - back_n) % ARP_HIST;
    d = (m->wp >= m->h_pos[s] ? m->wp - m->h_pos[s] : m->wp + REC_LEN - m->h_pos[s]) + extra + 7u;
    return d + 4u * MARGIN >= REC_LEN ? extra + 16u : d;
}

static void granule_tail(mosaic_t *m)
{
    for (unsigned k = 0; k < VOICES; k++)
        m->v[k].g15 = ((m->v[k].gain >> 8) * m->level) >> 15;
    if (++m->delay_n >= DELAY_PERIOD) {
        m->delay_n = 0;
        m->dtime = m->dly_want;
    }
}

/* the onset's recency over the window Repeats sets, Q15 */
static int32_t onset_recency(const mosaic_t *m)
{
    if (m->hold)
        return 32767;
    return m->onset_valid ? recency(m, m->now - m->onset_tick) : 0;
}

static void set_window(mvoice *v, unsigned w)
{
    v->window = (uint8_t)w;
    v->phase_inc = 0x80000000u / v->out_len;
}

/* TUNNEL, from the firmware's code (re/findings/preset-tunnel.md; a first reading): a drone. Every grain plays the
 * sound at the newest onset, 0.43 s of it, and a new one starts every seventh of that, so about seven overlap; they
 * fade with the onset's recency.
 *   A: an LFO (8 steps) moves the grains toward shorter and denser, more with Activity; Shape moves the filter.
 *   B: every second voice at half speed; two groups of voices with filters that cross (16 steps).
 *   C: the voices band-passed, the band swept once a step; Shape picks the sweep.
 *   D: every onset starts a burst that speeds up or slows down, then the drone. */
static void tunnel_tick(mosaic_t *m, int onset)
{
    int32_t act = m->p[PD_MOS_ACTIVITY], rec = onset_recency(m), lfo, cut = 32767, res = 0, lv;
    uint32_t base_len = H(20440), len = base_len, every, P, age = (m->now - m->onset_tick) * TICK;
    uint32_t q = m->win / 4u > 2000u ? 2000u * TICK : (m->win / 4u) * TICK, sub = (uint32_t)(m->p[PD_MOS_TIME] * PD_MOS_TIMES) >> 15;
    unsigned k, win_code = W_TRIANGLE, nv = m->variant == 3 ? VOICES : 9u, n = m->nactive;
    int32_t ramp = age >= q ? 32767 : (int32_t)((age >> 4) * 32767u / ((q >> 4) + 1u));

    /* the LFO: A 8 steps (a half sine: here a parabola), B 16 steps (a triangle), C one step */
    P = (m->variant == 0 ? 8u : m->variant == 1 ? 16u : 1u) * m->sp / TICK;
    if (P < 4u)
        P = 4u;
    if (++m->g_ph >= P) {
        m->g_ph = 0;
        m->g_rnd_from = m->g_rnd_to;
        m->g_rnd_to = (int32_t)rnd(m, 0, 32768);
    }
    lfo = (int32_t)(m->g_ph * 32767u / P);

    every = len / 7u;
    if (m->variant == 0) {
        int32_t depth = act > 16383 ? 32767 : act * 2, l, mm = 8192 - ((act * 6144) >> 15);
        l = lfo < 16384 ? lfo * 2 : 65534 - lfo * 2;        /* 0 .. 1 .. 0 */
        l = 32767 - (((32767 - l) * (32767 - l)) >> 15);
        l = (l * depth) >> 15;
        if (m->sp < H(6000))
            l = l > 16383 ? 32767 : l * 2;
        len = (uint32_t)((((l * mm) >> 15) * (int32_t)H(28800)) >> 15) + (uint32_t)(((32767 - l) * (int32_t)base_len) >> 15);
        every = (uint32_t)(((int32_t)len >> 4) * (((l * mm) >> 15) + (32767 - l) / 7)) >> 11;
    } else if (m->variant == 3) {
        static const uint8_t BEATS2[PD_MOS_TIMES] = { 16, 8, 4, 2, 2, 1 };   /* half beats */
        int32_t a = act < 16384 ? (act * 22937) >> 14 : 22937 + (((act - 16384) * 9830) >> 14);
        uint32_t dur = BEATS2[sub] * (m->beat / 2u) / TICK, t = m->now - m->g_sweep_t0, mq;
        if (onset) {
            m->g_kind = (uint8_t)(1u + rnd(m, 0, 3));
            m->g_sweep_t0 = m->now;
            t = 0;
        }
        if (m->g_kind && t < dur) {                        /* the burst: the interval's part of the length moves */
            static const uint16_t FROM[3] = { 1638, 8192, 4681 }, TO[3] = { 4681, 1638, 1638 };
            int32_t pr = (int32_t)(t * 32767u / dur), f = FROM[m->g_kind - 1], g = TO[m->g_kind - 1];
            mq = (uint32_t)(f + (((g - f) * pr) >> 15));
            len = (uint32_t)(((32767 - a) * (int32_t)base_len) >> 15) + (uint32_t)((a * (int32_t)(m->beat / 8u)) >> 15);
            every = (uint32_t)(((int32_t)len >> 4) * (((a * (int32_t)mq) >> 15) + (32767 - a) / 7)) >> 11;
            win_code = W_FLAT;
            m->g_len = len;
            m->g_m = every;
        } else {                                           /* back to the drone */
            m->g_kind = 0;
            if (m->g_len) {
                m->g_len = (uint32_t)((int32_t)m->g_len + ((int32_t)base_len - (int32_t)m->g_len) / 64);
                m->g_m = (uint32_t)((int32_t)m->g_m + ((int32_t)(base_len / 7u) - (int32_t)m->g_m) / 64);
                if (m->g_len + 64u > base_len && m->g_len < base_len + 64u)
                    m->g_len = 0;
                else
                    len = m->g_len, every = m->g_m;
            }
        }
    }
    if (len < 512u)
        len = 512u;
    every /= TICK;
    if (every < 3u)
        every = 3u;

    if ((onset || m->now - m->g_last >= every) && (k = idle_voice(m, nv)) < nv && n < VOICE_CAP && (m->onsets || m->hold)) {
        uint32_t rate = m->variant == 1 && (k & 1u) ? 1u << 15 : 1u << 16, d = onset_dist(m, 1, 0);
        if (d < len + 16u && !m->onset_valid)
            d = len + 16u;                                 /* no onset: the last of what came in */
        gv_start(m, k, back(m->wp, d), len, rate == 1u << 15 ? len * 2u : len, rate, 0, FADE, 0);
        if (m->v[k].active && m->v[k].trig == m->now) {
            if (win_code != W_FLAT)
                set_window(&m->v[k], win_code);
            m->v[k].bp = m->variant == 2;
            m->v[k].gain = (rec << 8) >> 1;
        }
        m->g_last = m->now;
    }

    /* the filter: by Shape in A, B and D; C's sweep */
    if (m->variant != 2) {
        uint32_t last_q = (m->win - m->win / 4u) * TICK;
        switch (m->shape) {
        case W_RISE: cut = 32767 - ramp / 2; res = ((32767 - ramp) * 22937) >> 15; break;
        case W_TRIANGLE:
            cut = age > last_q ? 32767 - (int32_t)(((age - last_q) >> 4) * 32767u / ((q >> 4) + 1u)) : ramp;
            cut = cut < 0 ? 0 : cut;
            res = (cut * 22937) >> 15;
            break;
        case W_DECAY: cut = ramp; res = ((32767 - cut) * 26214) >> 15; break;
        default: break;
        }
        if (m->hold)
            cut = 32767, res = 22937;
    } else {
        int32_t depth = act < 16384 ? (act * 22937) >> 14 : 22937 + (((act - 16384) * 9830) >> 14), w;
        switch (m->shape) {
        case W_RISE: w = 32767 - lfo; break;
        case W_TRIANGLE: w = lfo < 16384 ? lfo * 2 : 65534 - lfo * 2; break;
        case W_DECAY: w = lfo; break;
        default: w = m->g_rnd_from + (((m->g_rnd_to - m->g_rnd_from) * lfo) >> 15); break;
        }
        w = (w * depth) >> 15;
        cut = 6554 + (((32767 - w) * 18022) >> 15);        /* 0.2 + 0.55 (1 - lfo) */
        res = 26214;
    }
    m->g_cut += (cut - m->g_cut) >> (m->variant == 2 ? 3 : 5);
    m->g_res += (res - m->g_res) >> 4;
    if (++m->g_n >= 2u) {
        int32_t tri = lfo < 16384 ? lfo * 2 : 65534 - lfo * 2, d, ca = m->g_cut, cb = m->g_cut, floor_q = 0;
        m->g_n = 0;
        if (m->variant == 1) {                             /* the groups cross: one opens as the other closes */
            d = act < 16384 ? (act * 21626) >> 15 : 10813 - (((act - 16384) * 13435) >> 15);
            floor_q = act < 16384 ? (act * 22937) >> 14 : 22937 + (((act - 16384) * 6554) >> 14);
            ca = (((((d * tri) >> 15) + 32767 - tri)) * m->g_cut) >> 15;
            cb = (((((d * (32767 - tri)) >> 15) + tri)) * m->g_cut) >> 15;
        }
        for (k = 0; k < VOICES; k++) {
            mvoice *v = &m->v[k];
            int32_t g = v->gain;
            v->lpk = lut17(FILTER_K, k < 6u ? ca : cb);
            v->q = m->g_res > floor_q ? m->g_res : floor_q;
            if ((int32_t)(v->trig - m->onset_tick) >= 0 || m->hold)
                g += (((rec - ((rec * ((v->q * 11469) >> 15)) >> 15)) << 8) - g) >> 3;
            else
                g = g - g / 10;
            v->gain = g;
        }
    }
    /* (B and C lose most of their level in their filters: made up here) */
    lv = m->variant == 2 ? 80000 : m->variant == 1 ? 60000 : m->variant == 3 ? 16384 : 24576;
    m->level = ((lv >> 2) * (32768 - (int32_t)(n > 8u ? 8u : n) * 1536)) >> 13;
    if (m->level > 65535)
        m->level = 65535;
    granule_tail(m);
}

/* STRUM, from the firmware's code (re/findings/preset-strum.md; a first reading): the newest note again and again.
 *   A: two launchers against a falling ramp (1 .. 5 steps long with Activity): one starts grains faster and faster,
 *      the other, with grains twice as long, slower and slower.
 *   B: five voices close together, each a little further before the note (further with Activity); a 15 ms echo.
 *   C: as A, the ramp twice as long, the grains growing along it, the launchers reading 3, 2, 1 and 1, 2, 3 notes back.
 *   D: a cloud: a grain whenever a voice is free, 0.2 s to half a beat, half of them at double speed. */
static void strum_tick(mosaic_t *m, int onset)
{
    int32_t act = m->p[PD_MOS_ACTIVITY], rec = onset_recency(m), lv;
    uint32_t sp = m->sp, beat = m->beat, len, P;
    unsigned k, n = m->nactive;
    int wet = m->p[PD_MOS_MIX] > 3277;

    if (m->variant == 0 || m->variant == 2) {
        unsigned steps16 = 16u - (unsigned)(((uint32_t)act * 13u) >> 15), nb[2] = { 1, 1 };
        uint32_t l, due[2], ln[2];
        P = (m->variant == 2 ? 32u : 16u) * (sp / TICK) / steps16;
        if (P < 8u)
            P = 8u;
        if (++m->g_ph >= P || onset)
            m->g_ph = 0;
        l = 32767u - m->g_ph * 32767u / P;                 /* 1 falling to 0 */
        if (m->variant == 0) {
            len = sp < beat ? sp : beat;
            if (len < beat / 4u)
                len = beat / 4u;
        } else {
            len = 4u * sp - ((((7u * sp / 2u) >> 4) * l) >> 11);
            len = len < beat / 4u ? beat / 4u : len > beat ? beat : len;
            nb[0] = ((l * 3u + 16384u) >> 15) + 1u;
            nb[1] = (((32767u - l) * 3u + 16384u) >> 15) + 1u;
        }
        if (len > REC_LEN / 4u)
            len = REC_LEN / 4u;
        ln[0] = len;
        ln[1] = 2u * len;
        due[0] = (((len >> 4) * l) >> 11) / TICK;
        due[1] = (((ln[1] >> 4) * (32767u - l)) >> 11) / TICK;
        for (unsigned j = 0; j < 2u; j++) {
            uint32_t *last = j ? &m->g_last2 : &m->g_last;
            if (due[j] < 12u)
                due[j] = 12u;
            if (onset && wet) {                            /* the note itself is heard: the strum starts after it */
                *last = m->now;
            } else if ((onset || m->now - *last > due[j]) && n < VOICE_CAP && (k = idle_voice(m, VOICES)) < VOICES
                       && (m->onset_valid || m->hold)) {
                gv_start(m, k, back(m->wp, onset_dist(m, nb[j], 16u)), ln[j], ln[j], 1u << 16, 0, FADE, 0);
                if (m->v[k].active && m->v[k].trig == m->now) {
                    set_window(&m->v[k], m->shape);
                    m->g_newest[j] = (uint8_t)k;
                    n++;
                }
                *last = m->now;
            }
        }
        if (++m->g_n >= 2u) {
            m->g_n = 0;
            for (k = 0; k < VOICES; k++) {
                mvoice *v = &m->v[k];
                int32_t want = (k == m->g_newest[0] || k == m->g_newest[1] ? (rec ? 32767 : 0) : rec) << 8;
                if (!m->hold)
                    v->gain += (want - v->gain) / 10;
            }
        }
        lv = 13107;
    } else if (m->variant == 1) {
        len = sp > 96u ? sp - 30u : 64u;
        if (len < beat / 8u)
            len = beat / 8u;
        if (len > REC_LEN / 4u)
            len = REC_LEN / 4u;
        if ((onset || m->now - m->g_last > len / (10u * TICK)) && n < VOICE_CAP && (k = idle_voice(m, VOICES)) < VOICES
            && (m->onset_valid || m->hold)) {
            uint32_t spread = H(1000) + 1u + ((((sp * 27u) >> 10) * (uint32_t)act) >> 11);
            gv_start(m, k, back(m->wp, onset_dist(m, 1, rnd(m, H(60), spread))), len, len, 1u << 16, 0, FADE, 0);
            if (m->v[k].active && m->v[k].trig == m->now)
                set_window(&m->v[k], m->shape);
            m->g_last = m->now;
        }
        if (++m->g_n >= 4u) {
            int32_t g = 32768 - (int32_t)(n > 6u ? 6u : n) * 1024;
            m->g_n = 0;
            g = (((g * g) >> 15) * rec) >> 15;
            for (k = 0; k < VOICES; k++)
                m->v[k].gain += ((g << 8) - m->v[k].gain) >> 2;
        }
        lv = 14746;
    } else {
        uint32_t age = m->now - m->onset_tick;
        if ((onset || m->now - m->g_last >= 10u) && n < VOICE_CAP && (k = idle_voice(m, VOICES)) < VOICES
            && (m->onset_valid || m->hold)) {
            uint32_t hi = beat / 2u > sp ? beat / 2u : sp, rate = 1u << 16, d, reps, extra;
            int n2 = 0, dbl;
            for (unsigned j = 0; j < VOICES; j++)
                n2 += m->v[j].active && m->v[j].speed == SP_DOUBLE;
            len = rnd(m, H(9600), hi > H(9600) ? hi : H(9600) + 1u);
            if (len > REC_LEN / 4u)
                len = REC_LEN / 4u;
            extra = onset ? rnd(m, 15, 30) : rnd(m, H(64), H(100) + 1u + ((H(5900) * (uint32_t)act) >> 15));
            reps = rnd(m, 0, (((uint32_t)act * 3u + 16384u) >> 15) + 1u) + 1u;
            d = onset_dist(m, 1, extra);
            dbl = rnd(m, 0, 2) && age * TICK > sp && n2 <= 4 && d > len + MARGIN;   /* double speed never passes the writing */
            if (dbl)
                rate = 2u << 16;
            gv_start(m, k, back(m->wp, d), len, dbl ? reps * len / 2u : reps * len, rate, 0, FADE, 0);
            if (m->v[k].active && m->v[k].trig == m->now) {
                if (reps == 1u)                            /* (the window once over repeats would hide them) */
                    set_window(&m->v[k], dbl ? W_RISE : m->shape);
                m->v[k].lpk = voice_k(dbl ? 26214 : 31457);
            }
            m->g_last = m->now;
        }
        if (++m->g_n >= 3u) {
            int32_t c = rec > 16383 ? 32767 : rec * 2, b = 32768 - (int32_t)(n > 6u ? 6u : n) * 2048;
            m->g_n = 0;
            for (k = 0; k < VOICES; k++) {
                mvoice *v = &m->v[k];
                v->gain += ((((c * b) >> 15) << 8) - v->gain) / 20;
                v->lpk = voice_k(v->speed == SP_DOUBLE ? 26214 + (((c - 32767) * 4915) >> 15) : 31457 + (((c - 32767) * 6881) >> 15));
            }
        }
        lv = 13107;
    }
    m->level = lv;
    granule_tail(m);
}

static void tick(mosaic_t *m)
{
    unsigned k, n = 0, free_v;
    int r, onset = 0;
    m->now++;

    /* held: the memory stands still (core), and so do the newest onset's age and the onset clock's */
    if (m->hold) {
        m->onset_tick++;
        m->hold_tick++;
    }
    /* an onset: the fast follower jumps past twice the slow one */
    if (!m->hold && m->env_f > 2 * m->env_s + ONSET_FLOOR && m->now - m->onset_tick > ONSET_HOLDOFF) {
        m->onset_tick = m->now;
        m->onset_pos = back(m->wp, ONSET_PRE);
        m->onset_valid = 1;
        m->onsets++;
        m->h_pos[m->h_w] = m->onset_pos;
        m->h_tick[m->h_w] = m->now;
        m->h_w = (uint8_t)((m->h_w + 1u) % ARP_HIST);
        if (m->h_n < ARP_HIST)
            m->h_n++;
        onset = 1;
        if (m->now - m->hold_tick >= m->win / 2u)
            m->hold_tick = m->now;
    }
    m->env_s += (m->env_f - m->env_s) >> 7;
    if (!m->hold && m->onset_valid && m->now - m->onset_tick > m->win_keep)
        m->onset_valid = 0;

    for (k = 0; k < VOICES; k++)
        n += m->v[k].active;
    m->nactive = n;
    if (m->env_f > m->det)
        m->det += (m->env_f - m->det) >> 3;
    else
        m->det -= m->det >> 10;
    if (m->effect == PD_MOS_FX_ARP) {
        arp_tick(m, onset);
        return;
    }
    if (m->effect == PD_MOS_FX_HAZE) {
        haze_tick(m, onset);
        return;
    }
    if (m->effect == PD_MOS_FX_TUNNEL) {
        tunnel_tick(m, onset);
        return;
    }
    if (m->effect == PD_MOS_FX_STRUM) {
        strum_tick(m, onset);
        return;
    }
    m->a_voice = ARP_NONE;
    free_v = n < VOICES - 1u ? VOICES - 1u - n : 0;

    /* the launch sites: the first launcher every grain length; the second, with Activity, every half of one (when the
     * first did not launch on this step) */
    r = launch(m, 0, m->len, 2);
    if (r && free_v)
        free_v--;
    if (m->sites >= 2 && !r && free_v)
        r = launch(m, 1, m->len, 1);
    if (r && free_v)
        free_v--;
    if (m->sites >= 3 && !r && free_v)
        launch(m, 1, m->len, 3);

    if (++m->delay_n >= DELAY_PERIOD) {
        m->delay_n = 0;
        m->dtime = m->dly_want;
    }

    /* the gains glide: up 1.00192 v + 0.0001 a step, down 0.99808 v - 0.0001 */
    for (k = 0; k < VOICES; k++) {
        mvoice *v = &m->v[k];
        int32_t g = v->gain;
        if (g < v->target) {
            g += (g >> 9) + 839;
            if (g > v->target)
                g = v->target;
        } else if (g > v->target) {
            g -= (g >> 9) + 839;
            if (g < v->target)
                g = v->target;
        }
        v->gain = g;
    }
    if (++m->target_n >= TARGET_PERIOD) {
        m->target_n = 0;
        targets(m);
    }
    for (k = 0; k < VOICES; k++)
        m->v[k].g15 = ((m->v[k].gain >> 8) * m->level) >> 15;
}

/* ------------------------------------------------------------- audio --- */

static inline int32_t voice_sample(mosaic_t *m, mvoice *v)
{
    uint32_t idx = v->base + (v->rev ? v->len_src - 1u - v->step : v->step), pw = v->phase >> 16, left = v->out_len - v->n;
    int32_t s, w, env;
    if (idx >= REC_LEN)
        idx -= REC_LEN;
    s = rec_get(m, idx);
    if (v->frac) {                                         /* half speed: between this sample and the next */
        uint32_t nx = v->rev ? (idx ? idx - 1u : REC_LEN - 1u) : idx + 1u == REC_LEN ? 0 : idx + 1u;
        s += ((rec_get(m, nx) - s) * (int32_t)(v->frac >> 1)) >> 15;
    }
    if (v->loops && v->step + XF >= v->len_src) {          /* the source's end fades into what lies before its start */
        uint32_t j = v->step + XF - v->len_src, pi = v->base + v->step + REC_LEN - v->len_src;
        while (pi >= REC_LEN)
            pi -= REC_LEN;
        s += ((rec_get(m, pi) - s) * (int32_t)j) >> XF_BITS;
    }
    if (v->seg) {                                          /* a fade at both ends of every pass */
        uint32_t e = v->step < v->len_src - 1u - v->step ? v->step : v->len_src - 1u - v->step;
        e = (e * v->finv) >> 5;
        if (e < 32768u)
            s = (s * (int32_t)e) >> 15;
    }
    v->frac += v->rate;
    v->step += v->frac >> 16;
    v->frac &= 0xFFFFu;
    if (v->step >= v->len_src)
        v->step -= v->len_src;

    if (v->q)
        s = pd_clamp(s + (((v->lp - v->lp2) * v->q) >> 15), -65535, 65535);
    v->lp += ((s - v->lp) * v->lpk) >> 15;
    v->lp2 += ((v->lp - v->lp2) * v->lpk) >> 15;
    s = v->bp ? (v->lp - v->lp2) * 2 : v->lp2;

    switch (v->window) {
    case W_RISE: w = (int32_t)pw; break;
    case W_DECAY: w = 32767 - (int32_t)pw; break;
    case W_TRIANGLE: w = pw < 16384u ? (int32_t)(pw * 2u) : 65534 - (int32_t)(pw * 2u); break;
    default: w = 32767; break;
    }
    env = v->n < FADE ? (int32_t)(v->n << (15u - FADE_BITS)) : left <= FADE ? (int32_t)(left << (15u - FADE_BITS)) : 32767;
    if (env > 32767)
        env = 32767;
    s = (s * w) >> 15;
    s = (s * env) >> 15;
    s = (s * v->g15) >> 15;

    v->phase += v->phase_inc;
    if (++v->n >= v->out_len)
        v->active = 0;
    return s;
}

static inline int32_t room(mosaic_t *m, int32_t x)
{
    int16_t *buf = m->room;
    int32_t acc = 0;
    unsigned c;
    for (c = 0; c < COMBS; c++) {
        uint32_t i = m->cw[c];
        int32_t y = buf[i];
        m->clp[c] += ((y - m->clp[c]) * ROOM_DAMP) >> 15;
        buf[i] = (int16_t)pd_sat16(x + ((m->clp[c] * m->room_fb) >> 15));
        m->cw[c] = i + 1u == COMB_LEN[c] ? 0 : i + 1u;
        acc += y;
        buf += COMB_LEN[c];
    }
    acc >>= 2;
    for (c = 0; c < APS; c++) {
        uint32_t i = m->aw[c];
        int32_t d = buf[i], y = d - (acc >> 1);
        buf[i] = (int16_t)pd_sat16(acc + (y >> 1));
        m->aw[c] = i + 1u == AP_LEN[c] ? 0 : i + 1u;
        acc = y;
        buf += AP_LEN[c];
    }
    return acc;
}

/* one half-rate sample in, one of the effect out */
static int32_t core(mosaic_t *m, int32_t x)
{
    int32_t a = x < 0 ? -x : x, sum = 0, echo, y;
    uint32_t r;
    unsigned k;

    if (++m->tick_n >= TICK) {
        m->tick_n = 0;
        tick(m);
    }
    if (!m->hold)
        rec_put(m, m->wp, x);
    if (a > m->env_f)
        m->env_f += (a - m->env_f) >> 1;
    else
        m->env_f -= m->env_f >> 8;

    for (k = 0; k < VOICES; k++)
        if (m->v[k].active)
            sum += voice_sample(m, &m->v[k]);
    sum = pd_sat16((pd_clamp(sum, -45000, 45000) * WET_TRIM) >> 15);
    if (m->a_crush) {                                      /* ARP D: the grains held a_crush samples at a time */
        if (++m->a_hold_n >= m->a_crush) {
            m->a_hold_n = 0;
            m->a_held = sum;
        }
        sum = m->a_held;
    }

    /* the echo: of the grains, its feedback through a low-pass */
    r = m->dw >= m->dtime ? m->dw - m->dtime : m->dw + m->dly_len - m->dtime;
    echo = m->dly[r];
    m->dlp += ((echo - m->dlp) * 19661) >> 15;
    m->dly[m->dw] = (int16_t)pd_sat16(((sum * m->dly_level) >> 15) + ((m->dlp * m->dly_fb) >> 15));
    if (++m->dw == m->dly_len)
        m->dw = 0;
    y = sum + echo;

    if (m->flt_k < 32768) {
        m->f1 += ((pd_sat16(y) - m->f1) * m->flt_k) >> 15;
        m->f2 += ((m->f1 - m->f2) * m->flt_k) >> 15;
        y = m->f2;
    }
    if (m->room_send)
        y += room(m, (pd_sat16(y) * m->room_send) >> 15);

    if (!m->hold && ++m->wp == REC_LEN)
        m->wp = 0;
    return pd_sat16(y);
}

static void mos_process(void *st, const pd_sample *in, pd_sample *out, unsigned frames)
{
    mosaic_t *m = st;
    for (unsigned i = 0; i < frames; i++) {
        int32_t x = in[i], wet;
        int32_t *d = m->dec, *u = m->up;
        d[6] = d[5]; d[5] = d[4]; d[4] = d[3]; d[3] = d[2]; d[2] = d[1]; d[1] = d[0];
        d[0] = pd_sat16(x);
        if (!m->ph) {
            m->ph = 1;
            wet = m->odd;
        } else {
            /* down: a half-band low-pass (-1 0 9 16 9 0 -1) / 32 on every second sample; up: the effect's sample,
             * then the one between it and the next (-1 9 9 -1) / 16 */
            m->ph = 0;
            u[3] = u[2]; u[2] = u[1]; u[1] = u[0];
            u[0] = core(m, pd_sat16((16 * d[3] + 9 * (d[2] + d[4]) - d[0] - d[6]) >> 5));
            wet = u[2];
            m->odd = pd_sat16((9 * (u[1] + u[2]) - u[0] - u[3]) >> 4);
        }
        out[i] = ((pd_clamp(x, -65535, 65535) * m->dry_g) >> 15) + ((wet * m->wet_g) >> 15);
    }
}

const PendelDSP PD_FX_MOSAIC = {
    "Mosaic", sizeof(mosaic_t), mos_mem, PD_MOS_PARAMS, MOS_NAMES,
    mos_init, mos_process, mos_reset, mos_set,
};

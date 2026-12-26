/* SPDX-License-Identifier: GPL-3.0-only */
/* Microcosm on the Pocket AMP: MOSAIC (src/dsp/pd_mosaic.c) and a looper after it, the controls on the home screen. An
 * application in the place of Pendel's (src/app/app.c): the same calls from the board (app.h), the same screen code
 * (src/ui), Pendel's looper module (src/dsp/pd_looper.c; build with PD_LOOPER_SECONDS=6: tests/mc_render.c checks that
 * the two fit the pool).
 *
 *   in -> INPUT GAIN -> MOSAIC (its MIX: the input and the grains) -> LOOPER (LOOP LV) -> MASTER -> out, both channels
 *
 * HOME is twelve cards. The first two rows are the pedal's knobs as it lays them out:
 *     ACTIVITY  SHAPE    FILTER  MIX
 *     TIME      REPEATS  SPACE   LOOP LV          (LOOP LV: the looper's level)
 *     MOSAIC    TEMPO    HOLD    IN GAIN          (MOSAIC: the preset, A B C D)
 *   LEFT / RIGHT   the card         the knob   its value
 *   PUSH           on TEMPO a tap (two set the beat), on HOLD on / off, on MOSAIC the next preset
 *   VOL+           the looper: record, close and play, overdub, play        VOL-   stop; held 2 s: erase
 *   HOME           MENU (MASTER, COLOR, VERSION), and back
 * (In the simulator, sim/microcosm.html: left / right arrows the card, up / down the knob, Enter the push, Space VOL+,
 * Backspace VOL-, Escape HOME.) */
#include "app.h"

#include "pd_dsp.h"
#include "pd_looper.h"
#include "pd_mosaic.h"
#include "ui_icons.h"

#ifndef APP_POOL
#define APP_POOL __attribute__((section(".pool")))
#endif
#define ARENA_BYTES (336u * 1024u)

/* the cards: MOSAIC's values (PD_MOS_*), then the app's own */
enum { C_LOOP = PD_MOS_PARAMS, C_TEMPO, C_HOLD, C_GAIN, NCTL };
typedef struct {
    const char *name;
    uint8_t icon, choices;
    const char *const *labels;
    int32_t def;
} par_t;

static const char *const PRESET_NAMES[PD_MOS_PRESETS] = { "A", "B", "C", "D" };
static const char *const EFFECT_NAMES[PD_MOS_EFFECTS] = { "MOSAIC", "ARP", "INTRPT", "BLOCKS", "GLIDE", "SEQ", "HAZE", "TUNNEL", "STRUM", "PATTERN", "WARP" };
static const char *const SHAPE_NAMES[PD_MOS_SHAPES] = { "FLAT", "RISE", "TRI", "DECAY" };
static const char *const TIME_NAMES[PD_MOS_TIMES] = { "1/4", "1/2", "1X", "2X", "4X", "8X" };
static const char *const OFF_ON[2] = { "OFF", "ON" };
static const par_t PAR[NCTL] = {                           /* in PD_MOS_* order, then C_* */
    { "MOSAIC", IC_PROB, PD_MOS_PRESETS, PRESET_NAMES, 0 }, { "ACTIVITY", IC_RATE, 0, 0, 16384 },
    { "REPEATS", IC_FEEDBACK, 0, 0, 16384 },                { "SHAPE", IC_ENV, PD_MOS_SHAPES, SHAPE_NAMES, 0 },
    { "FILTER", IC_LP, 0, 0, 32767 },                       { "SPACE", IC_ROOM, 0, 0, 9830 },
    { "TIME", IC_TIME, PD_MOS_TIMES, TIME_NAMES, 2 },       { "MIX", IC_MIX, 0, 0, 16384 },
    { "EFFECT", IC_PROB, PD_MOS_EFFECTS, EFFECT_NAMES, 0 },
    { "LOOP LV", IC_LOOP, 0, 0, 24575 },                    { "TEMPO", IC_BEAT, 0, 0, 0 },
    { "HOLD", IC_STOP, 2, OFF_ON, 0 },                      { "IN GAIN", IC_AMP, 0, 0, 0 },
};
/* where each card is: the pedal's two rows of knobs, then the rest */
static const uint8_t CARD[12] = { PD_MOS_ACTIVITY, PD_MOS_SHAPE, PD_MOS_FILTER, PD_MOS_MIX,
                                  PD_MOS_TIME, PD_MOS_REPEATS, PD_MOS_SPACE, C_LOOP,
                                  PD_MOS_PRESET, C_TEMPO, C_HOLD, C_GAIN };
#define NCARD 12u

enum { P_HOME, P_MENU };
enum { M_MASTER, M_COLOR, M_VERSION, M_ROWS };
#define TEMPO_MIN 400u
#define TEMPO_MAX 2400u
#define GAIN_UNIT 4096                                     /* IN GAIN: 1x; up to 8x */
#define RING 1024u
#define REPEAT_MS 400u                                     /* a held LEFT / RIGHT repeats after this, then every 90 ms */
#define CLEAR_MS 2000u                                     /* VOL- held this long erases the loop */

static uint8_t pool[ARENA_BYTES] APP_POOL;
static pd_arena arena;
static pd_node mos, loop;
static int made;                                           /* both fit the arena */
static ui_model_t mdl;
static struct {
    int32_t v[NCTL];                                       /* (C_TEMPO and C_GAIN: see bpm10 and gain) */
    uint8_t page, focus, row, palette;
    uint32_t bpm10;
    int32_t gain, master;
    uint32_t tap_ms, stop_t0;
    uint8_t keys, stop_held;
    uint32_t rep_at;
    int8_t batt;
} st;
static volatile uint32_t clock_s, beat_origin;
static int16_t ring_buf[RING];
static volatile uint32_t ring_w;
static volatile uint16_t peak_in, peak_out;

static char *put_s(char *d, const char *s)
{
    while (*s)
        *d++ = *s++;
    *d = 0;
    return d;
}
static char *put_u(char *d, uint32_t v)
{
    char t[10];
    int n = 0;
    do
        t[n++] = (char)('0' + v % 10u);
    while (v /= 10u);
    while (n)
        *d++ = t[--n];
    *d = 0;
    return d;
}
static uint32_t pct(int32_t v) { return ((uint32_t)v * 100u + 16383u) / 32767u; }

static void tempo_set(uint32_t bpm10)
{
    st.bpm10 = bpm10 < TEMPO_MIN ? TEMPO_MIN : bpm10 > TEMPO_MAX ? TEMPO_MAX : bpm10;
    pd_mosaic_tempo(mos.state, st.bpm10);
}

static void ctl_set(unsigned i, int32_t v)
{
    const par_t *p = &PAR[i];
    if (p->choices) {                                      /* a choice: kept as its index, set as the middle of its range */
        v = v < 0 ? 0 : v >= p->choices ? p->choices - 1 : v;
        st.v[i] = v;
        if (i == C_HOLD)
            pd_mosaic_hold(mos.state, v);
        else
            mos.dsp->set_param(mos.state, i, ((2 * v + 1) * 32768) / (2 * p->choices));
        return;
    }
    st.v[i] = v < 0 ? 0 : v > PD_PARAM_MAX ? PD_PARAM_MAX : v;
    if (i == C_LOOP)
        loop.dsp->set_param(loop.state, PD_LOOP_LEVEL, st.v[i]);
    else if (i < PD_MOS_PARAMS)
        mos.dsp->set_param(mos.state, i, st.v[i]);
}

/* the effect card: every effect's presets as one list (MOSAIC A .. D, ARP A .. D); the push goes round it */
static void effect_step(int dir, int wrap)
{
    int total = PD_MOS_EFFECTS * PD_MOS_PRESETS, i = st.v[PD_MOS_EFFECT] * PD_MOS_PRESETS + st.v[PD_MOS_PRESET] + dir;
    i = wrap ? (i + total) % total : i < 0 ? 0 : i >= total ? total - 1 : i;
    ctl_set(PD_MOS_EFFECT, i / PD_MOS_PRESETS);
    ctl_set(PD_MOS_PRESET, i % PD_MOS_PRESETS);
}

void app_master_step(int dir)
{
    int32_t m = st.master + dir * 1638;                    /* 5% */
    st.master = m < 0 ? 0 : m > 32767 ? 32767 : m;
}

/* the knob (or the simulator's arrows): n steps on what is in focus; fast: bigger ones */
static void adjust(int32_t n, int fast)
{
    unsigned c = CARD[st.focus];
    if (!n)
        return;
    if (st.page == P_MENU) {
        if (st.row == M_MASTER) {
            app_master_step(n > 0 ? 1 : -1);
        } else if (st.row == M_COLOR) {
            st.palette = (uint8_t)((st.palette + ui_palette_count() + (uint32_t)(n > 0 ? 1 : -1)) % ui_palette_count());
            ui_palette(st.palette);
        }
        return;
    }
    if (c == C_TEMPO) {                                    /* whole BPM */
        tempo_set((uint32_t)((int32_t)(st.bpm10 / 10u * 10u) + n * (fast ? 50 : 10)));
    } else if (c == C_GAIN) {
        int32_t g = st.gain + n * (fast ? 512 : 128);
        st.gain = g < 512 ? 512 : g > 8 * GAIN_UNIT ? 8 * GAIN_UNIT : g;
    } else if (c == PD_MOS_PRESET) {
        effect_step(n > 0 ? 1 : -1, 0);
    } else {
        ctl_set(c, st.v[c] + (PAR[c].choices ? (n > 0 ? 1 : -1) : n * (fast ? 1311 : 328)));   /* 1%, 4% */
    }
}

void app_knob(int32_t detents, uint32_t now_ms)
{
    static uint32_t last;
    int fast = now_ms - last < 40u || detents > 2 || detents < -2;   /* a quick turn */
    last = now_ms;
    adjust(detents, fast);
}

static void move(int dir)
{
    if (st.page == P_HOME)
        st.focus = (uint8_t)((st.focus + NCARD + (unsigned)dir) % NCARD);
    else
        st.row = (uint8_t)((st.row + M_ROWS + (unsigned)dir) % M_ROWS);
}

void app_keys(uint8_t down, uint32_t now_ms)
{
    uint8_t hit = (uint8_t)(down & ~st.keys), up = (uint8_t)(st.keys & ~down), nav = APP_K_UP | APP_K_DN | APP_K_L | APP_K_R;
    st.keys = down;
    if (hit & nav) {
        st.rep_at = now_ms + REPEAT_MS;
    } else if ((down & nav) && (int32_t)(now_ms - st.rep_at) >= 0) {   /* held: it repeats */
        hit |= (uint8_t)(down & nav);
        st.rep_at = now_ms + 90u;
    }
    if (hit & APP_K_UP)
        move(-1);
    if (hit & APP_K_DN)
        move(1);
    if (hit & APP_K_L)
        adjust(-1, 0);
    if (hit & APP_K_R)
        adjust(1, 0);
    if (hit & APP_K_HOME)
        st.page = st.page == P_HOME ? P_MENU : P_HOME;
    if ((hit & APP_K_SEL) && st.page == P_HOME) {
        unsigned c = CARD[st.focus];
        if (c == C_TEMPO) {                                /* a tap: two within 2 s set the beat (30 BPM and faster) */
            uint32_t dt = now_ms - st.tap_ms;
            if (st.tap_ms && dt >= 250u && dt <= 2000u)
                tempo_set(600000u / dt);
            st.tap_ms = now_ms ? now_ms : 1u;
            beat_origin = clock_s;
        } else if (c == C_HOLD) {
            ctl_set(C_HOLD, !st.v[C_HOLD]);
        } else if (c == PD_MOS_PRESET) {
            effect_step(1, 1);
        }
    }
    /* the looper, as Pendel's tape: VOL+ on the press (record, close, overdub, play); VOL- stops a sounding loop at
     * once, held 2 s it erases, and a tap on a stopped loop plays it from the top */
    if (hit & APP_K_LOOP)
        pd_looper_press(loop.state);
    if (hit & APP_K_STOP) {
        int ls = pd_looper_state(loop.state);
        st.stop_t0 = now_ms;
        st.stop_held = 0;
        if (ls == PD_LOOP_RECORD || ls == PD_LOOP_PLAY || ls == PD_LOOP_OVERDUB) {
            pd_looper_stop(loop.state);
            st.stop_held = 2;                              /* (this press stopped it: its release does not play it) */
        }
    }
    if ((down & APP_K_STOP) && st.stop_held != 1 && now_ms - st.stop_t0 >= CLEAR_MS) {
        st.stop_held = 1;
        pd_looper_clear(loop.state);
    }
    if ((up & APP_K_STOP) && !st.stop_held && pd_looper_state(loop.state) == PD_LOOP_STOP)
        pd_looper_press(loop.state);
}

/* MIDI over USB, as the pedal's: its CC numbers, its program numbers (4 an effect, A .. D), MIDI clock for the tempo.
 *   CC 5 subdivision (0 .. 5)   6 Activity   7 Shape   8 Filter   9 Mix   10 Time   11 Repeats   12 Space
 *   CC 13 Loop Level   48 Hold (64 and up: on)   93 tap tempo
 *   Program: ARP 0 .. 3, MOSAIC 20 .. 23, HAZE 24 .. 27, TUNNEL 28 .. 31, STRUM 32 .. 35 (the others are not here yet)
 *   Clock (F8, 24 a beat): the tempo, to the whole BPM, once a beat; Start and Continue put the beat light on it */
void app_midi(uint8_t status, uint8_t d1, uint8_t d2)
{
    static const int8_t PC_FX[11] = { PD_MOS_FX_ARP, PD_MOS_FX_INTERRUPT, PD_MOS_FX_BLOCKS, PD_MOS_FX_GLIDE, PD_MOS_FX_SEQ, PD_MOS_FX_MOSAIC, PD_MOS_FX_HAZE, PD_MOS_FX_TUNNEL,
                                      PD_MOS_FX_STRUM, PD_MOS_FX_PATTERN, PD_MOS_FX_WARP };
    static uint32_t clk_t0, clk_last, clk_n, tap_s;
    int32_t v = (int32_t)d2 * 32767 / 127;
    if (status == 0xF8u) {
        if (clock_s - clk_last > PD_FS / 2u)               /* the clock had stopped */
            clk_n = 0;
        clk_last = clock_s;
        if (!clk_n)
            clk_t0 = clock_s;
        if (++clk_n > 24u) {
            uint32_t dt = clock_s - clk_t0;
            if (dt >= PD_FS / 4u && dt <= PD_FS * 3u / 2u) {
                uint32_t bpm10 = (PD_FS * 600u / dt + 5u) / 10u * 10u;
                if (bpm10 != st.bpm10)
                    tempo_set(bpm10);
            }
            clk_t0 = beat_origin = clock_s;
            clk_n = 1;
        }
        return;
    }
    if (status == 0xFAu || status == 0xFBu) {
        clk_n = 0;
        beat_origin = clock_s;
        return;
    }
    if ((status & 0xF0u) == 0xC0u) {
        if (d1 < 44u && PC_FX[d1 / 4u] >= 0) {
            ctl_set(PD_MOS_EFFECT, PC_FX[d1 / 4u]);
            ctl_set(PD_MOS_PRESET, d1 % 4u);
        }
        return;
    }
    if ((status & 0xF0u) != 0xB0u)
        return;
    switch (d1) {
    case 5: ctl_set(PD_MOS_TIME, d2 < PD_MOS_TIMES ? d2 : PD_MOS_TIMES - 1); break;
    case 6: ctl_set(PD_MOS_ACTIVITY, v); break;
    case 7: ctl_set(PD_MOS_SHAPE, d2 * PD_MOS_SHAPES / 128); break;
    case 8: ctl_set(PD_MOS_FILTER, v); break;
    case 9: ctl_set(PD_MOS_MIX, v); break;
    case 10: ctl_set(PD_MOS_TIME, d2 * PD_MOS_TIMES / 128); break;
    case 11: ctl_set(PD_MOS_REPEATS, v); break;
    case 12: ctl_set(PD_MOS_SPACE, v); break;
    case 13: ctl_set(C_LOOP, v); break;
    case 48: ctl_set(C_HOLD, d2 >= 64u); break;
    case 93: {
        uint32_t dt = clock_s - tap_s;
        if (tap_s && dt >= PD_FS / 4u && dt <= PD_FS * 2u)
            tempo_set(PD_FS * 600u / dt);
        tap_s = clock_s ? clock_s : 1u;
        beat_origin = clock_s;
        break;
    }
    default: break;
    }
}

void app_power(int32_t level, int usb) { st.batt = (int8_t)(usb ? 4 : level < 0 ? -1 : level > 3 ? 3 : level); }

/* -------------------------------------------------------------- audio --- */

void app_audio(const int16_t *in, int16_t *out, unsigned frames)
{
    uint32_t pi = 0, po = 0;
    while (frames) {
        unsigned n = frames < PD_BLOCK ? frames : PD_BLOCK;
        pd_sample a[PD_BLOCK];
        int32_t g = st.gain, m = st.master;
        for (unsigned i = 0; i < n; i++) {
            int32_t x = in ? pd_sat16((in[i] * g) >> 12) : 0;
            uint32_t ax = (uint32_t)(x < 0 ? -x : x);
            a[i] = x;
            if (ax > pi)
                pi = ax;
        }
        mos.dsp->process(mos.state, a, a, n);
        loop.dsp->process(loop.state, a, a, n);
        for (unsigned i = 0; i < n; i++) {
            int32_t y = pd_sat16((pd_clamp(a[i], -65535, 65535) * (m >> 2)) >> 13);
            uint32_t ay = (uint32_t)(y < 0 ? -y : y);
            out[2 * i] = out[2 * i + 1] = (int16_t)y;
            ring_buf[(ring_w + i) & (RING - 1u)] = (int16_t)y;
            if (ay > po)
                po = ay;
        }
        ring_w += n;
        clock_s += n;
        if (in)
            in += n;
        out += 2 * n;
        frames -= n;
    }
    if (pi > peak_in)
        peak_in = (uint16_t)(pi > 32767u ? 32767u : pi);
    if (po > peak_out)
        peak_out = (uint16_t)(po > 32767u ? 32767u : po);
}

/* -------------------------------------------------------------- model --- */

static void fill_scope(void)
{
    uint32_t end = ring_w, start = end - RING + 2u * UI_SCOPE * 2u, t, i;
    for (t = end - 2u * UI_SCOPE * 2u; t > start; t--)     /* the latest rising zero crossing with a window after it */
        if (ring_buf[(t - 1u) & (RING - 1u)] < 0 && ring_buf[t & (RING - 1u)] >= 0)
            break;
    if (t <= start)
        t = end - 2u * UI_SCOPE * 2u;
    for (i = 0; i < UI_SCOPE; i++) {
        int32_t v = ring_buf[(t + i * 4u) & (RING - 1u)] >> 8;
        mdl.scope[i] = (int8_t)(v > 127 ? 127 : v < -127 ? -127 : v);
    }
}

static void hints(uint8_t k0, const char *a0, uint8_t k1, const char *a1, uint8_t k2, const char *a2)
{
    mdl.hint_key[0] = k0;
    mdl.hint_act[0] = a0;
    mdl.hint_key[1] = k1;
    mdl.hint_act[1] = a1;
    mdl.hint_key[2] = k2;
    mdl.hint_act[2] = a2;
    mdl.nhints = 3;
}

static void menu_row(unsigned r, const char *label, uint8_t icon, int32_t bar)
{
    ui_row_t *w = &mdl.rows[r];
    w->label = label;
    w->value[0] = 0;
    w->bar = bar;
    w->dim = 0;
    w->icon = (uint8_t)(icon + 1u);
    w->vicon = 0;
    w->kind = UI_ROW_VALUE;
}

/* a / b as 0 .. 65535 for a <= b, in 32 bits */
static uint32_t frac16(uint32_t a, uint32_t b)
{
    unsigned s = 0;
    if (!b)
        return 0;
    while ((b >> s) > 0xFFFFu)
        s++;
    a >>= s;
    b >>= s;
    return a >= b ? 65535u : (a << 16) / b;
}

static void fill_loop(void)
{
    uint32_t len, pos, cap, span, b;
    const uint8_t *pk = pd_looper_peek(loop.state, &len, &pos, &cap);
    int ls = pd_looper_state(loop.state);
    mdl.loop_state = (uint8_t)ls;
    mdl.loop_len_ms = (ls == PD_LOOP_RECORD ? pos : len) / (PD_FS / 1000u);
    mdl.loop_cap_ms = cap / (PD_FS / 1000u);
    mdl.loop_level = (uint16_t)st.v[C_LOOP];
    span = ls == PD_LOOP_RECORD ? cap : len;               /* recording: the strip is the room, filling up */
    mdl.loop_pos = (uint16_t)frac16(pos, span);
    mdl.wave_n = ls == PD_LOOP_EMPTY || !span ? 0 : (uint16_t)(len * UI_WAVE / span);
    for (b = 0; b < mdl.wave_n; b++) {                     /* the blocks' peaks under each bin */
        uint32_t a = b * span / UI_WAVE / PD_LOOPER_BLOCK, j, m = 0;
        uint32_t e = ((b + 1u) * span / UI_WAVE + PD_LOOPER_BLOCK - 1u) / PD_LOOPER_BLOCK;
        if (e > (len + PD_LOOPER_BLOCK - 1u) / PD_LOOPER_BLOCK)
            e = (len + PD_LOOPER_BLOCK - 1u) / PD_LOOPER_BLOCK;
        for (j = a; j < e; j++)
            if (pk[j] > m)
                m = pk[j];
        mdl.wave[b] = (uint8_t)m;
    }
}

static void fill_card(unsigned i)
{
    unsigned c = CARD[i];
    const par_t *p = &PAR[c];
    char *d = mdl.card_value[i];
    mdl.card_label[i] = c == PD_MOS_PRESET ? EFFECT_NAMES[st.v[PD_MOS_EFFECT]] : p->name;
    mdl.card_icon[i] = (uint8_t)(p->icon + 1u);
    mdl.card_dim[i] = 0;
    mdl.card_bar[i] = -1;
    if (c == C_TEMPO) {
        put_u(d, (st.bpm10 + 5u) / 10u);
    } else if (c == C_GAIN) {
        d = put_u(d, (uint32_t)st.gain / GAIN_UNIT);
        *d++ = '.';
        *d++ = (char)('0' + (uint32_t)st.gain % GAIN_UNIT * 10u / GAIN_UNIT);
        put_s(d, "X");
        mdl.card_bar[i] = st.gain > 2 * GAIN_UNIT ? 32767 : st.gain * 4 - 1;   /* the gauge: up to 2x */
    } else if (p->choices) {
        put_s(d, p->labels[st.v[c]]);
    } else {
        put_s(put_u(d, pct(st.v[c])), "%");
        mdl.card_bar[i] = st.v[c];
    }
}

void app_frame(uint32_t now)
{
    static const char *const NEXT[] = { "REC", "PLAY", "DUB", "PLAY", "PLAY" };   /* what VOL+ does next, by state */
    uint32_t beat_len = PD_FS * 600u / st.bpm10, pos = (clock_s - beat_origin) % (beat_len * 4u);
    (void)now;
    fill_scope();
    fill_loop();
    mdl.in_level = peak_in > mdl.in_level ? peak_in : (uint16_t)(mdl.in_level - (mdl.in_level >> 3));
    mdl.out_level = peak_out > mdl.out_level ? peak_out : (uint16_t)(mdl.out_level - (mdl.out_level >> 3));
    peak_in = peak_out = 0;
    mdl.master = (uint16_t)st.master;
    mdl.bpm10 = (uint16_t)st.bpm10;
    mdl.beats = 4;
    mdl.beat = (uint8_t)(pos / beat_len);
    mdl.beat_frac = (uint8_t)(pos % beat_len * 255u / beat_len);
    mdl.batt = st.batt < 0 ? 0xFFu : (uint8_t)st.batt;
    mdl.palette = st.palette;
    mdl.source = UI_SRC_INPUT;
    mdl.hold_to = 0;
    if ((st.keys & APP_K_STOP) && st.stop_held != 1 && mdl.loop_state != UI_LOOP_EMPTY && st.stop_t0) {
        uint32_t held = now - st.stop_t0;                  /* VOL- held: the header counts down to the erase */
        if (held > 300u && held < CLEAR_MS) {
            mdl.hold_to = "ERASE";
            mdl.hold_left = (uint8_t)((CLEAR_MS - held + 999u) / 1000u);
            mdl.hold_frac = (uint8_t)(held * 255u / CLEAR_MS);
        }
    }
    mdl.menu_open = 0;
    mdl.graph = UI_G_NONE;
    mdl.head_slot = 0;
    if (st.page == P_HOME) {
        mdl.page = UI_PAGE_GRID;
        mdl.focus = st.focus;
        mdl.title = 0;
        mdl.title_icon = 0;
        mdl.nrows = 0;
        for (unsigned i = 0; i < NCARD; i++)
            fill_card(i);
        hints(UI_KEY_UPDN, "CARD", UI_KEY_LOOP, NEXT[mdl.loop_state % 5u], UI_KEY_STOP, "STOP");
    } else {
        mdl.page = UI_PAGE_LIST;
        mdl.focus = st.row;
        mdl.title = "MENU";
        mdl.title_icon = IC_MENU + 1u;
        mdl.nrows = M_ROWS;
        menu_row(M_MASTER, "MASTER", IC_SPEAKER, st.master);
        put_s(put_u(mdl.rows[M_MASTER].value, pct(st.master)), "%");
        menu_row(M_COLOR, "COLOR", IC_COLOR, -1);
        put_s(mdl.rows[M_COLOR].value, ui_palette_name(st.palette));
        mdl.rows[M_COLOR].kind = UI_ROW_COLOR;
        menu_row(M_VERSION, "VERSION", IC_INFO, -1);
        put_s(mdl.rows[M_VERSION].value, PENDEL_VERSION);
        hints(UI_KEY_HOME, "BACK", UI_KEY_UPDN, "ROW", UI_KEY_LR, "VALUE");
    }
    ui_draw(&mdl);
}

const ui_model_t *app_model(void) { return &mdl; }

void app_init(uint32_t palette)
{
    uint8_t *z = (uint8_t *)&st;
    for (unsigned i = 0; i < sizeof st; i++)
        z[i] = 0;
    z = (uint8_t *)&mdl;
    for (unsigned i = 0; i < sizeof mdl; i++)
        z[i] = 0;
    clock_s = beat_origin = ring_w = 0;
    peak_in = peak_out = 0;
    pd_arena_init(&arena, pool, sizeof pool);
    made = !pd_node_make(&loop, &arena, &PD_LOOPER, PD_FS) && !pd_node_make(&mos, &arena, &PD_FX_MOSAIC, PD_FS);
    st.bpm10 = 1200;
    for (unsigned i = 0; i < NCTL; i++)
        ctl_set(i, PAR[i].def);
    st.gain = GAIN_UNIT;
    st.master = 26214;
    st.batt = -1;
    tempo_set(1200);
    st.palette = (uint8_t)(palette % ui_palette_count());
    mdl.batt = 0xFF;
    ui_init(palette);
}

/* for the host's checks: the arena's use, and whether the looper and MOSAIC were both made */
unsigned app_arena_used(void) { return made ? (unsigned)arena.used : 0; }

/* SPDX-License-Identifier: GPL-3.0-only */
/* The Microcosm application (src/app/microcosm.c) on the host: a scripted session (buttons, the knob, plucked notes at
 * the input), its screens written as PPM, and what the session must show.   mc_render OUT_DIR */
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "app.h"
#include "pd_dsp.h"

unsigned app_arena_used(void);

static uint16_t fb[240 * 240];
void lcd_blit(uint32_t x, uint32_t y, uint32_t w, uint32_t h, const uint16_t *px)
{
    for (uint32_t r = 0; r < h && y + r < 240; r++)
        for (uint32_t c = 0; c < w && x + c < 240; c++) {
            uint16_t v = px[r * w + c];
            fb[(y + r) * 240 + x + c] = (uint16_t)(v >> 8 | v << 8);   /* the panel's byte order back */
        }
}
void lcd_sync(void) {}

static int fails, checks;
#define EXPECT(cond, ...)                          \
    do {                                           \
        checks++;                                  \
        if (!(cond)) {                             \
            fails++;                               \
            printf("  FAIL line %d: ", __LINE__);  \
            printf(__VA_ARGS__);                   \
            printf("\n");                          \
        }                                          \
    } while (0)

static const char *outdir;
static uint32_t now;
static uint8_t keys;
static int16_t line[1024];
static unsigned lp, period;
static int32_t out_peak;

static void pluck(unsigned per, uint32_t seed)       /* a plucked string (Karplus-Strong) at the input */
{
    period = per;
    lp = 0;
    for (unsigned i = 0; i < per; i++) {
        seed = seed * 1664525u + 1013904223u;
        line[i] = (int16_t)(((int32_t)(seed >> 16) - 32768) / 3);
    }
}

static void run(uint32_t ms)                         /* 10 ms of audio and a button poll; a frame every 30 ms */
{
    int16_t in[441], out[882];
    for (uint32_t t = 0; t < ms; t += 10) {
        for (unsigned i = 0; i < 441; i++) {
            int32_t v = 0;
            if (period) {
                unsigned nx = lp + 1 == period ? 0 : lp + 1;
                v = line[lp];
                line[lp] = (int16_t)(((int32_t)line[lp] + line[nx]) * 498 / 1000);
                lp = nx;
            }
            in[i] = (int16_t)v;
        }
        app_audio(in, out, 441);
        for (unsigned i = 0; i < 882; i++) {
            int32_t a = out[i] < 0 ? -out[i] : out[i];
            if (a > out_peak)
                out_peak = a;
        }
        now += 10;
        app_keys(keys, now);
        if (now % 30u == 0)
            app_frame(now);
    }
    app_frame(now);
}
static void press(uint8_t k, uint32_t ms)
{
    keys |= k;
    run(ms);
    keys &= (uint8_t)~k;
    run(40);
}
static void tap(uint8_t k) { press(k, 60); }
static void knob(int32_t n)                          /* n detents, one at a time (a slow turn: 1% a detent) */
{
    for (int32_t i = 0; i < (n < 0 ? -n : n); i++) {
        app_knob(n < 0 ? -1 : 1, now);
        run(60);
    }
}
static void notes(unsigned n)                        /* a note every half second */
{
    static const unsigned PER[4] = { 225, 178, 150, 112 };
    for (unsigned i = 0; i < n; i++) {
        pluck(PER[i % 4], 7u + i);
        run(500);
    }
    period = 0;
}

static void shot(const char *name)
{
    char path[512];
    FILE *f;
    snprintf(path, sizeof path, "%s/mc_%s.ppm", outdir, name);
    f = fopen(path, "wb");
    if (!f)
        return;
    fprintf(f, "P6\n240 240\n255\n");
    for (unsigned i = 0; i < 240 * 240; i++) {
        uint16_t v = fb[i];
        uint8_t rgb[3] = { (uint8_t)((v >> 11) * 255 / 31), (uint8_t)(((v >> 5) & 63) * 255 / 63), (uint8_t)((v & 31) * 255 / 31) };
        fwrite(rgb, 1, 3, f);
    }
    fclose(f);
}

static const char *card(unsigned i) { return app_model()->card_value[i]; }

int main(int argc, char **argv)
{
    const ui_model_t *m;
    if (argc < 2) {
        printf("usage: mc_render OUT_DIR\n");
        return 2;
    }
    outdir = argv[1];
    app_init(0);
    m = app_model();
    printf("Microcosm: %u B of the %u B arena (a %u s looper and the effects)\n", app_arena_used(), 336u * 1024u, (unsigned)PD_LOOPER_SECONDS);
    EXPECT(app_arena_used() > 0, "the looper and MOSAIC do not fit the arena");
    app_power(3, 0);
    run(200);
    shot("01_home");
    EXPECT(m->page == UI_PAGE_GRID && m->focus == 0, "not HOME");
    EXPECT(!strcmp(m->card_label[0], "ACTIVITY") && !strcmp(m->card_label[7], "LOOP LV") && !strcmp(m->card_label[8], "MOSAIC"),
           "the cards are not the pedal's");
    EXPECT(!strcmp(card(8), "A") && !strcmp(card(9), "120"), "MOSAIC %s TEMPO %s", card(8), card(9));

    /* playing: grains come back after the notes stop */
    notes(8);
    shot("02_playing");
    out_peak = 0;
    run(1500);
    EXPECT(out_peak > 300, "no grains after the notes (peak %d)", out_peak);

    /* the knob on ACTIVITY; RIGHT to SHAPE, the knob picks RISE */
    knob(10);
    EXPECT(!strcmp(card(0), "60%"), "ACTIVITY %s", card(0));
    tap(APP_K_DN);
    knob(1);
    EXPECT(m->focus == 1 && !strcmp(card(1), "RISE"), "SHAPE %s", card(1));
    shot("03_shape");

    /* MOSAIC: the knob to C, the push to D */
    for (int i = 0; i < 7; i++)
        tap(APP_K_DN);
    knob(1), knob(1);
    EXPECT(m->focus == 8 && !strcmp(card(8), "C"), "MOSAIC %s", card(8));
    tap(APP_K_SEL);
    EXPECT(!strcmp(card(8), "D"), "MOSAIC %s after the push", card(8));
    shot("04_mosaic_d");

    /* the same card goes on to ARP: the push to ARP A, the knob to ARP C and back to MOSAIC D; then MOSAIC D again */
    tap(APP_K_SEL);
    EXPECT(!strcmp(m->card_label[8], "ARP") && !strcmp(card(8), "A"), "after MOSAIC D: %s %s", m->card_label[8], card(8));
    knob(1), knob(1);
    EXPECT(!strcmp(m->card_label[8], "ARP") && !strcmp(card(8), "C"), "the knob in ARP: %s %s", m->card_label[8], card(8));
    shot("04b_arp_c");
    knob(-1), knob(-1), knob(-1);
    EXPECT(!strcmp(m->card_label[8], "MOSAIC") && !strcmp(card(8), "D"), "back to MOSAIC: %s %s", m->card_label[8], card(8));

    /* TEMPO: the knob, then two taps 0.6 s apart: 100 BPM */
    tap(APP_K_DN);
    knob(-5);
    EXPECT(m->focus == 9 && !strcmp(card(9), "115"), "TEMPO %s", card(9));
    tap(APP_K_SEL);
    run(500);
    tap(APP_K_SEL);
    EXPECT(!strcmp(card(9), "100"), "TEMPO %s after two taps", card(9));
    shot("05_tempo");

    /* HOLD: on with the push; the grains go on through 4 s of silence */
    tap(APP_K_DN);
    notes(4);
    tap(APP_K_SEL);
    EXPECT(m->focus == 10 && !strcmp(card(10), "ON"), "HOLD %s", card(10));
    run(3000);
    out_peak = 0;
    run(1000);
    EXPECT(out_peak > 300, "held, the grains stopped (peak %d)", out_peak);
    shot("06_hold");
    tap(APP_K_SEL);
    EXPECT(!strcmp(card(10), "OFF"), "HOLD %s", card(10));

    /* the looper: VOL+ records 2 s of notes, VOL+ closes it and it plays; LOOP LVL; VOL- stops; held, it erases */
    tap(APP_K_LOOP);
    notes(2);
    shot("07_loop_rec");
    EXPECT(m->loop_state == UI_LOOP_REC, "not recording (%u)", m->loop_state);
    notes(2);
    tap(APP_K_LOOP);
    run(700);
    EXPECT(m->loop_state == UI_LOOP_PLAY && m->loop_len_ms > 1900 && m->loop_len_ms < 2300, "the loop: state %u, %u ms",
           m->loop_state, (unsigned)m->loop_len_ms);
    shot("08_loop_play");
    tap(APP_K_UP), tap(APP_K_UP), tap(APP_K_UP);
    knob(-10);
    EXPECT(m->focus == 7 && !strcmp(card(7), "65%") && m->loop_level < 22000, "LOOP LV %s", card(7));
    tap(APP_K_STOP);
    EXPECT(m->loop_state == UI_LOOP_STOP, "not stopped (%u)", m->loop_state);
    tap(APP_K_STOP);
    EXPECT(m->loop_state == UI_LOOP_PLAY, "a tap does not play it again (%u)", m->loop_state);
    keys |= APP_K_STOP;
    run(1000);
    shot("09_loop_erase");
    run(1300);
    keys &= (uint8_t)~APP_K_STOP;
    run(100);
    EXPECT(m->loop_state == UI_LOOP_EMPTY, "held, the loop is not erased (%u)", m->loop_state);

    /* MENU */
    tap(APP_K_HOME);
    EXPECT(m->page == UI_PAGE_LIST && m->nrows == 3, "not MENU");
    shot("10_menu");
    tap(APP_K_HOME);
    EXPECT(m->page == UI_PAGE_GRID, "not back HOME");

    /* MIDI: the pedal's CC and program numbers; 25 clocks 0.4 s a beat apart: 150 BPM */
    app_midi(0xB0, 6, 127);
    app_midi(0xB0, 7, 127);
    app_midi(0xB0, 5, 4);
    app_midi(0xC0, 26, 0);
    run(40);
    EXPECT(!strcmp(card(0), "100%") && !strcmp(card(1), "DECAY") && !strcmp(card(4), "4X"), "MIDI CC: %s %s %s", card(0), card(1), card(4));
    EXPECT(!strcmp(m->card_label[8], "HAZE") && !strcmp(card(8), "C"), "MIDI program 26: %s %s", m->card_label[8], card(8));
    app_midi(0xC0, 33, 0);
    for (int i = 0; i < 49; i++) {
        app_midi(0xF8, 0, 0);
        run(i % 3 == 2 ? 20 : 10);                         /* 40 ms / 3 a clock: 0.32 s a beat .. */
    }
    run(40);
    EXPECT(!strcmp(m->card_label[8], "STRUM") && !strcmp(card(8), "B"), "MIDI program 33: %s %s", m->card_label[8], card(8));
    EXPECT(!strcmp(card(9), "188") || !strcmp(card(9), "187"), "MIDI clock: TEMPO %s", card(9));
    shot("11_midi");

    /* the effects after ARP in the pedal's order: programs 6 (INTERRUPT C), 9 (BLOCKS B), 14 (GLIDE C), 19 (SEQ D),
     * 37 (PATTERN B), 42 (WARP C); then back */
    {
        static const struct { uint8_t pc; const char *fx, *preset; } PCS[6] = { { 6, "INTRPT", "C" }, { 9, "BLOCKS", "B" },
            { 14, "GLIDE", "C" }, { 19, "SEQ", "D" }, { 37, "PATTERN", "B" }, { 42, "WARP", "C" } };
        for (int i = 0; i < 6; i++) {
            app_midi(0xC0, PCS[i].pc, 0);
            run(40);
            EXPECT(!strcmp(m->card_label[8], PCS[i].fx) && !strcmp(card(8), PCS[i].preset), "MIDI program %u: %s %s", PCS[i].pc,
                   m->card_label[8], card(8));
            if (i == 0)
                shot("11b_interrupt");
        }
        app_midi(0xC0, 33, 0);
        run(40);
    }

    printf("%d of %d session checks failed\n", fails, checks);
    return fails != 0;
}

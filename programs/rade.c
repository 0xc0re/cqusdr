/* RADE as a program of its own: the upper side of a shortwave receiver at 8 kHz
   in, as pairs of 16-bit numbers, and speech and call signs out, in the blocks
   that digital-voice.py describes.

   Uses librade and the text decoder of the FreeDV project, both under the BSD
   license. tools/rade.sh builds it. It listens for the second version of RADE,
   which FreeDV 3 sends, on the upper side everywhere, and for the first, which
   older ones sent on the lower side below 10 MHz, 3 kHz higher, so that both fill
   the same place on the band. The first is therefore read mirrored, too. */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "rade_api.h"
#include "rade_internal.h"
#include "rade_speech.h"
#include "rade_text.h"

enum { PART = 160, RATE = 8000, WAYS = 3 };

struct receiver {
    struct rade *rade;
    rade_speech_dec *voice;
    rade_text_t text; /* only the second version has it */
    RADE_COMP *in;
    float *features, *end;
    int held, talking, mirrored;
    long since; /* samples it has been talking for */
};

static int put(char kind, const void *data, size_t size) {
    unsigned char head[3] = {(unsigned char)kind, size & 255, size >> 8 & 255};
    return fwrite(head, sizeof head, 1, stdout) == 1 && fwrite(data, size, 1, stdout) == 1;
}

/* Only digits, capital letters and strokes can be in it. */
static void tell(rade_text_t text, const char *call, int length, void *state) {
    char said[80];
    int size = snprintf(said, sizeof said, "{\"callsign\":\"%.*s\"}", length, call);
    (void)text, (void)state;
    if (length > 0 && size < (int)sizeof said) put('t', said, size);
}

static int start(struct receiver *r, int flags, int mirrored) {
    memset(r, 0, sizeof *r);
    r->mirrored = mirrored;
    r->rade = rade_open((char *)"", flags | RADE_VERBOSE_0);
    if (!r->rade) return 0;
    r->voice = rade_speech_dec_open();
    r->in = calloc(rade_nin_max(r->rade), sizeof *r->in);
    r->features = calloc(rade_n_features_in_out(r->rade), sizeof *r->features);
    r->end = calloc(rade_n_eoo_bits(r->rade) + 1, sizeof *r->end);
    if (flags & RADE_MODE_V2) {
        r->text = rade_text_create();
        if (!r->text) return 0;
        rade_text_enable_stats_output(r->text, 0);
        /* A weak call sign has to come twice, or noise would make some up. */
        rade_text_enable_rx_combine_confirm(r->text, 1);
        rade_text_set_rx_callback(r->text, tell, NULL);
    }
    return r->voice && r->in && r->features && r->end;
}

static int speak(struct receiver *r, const float *features) {
    float now[RADE_SPEECH_FRAME_SAMPLES];
    int16_t out[RADE_SPEECH_FRAME_SAMPLES];
    rade_speech_dec_frame(r->voice, features, now);
    /* Also turns what is no number into silence. */
    for (int i = 0; i < RADE_SPEECH_FRAME_SAMPLES; i++)
        out[i] = now[i] > -1 && now[i] < 1 ? (int16_t)lrintf(now[i] * 32767) : now[i] >= 1 ? 32767 : now[i] <= -1 ? -32767 : 0;
    return put('a', out, sizeof out);
}

/* `quiet` while it isn't the one listened to. Returns 0 when nobody listens any more. */
static int hear(struct receiver *r, const RADE_COMP *signal, int n, int quiet) {
    for (int i = 0; i < n; i++) {
        r->in[r->held++] = signal[i];
        if (r->held < rade_nin(r->rade)) continue;
        r->held = 0;
        int ended = 0, count = rade_rx(r->rade, r->features, &ended, r->end, r->in), talked = r->talking;
        r->talking = rade_sync(r->rade) != 0;
        r->since = r->talking ? r->since + rade_nin(r->rade) : 0;
        if (r->text && talked && !r->talking) rade_text_rx_reset(r->text);
        if (quiet) continue;
        if (r->text && count > 0) rade_text_rx_symbol(r->text, rade_rx_get_data_symbol(r->rade));
        for (int at = 0; at + RADE_SPEECH_NB_FEATURES <= count; at += RADE_SPEECH_NB_FEATURES)
            if (!speak(r, r->features + at)) return 0;
    }
    return 1;
}

/* Which one to listen to. The first is the second version, which never takes the other
   for its own. The others do that for up to a second, and would speak nonsense. */
static int choose(const struct receiver *ways, int speaker) {
    if (ways[0].talking) return 0;
    if (speaker > 0 && ways[speaker].talking) return speaker;
    for (int w = 1; w < WAYS; w++)
        if (ways[w].since > RATE) return w;
    return -1;
}

int main(void) {
    static struct receiver ways[WAYS];
    int16_t sound[PART][2];
    RADE_COMP signal[2][PART], turn[8];
    int speaker = -1, step = 0;
    /* 3000 Hz: what was at 1000 gets to 2000 and the middle stays. */
    for (int i = 0; i < 8; i++) turn[i] = (RADE_COMP){(float)cos(2 * M_PI * i * 3 / 8), (float)sin(2 * M_PI * i * 3 / 8)};
    rade_initialize();
    for (int w = 0; w < WAYS; w++) {
        if (start(&ways[w], w ? 0 : RADE_MODE_V2, w == 2)) continue;
        fputs("RADE did not start\n", stderr);
        return 1;
    }
    while (fread(sound, sizeof sound, 1, stdin) == 1) {
        for (int i = 0; i < PART; i++, step = (step + 1) & 7) {
            float a = sound[i][0] / RADE_INT16_SCALE, b = sound[i][1] / RADE_INT16_SCALE;
            RADE_COMP t = turn[step];
            signal[0][i] = (RADE_COMP){a, b};
            signal[1][i] = (RADE_COMP){a * t.real + b * t.imag, a * t.imag - b * t.real};
        }
        for (int w = 0; w < WAYS; w++)
            if (!hear(&ways[w], signal[ways[w].mirrored], PART, speaker != w)) return 0;
        speaker = choose(ways, speaker);
        fflush(stdout);
    }
    return 0;
}

/* RADE as a program of its own: 16-bit sound of a shortwave receiver at 8 kHz
   in, speech at 8 kHz out.

   Uses librade by the FreeDV project, under the BSD license. tools/rade.sh
   builds it. It listens for both versions of RADE and speaks whichever is there. */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "rade_api.h"
#include "rade_speech.h"

enum { TAPS = 31, PART = 160 };

struct receiver {
    struct rade *rade;
    rade_speech_dec *voice;
    RADE_COMP *in;
    float *features, *end;
    int held, talking;
    float past[TAPS - 1 + RADE_SPEECH_FRAME_SAMPLES];
};

static float low_pass[TAPS];

/* Halves the rate: everything above 4 kHz has to go first. */
static void make_low_pass(void) {
    float sum = 0;
    for (int n = 0; n < TAPS; n++) {
        double t = n - (TAPS - 1) / 2, x = M_PI * t * 0.45;
        double sinc = t == 0 ? 1 : sin(x) / x;
        low_pass[n] = (float)(sinc * (0.54 - 0.46 * cos(2 * M_PI * n / (TAPS - 1))));
        sum += low_pass[n];
    }
    for (int n = 0; n < TAPS; n++) low_pass[n] /= sum;
}

static int start(struct receiver *r, int flags) {
    memset(r, 0, sizeof *r);
    r->rade = rade_open((char *)"", flags | RADE_VERBOSE_0);
    if (!r->rade) return 0;
    r->voice = rade_speech_dec_open();
    r->in = calloc(rade_nin_max(r->rade), sizeof *r->in);
    r->features = calloc(rade_n_features_in_out(r->rade), sizeof *r->features);
    r->end = calloc(rade_n_eoo_bits(r->rade) + 1, sizeof *r->end);
    return r->voice && r->in && r->features && r->end;
}

static int speak(struct receiver *r, const float *features) {
    float *now = r->past + TAPS - 1;
    int16_t out[RADE_SPEECH_FRAME_SAMPLES / 2];
    rade_speech_dec_frame(r->voice, features, now);
    for (int i = 0; i < RADE_SPEECH_FRAME_SAMPLES / 2; i++) {
        float sum = 0;
        for (int k = 0; k < TAPS; k++) sum += low_pass[k] * r->past[2 * i + k];
        /* Also turns what is no number into silence. */
        out[i] = sum > -1 && sum < 1 ? (int16_t)lrintf(sum * 32767) : sum >= 1 ? 32767 : sum <= -1 ? -32767 : 0;
    }
    memmove(r->past, r->past + RADE_SPEECH_FRAME_SAMPLES, (TAPS - 1) * sizeof *r->past);
    return fwrite(out, sizeof out, 1, stdout) == 1;
}

/* `quiet` while the other version is talking. Returns 0 when nobody listens any more. */
static int hear(struct receiver *r, const int16_t *sound, int n, int quiet) {
    for (int i = 0; i < n; i++) {
        /* Only one side of the signal is there, hence the 2. */
        r->in[r->held++].real = sound[i] * (2 / RADE_INT16_SCALE);
        if (r->held < rade_nin(r->rade)) continue;
        r->held = 0;
        int ended = 0, count = rade_rx(r->rade, r->features, &ended, r->end, r->in);
        r->talking = rade_sync(r->rade) != 0;
        if (quiet) continue;
        for (int at = 0; at + RADE_SPEECH_NB_FEATURES <= count; at += RADE_SPEECH_NB_FEATURES)
            if (!speak(r, r->features + at)) return 0;
    }
    return 1;
}

int main(void) {
    static struct receiver first, second;
    int16_t sound[PART];
    make_low_pass();
    rade_initialize();
    if (!start(&first, 0) || !start(&second, RADE_MODE_V2)) {
        fputs("RADE did not start\n", stderr);
        return 1;
    }
    while (fread(sound, sizeof sound, 1, stdin) == 1) {
        int busy = first.talking;
        if (!hear(&first, sound, PART, second.talking && !busy) || !hear(&second, sound, PART, busy)) break;
        fflush(stdout);
    }
    return 0;
}

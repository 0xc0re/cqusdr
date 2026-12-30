/* NORA V2, NORA V1 or Mondrian as a program of its own: the upper side of a shortwave
   receiver at 8 kHz in, as pairs of 16-bit numbers, and out come speech, call signs and
   how strong the signal is, in the blocks that digital-voice.py describes.

   Uses the receivers of nora-vocoder and mondrian-vocoder by Pieter Ibelings N4IP, under
   the MIT license. They are three signals that don't hear each other, with the same calls
   under other names, so tools/nora.sh builds this three times. The first argument is the
   file with the weights. */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#if defined MONDRIAN
#include "mondrian.h"
#define OF(name) mondrian_##name
#define MOST(n) MONDRIAN_RX_MAX_OUT(n)
typedef mondrian_t receiver;
#elif defined NORA1
#include "nora.h"
#define OF(name) nora_##name
#define MOST(n) NORA_RX_MAX_OUT(n)
typedef nora_t receiver;
#else
#include "nora2.h"
#define OF(name) nora2_##name
#define MOST(n) NORA2_RX_MAX_OUT(n)
typedef nora2_t receiver;
#endif

enum { PART = 160, RATE = 8000, CALL = 12 };

static int put(char kind, const void *data, size_t size) {
    unsigned char head[3] = {(unsigned char)kind, size & 255, size >> 8 & 255};
    return fwrite(head, sizeof head, 1, stdout) == 1 && fwrite(data, size, 1, stdout) == 1;
}

/* Only digits and capital letters can be in them, but they come from the air. */
static void plain(char *to, const char *from) {
    size_t n = 0;
    for (; *from && n + 1 < CALL; from++)
        if ((*from >= '0' && *from <= '9') || (*from >= 'A' && *from <= 'Z') || *from == '/') to[n++] = *from;
    to[n] = 0;
}

static int speak(const float *speech, int count) {
    static int16_t out[1920];
    for (int at = 0; at < count;) {
        int n = 0;
        /* The first test also turns what is no number into silence. */
        for (; n < (int)(sizeof out / sizeof *out) && at < count; n++, at++)
            out[n] = speech[at] > -1 && speech[at] < 1 ? (int16_t)lrintf(speech[at] * 32767)
                     : speech[at] >= 1                 ? 32767
                     : speech[at] <= -1                ? -32767
                                                       : 0;
        if (!put('a', out, (size_t)n * sizeof *out)) return 0;
    }
    return 1;
}

int main(int argc, char **argv) {
    static int16_t sound[PART][2];
    static float in[PART], speech[MOST(PART)];
    /* Whom the signal is from, and whom the one before was, whose name some keep. */
    char call[CALL] = "", before[CALL] = "", said[80];
    int locked = 0, quiet = 0, since = 0;
    receiver *r = argc > 1 ? OF(open)(argv[1]) : NULL;
    if (!r) {
        fputs("it did not start: it needs the file with its weights\n", stderr);
        return 1;
    }
    while (fread(sound, sizeof sound, 1, stdin) == 1) {
        /* Of a signal with nothing on the lower side one part is all of the sound. */
        for (int i = 0; i < PART; i++) in[i] = sound[i][0] / 32768.0f;
        if (!speak(speech, OF(rx)(r, in, PART, speech))) return 0;
        OF(status_t) now;
        OF(rx_status)(r, &now);
        char heard[CALL];
        plain(heard, now.callsign);
        if (!now.sync) {
            /* After three seconds nobody is still the one from before. */
            quiet = locked || quiet ? quiet + 1 : 0;
            if (quiet == 3 * RATE / PART) OF(rx_reset)(r), quiet = 0;
            locked = 0;
        } else {
            if (!locked) strcpy(before, heard), call[0] = 0, since = RATE / PART;
            locked = 1, quiet = 0;
            if (heard[0] && strcmp(heard, before) && strcmp(heard, call)) {
                strcpy(call, heard), before[0] = 0, since = RATE / PART;
                int size = snprintf(said, sizeof said, "{\"callsign\":\"%s\"}", call);
                if (!put('t', said, (size_t)size)) return 0;
            }
            if (++since > RATE / PART) {
                since = 0;
                double snr = now.snr_db > -40 && now.snr_db < 80 ? now.snr_db : -40;
                int size = snprintf(said, sizeof said, "{\"snr\":%.1f,\"callsign\":\"%s\"}", snr, call);
                if (!put('s', said, (size_t)size)) return 0;
            }
        }
        if (fflush(stdout)) return 0;
    }
    return 0;
}

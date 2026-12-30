/* NORA V2 as a program of its own: the upper side of a shortwave receiver at 8 kHz
   in, as pairs of 16-bit numbers, and speech and call signs out, in the blocks
   that digital-voice.py describes.

   Uses the receiver of nora-vocoder by Pieter Ibelings N4IP, under the MIT
   license. tools/nora.sh builds it. The first argument is the file with the
   weights. NORA V1 and Mondrian are other signals, which it doesn't hear. */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "nora2.h"

enum { PART = 160 };

static int put(char kind, const void *data, size_t size) {
    unsigned char head[3] = {(unsigned char)kind, size & 255, size >> 8 & 255};
    return fwrite(head, sizeof head, 1, stdout) == 1 && fwrite(data, size, 1, stdout) == 1;
}

/* Only digits and capital letters can be in them, but they come from the air. */
static void plain(char *to, const char *from, size_t room) {
    size_t n = 0;
    for (; *from && n + 1 < room; from++)
        if ((*from >= '0' && *from <= '9') || (*from >= 'A' && *from <= 'Z') || *from == '/') to[n++] = *from;
    to[n] = 0;
}

int main(int argc, char **argv) {
    static int16_t sound[PART][2], out[1920];
    static float in[PART], speech[NORA2_RX_MAX_OUT(PART)];
    char told[12] = "";
    nora2_t *nora = argc > 1 ? nora2_open(argv[1]) : NULL;
    if (!nora) {
        fputs("NORA did not start: it needs the file nora2.bin\n", stderr);
        return 1;
    }
    while (fread(sound, sizeof sound, 1, stdin) == 1) {
        /* Of a signal with nothing on the lower side one part is all of the sound. */
        for (int i = 0; i < PART; i++) in[i] = sound[i][0] / 32768.0f;
        int count = nora2_rx(nora, in, PART, speech);
        nora2_status_t now;
        nora2_rx_status(nora, &now);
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
        if (!now.sync) told[0] = 0;
        char call[sizeof told];
        plain(call, now.callsign, sizeof call);
        if (now.sync && call[0] && strcmp(call, told)) {
            char said[40];
            int size = snprintf(said, sizeof said, "{\"callsign\":\"%s\"}", call);
            strcpy(told, call);
            if (!put('t', said, (size_t)size)) return 0;
        }
        if (fflush(stdout)) return 0;
    }
    return 0;
}

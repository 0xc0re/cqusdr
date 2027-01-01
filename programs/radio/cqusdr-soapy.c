/* cqusdr-soapy: sends what a radio receives over TCP, for every radio that SoapySDR has a
   driver for. Part of cqusdr and under its MIT license; see LICENSE. Uses only the C side of
   SoapySDR, which is under the Boost license.

     gcc -std=c11 -O2 -Wall -Wextra -o cqusdr-soapy cqusdr-soapy.c -lSoapySDR -lm -lpthread

   Samples go out on one port as pairs of 32-bit floats, the lower byte first, I before Q.
   Commands come in on another, one a line:

     center_freq:7150000            in hertz
     samp_rate:500000               in samples per second
     rf_gain:auto                   or one number in dB, or each stage: RFGR=3,IFGR=40
     antenna:Antenna A
     ppm:0.5                        how far off the radio's clock is
     settings:rfnotch_ctrl=true     the driver's own, with commas between several

   Nothing is sent before it knows a center and a sample rate that the radio takes: samples
   of another band than the one asked for would be worse than none.

   Everything happens in one thread, so that the driver is never asked two things at once. A
   second one only looks whether the first still moves, because drivers can hang. */

#define _POSIX_C_SOURCE 200809L
#define _DEFAULT_SOURCE

#include <SoapySDR/Device.h>
#include <SoapySDR/Formats.h>
#include <SoapySDR/Logger.h>
#include <SoapySDR/Version.h>

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <getopt.h>
#include <math.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#if __BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__
#error "samples are sent as they are in memory, which has to be little-endian"
#endif

/* How it ends. */
enum { FINE = 0, WRONG_USE = 1, NO_PORT = 2, NO_RADIO = 3, RADIO_GONE = 4, STUCK = 5 };

enum {
    READERS = 4,
    COMMANDERS = 4,
    LONGEST_LINE = 256,
    LINES_AT_ONCE = 16, /* from one commander, before samples are seen to again */
    MOST_PARTS = 16,    /* stages of a gain, or settings in one line */
    MOST_FOUND = 16,
    SAMPLE = 2 * sizeof(float),
    AT_ONCE = 16384,    /* samples asked of the driver, at most */
    ROOM = 1 << 22,     /* samples kept for slow readers; a power of two */
};
#define WAIT_US 100000L         /* for samples, at most */
#define SILENT_MS 6000          /* without samples the radio counts as gone */
#define RENEW_MS 1500           /* without samples the stream is made anew once */
#define STALLED_MS 10000        /* a reader that takes nothing for so long is let go */
#define STUCK_MS 45000          /* in one call to the driver */
#define FAREWELL_MS 8000        /* to let go of the radio */
#define TELL_MS 5000            /* between two lines about lost samples */
#define MOST_LAG 0.5            /* seconds a reader may be behind */

static atomic_int stop;     /* set by a signal, and read by both threads */
static atomic_llong beat;   /* when the first thread last moved */

static long long now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000LL + t.tv_nsec / 1000000;
}

/* ---------- what it says ---------- */

/* One line, without anything that could steer a terminal. */
static void say(const char *format, ...) {
    char text[512];
    va_list args;
    va_start(args, format);
    vsnprintf(text, sizeof text, format, args);
    va_end(args);
    for (char *c = text; *c; c++)
        if ((unsigned char)*c < 32 || *c == 127) *c = ' ';
    fprintf(stderr, "%s\n", text);
}

/* The same for what others can cause: at most 30 lines in 10 seconds. */
static void note(const char *format, ...) {
    static long long since;
    static int lines, left_out;
    long long now = now_ms();
    if (!since || now - since > 10000) {
        if (left_out) say("%d more lines like these were left out.", left_out);
        since = now;
        lines = left_out = 0;
    }
    if (++lines > 30) {
        left_out++;
        return;
    }
    char text[512];
    va_list args;
    va_start(args, format);
    vsnprintf(text, sizeof text, format, args);
    va_end(args);
    say("%s", text);
}

/* The driver's own words. It may say them from threads of its own, and overflows are counted here. */
static void driver_says(const SoapySDRLogLevel level, const char *message) {
    if (level != SOAPY_SDR_SSI && level <= SOAPY_SDR_INFO) say("Driver: %s", message);
}

static void *watch(void *nothing) {
    (void)nothing;
    for (long long asked = 0;;) {
        nanosleep(&(struct timespec){0, 200000000}, NULL);
        long long now = now_ms();
        if (stop && !asked) asked = now;
        if (asked && now - asked > FAREWELL_MS) {
            say("The driver did not let go of the radio within %d seconds. Ending anyway.", FAREWELL_MS / 1000);
            _exit(STUCK);
        }
        if (now - atomic_load(&beat) > STUCK_MS) {
            say("The driver has not answered for %d seconds. Ending, so that it can be started again.", STUCK_MS / 1000);
            _exit(STUCK);
        }
    }
    return NULL;
}

/* ---------- reading numbers and names ---------- */

static bool number(const char *text, double *value) {
    char *end;
    if (!*text || strchr(" \t", *text)) return false;
    *value = strtod(text, &end);
    return !*end && isfinite(*value);
}

static bool is_name(const char *text) {
    size_t n = strlen(text);
    for (const char *c = text; *c; c++)
        if (!((*c >= '0' && *c <= '9') || (*c >= 'A' && *c <= 'Z') || (*c >= 'a' && *c <= 'z') || strchr("_-.", *c)))
            return false;
    return n >= 1 && n <= 40;
}

/* Cuts "a=1,b=2" where it stands. How many there are, or -1 if it is something else. */
static int split(char *text, char *names[], char *values[]) {
    int n = 0;
    for (char *rest = text, *part; rest; n++) {
        part = rest;
        if ((rest = strchr(part, ','))) *rest++ = 0;
        char *is = strchr(part, '=');
        if (n == MOST_PARTS || !is) return -1;
        *is = 0;
        names[n] = part;
        values[n] = is + 1;
        if (!is_name(part) || !*values[n]) return -1;
    }
    return n;
}

/* ---------- the radio ---------- */

static struct {
    SoapySDRDevice *device;
    SoapySDRStream *stream;
    char driver[32];
    /* Asked for, and 0 until somebody did. */
    double center, rate;
    /* Whether the radio took them. */
    bool center_good, rate_good;
    double ppm;
    bool own_ppm;           /* the driver corrects by itself */
    char gain[LONGEST_LINE], antenna[LONGEST_LINE];
    struct { char name[44], value[LONGEST_LINE]; } settings[MOST_PARTS];
    long long heard;        /* when samples last came, or the stream began */
    bool renewed;           /* since samples last came */
    unsigned long long lost, lost_told;
    long long told;
} radio;

static const char *driver_error(void) {
    const char *why = SoapySDRDevice_lastError();
    return why && *why ? why : "the driver gives no reason";
}

static void stream_ends(void) {
    if (!radio.stream) return;
    SoapySDRDevice_deactivateStream(radio.device, radio.stream, 0, 0);
    SoapySDRDevice_closeStream(radio.device, radio.stream);
    radio.stream = NULL;
}

static int radio_ends(int status) {
    if (radio.device) {
        stream_ends();
        SoapySDRDevice_unmake(radio.device);
        radio.device = NULL;
    }
    return status;
}

/* False if the radio can't be used at all. */
static bool stream_begins(void) {
    if (radio.stream || !radio.center_good || !radio.rate_good) return true;
    atomic_store(&beat, now_ms());
    size_t channel = 0;
    radio.stream = SoapySDRDevice_setupStream(radio.device, SOAPY_SDR_RX, SOAPY_SDR_CF32, &channel, 1, NULL);
    if (!radio.stream) {
        say("The radio can't be made to send: %s.", driver_error());
        return false;
    }
    int result = SoapySDRDevice_activateStream(radio.device, radio.stream, 0, 0, 0);
    if (result) {
        say("The radio does not begin to send: %s (%d).", SoapySDR_errToStr(result), result);
        return false;
    }
    radio.heard = now_ms();
    return true;
}

static bool in_ranges(const SoapySDRRange *ranges, size_t count, double value) {
    /* A driver that says nothing about it is asked. */
    bool inside = count == 0;
    for (size_t i = 0; i < count; i++) inside |= value >= ranges[i].minimum && value <= ranges[i].maximum;
    return inside;
}

static void tune(void) {
    size_t count = 0;
    SoapySDRRange *ranges = SoapySDRDevice_getFrequencyRange(radio.device, SOAPY_SDR_RX, 0, &count);
    bool inside = in_ranges(ranges, count, radio.center);
    free(ranges);
    double hz = radio.own_ppm ? radio.center : radio.center / (1 + radio.ppm / 1e6);
    radio.center_good = false;
    if (!inside) {
        note("This radio does not tune to %.0f Hz, so nothing is sent until it gets another center.", radio.center);
    } else if (SoapySDRDevice_setFrequency(radio.device, SOAPY_SDR_RX, 0, hz, NULL)) {
        note("The radio did not go to %.0f Hz: %s. Nothing is sent until it gets another center.", radio.center, driver_error());
    } else {
        /* Some drivers only write a warning and stay where they are. */
        double is = SoapySDRDevice_getFrequency(radio.device, SOAPY_SDR_RX, 0);
        radio.center_good = fabs(is - hz) <= fmax(1000, hz * 1e-5);
        if (!radio.center_good)
            note("The radio is at %.0f Hz and not at %.0f. Nothing is sent until it gets another center.", is, radio.center);
    }
}

static void set_rate(void) {
    /* Made anew for the other rate, since not every driver can change it while it sends. The
       SDRplay's can, and for it beginning again is slow. */
    if (strcmp(radio.driver, "sdrplay")) stream_ends();
    radio.rate_good = false;
    if (SoapySDRDevice_setSampleRate(radio.device, SOAPY_SDR_RX, 0, radio.rate)) {
        note("The radio does not take %.0f samples per second: %s. Nothing is sent until it gets another rate.", radio.rate,
             driver_error());
        return;
    }
    double is = SoapySDRDevice_getSampleRate(radio.device, SOAPY_SDR_RX, 0);
    radio.rate_good = fabs(is - radio.rate) <= radio.rate * 0.005;
    if (!radio.rate_good)
        note("The radio gives %.0f samples per second and not %.0f. Nothing is sent until it gets another rate.", is, radio.rate);
    /* The others choose the filter in front of it by the rate. */
    if (!strcmp(radio.driver, "plutosdr") && SoapySDRDevice_setBandwidth(radio.device, SOAPY_SDR_RX, 0, radio.rate))
        note("The radio's filter can't be set to %.0f Hz: %s.", radio.rate, driver_error());
}

static bool has(char **list, size_t count, const char *name) {
    for (size_t i = 0; i < count; i++)
        if (!strcmp(list[i], name)) return true;
    return false;
}

/* The names with commas, for a message. */
static const char *joined(char **list, size_t count) {
    static char text[200];
    size_t at = 0;
    text[0] = 0;
    for (size_t i = 0; i < count && at < sizeof text; i++)
        at += (size_t)snprintf(text + at, sizeof text - at, "%s%s", i ? ", " : "", list[i]);
    return count ? text : "none";
}

static double within(SoapySDRRange range, double value) {
    return range.maximum > range.minimum ? fmin(fmax(value, range.minimum), range.maximum) : value;
}

/* False if it is no gain at all. */
static bool set_gain(const char *wish) {
    double db;
    int failed = 0;
    bool automatic = SoapySDRDevice_hasGainMode(radio.device, SOAPY_SDR_RX, 0);
    if (!strcmp(wish, "auto")) {
        if (automatic) failed = SoapySDRDevice_setGainMode(radio.device, SOAPY_SDR_RX, 0, true);
        else note("This radio has no automatic gain. It stays as it is.");
    } else if (number(wish, &db)) {
        if (automatic) failed |= SoapySDRDevice_setGainMode(radio.device, SOAPY_SDR_RX, 0, false);
        db = within(SoapySDRDevice_getGainRange(radio.device, SOAPY_SDR_RX, 0), db);
        failed |= SoapySDRDevice_setGain(radio.device, SOAPY_SDR_RX, 0, db);
    } else {
        char text[LONGEST_LINE], *names[MOST_PARTS], *values[MOST_PARTS];
        double each[MOST_PARTS];
        snprintf(text, sizeof text, "%s", wish);
        int n = split(text, names, values);
        for (int i = 0; i < n; i++)
            if (!number(values[i], &each[i])) return false;
        if (n < 1) return false;
        size_t count = 0;
        char **stages = SoapySDRDevice_listGains(radio.device, SOAPY_SDR_RX, 0, &count);
        /* While it is automatic, some drivers refuse the rest. */
        if (automatic) failed |= SoapySDRDevice_setGainMode(radio.device, SOAPY_SDR_RX, 0, false);
        for (int i = 0; i < n; i++) {
            if (!has(stages, count, names[i])) {
                note("This radio has no gain called %s. It has: %s.", names[i], joined(stages, count));
                continue;
            }
            SoapySDRRange range = SoapySDRDevice_getGainElementRange(radio.device, SOAPY_SDR_RX, 0, names[i]);
            failed |= SoapySDRDevice_setGainElement(radio.device, SOAPY_SDR_RX, 0, names[i], within(range, each[i]));
        }
        SoapySDRStrings_clear(&stages, count);
    }
    if (failed) note("The radio did not take the gain %s: %s.", wish, driver_error());
    return true;
}

static void set_antenna(const char *name) {
    size_t count = 0;
    char **all = SoapySDRDevice_listAntennas(radio.device, SOAPY_SDR_RX, 0, &count);
    if (!has(all, count, name)) {
        char *now = SoapySDRDevice_getAntenna(radio.device, SOAPY_SDR_RX, 0);
        note("This radio has no antenna called %s. It has: %s. It stays at %s.", name, joined(all, count), now && *now ? now : "its own choice");
        SoapySDR_free(now);
    } else if (SoapySDRDevice_setAntenna(radio.device, SOAPY_SDR_RX, 0, name)) {
        note("The radio did not change to the antenna %s: %s.", name, driver_error());
    }
    SoapySDRStrings_clear(&all, count);
}

static bool set_ppm(const char *text) {
    double ppm;
    if (!number(text, &ppm) || fabs(ppm) > 1000) return false;
    if (ppm == radio.ppm) return true;
    radio.ppm = ppm;
    if (radio.own_ppm && SoapySDRDevice_setFrequencyCorrection(radio.device, SOAPY_SDR_RX, 0, ppm))
        note("The radio did not take the correction of %g ppm: %s.", ppm, driver_error());
    if (!radio.own_ppm && radio.center) tune();
    return true;
}

/* False if it makes no sense; nothing is changed then. */
static bool set_settings(char *text) {
    char *names[MOST_PARTS], *values[MOST_PARTS];
    int n = split(text, names, values);
    if (n < 1) return false;
    size_t count = 0;
    SoapySDRArgInfo *known = SoapySDRDevice_getSettingInfo(radio.device, &count);
    for (int i = 0; i < n; i++) {
        bool there = false;
        for (size_t k = 0; k < count; k++) there |= known[k].key && !strcmp(known[k].key, names[i]);
        if (!there) {
            note("This radio has no setting called %s.", names[i]);
            continue;
        }
        /* The radio may click with every change, so what is so already is left alone. */
        int at = 0;
        while (at < MOST_PARTS && *radio.settings[at].name && strcmp(radio.settings[at].name, names[i])) at++;
        if (at < MOST_PARTS && !strcmp(radio.settings[at].value, values[i]) && *radio.settings[at].name) continue;
        if (SoapySDRDevice_writeSetting(radio.device, names[i], values[i])) {
            note("The radio did not take %s=%s: %s.", names[i], values[i], driver_error());
        } else if (at < MOST_PARTS) {
            snprintf(radio.settings[at].name, sizeof radio.settings[at].name, "%s", names[i]);
            snprintf(radio.settings[at].value, sizeof radio.settings[at].value, "%s", values[i]);
        }
    }
    SoapySDRArgInfoList_clear(known, count);
    return true;
}

/* ---------- samples on their way ---------- */

/* Every reader has its own place in one ring, so none waits for another. */
static float *ring;
static unsigned long long made;     /* samples so far */

struct peer {
    int socket;                     /* -1 while the place is free */
    char name[INET6_ADDRSTRLEN + 8];
    /* A reader's: how far it is in everything that was ever made, in bytes, and when it last took some. */
    unsigned long long sent;
    long long moved;
    unsigned long long left_out, left_out_told;
    long long told;
    /* A commander's: */
    char line[LONGEST_LINE];
    size_t length;
    bool too_long;
    long long since;
};
static struct peer readers[READERS], commanders[COMMANDERS];

static void let_go(struct peer *p) {
    close(p->socket);
    p->socket = -1;
}

/* What it hasn't got yet is left out, but for the rest of a sample that is half sent: without
   it every I would be taken for a Q from then on. */
static void skip_to_now(struct peer *p) {
    unsigned long long half = p->sent % SAMPLE, to = half ? (made - 1) * SAMPLE + half : made * SAMPLE;
    if (to > p->sent) p->sent = to;
}

static void tell_left_out(struct peer *p, long long now) {
    if (p->left_out == p->left_out_told || now - p->told < TELL_MS) return;
    note("The reader at %s is too slow: %llu samples were left out for it since it came.", p->name, p->left_out);
    p->left_out_told = p->left_out;
    p->told = now;
}

static void send_to(struct peer *p, long long now) {
    unsigned long long end = made * SAMPLE, size = (unsigned long long)ROOM * SAMPLE;
    unsigned long long most = (unsigned long long)fmin(fmax(radio.rate * MOST_LAG, AT_ONCE * 2), ROOM / 2) * SAMPLE;
    if (end - p->sent > most) {
        unsigned long long before = p->sent;
        skip_to_now(p);
        p->left_out += (p->sent - before) / SAMPLE;
    }
    while (p->sent < end) {
        size_t at = p->sent % size, part = (size_t)(end - p->sent);
        if (part > size - at) part = (size_t)(size - at);
        ssize_t n = send(p->socket, (char *)ring + at, part, MSG_NOSIGNAL | MSG_DONTWAIT);
        if (n > 0) {
            p->sent += (size_t)n;
            p->moved = now;
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            break;
        } else {
            note("The reader at %s is gone: %s.", p->name, strerror(errno));
            return let_go(p);
        }
    }
    tell_left_out(p, now);
    if (p->sent == end) p->moved = now;
    if (now - p->moved > STALLED_MS) {
        note("The reader at %s took nothing for %d seconds and is let go.", p->name, STALLED_MS / 1000);
        let_go(p);
    }
}

/* Both happen after a change, so that nobody gets samples of the old band for the new one. */
static void forget_samples(void) {
    for (int i = 0; i < READERS; i++)
        if (readers[i].socket >= 0) skip_to_now(&readers[i]);
    if (!radio.stream) return;
    /* What waits in the driver, which is what came while it was busy changing. */
    static float waste[AT_ONCE * 2];
    long long until = now_ms() + 50;
    for (double most = radio.rate * MOST_LAG; most > 0 && now_ms() < until;) {
        void *into = waste;
        int flags = 0;
        long long time = 0;
        int n = SoapySDRDevice_readStream(radio.device, radio.stream, &into, AT_ONCE, &flags, &time, 0);
        if (n <= 0) break;
        most -= n;
    }
    radio.heard = now_ms();
}

/* ---------- commands ---------- */

/* False if the radio can't be used any more. */
static bool obey(char *line, const char *from) {
    char *value = strchr(line, ':');
    double wanted;
    bool good = value != NULL;
    if (good) *value++ = 0;
    atomic_store(&beat, now_ms());
    if (!good) {
    } else if (!strcmp(line, "center_freq")) {
        good = number(value, &wanted) && wanted > 0 && wanted < 1e11;
        if (good && !(wanted == radio.center && radio.center_good)) {
            radio.center = wanted;
            tune();
            forget_samples();
            if (radio.center_good) note("Center: %.0f Hz.", wanted);
        }
    } else if (!strcmp(line, "samp_rate")) {
        good = number(value, &wanted) && wanted >= 1 && wanted <= 1e8;
        if (good && !(wanted == radio.rate && radio.rate_good)) {
            radio.rate = wanted;
            set_rate();
            forget_samples();
            if (radio.rate_good) note("Sample rate: %.0f per second.", wanted);
        }
    } else if (!strcmp(line, "rf_gain")) {
        if (strcmp(value, radio.gain)) {
            good = *value && set_gain(value);
            if (good) snprintf(radio.gain, sizeof radio.gain, "%s", value);
        }
    } else if (!strcmp(line, "antenna")) {
        good = *value;
        if (good && strcmp(value, radio.antenna)) {
            set_antenna(value);
            snprintf(radio.antenna, sizeof radio.antenna, "%s", value);
        }
    } else if (!strcmp(line, "ppm")) {
        double before = radio.ppm;
        good = set_ppm(value);
        /* It may have moved the radio, or brought it back from where it couldn't go. */
        if (radio.ppm != before) forget_samples();
    } else if (!strcmp(line, "settings")) {
        good = set_settings(value);
    } else {
        note("%s asked for something this program doesn't know: %.40s", from, line);
        return true;
    }
    if (!good) note("%s sent a command that makes no sense, beginning with: %.40s", from, line);
    return stream_begins();
}

/* Any page in a browser on this computer can send to a port here, with commands in what it
   sends. But the browser begins with a line of its own, such as POST / HTTP/1.1. */
static bool from_browser(const char *line) {
    size_t n = strspn(line, "ABCDEFGHIJKLMNOPQRSTUVWXYZ");
    return n && line[n] == ' ' && line[n + 1] == '/';
}

/* False if the radio can't be used any more. */
static bool listen_to(struct peer *p) {
    char bytes[1024];
    ssize_t n = recv(p->socket, bytes, sizeof bytes, MSG_DONTWAIT | MSG_PEEK);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)) return true;
    if (n <= 0) {
        let_go(p);
        return true;
    }
    /* What is beyond the last line that counts now stays in the socket. */
    size_t used = 0;
    bool usable = true;
    for (int lines = 0; used < (size_t)n && lines < LINES_AT_ONCE && usable;) {
        char c = bytes[used++];
        if (c != '\n') {
            if (p->length + 1 < sizeof p->line && (unsigned char)c >= 32 && (unsigned char)c < 127) p->line[p->length++] = c;
            else if (c != '\r') p->too_long = true;
            continue;
        }
        lines++;
        p->line[p->length] = 0;
        if (from_browser(p->line)) {
            note("%s is a browser, or speaks like one, and is let go.", p->name);
            let_go(p);
            return true;
        }
        if (p->too_long) note("%s sent a line that is too long or no plain text. It was left out.", p->name);
        else if (p->length) usable = obey(p->line, p->name);
        p->length = 0;
        p->too_long = false;
    }
    if (recv(p->socket, bytes, used, MSG_DONTWAIT) < 0) let_go(p);
    return usable;
}

/* ---------- who comes and goes ---------- */

static void set(int socket, int level, int what, int value) {
    /* None of these is worth ending for. */
    (void)!setsockopt(socket, level, what, &value, sizeof value);
}

/* A port of this one address, taken but not yet answering. -1 if that fails. */
static int take(const char *address, int port) {
    struct sockaddr_in6 six = {.sin6_family = AF_INET6, .sin6_port = htons((uint16_t)port)};
    struct sockaddr_in four = {.sin_family = AF_INET, .sin_port = htons((uint16_t)port)};
    bool is_four = inet_pton(AF_INET, address, &four.sin_addr) == 1;
    if (!is_four && inet_pton(AF_INET6, address, &six.sin6_addr) != 1) {
        say("%s is not an address, such as 127.0.0.1.", address);
        return -1;
    }
    int s = socket(is_four ? AF_INET : AF_INET6, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (s >= 0) set(s, SOL_SOCKET, SO_REUSEADDR, 1);
    if (s >= 0 && !is_four) set(s, IPPROTO_IPV6, IPV6_V6ONLY, 1);
    const struct sockaddr *at = is_four ? (const struct sockaddr *)&four : (const struct sockaddr *)&six;
    if (s < 0 || bind(s, at, is_four ? sizeof four : sizeof six)) {
        say("Port %d of %s can't be used: %s.", port, address, strerror(errno));
        return -1;
    }
    return s;
}

static void welcome(int door, struct peer *all, int places, bool commands) {
    struct sockaddr_storage from;
    socklen_t size = sizeof from;
    int s = accept(door, (struct sockaddr *)&from, &size);
    if (s < 0) return;
    (void)!fcntl(s, F_SETFD, FD_CLOEXEC);
    (void)!fcntl(s, F_SETFL, O_NONBLOCK);
    struct peer *p = NULL;
    for (int i = 0; i < places && !p; i++)
        if (all[i].socket < 0) p = &all[i];
    if (!p && commands) {
        /* Nobody can tell whether the others still are there, so the oldest makes way. */
        p = all;
        for (int i = 1; i < places; i++)
            if (all[i].since < p->since) p = &all[i];
        let_go(p);
    }
    if (!p) {
        note("%d readers are connected already, so another one was turned away.", places);
        close(s);
        return;
    }
    memset(p, 0, sizeof *p);
    p->socket = s;
    p->since = p->moved = now_ms();
    p->sent = made * SAMPLE;
    bool is_four = from.ss_family == AF_INET;
    const void *address = is_four ? (const void *)&((struct sockaddr_in *)&from)->sin_addr
                                  : (const void *)&((struct sockaddr_in6 *)&from)->sin6_addr;
    unsigned port = ntohs(is_four ? ((struct sockaddr_in *)&from)->sin_port : ((struct sockaddr_in6 *)&from)->sin6_port);
    char host[INET6_ADDRSTRLEN] = "?";
    inet_ntop(from.ss_family, address, host, sizeof host);
    snprintf(p->name, sizeof p->name, "%s:%u", host, port);
    set(s, IPPROTO_TCP, TCP_NODELAY, 1);
    set(s, SOL_SOCKET, SO_KEEPALIVE, 1);
    set(s, IPPROTO_TCP, TCP_KEEPIDLE, 30);
    set(s, IPPROTO_TCP, TCP_KEEPINTVL, 10);
    set(s, IPPROTO_TCP, TCP_KEEPCNT, 3);
    if (!commands) note("A reader came from %s.", p->name);
}

/* See to all sockets, waiting so long for something to happen. False if the radio is lost. */
static bool see_to(int data, int control, int patience_ms) {
    struct pollfd all[2 + READERS + COMMANDERS] = {{data, POLLIN, 0}, {control, POLLIN, 0}};
    for (int i = 0; i < READERS; i++) all[2 + i] = (struct pollfd){readers[i].socket, POLLIN, 0};
    for (int i = 0; i < COMMANDERS; i++) all[2 + READERS + i] = (struct pollfd){commanders[i].socket, POLLIN, 0};
    if (poll(all, 2 + READERS + COMMANDERS, patience_ms) <= 0) return true;
    for (int i = 0; i < READERS; i++) {
        struct peer *p = &readers[i];
        if (p->socket < 0 || !all[2 + i].revents) continue;
        /* Nothing it says matters, only whether it is there. */
        char bytes[256];
        ssize_t n = recv(p->socket, bytes, sizeof bytes, MSG_DONTWAIT);
        if (n == 0 || (n < 0 && errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
            note("The reader at %s is gone.", p->name);
            let_go(p);
        }
    }
    for (int i = 0; i < COMMANDERS; i++)
        if (commanders[i].socket >= 0 && all[2 + READERS + i].revents && !listen_to(&commanders[i])) return false;
    if (all[0].revents) welcome(data, readers, READERS, false);
    if (all[1].revents) welcome(control, commanders, COMMANDERS, true);
    return true;
}

/* ---------- the work ---------- */

static void tell_lost(long long now) {
    if (radio.lost == radio.lost_told || now - radio.told < TELL_MS) return;
    note("The driver lost samples %llu times, %llu since the start: this computer or the cable is too slow for %.0f samples per second.",
         radio.lost - radio.lost_told, radio.lost, radio.rate);
    radio.lost_told = radio.lost;
    radio.told = now;
}

/* Samples from the radio into the ring. False if it is gone. */
static bool receive(void) {
    size_t at = made % ROOM;
    size_t most = SoapySDRDevice_getStreamMTU(radio.device, radio.stream);
    size_t often = (size_t)fmax(radio.rate / 100, 256);
    if (!most || most > often) most = often;
    if (most > AT_ONCE) most = AT_ONCE;
    if (most > ROOM - at) most = ROOM - at;
    void *into = ring + at * 2;
    int flags = 0;
    long long time = 0;
    int n = SoapySDRDevice_readStream(radio.device, radio.stream, &into, most, &flags, &time, WAIT_US);
    long long now = now_ms();
    if (n > 0) {
        made += (size_t)n <= most ? (size_t)n : most;
        radio.heard = now;
        radio.renewed = false;
    } else if (n == SOAPY_SDR_OVERFLOW || n == SOAPY_SDR_CORRUPTION || n == SOAPY_SDR_TIME_ERROR) {
        radio.lost++;
    } else if (n == 0 || n == SOAPY_SDR_TIMEOUT) {
        /* A driver that returns at once would keep a processor busy. */
        nanosleep(&(struct timespec){0, 1000000}, NULL);
    } else {
        say("The radio is gone: %s (%d).", SoapySDR_errToStr(n), n);
        return false;
    }
    tell_lost(now);
    if (now - radio.heard > SILENT_MS) {
        say("The radio has sent nothing for %d seconds. Is it still plugged in?", SILENT_MS / 1000);
        return false;
    }
    if (now - radio.heard > RENEW_MS && !radio.renewed) {
        /* SDRplay's stops for some changes of the rate until it begins anew. */
        note("The radio sends nothing. Beginning again.");
        long long heard = radio.heard;
        stream_ends();
        if (!stream_begins()) return false;
        radio.heard = heard;
        radio.renewed = true;
    }
    return true;
}

static int work(int data, int control) {
    while (!stop) {
        atomic_store(&beat, now_ms());
        bool sends = radio.stream && radio.center_good && radio.rate_good;
        if (sends && !receive()) return RADIO_GONE;
        long long now = now_ms();
        for (int i = 0; i < READERS; i++)
            if (readers[i].socket >= 0) send_to(&readers[i], now);
        if (!see_to(data, control, sends ? 0 : 200)) return RADIO_GONE;
    }
    say("Ending, as asked.");
    return FINE;
}

/* ---------- the command line ---------- */

static const char HELP[] =
    "Usage: cqusdr-soapy --device driver=NAME[,serial=NUMBER] --port PORT --control PORT [options]\n"
    "       cqusdr-soapy --find=driver=NAME\n"
    "\n"
    "Sends what a radio receives to cqusdr, for every radio SoapySDR has a driver for.\n"
    "\n"
    "  --device driver=NAME       which radio, in SoapySDR's words. One program has one radio\n"
    "  --port PORT                where samples go out\n"
    "  --control PORT             where commands come in\n"
    "  --listen ADDRESS           the one address it answers at (default 127.0.0.1). Whoever\n"
    "                             reaches it can use the radio: there is no password\n"
    "  --frequency HZ             the center to begin with\n"
    "  --samplerate RATE          samples per second to begin with. Without these two it waits\n"
    "                             until it is told\n"
    "  --gain GAIN                auto, a number in dB, or each stage, such as RFGR=3,IFGR=40\n"
    "  --antenna NAME             as the driver calls it\n"
    "  --ppm PPM                  how far off the radio's clock is\n"
    "  --settings NAME=VALUE,...  the driver's own, such as rfnotch_ctrl=true\n"
    "  --find=driver=NAME         list the radios of this driver and end\n"
    "  --version, --help\n"
    "\n"
    "It ends with 0 when asked to, 1 for a mistake in this line, 2 if a port can't be used, 3\n"
    "if the radio can't be opened, 4 if it is gone, and 5 if its driver hangs.";

static bool names_driver(const char *device) {
    return !strncmp(device, "driver=", 7) && device[7] && device[7] != ',';
}

static int find(const char *what) {
    size_t count = 0;
    SoapySDRKwargs *found = SoapySDRDevice_enumerateStrArgs(what, &count);
    for (size_t i = 0; i < count && i < MOST_FOUND; i++) {
        printf("Found device %zu\n", i);
        for (size_t k = 0; k < found[i].size; k++) {
            printf("  %s = ", found[i].keys[k]);
            for (const char *c = found[i].vals[k]; *c; c++) putchar((unsigned char)*c < 32 || *c == 127 ? ' ' : *c);
            putchar('\n');
        }
    }
    if (!count) puts("No radio was found.");
    SoapySDRKwargsList_clear(found, count);
    return FINE;
}

static void end_soon(int signal) {
    (void)signal;
    stop = 1;
}

static int port_of(const char *text) {
    double port;
    return number(text, &port) && port >= 1 && port <= 65535 && port == floor(port) ? (int)port : 0;
}

/* As a command from the command line. False if the radio can't be used. */
static bool begin_with(const char *key, const char *value) {
    char line[LONGEST_LINE];
    if (!value) return true;
    int n = snprintf(line, sizeof line, "%s:%s", key, value);
    if (n < 0 || n >= (int)sizeof line) {
        say("What follows --%s is too long.", key);
        return false;
    }
    return obey(line, "The command line");
}

int main(int count, char **args) {
    const char *device = NULL, *search = NULL, *address = "127.0.0.1", *center = NULL, *rate = NULL;
    const char *gain = NULL, *antenna = NULL, *ppm = NULL, *settings = NULL;
    int port = 0, control = 0;
    static const struct option all[] = {
        {"device", 1, 0, 'd'},     {"port", 1, 0, 'p'},    {"control", 1, 0, 'c'}, {"listen", 1, 0, 'l'},
        {"frequency", 1, 0, 'f'},  {"gain", 1, 0, 'g'},    {"antenna", 1, 0, 'a'}, {"samplerate", 1, 0, 's'},
        {"settings", 1, 0, 't'},   {"ppm", 1, 0, 'm'},     {"find", 1, 0, 'F'},    {"version", 0, 0, 'v'},
        {"help", 0, 0, 'h'},       {0, 0, 0, 0}};
    for (int option; (option = getopt_long(count, args, "", all, NULL)) != -1;) {
        switch (option) {
        case 'd': device = optarg; break;
        case 'p': port = port_of(optarg); break;
        case 'c': control = port_of(optarg); break;
        case 'l': address = optarg; break;
        case 'f': center = optarg; break;
        case 's': rate = optarg; break;
        case 'g': gain = optarg; break;
        case 'a': antenna = optarg; break;
        case 't': settings = optarg; break;
        case 'm': ppm = optarg; break;
        case 'F': search = optarg; break;
        case 'h': puts(HELP); return FINE;
        case 'v': printf("cqusdr-soapy 1, with SoapySDR %s\n", SoapySDR_getLibVersion()); return FINE;
        default: return WRONG_USE;
        }
    }
    if (optind < count) {
        say("%s is no option. --help lists them.", args[optind]);
        return WRONG_USE;
    }
    /* Without a driver SoapySDR would touch every radio there is. */
    if (!names_driver(search ? search : device ? device : "")) {
        say("Say which radio, beginning with its driver, such as --device driver=airspy. --help lists the options.");
        return WRONG_USE;
    }
    SoapySDR_registerLogHandler(driver_says);
    if (search) return find(search);
    if (!port || !control || port == control) {
        say("--port and --control each need a port of their own, from 1 to 65535.");
        return WRONG_USE;
    }

    atomic_store(&beat, now_ms());
    struct sigaction ends = {.sa_handler = end_soon}, ignored = {.sa_handler = SIG_IGN};
    sigaction(SIGTERM, &ends, NULL);
    sigaction(SIGINT, &ends, NULL);
    sigaction(SIGHUP, &ends, NULL);
    sigaction(SIGPIPE, &ignored, NULL);
    pthread_t watcher;
    if (pthread_create(&watcher, NULL, watch, NULL)) {
        say("This computer has no room for another thread.");
        return NO_RADIO;
    }
    for (int i = 0; i < READERS; i++) readers[i].socket = -1;
    for (int i = 0; i < COMMANDERS; i++) commanders[i].socket = -1;
    ring = calloc(ROOM, SAMPLE);
    if (!ring) {
        say("There is no room for %zu MB of samples.", (size_t)ROOM * SAMPLE >> 20);
        return NO_RADIO;
    }
    /* Before the radio, so that a mistake here doesn't touch it. */
    int samples_at = take(address, port), commands_at = samples_at < 0 ? -1 : take(address, control);
    if (commands_at < 0) return NO_PORT;

    const char *end = strchr(device + 7, ',');
    snprintf(radio.driver, sizeof radio.driver, "%.*s", end ? (int)(end - device - 7) : (int)strlen(device + 7), device + 7);
    if (strstr(device, ",serial=")) {
        /* Some drivers would open another one rather than none. */
        size_t there = 0;
        SoapySDRKwargsList_clear(SoapySDRDevice_enumerateStrArgs(device, &there), there);
        if (!there) {
            say("There is no radio %s here. Is it plugged in, and does another program use it?", device);
            return NO_RADIO;
        }
    }
    radio.device = SoapySDRDevice_makeStrArgs(device);
    if (!radio.device) {
        say("The radio %s can't be opened: %s. Is it plugged in, and does another program use it?", device, driver_error());
        return NO_RADIO;
    }
    if (!stop && !SoapySDRDevice_getNumChannels(radio.device, SOAPY_SDR_RX)) {
        say("%s can't receive.", device);
        return radio_ends(NO_RADIO);
    }
    radio.own_ppm = SoapySDRDevice_hasFrequencyCorrection(radio.device, SOAPY_SDR_RX, 0);
    bool usable = begin_with("antenna", antenna) && begin_with("settings", settings) && begin_with("ppm", ppm)
                  && begin_with("rf_gain", gain) && begin_with("samp_rate", rate) && begin_with("center_freq", center);
    if (!usable) return radio_ends(NO_RADIO);
    if (listen(samples_at, READERS) || listen(commands_at, COMMANDERS)) {
        say("Nobody can connect: %s.", strerror(errno));
        return radio_ends(NO_PORT);
    }
    say("Ready with %s: samples at port %d of %s, commands at %d.", device, port, address, control);
    int status = work(samples_at, commands_at);
    /* The other thread sees to it that this doesn't take for ever. */
    stop = 1;
    status = radio_ends(status);
    if (status == FINE) say("The radio is free again.");
    return status;
}

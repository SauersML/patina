// late_linux.c: lab only. late.c for a Linux screen: stands between Patina and ALSA and writes down every block that goes out: when it was handed over,
// when it will be heard, and what ALSA said to it. It also counts how often the output had run dry, and keeps the samples as Patina gave them.
// Patina itself is unchanged.   LATE_LOG=folder LD_PRELOAD=late.so patina ...
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

typedef struct pcm pcm;
typedef struct { double in, out, due; long at, frames, said; } Block;
#define BLOCKS 200000
#define SAMPLES (48000L * 2 * 420)
static Block *blocks;
static float *samples;
static atomic_long many, kept, dry;
static char folder[1024];
static long (*writei)(pcm *, const void *, unsigned long);
static int (*prepare)(pcm *), (*recover)(pcm *, int, int), (*delay)(pcm *, long *), (*width)(int);

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + 1e-9 * t.tv_nsec;
}

long snd_pcm_writei(pcm *p, const void *data, unsigned long frames) {
    if (!writei) writei = (long (*)(pcm *, const void *, unsigned long))dlsym(RTLD_NEXT, "snd_pcm_writei");
    if (!blocks) return writei(p, data, frames);
    double in = now();
    long said = writei(p, data, frames), left = 0;
    double out = now();
    if (said == -EPIPE) atomic_fetch_add(&dry, 1);
    long n = atomic_load(&many), k = atomic_load(&kept);
    if (said > 0) {
        if (delay) delay(p, &left);
        if (n < BLOCKS) {
            // (the first sample of this block is heard once everything before it has gone out)
            blocks[n] = (Block){in, out, out + (left - said) / 48000.0, k / 2, said, said};
            atomic_store(&many, n + 1);
        }
        if (k + 2 * said <= SAMPLES) {
            memcpy(samples + k, data, 2 * said * sizeof(float));
            atomic_store(&kept, k + 2 * said);
        }
    }
    return said;
}

int snd_pcm_prepare(pcm *p) {
    if (!prepare) prepare = (int (*)(pcm *))dlsym(RTLD_NEXT, "snd_pcm_prepare");
    // (once at the start; every further time it had run dry)
    if (blocks && atomic_load(&many)) atomic_fetch_add(&dry, 1);
    return prepare(p);
}

int snd_pcm_recover(pcm *p, int why, int quiet) {
    if (!recover) recover = (int (*)(pcm *, int, int))dlsym(RTLD_NEXT, "snd_pcm_recover");
    if (blocks) atomic_fetch_add(&dry, 1);
    return recover(p, why, quiet);
}

static void *writes(void *_) {
    char path[1100];
    snprintf(path, sizeof path, "%s/blocks.csv", folder);
    FILE *b = fopen(path, "w");
    snprintf(path, sizeof path, "%s/samples.f32", folder);
    FILE *s = fopen(path, "w");
    long n = 0, k = 0, d = -1;
    while (b && s) {
        usleep(500000);
        for (long to = atomic_load(&many); n < to; n++)
            fprintf(b, "%.6f,%.6f,%.6f,%ld,%ld,%ld,0,0\n", blocks[n].in, blocks[n].out, blocks[n].due, blocks[n].at, blocks[n].frames, blocks[n].said);
        long to = atomic_load(&kept);
        fwrite(samples + k, sizeof(float), to - k, s);
        k = to;
        fflush(b), fflush(s);
        if (atomic_load(&dry) != d) {
            d = atomic_load(&dry);
            snprintf(path, sizeof path, "%s/dry.txt", folder);
            FILE *f = fopen(path, "w");
            if (f) fprintf(f, "%ld\n", d), fclose(f);
        }
    }
    return NULL;
}

__attribute__((constructor)) static void begins(void) {
    const char *where = getenv("LATE_LOG");
    if (!where) return;
    snprintf(folder, sizeof folder, "%s", where);
    // (for this program alone, not for those it starts)
    unsetenv("LD_PRELOAD");
    unsetenv("LATE_LOG");
    writei = (long (*)(pcm *, const void *, unsigned long))dlsym(RTLD_NEXT, "snd_pcm_writei");
    prepare = (int (*)(pcm *))dlsym(RTLD_NEXT, "snd_pcm_prepare");
    recover = (int (*)(pcm *, int, int))dlsym(RTLD_NEXT, "snd_pcm_recover");
    delay = (int (*)(pcm *, long *))dlsym(RTLD_NEXT, "snd_pcm_delay");
    Block *b = malloc(BLOCKS * sizeof(Block));
    samples = malloc(SAMPLES * sizeof(float));
    if (!b || !samples || !writei || !prepare) return;
    memset(b, 1, BLOCKS * sizeof(Block));
    memset(samples, 1, SAMPLES * sizeof(float));
    blocks = b;
    pthread_t one;
    pthread_create(&one, NULL, writes, NULL);
    fprintf(stderr, "every block is written down\n");
}

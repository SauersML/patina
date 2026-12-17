// late.c: lab only. Who is late when there is a hole in the sound? Stands between the sound device and the program and writes down for every block:
// when the device asked, when the program was done, and when the block has to be heard. Beside it runs a clock with the priority of sound that only
// looks whether it is woken in time. Also keeps the samples as the program gave them. The program itself is unchanged.
//   LATE_LOG=folder, SOUND_FRAMES=n (or not: the device's own size)
#include <AudioToolbox/AudioToolbox.h>
#include <CoreAudio/CoreAudio.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <mach/thread_policy.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

#define BLOCKS 60000
#define SAMPLES (48000L * 2 * 240)
#define TICKS 4000
typedef struct { uint64_t in, out, due; double at; UInt32 frames, flags; uint64_t worked; long faults; } Block;
static Block *blocks;
static float *samples;
static struct { uint64_t due, is; } ticks[TICKS];
static atomic_long many, kept, late;
static char folder[1024];
static AURenderCallbackStruct own;

static OSStatus between(void *with, AudioUnitRenderActionFlags *flags, const AudioTimeStamp *when, UInt32 bus, UInt32 frames, AudioBufferList *data) {
    // (memory touched for the first time; the system counts it for the whole program only)
    struct rusage before, after;
    getrusage(RUSAGE_SELF, &before);
    uint64_t worked = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID), in = mach_absolute_time();
    OSStatus done = own.inputProc(own.inputProcRefCon, flags, when, bus, frames, data);
    uint64_t out = mach_absolute_time();
    // (how long it really worked; the rest of the time it waited for somebody)
    worked = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - worked;
    getrusage(RUSAGE_SELF, &after);
    long n = atomic_load(&many), k = atomic_load(&kept);
    if (n < BLOCKS) {
        blocks[n] = (Block){in, out, when->mHostTime, when->mSampleTime, frames, when->mFlags, worked, after.ru_minflt - before.ru_minflt};
        atomic_store(&many, n + 1);
    }
    long more = data->mBuffers[0].mDataByteSize / sizeof(float);
    if (data->mNumberBuffers == 1 && k + more <= SAMPLES) {
        memcpy(samples + k, data->mBuffers[0].mData, more * sizeof(float));
        atomic_store(&kept, k + more);
    }
    return done;
}

static OSStatus set_property(AudioUnit unit, AudioUnitPropertyID what, AudioUnitScope scope, AudioUnitElement element, const void *data, UInt32 size) {
    if (what == kAudioUnitProperty_SetRenderCallback && blocks && data && size == sizeof own && ((const AURenderCallbackStruct *)data)->inputProc) {
        own = *(const AURenderCallbackStruct *)data;
        AURenderCallbackStruct mine = {between, NULL};
        fprintf(stderr, "every block is written down\n");
        return AudioUnitSetProperty(unit, what, scope, element, &mine, sizeof mine);
    }
    return AudioUnitSetProperty(unit, what, scope, element, data, size);
}
__attribute__((used, section("__DATA,__interpose"))) static struct { const void *new_, *old; } swap = {(const void *)set_property, (const void *)AudioUnitSetProperty};

static uint64_t ticks_of(double seconds) {
    mach_timebase_info_data_t base;
    mach_timebase_info(&base);
    return (uint64_t)(seconds * 1e9 * base.denom / base.numer);
}

static void *clock_of_its_own(void *_) {
    thread_time_constraint_policy_data_t how = {(uint32_t)ticks_of(0.005), (uint32_t)ticks_of(0.0002), (uint32_t)ticks_of(0.001), 1};
    kern_return_t r = thread_policy_set(mach_thread_self(), THREAD_TIME_CONSTRAINT_POLICY, (thread_policy_t)&how, THREAD_TIME_CONSTRAINT_POLICY_COUNT);
    fprintf(stderr, "the clock beside it: %d\n", (int)r);
    uint64_t step = ticks_of(0.005), much = ticks_of(0.002), due = mach_absolute_time() + step;
    for (;;) {
        mach_wait_until(due);
        uint64_t is = mach_absolute_time();
        long n = atomic_load(&late);
        if (is - due > much && n < TICKS) {
            ticks[n].due = due;
            ticks[n].is = is;
            atomic_store(&late, n + 1);
        }
        while (due <= is) due += step;
    }
    return NULL;
}

// Always the same piece of work, about a millisecond, every ten: does that take longer now and then, too? Then it's the machine.
#define PIECES 40000
static struct { uint64_t in, out, worked; } pieces[PIECES];
static atomic_long done_pieces;
static float shelf[65536];
static volatile float kept_result;

static void piece(long rounds) {
    float a = 0.1f;
    for (long i = 0; i < rounds; i++) {
        float *x = &shelf[(i * 17) & 65535];
        a = a * 0.997f + *x * 0.01f + 0.001f;
        *x = a;
    }
    kept_result = a;
}

static void *same_work(void *_) {
    thread_time_constraint_policy_data_t how = {(uint32_t)ticks_of(0.010), (uint32_t)ticks_of(0.002), (uint32_t)ticks_of(0.010), 1};
    thread_policy_set(mach_thread_self(), THREAD_TIME_CONSTRAINT_POLICY, (thread_policy_t)&how, THREAD_TIME_CONSTRAINT_POLICY_COUNT);
    // (how many rounds are a millisecond here: the quickest of twenty)
    uint64_t best = UINT64_MAX;
    for (int i = 0; i < 20; i++) {
        uint64_t in = mach_absolute_time();
        piece(100000);
        uint64_t took = mach_absolute_time() - in;
        if (took < best) best = took;
    }
    long rounds = (long)(100000.0 * ticks_of(0.001) / best);
    fprintf(stderr, "the same work: %ld rounds\n", rounds);
    uint64_t step = ticks_of(0.010), due = mach_absolute_time() + step;
    for (long n = 0; n < PIECES; n++) {
        mach_wait_until(due);
        uint64_t worked = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID), in = mach_absolute_time();
        piece(rounds);
        uint64_t out = mach_absolute_time();
        pieces[n].in = in;
        pieces[n].out = out;
        pieces[n].worked = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - worked;
        atomic_store(&done_pieces, n + 1);
        while (due <= out) due += step;
    }
    return NULL;
}

static void *writes(void *_) {
    char path[1100];
    snprintf(path, sizeof path, "%s/blocks.csv", folder);
    FILE *b = fopen(path, "w");
    snprintf(path, sizeof path, "%s/ticks.csv", folder);
    FILE *t = fopen(path, "w");
    snprintf(path, sizeof path, "%s/samples.f32", folder);
    FILE *s = fopen(path, "w");
    snprintf(path, sizeof path, "%s/pieces.csv", folder);
    FILE *p = fopen(path, "w");
    long n = 0, m = 0, k = 0, q = 0;
    mach_timebase_info_data_t base;
    mach_timebase_info(&base);
    double sec = 1e-9 * base.numer / base.denom;
    while (b && t && s && p) {
        usleep(500000);
        for (long to = atomic_load(&many); n < to; n++)
            fprintf(b, "%.6f,%.6f,%.6f,%.1f,%u,%u,%.6f,%ld\n", blocks[n].in * sec, blocks[n].out * sec, blocks[n].due * sec, blocks[n].at, blocks[n].frames, blocks[n].flags, blocks[n].worked * 1e-9, blocks[n].faults);
        for (long to = atomic_load(&late); m < to; m++) fprintf(t, "%.6f,%.6f\n", ticks[m].due * sec, ticks[m].is * sec);
        for (long to = atomic_load(&done_pieces); q < to; q++) fprintf(p, "%.6f,%.6f,%.6f\n", pieces[q].in * sec, pieces[q].out * sec, pieces[q].worked * 1e-9);
        fflush(p);
        long to = atomic_load(&kept);
        fwrite(samples + k, sizeof(float), to - k, s);
        k = to;
        fflush(b), fflush(t), fflush(s);
    }
    return NULL;
}

__attribute__((constructor)) static void begins(void) {
    const char *where = getenv("LATE_LOG"), *want = getenv("SOUND_FRAMES");
    UInt32 frames = want ? (UInt32)atoi(want) : 0;
    snprintf(folder, sizeof folder, "%s", where ? where : "");
    // (for this program alone, not for those it starts)
    unsetenv("DYLD_INSERT_LIBRARIES");
    unsetenv("SOUND_FRAMES");
    unsetenv("LATE_LOG");
    if (frames) {
        AudioObjectPropertyAddress at = {kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
        AudioObjectID device = 0;
        UInt32 size = sizeof device, is = 0;
        OSStatus a = AudioObjectGetPropertyData(kAudioObjectSystemObject, &at, 0, NULL, &size, &device);
        at.mSelector = kAudioDevicePropertyBufferFrameSize;
        OSStatus b = AudioObjectSetPropertyData(device, &at, 0, NULL, sizeof frames, &frames);
        size = sizeof is;
        AudioObjectGetPropertyData(device, &at, 0, NULL, &size, &is);
        fprintf(stderr, "the device asks for %u samples at a time (%d %d)\n", is, (int)a, (int)b);
    }
    if (!folder[0]) return;
    blocks = malloc(BLOCKS * sizeof(Block));
    samples = malloc(SAMPLES * sizeof(float));
    if (!blocks || !samples) { blocks = NULL; return; }
    // (touched once, so that the sound's own thread never has to wait for memory)
    memset(blocks, 1, BLOCKS * sizeof(Block));
    memset(samples, 1, SAMPLES * sizeof(float));
    pthread_t one;
    pthread_create(&one, NULL, writes, NULL);
    pthread_create(&one, NULL, clock_of_its_own, NULL);
    if (getenv("SAME_WORK")) pthread_create(&one, NULL, same_work, NULL);
}

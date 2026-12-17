// frames.c: lab only. The sound device of the film's Mac asks this program for SOUND_FRAMES samples at a time instead of 512. That is a setting of the
// device for one program, the same that a user picks in other music programs. Nothing of the program itself is changed.
#include <CoreAudio/CoreAudio.h>
#include <stdio.h>
#include <stdlib.h>

__attribute__((constructor)) static void larger(void) {
    const char *want = getenv("SOUND_FRAMES");
    if (!want) return;
    UInt32 frames = (UInt32)atoi(want);
    // (for this program alone, not for those it starts)
    unsetenv("DYLD_INSERT_LIBRARIES");
    unsetenv("SOUND_FRAMES");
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

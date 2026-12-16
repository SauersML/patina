// Opens the window of "Patina Test" five times in a real window while a note sounds, and closes it again.
// usage: open_close PICTURE.png      ends with 1 if anything is missing or the picture is blank
#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioToolbox.h>
#import <AudioUnit/AUCocoaUIView.h>
#import <objc/runtime.h>

static AudioUnit unit;
static Float64 played = 0;
static float loudest = 0;

static BOOL render(void) {
    struct { AudioBufferList list; AudioBuffer more; } out = {{2, {{1, 512 * 4, NULL}}}, {1, 512 * 4, NULL}};
    AudioTimeStamp at = {.mSampleTime = played, .mFlags = kAudioTimeStampSampleTimeValid};
    AudioUnitRenderActionFlags flags = 0;
    if (AudioUnitRender(unit, &flags, &at, 0, 512, &out.list)) return NO;
    played += 512;
    for (int i = 0; i < 512; i++) loudest = fmaxf(loudest, fabsf(((float *)out.list.mBuffers[0].mData)[i]));
    return YES;
}

// Lets the window live for `seconds`, as a host does: events, drawing, and sound beside it.
static BOOL live(double seconds) {
    NSDate *end = [NSDate dateWithTimeIntervalSinceNow:seconds];
    while (end.timeIntervalSinceNow > 0) {
        @autoreleasepool {
            NSDate *soon = [NSDate dateWithTimeIntervalSinceNow:0.01];
            NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:soon inMode:NSDefaultRunLoopMode dequeue:YES];
            if (event) [NSApp sendEvent:event];
            if (!render()) return NO;
        }
    }
    return YES;
}

static int no(const char *why, int round) {
    printf("NO   round %d: %s\n", round, why);
    return 1;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        [NSApp finishLaunching];
        AudioComponentDescription d = {'aumu', 'Ptst', 'Saur', 0, 0};
        AudioComponent found = AudioComponentFindNext(NULL, &d);
        if (!found || AudioComponentInstanceNew(found, &unit) || AudioUnitInitialize(unit)) return no("the plug-in doesn't open", 0);
        size_t colours = 0;
        for (int round = 1; round <= 5; round++) {
            @autoreleasepool {
                AudioUnitCocoaViewInfo view;
                UInt32 size = sizeof view;
                if (AudioUnitGetProperty(unit, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, &view, &size)) return no("it offers no window", round);
                NSBundle *from = [NSBundle bundleWithURL:(__bridge_transfer NSURL *)view.mCocoaAUViewBundleLocation];
                Class factory = [from classNamed:(__bridge_transfer NSString *)view.mCocoaAUViewClass[0]];
                NSView *panel = [(id<AUCocoaUIBase>)[factory new] uiViewForAudioUnit:unit withSize:NSMakeSize(0, 0)];
                if (!panel || panel.frame.size.width < 100 || panel.frame.size.height < 100) return no("the panel is missing or tiny", round);
                NSWindow *window = [[NSWindow alloc] initWithContentRect:panel.frame styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                                                 backing:NSBackingStoreBuffered defer:NO];
                window.releasedWhenClosed = NO;
                window.contentView = panel;
                [window makeKeyAndOrderFront:nil];
                MusicDeviceMIDIEvent(unit, 0x90, 40 + round, 100, 0);
                if (!live(1.0)) return no("the sound stopped with the window open", round);
                NSBitmapImageRep *shot = [panel bitmapImageRepForCachingDisplayInRect:panel.bounds];
                [panel cacheDisplayInRect:panel.bounds toBitmapImageRep:shot];
                NSMutableSet *seen = [NSMutableSet set];
                for (NSInteger y = 0; y < shot.pixelsHigh; y += 7)
                    for (NSInteger x = 0; x < shot.pixelsWide; x += 7) {
                        NSUInteger p[5] = {0};
                        [shot getPixel:p atX:x y:y];
                        [seen addObject:@(p[0] << 16 | p[1] << 8 | p[2])];
                    }
                colours = seen.count;
                if (round == 5) [[shot representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:@(argv[1]) atomically:YES];
                printf("     round %d: %s, %.0f x %.0f, %zu colours\n", round, class_getName([panel class]), panel.frame.size.width, panel.frame.size.height, colours);
                window.contentView = [NSView new];
                panel = nil;
                [window close];
                MusicDeviceMIDIEvent(unit, 0x80, 40 + round, 0, 0);
            }
            if (!live(0.3)) return no("the sound stopped after the window closed", round);
            if (colours < 50) return no("the panel is blank", round);
        }
        if (loudest < 1e-4) return no("silent", 5);
        AudioUnitUninitialize(unit);
        AudioComponentInstanceDispose(unit);
        printf("YES  opened and closed five times, a note sounding each time (peak %.3f)\n", loudest);
    }
    return 0;
}

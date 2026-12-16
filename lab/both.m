// Opens Patina and Patina Test in one process, as one song with both does, and tells whose code draws which window.
#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioToolbox.h>
#import <AudioUnit/AUCocoaUIView.h>
#import <dlfcn.h>
#import <objc/runtime.h>

static NSString *home(IMP code) {
    Dl_info info;
    return dladdr((void *)code, &info) ? [NSString stringWithUTF8String:info.dli_fname] : @"?";
}

static BOOL show(OSType subtype, NSString *bundle) {
    AudioComponentDescription d = {'aumu', subtype, 'Saur', 0, 0};
    AudioComponent found = AudioComponentFindNext(NULL, &d);
    CFStringRef name = NULL;
    AudioUnit unit = NULL;
    if (!found || AudioComponentCopyName(found, &name) || AudioComponentInstanceNew(found, &unit) || AudioUnitInitialize(unit)) {
        printf("NO   %s could not be opened\n", bundle.UTF8String);
        return NO;
    }
    AudioUnitCocoaViewInfo view;
    UInt32 size = sizeof view;
    if (AudioUnitGetProperty(unit, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, &view, &size)) {
        printf("NO   %s offers no window\n", bundle.UTF8String);
        return NO;
    }
    NSBundle *from = [NSBundle bundleWithURL:(__bridge NSURL *)view.mCocoaAUViewBundleLocation];
    Class factory = [from classNamed:(__bridge NSString *)view.mCocoaAUViewClass[0]];
    NSView *panel = [(id<AUCocoaUIBase>)[factory new] uiViewForAudioUnit:unit withSize:NSMakeSize(0, 0)];
    NSString *drawn = panel ? home(class_getMethodImplementation([panel class], @selector(drawRect:))) : @"nobody";
    BOOL right = [drawn containsString:[NSString stringWithFormat:@"/%@.component/", bundle]];
    printf("%s %s | host sees \"%s\" | factory %s | window %s, %.0f x %.0f, drawn by %s\n", right ? "YES " : "NO  ", bundle.UTF8String,
           [(__bridge NSString *)name UTF8String], class_getName(factory), class_getName([panel class]), panel.frame.size.width,
           panel.frame.size.height, [drawn componentsSeparatedByString:@"/Components/"].lastObject.UTF8String);
    return right;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        BOOL one = show('Ptna', @"Patina"), two = show('Ptst', @"Patina Test");
        return one && two ? 0 : 1;
    }
}

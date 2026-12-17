// The AU's custom view. kAudioUnitProperty_CocoaUI hands the host a factory
// class name; the host instantiates it and calls uiViewForAudioUnit:, and we
// answer with the shared panel (src/editor.rs) in an NSView (src/mac_view.rs).
//
// Getting this to work out of process (how Logic always hosts AUs) took two
// things that are easy to get wrong:
//   1. AUCocoaUIBase declares interfaceVersion AND uiViewForAudioUnit: as
//      INSTANCE methods. Register interfaceVersion on the metaclass and the
//      bridge's conformance check fails, so it never calls the factory.
//   2. The view lives in the host's process and the engine in Logic's hosting
//      service. So the panel drives parameters through the AudioUnit proxy API
//      (which bridges across the process boundary), never touching the engine
//      directly.
//
// The factory itself is a compiled ObjC class (src/au/factory.m) so the
// host can resolve it by name through the bundle.

#![allow(non_snake_case)]

use parking_lot::Mutex;
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use super::ffi::{cfstring, kAudioUnitProperty_ClassInfo, noErr, CFPropertyListRef, CFRelease, CFStringRef, OSStatus};
use super::{from_host, saved_text, to_host};
use crate::editor::{ParamHost, PANEL};
use crate::host_params::{param_defs, ParamDef};
use crate::mac_view::{class, guard, View};
use crate::macros::Wiring;

/// Private property carrying the [pointer, pid] handshake to the in-process
/// view. Apple reserves IDs below 64000; this sits in the third-party range.
pub const PROP_PATINA_UNIT: u32 = 64001;

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioUnitGetParameter(
        unit: *mut c_void,
        param: u32,
        scope: u32,
        elem: u32,
        out_value: *mut f32,
    ) -> OSStatus;
    fn AudioUnitSetParameter(
        unit: *mut c_void,
        param: u32,
        scope: u32,
        elem: u32,
        value: f32,
        buffer_offset: u32,
    ) -> OSStatus;
    fn AudioUnitGetProperty(
        unit: *mut c_void,
        property: u32,
        scope: u32,
        elem: u32,
        out_data: *mut c_void,
        io_size: *mut u32,
    ) -> OSStatus;
    fn AUEventListenerNotify(
        listener: *mut c_void,
        object: *mut c_void,
        event: *const AudioUnitEvent,
    ) -> OSStatus;
}

// --- AU event notifications (parameter changes + gestures) -------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioUnitParameterRef {
    mAudioUnit: *mut c_void,
    mParameterID: u32,
    mScope: u32,
    mElement: u32,
}

#[repr(C)]
struct AudioUnitEvent {
    mEventType: u32,
    mArgument: AudioUnitParameterRef,
}

// --- Bundle location for AudioUnitCocoaViewInfo ------------------------------

#[repr(C)]
struct DlInfo {
    dli_fname: *const c_char,
    dli_fbase: *mut c_void,
    dli_sname: *const c_char,
    dli_saddr: *mut c_void,
}

extern "C" {
    fn dladdr(addr: *const c_void, info: *mut DlInfo) -> i32;
    fn CFURLCreateWithFileSystemPath(
        alloc: *const c_void,
        path: CFStringRef,
        style: isize, // kCFURLPOSIXPathStyle = 0
        is_directory: u8,
    ) -> *const c_void;
}

/// Path of the bundle containing this code:
/// .../Patina.component/Contents/MacOS/Patina -> .../Patina.component
fn bundle_path() -> Option<String> {
    unsafe {
        let mut info: DlInfo = std::mem::zeroed();
        if dladdr(bundle_path as *const c_void, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let dylib = std::ffi::CStr::from_ptr(info.dli_fname)
            .to_string_lossy()
            .into_owned();
        let p = std::path::Path::new(&dylib);
        Some(
            p.parent()?
                .parent()?
                .parent()?
                .to_string_lossy()
                .into_owned(),
        )
    }
}

// ---------------------------------------------------------------------------
// ParamHost over the AU's parameter atomics
// ---------------------------------------------------------------------------

/// Parameters are driven through the standard AudioUnit C API on the
/// `audio_unit` the host handed the view. That handle is a real, possibly
/// cross-process proxy: out of process, the view lives in the host's UI
/// process while the engine runs in AUHostingService, and Get/SetParameter
/// bridge between them. So the view never touches the engine directly, and
/// sees the knobs as every host does (`to_host`). The macros it reads from the
/// state that a host saves: no parameter says which knobs one moves.
struct AuParamHost {
    au: *mut c_void,
    defs: Vec<ParamDef>,
    /// As `look_again` last found them.
    wiring: Mutex<Wiring>,
}
unsafe impl Send for AuParamHost {}
unsafe impl Sync for AuParamHost {}

impl AuParamHost {
    fn new(au: *mut c_void) -> Self {
        let host = Self { au, defs: param_defs(), wiring: Mutex::default() };
        host.look_again();
        host
    }

    fn notify(&self, event_type: u32, index: usize) {
        let event = AudioUnitEvent {
            mEventType: event_type,
            mArgument: AudioUnitParameterRef {
                mAudioUnit: self.au,
                mParameterID: index as u32,
                mScope: 0,
                mElement: 0,
            },
        };
        unsafe { AUEventListenerNotify(null_mut(), self.au, &event) };
    }
}

impl ParamHost for AuParamHost {
    fn get(&self, index: usize) -> f32 {
        let mut value = 0.0f32;
        unsafe { AudioUnitGetParameter(self.au, index as u32, 0, 0, &mut value) };
        from_host(&self.defs[index], value)
    }
    fn set(&self, index: usize, value: f32) {
        let value = to_host(&self.defs[index], value);
        unsafe { AudioUnitSetParameter(self.au, index as u32, 0, 0, value, 0) };
        // Let the host observe the change for automation recording.
        self.notify(0, index); // kAudioUnitEvent_ParameterValueChange
    }
    fn begin_gesture(&self, index: usize) {
        self.notify(1, index); // Begin
    }
    fn end_gesture(&self, index: usize) {
        self.notify(2, index); // End
    }
    fn wiring(&self) -> Wiring {
        *self.wiring.lock()
    }
    fn look_again(&self) -> bool {
        let mut state: CFPropertyListRef = null();
        let mut size = size_of::<CFPropertyListRef>() as u32;
        let text = unsafe {
            let out = &mut state as *mut CFPropertyListRef as *mut c_void;
            let status = AudioUnitGetProperty(self.au, kAudioUnitProperty_ClassInfo, 0, 0, out, &mut size);
            if status != noErr || state.is_null() {
                return false;
            }
            let text = saved_text(state);
            CFRelease(state);
            text
        };
        let Some(text) = text else { return false };
        let now = Wiring::of_state(&text).unwrap_or_default();
        std::mem::replace(&mut *self.wiring.lock(), now) != now
    }
}

// ---------------------------------------------------------------------------
// The CocoaUI factory
// ---------------------------------------------------------------------------

/// The class in src/au/factory.m. The host resolves it by name through the
/// bundle (Info.plist NSPrincipalClass names this same string), so it has to
/// match exactly and must not move with the crate version. A test build has
/// its own: with one name, whichever plugin came second in a process would
/// open its window with the other one's code.
pub fn factory_class_name() -> String {
    let test = if super::TEST_BUILD { "Test" } else { "" };
    format!("Patina{test}AUViewFactory")
}

extern "C" {
    /// Defined in src/au/factory.m purely so the linker keeps that object
    /// file — and with it the PatinaAUViewFactory class the host resolves
    /// by name.
    fn patina_au_factory_anchor();
}

/// Entry point for the compiled Objective-C factory (src/au/factory.m).
/// Returns an NSView with retain count 1, AUTORELEASED — that is the exact
/// wording of the AUCocoaUIBase contract in AUCocoaUIView.h: "Each view
/// must be returned with a retain count of 1 and autoreleased. It is the
/// client's responsibility to retain the returned view and to release the
/// view when it's no longer needed." Handing back a bare +1 meant that
/// -dealloc NEVER ran, and every open of the panel leaked it whole.
#[no_mangle]
pub unsafe extern "C" fn patina_au_create_view(audio_unit: *mut c_void) -> *mut c_void {
    guard(null_mut(), || {
        if audio_unit.is_null() {
            return null_mut();
        }
        let host = Arc::new(AuParamHost::new(audio_unit));
        let knobs = host.defs.len();
        View::new(&PANEL, host, knobs).map_or(null_mut(), |view| view.autoreleased())
    })
}

/// Build the (bundle URL, view class name) pair for
/// kAudioUnitProperty_CocoaUI. Returns None if the bundle path can't be
/// resolved (the host then uses its generic view).
pub fn cocoa_view_info() -> Option<(*const c_void, CFStringRef)> {
    unsafe { patina_au_factory_anchor() };
    if class(&factory_class_name()).is_null() {
        return None;
    }
    let path = bundle_path()?;
    unsafe {
        let cf_path = cfstring(&path);
        let url = CFURLCreateWithFileSystemPath(null(), cf_path, 0, 1);
        CFRelease(cf_path);
        if url.is_null() {
            return None;
        }
        Some((url, cfstring(&factory_class_name())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au::ffi::*;
    use crate::au::{PatinaAUFactory, AU_MANUFACTURER, AU_TYPE};
    use crate::host_params::state_text;

    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        fn AudioComponentRegister(
            desc: *const AudioComponentDescription,
            name: CFStringRef,
            version: u32,
            factory: extern "C" fn(*const AudioComponentDescription) -> *mut AudioComponentPlugInInterface,
        ) -> *mut c_void;
        fn AudioComponentInstanceNew(component: *mut c_void, instance: *mut *mut c_void) -> OSStatus;
        fn AudioComponentInstanceDispose(instance: *mut c_void) -> OSStatus;
        fn AudioUnitSetProperty(
            unit: *mut c_void,
            property: u32,
            scope: u32,
            elem: u32,
            data: *const c_void,
            size: u32,
        ) -> OSStatus;
        fn CFDictionaryCreateMutableCopy(
            alloc: *const c_void,
            capacity: CFIndex,
            dict: CFDictionaryRef,
        ) -> CFMutableDictionaryRef;
    }

    /// A unit as a host gets it from the system.
    fn on_trial(subtype: &[u8; 4]) -> *mut c_void {
        let kind = AudioComponentDescription {
            componentType: AU_TYPE,
            componentSubType: fourcc(subtype),
            componentManufacturer: AU_MANUFACTURER,
            componentFlags: 0,
            componentFlagsMask: 0,
        };
        let mut au: *mut c_void = null_mut();
        unsafe {
            let component = AudioComponentRegister(&kind, cfstring("Sauers: Patina on trial"), 1, PatinaAUFactory);
            assert!(!component.is_null());
            assert_eq!(AudioComponentInstanceNew(component, &mut au), noErr);
        }
        au
    }

    /// Open a project in `au` that has `text` for its sound.
    unsafe fn load(au: *mut c_void, text: &str) {
        let (mut saved, mut size): (CFPropertyListRef, _) = (null(), size_of::<CFPropertyListRef>() as u32);
        let out = &mut saved as *mut CFPropertyListRef as *mut c_void;
        assert_eq!(AudioUnitGetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, out, &mut size), noErr);
        let project = CFDictionaryCreateMutableCopy(kCFAllocatorDefault, 0, saved);
        let (key, data) = (cfstring("data"), CFDataCreate(kCFAllocatorDefault, text.as_ptr(), text.len() as CFIndex));
        CFDictionarySetValue(project, key, data);
        let given = &project as *const CFMutableDictionaryRef as *const c_void;
        assert_eq!(AudioUnitSetProperty(au, kAudioUnitProperty_ClassInfo, 0, 0, given, size), noErr);
        for done in [saved, project as CFTypeRef, key, data] {
            CFRelease(done);
        }
    }

    /// The panel has the macros of the sound that plays, also when the next one
    /// has every knob where the last one had it. Through the system's own calls.
    #[test]
    fn the_panel_has_the_macros_of_the_sound() {
        let au = on_trial(b"Pmac");
        let host = AuParamHost::new(au);
        let knobs = || (0..host.defs.len()).map(|i| host.get(i)).collect::<Vec<_>>();
        let stood = knobs();
        assert!(host.wiring().is_empty());
        let load = |patch: &str| {
            let wiring = Wiring::of_patch(patch).unwrap();
            unsafe { load(au, &state_text(&host.defs, |i| host.defs[i].default_value(), &wiring)) };
            wiring
        };
        for patch in [
            "macro growl cutoff=200..6000",
            "macro growl cutoff=200..9000",
            "macro shine resonance=0..1\nmacro growl cutoff=200..9000",
            "",
        ] {
            let wiring = load(patch);
            assert!(host.look_again(), "`{patch}` went unseen");
            assert_eq!(host.wiring(), wiring);
            assert_eq!(knobs(), stood);
            assert!(!host.look_again(), "`{patch}` was new twice");
        }
        load("macro growl cutoff=200..6000");
        let late = AuParamHost::new(au);
        assert_eq!(late.wiring().macros().count(), 1, "a window that opens later");
        assert_eq!(unsafe { AudioComponentInstanceDispose(au) }, noErr);
    }

    /// The panel shows and turns every knob in its own unit, whatever the host
    /// has of it (`to_host`). Through the system's own calls, as in Logic.
    #[test]
    fn the_panel_has_its_knobs_in_their_own_units() {
        let au = on_trial(b"Ptry");
        let host = AuParamHost::new(au);
        for (index, def) in host.defs.iter().enumerate() {
            let reads = |want: f32, when: &str| {
                let got = host.get(index);
                assert!((got - want).abs() <= 1e-5 * want.abs(), "`{}` reads {got} {when}, not {want}", def.id());
            };
            reads(def.default_value(), "at the start");
            if let ParamDef::Float(_) = def {
                let want = def.param().midi_value(0.3);
                host.set(index, want);
                reads(want, "after a turn");
            }
        }
        assert_eq!(unsafe { AudioComponentInstanceDispose(au) }, noErr);
    }
}

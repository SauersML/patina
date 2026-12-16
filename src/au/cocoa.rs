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

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use super::ffi::{
    cfstring, cfstring_to_string, kAudioUnitProperty_PresentPreset, noErr, AUPreset, CFRelease, CFStringRef, OSStatus,
};
use crate::editor::{ParamHost, PANEL};
use crate::mac_view::{class, guard, View};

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
    fn AudioUnitSetProperty(
        unit: *mut c_void,
        property: u32,
        scope: u32,
        elem: u32,
        data: *const c_void,
        size: u32,
    ) -> OSStatus;
    fn AUParameterListenerNotify(
        listener: *mut c_void,
        object: *mut c_void,
        parameter: *const AudioUnitParameterRef,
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
/// bridge between them. So the view never touches the engine directly.
struct AuParamHost {
    au: *mut c_void,
}
unsafe impl Send for AuParamHost {}
unsafe impl Sync for AuParamHost {}

impl AuParamHost {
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

    /// The preset with this number and name is present now. From 0 on it is
    /// the factory's, and the Audio Unit turns every knob to it (mod.rs).
    fn set_preset(&self, number: i32, name: &str) -> bool {
        const SIZE: u32 = size_of::<AUPreset>() as u32;
        unsafe {
            let preset = AUPreset { presetNumber: number, presetName: cfstring(name) };
            let data = &preset as *const AUPreset as *const c_void;
            let status = AudioUnitSetProperty(self.au, kAudioUnitProperty_PresentPreset, 0, 0, data, SIZE);
            CFRelease(preset.presetName);
            status == noErr
        }
    }
}

impl ParamHost for AuParamHost {
    fn get(&self, index: usize) -> f32 {
        let mut value = 0.0f32;
        unsafe { AudioUnitGetParameter(self.au, index as u32, 0, 0, &mut value) };
        value
    }
    fn set(&self, index: usize, value: f32) {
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

    fn sound(&self) -> Option<String> {
        let mut preset = AUPreset { presetNumber: -1, presetName: null() };
        let mut size = size_of::<AUPreset>() as u32;
        let name = unsafe {
            let data = &mut preset as *mut AUPreset as *mut c_void;
            let status = AudioUnitGetProperty(self.au, kAudioUnitProperty_PresentPreset, 0, 0, data, &mut size);
            if status != noErr || preset.presetName.is_null() {
                return None;
            }
            let name = cfstring_to_string(preset.presetName);
            CFRelease(preset.presetName);
            name
        };
        (name != super::NO_NAME).then_some(name)
    }

    fn set_sound(&self, name: Option<&str>) {
        self.set_preset(-1, name.unwrap_or(super::NO_NAME));
    }

    fn pick(&self, place: usize) -> bool {
        const ANY: u32 = u32::MAX; // kAUParameterListener_AnyParameter
        let name = crate::patch::FACTORY[place].0;
        let picked = self.set_preset(place as i32, name);
        if picked {
            // The host's own knobs are to follow
            let all = AudioUnitParameterRef { mAudioUnit: self.au, mParameterID: ANY, mScope: 0, mElement: 0 };
            unsafe { AUParameterListenerNotify(null_mut(), null_mut(), &all) };
        }
        picked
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
        let host = Arc::new(AuParamHost { au: audio_unit });
        let knobs = crate::host_params::param_defs().len();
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
        super::ffi::CFRelease(cf_path);
        if url.is_null() {
            return None;
        }
        Some((url, cfstring(&factory_class_name())))
    }
}

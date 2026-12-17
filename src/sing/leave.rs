// Whether the system lets Patina listen.
//
// Only a Mac is asked. Elsewhere it shows when the microphone is opened.

/// Has nobody been asked yet? Looking that up asks nobody anything. (And once they have
/// answered, this goes on saying so until Patina has asked itself, below.)
#[cfg(target_os = "macos")]
pub fn is_open() -> bool {
    use objc2::{class, msg_send};
    // SAFETY: a class method of AVFoundation, which is linked below. It takes a string and
    // gives an NSInteger, on any thread.
    let said: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
    said == 0
}

/// May Patina listen? If nobody has been asked yet, macOS asks now, and this waits for the
/// answer. After that it's what they answered, and nobody is asked again.
#[cfg(target_os = "macos")]
pub fn is_given() -> bool {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2::{class, msg_send};
    if !can_ask() {
        return true;
    }
    let (tell, told) = std::sync::mpsc::channel();
    let answer = RcBlock::new(move |given: Bool| {
        let _ = tell.send(given.as_bool());
    });
    // SAFETY: as above. The block is copied there, may come on any thread, and holds only
    // the sender.
    unsafe {
        let _: () = msg_send![
            class!(AVCaptureDevice),
            requestAccessForMediaType: AVMediaTypeAudio,
            completionHandler: &*answer
        ];
    }
    drop(answer);
    told.recv().unwrap_or(true)
}

/// Is Patina an app that says what it wants the microphone for? macOS ends a program that
/// asks without saying it. (Started from a terminal it may listen when the terminal may.)
#[cfg(target_os = "macos")]
fn can_ask() -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{class, msg_send_id};
    use objc2_foundation::NSString;
    let key = NSString::from_str("NSMicrophoneUsageDescription");
    // SAFETY: both methods are Foundation's, and either may give nothing.
    unsafe {
        let app: Option<Retained<NSObject>> = msg_send_id![class!(NSBundle), mainBundle];
        let says: Option<Retained<NSObject>> = app.and_then(|app| msg_send_id![&app, objectForInfoDictionaryKey: &*key]);
        says.is_some()
    }
}

#[cfg(target_os = "macos")]
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeAudio: &'static objc2_foundation::NSString;
}

#[cfg(not(target_os = "macos"))]
pub fn is_open() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn is_given() -> bool {
    true
}

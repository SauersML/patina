// Whether the system lets Patina listen.
//
// Only a Mac is asked. Elsewhere it shows when the microphone is opened.
//
// An app says in its Info.plist what it wants the microphone for, and macOS ends one that
// listens without having said it. But with that sentence macOS asks as soon as the app plays
// on an output that has inputs too, long before anybody sings. Ours leaves it out for now
// (scripts/bundle-app.sh), so it doesn't listen, and nobody is asked. What is here works
// again once the sentence is there.

pub const NOT_YET: &str = "the Mac app can't listen yet";
/// They said no when macOS asked, perhaps long ago, and it doesn't ask again.
pub const REFUSED: &str = "Patina isn't allowed to listen. You can change that in System Settings, \
     Privacy & Security, Microphone; then open Patina once more";

/// Has nobody been asked yet? Looking that up asks nobody anything. (And once they have
/// answered, this goes on saying so until Patina has asked itself, below.)
#[cfg(target_os = "macos")]
pub fn is_open() -> bool {
    use objc2::{class, msg_send};
    // SAFETY: a class method of AVFoundation, which is linked below. It takes a string and
    // gives an NSInteger, on any thread.
    let said: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
    can_listen() && said == 0
}

/// May Patina listen, and if not, why? If nobody has been asked yet, macOS asks now, and this
/// waits for the answer. After that it's what they answered, and nobody is asked again.
#[cfg(target_os = "macos")]
pub fn to_listen() -> Result<(), &'static str> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2::{class, msg_send};
    if !can_listen() {
        return Err(NOT_YET);
    }
    if !says(WHAT_FOR) {
        return Ok(());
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
    if told.recv().unwrap_or(true) { Ok(()) } else { Err(REFUSED) }
}

/// Can this program listen at all? As an app only if it says what for. (Without an app
/// around it, it was started from a terminal, and then the terminal is the one that's asked.)
#[cfg(target_os = "macos")]
pub fn can_listen() -> bool {
    says(WHAT_FOR) || !says("CFBundleIdentifier")
}

#[cfg(target_os = "macos")]
const WHAT_FOR: &str = "NSMicrophoneUsageDescription";

/// Is this in the Info.plist?
#[cfg(target_os = "macos")]
fn says(key: &str) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{class, msg_send_id};
    use objc2_foundation::NSString;
    let key = NSString::from_str(key);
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
pub fn to_listen() -> Result<(), &'static str> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn can_listen() -> bool {
    true
}

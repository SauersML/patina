// Whether the system lets Patina listen. Looking that up asks nobody anything.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leave {
    /// Nobody has been asked yet.
    Open,
    Refused,
    Given,
}

/// Only a Mac says it beforehand. Elsewhere it shows when the microphone is opened.
#[cfg(not(target_os = "macos"))]
pub fn to_listen() -> Leave {
    Leave::Given
}

#[cfg(target_os = "macos")]
pub fn to_listen() -> Leave {
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }
    // SAFETY: a class method of AVFoundation, which is linked above. It takes a string and
    // gives an NSInteger, on any thread.
    let said: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
    match said {
        0 => Leave::Open,
        3 => Leave::Given,
        // (by its owner, or by whoever looks after this computer)
        _ => Leave::Refused,
    }
}

// src/finder.rs
//
// A song that is double-clicked in the Finder, or dropped on Patina in the Dock. macOS
// doesn't name it on the command line: it sends the app an event, to one that is open
// and to one that it starts for this. The usual way to hear of it is the application's
// delegate, but that is winit's, which takes no other and doesn't pass the event on. So
// Patina asks for the event itself.

use eframe::egui;
use objc2::rc::Retained;
use objc2::{declare_class, msg_send, msg_send_id, mutability, sel, ClassType, DeclaredClass};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
};
use parking_lot::Mutex;

/// The song that waits to be opened, and the window that opens it, once it is there.
static WAITS: Mutex<(Option<String>, Option<egui::Context>)> = Mutex::new((None, None));

/// "Open these documents", in the four letters of Apple's events, and where in it they are.
const CORE: u32 = u32::from_be_bytes(*b"aevt");
const OPEN: u32 = u32::from_be_bytes(*b"odoc");
const THESE: u32 = u32::from_be_bytes(*b"----");

declare_class!(
    struct Door;

    // SAFETY: an NSObject may be inherited from, and this one keeps nothing.
    unsafe impl ClassType for Door {
        type Super = NSObject;
        type Mutability = mutability::InteriorMutable;
        const NAME: &'static str = "PatinaDoor";
    }

    impl DeclaredClass for Door {}

    unsafe impl NSObjectProtocol for Door {}

    unsafe impl Door {
        // (AppKit has put its own answer to the event in place by now, and this one
        // takes its place. The first event comes after this.)
        #[method(willLaunch:)]
        fn will_launch(&self, _: &NSNotification) {
            // SAFETY: the method below takes what this event brings, and the door is
            // never freed.
            unsafe {
                let events = NSAppleEventManager::sharedAppleEventManager();
                let _: () = msg_send![
                    &*events,
                    setEventHandler: self,
                    andSelector: sel!(open:reply:),
                    forEventClass: CORE,
                    andEventID: OPEN
                ];
            }
        }

        #[method(open:reply:)]
        fn open(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            // (one song at a time: of several, the first)
            // SAFETY: a list counts from one, and gives nothing where nothing is.
            let path = unsafe {
                let these: Option<Retained<NSAppleEventDescriptor>> =
                    msg_send_id![event, paramDescriptorForKeyword: THESE];
                these.and_then(|these| these.descriptorAtIndex(1)?.fileURLValue()?.path())
            };
            write_down(&format!("gets {path:?}"));
            let mut waits = WAITS.lock();
            if let Some(path) = path {
                waits.0 = Some(path.to_string());
            }
            if let Some(window) = &waits.1 {
                window.request_repaint();
            }
        }
    }
);

/// Lab only: what happens in which program, and when.
pub fn write_down(what: &str) {
    use std::io::Write;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let file = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/patina-clicked.txt");
    let _ = file.and_then(|mut file| writeln!(file, "{now:.3} {} {what}", std::process::id()));
}

/// To be called before winit runs.
pub fn listen() {
    write_down("starts");
    // SAFETY: the method takes a notification, and the door is never freed.
    unsafe {
        let door: Retained<Door> = msg_send_id![super(Door::alloc().set_ivars(())), init];
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &door,
            sel!(willLaunch:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
        std::mem::forget(door);
    }
}

/// This window wakes up when a song comes.
pub fn wake(window: &egui::Context) {
    WAITS.lock().1 = Some(window.clone());
}

/// The song that has come since this was last asked.
pub fn song() -> Option<String> {
    WAITS.lock().0.take()
}

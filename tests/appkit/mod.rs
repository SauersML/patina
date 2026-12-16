//! What the tests of a plug-in's window need of AppKit: a real NSWindow with the panel in it, the mouse, and pictures.
//! On the main thread only.

#![allow(dead_code)]

use std::ffi::{c_char, c_void, CString};
use std::ptr::null_mut;

pub type Id = *mut c_void;
pub type Sel = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect {
    pub origin: Point,
    pub width: f64,
    pub height: f64,
}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    pub fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_initWeak(slot: *mut Id, object: Id) -> Id;
    fn objc_loadWeakRetained(slot: *mut Id) -> Id;
    fn objc_destroyWeak(slot: *mut Id);
    fn objc_release(object: Id);
}
#[link(name = "AppKit", kind = "framework")]
extern "C" {}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
}

pub fn class(name: &str) -> Id {
    let name = CString::new(name).unwrap();
    unsafe { objc_getClass(name.as_ptr()) }
}
pub fn sel(name: &str) -> Sel {
    let name = CString::new(name).unwrap();
    unsafe { sel_registerName(name.as_ptr()) }
}
/// `[object name: arguments...]`, with the types of the arguments and of the answer.
macro_rules! send {
    ($object:expr, $name:expr $(, $value:expr => $kind:ty)* ; $answer:ty) => {{
        let call: unsafe extern "C" fn($crate::appkit::Id, $crate::appkit::Sel $(, $kind)*) -> $answer =
            std::mem::transmute($crate::appkit::objc_msgSend as *const std::ffi::c_void);
        call($object, $crate::appkit::sel($name) $(, $value)*)
    }};
}

/// What AppKit does between two events: timers run, and what was let go of goes.
pub unsafe fn pooled<R>(f: impl FnOnce() -> R) -> R {
    let pool = objc_autoreleasePoolPush();
    let result = f();
    objc_autoreleasePoolPop(pool);
    result
}
pub unsafe fn wait(seconds: f64) {
    pooled(|| CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 0));
}

/// The pixels of a picture, row by row, and how many a row has.
pub unsafe fn pixels(picture: Id) -> (Vec<u32>, usize) {
    let row = send!(picture, "bytesPerRow"; isize) as usize / 4;
    let len = row * send!(picture, "pixelsHigh"; isize) as usize;
    (std::slice::from_raw_parts(send!(picture, "bitmapData"; *const u32), len).to_vec(), row)
}

/// Keep a picture as a PNG where PATINA_PICTURE says, if it does.
pub unsafe fn keep(picture: Id) {
    let Ok(path) = std::env::var("PATINA_PICTURE") else {
        return;
    };
    let png = send!(picture, "representationUsingType:properties:",
        4 => usize, send!(class("NSDictionary"), "dictionary"; Id) => Id; Id);
    let (bytes, len) = (send!(png, "bytes"; *const u8), send!(png, "length"; usize));
    std::fs::write(path, std::slice::from_raw_parts(bytes, len)).unwrap();
}

/// The plug-in's view in a window of the host's.
pub struct Shown {
    window: Id,
    pub view: Id,
    /// Empties itself when the view is gone.
    weak: Box<Id>,
    pub width: f64,
    pub height: f64,
}

impl Shown {
    /// `put_in` puts the one view into the window that it is given the content of.
    pub unsafe fn new(width: f64, height: f64, put_in: impl FnOnce(Id)) -> Shown {
        let window = send!(class("NSWindow"), "alloc"; Id);
        let frame = Rect { origin: Point { x: 0.0, y: 0.0 }, width, height };
        // (titled; buffered, as every window is)
        let window = send!(window, "initWithContentRect:styleMask:backing:defer:",
            frame => Rect, 1 => usize, 2 => usize, 0 => u8; Id);
        assert!(!window.is_null());
        send!(window, "setReleasedWhenClosed:", 0 => u8; ());
        let parent = send!(window, "contentView"; Id);
        put_in(parent);

        let views = send!(parent, "subviews"; Id);
        assert_eq!(send!(views, "count"; usize), 1);
        let view = send!(views, "objectAtIndex:", 0 => usize; Id);
        let mut weak = Box::new(null_mut());
        objc_initWeak(&mut *weak, view);
        Shown { window, view, weak, width, height }
    }

    /// Draw it, as AppKit does for a picture of a view: a bitmap of the panel.
    pub unsafe fn draw(&self) -> Id {
        let all = Rect { origin: Point { x: 0.0, y: 0.0 }, width: self.width, height: self.height };
        let picture = send!(self.view, "bitmapImageRepForCachingDisplayInRect:", all => Rect; Id);
        assert!(!picture.is_null());
        send!(self.view, "cacheDisplayInRect:toBitmapImageRep:", all => Rect, picture => Id; ());
        picture
    }

    /// The mouse, `x` and `y` from the panel's top left.
    pub unsafe fn mouse(&self, does: &str, x: f64, y: f64) {
        let kind = match does {
            "mouseDown:" => 1,
            "mouseUp:" => 2,
            "mouseDragged:" => 6,
            _ => 5,
        };
        let window = send!(self.window, "windowNumber"; isize);
        let event = send!(class("NSEvent"),
            "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
            kind => usize, Point { x, y: self.height - y } => Point, 0 => usize, 0.0 => f64, window => isize,
            null_mut() => Id, 0 => isize, 1 => isize, 1.0 => f32; Id);
        assert!(!event.is_null());
        send!(self.view, does, event => Id; ());
        self.draw();
    }

    /// Close the window once `take_out` has taken the view out of it, and see that the view goes. While its timer runs
    /// it can't.
    pub unsafe fn close(mut self, take_out: impl FnOnce(Id)) {
        pooled(|| {
            take_out(self.view);
            let left = send!(send!(self.window, "contentView"; Id), "subviews"; Id);
            assert_eq!(send!(left, "count"; usize), 0, "the panel is still in the host's window");
            send!(self.window, "close"; ());
            send!(self.window, "release"; ());
        });
        wait(0.2);
        let alive = objc_loadWeakRetained(&mut *self.weak);
        if !alive.is_null() {
            objc_release(alive);
        }
        assert!(alive.is_null(), "the view, or its timer, is still there after the window was closed");
        objc_destroyWeak(&mut *self.weak);
    }
}

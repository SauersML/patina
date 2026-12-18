//! Opens the Audio Unit's panel as a host on the Mac does: a unit from the system, its view in a real NSWindow, and a
//! sound with macros that comes from the host while the window is open. AppKit wants the main thread, so this test has a
//! `main` of its own.
//!
//!   cargo test --no-default-features --features au --test au_window
//!
//! With `PATINA_PICTURE=file.png` it keeps a picture of the Play page.

#[cfg(target_os = "macos")]
#[macro_use]
mod appkit;

fn main() {
    #[cfg(target_os = "macos")]
    unsafe {
        mac::a_sound_with_macros_has_its_page_in_the_open_window();
        println!("the Audio Unit's window: ok");
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use crate::appkit::{class, keep, pixels, pooled, wait, Id, Point, Shown};
    use std::ffi::{c_char, c_void, CString};
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Kind {
        kind: u32,
        subtype: u32,
        maker: u32,
        flags: u32,
        mask: u32,
    }

    #[repr(C)]
    struct Preset {
        number: i32,
        name: *const c_void,
    }

    const PRESENT_PRESET: u32 = 36;

    type Factory = unsafe extern "C" fn(*const Kind) -> *mut c_void;

    extern "C" {
        fn PatinaAUFactory(kind: *const Kind) -> *mut c_void;
        fn patina_au_create_view(unit: Id) -> Id;
    }
    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        fn AudioComponentRegister(kind: *const Kind, name: *const c_void, version: u32, factory: Factory) -> Id;
        fn AudioComponentInstanceNew(component: Id, unit: *mut Id) -> i32;
        fn AudioComponentInstanceDispose(unit: Id) -> i32;
        fn AudioUnitSetProperty(unit: Id, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    unsafe fn cf(text: &str) -> *const c_void {
        const UTF8: u32 = 0x0800_0100;
        CFStringCreateWithCString(null(), CString::new(text).unwrap().as_ptr(), UTF8)
    }

    /// Choose one of the factory's sounds in the host's list.
    unsafe fn choose(unit: Id, sound: &str) {
        let number = patina::patch::FACTORY.iter().position(|(name, _)| *name == sound).unwrap() as i32;
        let preset = Preset { number, name: cf(sound) };
        let (data, size) = (&preset as *const Preset as *const c_void, size_of::<Preset>() as u32);
        assert_eq!(AudioUnitSetProperty(unit, PRESENT_PRESET, 0, 0, data, size), 0);
        CFRelease(preset.name);
        // (the window looks for another sound three times a second)
        wait(0.7);
    }

    /// Where the sixth tab stands, in points, and where the pages do: left, top, right, bottom.
    const PLAY: [f64; 4] = [692.0, 6.0, 802.0, 52.0];
    const PAGE: [f64; 4] = [0.0, 60.0, 1300.0, 720.0];

    pub unsafe fn a_sound_with_macros_has_its_page_in_the_open_window() {
        send!(class("NSApplication"), "sharedApplication"; Id);
        let four = |name: &[u8; 4]| u32::from_be_bytes(*name);
        let kind = Kind { kind: four(b"aumu"), subtype: four(b"Pwin"), maker: four(b"Saur"), flags: 0, mask: 0 };
        let component = AudioComponentRegister(&kind, cf("Sauers: Patina in a window"), 1, PatinaAUFactory);
        assert!(!component.is_null());
        let mut unit = null_mut();
        assert_eq!(AudioComponentInstanceNew(component, &mut unit), 0);

        let shown = pooled(|| {
            let view = patina_au_create_view(unit);
            assert!(!view.is_null(), "the unit has no window");
            let size = send!(view, "intrinsicContentSize"; Point);
            Shown::new(size.x, size.y, |parent| send!(parent, "addSubview:", view => Id; ()))
        });
        let look = || pooled(|| pixels(shown.draw()));
        // How many pixels are others in a part of the panel
        let others = |a: &(Vec<u32>, usize), b: &(Vec<u32>, usize), part: [f64; 4]| {
            let (row, scale) = (a.1, (a.0.len() / a.1) as f64 / shown.height);
            let [left, top, right, bottom] = part.map(|x| (x * scale) as usize);
            let lines = (top..bottom).map(|y| y * row + left..y * row + right.min(row));
            lines.flatten().filter(|&i| a.0[i] != b.0[i]).count()
        };

        let bare = look();
        choose(unit, "Growler");
        let with_tab = look();
        assert!(others(&bare, &with_tab, PLAY) > 50, "a sound with macros came, and no page for them");

        let page = pooled(|| {
            for does in ["mouseMoved:", "mouseDown:", "mouseUp:"] {
                shown.mouse(does, 747.0, 30.0);
            }
            // (out of the way, or the picture has a hint in it)
            shown.mouse("mouseMoved:", shown.width - 4.0, shown.height - 4.0);
            let picture = shown.draw();
            keep(picture);
            pixels(picture)
        });
        assert!(others(&with_tab, &page, PAGE) > 20_000, "a click on Play, and the page stayed");

        choose(unit, "Init");
        let again = look();
        assert_eq!(others(&bare, &again, PLAY), 0, "the page of a sound that is gone is still there");
        assert!(others(&page, &again, PAGE) > 20_000, "its page is still open");

        shown.close(|view| send!(view, "removeFromSuperview"; ()));
        assert_eq!(AudioComponentInstanceDispose(unit), 0);
    }
}

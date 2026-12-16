//! Opens, uses and closes the CLAP's window the way a host on the Mac does: through the plugin's own front door, in a
//! real NSWindow. AppKit wants the main thread, so this test has a `main` of its own.
//!
//!   cargo test --no-default-features --features plugin,editor --test window
//!
//! With `PATINA_PICTURE=file.png` it keeps a picture of the panel.

fn main() {
    #[cfg(target_os = "macos")]
    unsafe {
        mac::the_window_opens_and_leaves_nothing_behind_and_a_drag_goes_all_the_way();
        println!("the window: ok");
    }
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod mac {
    use nice_plug::wrapper::clap::{clap_host, clap_plugin, clap_plugin_entry, clap_plugin_factory, CLAP_VERSION};
    use patina as _;
    use std::collections::HashSet;
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::mem::transmute;
    use std::ptr::{null, null_mut};
    use std::sync::Mutex;

    extern "C" {
        static clap_entry: clap_plugin_entry;
    }

    // --- CLAP's tables, as clap/ext/gui.h, params.h and events.h have them ---

    type Plugin = *const clap_plugin;

    #[repr(C)]
    struct Window {
        api: *const c_char,
        view: Id,
    }

    #[repr(C)]
    struct Gui {
        is_api_supported: unsafe extern "C" fn(Plugin, *const c_char, bool) -> bool,
        get_preferred_api: *const c_void,
        create: unsafe extern "C" fn(Plugin, *const c_char, bool) -> bool,
        destroy: unsafe extern "C" fn(Plugin),
        set_scale: *const c_void,
        get_size: unsafe extern "C" fn(Plugin, *mut u32, *mut u32) -> bool,
        can_resize: unsafe extern "C" fn(Plugin) -> bool,
        get_resize_hints: *const c_void,
        adjust_size: *const c_void,
        set_size: *const c_void,
        set_parent: unsafe extern "C" fn(Plugin, *const Window) -> bool,
        set_transient: *const c_void,
        suggest_title: *const c_void,
        show: unsafe extern "C" fn(Plugin) -> bool,
        hide: unsafe extern "C" fn(Plugin) -> bool,
    }

    #[repr(C)]
    struct Params {
        count: *const c_void,
        get_info: *const c_void,
        get_value: unsafe extern "C" fn(Plugin, u32, *mut f64) -> bool,
        value_to_text: *const c_void,
        text_to_value: *const c_void,
        flush: unsafe extern "C" fn(Plugin, *const Nothing, *const Out),
    }

    #[repr(C)]
    struct Nothing {
        ctx: *mut c_void,
        size: unsafe extern "C" fn(*const Nothing) -> u32,
        get: unsafe extern "C" fn(*const Nothing, u32) -> *const Header,
    }

    #[repr(C)]
    struct Out {
        ctx: *mut c_void,
        try_push: unsafe extern "C" fn(*const Out, *const Header) -> bool,
    }

    #[repr(C)]
    struct Header {
        size: u32,
        time: u32,
        space: u16,
        kind: u16,
        flags: u32,
    }

    /// A gesture's begin or end; a new value begins the same way.
    #[repr(C)]
    struct Knob {
        header: Header,
        id: u32,
    }

    const VALUE: u16 = 5;
    const BEGIN: u16 = 7;
    const END: u16 = 8;

    /// One block of sound, as clap/process.h and audio-buffer.h have it.
    #[repr(C)]
    struct Process {
        steady_time: i64,
        frames: u32,
        transport: *const c_void,
        inputs: *const c_void,
        outputs: *mut Buffer,
        input_count: u32,
        output_count: u32,
        from_host: *const Nothing,
        to_host: *const Out,
    }

    #[repr(C)]
    struct Buffer {
        data32: *mut *mut f32,
        data64: *const c_void,
        channels: u32,
        latency: u32,
        constant_mask: u64,
    }

    // --- The host: it takes every value over at once, which CLAP allows, or --
    // --- with its next block of sound (`plays`), as hosts do while they play --

    struct Desk {
        plugin: Plugin,
        params: *const Params,
        plays: bool,
        /// What the plugin sent: the event's kind, and the knob.
        heard: Vec<(u16, u32)>,
    }
    unsafe impl Send for Desk {}
    static DESK: Mutex<Desk> = Mutex::new(Desk { plugin: null(), params: null(), plays: false, heard: Vec::new() });

    fn heard() -> Vec<(u16, u32)> {
        std::mem::take(&mut DESK.lock().unwrap().heard)
    }

    unsafe extern "C" fn none(_: *const Nothing) -> u32 {
        0
    }
    unsafe extern "C" fn nothing(_: *const Nothing, _: u32) -> *const Header {
        null()
    }
    unsafe extern "C" fn hear(_: *const Out, event: *const Header) -> bool {
        let knob = &*(event as *const Knob);
        DESK.lock().unwrap().heard.push((knob.header.kind, knob.id));
        true
    }

    #[repr(C)]
    struct HostParams {
        rescan: unsafe extern "C" fn(*const clap_host, u32),
        clear: unsafe extern "C" fn(*const clap_host, u32, u32),
        request_flush: unsafe extern "C" fn(*const clap_host),
    }
    unsafe extern "C" fn rescan(_: *const clap_host, _: u32) {}
    unsafe extern "C" fn clear(_: *const clap_host, _: u32, _: u32) {}
    unsafe extern "C" fn flush_now(_: *const clap_host) {
        let (plugin, params) = {
            let desk = DESK.lock().unwrap();
            if desk.plays {
                return;
            }
            (desk.plugin, desk.params)
        };
        let from_host = Nothing { ctx: null_mut(), size: none, get: nothing };
        let to_host = Out { ctx: null_mut(), try_push: hear };
        ((*params).flush)(plugin, &from_host, &to_host);
    }

    const BLOCK: usize = 4096;

    unsafe fn block(plugin: Plugin) {
        let mut sound = [[0.0f32; BLOCK]; 2];
        let [left, right] = &mut sound;
        let mut channels = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut outputs = Buffer { data32: channels.as_mut_ptr(), data64: null(), channels: 2, latency: 0, constant_mask: 0 };
        let from_host = Nothing { ctx: null_mut(), size: none, get: nothing };
        let to_host = Out { ctx: null_mut(), try_push: hear };
        let process = Process {
            steady_time: -1,
            frames: BLOCK as u32,
            transport: null(),
            inputs: null(),
            outputs: &mut outputs,
            input_count: 0,
            output_count: 1,
            from_host: &from_host,
            to_host: &to_host,
        };
        let status = (*plugin).process.unwrap()(plugin, (&process as *const Process).cast());
        assert_ne!(status, 0, "the plugin could not play");
    }
    static HOST_PARAMS: HostParams = HostParams { rescan, clear, request_flush: flush_now };

    #[repr(C)]
    struct HostGui {
        resize_hints_changed: unsafe extern "C" fn(*const clap_host),
        request_resize: unsafe extern "C" fn(*const clap_host, u32, u32) -> bool,
        request_show: unsafe extern "C" fn(*const clap_host) -> bool,
        request_hide: unsafe extern "C" fn(*const clap_host) -> bool,
        closed: unsafe extern "C" fn(*const clap_host, bool),
    }
    unsafe extern "C" fn request(_: *const clap_host) {}
    unsafe extern "C" fn refuse(_: *const clap_host) -> bool {
        false
    }
    unsafe extern "C" fn refuse_size(_: *const clap_host, _: u32, _: u32) -> bool {
        false
    }
    unsafe extern "C" fn closed(_: *const clap_host, _: bool) {}
    static HOST_GUI: HostGui = HostGui {
        resize_hints_changed: request,
        request_resize: refuse_size,
        request_show: refuse,
        request_hide: refuse,
        closed,
    };

    unsafe extern "C" fn host_extension(_: *const clap_host, id: *const c_char) -> *const c_void {
        match CStr::from_ptr(id).to_bytes() {
            b"clap.params" => &HOST_PARAMS as *const HostParams as *const c_void,
            b"clap.gui" => &HOST_GUI as *const HostGui as *const c_void,
            _ => null(),
        }
    }

    static HOST: clap_host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: null_mut(),
        name: c"test".as_ptr(),
        vendor: c"".as_ptr(),
        url: c"".as_ptr(),
        version: c"".as_ptr(),
        get_extension: Some(host_extension),
        request_restart: Some(request),
        request_process: Some(request),
        request_callback: Some(request),
    };

    // --- AppKit ----------------------------------------------------------------

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        width: f64,
        height: f64,
    }

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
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

    fn class(name: &str) -> Id {
        let name = CString::new(name).unwrap();
        unsafe { objc_getClass(name.as_ptr()) }
    }
    fn sel(name: &str) -> Sel {
        let name = CString::new(name).unwrap();
        unsafe { sel_registerName(name.as_ptr()) }
    }
    /// `[object name: arguments...]`, with the types of the arguments and of the answer.
    macro_rules! send {
        ($object:expr, $name:expr $(, $value:expr => $kind:ty)* ; $answer:ty) => {{
            let call: unsafe extern "C" fn(Id, Sel $(, $kind)*) -> $answer = transmute(objc_msgSend as *const c_void);
            call($object, sel($name) $(, $value)*)
        }};
    }

    /// What AppKit does between two events: timers run, and what was let go of goes.
    unsafe fn pooled<R>(f: impl FnOnce() -> R) -> R {
        let pool = objc_autoreleasePoolPush();
        let result = f();
        objc_autoreleasePoolPop(pool);
        result
    }
    unsafe fn wait(seconds: f64) {
        pooled(|| CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 0));
    }

    /// The plugin's window in one of the host's.
    struct Open {
        window: Id,
        view: Id,
        /// Empties itself when the view is gone.
        weak: Box<Id>,
        width: f64,
        height: f64,
    }

    impl Open {
        unsafe fn new(plugin: Plugin, gui: &Gui) -> Open {
            let cocoa = c"cocoa".as_ptr();
            assert!((gui.is_api_supported)(plugin, cocoa, false));
            assert!((gui.create)(plugin, cocoa, false), "no window");
            let (mut width, mut height) = (0, 0);
            assert!((gui.get_size)(plugin, &mut width, &mut height));
            assert!(width > 600 && height > 400, "{width} x {height}");
            let (width, height) = (width as f64, height as f64);

            let window = send!(class("NSWindow"), "alloc"; Id);
            let frame = Rect { origin: Point { x: 0.0, y: 0.0 }, width, height };
            // (titled; buffered, as every window is)
            let window = send!(window, "initWithContentRect:styleMask:backing:defer:",
                frame => Rect, 1 => usize, 2 => usize, 0 => u8; Id);
            assert!(!window.is_null());
            send!(window, "setReleasedWhenClosed:", 0 => u8; ());
            let parent = send!(window, "contentView"; Id);
            assert!((gui.set_parent)(plugin, &Window { api: cocoa, view: parent }));
            assert!((gui.show)(plugin));

            let views = send!(parent, "subviews"; Id);
            assert_eq!(send!(views, "count"; usize), 1);
            let view = send!(views, "objectAtIndex:", 0 => usize; Id);
            let mut weak = Box::new(null_mut());
            objc_initWeak(&mut *weak, view);
            Open { window, view, weak, width, height }
        }

        /// Draw it, as AppKit does for a picture of a view: a bitmap of the panel.
        unsafe fn draw(&self) -> Id {
            let all = Rect { origin: Point { x: 0.0, y: 0.0 }, width: self.width, height: self.height };
            let picture = send!(self.view, "bitmapImageRepForCachingDisplayInRect:", all => Rect; Id);
            assert!(!picture.is_null());
            send!(self.view, "cacheDisplayInRect:toBitmapImageRep:", all => Rect, picture => Id; ());
            picture
        }

        /// The mouse, `x` and `y` from the panel's top left.
        unsafe fn mouse(&self, does: &str, x: f64, y: f64) {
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

        /// Close it, and see that the view goes. While its timer runs it can't.
        unsafe fn close(mut self, plugin: Plugin, gui: &Gui) {
            pooled(|| {
                (gui.destroy)(plugin);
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

    pub unsafe fn the_window_opens_and_leaves_nothing_behind_and_a_drag_goes_all_the_way() {
        send!(class("NSApplication"), "sharedApplication"; Id);
        assert!(clap_entry.init.unwrap()(c"".as_ptr()));
        let factory = clap_entry.get_factory.unwrap()(c"clap.plugin-factory".as_ptr()) as *const clap_plugin_factory;
        let plugin = (*factory).create_plugin.unwrap()(factory, &HOST, c"com.sauers.patina".as_ptr());
        assert!(!plugin.is_null());
        assert!((*plugin).init.unwrap()(plugin));
        let extension = |id: &CStr| (*plugin).get_extension.unwrap()(plugin, id.as_ptr());
        let (gui, params) = (extension(c"clap.gui") as *const Gui, extension(c"clap.params") as *const Params);
        assert!(!gui.is_null(), "the plugin has no window");
        let (gui, params) = (&*gui, &*params);
        *DESK.lock().unwrap() = Desk { plugin, params, plays: false, heard: Vec::new() };
        assert!(!(gui.can_resize)(plugin));

        // Open, look, close, three times over
        for round in 0..3 {
            let open = pooled(|| Open::new(plugin, gui));
            pooled(|| {
                let picture = open.draw();
                let pixels = send!(picture, "bitmapData"; *const u32);
                let bytes = send!(picture, "bytesPerRow"; isize) * send!(picture, "pixelsHigh"; isize);
                let colours: HashSet<u32> =
                    std::slice::from_raw_parts(pixels, bytes as usize / 4).iter().step_by(7).copied().collect();
                assert!(colours.len() > 200, "{} colours: is this the panel?", colours.len());
                if let (0, Ok(path)) = (round, std::env::var("PATINA_PICTURE")) {
                    let png = send!(picture, "representationUsingType:properties:",
                        4 => usize, send!(class("NSDictionary"), "dictionary"; Id) => Id; Id);
                    let (bytes, len) = (send!(png, "bytes"; *const u8), send!(png, "length"; usize));
                    std::fs::write(path, std::slice::from_raw_parts(bytes, len)).unwrap();
                }
                (gui.hide)(plugin);
                (gui.show)(plugin);
            });
            wait(0.1);
            open.close(plugin, gui);
        }
        assert!(heard().is_empty(), "nobody touched a knob");

        // Take the first knob there is, turn it, and close the window with the button down
        let open = pooled(|| Open::new(plugin, gui));
        pooled(|| open.draw());
        let spots = (100..open.height as i32).step_by(30);
        let mut spots = spots.flat_map(|y| (30..open.width as i32).step_by(30).map(move |x| (x as f64, y as f64)));
        let knob = spots.find_map(|(x, y)| {
            pooled(|| {
                open.mouse("mouseMoved:", x, y);
                open.mouse("mouseDown:", x, y);
                open.mouse("mouseDragged:", x, y + 12.0);
                open.mouse("mouseDragged:", x, y - 20.0);
                let said = heard();
                if said.iter().any(|(kind, _)| *kind == VALUE) && !said.iter().any(|(kind, _)| *kind == END) {
                    return Some((said[0], (x, y)));
                }
                // (a switch, or nothing)
                open.mouse("mouseUp:", x, y);
                open.draw();
                heard();
                None
            })
        });
        let ((kind, id), (x, y)) = knob.expect("no knob anywhere on the panel");
        assert_eq!(kind, BEGIN);
        let value = || {
            let mut value = f64::NAN;
            assert!((params.get_value)(plugin, id, &mut value));
            value
        };
        let turned = value();
        open.close(plugin, gui);
        assert_eq!(heard(), [(END, id)], "the window closed with a knob in the hand");
        assert_eq!(value(), turned);

        // While the host plays, a knob reads its new value only after the next block. A drag in small steps within one
        // block has to go as far as one with a block after each step.
        assert!((*plugin).activate.unwrap()(plugin, 48000.0, 1, BLOCK as u32));
        assert!((*plugin).start_processing.unwrap()(plugin));
        DESK.lock().unwrap().plays = true;
        let open = pooled(|| Open::new(plugin, gui));
        // (a CLAP's knobs all go from 0 to 1; away from the nearer end)
        let ahead = if turned < 0.5 { -1.0 } else { 1.0 };
        let drag = |direction: f64, blocks: bool| {
            pooled(|| {
                open.mouse("mouseMoved:", x, y);
                open.mouse("mouseDown:", x, y);
                // (the first step is wide enough to be no click)
                let steps = (0..=8).map(|step| y + direction * (8.0 + 3.0 * step as f64));
                let mut last = y;
                for step in steps {
                    last = step;
                    open.mouse("mouseDragged:", x, step);
                    if blocks {
                        block(plugin);
                    }
                }
                open.mouse("mouseUp:", x, last);
                block(plugin);
                open.draw();
            });
            value()
        };
        let one_block = drag(ahead, false);
        let back = drag(-ahead, true);
        let nine_blocks = drag(ahead, true);
        let way = (nine_blocks - back).abs();
        assert!(way > 0.0, "the drag moved nothing");
        assert!((back - turned).abs() < way * 1e-3, "there and back is not the same: from {turned} to {back}");
        let short = (one_block - nine_blocks).abs();
        assert!(short < way * 1e-3, "in one block the knob went to {one_block}, the hand to {nine_blocks}");
        open.close(plugin, gui);
        DESK.lock().unwrap().plays = false;
        (*plugin).stop_processing.unwrap()(plugin);
        (*plugin).deactivate.unwrap()(plugin);
        heard();

        // And the next window begins with empty hands
        let open = pooled(|| Open::new(plugin, gui));
        pooled(|| {
            open.mouse("mouseMoved:", 40.0, 300.0);
            open.mouse("mouseMoved:", 40.0, 200.0);
        });
        wait(0.1);
        open.close(plugin, gui);
        assert!(heard().is_empty(), "the new window moved a knob by itself");

        (*plugin).destroy.unwrap()(plugin);
        clap_entry.deinit.unwrap()();
    }
}

//! Opens, uses and closes the CLAP's window the way a host on the Mac does: through the plugin's own front door, in a
//! real NSWindow. AppKit wants the main thread, so this test has a `main` of its own.
//!
//!   cargo test --no-default-features --features plugin,editor --test window
//!
//! With `PATINA_PICTURE=file.png` it keeps a picture of the panel.

#[cfg(target_os = "macos")]
#[macro_use]
mod appkit;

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
    use crate::appkit::{class, keep, pixels, pooled, wait, Id, Shown};
    use nice_plug::wrapper::clap::{clap_host, clap_plugin, clap_plugin_entry, clap_plugin_factory, CLAP_VERSION};
    use patina as _;
    use std::collections::HashSet;
    use std::ffi::{c_char, c_void, CStr};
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

    /// The plugin's window in one of the host's.
    unsafe fn open(plugin: Plugin, gui: &Gui) -> Shown {
        let cocoa = c"cocoa".as_ptr();
        assert!((gui.is_api_supported)(plugin, cocoa, false));
        assert!((gui.create)(plugin, cocoa, false), "no window");
        let (mut width, mut height) = (0, 0);
        assert!((gui.get_size)(plugin, &mut width, &mut height));
        assert!(width > 600 && height > 400, "{width} x {height}");
        Shown::new(width as f64, height as f64, |parent| {
            assert!((gui.set_parent)(plugin, &Window { api: cocoa, view: parent }));
            assert!((gui.show)(plugin));
        })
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
            let shown = pooled(|| open(plugin, gui));
            pooled(|| {
                let picture = shown.draw();
                let colours: HashSet<u32> = pixels(picture).0.into_iter().step_by(7).collect();
                assert!(colours.len() > 200, "{} colours: is this the panel?", colours.len());
                if round == 0 {
                    keep(picture);
                }
                (gui.hide)(plugin);
                (gui.show)(plugin);
            });
            wait(0.1);
            shown.close(|_| (gui.destroy)(plugin));
        }
        assert!(heard().is_empty(), "nobody touched a knob");

        // Take the first knob there is, turn it, and close the window with the button down
        let shown = pooled(|| open(plugin, gui));
        pooled(|| shown.draw());
        let spots = (100..shown.height as i32).step_by(30);
        let mut spots = spots.flat_map(|y| (30..shown.width as i32).step_by(30).map(move |x| (x as f64, y as f64)));
        let knob = spots.find_map(|(x, y)| {
            pooled(|| {
                shown.mouse("mouseMoved:", x, y);
                shown.mouse("mouseDown:", x, y);
                shown.mouse("mouseDragged:", x, y + 12.0);
                shown.mouse("mouseDragged:", x, y - 20.0);
                let said = heard();
                if said.iter().any(|(kind, _)| *kind == VALUE) && !said.iter().any(|(kind, _)| *kind == END) {
                    return Some((said[0], (x, y)));
                }
                // (a switch, or nothing)
                shown.mouse("mouseUp:", x, y);
                shown.draw();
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
        shown.close(|_| (gui.destroy)(plugin));
        assert_eq!(heard(), [(END, id)], "the window closed with a knob in the hand");
        assert_eq!(value(), turned);

        // While the host plays, a knob reads its new value only after the next block. A drag in small steps within one
        // block has to go as far as one with a block after each step.
        assert!((*plugin).activate.unwrap()(plugin, 48000.0, 1, BLOCK as u32));
        assert!((*plugin).start_processing.unwrap()(plugin));
        DESK.lock().unwrap().plays = true;
        let shown = pooled(|| open(plugin, gui));
        // (a CLAP's knobs all go from 0 to 1; away from the nearer end)
        let ahead = if turned < 0.5 { -1.0 } else { 1.0 };
        let drag = |direction: f64, blocks: bool| {
            pooled(|| {
                shown.mouse("mouseMoved:", x, y);
                shown.mouse("mouseDown:", x, y);
                // (the first step is wide enough to be no click)
                let steps = (0..=8).map(|step| y + direction * (8.0 + 3.0 * step as f64));
                let mut last = y;
                for step in steps {
                    last = step;
                    shown.mouse("mouseDragged:", x, step);
                    if blocks {
                        block(plugin);
                    }
                }
                shown.mouse("mouseUp:", x, last);
                block(plugin);
                shown.draw();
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
        shown.close(|_| (gui.destroy)(plugin));
        DESK.lock().unwrap().plays = false;
        (*plugin).stop_processing.unwrap()(plugin);
        (*plugin).deactivate.unwrap()(plugin);
        heard();

        // And the next window begins with empty hands
        let shown = pooled(|| open(plugin, gui));
        pooled(|| {
            shown.mouse("mouseMoved:", 40.0, 300.0);
            shown.mouse("mouseMoved:", 40.0, 200.0);
        });
        wait(0.1);
        shown.close(|_| (gui.destroy)(plugin));
        assert!(heard().is_empty(), "the new window moved a knob by itself");

        (*plugin).destroy.unwrap()(plugin);
        clap_entry.deinit.unwrap()();
    }
}

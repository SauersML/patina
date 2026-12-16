// The shared egui panel in an NSView of its own, for every plugin window on the
// Mac: the Audio Unit's (src/au/cocoa.rs) and the CLAP's and VST3's
// (src/plugin/window.rs). It shows any `Face`, and knows no plugin format.
//
// Rendering must ride AppKit's normal display cycle — drawRect:, marked dirty
// via setNeedsDisplay: — NOT a private NSTimer pushing layer.contents. Logic
// hosts Audio Units out of process, and its view service pumps the former and
// not the latter, so the timer/layer path draws blank there. A GPU context is
// worse still: it can't composite across the ViewBridge at all. So we draw a
// CPU bitmap into the view's CGContext each pass.
//
// Nothing here may run from a library initializer: this code has to load
// AppKit, and dlopen under the dyld lock deadlocks the hosting process.

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::ffi::{c_char, c_void, CString};
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};

use crate::editor::{Face, ParamHost, Window};
use crate::raster::Raster;

/// Editor refresh rate. 30 Hz keeps arcs and hover smooth without burning
/// CPU on a mostly static panel.
const FRAME_INTERVAL: f64 = 1.0 / 30.0;

/// How often the view looks for another sound. Less often than for the knobs,
/// as the whole state has to come over.
const LOOK_INTERVAL: Duration = Duration::from_millis(300);

// ---------------------------------------------------------------------------
// Objective-C + Core Graphics runtime
// ---------------------------------------------------------------------------

type Id = *mut c_void;
type Sel = *mut c_void;
type Class = *mut c_void;

#[repr(C)]
struct ObjcSuper {
    receiver: Id,
    super_class: Class,
}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    fn objc_registerClassPair(cls: Class);
    fn class_addMethod(cls: Class, sel: Sel, imp: *const c_void, types: *const c_char) -> u8;
    fn class_addIvar(
        cls: Class,
        name: *const c_char,
        size: usize,
        alignment: u8,
        types: *const c_char,
    ) -> u8;
    fn object_getInstanceVariable(obj: Id, name: *const c_char, out: *mut *mut c_void) -> Id;
    fn object_setInstanceVariable(obj: Id, name: *const c_char, value: *mut c_void) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_msgSendSuper();
}

fn sel(name: &str) -> Sel {
    let c = CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}

/// The class of that name, null if there is none.
pub(crate) fn class(name: &str) -> Class {
    let c = CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type CGColorSpaceRef = *mut c_void;
type CGContextRef = *mut c_void;
type CGImageRef = *mut c_void;

const RTLD_LAZY: i32 = 1;

extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
}

const kCGImageAlphaPremultipliedLast: u32 = 1;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    fn CGColorSpaceRelease(cs: CGColorSpaceRef);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    fn CGBitmapContextCreateImage(ctx: CGContextRef) -> CGImageRef;
    fn CGBitmapContextGetData(ctx: CGContextRef) -> *mut c_void;
    fn CGContextRelease(ctx: CGContextRef);
    fn CGImageRelease(img: CGImageRef);
    fn CGContextDrawImage(ctx: CGContextRef, rect: CGRect, image: CGImageRef);
    fn CGContextSaveGState(ctx: CGContextRef);
    fn CGContextRestoreGState(ctx: CGContextRef);
    fn CGContextTranslateCTM(ctx: CGContextRef, tx: f64, ty: f64);
    fn CGContextScaleCTM(ctx: CGContextRef, sx: f64, sy: f64);
}

// msgSend, cast per call site to the concrete signature.
unsafe fn send0(obj: Id, s: Sel) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id = transmute(objc_msgSend as *const c_void);
    f(obj, s)
}
unsafe fn send0_f64(obj: Id, s: Sel) -> f64 {
    let f: unsafe extern "C" fn(Id, Sel) -> f64 = transmute(objc_msgSend as *const c_void);
    f(obj, s)
}
unsafe fn send0_point(obj: Id, s: Sel) -> CGPoint {
    let f: unsafe extern "C" fn(Id, Sel) -> CGPoint = transmute(objc_msgSend as *const c_void);
    f(obj, s)
}
unsafe fn send_void_id(obj: Id, s: Sel, a: Id) {
    let f: unsafe extern "C" fn(Id, Sel, Id) = transmute(objc_msgSend as *const c_void);
    f(obj, s, a)
}
unsafe fn send_void_bool(obj: Id, s: Sel, a: u8) {
    let f: unsafe extern "C" fn(Id, Sel, u8) = transmute(objc_msgSend as *const c_void);
    f(obj, s, a)
}

// ---------------------------------------------------------------------------
// Per-view state (owned through the NSView's ivar)
// ---------------------------------------------------------------------------

/// What the ivar points to.
struct Slot {
    /// Width and height, points. AppKit may ask while the state is borrowed.
    size: CGSize,
    state: RefCell<ViewState>,
}

/// What the timer compares, to draw only when the host has changed something.
struct Watch {
    values: Vec<f32>,
    looked: Instant,
}

impl Watch {
    fn new(host: &dyn ParamHost, knobs: usize, now: Instant) -> Self {
        Self { values: (0..knobs).map(|i| host.get(i)).collect(), looked: now }
    }

    /// Whether the host has moved a knob (automation, or another editor) or put
    /// in a sound with other macros since the last call.
    fn moved(&mut self, host: &dyn ParamHost, now: Instant) -> bool {
        let mut moved = false;
        for (i, seen) in self.values.iter_mut().enumerate() {
            let value = host.get(i);
            moved |= value != *seen;
            *seen = value;
        }
        if now.duration_since(self.looked) >= LOOK_INTERVAL {
            self.looked = now;
            moved |= host.look_again();
        }
        moved
    }
}

struct ViewState {
    view: Id, // unretained; the ivar owner
    size: CGSize,
    /// The same host the panel drives, kept so the timer can poll for
    /// parameter movement cheaply without rendering anything.
    host: Arc<dyn ParamHost>,
    watch: Watch,
    ctx: egui::Context,
    face: Box<dyn Face>,
    raster: Raster,
    colorspace: CGColorSpaceRef,
    /// Bitmap context whose pixels CoreGraphics OWNS. The framebuffer is
    /// copied into it each frame; a CGImage must never be built directly
    /// over Rust-owned memory, because CoreGraphics' copy-on-write only
    /// fires for writes made through the context, and our Vec can be
    /// reallocated by a resize while an image still references it.
    bitmap: CGContextRef,
    bitmap_size: (usize, usize),
    start: Instant,
    mouse: Pos2,
    /// The keys held at the last mouse event: Shift is the fine drag.
    modifiers: Modifiers,
    pending: Vec<Event>,
    /// When egui wants a frame though nothing happened: a hover text waits
    /// for the mouse to rest, then fades in.
    redraw_at: Option<Instant>,
    timer: Id,
}

const STATE_IVAR: &str = "patinaState";

unsafe fn slot<'a>(view: Id) -> Option<&'a Slot> {
    let ivar = CString::new(STATE_IVAR).unwrap();
    let mut ptr: *mut c_void = null_mut();
    object_getInstanceVariable(view, ivar.as_ptr(), &mut ptr);
    (ptr as *const Slot).as_ref()
}

impl ViewState {
    /// Borrow the state for the duration of one host callback.
    ///
    /// Returns None if this view's state is ALREADY borrowed further up the
    /// stack: AppKit callbacks nest (a cross-process parameter read can pump
    /// the run loop and deliver a drawRect: or a mouse event inside our own
    /// frame). Refusing the nested call costs at most one dropped frame, which
    /// the outer call is about to render anyway.
    unsafe fn with<R>(this: Id, f: impl FnOnce(&mut ViewState) -> R) -> Option<R> {
        let mut state = slot(this)?.state.try_borrow_mut().ok()?;
        Some(f(&mut state))
    }

    /// Physical pixels-per-point from the hosting window (Retina = 2).
    unsafe fn ppp(&self) -> f32 {
        let window = send0(self.view, sel("window"));
        if window.is_null() {
            2.0
        } else {
            let scale = send0_f64(window, sel("backingScaleFactor"));
            if scale > 0.0 {
                scale as f32
            } else {
                2.0
            }
        }
    }

    /// Run egui once and draw the result into the view's current AppKit
    /// graphics context. Called from `drawRect:` so it rides the standard
    /// display cycle — which the out-of-process AU view service pumps, unlike
    /// a private NSTimer or manual layer.contents push.
    unsafe fn draw_current(&mut self) {
        let ppp = self.ppp();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(self.size.width as f32, self.size.height as f32),
            )),
            time: Some(self.start.elapsed().as_secs_f64()),
            modifiers: self.modifiers,
            events: std::mem::take(&mut self.pending),
            focused: true,
            ..Default::default()
        };
        self.ctx.set_pixels_per_point(ppp);

        // The closure needs &mut self.face; split the borrow.
        let face = &mut self.face;
        let output = self.ctx.run(raw, |ctx| face.update(ctx));
        // "Never" is Duration::MAX, which no Instant can hold
        self.redraw_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|view| Instant::now().checked_add(view.repaint_delay));
        self.raster.update_textures(&output.textures_delta);
        let prims = self.ctx.tessellate(output.shapes, ppp);

        let pw = (self.size.width as f32 * ppp).round() as usize;
        let ph = (self.size.height as f32 * ppp).round() as usize;
        self.raster.resize(pw, ph);
        // Dark base in case any pixel escapes the full-screen backdrop.
        self.raster.clear([0x0a, 0x11, 0x14]);
        self.raster.paint(&prims, ppp);

        // (Re)build the CG-owned bitmap only when the size changes.
        if self.bitmap.is_null() || self.bitmap_size != (pw, ph) {
            if !self.bitmap.is_null() {
                CGContextRelease(self.bitmap);
            }
            self.bitmap = CGBitmapContextCreate(
                null_mut(), // CoreGraphics allocates
                pw,
                ph,
                8,
                pw * 4,
                self.colorspace,
                kCGImageAlphaPremultipliedLast,
            );
            self.bitmap_size = (pw, ph);
        }
        if self.bitmap.is_null() {
            return;
        }
        let dst = CGBitmapContextGetData(self.bitmap);
        if dst.is_null() {
            return;
        }
        std::ptr::copy_nonoverlapping(self.raster.fb.as_ptr(), dst as *mut u8, pw * ph * 4);
        let image = CGBitmapContextCreateImage(self.bitmap);
        if image.is_null() {
            return;
        }

        // Draw into the view's current CGContext at its bounds (points); the
        // context already carries the backing-scale transform, so the
        // physical-pixel image maps 1:1.
        let nsgc = send0(class("NSGraphicsContext"), sel("currentContext"));
        if !nsgc.is_null() {
            let cg = send0(nsgc, sel("CGContext"));
            if !cg.is_null() {
                let bounds = CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: self.size,
                };
                // Our framebuffer is top-to-bottom; the view is flipped, so
                // flip the y-axis to cancel CGContextDrawImage's bottom-up
                // default and land the image right-side up.
                CGContextSaveGState(cg);
                CGContextTranslateCTM(cg, 0.0, self.size.height);
                CGContextScaleCTM(cg, 1.0, -1.0);
                CGContextDrawImage(cg, bounds, image);
                CGContextRestoreGState(cg);
            }
        }
        CGImageRelease(image);
    }

    /// Ask AppKit to redraw the view on the next display pass.
    unsafe fn set_needs_display(&self) {
        send_void_bool(self.view, sel("setNeedsDisplay:"), 1);
    }

    /// The view is off screen: no more frames, and no knob stays in the hand.
    unsafe fn rest(view: Id) {
        let timer = ViewState::with(view, |state| {
            state.face.let_go();
            // (the button that is down comes up somewhere else)
            state.pending.push(Event::PointerButton {
                pos: state.mouse,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
            state.pending.push(Event::PointerGone);
            std::mem::replace(&mut state.timer, null_mut())
        });
        // Last, and outside: the timer may be all that keeps the view alive
        if let Some(timer) = timer.filter(|timer| !timer.is_null()) {
            let _: Id = send0(timer, sel("invalidate"));
        }
    }

    /// Take in where the mouse is and which keys are held.
    unsafe fn follow(&mut self, event: Id) {
        self.mouse = self.event_pos(event);
        self.modifiers = modifiers(send0(event, sel("modifierFlags")) as usize);
        self.pending.push(Event::PointerMoved(self.mouse));
        self.set_needs_display();
    }

    /// Convert an NSEvent's window-space location into egui points.
    unsafe fn event_pos(&self, event: Id) -> Pos2 {
        let win_pt = send0_point(event, sel("locationInWindow"));
        // convertPoint:fromView:nil -> our (flipped) view coordinates.
        let f: unsafe extern "C" fn(Id, Sel, CGPoint, Id) -> CGPoint =
            transmute(objc_msgSend as *const c_void);
        let local = f(self.view, sel("convertPoint:fromView:"), win_pt, null_mut());
        pos2(local.x as f32, local.y as f32)
    }
}

/// egui's modifiers from an NSEvent's `modifierFlags`.
fn modifiers(flags: usize) -> Modifiers {
    let held = |bit: usize| flags >> bit & 1 == 1;
    Modifiers {
        shift: held(17),
        ctrl: held(18),
        alt: held(19),
        mac_cmd: held(20),
        command: held(20),
    }
}

// ---------------------------------------------------------------------------
// The view's class
// ---------------------------------------------------------------------------

/// The view's class, null if AppKit can't be had. Made once, when the first
/// view is asked for, under a name nobody in this process has yet. All
/// plugins share one list of class names, and a host can have the CLAP, the
/// VST3 and the Audio Unit of Patina open together, in different versions:
/// with one name, a window would be drawn by the code of whichever came first.
unsafe fn view_class() -> Class {
    static CLASS: AtomicUsize = AtomicUsize::new(0);
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock();
    if CLASS.load(Ordering::Acquire) == 0 {
        CLASS.store(make_view_class() as usize, Ordering::Release);
    }
    CLASS.load(Ordering::Acquire) as Class
}

unsafe fn make_view_class() -> Class {
    // NSView only resolves once AppKit is mapped, and the AU hosting
    // service does not link it, so we pull AppKit in ourselves. This runs
    // ONLY lazily, when the host asks us to build a view: dlopen from a
    // library initializer re-enters the dyld lock and deadlocks the whole
    // hosting process (which reads to the user as the audio engine dying),
    // so nothing here may run at load time.
    let mut superclass = class("NSView");
    if superclass.is_null() {
        let appkit = CString::new("/System/Library/Frameworks/AppKit.framework/AppKit").unwrap();
        dlopen(appkit.as_ptr(), RTLD_LAZY);
        superclass = class("NSView");
    }
    if superclass.is_null() {
        return null_mut();
    }
    // (null while the name is taken)
    let class = (0..1000)
        .map(|n| CString::new(format!("PatinaView{n}")).unwrap())
        .map(|name| objc_allocateClassPair(superclass, name.as_ptr(), 0))
        .find(|class| !class.is_null())
        .unwrap_or(null_mut());
    if class.is_null() {
        return null_mut();
    }
    let ivar = CString::new(STATE_IVAR).unwrap();
    class_addIvar(
        class,
        ivar.as_ptr(),
        size_of::<*mut c_void>(),
        align_of::<*mut c_void>().trailing_zeros() as u8,
        CString::new("^v").unwrap().as_ptr(),
    );

    let add = |sel_name: &str, imp: *const c_void, types: &str| {
        class_addMethod(
            class,
            sel(sel_name),
            imp,
            CString::new(types).unwrap().as_ptr(),
        );
    };
    add("isFlipped", view_is_flipped as *const c_void, "B@:");
    // The out-of-process view bridge sizes the remote container from Auto
    // Layout, which reads this; without it the container collapses to 1×1.
    add(
        "intrinsicContentSize",
        intrinsic_content_size as *const c_void,
        "{CGSize=dd}@:",
    );
    add(
        "acceptsFirstMouse:",
        accepts_first_mouse as *const c_void,
        "B@:@",
    );
    add(
        "drawRect:",
        draw_rect as *const c_void,
        "v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
    );
    add("drawTick:", draw_tick as *const c_void, "v@:@");
    add("mouseDown:", mouse_down as *const c_void, "v@:@");
    add("mouseUp:", mouse_up as *const c_void, "v@:@");
    add("rightMouseDown:", right_mouse_down as *const c_void, "v@:@");
    add("rightMouseUp:", right_mouse_up as *const c_void, "v@:@");
    add("mouseMoved:", mouse_moved as *const c_void, "v@:@");
    add("mouseDragged:", mouse_moved as *const c_void, "v@:@");
    add("mouseExited:", mouse_exited as *const c_void, "v@:@");
    add("scrollWheel:", scroll_wheel as *const c_void, "v@:@");
    add(
        "viewDidMoveToWindow",
        view_did_move_to_window as *const c_void,
        "v@:",
    );
    add("dealloc", view_dealloc as *const c_void, "v@:");
    objc_registerClassPair(class);
    class
}

/// Start the ~30 Hz redraw timer. NSTimer RETAINS its target, so the view
/// cannot deallocate while this is live — `viewDidMoveToWindow` invalidates
/// it when the host pulls the view out of its window, otherwise the timer
/// outlives the plugin and keeps polling an AudioUnit the host has already
/// disposed (a use-after-free that reads as "the AU made things unstable").
unsafe fn schedule_redraw_timer(view: Id) -> Id {
    let sched: unsafe extern "C" fn(Id, Sel, f64, Id, Sel, Id, u8) -> Id =
        transmute(objc_msgSend as *const c_void);
    sched(
        class("NSTimer"),
        sel("scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:"),
        FRAME_INTERVAL,
        view,
        sel("drawTick:"),
        null_mut(),
        1,
    )
}

/// The host adds our view to a window to show the panel and removes it when
/// the panel closes. Track that to keep the redraw timer alive exactly as
/// long as the view is actually on screen.
unsafe extern "C" fn view_did_move_to_window(this: Id, _cmd: Sel) {
    guard((), || {
        if send0(this, sel("window")).is_null() {
            return ViewState::rest(this);
        }
        ViewState::with(this, |state| {
            if state.timer.is_null() {
                state.timer = schedule_redraw_timer(this);
            }
        });
    })
}

/// Run a body at an Objective-C entry point, swallowing any Rust panic.
/// Unwinding across the FFI boundary into AppKit is undefined behaviour and
/// takes the whole hosting process (and the audio engine) with it, so every
/// callback the host can invoke goes through here.
pub(crate) fn guard<F: FnOnce() -> R, R>(default: R, f: F) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => default,
    }
}

// --- View method implementations --------------------------------------------

unsafe extern "C" fn view_is_flipped(_this: Id, _cmd: Sel) -> u8 {
    1 // top-left origin, matching egui
}

unsafe extern "C" fn intrinsic_content_size(this: Id, _cmd: Sel) -> CGSize {
    slot(this).map_or(CGSize { width: 0.0, height: 0.0 }, |slot| slot.size)
}

unsafe extern "C" fn accepts_first_mouse(_this: Id, _cmd: Sel, _event: Id) -> u8 {
    1
}

unsafe extern "C" fn draw_rect(this: Id, _cmd: Sel, _dirty: CGRect) {
    guard((), || {
        ViewState::with(this, |state| {
            state.draw_current();
        });
    })
}

/// The timer does NOT repaint on its own. A repaint rasterises the whole
/// panel in software (millions of pixels), so doing it unconditionally at
/// frame rate burns a core forever and the AU host kills us for it. Instead
/// we poll the host — cheap — and only mark the view dirty when something has
/// actually changed there (`Watch`) or a frame that egui asked for is due.
/// Local interaction marks it dirty from the mouse handlers.
unsafe extern "C" fn draw_tick(this: Id, _cmd: Sel, _timer: Id) {
    guard((), || {
        // It was taken off screen from inside one of its own callbacks, when
        // its state could not be had
        if send0(this, sel("window")).is_null() {
            return ViewState::rest(this);
        }
        ViewState::with(this, |state| {
            let now = Instant::now();
            let due = state.redraw_at.is_some_and(|at| at <= now);
            if state.watch.moved(&*state.host, now) || due {
                state.redraw_at = None;
                state.set_needs_display();
            }
        });
    })
}

unsafe fn push_button(this: Id, event: Id, button: PointerButton, pressed: bool) {
    guard((), || {
        ViewState::with(this, |state| {
            state.follow(event);
            state.pending.push(Event::PointerButton {
                pos: state.mouse,
                button,
                pressed,
                modifiers: state.modifiers,
            });
        });
    })
}

unsafe extern "C" fn mouse_down(this: Id, _cmd: Sel, event: Id) {
    push_button(this, event, PointerButton::Primary, true);
}
unsafe extern "C" fn mouse_up(this: Id, _cmd: Sel, event: Id) {
    push_button(this, event, PointerButton::Primary, false);
}
unsafe extern "C" fn right_mouse_down(this: Id, _cmd: Sel, event: Id) {
    push_button(this, event, PointerButton::Secondary, true);
}
unsafe extern "C" fn right_mouse_up(this: Id, _cmd: Sel, event: Id) {
    push_button(this, event, PointerButton::Secondary, false);
}

/// The mouse moved, with or without a button down.
unsafe extern "C" fn mouse_moved(this: Id, _cmd: Sel, event: Id) {
    guard((), || {
        ViewState::with(this, |state| state.follow(event));
    })
}

unsafe extern "C" fn mouse_exited(this: Id, _cmd: Sel, _event: Id) {
    guard((), || {
        ViewState::with(this, |state| {
            state.pending.push(Event::PointerGone);
            state.set_needs_display();
        });
    })
}

unsafe extern "C" fn scroll_wheel(this: Id, _cmd: Sel, event: Id) {
    guard((), || {
        ViewState::with(this, |state| {
            let dx = send0_f64(event, sel("scrollingDeltaX")) as f32;
            let dy = send0_f64(event, sel("scrollingDeltaY")) as f32;
            state.follow(event);
            state.pending.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(dx, dy),
                modifiers: state.modifiers,
            });
        });
    })
}

unsafe extern "C" fn view_dealloc(this: Id, _cmd: Sel) {
    let ivar = CString::new(STATE_IVAR).unwrap();
    let mut ptr: *mut c_void = null_mut();
    object_getInstanceVariable(this, ivar.as_ptr(), &mut ptr);
    if !ptr.is_null() {
        object_setInstanceVariable(this, ivar.as_ptr(), null_mut());
        let state = Box::from_raw(ptr as *mut Slot).state.into_inner();
        // Stop the timer if it is still live (it retains the view, so it is
        // normally already invalidated by viewDidMoveToWindow).
        if !state.timer.is_null() {
            let _: Id = send0(state.timer, sel("invalidate"));
        }
        if !state.bitmap.is_null() {
            CGContextRelease(state.bitmap);
        }
        CGColorSpaceRelease(state.colorspace);
    }
    let sup = ObjcSuper {
        receiver: this,
        super_class: class("NSView"),
    };
    let send: unsafe extern "C" fn(*const ObjcSuper, Sel) =
        transmute(objc_msgSendSuper as *const c_void);
    send(&sup, sel("dealloc"));
}

// ---------------------------------------------------------------------------
// A view, from outside
// ---------------------------------------------------------------------------

/// A panel in a view of its own. Dropped, it comes off the screen and goes.
pub struct View(Id);

impl View {
    /// `window` on the `knobs` knobs of `host`. None if there is no AppKit. On
    /// the main thread only, as everything here.
    pub unsafe fn new(window: &Window, host: Arc<dyn ParamHost>, knobs: usize) -> Option<View> {
        let view_class = view_class();
        if view_class.is_null() {
            return None;
        }
        let (width, height) = window.size;
        let size = CGSize { width: width as f64, height: height as f64 };
        let frame = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size };
        let view = send0(view_class, sel("alloc"));
        let init: unsafe extern "C" fn(Id, Sel, CGRect) -> Id = transmute(objc_msgSend as *const c_void);
        let view = init(view, sel("initWithFrame:"), frame);
        if view.is_null() {
            return None;
        }

        // Layer-backed so the bitmap remotes through the ViewBridge.
        send_void_bool(view, sel("setWantsLayer:"), 1);

        // Track mouse-move/exit over the whole (auto-resizing) visible rect so
        // hover feedback works. Options: MouseEnteredAndExited(1) | MouseMoved(2)
        // | ActiveAlways(0x80) | InVisibleRect(0x200).
        let ta_init: unsafe extern "C" fn(Id, Sel, CGRect, u64, Id, Id) -> Id =
            transmute(objc_msgSend as *const c_void);
        let zero = CGSize { width: 0.0, height: 0.0 };
        let tracking = ta_init(
            send0(class("NSTrackingArea"), sel("alloc")),
            sel("initWithRect:options:owner:userInfo:"),
            CGRect { size: zero, ..frame },
            0x1 | 0x2 | 0x80 | 0x200,
            view,
            null_mut(),
        );
        send_void_id(view, sel("addTrackingArea:"), tracking);
        let _: Id = send0(tracking, sel("release"));

        // The redraw timer is NOT started here. NSTimer retains its target, so
        // a timer scheduled at construction keeps the view alive by itself: a
        // host that never puts the view in a window (or that drops it before
        // doing so) would leave a retained view with a live timer and no
        // -dealloc, forever. `viewDidMoveToWindow` starts it when the view goes
        // on screen and invalidates it when it comes off, which is exactly the
        // window in which redrawing means anything.
        let state = ViewState {
            view,
            size,
            watch: Watch::new(&*host, knobs, Instant::now()),
            face: (window.open)(host.clone()),
            host,
            ctx: egui::Context::default(),
            raster: Raster::new(),
            colorspace: CGColorSpaceCreateDeviceRGB(),
            bitmap: null_mut(),
            bitmap_size: (0, 0),
            start: Instant::now(),
            mouse: pos2(-1.0, -1.0),
            modifiers: Modifiers::NONE,
            pending: Vec::new(),
            redraw_at: None,
            timer: null_mut(),
        };
        let slot = Box::new(Slot { size, state: RefCell::new(state) });
        let ivar = CString::new(STATE_IVAR).unwrap();
        object_setInstanceVariable(view, ivar.as_ptr(), Box::into_raw(slot) as *mut c_void);

        // Ask for the first paint on the next display pass.
        send_void_bool(view, sel("setNeedsDisplay:"), 1);
        Some(View(view))
    }

    /// The view for a caller that keeps it itself.
    #[cfg(feature = "au")]
    pub unsafe fn autoreleased(self) -> Id {
        let view = std::mem::ManuallyDrop::new(self).0;
        send0(view, sel("autorelease"))
    }

    /// Show the view in `parent`, an NSView of the host's.
    #[cfg(feature = "plugin")]
    pub unsafe fn put_in(&self, parent: Id) {
        send_void_id(parent, sel("addSubview:"), self.0);
    }

    #[cfg(feature = "plugin")]
    pub unsafe fn hide(&self, hidden: bool) {
        send_void_bool(self.0, sel("setHidden:"), hidden as u8);
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // (off screen, so that the timer lets go of the view)
        unsafe {
            let _: Id = send0(self.0, sel("removeFromSuperview"));
            let _: Id = send0(self.0, sel("release"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NSEventModifierFlagShift and NSEventModifierFlagCommand, with the
    /// device-dependent low bits a real event carries.
    #[test]
    fn shift_and_command_reach_egui() {
        assert_eq!(modifiers(0x20102), Modifiers::SHIFT);
        assert_eq!(modifiers(0x100108), Modifiers::MAC_CMD | Modifiers::COMMAND);
        assert_eq!(modifiers(0x100), Modifiers::NONE);
    }

    /// The panel is drawn again for a sound whose knobs all stand where the
    /// last one's did, and only its macros are others.
    #[test]
    fn another_sounds_macros_are_drawn() {
        struct Host(AtomicUsize);
        impl ParamHost for Host {
            fn get(&self, _: usize) -> f32 {
                0.5
            }
            fn set(&self, _: usize, _: f32) {}
            fn begin_gesture(&self, _: usize) {}
            fn end_gesture(&self, _: usize) {}
            fn look_again(&self) -> bool {
                self.0.swap(0, Ordering::Relaxed) == 1
            }
        }
        let (host, start) = (Host(AtomicUsize::new(0)), Instant::now());
        let mut watch = Watch::new(&host, 3, start);
        assert!(!watch.moved(&host, start + LOOK_INTERVAL));
        host.0.store(1, Ordering::Relaxed);
        assert!(watch.moved(&host, start + 2 * LOOK_INTERVAL));
        assert!(!watch.moved(&host, start + 3 * LOOK_INTERVAL));
    }
}

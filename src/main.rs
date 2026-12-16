use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, SizedSample};
use dasp_sample::FromSample;
use eframe::egui_wgpu::wgpu;
use eframe::{egui, egui_wgpu};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina::ferry::Ferry;
use patina::midi_handler::MidiHandler;
use patina::osc;
use patina::song;
use patina::tune::booth::{self, Booth, Speaker};
use patina::tune::{roll, Vocal};
use patina::ui::{Doorbell, Seen, SynthUI, AUDIBLE};
use patina::voice_manager::VoiceManager;

/// How often the MIDI ports are re-scanned for a keyboard plugged in or
/// pulled out after launch, and a missing sound output is asked for.
const RESCAN_EVERY: Duration = Duration::from_secs(1);

impl eframe::App for SynthApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // A picture drawn without a graphics card takes a while. wgpu takes the
        // next one all the same, and on Windows they pile up: seconds from a
        // click to its picture, and a crash when the window closes.
        if self.by_hand {
            if let Some(pen) = frame.wgpu_render_state() {
                let before = Instant::now();
                let _ = pen.device.poll(wgpu::Maintain::Wait);
                lab::WAITED.store(before.elapsed().as_millis() as u64, Ordering::Relaxed);
            }
        }
        if let Some(rs) = frame.wgpu_render_state() {
            lab::picture(&rs.queue);
        }
        if self.scanned_at.elapsed() >= RESCAN_EVERY {
            self.midi.refresh();
            if let Some(booth) = self.sound.look() {
                self.ui.move_tuner_to(booth);
            }
            self.ui.set_sound_missing(self.sound.stream.is_none());
            self.scanned_at = Instant::now();
        }
        // Keep ticking even when the panel is idle so a hot-plugged keyboard
        // is noticed without waiting for a mouse move.
        ctx.request_repaint_after(RESCAN_EVERY);
        // A song starts with its window. The second frame is the first sign
        // that one has reached the screen; the window sleeps, so ask for it.
        // (egui may lay out one frame in several passes)
        if !self.sound.drawn {
            let passes = ctx.output(|o| o.num_completed_passes) as u64;
            if ctx.cumulative_pass_nr() > passes {
                self.sound.drawn = true;
                self.sound.start_song();
            } else {
                ctx.request_repaint();
            }
        }
        self.ui.update(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.ui.leave();
    }
}

mod lab {
    use super::*;
    use std::sync::atomic::{AtomicI32, AtomicU64};
    pub static WAITED: AtomicU64 = AtomicU64::new(0);
    pub static LOCK: AtomicU64 = AtomicU64::new(0);
    /// The sound's thread, as cpal leaves it and as it is then (0 is normal, 15 the highest).
    pub static PRIORITY: [AtomicI32; 2] = [AtomicI32::new(-99), AtomicI32::new(-99)];
    static PICTURES: AtomicU64 = AtomicU64::new(0);
    static BLOCKS: AtomicU64 = AtomicU64::new(0);
    static LARGEST: AtomicU64 = AtomicU64::new(0);
    static EMPTY: AtomicU64 = AtomicU64::new(0);
    static LATE: AtomicU64 = AtomicU64::new(0);
    static MISSING: AtomicU64 = AtomicU64::new(0);
    static SLOWEST: AtomicU64 = AtomicU64::new(0);

    pub fn priority() -> i32 {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetCurrentThread() -> *mut std::ffi::c_void;
                fn GetThreadPriority(thread: *mut std::ffi::c_void) -> i32;
            }
            // SAFETY: as in `the_sound_goes_first`
            return unsafe { GetThreadPriority(GetCurrentThread()) };
        }
        #[cfg(not(windows))]
        -99
    }

    pub fn picture(queue: &wgpu::Queue) {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let start = *START.get_or_init(Instant::now);
        let n = PICTURES.fetch_add(1, Ordering::Relaxed);
        let get = |x: &AtomicU64| x.load(Ordering::Relaxed);
        let ms = start.elapsed().as_millis();
        eprintln!("LAB {ms} frame {n} waited {}", get(&WAITED));
        eprintln!(
            "LAB {ms} sound {} blocks, largest {}, empty {}, late {}, missing {} us, slowest {} us, lock {} us, priority {} then {}",
            get(&BLOCKS), get(&LARGEST), get(&EMPTY), get(&LATE), get(&MISSING),
            SLOWEST.swap(0, Ordering::Relaxed), LOCK.swap(0, Ordering::Relaxed),
            PRIORITY[0].load(Ordering::Relaxed), PRIORITY[1].load(Ordering::Relaxed)
        );
        let asked = Instant::now();
        queue.on_submitted_work_done(move || {
            eprintln!("LAB {} done {n} after {}", start.elapsed().as_millis(), asked.elapsed().as_millis())
        });
    }

    /// Windows asks for as many frames as are free. All of them: it had run dry. Otherwise the rest is
    /// how long the block may take before it does.
    pub struct Block(Instant, u64);
    impl Block {
        pub fn begin(frames: usize) -> Self {
            BLOCKS.fetch_add(1, Ordering::Relaxed);
            let largest = LARGEST.fetch_max(frames as u64, Ordering::Relaxed);
            if frames as u64 >= largest {
                EMPTY.fetch_add(1, Ordering::Relaxed);
            }
            Block(Instant::now(), largest.saturating_sub(frames as u64) * 1_000_000 / 48_000)
        }
    }
    impl Drop for Block {
        fn drop(&mut self) {
            let took = self.0.elapsed().as_micros() as u64;
            SLOWEST.fetch_max(took, Ordering::Relaxed);
            if self.1 > 0 && took > self.1 {
                LATE.fetch_add(1, Ordering::Relaxed);
                MISSING.fetch_add(took - self.1, Ordering::Relaxed);
            }
        }
    }
}

struct SynthApp {
    ui: SynthUI,
    /// There is no graphics card: the processor draws the window.
    by_hand: bool,
    sound: Sound,
    /// Owns every open MIDI input; dropping the app closes the ports.
    midi: MidiHandler,
    scanned_at: Instant,
}

/// What the command line asks to be played.
struct Order {
    song: Option<String>,
    patch: Option<String>,
    keys: Option<String>,
}

impl Order {
    /// An engine for `rate` with everything on it, and the song's vocals. The
    /// window edits their notes; the song plays them as they are in its file
    /// now.
    fn set_up(&self, rate: f32) -> Result<(VoiceManager, Option<song::Player>, Vec<Vocal>), Box<dyn std::error::Error>> {
        let mut engine = VoiceManager::new(rate, 10); // 10 voices
        let Some(path) = &self.song else {
            return Ok((engine, None, Vec::new()));
        };
        let mut song = song::load_song_with_patch(path, self.patch.as_deref())?;
        println!("Song: playing {} events", song.events.len());
        let sounds = self
            .keys
            .as_ref()
            .map(|names| patina::keys::twins(&mut song, names).map_err(|e| format!("--keys {e}")))
            .transpose()?
            .unwrap_or_default();
        let vocals = std::mem::take(&mut song.vocals);
        let player = song::Player::new(&mut engine, song);
        for sound in &sounds {
            println!("Keys: {}", sound.offer.name);
            if let Some(caution) = sound.offer.caution {
                println!("Keys: {caution}");
            }
        }
        patina::keys::open(sounds, &mut engine);
        Ok((engine, Some(player), vocals))
    }
}

/// A sound output and how it wants its samples.
struct Output {
    device: cpal::Device,
    config: cpal::SupportedStreamConfig,
}

impl Output {
    fn find() -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host().default_output_device().ok_or("there is no output")?;
        let config = output_config(&device).ok_or("there is no output that can be used")?;
        Ok(Self { device, config })
    }

    fn rate(&self) -> f32 {
        self.config.sample_rate().0 as f32
    }
}

/// The sound output and all that plays on it. The window opens without one,
/// and it is asked for again until it is there.
struct Sound {
    order: Order,
    voice_manager: Arc<Mutex<VoiceManager>>,
    osc: Option<Arc<Mutex<osc::Player>>>,
    bell: Arc<Doorbell>,
    stream: Option<cpal::Stream>,
    /// The output it plays on.
    on: String,
    pulse: Pulse,
    /// The engine's own rate.
    rate: f32,
    /// It stays when the stream goes.
    song: Option<Arc<Mutex<song::Player>>>,
    /// Starts the song (`--play`), once the window has drawn.
    cue: Option<Arc<AtomicBool>>,
    drawn: bool,
    /// Seconds without a sound output, and the reason last given.
    missed: u32,
    why: String,
}

/// A lost output may report errors for ever, one error, or nothing at all: on
/// Windows cpal waits without end for a device that is gone. What they have in
/// common is that nobody asks for the next block.
#[derive(Default)]
struct Pulse {
    /// Goes up with every block.
    blocks: Arc<AtomicU32>,
    seen: u32,
    still: i32,
}

impl Pulse {
    /// So many looks without a block, a second apart, and it's gone. While a
    /// computer sleeps nobody looks, so that alone doesn't count.
    const PATIENCE: i32 = 3;
    /// One that was just opened may take longer: Bluetooth headphones, or a
    /// computer that wakes up.
    const TO_START: i32 = 10;

    /// Has any output played the engine yet? (One can open and never ask.)
    fn was_heard(&self) -> bool {
        self.blocks.load(Ordering::Relaxed) > 0
    }

    fn begin(&mut self) {
        self.still = Self::PATIENCE - Self::TO_START;
    }

    /// Once a second.
    fn is_gone(&mut self) -> bool {
        let blocks = self.blocks.load(Ordering::Relaxed);
        let moved = std::mem::replace(&mut self.seen, blocks) != blocks;
        self.still = if moved { 0 } else { self.still + 1 };
        self.still >= Self::PATIENCE
    }
}

impl Sound {
    fn start_song(&mut self) {
        if let Some(cue) = self.cue.take() {
            cue.store(true, Ordering::Relaxed);
        }
    }

    /// Say why there is no sound, once for each reason.
    fn explain(&mut self, e: Box<dyn std::error::Error>) {
        let why = e.to_string();
        if why != self.why {
            eprintln!("No sound yet: {why}. Patina will ask again. (Into a file: --render, see --help)");
            self.why = why;
        }
    }

    /// Once a second. Ask for a sound output if there is none: after 1, 2, 4
    /// and 8 seconds, then about every ten. (ALSA writes to the terminal each
    /// time.) One that asks for nothing any more is gone. A new one plays the
    /// phrases of this booth.
    fn look(&mut self) -> Option<Arc<Booth>> {
        if self.stream.is_some() {
            if self.pulse.is_gone() {
                println!("The sound output is gone.");
            } else if !self.should_move() {
                if self.pulse.still > 0 {
                    self.voice_manager.lock().nobody_listens = self.pulse.was_heard();
                }
                return None;
            }
            self.stream = None;
        }
        // (an engine that was never heard is replaced as a whole)
        self.voice_manager.lock().nobody_listens = self.pulse.was_heard();
        // What comes by OSC moves the panel all the same
        if let Some(osc) = &self.osc {
            osc.lock().pass(&mut self.voice_manager.lock());
        }
        self.missed += 1;
        if self.missed.is_power_of_two() || self.missed % 10 == 0 {
            match self.come_late() {
                Ok(booth) => return Some(booth),
                Err(e) => self.explain(e),
            }
        }
        None
    }

    /// Has the system chosen another output, headphones just plugged in? On
    /// Windows a stream stays where it was opened; on a Mac, and with a sound
    /// server on Linux, it moves by itself.
    fn should_move(&mut self) -> bool {
        if !cfg!(windows) {
            return false;
        }
        let device = cpal::default_host().default_output_device();
        let Some(name) = device.and_then(|device| device.name().ok()) else {
            return false;
        };
        // (one that can't be used is no reason to leave one that plays)
        if name == self.on || Output::find().is_err() {
            return false;
        }
        println!("The system's sound output is now {name}.");
        true
    }

    /// Play on after a gap: a song goes on where it was, at any sample rate.
    /// But an engine that was never heard is full of notes nobody waits for any
    /// more, so there is a new one.
    fn come_late(&mut self) -> Result<Arc<Booth>, Box<dyn std::error::Error>> {
        let output = Output::find()?;
        if !self.pulse.was_heard() {
            let (mut engine, player, _) = self.order.set_up(output.rate())?;
            {
                let osc = self.osc.as_ref().map(|osc| osc.lock());
                let mut vm = self.voice_manager.lock();
                keep_the_panel(&vm, &mut engine)?;
                if let Some(mut osc) = osc {
                    osc.move_to(&mut engine);
                }
                *vm = engine;
                self.rate = output.rate();
            }
            self.put_on(player);
        }
        let (booth, speaker) = booth::open(output.rate());
        self.open(output, speaker)?;
        Ok(booth)
    }

    fn put_on(&mut self, player: Option<song::Player>) {
        self.cue = player.as_ref().map(song::Player::cue);
        self.song = player.map(|player| Arc::new(Mutex::new(player)));
    }

    /// Play the song, the engine and the note page's phrases on `output`.
    fn open(&mut self, output: Output, speaker: Speaker) -> Result<(), Box<dyn std::error::Error>> {
        if self.drawn {
            self.start_song();
        }
        let stream = match output.config.sample_format() {
            SampleFormat::F32 => self.play_on::<f32>(&output, speaker),
            SampleFormat::I32 => self.play_on::<i32>(&output, speaker),
            SampleFormat::I16 => self.play_on::<i16>(&output, speaker),
            SampleFormat::U16 => self.play_on::<u16>(&output, speaker),
            SampleFormat::I8 => self.play_on::<i8>(&output, speaker),
            SampleFormat::U8 => self.play_on::<u8>(&output, speaker),
            format => return Err(format!("unsupported sample format {format:?}").into()),
        }?;
        stream.play()?;
        self.on = output.device.name()?;
        println!("Output device: {}", self.on);
        println!("Selected output config: {:?}", output.config);
        self.stream = Some(stream);
        self.pulse.begin();
        self.missed = 0;
        self.why.clear();
        Ok(())
    }

    fn play_on<T>(&self, output: &Output, mut speaker: Speaker) -> Result<cpal::Stream, cpal::BuildStreamError>
    where
        T: Sample + SizedSample + FromSample<f32>,
    {
        let config = output.config.config();
        let channels = config.channels as usize;
        let (vm, song, osc) = (Arc::clone(&self.voice_manager), self.song.clone(), self.osc.clone());
        let bell = Arc::clone(&self.bell);
        let (blocks, blocks_so_far) = (Arc::clone(&self.pulse.blocks), Arc::clone(&self.pulse.blocks));
        let mut said_at = None;
        let mut ferry = Ferry::new(self.rate, output.rate());
        if ferry.is_some() {
            println!("The engine stays at {} Hz.", self.rate);
        }
        let (mut seen, mut begun) = (None, false);
        output.device.build_output_stream(
            &config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                if !std::mem::replace(&mut begun, true) {
                    lab::PRIORITY[0].store(lab::priority(), Ordering::Relaxed);
                    if std::env::var_os("LAB_EQUAL").is_none() {
                        the_sound_goes_first();
                    }
                    lab::PRIORITY[1].store(lab::priority(), Ordering::Relaxed);
                }
                // (nobody else has these two while a stream runs)
                let mut song = song.as_ref().map(|song| song.lock());
                let mut osc = osc.as_ref().map(|osc| osc.lock());
                let (song, osc) = (song.as_deref_mut(), osc.as_deref_mut());
                write_data(data, channels, &vm, song, osc, ferry.as_mut(), &mut speaker, &bell, &mut seen);
                blocks.fetch_add(1, Ordering::Relaxed);
            },
            // (a lost device can fail thousands of times a second)
            move |err| {
                let now = Some(blocks_so_far.load(Ordering::Relaxed));
                if std::mem::replace(&mut said_at, now) != now {
                    eprintln!("an error occurred on stream: {err}");
                }
            },
            None,
        )
    }
}

/// Nothing else on this computer may keep the sound waiting. cpal asks Windows
/// for that as well, but it hands over the thread's number where a handle
/// belongs (`boost_current_thread_priority`, 0.15.3), and nothing happens. To
/// be called once, by the thread that makes the sound.
fn the_sound_goes_first() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const TIME_CRITICAL: i32 = 15;
        // SAFETY: that handle always stands for the thread that asks, and
        // nobody has to close it.
        unsafe { SetThreadPriority(GetCurrentThread(), TIME_CRITICAL) };
    }
}

/// Every control as the window has it, the sound the keys play, and where the
/// player's wheels and pedal stand, from one engine to the next.
fn keep_the_panel(from: &VoiceManager, to: &mut VoiceManager) -> Result<(), String> {
    patina::patch::apply(to, &patina::patch::serialize(&from.params))?;
    to.play_keys_on(from.keys_channel());
    to.take_hands_of(from);
    Ok(())
}

/// Windows gives a program that was double-clicked a terminal of its own, and
/// a black window stood behind the synth. If nobody else is in that terminal,
/// close it. Started from somebody's terminal, or with its output going into a
/// file, Patina goes on writing there. Says whether errors have lost their
/// reader.
#[cfg(windows)]
fn close_our_own_terminal() -> bool {
    use std::io::IsTerminal;
    const OUTPUT: u32 = -11i32 as u32;
    const ERRORS: u32 = -12i32 as u32;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(ids: *mut u32, room: u32) -> u32;
        fn FreeConsole() -> i32;
        fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
    }
    let ways = [(OUTPUT, std::io::stdout().is_terminal()), (ERRORS, std::io::stderr().is_terminal())];
    let mut ids = [0u32; 2];
    // SAFETY: the list has the room that is given. What went to the closed
    // terminal gets no output at all, which the standard library drops
    // quietly; the old handle could soon belong to something else.
    unsafe {
        if GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) != 1 {
            return false;
        }
        FreeConsole();
        for (which, to_terminal) in ways {
            if to_terminal {
                SetStdHandle(which, std::ptr::null_mut());
            }
        }
    }
    ways[1].1
}

#[cfg(windows)]
fn show_in_a_box(text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(over: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const AN_ERROR_IN_FRONT: u32 = 0x10 | 0x10000;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("Patina"));
    // SAFETY: both end with a zero and live until the box is closed.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), AN_ERROR_IN_FRONT) };
}

fn run(order: Order, osc: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let output = Output::find();
    let rate = output.as_ref().map_or(48_000.0, Output::rate);
    let (mut engine, player, vocals) = order.set_up(rate)?;
    // (without an output the speaker goes, and the note page is silent)
    let (booth, speaker) = booth::open(rate);
    let tuner = order.song.as_deref().and_then(|path| {
        roll::Page::open(path, vocals, booth).unwrap_or_else(|e| {
            eprintln!("the tuner stays closed: {e}");
            None
        })
    });
    let osc = osc.map(|address| osc::listen(address, &mut engine)).transpose()?;

    let voice_manager = Arc::new(Mutex::new(engine));
    let midi = MidiHandler::new(Arc::clone(&voice_manager));
    let doorbell = Arc::new(Doorbell::default());
    let mut sound = Sound {
        order,
        voice_manager: Arc::clone(&voice_manager),
        osc: osc.map(|osc| Arc::new(Mutex::new(osc))),
        bell: Arc::clone(&doorbell),
        stream: None,
        on: String::new(),
        pulse: Pulse::default(),
        rate,
        song: None,
        cue: None,
        drawn: false,
        missed: 0,
        why: String::new(),
    };
    sound.put_on(player);
    if let Err(e) = output.and_then(|output| sound.open(output, speaker)) {
        sound.explain(e);
    }

    let mut ui = SynthUI::new(voice_manager);
    ui.set_sound_missing(sound.stream.is_none());
    if let Some(page) = tuner {
        ui.set_tuner(page, false);
    }

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: who_draws(),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(patina::ui::WINDOW)
            .with_min_inner_size(patina::ui::WINDOW_MIN)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_fullsize_content_view(true),
        ..Default::default()
    };

    eframe::run_native(
        "Patina",
        options,
        Box::new(|cc| {
            let mut by_hand = false;
            // The WGSL sky/glass pipeline lives in egui's callback resources
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                let by = rs.adapter.get_info();
                println!("Window: drawn by {} ({:?})", by.name, by.backend);
                println!("It is a {:?}", by.device_type);
                by_hand = by.device_type == wgpu::DeviceType::Cpu && std::env::var_os("LAB_ASBEFORE").is_none();
                if by_hand {
                    // (it would keep the whole processor busy)
                    println!("Window: no graphics card, so the sky stands still");
                } else {
                    patina::aurora_gpu::init(rs);
                    ui.set_gpu_available(true);
                }
            }
            doorbell.answer(cc.egui_ctx.clone());
            Ok(Box::new(SynthApp {
                ui,
                by_hand,
                sound,
                midi,
                scanned_at: Instant::now(),
            }))
        }),
    )
    .map_err(|e| no_window(&e))?;

    Ok(())
}

/// Why there is no window, for whoever wanted one.
fn no_window(why: &eframe::Error) -> String {
    use egui_wgpu::WgpuError;
    let why = match why {
        eframe::Error::Wgpu(WgpuError::NoSuitableAdapterFound(_) | WgpuError::CreateSurfaceError(_)) => {
            "no graphics driver on this computer can draw it".to_string()
        }
        other => other.to_string(),
    };
    format!("Patina can't open its window: {why}. It can still play a song into a file, see patina --help")
}

/// The window's way to the graphics card. On Windows Patina chooses it.
fn who_draws() -> egui_wgpu::WgpuConfiguration {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut options = egui_wgpu::WgpuConfiguration::default();
    #[cfg(windows)]
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        let asks_for = Arc::clone(&setup.device_descriptor);
        setup.native_adapter_selector =
            Some(Arc::new(move |all: &[wgpu::Adapter], window: Option<&wgpu::Surface<'_>>| {
                pick_who_draws(all, window, |a| asks_for(a).required_limits)
            }));
    }
    options
}

/// The first that can draw this window and has all that eframe will ask of it,
/// with Direct3D 12 behind everything else. Left to itself wgpu puts it before
/// the OpenGL of an old graphics card, and the weakest of them have less in
/// Direct3D 12 than eframe asks for: no window.
#[cfg(windows)]
fn pick_who_draws(
    all: &[wgpu::Adapter],
    window: Option<&wgpu::Surface<'_>>,
    asks_for: impl Fn(&wgpu::Adapter) -> wgpu::Limits,
) -> Result<wgpu::Adapter, String> {
    let can = |a: &&wgpu::Adapter| {
        window.iter().all(|window| a.is_surface_supported(window)) && asks_for(*a).check_limits(&a.limits())
    };
    let turn = |a: &&wgpu::Adapter| turn_to_draw(a.get_info().backend, a.get_info().device_type);
    let first = all.iter().filter(can).min_by_key(turn);
    first.cloned().ok_or_else(|| format!("none of {} can", all.len()))
}

/// The smallest is asked first (the kinds of graphics card in wgpu's order).
#[cfg(any(windows, test))]
fn turn_to_draw(by: wgpu::Backend, card: wgpu::DeviceType) -> (bool, u8) {
    let card = match card {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::Other => 2,
        wgpu::DeviceType::VirtualGpu => 3,
        wgpu::DeviceType::Cpu => 4,
    };
    (by == wgpu::Backend::Dx12, card)
}

fn write_data<T>(
    output: &mut [T],
    channels: usize,
    voice_manager: &Mutex<VoiceManager>,
    mut player: Option<&mut song::Player>,
    mut osc: Option<&mut osc::Player>,
    mut ferry: Option<&mut Ferry>,
    speaker: &mut Speaker,
    bell: &Doorbell,
    seen: &mut Seen,
) where
    T: Sample + FromSample<f32>,
{
    let _lab = lab::Block::begin(output.len() / channels);
    // Lock once per callback, not once per frame
    let lab_asked = Instant::now();
    let mut vm = voice_manager.lock();
    lab::LOCK.fetch_max(lab_asked.elapsed().as_micros() as u64, Ordering::Relaxed);
    if let Some(osc) = osc.as_mut() {
        // (what was due before a new output's first block is over)
        if seen.is_none() || vm.nobody_listens {
            osc.pass(&mut vm);
        }
        osc.start_block();
    }
    // (before the song goes on: its drums are pads too)
    vm.nobody_listens = false;
    speaker.start_block();
    let mut peak = 0.0f32;
    for frame in output.chunks_mut(channels) {
        let mut engine = || {
            if let Some(player) = player.as_mut() {
                player.step(&mut vm);
            }
            if let Some(osc) = osc.as_mut() {
                osc.step(&mut vm);
            }
            vm.render_next()
        };
        let (left, right) = speaker.mix(match ferry.as_mut() {
            Some(ferry) => ferry.next(engine),
            None => engine(),
        });
        peak = peak.max(left.abs()).max(right.abs());
        // A mono device hears both sides
        if let [mono] = frame {
            *mono = T::from_sample(0.5 * (left + right));
            continue;
        }
        for (i, sample) in frame.iter_mut().enumerate() {
            *sample = T::from_sample(if i % 2 == 0 { left } else { right });
        }
    }
    bell.ring(&vm, seen, peak > AUDIBLE);
}

/// The device configuration to open, of those in a sample format the app can
/// write: stereo before more channels before mono, then 48 kHz, 44.1 kHz or
/// the supported rate nearest 48, then the better format. (ALSA lists a
/// device's mono configuration first.)
fn output_config(device: &cpal::Device) -> Option<cpal::SupportedStreamConfig> {
    const FORMATS: [SampleFormat; 6] = [
        SampleFormat::F32,
        SampleFormat::I32,
        SampleFormat::I16,
        SampleFormat::U16,
        SampleFormat::I8,
        SampleFormat::U8,
    ];
    device
        .supported_output_configs()
        .ok()?
        .filter_map(|range| {
            let format = FORMATS.iter().position(|f| *f == range.sample_format())?;
            let layout = match range.channels() {
                2 => 0,
                1 => 2,
                _ => 1,
            };
            let (lo, hi) = (range.min_sample_rate().0, range.max_sample_rate().0);
            let (rate_rank, rate) = [48_000, 44_100]
                .into_iter()
                .enumerate()
                .find(|(_, r)| (lo..=hi).contains(r))
                .unwrap_or((2, 48_000u32.clamp(lo, hi)));
            let config = range.with_sample_rate(cpal::SampleRate(rate));
            Some(((layout, rate_rank, format), config))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, config)| config)
}

/// Build a one-track song that just says the phrase: each word is a
/// dash-joined ARPAbet syllable spoken on A2 with full intonation —
/// stress digits (`P-AH-T-IY1-N-AH`) place the pitch accents, `.` and
/// `?` end phrases with falls and rises, and the last word falls by
/// default. Mostly dry voice, a whisper of talk-boxed carrier under it.
fn say_song(text: &str) -> String {
    let mut s = String::from(
        "bpm 60\ngate 0.97\n\
         automate vox_dry\n0.9\n\
         automate vox_level\n0.3\n\
         automate vox_vibrato\n0.12\n\
         automate vox_intonation\n0.85\n\
         automate reverb_wet\n0.2\n\
         track say vox vel=0.85\n",
    );
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let mut word = (*word).to_string();
        let phrase_end = word.ends_with('.') || word.ends_with('?');
        if i + 1 == words.len() && !phrase_end {
            word.push('.'); // a statement ends with a fall
        }
        let n = word.split('-').count();
        // A breath between words, a longer one between phrases
        let pause = if phrase_end { 0.45 } else { 0.15 };
        s.push_str(&format!(
            "A2:{:.2}={} R:{} ",
            0.25 + 0.15 * n as f64,
            word,
            pause
        ));
    }
    s.push('\n');
    s
}

const USAGE: &str = "\
Patina: analog synth simulator

USAGE:
    patina                                   open the synth (silent until played)
    patina --play <song>                     open the synth and play a song file
    patina --play <tune.mid> --patch <NAME>  play a MIDI file on patches/NAME.patch
    patina --play <song> --keys <TRACK>      ... and play the sound of one of its
                                             tracks on the keyboard, or over MIDI
                                             (growl,piano: choose in the window)
    patina --osc <port | address:port>       ... and let other programs play it over
                                             Open Sound Control (also with --play)
    patina --play <song> --render <out.wav>  bounce a song offline, no audio device
    patina --play <song> --render-stems <dir>
                                             one wav per track, soloed through the
                                             full engine, with a level table
    patina --play <song> --export-events <out.json>
                                             the parsed score as timed events
    patina --play <song> --export-midi <out.mid>
                                             its notes, tempos and sections for a
                                             sequencer (--range ..64 ends it there,
                                             --solo and --mute choose tracks)
    patina --play <song> --export-logic <dir>
                                             the same as song.mid, for Logic
    patina --say \"HH-AH-L-OW\" [--out <out.wav>]
                                             speak a phrase through the voice box
    patina --params                          print every automatable parameter
    patina feel <song | file.wav> [options]  what a body under the subwoofer would
                                             feel (patina feel --help)
    patina listen <song>                     what a mixing engineer would notice:
                                             hidden tracks, fights, mono, level
    patina tune <take.wav | song> [options]  the notes a vocal take sings, and a
                                             tuned take before/after with checks
                                             (patina tune --help)
    patina plate-modes --out <modes.bin> [--sheet <figures.png>]
                                             a metal plate's mode shapes, for a film
    patina --plate-energy <song> <out.bin> [--track <NAME>] [--fps <60>]
                                             how much each mode of a plate track rings
    patina --help                            show this message

RENDER OPTIONS (also the `bounce` example's):
{render}
{audition}

ENVIRONMENT:
    PATINA_LANES=N   --render runs its voice cards on N threads (bit-identical)

Song format reference: the header of src/song.rs, and docs/songs.md.";

fn usage() -> String {
    USAGE
        .replace("{render}", patina::render::RenderOptions::USAGE)
        .replace("{audition}", patina::audition::USAGE)
}

/// What `flag` writes to: the word behind it, if the flag is there. A
/// forgotten one is an error, or the song would start to play instead.
fn written_to<'a>(args: &'a [String], flag: &str, what: &str) -> Result<Option<&'a str>, String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Ok(None);
    };
    match args.get(i + 1) {
        Some(name) if !name.starts_with("--") => Ok(Some(name)),
        _ => Err(format!("{flag} needs {what}")),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().collect();

    // `patina feel <song.song | file.wav> [options]`: what a body in the
    // floor or soil under the subwoofer would feel (src/feel.rs)
    if args.get(1).map(String::as_str) == Some("feel") {
        return patina::feel::cli(&args[2..]).map_err(Into::into);
    }
    // `patina listen <song.song>`: what a mixing engineer would notice
    // (src/listen.rs)
    if args.get(1).map(String::as_str) == Some("listen") {
        return patina::listen::cli(&args[2..]).map_err(Into::into);
    }
    // `patina tune <take.wav | song.song> [options]`: the vocal tuner's
    // note table, before/after and checks (src/tune)
    if args.get(1).map(String::as_str) == Some("tune") {
        return patina::tune::cli::cli(&args[2..]).map_err(Into::into);
    }
    // `patina guitar-check ...`: objective checks of the modelled guitar
    // against published measurements (src/guitar/check.rs)
    if args.get(1).map(String::as_str) == Some("guitar-check") {
        let report = patina::guitar::check::run(&args[2..])?;
        print!("{report}");
        return Ok(());
    }
    // `patina plate-modes ...` and `patina --plate-energy song out.bin`: the
    // metal plate's shapes and ringing, for a film (src/plate/export.rs)
    if matches!(args.get(1).map(String::as_str), Some("plate-modes" | "--plate-energy")) {
        return patina::plate::export::cli(&args[1..]).map_err(Into::into);
    }
    // Help never touches the audio device: it must work on a headless box
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage());
        return Ok(());
    }
    let options = patina::render::RenderOptions::from_args(&mut args)?;

    // `patina --params`: the automatable parameter chart, straight from
    // the single source of truth (song::PARAM_DEFS + Param::range) — the
    // same rows the parser, the CC map, and the sweep test read
    if args.iter().any(|a| a == "--params") {
        println!(
            "{:<16} {:>10} {:>10}  {:<5} {}",
            "name", "min", "max", "curve", "cc"
        );
        for def in song::PARAM_DEFS {
            let (lo, hi, curve) = def.param.range();
            let curve = match curve {
                song::Curve::Lin => "lin",
                song::Curve::Log => "log",
                song::Curve::Step => "step",
            };
            let cc = def.cc.map(|c| c.to_string()).unwrap_or_default();
            println!(
                "{:<16} {:>10} {:>10}  {:<5} {}",
                def.name, lo, hi, curve, cc
            );
        }
        return Ok(());
    }

    // `patina --say "HH-AH-L-OW W-ER-L-D" [--out say.wav]`: render the
    // voice box speaking a phrase, no window, no audio device
    if let Some(text) = args
        .iter()
        .position(|a| a == "--say")
        .and_then(|i| args.get(i + 1))
    {
        let out = args
            .iter()
            .position(|a| a == "--out")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .unwrap_or("renders/say.wav");
        let song = song::parse_song_text(&say_song(text))?;
        patina::render::render_with(song, out, &options)?;
        return Ok(());
    }

    let song_path = args
        .iter()
        .position(|a| a == "--play")
        .and_then(|i| args.get(i + 1))
        .cloned();
    // No --play given: open silent. Songs only play when asked for.
    let song_path = song_path.as_deref();
    // `--play tune.mid --patch NAME`: the voice (patches/NAME.patch) every
    // melodic channel of a MIDI file plays; Init when absent
    let patch = args
        .iter()
        .position(|a| a == "--patch")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let patch = patch.as_deref();
    // `--osc 9000`: this machine only; `--osc 0.0.0.0:9000`: the network too
    let osc = match args.iter().position(|a| a == "--osc") {
        Some(i) => Some(args.get(i + 1).ok_or("--osc takes a port or address:port")?.as_str()),
        None => None,
    };
    // `--play x.song --keys growl`: the keyboard plays that track's sound;
    // `--keys growl,piano`: the first, and the others at a click
    let keys = match args.iter().position(|a| a == "--keys") {
        Some(i) => Some(args.get(i + 1).ok_or("--keys takes the name of a track, or several: growl,piano")?.as_str()),
        None => None,
    };
    if keys.is_some() && song_path.is_none() {
        return Err("--keys plays the sound of a song's track: --play <song> --keys TRACK".into());
    }
    if patch.is_some() && song_path.is_none() {
        return Err("--patch voices a MIDI file: --play <file.mid> --patch NAME".into());
    }

    // Offline bounce: no window, no audio device, exits when the file is
    // done. `--no-normalize` keeps the engine's exact gain for
    // measurement renders.
    if let Some(out) = written_to(&args, "--render", "a file")? {
        let song = song_path.ok_or("--render requires --play <song.song>")?;
        let events = song::load_song_with_patch(song, patch)?;
        patina::render::render_with(events, out, &options)?;
        return Ok(());
    }

    // The parsed score as JSON: `--play x.song --export-events out.json`
    if let Some(out) = written_to(&args, "--export-events", "a file")? {
        let song = song_path.ok_or("--export-events requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::export_events(&song, out)?;
        return Ok(());
    }

    // The notes as MIDI: `--play x.song --export-midi out.mid`, or as song.mid
    // in a folder for Logic: `--export-logic <dir>`
    let midi_path = match written_to(&args, "--export-logic", "a folder")? {
        Some(dir) => {
            std::fs::create_dir_all(dir)?;
            Some(format!("{dir}/song.mid"))
        }
        None => written_to(&args, "--export-midi", "a file")?.map(String::from),
    };
    if let Some(out) = midi_path {
        let song = song_path.ok_or("--export-midi and --export-logic require --play <song.song>")?;
        patina::midi_write::export(&song::load_song_with_patch(song, patch)?, song, &options.audition, &out)?;
        return Ok(());
    }

    // One wav per track: `--play x.song --render-stems <dir>`
    if let Some(dir) = written_to(&args, "--render-stems", "a folder")? {
        let song = song_path.ok_or("--render-stems requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::render_stems_with(song, dir, &options)?;
        return Ok(());
    }

    let own = |text: Option<&str>| text.map(String::from);
    #[cfg(windows)]
    let unread = close_our_own_terminal();
    let ended = run(Order { song: own(song_path), patch: own(patch), keys: own(keys) }, osc);
    #[cfg(windows)]
    if let (true, Err(e)) = (unread, &ended) {
        show_in_a_box(&e.to_string());
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::{keep_the_panel, written_to};
    use patina::ui::SynthUI;
    use patina::voice_manager::VoiceManager;

    /// The sound output came late, and at another rate than the engine had.
    #[test]
    fn a_late_sound_output_finds_the_panel_as_it_was_left() {
        let silent = std::sync::Arc::new(parking_lot::Mutex::new(VoiceManager::new(48_000.0, 10)));
        let _window = SynthUI::new(silent.clone());
        let mut silent = silent.lock();
        let turned = "cutoff 432\ndr_kit 1\necho_time 0.31\ncomp_in 1\npitch_shift 3\n";
        patina::patch::apply(&mut silent, turned).unwrap();
        silent.note_on(60, 0.8);
        let mut heard = VoiceManager::new(44_100.0, 10);
        assert!(heard.params != silent.params);
        keep_the_panel(&silent, &mut heard).unwrap();
        assert!(heard.params == silent.params, "a control has moved");
        assert_eq!(heard.sample_rate(), 44_100.0);
        assert!(!heard.held_note_states()[60], "a key pressed in silence sounds now");
    }

    /// An old card's OpenGL doesn't say what kind of card it is, its Direct3D
    /// 12 does. Whoever has a window by OpenGL keeps it.
    #[test]
    fn direct3d_draws_only_what_nothing_else_can() {
        use super::{turn_to_draw as turn, wgpu::Backend::*, wgpu::DeviceType::*};
        assert!(turn(Gl, Other) < turn(Dx12, DiscreteGpu));
        assert!(turn(Vulkan, Cpu) < turn(Dx12, IntegratedGpu));
        assert!(turn(Vulkan, DiscreteGpu) < turn(Vulkan, IntegratedGpu));
        assert!(turn(Dx12, DiscreteGpu) < turn(Dx12, Cpu));
        // The lowest level of Direct3D 12 as wgpu counts it, and what eframe
        // asks of everything but OpenGL
        let weakest = super::wgpu::Limits {
            max_storage_buffers_per_shader_stage: 2,
            max_storage_textures_per_shader_stage: 2,
            ..Default::default()
        };
        assert!(!super::wgpu::Limits::default().check_limits(&weakest));
    }

    #[test]
    fn no_window_is_one_sentence() {
        use eframe::egui_wgpu::WgpuError::NoSuitableAdapterFound;
        let said = super::no_window(&eframe::Error::Wgpu(NoSuitableAdapterFound("none of 0 can".into())));
        assert!(said.starts_with("Patina can't open its window: no graphics driver"), "{said}");
    }

    #[test]
    fn an_output_that_asks_for_nothing_is_gone() {
        use std::sync::atomic::Ordering;
        let mut pulse = super::Pulse::default();
        pulse.begin();
        assert!(!pulse.was_heard(), "it has only opened");
        for _ in 0..5 {
            pulse.blocks.fetch_add(90, Ordering::Relaxed);
            assert!(!pulse.is_gone() && pulse.was_heard());
        }
        assert!(!pulse.is_gone(), "one late block");
        pulse.blocks.fetch_add(1, Ordering::Relaxed);
        let looks: Vec<bool> = (0..4).map(|_| pulse.is_gone()).collect();
        assert_eq!(looks, [false, false, false, true]);
        // The next one takes nine seconds to start
        pulse.begin();
        assert!((0..9).all(|_| !pulse.is_gone()));
        pulse.blocks.fetch_add(1, Ordering::Relaxed);
        let looks: Vec<bool> = (0..4).map(|_| pulse.is_gone()).collect();
        assert_eq!(looks, [false, false, false, true]);
    }

    /// Somebody hammers on the keys to find out why it's silent.
    #[test]
    fn keys_pressed_without_an_output_do_not_strike_later() {
        use patina::drums::DRUM_CHANNEL;
        let mut vm = VoiceManager::new(48_000.0, 10);
        vm.note_on(60, 0.8);
        vm.nobody_listens = true;
        vm.note_on(64, 0.8);
        assert!(vm.held_note_states()[60] && !vm.held_note_states()[64]);
        vm.note_off(60);
        vm.note_off(64);
        assert!(!vm.held_note_states().contains(&true), "a key let go in the gap hangs");
        // The next output asks for its first block
        let vm = parking_lot::Mutex::new(vm);
        let (mut speaker, bell) = (super::booth::open(48_000.0).1, super::Doorbell::default());
        super::write_data(&mut [0.0f32; 64], 2, &vm, None, None, None, &mut speaker, &bell, &mut None);
        let mut vm = vm.into_inner();
        vm.note_on(67, 0.8);
        assert!(vm.held_note_states()[67]);

        let snare = |gone: bool| {
            let mut vm = VoiceManager::new(48_000.0, 10);
            vm.nobody_listens = gone;
            vm.note_on_channel(38, 1.0, DRUM_CHANNEL);
            vm.nobody_listens = false;
            (0..4_800).map(|_| vm.render_next().0.abs()).fold(0.0, f32::max)
        };
        assert!(snare(true) < 1e-3 && snare(false) > 1e-2, "{} {}", snare(true), snare(false));
    }

    /// A song's drums are pads too, and it goes on in a new output's first
    /// block. Here every block is the first after a silence.
    #[test]
    fn a_song_loses_no_drum_to_the_silence() {
        use super::*;
        let play = |silence: bool| {
            let mut vm = VoiceManager::new(48_000.0, 10);
            let song = song::parse_song_text("bpm 120\ntrack beat kit=909\nBD SD BD SD\n").unwrap();
            let mut player = song::Player::new(&mut vm, song);
            player.cue().store(true, Ordering::Relaxed);
            let (vm, mut speaker, bell) = (Mutex::new(vm), booth::open(48_000.0).1, Doorbell::default());
            let (mut seen, mut heard) = (None, vec![0.0f32; 2 * 48_000 * 3]);
            for block in heard.chunks_mut(2 * 480) {
                vm.lock().nobody_listens = silence;
                write_data(block, 2, &vm, Some(&mut player), None, None, &mut speaker, &bell, &mut seen);
            }
            heard
        };
        let heard = play(true);
        assert!(heard.iter().any(|x| x.abs() > 1e-2), "no drum at all");
        assert!(heard == play(false), "a hit is missing");
    }

    #[test]
    fn a_forgotten_file_is_an_error() {
        let midi = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            written_to(&args, "--export-midi", "a file").map(|name| name.map(String::from))
        };
        assert_eq!(midi("patina --play x.song"), Ok(None));
        assert_eq!(midi("patina --play x.song --export-midi x.mid"), Ok(Some("x.mid".into())));
        let missing = Err("--export-midi needs a file".into());
        assert_eq!(midi("patina --play x.song --export-midi"), missing);
        // the next option is not a name
        assert_eq!(midi("patina --export-midi --play x.song"), missing);
    }
}

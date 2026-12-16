use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, SizedSample};
use dasp_sample::FromSample;
use eframe::egui_wgpu::wgpu;
use eframe::{egui, egui_wgpu};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina::midi_handler::MidiHandler;
use patina::osc;
use patina::song;
use patina::tune::booth::{self, Speaker};
use patina::tune::roll;
use patina::ui::{Doorbell, Seen, SynthUI, AUDIBLE};
use patina::voice_manager::VoiceManager;

/// How often the MIDI ports are re-scanned for a keyboard plugged in or
/// pulled out after launch.
const MIDI_RESCAN_EVERY: Duration = Duration::from_secs(1);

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
        if self.midi_scanned_at.elapsed() >= MIDI_RESCAN_EVERY {
            self.midi.refresh();
            self.ui.set_midi_missing(self.midi.missing());
            self.midi_scanned_at = Instant::now();
        }
        // Keep ticking even when the panel is idle so a hot-plugged keyboard
        // is noticed without waiting for a mouse move.
        ctx.request_repaint_after(MIDI_RESCAN_EVERY);
        // A song starts with its window. The second frame is the first sign
        // that one has reached the screen; the window sleeps, so ask for it.
        // (egui may lay out one frame in several passes)
        if let Some(cue) = &self.cue {
            let passes = ctx.output(|o| o.num_completed_passes) as u64;
            if ctx.cumulative_pass_nr() > passes {
                cue.store(true, Ordering::Relaxed);
                self.cue = None;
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
    /// Starts the song (`--play`) once the window has drawn.
    cue: Option<Arc<AtomicBool>>,
    _stream: cpal::Stream,
    /// Owns every open MIDI input; dropping the app closes the ports.
    midi: MidiHandler,
    midi_scanned_at: Instant,
}

fn run<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    song_path: Option<&str>,
    patch: Option<&str>,
    osc_address: Option<&str>,
    keys: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>>
where
    T: Sample + SizedSample + FromSample<f32>,
{
    let sample_rate = config.sample_rate.0 as f32;
    let channels = config.channels as usize;

    let mut engine = VoiceManager::new(sample_rate, 10); // 10 voices
    let (booth, mut speaker) = booth::open(sample_rate);
    let mut tuner = None;
    let mut player = match song_path {
        Some(path) => {
            let mut song = song::load_song_with_patch(path, patch)?;
            println!("Song: playing {} events", song.events.len());
            let sounds = keys
                .map(|names| patina::keys::twins(&mut song, names).map_err(|e| format!("--keys {e}")))
                .transpose()?
                .unwrap_or_default();
            // the window edits the vocal's notes; the song plays them as they
            // were when it was opened
            let vocals = std::mem::take(&mut song.vocals);
            match roll::Page::open(path, vocals, booth) {
                Ok(page) => tuner = page,
                Err(e) => eprintln!("the tuner stays closed: {e}"),
            }
            let player = song::Player::new(&mut engine, song);
            for sound in &sounds {
                println!("Keys: {}", sound.offer.name);
                if let Some(caution) = sound.offer.caution {
                    println!("Keys: {caution}");
                }
            }
            patina::keys::open(sounds, &mut engine);
            Some(player)
        }
        None => None,
    };
    let mut osc = match osc_address {
        Some(address) => Some(osc::listen(address, &mut engine)?),
        None => None,
    };

    let cue = player.as_ref().map(song::Player::cue);
    let voice_manager = Arc::new(Mutex::new(engine));
    let midi = MidiHandler::new(Arc::clone(&voice_manager));
    let vm_clone = Arc::clone(&voice_manager);
    let doorbell = Arc::new(Doorbell::default());
    let (bell, mut seen) = (Arc::clone(&doorbell), None);

    let mut begun = false;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                if !std::mem::replace(&mut begun, true) {
                    lab::PRIORITY[0].store(lab::priority(), Ordering::Relaxed);
                    if std::env::var_os("LAB_EQUAL").is_none() {
                        the_sound_goes_first();
                    }
                    lab::PRIORITY[1].store(lab::priority(), Ordering::Relaxed);
                }
            write_data(
                data,
                channels,
                &vm_clone,
                player.as_mut(),
                osc.as_mut(),
                &mut speaker,
                &bell,
                &mut seen,
            )
        },
        |err| eprintln!("an error occurred on stream: {}", err),
        None,
    )?;

    stream.play()?;

    let mut ui = SynthUI::new(Arc::clone(&voice_manager));
    ui.remember_in(patina::settings::file());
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
            // The WGSL sky pipeline lives in egui's callback resources
            let mut ui = ui;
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
                cue,
                _stream: stream,
                midi,
                midi_scanned_at: Instant::now(),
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

/// Is it the processor that draws, for want of a graphics card? Then the sky
/// stands still, and every picture waits for the one before.
fn draws_by_hand(card: wgpu::DeviceType) -> bool {
    card == wgpu::DeviceType::Cpu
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

fn write_data<T>(
    output: &mut [T],
    channels: usize,
    voice_manager: &Mutex<VoiceManager>,
    mut player: Option<&mut song::Player>,
    mut osc: Option<&mut osc::Player>,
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
        osc.start_block();
    }
    speaker.start_block();
    let mut peak = 0.0f32;
    for frame in output.chunks_mut(channels) {
        if let Some(player) = player.as_mut() {
            player.step(&mut vm);
        }
        if let Some(osc) = osc.as_mut() {
            osc.step(&mut vm);
        }
        let (left, right) = speaker.mix(vm.render_next());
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

    let host = cpal::default_host();
    let no_device =
        "no usable audio output device (offline: --render / --render-stems; see --help)";
    let device = host.default_output_device().ok_or(no_device)?;

    println!("Output device: {}", device.name()?);

    let supported_config = output_config(&device).ok_or(no_device)?;
    println!("Selected output config: {:?}", supported_config);

    let config = supported_config.config();
    match supported_config.sample_format() {
        SampleFormat::F32 => run::<f32>(&device, &config, song_path, patch, osc, keys),
        SampleFormat::I32 => run::<i32>(&device, &config, song_path, patch, osc, keys),
        SampleFormat::I16 => run::<i16>(&device, &config, song_path, patch, osc, keys),
        SampleFormat::U16 => run::<u16>(&device, &config, song_path, patch, osc, keys),
        SampleFormat::I8 => run::<i8>(&device, &config, song_path, patch, osc, keys),
        SampleFormat::U8 => run::<u8>(&device, &config, song_path, patch, osc, keys),
        format => Err(format!("unsupported sample format {format:?}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::written_to;

    /// Every graphics card keeps the sky, also one that doesn't say what it is.
    #[test]
    fn only_the_processor_draws_by_hand() {
        use super::{draws_by_hand, wgpu::DeviceType::*};
        assert!(draws_by_hand(Cpu));
        for card in [DiscreteGpu, IntegratedGpu, VirtualGpu, Other] {
            assert!(!draws_by_hand(card), "{card:?}");
        }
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

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, SizedSample};
use dasp_sample::FromSample;
use eframe::egui_wgpu::wgpu;
use eframe::{egui, egui_wgpu};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod finder;
mod outlet;
#[cfg(target_os = "macos")]
mod ports;

use outlet::{Outlet, Over, Word};
use patina::ferry::Ferry;
use patina::midi_handler::MidiHandler;
use patina::osc;
use patina::song;
use patina::surface;
use patina::tune::booth::{self, Booth, Speaker};
use patina::tune::roll;
use patina::tune::splice::Tray;
use patina::ui::space::Space;
use patina::ui::{Doorbell, Seen, SynthUI, AUDIBLE};
use patina::voice_manager::VoiceManager;

/// How often the MIDI ports are re-scanned for a keyboard plugged in or
/// pulled out after launch, and a missing sound output is asked for.
const RESCAN_EVERY: Duration = Duration::from_secs(1);

/// A song that is read so soon is simply there. The window waits for it, and what was
/// open doesn't flash up first.
const SOON: Duration = Duration::from_millis(200);

impl eframe::App for SynthApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // A picture drawn without a graphics card takes a while. wgpu takes the
        // next one all the same, and on Windows they pile up: seconds from a
        // click to its picture, and a crash when the window closes.
        if self.by_hand {
            if let Some(pen) = frame.wgpu_render_state() {
                let _ = pen.device.poll(wgpu::Maintain::Wait);
            }
        }
        self.draw(ctx);
    }

    /// It can take two seconds to leave a song that has just been changed: what somebody
    /// is saving right now still counts. Nobody has to hear or see that.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.sound.outlet = None;
        #[cfg(target_os = "macos")]
        out_of_sight();
        self.ui.leave();
    }
}

impl SynthApp {
    /// One picture of the window. Nothing here may wait for the sound: macOS can be asking
    /// for the microphone, and then whoever asks it for an output waits for the answer too.
    fn draw(&mut self, ctx: &egui::Context) {
        if self.scanned_at.elapsed() >= RESCAN_EVERY {
            self.midi.refresh();
            self.ui.set_midi_missing(self.midi.missing());
            if let Some(booth) = self.sound.look() {
                self.ui.move_notes_to(booth);
            }
            self.ui.set_sound_missing(self.sound.is_missing());
            self.ui.set_asked(self.sound.is_asked());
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
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|file| file.path.clone()));
        let song = dropped.map(|path| path.to_string_lossy().into_owned());
        #[cfg(target_os = "macos")]
        let song = song.or_else(finder::song);
        match song {
            Some(song) => self.turn_to(song, ctx),
            None => self.go_on_opening(Duration::ZERO),
        }
        self.ui.update(ctx);
        // (its picture would stand still until the song has been left)
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    /// Somebody opens this song in the window that is there: it takes the place of what
    /// was open, as if Patina had been started with it. One that is open stays as it is.
    /// (Of two that are opened one after the other the later counts.)
    fn turn_to(&mut self, path: String, ctx: &egui::Context) {
        let place = |path: &str| std::fs::canonicalize(path).ok();
        let newest = self.opening.as_ref().map(|song| &song.path).or(self.song.as_ref());
        if place(&path).is_some() && place(&path) == newest.and_then(|path| place(path)) {
            return;
        }
        if self.sound.osc.is_some() {
            return self.refuse("With --osc another program plays here, and no song can be opened.".to_string());
        }
        if !has_extension(&path, &["song", "mid", "midi"]) {
            return self.refuse(format!("{path} is not a song. Patina opens files that end with .song or .mid."));
        }
        let ctx = ctx.clone();
        let song = Opening::begin(path, self.sound.rate, move || ctx.request_repaint());
        self.ui.set_opening(Some(&song.path));
        self.opening = Some(song);
        self.go_on_opening(SOON);
    }

    /// Has the song been read? Then it takes the window. What was changed there and not
    /// saved is saved first. If one of the two fails, everything stays as it was.
    fn go_on_opening(&mut self, patience: Duration) {
        let Some(read) = self.opening.as_ref().and_then(|song| song.hear(patience)) else { return };
        let Some(Opening { path, tray, .. }) = self.opening.take() else { return };
        self.ui.set_opening(None);
        let ready = read.and_then(|opened| Ok((opened, self.ui.put_away(&patina::patch::dir())?)));
        let (Opened { engine, deck, surface, tuner, space }, kept) = match ready {
            Ok(ready) => ready,
            Err(e) => return self.refuse(e),
        };
        let booth = self.sound.turn_to(engine, deck, tray);
        self.ui.turn_to_a_song(surface, tuner, space);
        self.ui.move_notes_to(booth);
        if let Some(words) = kept {
            self.ui.say(words);
        }
        self.song = Some(path);
    }

    fn refuse(&mut self, why: String) {
        eprintln!("{why}");
        self.ui.say(why);
    }
}

/// A song on its way into the window. Its bounces and its vocals can take a while, so it
/// is read on a thread of its own, and what was open plays on.
struct Opening {
    path: String,
    tray: Arc<Tray>,
    read: mpsc::Receiver<Result<Opened, String>>,
}

impl Opening {
    /// `wake` is called as soon as there is something to `hear`.
    fn begin(path: String, rate: f32, wake: impl FnOnce() + Send + 'static) -> Self {
        let (tray, (tell, read)) = (Arc::<Tray>::default(), mpsc::channel());
        let (order, its) = (Order::just(&path, false), Arc::clone(&tray));
        std::thread::spawn(move || {
            // (once they are in the window, its pages get the booth of the sound output)
            let (booth, _) = booth::open(rate, its);
            let _ = tell.send(order.open(rate, false, booth).map_err(|e| e.to_string()));
            wake();
        });
        Self { path, tray, read }
    }

    /// The song, once, or why it can't come. Nothing while it is still being read.
    fn hear(&self, patience: Duration) -> Option<Result<Opened, String>> {
        match self.read.recv_timeout(patience) {
            Ok(read) => Some(read),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(Err(format!("{} can't be read.", self.path))),
        }
    }
}

struct SynthApp {
    ui: SynthUI,
    /// The song that is open, and the one that comes next.
    song: Option<String>,
    opening: Option<Opening>,
    /// There is no graphics card: the processor draws the window.
    by_hand: bool,
    sound: Sound,
    /// Owns every open MIDI input; dropping the app closes the ports.
    midi: MidiHandler,
    scanned_at: Instant,
}

/// The song that plays, and what puts another one in its place: when its file is
/// saved (`--watch`), or when the note page asks for it. (Not with `--osc`, whose
/// player belongs to one engine.)
type Deck = (song::Player, Option<patina::watch::Relay>);

/// Voices a live engine has, for a song and the hands that play along. A bounce has 64,
/// and a held note that is cut for want of one is missed. In blocks of 64 frames on an M1
/// the sound came late far more often with 32 than with ten, with 20 only a little.
const VOICES: usize = 20;

/// With `--osc` there are ten: each voice that another program plays has a channel of its
/// own, and osc.rs has sixteen of those, which must be more than there are voices.
const VOICES_WITH_OSC: usize = 10;

/// A song on an engine of its own, and the page that shows it.
struct Opened {
    engine: VoiceManager,
    deck: Option<Deck>,
    surface: Option<surface::Page>,
    tuner: Option<roll::Page>,
    /// For a song on the panel without a page of its own.
    space: Option<Space>,
}

/// What the command line asks to be played.
struct Order {
    song: Option<String>,
    patch: Option<String>,
    keys: Option<String>,
    /// Go on with the song's new text whenever its file is saved.
    watch: bool,
    /// The window is the song.
    surface: bool,
    /// It stands still until Space plays it.
    waits: bool,
}

impl Order {
    /// A song that is opened by its name alone stands still until Space plays it. It shows
    /// itself, and goes on with what is saved in its file. (A MIDI file has no text to
    /// pull at, and is on the panel.)
    fn just(path: &str, watch: bool) -> Self {
        let surface = has_extension(path, &["song"]);
        let watch = watch || surface;
        Order { song: Some(path.to_string()), patch: None, keys: None, watch, surface, waits: true }
    }

    /// Every song comes in here, by the command line, by a double-click or dropped on the
    /// window: the engine as `set_up` makes it, and its page, which hears it in `booth`.
    fn open(&self, rate: f32, osc: bool, booth: Arc<Booth>) -> Result<Opened, Box<dyn std::error::Error>> {
        let (engine, deck, read) = self.set_up(rate, osc)?;
        // (before the audio callback has the relay)
        let line = || deck.as_ref().and_then(|(_, relay)| Some(relay.as_ref()?.line()));
        let (mut surface, mut tuner, mut space) = (None, None, None);
        if let (true, Some(path), Some(line)) = (self.surface, &self.song, line()) {
            surface = Some(surface::Page::open(path, booth, line)?);
        } else if let (Some(path), Some(mut read)) = (&self.song, read) {
            let to_play = read.copy_to_play();
            tuner = roll::Page::open(path, read, Arc::clone(&booth), line()).unwrap_or_else(|e| {
                eprintln!("the tuner stays closed: {e}");
                None
            });
            if let (None, Some(line)) = (&tuner, line()) {
                space = Some(Space::new(line, booth, to_play, self.waits));
            }
        }
        Ok(Opened { engine, deck, surface, tuner, space })
    }

    /// An engine for `rate` with everything on it, and the song as it was read, for
    /// the note page. The song that plays is a copy, until an edit comes through the
    /// tray. `osc`: another program plays on the engine too.
    fn set_up(
        &self,
        rate: f32,
        osc: bool,
    ) -> Result<(VoiceManager, Option<Deck>, Option<song::Song>), Box<dyn std::error::Error>> {
        let mut engine = VoiceManager::new(rate, if osc { VOICES_WITH_OSC } else { VOICES });
        // (until the first block)
        engine.nobody_listens = true;
        let Some(path) = &self.song else {
            return Ok((engine, None, None));
        };
        let seen = self.watch.then(|| patina::watch::look(path));
        // (the surface says this text when Space is pressed, and it need not be read again)
        let text = self.surface.then(|| song::text_of(path).ok()).flatten();
        let mut read = match &text {
            Some(text) => song::read_song(path, text)?,
            None => song::load_song_with_patch(path, self.patch.as_deref())?,
        };
        // (before the keyboard's sounds are added: a new engine adds its own)
        let mut song = read.copy_to_play();
        println!("Song: playing {} events", song.events.len());
        let sounds = self
            .keys
            .as_ref()
            .map(|names| patina::keys::twins(&mut song, names).map_err(|e| format!("--keys {e}")))
            .transpose()?
            .unwrap_or_default();
        if self.waits {
            patina::watch::at_rest(&mut song);
        }
        let relay = (!osc).then(|| {
            let offers: Vec<_> = sounds.iter().map(|s| s.offer.clone()).collect();
            patina::watch::follow(path, seen, self.patch.as_deref(), &song, &offers, rate, VOICES)
        });
        if !self.waits {
            // (with a relay more is laid out in time; without one it goes round for so long)
            song.go_round(0.0, 3600.0);
        }
        let player = song::Player::new(&mut engine, song);
        for sound in &sounds {
            println!("Keys: {}", sound.offer.name);
            if let Some(caution) = sound.offer.caution {
                println!("Keys: {caution}");
            }
        }
        patina::keys::open(sounds, &mut engine);
        let read = match (text, &relay) {
            (Some(text), Some(relay)) => {
                relay.line().has_read(text, read);
                None
            }
            _ => Some(read),
        };
        Ok((engine, Some((player, relay)), read))
    }
}

fn has_extension(path: &str, any: &[&str]) -> bool {
    let its = std::path::Path::new(path).extension().and_then(|e| e.to_str());
    its.is_some_and(|its| any.iter().any(|e| its.eq_ignore_ascii_case(e)))
}

/// Does a track of this song play a recorded voice (`track lead vocal=take.wav`)?
fn has_a_take(text: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace().take_while(|word| !word.starts_with('#'));
        words.next() == Some("track") && words.any(|word| word.starts_with("vocal="))
    })
}

/// A sound output and how it wants its samples.
struct Output {
    device: cpal::Device,
    config: cpal::SupportedStreamConfig,
}

impl Output {
    fn find() -> Result<Self, Box<dyn std::error::Error>> {
        #[cfg(test)]
        drop(tests::SYSTEM.lock());
        let device = cpal::default_host().default_output_device().ok_or("there is no output")?;
        let config = takes(&device).and_then(output_config).ok_or("there is no output that can be used")?;
        Ok(Self { device, config })
    }

    fn rate(&self) -> f32 {
        self.config.sample_rate().0 as f32
    }
}

/// Will macOS ask for the microphone as soon as somebody plays? The output has inputs too,
/// and nobody has said yet whether Patina may listen.
#[cfg(target_os = "macos")]
fn is_asked_about() -> bool {
    patina::sing::leave::is_open() && ports::hears()
}

#[cfg(not(target_os = "macos"))]
fn is_asked_about() -> bool {
    false
}

/// The sound output and all that plays on it. The window opens without one,
/// and it is asked for again until it is there.
struct Sound {
    voice_manager: Arc<Mutex<VoiceManager>>,
    osc: Option<Arc<Mutex<osc::Player>>>,
    bell: Arc<Doorbell>,
    outlet: Option<Outlet>,
    next: Next,
    /// The rate of the output that was found last.
    output_rate: f32,
    /// Opening it makes macOS ask for the microphone.
    asks: Arc<AtomicBool>,
    /// The output it plays on.
    on: String,
    pulse: Pulse,
    /// The engine's own rate.
    rate: f32,
    /// Edited takes for the song on this engine.
    tray: Arc<Tray>,
    /// It stays when the output goes.
    song: Option<Arc<Mutex<Deck>>>,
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
    fn explain(&mut self, why: String) {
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
        if let Some(word) = self.outlet.as_mut().map(Outlet::word) {
            match word {
                // (asked once more, the system would put its question twice)
                Word::Waits => {
                    self.unheard();
                    return None;
                }
                Word::Begins(on) => {
                    self.on = on;
                    self.pulse.begin();
                    self.missed = 0;
                    self.why.clear();
                    return None;
                }
                Word::Fails(why) => self.explain(why),
                Word::Plays if self.pulse.is_gone() => println!("The sound output is gone."),
                Word::Plays if self.should_move() => {}
                Word::Plays => {
                    if self.pulse.still > 0 {
                        self.voice_manager.lock().nobody_listens = true;
                    }
                    return None;
                }
            }
            self.outlet = None;
        }
        self.unheard();
        self.missed += 1;
        if self.missed.is_power_of_two() || self.missed % 10 == 0 {
            match self.come_late() {
                Ok(booth) => return Some(booth),
                Err(e) => self.explain(e.to_string()),
            }
        }
        None
    }

    /// No output asks for the next block.
    fn unheard(&mut self) {
        self.voice_manager.lock().nobody_listens = true;
        // What comes by OSC moves the panel all the same
        if let Some(osc) = &self.osc {
            osc.lock().pass(&mut self.voice_manager.lock());
        }
    }

    fn is_missing(&self) -> bool {
        self.outlet.as_ref().is_none_or(Outlet::is_late)
    }

    /// It is missing because macOS waits for an answer.
    fn is_asked(&self) -> bool {
        self.outlet.as_ref().is_some_and(Outlet::is_late) && self.asks.load(Ordering::Relaxed)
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

    /// Another song takes the place of all that plays, with its engine and its tray. Its
    /// pages belong in the booth that comes back.
    fn turn_to(&mut self, engine: VoiceManager, deck: Option<Deck>, tray: Arc<Tray>) -> Arc<Booth> {
        // One that hasn't begun takes this song along. (It may wait for its owner's answer, and
        // whoever asks the system for an output now waits too: the window never came.)
        let next = Arc::clone(&self.next);
        let waits = self.outlet.as_ref().and_then(|_| Some(next.lock()).filter(|next| next.is_some()));
        let output = if waits.is_none() { Some(Output::find()) } else { None };
        let rate = match &output {
            Some(output) => output.as_ref().map_or(self.rate, Output::rate),
            None => self.output_rate,
        };
        let (booth, speaker) = booth::open(rate, Arc::clone(&tray));
        if output.is_some() {
            // (the old song's output goes first: it holds the old song)
            self.outlet = None;
        }
        *self.voice_manager.lock() = engine;
        self.tray = tray;
        self.cue = deck.as_ref().map(|(player, _)| player.cue());
        self.song = deck.map(|deck| Arc::new(Mutex::new(deck)));
        if let Some(mut next) = waits {
            *next = Some(self.programme(speaker));
            if self.drawn {
                self.start_song();
            }
            return booth;
        }
        match output {
            Some(Ok(output)) => self.open(output, speaker),
            Some(Err(e)) => self.explain(e.to_string()),
            None => {}
        }
        booth
    }

    /// Play on after a gap, or for the first time: a song goes on where it was,
    /// at any sample rate.
    fn come_late(&mut self) -> Result<Arc<Booth>, Box<dyn std::error::Error>> {
        let output = Output::find()?;
        let (booth, speaker) = booth::open(output.rate(), Arc::clone(&self.tray));
        self.open(output, speaker);
        Ok(booth)
    }

    /// Play the song, the engine and the note page's phrases on `output`, as soon as the
    /// system lets it.
    fn open(&mut self, output: Output, speaker: Speaker) {
        if self.drawn {
            self.start_song();
        }
        self.output_rate = output.rate();
        self.next = Arc::new(Mutex::new(Some(self.programme(speaker))));
        let (next, blocks) = (Arc::clone(&self.next), Arc::clone(&self.pulse.blocks));
        // (looked up on that thread too: here nothing waits for the system)
        self.asks = Arc::default();
        let asks = Arc::clone(&self.asks);
        self.outlet = Some(Outlet::open(move |over| {
            asks.store(is_asked_about(), Ordering::Relaxed);
            output.play(next, blocks, over)
        }));
    }

    /// All that is there now, for an output with the rate that was found last.
    fn programme(&self, speaker: Speaker) -> Programme {
        let ferry = Ferry::new(self.rate, self.output_rate);
        if ferry.is_some() {
            println!("The engine stays at {} Hz.", self.rate);
        }
        Programme {
            voice_manager: Arc::clone(&self.voice_manager),
            song: self.song.clone(),
            osc: self.osc.clone(),
            bell: Arc::clone(&self.bell),
            ferry,
            speaker,
        }
    }
}

/// All that goes out through one output.
struct Programme {
    voice_manager: Arc<Mutex<VoiceManager>>,
    song: Option<Arc<Mutex<Deck>>>,
    osc: Option<Arc<Mutex<osc::Player>>>,
    bell: Arc<Doorbell>,
    ferry: Option<Ferry>,
    speaker: Speaker,
}

/// What an output will play. It takes it with its first block, and until then another song
/// can take its place.
type Next = Arc<Mutex<Option<Programme>>>;

impl Output {
    fn play(
        &self,
        next: Next,
        blocks: Arc<AtomicU32>,
        over: Over,
    ) -> Result<(cpal::Stream, String), Box<dyn std::error::Error>> {
        // (asked first: once the output has played, nothing here may fail)
        let on = self.device.name()?;
        let stream = match self.config.sample_format() {
            SampleFormat::F32 => self.stream::<f32>(next, blocks, over),
            SampleFormat::I32 => self.stream::<i32>(next, blocks, over),
            SampleFormat::I16 => self.stream::<i16>(next, blocks, over),
            SampleFormat::U16 => self.stream::<u16>(next, blocks, over),
            SampleFormat::I8 => self.stream::<i8>(next, blocks, over),
            SampleFormat::U8 => self.stream::<u8>(next, blocks, over),
            format => return Err(format!("unsupported sample format {format:?}").into()),
        }?;
        stream.play()?;
        println!("Output device: {on}");
        println!("Selected output config: {:?}", self.config);
        Ok((stream, on))
    }

    fn stream<T>(&self, next: Next, blocks: Arc<AtomicU32>, over: Over) -> Result<cpal::Stream, cpal::BuildStreamError>
    where
        T: Sample + SizedSample + FromSample<f32>,
    {
        let config = self.config.config();
        let channels = config.channels as usize;
        let blocks_so_far = Arc::clone(&blocks);
        let mut said_at = None;
        let (mut seen, mut begun, mut programme) = (None, false, None);
        self.device.build_output_stream(
            &config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                // (before anything that may wait: a song that is sung is laid on this time)
                let now = std::time::Instant::now();
                if !std::mem::replace(&mut begun, true) {
                    the_sound_goes_first();
                    programme = next.lock().take();
                }
                let over = over.lock();
                let Some(Programme { voice_manager: vm, song, osc, bell, ferry, speaker }) =
                    programme.as_mut().filter(|_| !*over)
                else {
                    data.fill(T::EQUILIBRIUM);
                    return;
                };
                let time = info.timestamp();
                let ahead = time.playback.duration_since(&time.callback).unwrap_or_default();
                speaker.sounds_at(now + ahead);
                // (nobody else has these two while a stream runs)
                let mut song = song.as_ref().map(|song| song.lock());
                let mut osc = osc.as_ref().map(|osc| osc.lock());
                let (song, osc) = (song.as_deref_mut(), osc.as_deref_mut());
                write_data(data, channels, vm, song, osc, ferry.as_mut(), speaker, bell, &mut seen);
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

/// The part of the main screen that the taskbar leaves free, in points. To be
/// asked once winit runs: until then Windows may give other numbers.
#[cfg(windows)]
fn free_screen() -> Option<egui::Rect> {
    use std::ffi::c_void;
    #[repr(C)]
    struct Point(i32, i32);
    const WORK_AREA: u32 = 0x30;
    const MAIN_SCREEN: u32 = 1;
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(what: u32, number: u32, into: *mut c_void, keep: u32) -> i32;
        fn MonitorFromPoint(at: Point, otherwise: u32) -> *mut c_void;
    }
    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(screen: *mut c_void, kind: i32, across: *mut u32, down: *mut u32) -> i32;
    }
    let mut free = [0i32; 4]; // left, top, right, bottom
    let (mut dots, mut down) = (0, 0);
    // SAFETY: Windows writes four such numbers there and one in each of the
    // other two, and only now.
    let (told, refused) = unsafe {
        let screen = MonitorFromPoint(Point(0, 0), MAIN_SCREEN);
        (
            SystemParametersInfoW(WORK_AREA, 0, free.as_mut_ptr().cast(), 0),
            GetDpiForMonitor(screen, 0, &mut dots, &mut down),
        )
    };
    if told == 0 || refused != 0 || dots == 0 {
        return None;
    }
    // (egui multiplies with this screen's number; the system's own can be the
    // one from signing in)
    let [left, top, right, bottom] = free.map(|x| x as f32 * 96.0 / dots as f32);
    Some(egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom)))
}

/// Gives the window a dark background. It has none of its own and is white
/// until its second picture (the first is drawn while it is hidden), which
/// can take half a second without a graphics card.
#[cfg(windows)]
fn dark_until_drawn(cc: &eframe::CreationContext) {
    use eframe::egui_wgpu::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    const BACKGROUND: i32 = -10;
    #[link(name = "user32")]
    extern "system" {
        fn SetClassLongPtrW(window: isize, what: i32, to: isize) -> usize;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(blue_green_red: u32) -> isize;
    }
    let [red, green, blue, _] = patina::panel::BG0.to_array();
    if let Ok(RawWindowHandle::Win32(window)) = cc.window_handle().map(|w| w.as_raw()) {
        // SAFETY: the window is there, and the brush stays for as long as the
        // program runs.
        unsafe {
            let brush = CreateSolidBrush(u32::from_le_bytes([red, green, blue, 0]));
            SetClassLongPtrW(window.hwnd.get(), BACKGROUND, brush);
        }
    }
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

/// A song starts from the settings its render starts from, so the window leaves
/// them alone. Another program (`--osc`) starts from Init. Only a window that is
/// opened with neither comes on in a sound of its own.
fn window(vm: Arc<Mutex<VoiceManager>>, song: bool, osc: bool) -> SynthUI {
    match (song, osc) {
        (true, _) => SynthUI::over_a_song(vm),
        (false, true) => SynthUI::for_a_program(vm),
        (false, false) => SynthUI::new(vm),
    }
}

fn run(order: Order, osc: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let output = Output::find();
    let rate = output.as_ref().map_or(48_000.0, Output::rate);
    // (without an output the speaker goes, and the note page is silent)
    let tray: Arc<Tray> = Arc::default();
    let (booth, speaker) = booth::open(rate, Arc::clone(&tray));
    let Opened { mut engine, deck, surface, tuner, space } = order.open(rate, osc.is_some(), booth)?;
    let osc = osc.map(|address| osc::listen(address, &mut engine)).transpose()?;

    let voice_manager = Arc::new(Mutex::new(engine));
    let midi = MidiHandler::new(Arc::clone(&voice_manager));
    let doorbell = Arc::new(Doorbell::default());
    let mut sound = Sound {
        voice_manager: Arc::clone(&voice_manager),
        osc: osc.map(|osc| Arc::new(Mutex::new(osc))),
        bell: Arc::clone(&doorbell),
        outlet: None,
        next: Next::default(),
        output_rate: rate,
        asks: Arc::default(),
        on: String::new(),
        pulse: Pulse::default(),
        rate,
        tray,
        cue: deck.as_ref().map(|(player, _)| player.cue()),
        song: deck.map(|deck| Arc::new(Mutex::new(deck))),
        drawn: false,
        missed: 0,
        why: String::new(),
    };
    match output {
        Ok(output) => sound.open(output, speaker),
        Err(e) => sound.explain(e.to_string()),
    }

    let mut ui = window(voice_manager, sound.song.is_some(), sound.osc.is_some());
    ui.remember_in(patina::settings::file());
    ui.set_sound_missing(sound.is_missing());
    if let Some(page) = tuner {
        ui.set_tuner(page, false);
    }
    if let Some(page) = surface {
        ui.set_surface(page);
    }
    if let Some(space) = space {
        ui.set_space(space);
    }
    #[cfg(target_os = "macos")]
    finder::listen();

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: who_draws(),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(patina::ui::WINDOW)
            .with_min_inner_size(patina::ui::WINDOW_MIN)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_fullsize_content_view(true)
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("a test reads it")),
        // In view as a whole from the start
        #[cfg(windows)]
        window_builder: Some(Box::new(|window| match free_screen().map(patina::ui::opening) {
            Some(place) => window.with_inner_size(place.size()).with_position(place.min),
            None => window,
        })),
        ..Default::default()
    };

    eframe::run_native(
        "Patina",
        options,
        Box::new(|cc| {
            #[cfg(windows)]
            dark_until_drawn(cc);
            #[cfg(target_os = "macos")]
            without_services();
            let mut by_hand = false;
            // The WGSL sky pipeline lives in egui's callback resources
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                let by = rs.adapter.get_info();
                println!("Window: drawn by {} ({:?})", by.name, by.backend);
                by_hand = by.device_type == wgpu::DeviceType::Cpu;
                if by_hand {
                    // (it would keep the whole processor busy)
                    println!("Window: no graphics card, so there is no moving sky");
                } else {
                    patina::aurora_gpu::init(rs);
                    ui.set_gpu_available(true);
                }
            }
            doorbell.answer(cc.egui_ctx.clone());
            #[cfg(target_os = "macos")]
            finder::wake(&cc.egui_ctx);
            Ok(Box::new(SynthApp {
                ui,
                song: order.song,
                opening: None,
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

/// winit's menu has a Services entry. macOS fills it at the first key with Cmd and
/// waits for the Shortcuts app to answer: the window stood still for three seconds
/// at the first Cmd-Z. No service has anything to work on in Patina, so the entry
/// goes. Hide and Quit stay.
#[cfg(target_os = "macos")]
fn without_services() {
    let Some(here) = objc2_foundation::MainThreadMarker::new() else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(here);
    // SAFETY: AppKit's own menus, on its own thread
    unsafe {
        let Some(services) = app.servicesMenu() else { return };
        if let Some(menu) = app.mainMenu().and_then(|bar| bar.itemAtIndex(0)?.submenu()) {
            let at = menu.indexOfItemWithSubmenu(Some(&services));
            if at >= 0 {
                menu.removeItemAtIndex(at);
            }
        }
        app.setServicesMenu(None);
    }
}

/// Cmd-Q ends the program without asking the window to close first. The window goes, and
/// who was there before Patina is in front again.
#[cfg(target_os = "macos")]
fn out_of_sight() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let Some(here) = objc2_foundation::MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(here);
    for window in &app.windows() {
        window.orderOut(None);
    }
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // A window that has been told to go still stands there until the program is idle, and
    // that would be once the song has been left.
    // SAFETY: what this thread has asked of the screen, on this thread
    unsafe {
        let _: () = objc2::msg_send![objc2::class!(CATransaction), flush];
    }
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

/// The lens: in the Dock, the taskbar and the corner of the window. On a Mac it
/// stands on a plate, as icons do there.
#[cfg(target_os = "macos")]
const ICON: &[u8] = include_bytes!("../assets/icon-mac.png");
#[cfg(not(target_os = "macos"))]
const ICON: &[u8] = include_bytes!("../assets/icon.png");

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
    mut deck: Option<&mut Deck>,
    mut osc: Option<&mut osc::Player>,
    mut ferry: Option<&mut Ferry>,
    speaker: &mut Speaker,
    bell: &Doorbell,
    seen: &mut Seen,
) where
    T: Sample + FromSample<f32>,
{
    // Lock once per callback, not once per frame
    let mut vm = voice_manager.lock();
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
    if let Some((player, _)) = deck.as_mut() {
        speaker.meet(&mut vm, player);
    }
    let mut peak = 0.0f32;
    for frame in output.chunks_mut(channels) {
        let mut engine = || {
            if let Some((player, _)) = deck.as_mut() {
                player.step(&mut vm);
            }
            if let Some(osc) = osc.as_mut() {
                osc.step(&mut vm);
            }
            let out = vm.render_next();
            match deck.as_mut() {
                Some((player, Some(relay))) => relay.cross(player, &mut vm, out),
                _ => out,
            }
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

/// What an output takes. (cpal would open it to say that, and a Mac may ask its owner for the
/// microphone first.)
#[cfg(target_os = "macos")]
fn takes(_: &cpal::Device) -> Option<impl Iterator<Item = cpal::SupportedStreamConfigRange>> {
    ports::takes().map(Vec::into_iter)
}

#[cfg(not(target_os = "macos"))]
fn takes(device: &cpal::Device) -> Option<impl Iterator<Item = cpal::SupportedStreamConfigRange>> {
    device.supported_output_configs().ok()
}

/// The device configuration to open, of those in a sample format the app can
/// write: stereo before more channels before mono, then 48 kHz, 44.1 kHz or
/// the supported rate nearest 48, then the better format. (ALSA lists a
/// device's mono configuration first.)
fn output_config(
    ranges: impl Iterator<Item = cpal::SupportedStreamConfigRange>,
) -> Option<cpal::SupportedStreamConfig> {
    const FORMATS: [SampleFormat; 6] = [
        SampleFormat::F32,
        SampleFormat::I32,
        SampleFormat::I16,
        SampleFormat::U16,
        SampleFormat::I8,
        SampleFormat::U8,
    ];
    ranges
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
Patina {version}: analog synth simulator
Where it lives, with its songs, sounds and manual: {repo}

USAGE:
    patina                                   open the synth (silent until played)
    patina <song>                            open a song as one picture: Space plays
                                             it and stops it, the mouse pulls its
                                             notes, straight into the file
                                             (docs/playing.md). A MIDI file is
                                             opened in the synth's window
    patina --play <song>                     play it at once, in the synth's window
    patina --play <song> --watch             ... and go on with the new text, at the
                                             same beat, whenever the file is saved
                                             (the song's own file, not its patches
                                             and recordings)
    patina --play <tune.mid> --patch <NAME>  play a MIDI file on a patch, aurora say
    patina --play <song> --keys <TRACK>      ... and play the sound of one of its
                                             tracks on the keyboard, or over MIDI
                                             (growl,piano: choose in the window)
    patina --osc <port | address:port>       ... and let other programs play it over
                                             Open Sound Control (also with --play)
    patina <song> --render <out.wav>         bounce a song offline, no audio device
    patina <song> --render-stems <dir>
                                             one wav per track, soloed through the
                                             full engine, with a level table
    patina <song> --multitrack <dir>         the tracks and the rooms as files that
                                             add up, to mix somewhere else
    patina <song> --export-events <out.json>
                                             the parsed score as timed events
    patina <song> --export-midi <out.mid>
                                             its notes, tempos and sections for a
                                             sequencer (--range ..64 ends it there,
                                             --solo and --mute choose tracks)
    patina <song> --export-logic <dir>
                                             a folder to build the song from in
                                             Logic Pro: that file, the sounds,
                                             the faders and the automation
    patina --say \"HH-AH-L-OW\" [--out <out.wav>]
                                             speak a phrase through the voice box
    patina --params                          print every automatable parameter
    patina patches [words]                   list, search and hear the patches
                                             (patina patches --help)
    patina --sounds <dir>                    every sound of the bank as a preset of the
                                             Audio Unit, and patina.json: sounds and
                                             knobs for a program that sets them
    patina join <song> [--as <NAME>]         write a song together with everyone
                                             who has it open, in a file of your
                                             own (patina join --help)
    patina feel <song | file.wav> [options]  what a body under the subwoofer would
                                             feel (patina feel --help)
    patina listen <song> [options]           a song in numbers and words: levels by
                                             section, what is hidden, what to change
                                             (patina listen --help)
    patina sing <song> <take.wav> --track NAME
                                             a hummed line, or drums done with the
                                             mouth, as notes in the song
                                             (patina sing --help)
    patina tune <take.wav | song> [options]  the notes a vocal take sings, and a
                                             tuned take before/after with checks
                                             (patina tune --help)
    patina plate-modes --out <modes.bin> [--sheet <figures.png>]
                                             a metal plate's mode shapes, for a film
    patina --plate-energy <song> <out.bin> [--track <NAME>] [--fps <60>]
                                             how much each mode of a plate track rings
    patina --version                         which Patina this is, and where it lives
    patina --help                            show this message

RENDER OPTIONS (also the `bounce` example's):
{render}
{audition}

THE MANUAL of this version, how to write a song first of all: patina songs, or
    {repo}/blob/v{version}/docs/songs.md";

/// Where Patina lives: the code, every release, the songs and the manual.
const REPO: &str = "https://github.com/SauersML/patina";

fn usage() -> String {
    USAGE
        .replace("{render}", patina::render::RenderOptions::USAGE)
        .replace("{audition}", patina::audition::USAGE)
        .replace("{version}", env!("CARGO_PKG_VERSION"))
        .replace("{repo}", REPO)
}

/// The app's options, each with what has to stand behind it.
const OPTIONS: &[(&str, &str)] = &[
    ("--play", "a song"),
    ("--patch", "the name of a patch"),
    ("--keys", "the name of a track, or several: growl,piano"),
    ("--watch", ""),
    ("--surface", ""),
    ("--osc", "a port or address:port"),
    ("--render", "a file"),
    ("--render-stems", "a folder"),
    ("--multitrack", "a folder"),
    ("--export-events", "a file"),
    ("--export-midi", "a file"),
    ("--export-logic", "a folder"),
    ("--say", "a phrase"),
    ("--out", "a file"),
    ("--params", ""),
    ("--sounds", "a folder"),
];

/// Every word of the command line has to mean something, or a slip would open
/// an empty synth and nobody would say why. `patina x.song` becomes
/// `patina --play x.song`, and true says that the song stood there by itself.
fn read_words(args: &mut Vec<String>) -> Result<bool, String> {
    // (the Finder's number for the app it starts; not every macOS adds one)
    args.retain(|a| !a.starts_with("-psn_"));
    let (mut song, mut i) = (None, 1);
    while let Some(word) = args.get(i) {
        match OPTIONS.iter().copied().find(|(flag, _)| *flag == *word) {
            Some((_, "")) => i += 1,
            Some((flag, what)) => {
                if args.get(i + 1).map_or(true, |next| next.starts_with("--")) {
                    return Err(format!("{flag} needs {what}"));
                }
                i += 2;
            }
            None if word.starts_with('-') => {
                return Err(format!("there is no option {word} (patina --help shows them all)"));
            }
            None if song.is_some() || args.iter().any(|a| a == "--play") => {
                return Err(format!(
                    "'{word}' is one word too many: one song at a time, and a path with spaces in quotes (patina --help)"
                ));
            }
            None => {
                song = Some(i);
                i += 1;
            }
        }
    }
    if let Some(i) = song {
        args.insert(i, "--play".into());
    }
    Ok(song.is_some())
}

/// The word behind `flag`, if the flag is there.
fn behind<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}

/// What went wrong is said as it was written. (Returned from `main`, Rust would quote it: a path on
/// Windows would show every backslash twice, and a message of several lines would be one line with
/// `\n` in it.)
fn main() -> std::process::ExitCode {
    match patina_main() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn patina_main() -> Result<(), Box<dyn std::error::Error>> {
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
    // `patina sing <song.song> <take.wav> --track NAME`: what was sung becomes
    // notes in the song (src/sing.rs)
    if args.get(1).map(String::as_str) == Some("sing") {
        return patina::sing::cli::cli(&args[2..]).map_err(Into::into);
    }
    // `patina tune <take.wav | song.song> [options]`: the vocal tuner's
    // note table, before/after and checks (src/tune)
    if args.get(1).map(String::as_str) == Some("tune") {
        return patina::tune::cli::cli(&args[2..]).map_err(Into::into);
    }
    // `patina songs`: how a song is written, for whoever has only the app
    if args.get(1).map(String::as_str) == Some("songs") {
        // (who wants only the first lines, as `head` does, closes the pipe)
        let _ = std::io::Write::write_all(&mut std::io::stdout(), include_bytes!("../docs/songs.md"));
        return Ok(());
    }
    // `patina join <x.song> --as lark`: one of several who write a song, with
    // a file of its own or at the end of a pipe (src/live/join.rs)
    if args.get(1).map(String::as_str) == Some("join") {
        return patina::live::join::cli(&args[2..]).map_err(Into::into);
    }
    // `patina patches [words]`: the patch library (src/patches.rs)
    if args.get(1).map(String::as_str) == Some("patches") {
        return patina::patches::cli(&args[2..]).map_err(Into::into);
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
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Patina {}\n{REPO}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let options = patina::render::RenderOptions::from_args(&mut args)?;
    let by_itself = read_words(&mut args)?;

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

    if let Some(dir) = behind(&args, "--sounds") {
        return patina::sounds::write(dir).map_err(Into::into);
    }

    // `patina --say "HH-AH-L-OW W-ER-L-D" [--out say.wav]`: render the
    // voice box speaking a phrase, no window, no audio device
    if let Some(text) = behind(&args, "--say") {
        let out = behind(&args, "--out").unwrap_or("renders/say.wav");
        let song = song::parse_song_text(&say_song(text))?;
        patina::render::render_with(song, out, &options)?;
        return Ok(());
    }

    // No song given: open silent. Songs only play when asked for.
    let song_path = behind(&args, "--play");
    // `--play tune.mid --patch NAME`: the voice (NAME.patch) every melodic
    // channel of a MIDI file plays; Init when absent
    let patch = behind(&args, "--patch");
    // `--osc 9000`: this machine only; `--osc 0.0.0.0:9000`: the network too
    let osc = behind(&args, "--osc");
    // `--play x.song --keys growl`: the keyboard plays that track's sound;
    // `--keys growl,piano`: the first, and the others at a click
    let keys = behind(&args, "--keys");
    if keys.is_some() && song_path.is_none() {
        return Err("--keys plays the sound of a song's track: --play <song> --keys TRACK".into());
    }
    let watch = args.iter().any(|a| a == "--watch");
    let surface = args.iter().any(|a| a == "--surface");
    if watch && (song_path.is_none() || osc.is_some()) {
        return Err("--watch follows a song that plays, without --osc: --play <song> --watch".into());
    }
    if surface && (song_path.is_none() || osc.is_some()) {
        return Err("--surface shows a song and plays it, without --osc: patina <song> --surface".into());
    }
    if patch.is_some() && song_path.is_none() {
        return Err("--patch voices a MIDI file: --play <file.mid> --patch NAME".into());
    }

    // Offline bounce: no window, no audio device, exits when the file is
    // done. `--no-normalize` keeps the engine's exact gain for
    // measurement renders.
    if let Some(out) = behind(&args, "--render") {
        let song = song_path.ok_or("--render requires --play <song.song>")?;
        let events = song::load_song_with_patch(song, patch)?;
        patina::render::render_with(events, out, &options)?;
        return Ok(());
    }

    // The parsed score as JSON: `--play x.song --export-events out.json`
    if let Some(out) = behind(&args, "--export-events") {
        let song = song_path.ok_or("--export-events requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::export_events(&song, out)?;
        return Ok(());
    }

    // The notes as MIDI: `--play x.song --export-midi out.mid`
    if let Some(out) = behind(&args, "--export-midi") {
        let path = song_path.ok_or("--export-midi requires --play <song.song>")?;
        let song = song::load_song_with_patch(path, patch)?;
        patina::midi_write::export(&song, path, &options.audition, out)?;
        return Ok(());
    }

    // The whole song for Logic: `--play x.song --export-logic <dir>`
    if let Some(dir) = behind(&args, "--export-logic") {
        let path = song_path.ok_or("--export-logic requires --play <song.song>")?;
        let song = song::load_song_with_patch(path, patch)?;
        patina::logic::export(song, path, dir, &options)?;
        return Ok(());
    }

    // One wav per track: `--play x.song --render-stems <dir>`
    if let Some(dir) = behind(&args, "--render-stems") {
        let song = song_path.ok_or("--render-stems requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::render_stems_with(song, dir, &options)?;
        return Ok(());
    }

    // Files that add up to the mix: `--play x.song --multitrack <dir>`
    if let Some(dir) = behind(&args, "--multitrack") {
        let song = song_path.ok_or("--multitrack requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::multitrack::render_multitrack(song, dir, &options)?;
        return Ok(());
    }

    let own = |text: Option<&str>| text.map(String::from);
    let alone = by_itself && !surface && [patch, osc, keys].iter().all(Option::is_none);
    let order = match song_path {
        Some(path) if alone => {
            if std::fs::read_to_string(path).is_ok_and(|text| has_a_take(&text)) {
                println!("The notes of its recorded voice are on the Tuner: patina --play {path}");
            }
            Order::just(path, watch)
        }
        _ => Order { song: own(song_path), patch: own(patch), keys: own(keys), watch, surface, waits: surface },
    };
    #[cfg(windows)]
    let unread = close_our_own_terminal();
    let ended = run(order, osc);
    #[cfg(windows)]
    if let (true, Err(e)) = (unread, &ended) {
        show_in_a_box(&e.to_string());
    }
    ended
}

#[cfg(test)]
mod tests {
    use patina::voice_manager::VoiceManager;

    #[test]
    fn the_icon_can_be_read() {
        let icon = eframe::icon_data::from_png_bytes(super::ICON).unwrap();
        assert_eq!(icon.width, icon.height);
    }

    /// The output isn't there yet, or it's still waking up.
    #[test]
    fn keys_pressed_before_the_first_block_do_not_strike_in_it() {
        let order = super::Order { song: None, patch: None, keys: None, watch: false, surface: false, waits: false };
        let (mut engine, ..) = order.set_up(48_000.0, false).unwrap();
        engine.note_on(60, 0.8);
        assert!(!engine.held_note_states().contains(&true));
    }

    #[test]
    fn an_output_that_asks_for_nothing_is_gone() {
        use std::sync::atomic::Ordering;
        let mut pulse = super::Pulse::default();
        pulse.begin();
        for _ in 0..5 {
            pulse.blocks.fetch_add(90, Ordering::Relaxed);
            assert!(!pulse.is_gone());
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
        let (mut speaker, bell) = (super::booth::open(48_000.0, Default::default()).1, super::Doorbell::default());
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
            let mut deck = (song::Player::new(&mut vm, song), None);
            deck.0.cue().store(true, Ordering::Relaxed);
            let (vm, bell) = (Mutex::new(vm), Doorbell::default());
            let (booth, mut speaker) = booth::open(48_000.0, Arc::default());
            let (mut seen, mut heard) = (None, vec![0.0f32; 2 * 48_000 * 3]);
            for block in heard.chunks_mut(2 * 480) {
                vm.lock().nobody_listens = silence;
                write_data(block, 2, &vm, Some(&mut deck), None, None, &mut speaker, &bell, &mut seen);
            }
            // (the last block began 10 ms ago, and the song after 0.4 s)
            assert!((booth.song().unwrap() - 2.59).abs() < 1e-3, "{:?}", booth.song());
            drop(speaker);
            assert!(booth.song().is_none(), "a song that nobody plays");
            heard
        };
        let heard = play(true);
        assert!(heard.iter().any(|x| x.abs() > 1e-2), "no drum at all");
        assert!(heard == play(false), "a hit is missing");
    }

    /// What `--play` sends to the sound output is what `--render` writes, sample
    /// for sample, whether the song names its volume and its room or not. (On a
    /// struck bar: a synth voice also hears how warm the instrument is.)
    #[test]
    fn a_song_sounds_in_the_window_as_in_its_render() {
        use super::*;
        for named in [false, true] {
            // (between two samples, where rounding can't move a note)
            let song = |beat: &str| {
                let knobs = format!("automate volume\n>{beat} 0.3\nautomate reverb_wet\n>{beat} 0.2\n");
                let knobs = if named { knobs } else { String::new() };
                let text = format!("bpm 150\ntail 1\n{knobs}track a modal=bar\n>{beat} A3:2 E4:2\n");
                song::parse_song_text(&text).unwrap()
            };
            let mut vm = VoiceManager::new(48_000.0, 10);
            let player = song::Player::new(&mut vm, song("0.333"));
            player.cue().store(true, Ordering::Relaxed);
            let mut deck = (player, None);
            let vm = Arc::new(Mutex::new(vm));
            let _ui = window(Arc::clone(&vm), true, false);
            let (mut speaker, bell) = (booth::open(48_000.0, Arc::default()).1, Doorbell::default());
            let (mut seen, mut heard) = (None, vec![0.0f32; 2 * 48_000 * 2]);
            for block in heard.chunks_mut(2 * 480) {
                write_data(block, 2, &vm, Some(&mut deck), None, None, &mut speaker, &bell, &mut seen);
            }
            // It starts after 0.4 s of silence, at this tempo a beat
            let later = song("1.333");
            let file: Vec<f32> = song::render_offline(&later, 48_000.0).flat_map(|(l, r)| [l, r]).take(heard.len()).collect();
            let peak = file.iter().fold(0.0f32, |most, x| most.max(x.abs()));
            let apart = heard.iter().zip(&file).fold(0.0f32, |most, (a, b)| most.max((a - b).abs()));
            assert!(peak > 1e-2, "nothing is heard");
            assert!(heard == file, "its knobs named: {named}; {apart} apart, of {peak}");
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

    /// With `--osc` nothing else can take its place, and the page knows it all the same.
    #[test]
    fn the_note_page_knows_where_the_song_is() {
        use super::*;
        let on_the_page = |alone: bool| {
            let mut vm = VoiceManager::new(48_000.0, VOICES);
            let song = song::parse_song_text("bpm 120\ntrack a\nC4:4\n").unwrap();
            let follow = || patina::watch::follow("", None, None, &song, &[], 48_000.0, VOICES);
            let relay = (!alone).then(follow);
            let mut deck = (song::Player::new(&mut vm, song), relay);
            let (vm, bell) = (Mutex::new(vm), Doorbell::default());
            let (booth, mut speaker) = booth::open(48_000.0, Arc::default());
            write_data(&mut [0.0f32; 64], 2, &vm, Some(&mut deck), None, None, &mut speaker, &bell, &mut None);
            booth.song().is_some()
        };
        assert_eq!([false, true].map(on_the_page), [true, true]);
    }

    /// A key held by hand and a song that holds thirteen notes at once: none of them is
    /// cut. `--osc` has ten voices, and there the key goes first and three of the song's.
    #[test]
    fn a_full_song_and_a_held_key_keep_all_their_notes() {
        use super::*;
        const SONG: &str = "bpm 240\ntrack pad\n[C3 G3 C4 E4 G4 B4]:8\n\
            track choir\nR:1 [D3 A3 D4 F4 A4 C5]:7\ntrack bass\nR:2 C2:6\n";
        let path = std::env::temp_dir().join(format!("patina-holds-many-{}.song", std::process::id()));
        std::fs::write(&path, SONG).unwrap();
        let play = |osc: bool| {
            let song = Some(path.to_string_lossy().into_owned());
            let order = Order { song, patch: None, keys: None, watch: false, surface: false, waits: false };
            let (vm, deck, _) = order.set_up(48_000.0, osc).unwrap();
            let mut deck = deck.unwrap();
            deck.0.cue().store(true, Ordering::Relaxed);
            let (vm, bell) = (Mutex::new(vm), Doorbell::default());
            let (mut speaker, mut seen) = (booth::open(48_000.0, Arc::default()).1, None);
            // (the song begins after 0.4 s, and its last note half a second later)
            for block in 0..100 {
                if block == 1 {
                    vm.lock().note_on(36, 0.8);
                }
                write_data(&mut [0.0f32; 2 * 480], 2, &vm, Some(&mut deck), None, None, &mut speaker, &bell, &mut seen);
            }
            let vm = vm.lock();
            let held = |mine: bool| vm.voices.iter().filter(|v| v.is_held() && (v.channel() == 0) == mine).count();
            (held(true), held(false), vm.voice_steals().iter().map(|s| s.held).sum::<u32>())
        };
        assert_eq!([false, true].map(play), [(1, 13, 0), (0, 10, 4)]);
        std::fs::remove_file(&path).unwrap();
    }

    /// A song that opens as a surface makes no sound at all, whoever writes in its file and
    /// however its chorus hisses, until a hand strikes a note. Space plays it.
    #[test]
    fn the_surface_opens_silent() {
        use super::*;
        const SONG: &str = "bpm 120\nautomate chorus_mix\n0.5\ntrack organ additive release=0.05\n(A3:4)x16\n";
        let path = std::env::temp_dir().join(format!("patina-opens-silent-{}.song", std::process::id()));
        std::fs::write(&path, SONG).unwrap();
        let open = || {
            let song = Some(path.to_string_lossy().into_owned());
            let order = Order { song, patch: None, keys: None, watch: true, surface: true, waits: true };
            let (vm, deck, _) = order.set_up(48_000.0, false).unwrap();
            let deck = deck.unwrap();
            let line = deck.1.as_ref().unwrap().line();
            (Mutex::new(vm), deck, line)
        };
        let mut speaker = booth::open(48_000.0, Arc::default()).1;
        let (bell, mut seen) = (Doorbell::default(), None);
        // as fast as a sound card asks, for so many hundredths of a second
        let mut loudest = |vm: &Mutex<VoiceManager>, deck: &mut Deck, hundredths: usize| {
            let mut most = 0.0f32;
            for _ in 0..hundredths {
                let mut block = [0.0f32; 2 * 480];
                write_data(&mut block, 2, vm, Some(&mut *deck), None, None, &mut speaker, &bell, &mut seen);
                most = block.iter().fold(most, |most, x| most.max(x.abs()));
                std::thread::sleep(Duration::from_millis(10));
            }
            most
        };

        let (vm, mut deck, line) = open();
        assert_eq!(loudest(&vm, &mut deck, 50), 0.0);
        std::fs::write(&path, SONG.replace("A3", "C4")).unwrap();
        assert_eq!(loudest(&vm, &mut deck, 100), 0.0, "somebody has saved the file");
        line.say(SONG.replace("A3", "D4"), None);
        // (an answer comes when the thread has the time for it)
        let mut most = 0.0f32;
        let said = (0..1000).find_map(|_| {
            most = most.max(loudest(&vm, &mut deck, 1));
            line.answer()
        });
        assert!(said.is_some_and(|said| said.is_err()));
        assert_eq!(most.max(loudest(&vm, &mut deck, 50)), 0.0, "a text has started it");
        // (its hiss comes with the first note)
        let organ = song::load_song(&path.to_string_lossy()).unwrap().tracks[0].1;
        vm.lock().note_on_channel(57, 0.8, organ);
        assert!(loudest(&vm, &mut deck, 30) > 3e-3, "the hand strikes a note");
        vm.lock().note_off_channel(57, organ);

        let (vm, mut deck, line) = open();
        assert_eq!(loudest(&vm, &mut deck, 10), 0.0);
        line.say(SONG.to_string(), Some(4.0));
        let said = (0..1000).find_map(|_| {
            loudest(&vm, &mut deck, 1);
            line.answer()
        });
        assert_eq!(said, Some(Ok(())));
        assert!(loudest(&vm, &mut deck, 100) > 3e-3, "Space plays nothing");
        assert!((4.0..20.0).contains(&deck.0.place()), "{}", deck.0.place());
        std::fs::remove_file(&path).unwrap();
    }

    /// A MIDI file has no picture. Opened by its name or with a double-click it waits on the
    /// panel; Space plays it, stops it, and goes on from there. With `--play` it starts at
    /// once, and Space stops that too.
    #[test]
    fn space_plays_a_midi_file_and_stops_it() {
        use super::*;
        // Twenty notes, one after the other, each a beat long: ten seconds
        let mut notes = Vec::new();
        for _ in 0..20 {
            notes.extend([0, 0x90, 60, 100, 96, 0x80, 60, 64]);
        }
        notes.extend([0, 0xff, 0x2f, 0]);
        let mut midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0".to_vec();
        midi.push(notes.len() as u8);
        midi.extend(notes);
        let path = std::env::temp_dir().join(format!("patina-space-plays-{}.mid", std::process::id()));
        std::fs::write(&path, midi).unwrap();
        let path = path.to_string_lossy().into_owned();

        struct Live(Mutex<VoiceManager>, Deck, Speaker, Space);
        let open = |order: Order| {
            let (booth, speaker) = booth::open(48_000.0, Arc::default());
            let Opened { engine, deck, surface, tuner, space } = order.open(48_000.0, false, booth).unwrap();
            assert!(surface.is_none() && tuner.is_none());
            let deck = deck.unwrap();
            deck.0.cue().store(true, Ordering::Relaxed);
            Live(Mutex::new(engine), deck, speaker, space.unwrap())
        };
        // as fast as a sound card asks, for so many hundredths of a second: how loud it gets
        let hear = |Live(vm, deck, speaker, space): &mut Live, hundredths: usize| {
            let (bell, mut seen, mut most) = (Doorbell::default(), None, 0.0f32);
            for _ in 0..hundredths {
                let mut block = [0.0f32; 2 * 480];
                write_data(&mut block, 2, vm, Some(&mut *deck), None, None, speaker, &bell, &mut seen);
                most = block.iter().fold(most, |most, x| most.max(x.abs()));
                space.hear().unwrap();
                std::thread::sleep(Duration::from_millis(10));
            }
            most
        };
        let strike = |live: &mut Live| {
            live.3.strike();
            let there = (0..1000).any(|_| {
                hear(live, 1);
                !live.3.is_asked()
            });
            assert!(there, "nothing became of Space");
        };

        let mut live = open(Order::just(&path, false));
        assert!(live.3.waits());
        assert_eq!(hear(&mut live, 50), 0.0, "it doesn't wait");
        strike(&mut live);
        assert!(!live.3.waits());
        assert!(hear(&mut live, 150) > 1e-2, "Space plays nothing");
        let stopped = live.1 .0.place();
        assert!((1.0..4.0).contains(&stopped), "{stopped}");
        strike(&mut live);
        hear(&mut live, 50);
        assert!(hear(&mut live, 100) < 1e-3, "it plays on");
        strike(&mut live);
        let goes_on = live.1 .0.place();
        assert!((stopped - 0.05..stopped + 1.0).contains(&goes_on), "stopped at {stopped}, goes on at {goes_on}");
        assert!(hear(&mut live, 80) > 1e-2, "it doesn't go on");

        let song = Some(path.clone());
        let mut live = open(Order { song, patch: None, keys: None, watch: false, surface: false, waits: false });
        assert!(!live.3.waits() && hear(&mut live, 100) > 1e-2, "--play waits");
        strike(&mut live);
        hear(&mut live, 50);
        assert!(hear(&mut live, 50) < 1e-3, "Space doesn't stop it");
        std::fs::remove_file(&path).unwrap();
    }

    /// `patina x.song` is the song, still until Space and with its file followed.
    #[test]
    fn a_song_opened_by_its_name_shows_itself() {
        use super::*;
        for (path, watch, shows, follows) in [
            ("a.song", false, true, true),
            ("Some Folder/B.SONG", true, true, true),
            ("c.mid", false, false, false),
            ("c.mid", true, false, true),
        ] {
            let order = Order::just(path, watch);
            assert_eq!((order.surface, order.watch, order.waits), (shows, follows, true), "{path}");
        }
        let by_itself = |line: &str| read_words(&mut line.split(' ').map(String::from).collect());
        assert_eq!(by_itself("patina x.song"), Ok(true));
        assert_eq!(by_itself("patina --play x.song"), Ok(false));
        assert_eq!(by_itself("patina"), Ok(false));

        assert!(has_a_take("bpm 90\ntrack lead  gain=0.9 vocal=take.wav\n"));
        assert!(!has_a_take("track vocal vox\nA2=AH\ntrack a # vocal=no.wav\nC4\n"));
    }

    /// The sound that an empty window comes on in is heard in no song and no MIDI file, also
    /// when they are opened in that window: sample for sample they are what the engine makes
    /// of them without a window. Another program (`--osc`) finds Init.
    #[test]
    fn only_an_empty_start_comes_on_in_a_sound_of_its_own() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("patina-comes-on-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            Some(dir.join(name).to_string_lossy().into_owned())
        };
        // (the first track has no sound of its own and plays on the panel's)
        let song = b"bpm 150\ntrack own\nC3:2\ntrack pad patch=aurora\n[E4 G4]:2\ntrack bar modal=bar\nA4:1\n\
                     track kit kit=909\nBD:1 SD:1\n";
        // One note, a beat long, on the first channel
        let midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0c\0\x90\x3c\x64\x60\x80\x3c\x40\0\xff\x2f\0";
        let (song, midi) = (file("a.song", song), file("a.mid", midi));
        let order = |song: &Option<String>, patch: Option<&str>| {
            let patch = patch.map(String::from);
            Order { song: song.clone(), patch, keys: None, watch: false, surface: false, waits: false }
        };
        let second = |vm: &Mutex<VoiceManager>, mut deck: Option<Deck>| {
            let (mut speaker, bell) = (booth::open(48_000.0, Arc::default()).1, Doorbell::default());
            let (mut seen, mut heard) = (None, vec![0.0f32; 2 * 48_000]);
            for block in heard.chunks_mut(2 * 480) {
                write_data(block, 2, vm, deck.as_mut(), None, None, &mut speaker, &bell, &mut seen);
            }
            assert!(heard.iter().any(|x| x.abs() > 1e-2), "nothing is heard");
            heard
        };
        let struck = |vm: &Mutex<VoiceManager>| {
            vm.lock().nobody_listens = false;
            vm.lock().note_on(60, 0.8);
            second(vm, None)
        };
        let nothing = || Arc::new(Mutex::new(order(&None, None).set_up(48_000.0, false).unwrap().0));

        for order in [order(&song, None), order(&midi, None), order(&midi, Some("ember"))] {
            let set_up = || {
                let (engine, deck, _) = order.set_up(48_000.0, false).unwrap();
                let deck = deck.unwrap();
                deck.0.cue().store(true, Ordering::Relaxed);
                (engine, Some(deck))
            };
            let (engine, deck) = set_up();
            let by_itself = second(&Mutex::new(engine), deck);

            let (engine, deck) = set_up();
            let vm = Arc::new(Mutex::new(engine));
            let _ui = window(Arc::clone(&vm), true, false);
            assert!(second(&vm, deck) == by_itself, "{:?} in its window", order.song);

            // As `turn_to` does it, with a note of the old sound still in the air
            let vm = nothing();
            let mut ui = window(Arc::clone(&vm), false, false);
            struck(&vm);
            let (engine, deck) = set_up();
            *vm.lock() = engine;
            ui.turn_to_a_song(None, None, None);
            assert!(second(&vm, deck) == by_itself, "{:?} dropped on an empty window", order.song);
        }

        let sound = |name: &str| {
            let vm = nothing();
            let (_, text) = patina::patch::FACTORY.iter().find(|(n, _)| *n == name).unwrap();
            patina::patch::load(&mut vm.lock(), text).unwrap();
            struck(&vm)
        };
        let comes_on = |osc: bool| {
            let vm = nothing();
            let _ui = window(Arc::clone(&vm), false, osc);
            struck(&vm)
        };
        let (init, ember) = (sound("Init"), sound("Ember"));
        assert!(init != ember);
        assert!(comes_on(false) == ember, "an empty window");
        assert!(comes_on(true) == init, "another program plays");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A window's sound before any output is asked for.
    fn without_an_output(engine: VoiceManager) -> super::Sound {
        use super::*;
        Sound {
            voice_manager: Arc::new(Mutex::new(engine)),
            osc: None,
            bell: Arc::default(),
            outlet: None,
            next: Next::default(),
            output_rate: 48_000.0,
            asks: Arc::default(),
            on: String::new(),
            pulse: Pulse::default(),
            rate: 48_000.0,
            tray: Arc::default(),
            song: None,
            cue: None,
            drawn: true,
            missed: 0,
            why: String::new(),
        }
    }

    #[test]
    fn an_output_plays_in_stereo_at_a_rate_songs_are_made_for() {
        use cpal::{SampleRate, SupportedBufferSize, SupportedStreamConfigRange};
        let best = |outs: &[(u16, u32)]| {
            let range = |&(channels, rate): &(u16, u32)| {
                let rate = SampleRate(rate);
                SupportedStreamConfigRange::new(channels, rate, rate, SupportedBufferSize::Unknown, super::SampleFormat::F32)
            };
            super::output_config(outs.iter().map(range)).map(|config| (config.channels(), config.sample_rate().0))
        };
        assert_eq!(best(&[(2, 44_100), (2, 48_000), (2, 96_000)]), Some((2, 48_000)));
        assert_eq!(best(&[(8, 48_000), (2, 44_100)]), Some((2, 44_100)));
        assert_eq!(best(&[(1, 24_000)]), Some((1, 24_000)));
        assert_eq!(best(&[]), None);
    }

    /// A Mac may ask for the microphone before an output opens, and the question can stand
    /// there for minutes. The window looks on once a second, and songs can be opened.
    #[test]
    fn nothing_waits_for_an_output_that_waits_for_an_answer() {
        use super::*;
        let empty = Order { song: None, patch: None, keys: None, watch: false, surface: false, waits: false };
        let mut sound = without_an_output(empty.set_up(48_000.0, false).unwrap().0);
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        sound.outlet = Some(Outlet::open(move |_| {
            answered.recv()?;
            Ok(((), "an interface".to_string()))
        }));
        assert!(!sound.is_missing(), "it has only just been asked");
        for _ in 0..3 {
            assert!(sound.look().is_none() && sound.on.is_empty() && sound.missed == 0);
            assert!(sound.voice_manager.lock().nobody_listens);
        }
        // Then the window says whose answer it waits for
        sound.asks.store(true, Ordering::Relaxed);
        assert!(!sound.is_asked(), "it has only just been asked");
        std::thread::sleep(Outlet::PATIENCE);
        assert!(sound.is_missing() && sound.is_asked());
        answer.send(()).unwrap();
        let plays = (0..1000).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            sound.look().is_none() && sound.on == "an interface"
        });
        assert!(plays && !sound.is_missing() && !sound.is_asked());
    }

    /// Whoever double-clicks a song on the first day has it in the window while macOS still
    /// waits for an answer. The output that waits takes it along, and nobody asks for another.
    #[test]
    fn an_output_that_waits_takes_the_next_song_along() {
        use super::*;
        let path = std::env::temp_dir().join(format!("patina-comes-along-{}.song", std::process::id()));
        std::fs::write(&path, "bpm 120\ntrack a\nC4:4\n").unwrap();
        let empty = Order { song: None, patch: None, keys: None, watch: false, surface: false, waits: false };
        let mut sound = without_an_output(empty.set_up(48_000.0, false).unwrap().0);
        sound.output_rate = 44_100.0;
        let next = Arc::new(Mutex::new(Some(sound.programme(booth::open(44_100.0, Arc::default()).1))));
        sound.next = Arc::clone(&next);
        let (answer, answered) = mpsc::channel::<()>();
        sound.outlet = Some(Outlet::open(move |_| {
            answered.recv()?;
            Ok(((), "an interface".to_string()))
        }));

        let tray = Arc::<Tray>::default();
        let order = Order::just(&path.to_string_lossy(), false);
        let opened = order.open(48_000.0, false, booth::open(48_000.0, Arc::clone(&tray)).0).unwrap();
        sound.turn_to(opened.engine, opened.deck, tray);
        let comes = next.lock().take().expect("it was taken away");
        assert!(Arc::ptr_eq(&comes.song.unwrap(), sound.song.as_ref().unwrap()), "the old song would play");
        assert!(comes.ferry.is_some(), "the song would play too fast");
        assert!(sound.look().is_none() && sound.on.is_empty(), "another output was opened");
        answer.send(()).unwrap();
        assert!((0..1000).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            sound.look().is_none() && sound.on == "an interface"
        }));
        std::fs::remove_file(&path).unwrap();
    }

    /// Whoever holds this has the computer's whole sound to itself, as an output on a Mac
    /// has while macOS asks for the microphone.
    pub static SYSTEM: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    /// The whole window, while an output waits for an answer that doesn't come: it goes on
    /// drawing, and a song that is opened stands in it.
    #[test]
    fn a_song_comes_into_the_window_while_an_output_waits() {
        use super::*;
        let path = std::env::temp_dir().join(format!("patina-comes-while-{}.song", std::process::id()));
        std::fs::write(&path, "bpm 120\ntrack kettle\nC4:4\n").unwrap();
        let (answer, answered) = mpsc::channel::<()>();
        let (tell, told) = mpsc::channel();
        let its = path.clone();
        std::thread::spawn(move || {
            let empty = Order { song: None, patch: None, keys: None, watch: false, surface: false, waits: false };
            let mut sound = without_an_output(empty.set_up(48_000.0, false).unwrap().0);
            sound.next = Arc::new(Mutex::new(Some(sound.programme(booth::open(48_000.0, Arc::default()).1))));
            let (holds, held) = mpsc::channel();
            sound.outlet = Some(Outlet::open(move |_| {
                let _all_of_it = SYSTEM.lock();
                holds.send(())?;
                answered.recv()?;
                Ok(((), "an interface".to_string()))
            }));
            held.recv().unwrap();
            let ui = window(Arc::clone(&sound.voice_manager), false, false);
            let midi = MidiHandler::new(Arc::clone(&sound.voice_manager));
            let scanned_at = Instant::now();
            let mut app = SynthApp { ui, song: None, opening: None, by_hand: false, sound, midi, scanned_at };
            let ctx = egui::Context::default();
            let mut shows_it = |dropped_files: Vec<egui::DroppedFile>| {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, patina::ui::WINDOW.into());
                let input = egui::RawInput { screen_rect: Some(screen), dropped_files, ..Default::default() };
                let drawn = ctx.run(input, |ctx| app.draw(ctx));
                let is_it = |shape: &egui::Shape| matches!(shape, egui::Shape::Text(t) if t.galley.text().contains("kettle"));
                drawn.shapes.iter().any(|s| is_it(&s.shape))
            };
            assert!(!shows_it(vec![]));
            shows_it(vec![egui::DroppedFile { path: Some(its), ..Default::default() }]);
            // (long enough for the window to look after its sound too, once a second)
            let begun = Instant::now();
            let mut shows = false;
            while begun.elapsed() < 2 * RESCAN_EVERY || !shows && begun.elapsed() < Duration::from_secs(20) {
                shows = shows_it(vec![]);
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = tell.send(shows);
        });
        let shows = told.recv_timeout(Duration::from_secs(40));
        let _ = answer.send(());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(shows, Ok(true), "the window stands still, or the song isn't in it");
    }

    /// A song that comes into an open window: it is read beside it, and until then what is
    /// open plays on. Then what was heard before is gone, the song is still, and Space would
    /// play it. One that can't be read leaves everything as it was.
    #[test]
    fn a_song_can_be_opened_in_a_window_that_is_open() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("patina-turns-to-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text).unwrap();
            dir.join(name).to_string_lossy().into_owned()
        };
        let good = file("good.song", "bpm 120\ntrack a\nC4:4\n");
        let bad = file("bad.song", "bpm 120\ntrack a patch=nobody-has-this\nC4:4\n");
        let empty = Order { song: None, patch: None, keys: None, watch: false, surface: false, waits: false };
        let engine = empty.set_up(48_000.0, false).unwrap().0;
        let mut sound = without_an_output(engine);
        let mut ui = window(Arc::clone(&sound.voice_manager), false, false);
        sound.voice_manager.lock().nobody_listens = false;
        sound.voice_manager.lock().note_on(60, 0.8);
        let read = |path: &str| {
            let (tell, told) = mpsc::channel();
            let opening = Opening::begin(path.to_string(), 48_000.0, move || tell.send(()).unwrap());
            told.recv_timeout(Duration::from_secs(60)).expect("the window isn't woken");
            (opening.hear(Duration::ZERO).expect("woken for nothing"), opening.tray)
        };
        let why = read(&bad).0.err().expect("a song with a sound that nobody has");
        assert!(why.contains("nobody-has-this"), "{why}");
        // (a thread that is gone without a word)
        let (path, (_, gone)) = (bad.clone(), mpsc::channel());
        assert!(Opening { path, tray: Arc::default(), read: gone }.hear(SOON).unwrap().is_err());

        let (opened, tray) = read(&good);
        assert!(sound.song.is_none() && sound.voice_manager.lock().held_note_states()[60]);
        let Opened { engine, deck, surface, tuner, space } = opened.unwrap();
        assert!(surface.is_some() && tuner.is_none() && space.is_none());
        let booth = sound.turn_to(engine, deck, tray);
        assert!(sound.song.is_some());
        assert!(!sound.voice_manager.lock().held_note_states()[60], "the old engine's note hangs");
        ui.turn_to_a_song(surface, tuner, space);
        ui.move_notes_to(booth);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, patina::ui::WINDOW.into())),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut says = |words: &[&str], missing: bool, asked: bool| {
            ui.set_sound_missing(missing);
            ui.set_asked(asked);
            // (a note is measured in one frame and drawn in the next)
            let drawn = (0..2).map(|_| ctx.run(input.clone(), |ctx| ui.update(ctx))).last().unwrap();
            let is_there = |word: &&str| {
                drawn.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Text(text) => text.galley.text().contains(*word),
                    _ => false,
                })
            };
            words.iter().map(is_there).collect::<Vec<_>>()
        };
        assert_eq!(says(&["Space", "Loudness"], false, false), [true, false], "the panel is still there");
        // Space would play it, and nobody would hear why nothing plays
        assert_eq!(says(&["Space", "No sound output"], false, false), [true, false]);
        assert_eq!(says(&["Space", "No sound output"], true, false), [true, true]);
        assert_eq!(says(&["macOS is asking", "No sound output"], true, true), [true, false]);
        assert_eq!(says(&["macOS is asking", "No sound output"], false, false), [false, false]);
        drop(sound);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_song_alone_plays_and_a_slip_is_said() {
        let read = |line: &str| {
            let mut args: Vec<String> = line.split(' ').map(String::from).collect();
            super::read_words(&mut args).map(|_| args.join(" "))
        };
        for (line, means) in [
            ("patina", "patina"),
            ("patina x.song", "patina --play x.song"),
            ("patina --watch x.song --keys acid", "patina --watch --play x.song --keys acid"),
            ("patina tune.mid --patch ember", "patina --play tune.mid --patch ember"),
            ("patina x.song --surface", "patina --play x.song --surface"),
            ("patina x.song --render x.wav", "patina --play x.song --render x.wav"),
            ("patina --play x.song --export-midi x.mid", "patina --play x.song --export-midi x.mid"),
            ("patina x.song --multitrack parts", "patina --play x.song --multitrack parts"),
            ("patina --osc 9000", "patina --osc 9000"),
            ("patina -psn_0_12345", "patina"),
        ] {
            assert_eq!(read(line).as_deref(), Ok(means), "{line}");
        }
        for (line, says) in [
            ("patina --rendr x.wav", "no option --rendr"),
            ("patina x.song --loud", "no option --loud"),
            ("patina my x.song", "'x.song' is one word too many"),
            ("patina --play my x.song", "'x.song' is one word too many"),
            ("patina --play", "--play needs a song"),
            ("patina --play x.song --export-midi", "--export-midi needs a file"),
            // the next option is not a name
            ("patina --export-midi --play x.song", "--export-midi needs a file"),
        ] {
            let e = read(line).unwrap_err();
            assert!(e.contains(says), "{line}: {e}");
        }
    }
}

//! Open Sound Control: play Patina from SuperCollider, TidalCycles, Max,
//! Pure Data, TouchOSC or a script (`patina --osc 9000`). docs/playing.md lists
//! the addresses.
//!
//! Two halves. The `Reader` runs on the network thread: it parses packets,
//! looks names up, refuses what makes no sense and keeps what is not due yet.
//! The `Player` runs in the audio callback and never allocates or locks: it
//! takes finished actions from a bounded queue and plays each on its own
//! sample. A bundle's time tag says which sample; anything else is due when it
//! arrives.
//!
//! Every voice has a channel of its own, so its pitch, cutoff, level and pan
//! move without touching the others. Sung voices share the voice box.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::net::UdpSocket;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::drums::DRUM_CHANNEL;
use crate::song::Param;
use crate::voice_manager::{ParamValues, VoiceManager, OSC_CHANNEL_BASE, OSC_VOICES};
use crate::vox::{Boundary, LyricPhone, MAX_LIVE_PHONES, VOX_CHANNEL};

/// Actions on their way to the audio callback.
const QUEUE: usize = 1024;
/// How long before its time an action goes there, in seconds.
const SOON: f64 = 0.1;
/// Actions the network thread keeps until then: a score sent ahead. (As many
/// again may be due at once, so a long score never shuts out live playing.)
const LATER: usize = 8192;
/// A time tag further ahead than this is two clocks that disagree.
const MAX_AHEAD_S: f64 = 60.0;
/// Seconds from the NTP epoch (1900) to the Unix one (1970).
const NTP_TO_UNIX: f64 = 2_208_988_800.0;
const DEFAULT_VELOCITY: f64 = 0.8;
/// Refused messages reported before going quiet.
const COMPLAINTS: u32 = 20;
/// The longest a phoneme can be told to last.
const MAX_PHONE_MS: f32 = 10_000.0;

/// Open `address` (a port on this machine, or address:port) and play what
/// arrives there on `vm`.
pub fn listen(address: &str, vm: &mut VoiceManager) -> Result<Player, String> {
    let socket = match address.parse::<u16>() {
        Ok(port) => UdpSocket::bind(("127.0.0.1", port)),
        Err(_) => UdpSocket::bind(address),
    }
    .map_err(|e| format!("--osc {address}: {e} (give a port or address:port)"))?;
    let local = socket.local_addr().map_err(|e| e.to_string())?;
    println!("OSC: listening on {local}");
    if !local.ip().is_loopback() {
        println!("OSC: anyone who can reach this address can play");
    }
    let (player, reader) = link(vm);
    std::thread::Builder::new()
        .name("osc".into())
        .spawn(move || serve(socket, reader))
        .map_err(|e| e.to_string())?;
    Ok(player)
}

fn serve(socket: UdpSocket, mut reader: Reader) {
    let mut packet = vec![0u8; 65_536];
    loop {
        let wait = reader.forward(reader.epoch.elapsed().as_secs_f64());
        let _ = socket.set_read_timeout(wait);
        match socket.recv_from(&mut packet) {
            Ok((n, _)) => reader.packet(&packet[..n]),
            // (nothing came before something kept for later was due)
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// The two halves, joined by the queue. `vm` gets room for the voices.
pub fn link(vm: &mut VoiceManager) -> (Player, Reader) {
    // (a voice that has rung out is always free to take)
    debug_assert!(vm.voices.len() < OSC_VOICES);
    vm.open_osc_channels();
    let (outbox, inbox) = sync_channel(QUEUE);
    let epoch = Instant::now();
    let player = Player {
        inbox,
        queue: VecDeque::with_capacity(QUEUE),
        slots: [Slot::default(); OSC_VOICES],
        claims: 0,
        epoch,
        rate: vm.sample_rate() as f64,
        offset: f64::NAN,
        frame: 0,
        wake: u64::MAX,
    };
    let reader = Reader {
        outbox,
        epoch,
        later: VecDeque::new(),
        arrived: 0.0,
        panic: f64::NEG_INFINITY,
        timed_notes: i64::MAX,
        complaints: 0,
    };
    (player, reader)
}

/// A key and the cents on top of it, as the engine plays every pitch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pitch {
    key: u8,
    cents: f32,
}

impl Pitch {
    fn new(note: f64) -> Result<Self, String> {
        if !(0.0..=127.0).contains(&note) {
            return Err(format!("note {note} is off the keyboard (0 to 127)"));
        }
        let key = note.round();
        Ok(Pitch {
            key: key as u8,
            cents: ((note - key) * 100.0) as f32,
        })
    }

    fn note(self) -> f32 {
        self.key as f32 + self.cents / 100.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Word {
    phones: [LyricPhone; MAX_LIVE_PHONES],
    len: usize,
    boundary: Boundary,
}

/// What can change on one voice: its pitch (a MIDI note) or a parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Knob {
    Note,
    Param(Param),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    /// Take a voice for `id`, with the panel's patch and its strip at rest.
    Claim { id: i64, sung: bool },
    Set { id: i64, knob: Knob, value: f32 },
    /// Sound it for `seconds`, or until its `Release` when infinite.
    Strike { id: i64, pitch: Pitch, velocity: f32, seconds: f64 },
    Release { id: i64 },
    Speak { word: Word, pitch: Pitch, velocity: f32 },
    Drum { note: u8, velocity: f32 },
    Param { param: Param, value: f32 },
    Panic,
}

/// An action and when it is due, in seconds since the link was made.
#[derive(Clone, Copy)]
struct Event {
    at: f64,
    action: Action,
}

/// Put `event` in its place: by time, and then in the order it came. (Not by
/// frame: the player's clock moves between blocks, and would part a note from
/// its own off.) A panic drops what was waiting for after it. What is sent
/// later than the panic still plays.
fn enqueue(queue: &mut VecDeque<Event>, event: Event) {
    let i = queue.partition_point(|e| e.at <= event.at);
    if event.action == Action::Panic {
        queue.truncate(i);
    }
    queue.insert(i, event);
}

// ---------------------------------------------------------------------------
// The audio side
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Slot {
    /// Who may steer it. Kept after the release, for the tail.
    id: Option<i64>,
    sung: bool,
    held: bool,
    pitch: Pitch,
    /// Semitones it has slid from there.
    slide: f32,
    /// The frame its own length ends on.
    ends: u64,
    /// Its place in the order voices were taken.
    claimed: u64,
}

pub struct Player {
    inbox: Receiver<Event>,
    /// What is due soon (see `enqueue`).
    queue: VecDeque<Event>,
    slots: [Slot; OSC_VOICES],
    claims: u64,
    epoch: Instant,
    rate: f64,
    /// Frames the wall clock is ahead of `frame`, smoothed: callbacks come
    /// in bursts, and the two clocks drift. NaN before the first block.
    offset: f64,
    frame: u64,
    /// The next frame with anything to do.
    wake: u64,
}

impl Player {
    /// Play on `vm` from now on, another engine than before. The voices so far
    /// stay behind; what is not due yet comes along.
    pub fn move_to(&mut self, vm: &mut VoiceManager) {
        self.move_to_at(self.epoch.elapsed().as_secs_f64(), vm);
    }

    fn move_to_at(&mut self, now: f64, vm: &mut VoiceManager) {
        vm.open_osc_channels();
        self.slots = [Slot::default(); OSC_VOICES];
        self.rate = vm.sample_rate() as f64;
        // (it may be a while until the first block)
        self.offset = now * self.rate;
        self.frame = 0;
        self.wake = u64::MAX;
    }

    /// Take in what has arrived. Call once at the start of every callback.
    pub fn start_block(&mut self) {
        self.start_block_at(self.epoch.elapsed().as_secs_f64());
    }

    fn start_block_at(&mut self, now: f64) {
        let seen = now * self.rate - self.frame as f64;
        let off_by = seen - self.offset;
        self.offset = if off_by.abs() < 0.1 * self.rate {
            self.offset + off_by * 0.01
        } else {
            seen
        };
        self.take_in();
    }

    fn take_in(&mut self) {
        while self.queue.len() < QUEUE {
            let Ok(event) = self.inbox.try_recv() else {
                break;
            };
            enqueue(&mut self.queue, event);
        }
        self.set_wake();
    }

    /// Time passes without a sound output: call it now and then instead of
    /// `start_block` and `step`, and once more ahead of a new output's first
    /// block. What is due by now happens, each at its own time, so a note whose
    /// length is over has ended when the sound is back, and one that isn't plays
    /// the rest.
    pub fn pass(&mut self, vm: &mut VoiceManager) {
        self.pass_until(self.epoch.elapsed().as_secs_f64(), vm);
    }

    fn pass_until(&mut self, now: f64, vm: &mut VoiceManager) {
        if self.offset.is_nan() {
            self.start_block_at(now);
        }
        let now = self.frame_of(now).max(self.frame);
        let mut spoke = false;
        loop {
            self.take_in();
            if self.wake > now {
                break;
            }
            self.frame = self.frame.max(self.wake);
            spoke |= self.act(vm, false);
        }
        self.frame = now;
        // (the last word doesn't wait for a listener either)
        if spoke && !self.slots.iter().any(|s| s.sung && s.held) {
            vm.vox.hush();
        }
    }

    /// The frame that plays at `at`; the past is frame 0.
    fn frame_of(&self, at: f64) -> u64 {
        (at * self.rate - self.offset).round() as u64
    }

    /// Play what is due before `vm`'s next sample.
    #[inline]
    pub fn step(&mut self, vm: &mut VoiceManager) {
        if self.frame >= self.wake {
            self.act(vm, true);
        }
        self.frame += 1;
    }

    /// Do what is due. Says whether that was a word, among others.
    fn act(&mut self, vm: &mut VoiceManager, heard: bool) -> bool {
        let mut spoke = false;
        for i in 0..OSC_VOICES {
            if self.slots[i].held && self.slots[i].ends <= self.frame {
                self.release(vm, i);
            }
        }
        while let Some(&Event { at, action }) = self.queue.front() {
            if self.frame_of(at) > self.frame {
                break;
            }
            self.queue.pop_front();
            spoke |= matches!(action, Action::Speak { .. });
            // (a hit nobody heard is over, and has no end that would say so)
            if heard || !matches!(action, Action::Drum { .. }) {
                self.play(vm, action);
            }
        }
        self.set_wake();
        spoke
    }

    fn set_wake(&mut self) {
        let ends = self.slots.iter().filter(|s| s.held).map(|s| s.ends);
        let next = self.queue.front().map(|e| self.frame_of(e.at));
        self.wake = ends.chain(next).min().unwrap_or(u64::MAX);
    }

    fn play(&mut self, vm: &mut VoiceManager, action: Action) {
        match action {
            Action::Claim { id, sung } => self.claim(vm, id, sung),
            Action::Set { id, knob, value } => {
                let Some(i) = self.find(id) else { return };
                let slot = self.slots[i];
                match knob {
                    Knob::Param(param) => vm.set_channel_param(self.channel(i), param, value),
                    Knob::Note if slot.held => {
                        let slide = value - slot.pitch.note();
                        if slot.sung {
                            vm.vox.set_pitch_shift(value - slot.pitch.key as f32);
                            vm.set_channel_param(VOX_CHANNEL, Param::PitchShift, slide);
                        } else {
                            self.slots[i].slide = slide;
                            let shift = vm.params.pitch_shift + slide;
                            vm.set_channel_param(self.channel(i), Param::PitchShift, shift);
                        }
                    }
                    Knob::Note => {}
                }
            }
            Action::Strike { id, pitch, velocity, seconds } => {
                let Some(i) = self.find(id) else { return };
                let channel = self.channel(i);
                if self.slots[i].sung {
                    self.end_slide(vm, pitch);
                }
                if pitch.cents != 0.0 {
                    vm.set_note_tune(channel, pitch.key, pitch.cents);
                }
                vm.note_on_channel(pitch.key, velocity, channel);
                let slot = &mut self.slots[i];
                slot.held = true;
                slot.pitch = pitch;
                // (an infinite length saturates: it ends with its Release)
                slot.ends = self.frame.saturating_add((seconds * self.rate).round() as u64);
            }
            Action::Release { id } => {
                if let Some(i) = self.find(id) {
                    self.release(vm, i);
                }
            }
            Action::Speak { word, pitch, velocity } => {
                self.end_slide(vm, pitch);
                vm.vox_speak(&word.phones[..word.len], word.boundary, pitch.key, velocity)
            }
            Action::Drum { note, velocity } => vm.note_on_channel(note, velocity, DRUM_CHANNEL),
            Action::Param { param, value } => {
                param.apply(vm, value);
                // A sounding voice follows the panel, as its own keys do
                let mut panel = vm.params;
                if param.apply_to_params(&mut panel, value) {
                    for i in 0..OSC_VOICES {
                        let slot = self.slots[i];
                        if slot.held && !slot.sung {
                            let own = if param == Param::PitchShift { slot.slide } else { 0.0 };
                            vm.set_channel_param(self.channel(i), param, value + own);
                        }
                    }
                }
            }
            Action::Panic => {
                vm.panic();
                for i in 0..OSC_VOICES {
                    self.release(vm, i);
                }
                // (a syllable starts before its note, which may be gone now)
                vm.vox.hush();
            }
        }
    }

    /// With nobody singing, the last slide is over: the mouth returns to
    /// `pitch`. (A slide under a held note is everybody's.)
    fn end_slide(&self, vm: &mut VoiceManager, pitch: Pitch) {
        if !self.slots.iter().any(|s| s.sung && s.held) {
            vm.vox.set_pitch_shift(pitch.cents / 100.0);
            vm.set_channel_param(VOX_CHANNEL, Param::PitchShift, 0.0);
        }
    }

    fn find(&self, id: i64) -> Option<usize> {
        self.slots.iter().position(|s| s.id == Some(id))
    }

    fn channel(&self, i: usize) -> u16 {
        if self.slots[i].sung {
            VOX_CHANNEL
        } else {
            OSC_CHANNEL_BASE + i as u16
        }
    }

    /// The voice `id` plays next: the one unused for longest, of those with
    /// nothing sounding. (There are more of them than voice cards, so only a
    /// crowd of singers ever takes one that sounds.)
    fn claim(&mut self, vm: &mut VoiceManager, id: i64, sung: bool) {
        if let Some(i) = self.find(id) {
            self.release(vm, i);
            self.slots[i].id = None;
        }
        // (one look through the cards for all of them: when the sound is back
        // after a gap, a thousand notes may take their voices in one block)
        let mut sounding = self.slots.map(|s| s.sung && s.held);
        for v in vm.voices.iter().filter(|v| v.is_active()) {
            let own = v.channel().checked_sub(OSC_CHANNEL_BASE);
            if let Some(own) = own.and_then(|i| sounding.get_mut(i as usize)) {
                *own = true;
            }
        }
        let i = (0..OSC_VOICES)
            .min_by_key(|&i| (sounding[i], self.slots[i].claimed))
            .unwrap_or(0);
        self.release(vm, i);
        self.claims += 1;
        self.slots[i] = Slot {
            id: Some(id),
            sung,
            claimed: self.claims,
            ..Slot::default()
        };
        if !sung {
            vm.reset_channel(self.channel(i));
        }
    }

    fn release(&mut self, vm: &mut VoiceManager, i: usize) {
        if std::mem::take(&mut self.slots[i].held) {
            vm.note_off_channel(self.slots[i].pitch.key, self.channel(i));
        }
    }
}

// ---------------------------------------------------------------------------
// The network side
// ---------------------------------------------------------------------------

pub struct Reader {
    outbox: SyncSender<Event>,
    epoch: Instant,
    /// What is not due yet (see `enqueue`).
    later: VecDeque<Event>,
    /// When the packet being read arrived. Nothing in it is due before that.
    arrived: f64,
    /// When the last panic is due.
    panic: f64,
    /// Notes with a length need no id from the sender: they count down from
    /// the top, where no sender's id reaches.
    timed_notes: i64,
    complaints: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Arg<'a> {
    Number(f64),
    Text(&'a str),
}

/// When a packet arrived, on the link's clock and on the wall's.
#[derive(Clone, Copy)]
struct Arrival {
    now: f64,
    unix: f64,
}

impl Reader {
    /// Play one UDP packet. What cannot be read is reported and dropped.
    pub fn packet(&mut self, bytes: &[u8]) {
        let arrival = Arrival {
            now: self.epoch.elapsed().as_secs_f64(),
            unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64()),
        };
        self.receive(bytes, arrival);
    }

    fn receive(&mut self, bytes: &[u8], arrival: Arrival) {
        self.arrived = arrival.now;
        self.element(bytes, arrival, arrival.now, 0);
        self.forward(arrival.now);
    }

    /// Pass on what is due soon. Returns how long until there is more to do.
    fn forward(&mut self, now: f64) -> Option<Duration> {
        while let Some(&event) = self.later.front() {
            let early = event.at - now - SOON;
            if early > 0.0 {
                return Some(Duration::from_secs_f64(early.max(0.001)));
            }
            if self.outbox.try_send(event).is_err() {
                return Some(Duration::from_millis(5)); // the callback is behind
            }
            self.later.pop_front();
        }
        None
    }

    fn element(&mut self, bytes: &[u8], arrival: Arrival, at: f64, depth: usize) {
        let read = match bytes.strip_prefix(b"#bundle\0") {
            Some(rest) => self.bundle(rest, arrival, depth),
            None => message(bytes).and_then(|(address, args)| self.message(address, &args, at)),
        };
        if let Err(e) = read {
            self.complaints += 1;
            // (not `eprintln!`, which panics when nobody reads stderr any more)
            let mut stderr = std::io::stderr();
            if self.complaints <= COMPLAINTS {
                let _ = writeln!(stderr, "OSC: {}", printable(&e));
            }
            if self.complaints == COMPLAINTS {
                let _ = writeln!(stderr, "OSC: more refused messages will not be shown");
            }
        }
    }

    fn bundle(&mut self, mut rest: &[u8], arrival: Arrival, depth: usize) -> Result<(), String> {
        if depth == 8 {
            return Err("bundles nested too deep".into());
        }
        let tag = u64::from_be_bytes(take(&mut rest)?);
        // (1 is the standard's "immediately")
        let ahead = if tag == 1 {
            0.0
        } else {
            tag as f64 / 2f64.powi(32) - NTP_TO_UNIX - arrival.unix
        };
        if ahead > MAX_AHEAD_S {
            return Err(format!("a time tag {ahead:.0} s ahead: do both clocks agree?"));
        }
        while !rest.is_empty() {
            let size = u32::from_be_bytes(take(&mut rest)?) as usize;
            let element = rest.get(..size).ok_or("a bundle is cut short")?;
            rest = &rest[size..];
            self.element(element, arrival, arrival.now + ahead, depth + 1);
        }
        Ok(())
    }

    fn message(&mut self, address: &str, args: &[Arg], at: f64) -> Result<(), String> {
        let path = address
            .strip_prefix("/patina/")
            .ok_or_else(|| format!("{address} is not one of ours (they start with /patina/)"))?;
        self.play(path, Args(args), at).map_err(|e| format!("{address}: {e}"))
    }

    /// Each message is read to its end before any of it is queued, so that it
    /// gets in whole or not at all.
    fn play(&mut self, path: &str, mut args: Args, at: f64) -> Result<(), String> {
        self.make_room(path, &args, at)?;
        match path {
            "play" => {
                let pitch = args.pitch()?;
                let (velocity, seconds) = (args.velocity()?, args.seconds()?);
                let knobs = args.knobs()?;
                let id = self.timed_note();
                self.start(id, false, knobs, at);
                self.send(at, Action::Strike { id, pitch, velocity, seconds });
            }
            "on" => {
                let (id, pitch, velocity) = (args.id()?, args.pitch()?, args.velocity()?);
                // As in MIDI, and as Max and Pd send it
                if velocity == 0.0 {
                    self.send(at, Action::Release { id });
                    return Ok(());
                }
                let knobs = args.knobs()?;
                self.start(id, false, knobs, at);
                self.send(at, Action::Strike { id, pitch, velocity, seconds: f64::INFINITY });
            }
            "say" => {
                let word = args.word()?;
                let pitch = args.pitch()?;
                let (velocity, seconds) = (args.velocity()?, args.seconds()?);
                let id = self.timed_note();
                self.sing(id, word, pitch, velocity, seconds, args, at)?;
            }
            "sing" => {
                let (id, word) = (args.id()?, args.word()?);
                let (pitch, velocity) = (args.pitch()?, args.velocity()?);
                self.sing(id, word, pitch, velocity, f64::INFINITY, args, at)?;
            }
            "set" => {
                let id = args.id()?;
                for (knob, value) in args.knobs()? {
                    self.send(at, Action::Set { id, knob, value });
                }
            }
            "off" => {
                let id = args.id()?;
                self.send(at, Action::Release { id });
            }
            "drum" => {
                let (note, velocity) = (args.drum()?, args.velocity()?);
                self.send(at, Action::Drum { note, velocity });
            }
            "param" => {
                let mut actions = Vec::new();
                while !args.0.is_empty() {
                    let name = args.text("a parameter's name")?;
                    actions.push(args.panel(name)?);
                }
                for action in actions {
                    self.send(at, action);
                }
            }
            "panic" => {
                self.panic = at.max(self.arrived);
                self.send(at, Action::Panic);
            }
            _ => match path.strip_prefix("param/") {
                Some(name) => {
                    let action = args.panel(name)?;
                    self.send(at, action);
                }
                None => return Err("no such address".into()),
            },
        }
        Ok(())
    }

    /// Refuse a message due at `at` when too much is waiting. A long score
    /// leaves room for what is due soon and for what ends its notes, and a
    /// panic always fits: it takes the place of the action furthest away.
    fn make_room(&mut self, path: &str, args: &Args, at: f64) -> Result<(), String> {
        let ends = match path {
            "off" | "panic" => true,
            "on" => matches!(args.0.get(2), Some(Arg::Number(v)) if *v <= 0.0),
            _ => false,
        };
        let soon = at <= self.arrived + SOON;
        let room = if soon || ends { 2 * LATER } else { LATER };
        if self.later.len() >= room {
            if path != "panic" {
                return Err("too much at once, so it was dropped".into());
            }
            self.later.pop_back();
        }
        Ok(())
    }

    fn start(&mut self, id: i64, sung: bool, knobs: Vec<(Knob, f32)>, at: f64) {
        self.send(at, Action::Claim { id, sung });
        for (knob, value) in knobs {
            self.send(at, Action::Set { id, knob, value });
        }
    }

    /// A sung note. Its consonants start early when the time tag leaves room,
    /// so the vowel lands on the beat, as in a song.
    #[allow(clippy::too_many_arguments)]
    fn sing(
        &mut self,
        id: i64,
        word: Option<(Word, f64)>,
        pitch: Pitch,
        velocity: f32,
        seconds: f64,
        args: Args,
        at: f64,
    ) -> Result<(), String> {
        let knobs = args.knobs()?;
        if let Some((word, lead)) = word {
            // (not so early that a panic sent before it cuts it off)
            let after = if self.panic <= at { self.panic } else { f64::NEG_INFINITY };
            self.send((at - lead).max(after), Action::Speak { word, pitch, velocity });
        }
        self.start(id, true, knobs, at);
        self.send(at, Action::Strike { id, pitch, velocity, seconds });
        Ok(())
    }

    fn timed_note(&mut self) -> i64 {
        self.timed_notes -= 1;
        self.timed_notes
    }

    fn send(&mut self, at: f64, action: Action) {
        let at = at.max(self.arrived);
        enqueue(&mut self.later, Event { at, action });
    }
}

/// A complaint quotes the sender, who may be anyone: nothing that steers a
/// terminal, and not a page of it.
fn printable(complaint: &str) -> String {
    complaint
        .chars()
        .take(300)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn unknown(name: &str) -> String {
    format!("no parameter is called {name} (patina --params lists them)")
}

/// The live instrument's own controls. The rest of the table lives on a
/// song's tracks: strips, tapes, and inserts that are built when first used.
fn is_panel_knob(param: Param) -> bool {
    param.read(&ParamValues::default()).is_some()
        || matches!(
            param,
            Param::PitchShift | Param::ModWheel | Param::SustainPedal | Param::PitchBendSemis
        )
}

/// What one voice can have to itself.
fn is_voice_knob(param: Param) -> bool {
    matches!(
        param,
        Param::TrackGain
            | Param::TrackPan
            | Param::ReverbSend
            | Param::SpringSend
            | Param::ChorusSend
            | Param::EchoSend
    ) || param.apply_to_params(&mut ParamValues::default(), 0.0)
}

/// A message's arguments, taken from the front.
struct Args<'a>(&'a [Arg<'a>]);

impl<'a> Args<'a> {
    fn next(&mut self) -> Option<Arg<'a>> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn number(&mut self, what: &str) -> Result<f64, String> {
        match self.next() {
            Some(Arg::Number(v)) => Ok(v),
            _ => Err(format!("{what} takes a number")),
        }
    }

    fn text(&mut self, what: &str) -> Result<&'a str, String> {
        match self.next() {
            Some(Arg::Text(s)) => Ok(s),
            _ => Err(format!("expected {what}")),
        }
    }

    fn id(&mut self) -> Result<i64, String> {
        let id = self.number("a voice's id")?;
        if id.abs() > 1e15 {
            return Err(format!("the id {id} is too large"));
        }
        Ok(id as i64)
    }

    /// A MIDI note, fractions and all, or a pitch as songs write it:
    /// "A4", "A4+13.7c", "220hz".
    fn pitch(&mut self) -> Result<Pitch, String> {
        Pitch::new(match self.next() {
            Some(Arg::Number(note)) => note,
            Some(Arg::Text(s)) => crate::song::note_from_text(s)?,
            None => return Err("expected a note".into()),
        })
    }

    /// 0 to 1, or MIDI's 2 to 127, as Max and Pd keyboards send it.
    fn velocity(&mut self) -> Result<f32, String> {
        let velocity = match self.0.first() {
            Some(Arg::Number(_)) => self.number("velocity")?,
            _ => DEFAULT_VELOCITY,
        };
        let full = if velocity >= 2.0 { 127.0 } else { 1.0 };
        Ok((velocity / full).clamp(0.0, 1.0) as f32)
    }

    fn seconds(&mut self) -> Result<f64, String> {
        let seconds = self.number("a length in seconds")?;
        if !(seconds > 0.0 && seconds <= 3600.0) {
            return Err(format!("a note cannot last {seconds} s"));
        }
        Ok(seconds)
    }

    fn drum(&mut self) -> Result<u8, String> {
        match self.next() {
            Some(Arg::Number(note)) => Ok(Pitch::new(note)?.key),
            Some(Arg::Text(name)) => crate::drums::note_from_name(name)
                .ok_or_else(|| format!("no drum is called {name} (BD SD RS CP CH OH LT MT HT CR RD RB CX)")),
            None => Err("expected a drum".into()),
        }
    }

    /// A syllable and the seconds its onset takes; None for "", a note that
    /// joins the chord under the syllable already sung.
    fn word(&mut self) -> Result<Option<(Word, f64)>, String> {
        let text = self.text("a syllable")?;
        if text.is_empty() {
            return Ok(None);
        }
        let syllable = crate::vox::parse_lyric(text)?;
        let len = syllable.phones.len();
        if len > MAX_LIVE_PHONES {
            return Err(format!("{text} is longer than {MAX_LIVE_PHONES} phonemes"));
        }
        if syllable.phones.iter().any(|p| p.ms.is_some_and(|ms| ms > MAX_PHONE_MS)) {
            return Err(format!("{text}: a phoneme lasts {MAX_PHONE_MS} ms at most"));
        }
        let mut phones = [syllable.phones[0]; MAX_LIVE_PHONES];
        phones[..len].copy_from_slice(&syllable.phones);
        let lead = crate::vox::onset_lead_ms(&syllable) as f64 / 1000.0;
        let boundary = syllable.boundary;
        Ok(Some((Word { phones, len, boundary }, lead)))
    }

    /// The value of `name`, a control of the panel.
    fn panel(&mut self, name: &str) -> Result<Action, String> {
        let param = Param::from_name(name).ok_or_else(|| unknown(name))?;
        if !is_panel_knob(param) {
            return Err(format!("{name} belongs to a song's track, not to the live panel"));
        }
        let value = param.clamp(self.number(name)? as f32);
        Ok(Action::Param { param, value })
    }

    /// The rest: pairs of a name and a value, for one voice.
    fn knobs(mut self) -> Result<Vec<(Knob, f32)>, String> {
        let mut knobs = Vec::new();
        while !self.0.is_empty() {
            let name = self.text("a name before each value")?;
            knobs.push(match name {
                "note" => (Knob::Note, self.pitch()?.note()),
                "hz" => {
                    let hz = self.number(name)?;
                    (Knob::Note, Pitch::new(69.0 + 12.0 * (hz / 440.0).log2())?.note())
                }
                _ => {
                    let param = Param::from_name(name).ok_or_else(|| unknown(name))?;
                    if !is_voice_knob(param) {
                        return Err(format!("{name} is not one voice's own: try /patina/param"));
                    }
                    (Knob::Param(param), param.clamp(self.number(name)? as f32))
                }
            });
        }
        Ok(knobs)
    }
}

// ---------------------------------------------------------------------------
// The wire format (opensoundcontrol.stanford.edu/spec-1_0.html)
// ---------------------------------------------------------------------------

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], String> {
    let (head, rest) = bytes.split_first_chunk::<N>().ok_or("a packet is cut short")?;
    *bytes = rest;
    Ok(*head)
}

/// A string: closed by a zero, then padded to a multiple of four.
fn string<'a>(bytes: &mut &'a [u8]) -> Result<&'a str, String> {
    let end = bytes.iter().position(|&b| b == 0).ok_or("a string has no end")?;
    let text = std::str::from_utf8(&bytes[..end]).map_err(|_| "a string is not UTF-8")?;
    *bytes = bytes.get((end + 4) & !3..).ok_or("a packet is cut short")?;
    Ok(text)
}

fn message(mut bytes: &[u8]) -> Result<(&str, Vec<Arg<'_>>), String> {
    let address = string(&mut bytes)?;
    if bytes.is_empty() {
        return Ok((address, Vec::new()));
    }
    let types = string(&mut bytes)?
        .strip_prefix(',')
        .ok_or_else(|| format!("{address}: no type tags"))?;
    let mut args = Vec::with_capacity(types.len());
    for kind in types.chars() {
        let number = match kind {
            'i' => i32::from_be_bytes(take(&mut bytes)?) as f64,
            'f' => f32::from_be_bytes(take(&mut bytes)?) as f64,
            'h' => i64::from_be_bytes(take(&mut bytes)?) as f64,
            'd' => f64::from_be_bytes(take(&mut bytes)?),
            'T' => 1.0,
            'F' => 0.0,
            's' | 'S' => {
                args.push(Arg::Text(string(&mut bytes)?));
                continue;
            }
            _ => return Err(format!("{address}: arguments of type {kind} are not understood")),
        };
        if !number.is_finite() {
            return Err(format!("{address}: {number} is not a value"));
        }
        args.push(Arg::Number(number));
    }
    Ok((address, args))
}

#[cfg(test)]
#[path = "../tests/osc_wire/mod.rs"]
mod wire;

#[cfg(test)]
mod tests {
    use super::wire::{bundle, message as packet, Value::*};
    use super::*;
    use crate::voice_manager::LIVE_CARDS;

    const RATE: f32 = 48_000.0;

    struct Rig {
        vm: VoiceManager,
        player: Player,
        reader: Reader,
        /// The link's clock, stepped by hand.
        now: f64,
    }

    impl Rig {
        fn new() -> Self {
            let mut vm = VoiceManager::new(RATE, LIVE_CARDS);
            let (player, reader) = link(&mut vm);
            Rig { vm, player, reader, now: 0.0 }
        }

        /// A packet that arrives now, with the wall clock at 1000 s.
        fn send(&mut self, bytes: &[u8]) {
            let arrival = Arrival { now: self.now, unix: 1000.0 };
            self.reader.receive(bytes, arrival);
        }

        /// Render `frames` as one callback; the left side.
        fn block(&mut self, frames: usize) -> Vec<f32> {
            self.reader.forward(self.now);
            self.player.start_block_at(self.now);
            self.now += frames as f64 / RATE as f64;
            (0..frames)
                .map(|_| {
                    self.player.step(&mut self.vm);
                    self.vm.render_next().0
                })
                .collect()
        }

        fn held(&self) -> Vec<(u16, u8)> {
            let mut held: Vec<_> = self
                .vm
                .voices
                .iter()
                .filter(|v| v.is_held())
                .map(|v| (v.channel(), v.note.unwrap()))
                .collect();
            held.sort();
            held
        }
    }

    fn tag(unix: f64) -> u64 {
        ((unix + NTP_TO_UNIX) * 2f64.powi(32)) as u64
    }

    #[test]
    fn a_voice_lives_from_on_to_off_and_no_other_key_ends_it() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/on", &[I(7), F(60.25), F(0.9)]));
        rig.send(&packet("/patina/on", &[I(8), S("A4"), F(0.9)]));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [60, 69]);
        // The same key on the panel or a MIDI keyboard is another voice
        rig.vm.note_on(60, 0.5);
        rig.vm.note_off(60);
        assert_eq!(rig.held().len(), 2);
        rig.send(&packet("/patina/off", &[I(7)]));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [69]);
        // Velocity 0 is an off too
        rig.send(&packet("/patina/on", &[I(8), I(69), I(0)]));
        rig.block(64);
        assert!(rig.held().is_empty());
    }

    #[test]
    fn one_voice_moves_and_the_other_stays() {
        let mut rig = Rig::new();
        for id in [1, 2] {
            rig.send(&packet("/patina/on", &[I(id), I(60), F(0.8), S("cutoff"), F(900.0)]));
        }
        rig.block(64);
        rig.send(&packet(
            "/patina/set",
            &[I(1), S("note"), F(63.5), S("cutoff"), F(4000.0), S("pan"), F(-1.0)],
        ));
        rig.block(64);
        let target = |rig: &Rig, id: i64| {
            let channel = rig.player.channel(rig.player.find(id).unwrap());
            let voice = rig.vm.voices.iter().find(|v| v.channel() == channel).unwrap();
            voice.pitch_shift_target_for_test()
        };
        assert!((target(&rig, 1) - (3.5f32 / 12.0).exp2()).abs() < 1e-5);
        assert_eq!(target(&rig, 2), 1.0);
        // "hz" is the same knob
        rig.send(&packet("/patina/set", &[I(2), S("hz"), F(440.0)]));
        rig.block(64);
        assert!((target(&rig, 2) - (9.0f32 / 12.0).exp2()).abs() < 1e-4);
    }

    /// The app opens without a sound output, and one with another sample rate
    /// turns up later.
    #[test]
    fn a_new_engine_takes_over_at_its_own_rate() {
        let mut rig = Rig::new();
        let cutoff = |hz| packet("/patina/param", &[S("cutoff"), F(hz)]);
        rig.send(&packet("/patina/on", &[I(7), F(60.0), F(0.9)]));
        rig.send(&cutoff(500.0));
        // one step a second: nothing is heard, the panel moves
        rig.reader.forward(rig.now);
        rig.player.start_block_at(rig.now);
        rig.player.step(&mut rig.vm);
        assert_eq!(rig.vm.params.cutoff, 500.0);

        const NEW_RATE: f32 = 44_100.0;
        rig.now += 1.0;
        rig.vm = VoiceManager::new(NEW_RATE, 10);
        rig.player.move_to(&mut rig.vm);
        rig.send(&packet("/patina/play", &[I(64), F(0.8), F(0.01)]));
        rig.reader.forward(rig.now);
        rig.player.start_block_at(rig.now);
        let heard: Vec<bool> = (0..900)
            .map(|_| {
                rig.player.step(&mut rig.vm);
                rig.vm.render_next();
                assert!(!rig.held().iter().any(|h| h.1 == 60), "a note from the silence");
                !rig.held().is_empty()
            })
            .collect();
        let long = heard.iter().filter(|h| **h).count();
        assert_eq!(long, 441, "10 ms at the new rate");
    }

    /// Headphones pulled out while a score plays, others found three seconds
    /// later, and almost another until they ask for sound. What began and ended
    /// meanwhile is over, and what goes on longer plays its rest.
    #[test]
    fn a_gap_without_sound_piles_nothing_up() {
        let mut rig = Rig::new();
        rig.block(480);
        for i in 0..38 {
            let note = packet("/patina/play", &[I(40 + i), F(0.8), F(0.05)]);
            rig.send(&bundle(tag(1000.0 + 0.1 * i as f64), &[note]));
        }
        rig.send(&bundle(tag(1001.5), &[packet("/patina/play", &[I(90), F(0.8), F(3.0)])]));
        for _ in 0..3 {
            rig.now += 1.0;
            rig.reader.forward(rig.now);
            rig.player.pass_until(rig.now, &mut rig.vm);
        }
        rig.now += 0.8;
        rig.reader.forward(rig.now);
        // (the first block of the new output)
        rig.player.pass_until(rig.now, &mut rig.vm);
        rig.block(480);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [90]);
        let rest = (0..100).filter(|_| {
            rig.block(480);
            !rig.held().is_empty()
        });
        let rest = rest.count();
        assert!((68..=70).contains(&rest), "0.7 s were left, it took {rest} hundredths more");
    }

    /// Nothing of a note or a drum hit that is over is heard afterwards.
    #[test]
    fn a_gap_without_sound_leaves_silence() {
        let loudest = |what: &[u8], gap: bool| {
            let mut rig = Rig::new();
            rig.block(480);
            rig.send(what);
            if gap {
                rig.now += 1.0;
                rig.reader.forward(rig.now);
                rig.player.pass_until(rig.now, &mut rig.vm);
            }
            rig.block(4800).iter().fold(0.0f32, |top, s| top.max(s.abs()))
        };
        for what in [
            packet("/patina/play", &[I(60), F(0.9), F(0.05)]),
            packet("/patina/drum", &[S("SD"), F(0.9)]),
        ] {
            let (after, usual) = (loudest(&what, true), loudest(&what, false));
            assert!(after < 1e-3 && usual > 1e-2, "{after} after a gap, {usual} without");
        }
    }

    /// The same for an app that opened without an output: from the moment the
    /// first one is found, a new engine waits for its first block.
    #[test]
    fn a_new_engine_that_waits_piles_nothing_up() {
        let mut rig = Rig::new();
        rig.now = 5.0;
        rig.player.move_to_at(rig.now, &mut rig.vm);
        rig.send(&packet("/patina/play", &[I(60), F(0.8), F(0.05)]));
        rig.now += 2.0;
        rig.reader.forward(rig.now);
        rig.player.pass_until(rig.now, &mut rig.vm);
        assert!(rig.held().is_empty(), "a note from before the first block");
        rig.send(&packet("/patina/play", &[I(62), F(0.8), F(0.05)]));
        rig.block(480);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [62]);
    }

    #[test]
    fn a_time_tag_lands_on_its_sample() {
        let mut rig = Rig::new();
        rig.block(480);
        // 25 ms after its arrival, in the third block from here, for 10 ms
        let note = packet("/patina/play", &[I(60), F(0.8), F(0.01)]);
        rig.send(&bundle(tag(1000.025), &[note]));
        rig.player.start_block_at(rig.now);
        let mut heard = Vec::new();
        for frame in 0..2400 {
            rig.player.step(&mut rig.vm);
            heard.push(!rig.held().is_empty());
            rig.vm.render_next();
            if frame % 480 == 479 {
                rig.now += 0.01;
                rig.player.start_block_at(rig.now);
            }
        }
        let on = heard.iter().position(|&h| h).expect("the note played");
        let off = on + heard[on..].iter().position(|&h| !h).expect("the note ended");
        assert!((1199..=1201).contains(&on), "due on sample 1200, came on {on}");
        assert_eq!(off - on, 480);
    }

    /// The clock's offset moves at every block, so the parts of a note that
    /// arrive on both sides of one must not be timed apart. (page-turner's)
    #[test]
    fn a_block_between_the_halves_of_a_note_does_not_lose_it() {
        let mut rig = Rig::new();
        rig.block(480);
        let (at, id) = (rig.now + 0.05, 1);
        let pitch = Pitch::new(60.0).unwrap();
        rig.reader.send(at, Action::Claim { id, sung: false });
        rig.block(480);
        let strike = Action::Strike { id, pitch, velocity: 0.8, seconds: f64::INFINITY };
        rig.reader.send(at, strike);
        rig.now += 0.005; // the next callback comes 5 ms late
        for _ in 0..8 {
            rig.block(480);
        }
        assert_eq!(rig.held().len(), 1);
    }

    #[test]
    fn a_note_ends_after_it_begins_across_a_stall() {
        let mut rig = Rig::new();
        rig.block(480);
        rig.send(&bundle(tag(1000.05), &[packet("/patina/on", &[I(1), I(60)])]));
        rig.block(480);
        rig.now += 0.3; // the device drops out, and the clocks are matched anew
        let ago = -0.3 + 0.05 + 0.02;
        rig.send(&bundle(tag(1000.0 + ago), &[packet("/patina/off", &[I(1)])]));
        for _ in 0..20 {
            rig.block(480);
        }
        assert!(rig.held().is_empty(), "the off overtook its on");
    }

    #[test]
    fn late_and_untagged_messages_keep_their_order() {
        let mut rig = Rig::new();
        rig.send(&bundle(tag(990.0), &[packet("/patina/on", &[I(1), I(60)])]));
        rig.send(&bundle(1, &[packet("/patina/off", &[I(1)])]));
        rig.send(&packet("/patina/on", &[I(1), I(62)]));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [62]);
    }

    #[test]
    fn more_voices_than_cards_still_answer_to_their_ids() {
        let mut rig = Rig::new();
        let (cards, ids) = (LIVE_CARDS as i32, 2 * LIVE_CARDS as i32);
        for id in 0..ids {
            rig.send(&packet("/patina/on", &[I(id), I(40 + id)]));
            rig.block(64);
        }
        assert_eq!(rig.held().len(), LIVE_CARDS);
        // The newest sound, one a card; each stops at its own off
        for id in ids - cards..ids {
            rig.send(&packet("/patina/off", &[I(id)]));
        }
        rig.block(64);
        assert!(rig.held().is_empty());
    }

    #[test]
    fn a_singer_sings_slides_and_stops() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/param", &[S("vox_dry"), F(0.9)]));
        rig.send(&packet("/patina/sing", &[I(1), S("L-AA1"), S("A2"), F(0.9)]));
        let sung = rig.block(24_000);
        assert!(sung.iter().any(|s| s.abs() > 1e-3), "the voice is silent");
        assert_eq!(rig.held(), [(VOX_CHANNEL, 45)]);
        rig.send(&packet("/patina/set", &[I(1), S("note"), S("C3")]));
        rig.send(&packet("/patina/off", &[I(1)]));
        rig.block(480);
        assert!(rig.held().is_empty());
        // Without ids, for a length of its own
        rig.send(&packet("/patina/say", &[S("HH-AH-L-OW1."), I(48), F(0.9), F(0.25)]));
        rig.block(480);
        assert_eq!(rig.held(), [(VOX_CHANNEL, 48)]);
        rig.block(12_000);
        assert!(rig.held().is_empty());
    }

    /// The first word anybody sends, after a silence, with no song and no
    /// control touched. (A voice box that rests until it speaks must wake.)
    #[test]
    fn say_sounds_without_a_song() {
        let peak = |x: Vec<f32>| x.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        let mut rig = Rig::new();
        assert!(peak(rig.block(48_000)) < 1e-3, "not silent before");
        rig.send(&packet("/patina/say", &[S("P-AH-T-IY1-N-AH."), S("A2"), F(0.9), F(0.8)]));
        assert!(peak(rig.block(24_000)) > 1e-2, "nothing was said");
    }

    /// A sung voice is the player's, so the player's pedal holds it, unless
    /// the voice box belongs to a song that sings.
    #[test]
    fn the_players_pedal_holds_a_sung_voice() {
        for (song_sings, held) in [(false, vec![(VOX_CHANNEL, 45)]), (true, vec![])] {
            let mut rig = Rig::new();
            rig.vm.set_song_sings(song_sings);
            rig.vm.set_sustain_pedal(true);
            rig.send(&packet("/patina/sing", &[I(1), S("AA1"), S("A2")]));
            rig.block(4_800);
            assert_eq!(rig.held(), [(VOX_CHANNEL, 45)]);
            rig.send(&packet("/patina/off", &[I(1)]));
            rig.block(480);
            assert_eq!(rig.held(), held, "the song sings: {song_sings}");
            rig.vm.set_sustain_pedal(false);
            assert!(rig.held().is_empty());
        }
    }

    #[test]
    fn a_syllable_begins_on_its_own_pitch_after_a_slide() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/sing", &[I(1), S("AA1"), S("A2")]));
        rig.block(480);
        rig.send(&packet("/patina/set", &[I(1), S("note"), S("A3")]));
        rig.send(&packet("/patina/off", &[I(1)]));
        rig.block(480);
        assert!((rig.vm.vox.pitch_target_for_test() - 220.0).abs() < 1.0);
        // The M starts ahead of the beat, where no note is held yet
        let next = packet("/patina/sing", &[I(2), S("M-AA1"), S("A2")]);
        rig.send(&bundle(tag(1000.2), &[next]));
        for _ in 0..39 {
            rig.block(240);
        }
        assert!(rig.held().is_empty(), "the beat is still 5 ms away");
        assert!((rig.vm.vox.pitch_target_for_test() - 110.0).abs() < 1.0);
    }

    #[test]
    fn the_panels_transpose_keeps_a_voices_slide() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.send(&packet("/patina/set", &[I(1), S("note"), I(64)]));
        rig.send(&packet("/patina/param/pitch_shift", &[F(-12.0)]));
        rig.block(64);
        let voice = rig.vm.voices.iter().find(|v| v.is_held()).unwrap();
        assert!((voice.pitch_shift_target_for_test() - (-8.0f32 / 12.0).exp2()).abs() < 1e-5);
    }

    #[test]
    fn drums_params_and_panic() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/drum", &[S("kick"), F(1.0)]));
        rig.send(&packet("/patina/param/cutoff", &[F(1234.0)]));
        rig.send(&packet("/patina/param", &[S("resonance"), F(9.0), S("mod_wheel"), F(0.5)]));
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.block(64);
        assert!(rig.vm.drums.activity().iter().any(|&a| a > 0.0));
        assert_eq!(rig.vm.params.cutoff, 1234.0);
        // Out of range is clamped, as everywhere
        assert_eq!(rig.vm.params.resonance, Param::Resonance.clamp(9.0));
        assert_eq!(rig.reader.complaints, 0);
        // Under the pedal, and with a key of the panel's down too
        rig.vm.set_sustain_pedal(true);
        rig.vm.note_on(64, 0.8);
        rig.send(&packet("/patina/panic", &[]));
        rig.block(64);
        assert!(rig.held().is_empty());
    }

    #[test]
    fn velocities_are_fractions_or_midi() {
        let read = |v| Args(&[Arg::Number(v)]).velocity().unwrap();
        // (a pattern's accent just over 1 is still loud)
        assert_eq!([0.0, 0.5, 1.1, 127.0, 400.0].map(read), [0.0, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(read(64.0), (64.0f64 / 127.0) as f32);
        assert_eq!(Args(&[]).velocity().unwrap(), DEFAULT_VELOCITY as f32);
    }

    #[test]
    fn nonsense_is_refused_and_nothing_sounds() {
        let good = packet("/patina/on", &[I(1), F(60.0), F(0.8), S("cutoff"), F(900.0)]);
        let mut bad: Vec<Vec<u8>> = (0..good.len()).map(|n| good[..n].to_vec()).collect();
        // (cut after its address, a message is whole but says too little)
        bad.extend([
            packet("/dirt/play", &[I(1)]),
            packet("/patina/sneeze", &[]),
            packet("/patina/on", &[I(1), F(f32::NAN)]),
            packet("/patina/on", &[I(1), I(200)]),
            packet("/patina/on", &[I(1), S("H9")]),
            packet("/patina/on", &[I(1), S("A2147483647")]),
            packet("/patina/on", &[I(1), I(60), F(0.8), S("cutoff")]),
            packet("/patina/on", &[I(1), I(60), F(0.8), S("reverb_wet"), F(0.5)]),
            packet("/patina/play", &[I(60), F(0.8), F(-1.0)]),
            packet("/patina/say", &[S("QQ"), I(60), F(0.8), F(1.0)]),
            packet("/patina/say", &[S("S:100000000-AA1"), I(60), F(0.8), F(1.0)]),
            packet("/patina/param/gran_mix", &[F(1.0)]),
            bundle(tag(1000.0 + 86_400.0), &[good.clone()]),
            b"#bundle\0".to_vec(),
            [&b"#bundle\0\0\0\0\0\0\0\0\x01"[..], &[0xff; 4][..], &good[..]].concat(),
            vec![0xff; 512],
        ]);
        let mut rig = Rig::new();
        for bytes in &bad {
            let before = rig.reader.complaints;
            rig.send(bytes);
            assert!(rig.reader.complaints > before, "accepted {bytes:?}");
        }
        rig.block(64);
        assert!(rig.held().is_empty());
        // Nested past reason, and one good message after all that
        let mut deep = good.clone();
        for _ in 0..200 {
            deep = bundle(1, &[deep]);
        }
        rig.send(&deep);
        rig.block(64);
        assert!(rig.held().is_empty());
        rig.send(&good);
        rig.block(64);
        assert_eq!(rig.held().len(), 1);
    }

    #[test]
    fn a_flood_is_dropped_not_kept() {
        let mut rig = Rig::new();
        for _ in 0..3 * LATER {
            rig.send(&packet("/patina/drum", &[S("CH"), F(0.1)]));
        }
        assert!(rig.reader.complaints > 0);
        assert!(rig.reader.later.len() <= 2 * LATER);
        for _ in 0..2 * LATER / QUEUE + 1 {
            rig.block(64);
        }
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.block(64);
        assert_eq!(rig.held().len(), 1);
    }

    // ---- what a rude sender does (bug-badger's) ----

    /// The loudest sample after `seconds` more.
    fn left_after(rig: &mut Rig, seconds: f32) -> f32 {
        for _ in 0..(seconds * RATE) as usize / 480 {
            rig.block(480);
        }
        rig.block(4800).iter().fold(0.0, |peak, x| peak.max(x.abs()))
    }

    /// Scripts begin with a panic. What they send after it still plays.
    #[test]
    fn a_panic_leaves_what_came_after_it() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.send(&packet("/patina/panic", &[]));
        rig.send(&packet("/patina/on", &[I(2), I(64)]));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [64]);
        // and within one bundle
        let next = [packet("/patina/panic", &[]), packet("/patina/on", &[I(3), I(67)])];
        rig.send(&bundle(1, &next));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [67]);
    }

    /// A panic between a sung note's early consonant and its beat drops the
    /// note, so nothing is left to end the syllable.
    #[test]
    fn a_panic_stops_a_syllable_that_began_early() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/param/vox_dry", &[F(0.9)]));
        let sing = packet("/patina/sing", &[I(1), S("M:150-AA1"), S("A2"), F(0.9)]);
        rig.send(&bundle(tag(1000.2), &[sing]));
        for _ in 0..12 {
            rig.block(480); // to 120 ms: the M has begun, its note has not
        }
        assert!(rig.held().is_empty());
        rig.send(&packet("/patina/panic", &[]));
        let left = left_after(&mut rig, 5.0);
        assert!(left < 1e-3, "still singing after a panic: {left}");
    }

    /// A consonant with a length of its own outlasts its note, but not a panic.
    #[test]
    fn a_panic_stops_a_long_consonant() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/param/vox_dry", &[F(0.9)]));
        rig.send(&packet("/patina/say", &[S("S:9000-AA1"), S("A2"), F(0.9), F(0.2)]));
        assert!(left_after(&mut rig, 0.5) > 1e-3, "the S is silent");
        rig.send(&packet("/patina/panic", &[]));
        let left = left_after(&mut rig, 5.0);
        assert!(left < 1e-3, "still hissing after a panic: {left}");
    }

    /// A syllable's consonants lead its beat, and still come after the panic
    /// that was sent before it: alone, and in a bundle for later.
    #[test]
    fn a_syllable_sent_after_a_panic_is_sung() {
        let sing = packet("/patina/sing", &[I(1), S("M:150-AA1"), S("A2"), F(0.9)]);
        for time in [1, tag(1000.3)] {
            let mut rig = Rig::new();
            rig.send(&packet("/patina/param/vox_dry", &[F(0.9)]));
            rig.send(&bundle(time, &[packet("/patina/panic", &[]), sing.clone()]));
            assert!(left_after(&mut rig, 1.0) > 1e-3, "the panic took the syllable");
        }
    }

    #[test]
    fn a_complaint_cannot_steer_the_terminal() {
        assert_eq!(printable("\x1b[2J'\u{e9}'\n\u{9b}m"), "?[2J'\u{e9}'??m");
        assert_eq!(printable(&"a".repeat(60_000)).len(), 300);
    }

    /// A score sent a minute ahead fills the queue. Live playing, an `off` and
    /// a panic must still get through.
    #[test]
    fn a_score_sent_ahead_does_not_block_live_playing() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.block(64);
        for _ in 0..6 {
            let notes: Vec<_> =
                (0..100).map(|_| packet("/patina/play", &[I(72), F(0.5), F(0.1)])).collect();
            rig.send(&bundle(tag(1050.0), &notes));
            rig.block(64);
        }
        rig.send(&packet("/patina/off", &[I(1)]));
        rig.send(&packet("/patina/on", &[I(2), I(64)]));
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [64]);
        rig.send(&packet("/patina/panic", &[]));
        rig.block(64);
        assert!(rig.held().is_empty(), "a panic waits behind the score");
    }

    /// Drum hits 50 s ahead, until `room` more actions would fill the waiting list.
    fn nearly_full(room: usize) -> Rig {
        let mut rig = Rig::new();
        let hit = bundle(tag(1050.0), &[packet("/patina/drum", &[S("CH"), F(0.1)])]);
        while rig.reader.later.len() < LATER - room {
            rig.send(&hit);
        }
        rig
    }

    /// A long score that ends with a panic is played up to that panic.
    #[test]
    fn a_panic_at_the_end_of_a_full_score_leaves_the_score() {
        let mut rig = nearly_full(2);
        rig.send(&bundle(tag(1000.2), &[packet("/patina/on", &[I(1), I(60)])]));
        rig.send(&bundle(tag(1055.0), &[packet("/patina/panic", &[])]));
        left_after(&mut rig, 0.3);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [60]);
    }

    /// The last note that fits has room for its off.
    #[test]
    fn a_full_list_still_takes_an_off() {
        let mut rig = nearly_full(2);
        rig.send(&bundle(tag(1000.2), &[packet("/patina/on", &[I(1), I(60)])]));
        rig.send(&bundle(tag(1000.4), &[packet("/patina/off", &[I(1)])]));
        left_after(&mut rig, 0.6);
        assert!(rig.held().is_empty(), "the off was refused, and the note hangs");
    }

    /// A message is taken whole or not at all: no syllable without its note.
    #[test]
    fn half_a_message_does_not_get_in() {
        let mut rig = nearly_full(0);
        rig.send(&packet("/patina/param/vox_dry", &[F(0.9)]));
        let hiss = [S("S:9000-IY"), S("A2"), F(0.8), F(0.1)];
        rig.send(&bundle(tag(1000.3), &[packet("/patina/say", &hiss)]));
        let left = left_after(&mut rig, 0.5);
        assert!(left < 1e-3, "a syllable began without its note: {left}");
        // nor when only its last word makes no sense
        let mut rig = Rig::new();
        rig.send(&packet("/patina/param/vox_dry", &[F(0.9)]));
        let typo = [S("S:9000-IY"), S("A2"), F(0.8), F(0.1), S("cutof"), F(900.0)];
        rig.send(&packet("/patina/say", &typo));
        let left = left_after(&mut rig, 0.5);
        assert!(left < 1e-3, "a syllable began before its message was read: {left}");
    }

    /// A sender whose clock is a second behind, with only its offs tagged: both
    /// messages are due at once, in the order they came.
    #[test]
    fn a_late_tag_does_not_overtake_what_came_before_it() {
        let mut rig = Rig::new();
        rig.send(&packet("/patina/on", &[I(1), I(60)]));
        rig.send(&bundle(tag(999.0), &[packet("/patina/off", &[I(1)])]));
        rig.block(64);
        assert!(rig.held().is_empty(), "the off overtook its on");
    }

    /// An id used again and again while it rings leaves one voice, and one off
    /// ends it.
    #[test]
    fn an_id_reused_while_it_rings_leaves_nothing_behind() {
        let mut rig = Rig::new();
        for note in 40..70 {
            rig.send(&packet("/patina/on", &[I(7), I(note)]));
            if note % 3 == 0 {
                rig.block(64);
            }
        }
        rig.block(64);
        assert_eq!(rig.held().iter().map(|h| h.1).collect::<Vec<_>>(), [69]);
        rig.send(&packet("/patina/off", &[I(7)]));
        rig.send(&packet("/patina/off", &[I(7)]));
        rig.block(64);
        assert!(rig.held().is_empty());
    }

    #[test]
    fn a_packet_crosses_a_real_socket() {
        let mut vm = VoiceManager::new(RATE, 10);
        let (mut player, reader) = link(&mut vm);
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        std::thread::spawn(move || serve(socket, reader));
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender
            .send_to(&packet("/patina/on", &[I(1), I(60), F(0.8)]), address)
            .unwrap();
        for _ in 0..500 {
            player.start_block();
            for _ in 0..64 {
                player.step(&mut vm);
                vm.render_next();
            }
            if vm.voices.iter().any(|v| v.is_held()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the note never arrived");
    }
}

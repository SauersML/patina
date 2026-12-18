// src/midi_handler.rs
//
// Hardware and virtual MIDI input for the standalone app. Every MIDI input
// port the OS knows about is opened and its messages drive the VoiceManager
// directly from the MIDI thread — the same thread-safety contract the audio
// callback already relies on (parking_lot::Mutex around the VoiceManager).
//
// Ports are re-scanned on a slow tick from the UI thread so a keyboard plugged
// in after launch starts playing without a restart, and a keyboard pulled
// mid-chord has its notes released instead of ringing forever.
//
// The handler cannot be built without a VoiceManager, and it connects to
// everything it can see. A system whose MIDI service doesn't answer is one
// where it sees nothing yet: Patina opens without it.

use midir::{Ignore, InitError, MidiInput, MidiInputConnection};
use midly::{live::LiveEvent, MidiMessage};
use parking_lot::Mutex;
use std::error::Error;
use std::sync::Arc;

use crate::midi_file::Wheel;
use crate::voice_manager::VoiceManager;

/// What each keyboard's pitch wheel asks of the sound, semitones, the last one
/// to move at the end. The player has one bend, and it is that one's. (Only the
/// keyboards': a bend sent over OSC sets the same one and is not in here.)
type Bends = Arc<Mutex<Vec<(usize, f32)>>>;

struct PortState {
    keys: [bool; 128],
    pedal_down: bool,
    /// The pitch wheel of each channel, and how far it bends.
    wheels: [Wheel; 16],
    /// Which of the `bends` is this keyboard's.
    id: usize,
    bends: Bends,
}

impl PortState {
    fn new(id: usize, bends: Bends) -> Self {
        Self {
            keys: [false; 128],
            pedal_down: false,
            wheels: [Wheel::default(); 16],
            id,
            bends,
        }
    }

    /// The wheel of `channel` has moved, or bends farther now: the new bend.
    fn turned(&self, channel: usize) -> f32 {
        let bend = self.wheels[channel].semitones();
        let mut bends = self.bends.lock();
        bends.retain(|other| other.0 != self.id);
        bends.push((self.id, bend));
        bend
    }

    /// This keyboard lets go of its bend. If the sound was bent by it, the new
    /// bend: that of a wheel still up on another keyboard, or none.
    fn let_go(&self) -> Option<f32> {
        let mut bends = self.bends.lock();
        let heard = bends.last().is_some_and(|last| last.0 == self.id && last.1 != 0.0);
        bends.retain(|other| other.0 != self.id);
        let up = bends.iter().rev().map(|other| other.1).find(|&bend| bend != 0.0);
        heard.then_some(up.unwrap_or(0.0))
    }
}

impl Default for PortState {
    fn default() -> Self {
        Self::new(0, Bends::default())
    }
}

/// A live connection keyed by the backend's port identity. Two keyboards
/// with the same display name are still independent connections.
struct OpenPort {
    name: String,
    port: midir::MidiInputPort,
    // Dropping the connection closes the port.
    _connection: MidiInputConnection<()>,
    /// Key and pedal state needed to release this input on unplug.
    state: Arc<Mutex<PortState>>,
}

/// Opens every MIDI input port and routes its messages into the synth.
pub struct MidiHandler {
    voice_manager: Arc<Mutex<VoiceManager>>,
    /// One long-lived client used only to enumerate ports on each re-scan.
    /// None while the system's MIDI service doesn't answer.
    scanner: Option<MidiInput>,
    start: fn() -> Result<MidiInput, InitError>,
    /// Re-scans without a client so far.
    missed: u32,
    ports: Vec<OpenPort>,
    bends: Bends,
    /// Ports opened so far: each has its own number.
    opened: usize,
}

impl MidiHandler {
    /// Builds the handler and connects to every MIDI input currently present.
    ///
    /// A port that refuses to open is logged and skipped so one bad device
    /// never takes the keyboard with it, and without the OS MIDI system the
    /// window's own keys still play.
    pub fn new(voice_manager: Arc<Mutex<VoiceManager>>) -> Self {
        Self::with(voice_manager, || MidiInput::new("patina_midi_scan"))
    }

    fn with(
        voice_manager: Arc<Mutex<VoiceManager>>,
        start: fn() -> Result<MidiInput, InitError>,
    ) -> Self {
        let mut handler = Self {
            voice_manager,
            scanner: None,
            start,
            missed: 0,
            ports: Vec::new(),
            // (room enough that a wheel never asks for memory while it holds the engine)
            bends: Arc::new(Mutex::new(Vec::with_capacity(64))),
            opened: 0,
        };
        handler.refresh();
        if handler.scanner.is_none() {
            eprintln!("No MIDI: the system's MIDI service does not answer. Patina plays without it and will ask again.");
        } else if handler.ports.is_empty() {
            println!("No MIDI input devices found — plug a keyboard in and it will connect.");
        }
        handler
    }

    /// The system's MIDI service has been asked twice and doesn't answer. (Once
    /// may only mean that it is slow; no keyboard plugged in is not this.)
    pub fn missing(&self) -> bool {
        self.scanner.is_none() && self.missed >= 2
    }

    /// Re-scans the MIDI inputs: opens ports that appeared, closes ports that
    /// vanished (releasing any notes they were holding), leaves the rest alone.
    /// Cheap enough to call every second from the UI thread.
    pub fn refresh(&mut self) {
        if self.scanner.is_none() {
            // The first scan asks, then the 2nd, 4th, 8th ...: a service that
            // is only slow is there soon, one that is missing costs nothing
            self.missed += 1;
            if self.missed.is_power_of_two() {
                self.scanner = (self.start)().ok();
            }
        }
        let Some(scanner) = &self.scanner else {
            return;
        };
        let present = scanner.ports();

        // Close what disappeared, and let go of its notes.
        let mut i = 0;
        while i < self.ports.len() {
            if present.contains(&self.ports[i].port) {
                i += 1;
                continue;
            }
            let gone = self.ports.remove(i);
            // Close first, so no callback can start a note after we release it.
            drop(gone._connection);
            unplug(&self.voice_manager, &gone.state);
            println!("MIDI input removed: {}", gone.name);
        }

        // Open what appeared.
        for port in present {
            if self.ports.iter().any(|open| open.port == port) {
                continue;
            }
            let name = match scanner.port_name(&port) {
                Ok(name) => name,
                Err(e) => {
                    eprintln!("Could not read MIDI input name: {e}");
                    continue;
                }
            };
            self.opened += 1;
            match self.open(&name, &port) {
                Ok(open) => {
                    println!("Connected to MIDI input: {}", name);
                    self.ports.push(open);
                }
                Err(e) => eprintln!("Could not open MIDI input '{}': {}", name, e),
            }
        }
    }

    fn open(&self, name: &str, port: &midir::MidiInputPort) -> Result<OpenPort, Box<dyn Error>> {
        let mut midi_in = MidiInput::new("patina_midi_input")?;
        midi_in.ignore(Ignore::None);
        let vm = Arc::clone(&self.voice_manager);
        let state = Arc::new(Mutex::new(PortState::new(self.opened, Arc::clone(&self.bends))));
        let state_in_callback = Arc::clone(&state);
        let connection = midi_in.connect(
            port,
            "patina",
            move |_timestamp, message, _| handle_message(&vm, &state_in_callback, message),
            (),
        )?;
        Ok(OpenPort {
            name: name.to_string(),
            port: port.clone(),
            _connection: connection,
            state,
        })
    }
}

/// A keyboard is gone, and what it held and bent goes with it.
fn unplug(vm: &Mutex<VoiceManager>, gone: &Mutex<PortState>) {
    let (mut vm, mut gone) = (vm.lock(), gone.lock());
    if let Some(bend) = gone.let_go() {
        vm.set_pitch_bend(bend);
    }
    release_port(&mut vm, &mut gone);
}

/// Disconnect is also the last pedal-up event for that input. Keys already
/// released under sustain are absent from the key table but still sound.
fn release_port(vm: &mut VoiceManager, state: &mut PortState) {
    if state.pedal_down {
        vm.set_sustain_pedal(false);
    }
    for (note, down) in state.keys.iter().copied().enumerate() {
        if down {
            vm.note_off(note as u8);
        }
    }
    state.keys = [false; 128];
    state.pedal_down = false;
}

/// One raw MIDI message from any port, applied to the synth.
fn handle_message(vm: &Arc<Mutex<VoiceManager>>, state: &Arc<Mutex<PortState>>, message: &[u8]) {
    let Ok(LiveEvent::Midi { channel, message }) = LiveEvent::parse(message) else {
        return;
    };
    let channel = channel.as_int() as usize;
    // GM convention: channel 10 (0-indexed 9) is the drum channel — those
    // notes hit the live 909 board's (board 0's) trigger inputs instead of
    // the keyboard voices.
    let drums = channel == 9;
    match message {
        MidiMessage::NoteOn { key, vel } => {
            let note = key.as_int();
            let velocity = vel.as_int();
            // MIDI spec: Note On with velocity 0 is a Note Off.
            if velocity == 0 {
                if !drums {
                    state.lock().keys[note as usize] = false;
                    vm.lock().note_off(note);
                }
                return;
            }
            let velocity = velocity as f32 / 127.0;
            if drums {
                vm.lock()
                    .note_on_channel(note, velocity, crate::drums::DRUM_CHANNEL);
            } else {
                state.lock().keys[note as usize] = true;
                vm.lock().note_on(note, velocity);
            }
        }
        MidiMessage::NoteOff { key, .. } => {
            // Drum voices are one-shots; the 909 trigger has no falling edge.
            if !drums {
                let note = key.as_int();
                state.lock().keys[note as usize] = false;
                vm.lock().note_off(note);
            }
        }
        // Pitch wheel: midly gives -1..1, and the keyboard may have said how
        // far that is (2 semitones if it has not).
        MidiMessage::PitchBend { bend } => {
            // (the engine first, so that two keyboards can't get between)
            let (mut vm, mut state) = (vm.lock(), state.lock());
            state.wheels[channel].at = bend.as_f32();
            vm.set_pitch_bend(state.turned(channel));
        }
        MidiMessage::Controller { controller, value } => {
            // All sound off, all notes off
            if matches!(controller.as_int(), 120 | 123) {
                {
                    // (how far the wheels bend is no note: it stays)
                    let mut state = state.lock();
                    state.keys = [false; 128];
                    state.pedal_down = false;
                }
                let mut vm = vm.lock();
                match controller.as_int() {
                    120 => vm.panic(),
                    _ => vm.all_notes_off(),
                }
                return;
            }
            // Reset all controllers, as in a host: the player's wheels and
            // pedal. A song that is playing keeps its own, and a wheel that is
            // still up on another keyboard bends on.
            if controller.as_int() == 121 {
                let (mut vm, mut state) = (vm.lock(), state.lock());
                state.wheels[channel].reset();
                state.pedal_down = false;
                vm.set_mod_wheel(0.0);
                vm.set_sustain_pedal(false);
                if let Some(bend) = state.let_go() {
                    vm.set_pitch_bend(bend);
                }
                return;
            }
            let range = state.lock().wheels[channel].control(controller.as_int(), value.as_int());
            if range {
                // (a wheel that is up follows its new range at once)
                let (mut vm, state) = (vm.lock(), state.lock());
                if state.wheels[channel].at != 0.0 {
                    vm.set_pitch_bend(state.turned(channel));
                }
                return;
            }
            if controller.as_int() == 64 {
                state.lock().pedal_down = value.as_int() >= 64;
            }
            // The full chart lives in Param::from_cc — every automatable
            // parameter answers to a controller, scaled like its knob.
            if let Some(param) = crate::song::Param::from_cc(controller.as_int()) {
                let t = value.as_int() as f32 / 127.0;
                vm.lock().set(param, param.midi_value(t));
            }
        }
        // On the drum channel a program picks a kit (GM), and there is only
        // the 909: the keyboard's sound is not meant.
        MidiMessage::ProgramChange { .. } if drums => {}
        // Program change flips the whole instrument to a factory patch,
        // keyboard register included, as a click on the panel does.
        MidiMessage::ProgramChange { program } => {
            let program = program.as_int() as usize;
            if let Some((name, text)) = crate::patch::FACTORY.get(program) {
                // One lock for both, so the panel never sees the new knobs
                // without the name; and none while printing.
                let mut engine = vm.lock();
                let loaded = crate::patch::load(&mut engine, text);
                if loaded.is_ok() {
                    engine.program = Some((program, engine.params));
                }
                drop(engine);
                match loaded {
                    Ok(()) => println!("Program change: {}", name),
                    Err(e) => eprintln!("Program change to '{}' failed: {}", name, e),
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::Param;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// It quit before its window came whenever the MIDI service was slow.
    #[test]
    fn patina_opens_without_midi_and_asks_again() {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut midi = MidiHandler::with(vm, || {
            ASKED.fetch_add(1, Ordering::Relaxed);
            Err(InitError)
        });
        assert_eq!(ASKED.load(Ordering::Relaxed), 1);
        assert!(!midi.missing(), "it may only be slow");
        midi.refresh();
        assert!(midi.missing());
        for _ in 0..8 {
            midi.refresh();
        }
        assert_eq!(ASKED.load(Ordering::Relaxed), 4, "at scans 1, 2, 4 and 8 of 10");
        assert!(midi.ports.is_empty());
    }

    #[test]
    fn disconnect_releases_notes_already_lifted_under_sustain() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let state = Arc::new(Mutex::new(PortState::default()));
        vm.lock().set(Param::Release, 0.005);
        handle_message(&vm, &state, &[0x90, 60, 100]);
        handle_message(&vm, &state, &[0xb0, 64, 127]);
        for _ in 0..128 {
            vm.lock().render_next();
        }
        handle_message(&vm, &state, &[0x80, 60, 0]);
        assert!(!state.lock().keys[60]);
        assert!(vm.lock().held_note_states()[60]);

        release_port(&mut vm.lock(), &mut state.lock());
        assert!(!vm.lock().held_note_states()[60]);
        assert!(!state.lock().pedal_down);
        let mut vm = vm.lock();
        for _ in 0..2048 {
            vm.render_next();
        }
        assert!(vm.voices.iter().all(|v| !v.is_active()));
        // A new keyboard must not inherit a latched pedal either.
        vm.note_on(64, 0.8);
        vm.note_off(64);
        assert!(!vm.held_note_states()[64]);
    }

    #[test]
    fn all_notes_off_lets_go_of_keys_and_pedal() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let state = Arc::new(Mutex::new(PortState::default()));
        handle_message(&vm, &state, &[0xb0, 64, 127]);
        handle_message(&vm, &state, &[0x90, 60, 100]);
        handle_message(&vm, &state, &[0x90, 64, 100]);
        handle_message(&vm, &state, &[0x80, 60, 0]);
        handle_message(&vm, &state, &[0xb0, 123, 0]);
        assert!(!vm.lock().held_note_states().iter().any(|&down| down));
        assert!(!state.lock().pedal_down);
        assert!(!state.lock().keys.iter().any(|&down| down));
    }

    #[test]
    fn ordinary_pedal_up_releases_deferred_notes() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let state = Arc::new(Mutex::new(PortState::default()));
        handle_message(&vm, &state, &[0xb0, 64, 127]);
        handle_message(&vm, &state, &[0x90, 60, 100]);
        handle_message(&vm, &state, &[0x90, 60, 0]);
        assert!(vm.lock().held_note_states()[60]);
        handle_message(&vm, &state, &[0xb0, 64, 0]);
        assert!(!vm.lock().held_note_states()[60]);
        assert!(!state.lock().pedal_down);
    }

    /// A keyboard says how far its wheel bends (RPN 0), each channel for
    /// itself, and all notes off does not take that back.
    #[test]
    fn the_wheel_bends_as_far_as_the_keyboard_says() {
        // (with `bend`, the wheel is put there by hand, in semitones)
        let hear = |sent: &[[u8; 3]], bend: Option<f32>| -> Vec<(f32, f32)> {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 1)));
            let state = Arc::new(Mutex::new(PortState::default()));
            for message in sent {
                handle_message(&vm, &state, message);
            }
            let mut vm = vm.lock();
            if let Some(semitones) = bend {
                vm.set_pitch_bend(semitones);
            }
            (0..4800).map(|_| vm.render_next()).collect()
        };
        const KEY: [u8; 3] = [0x90, 69, 100];
        const DOWN: [u8; 3] = [0xe0, 0, 0];
        const PANIC: [u8; 3] = [0xb0, 123, 0];
        let range = |channel: u8, semitones: u8| {
            let cc = 0xb0 | channel;
            [[cc, 101, 0], [cc, 100, 0], [cc, 6, semitones]]
        };
        let bent = |semitones: f32| hear(&[KEY], Some(semitones));
        assert!(bent(-2.0) != bent(-12.0));
        assert!(hear(&[KEY, DOWN], None) == bent(-2.0), "it has said nothing");
        let [a, b, c] = range(0, 12);
        assert!(hear(&[a, b, c, KEY, DOWN], None) == bent(-12.0));
        assert!(hear(&[KEY, DOWN, a, b, c], None) == bent(-12.0), "it was down already");
        assert!(hear(&[a, b, c, [0xb0, 38, 50], KEY, DOWN], None) == bent(-12.5), "and cents");
        assert!(
            hear(&[a, b, c, KEY, PANIC, KEY, DOWN], None) == hear(&[KEY, PANIC, KEY], Some(-12.0)),
            "all notes off took the range back"
        );
        let [a, b, c] = range(1, 48);
        assert!(hear(&[a, b, c, KEY, DOWN], None) == bent(-2.0), "that was another channel's wheel");
        assert!(hear(&[KEY, DOWN, a, b, c], None) == bent(-2.0), "and it is not up");
    }

    /// Two keyboards, and one of them lets go of its bend: the other one's stays.
    fn one_lets_go(how: fn(&Arc<Mutex<VoiceManager>>, &Arc<Mutex<PortState>>)) {
        const DOWN: [u8; 3] = [0xe0, 0, 0];
        const HALF: [u8; 3] = [0xe0, 0, 0x20];
        const MIDDLE: [u8; 3] = [0xe0, 0, 0x40];
        // (which wheel moves, true: that of the keyboard that lets go)
        let hear = |moves: &[(bool, [u8; 3])], bend: Option<f32>| -> Vec<(f32, f32)> {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 1)));
            let bends = Bends::default();
            let [goes, stays] = [1, 2].map(|id| Arc::new(Mutex::new(PortState::new(id, bends.clone()))));
            for (first, message) in moves {
                handle_message(&vm, if *first { &goes } else { &stays }, message);
            }
            how(&vm, &goes);
            let mut vm = vm.lock();
            if let Some(semitones) = bend {
                vm.set_pitch_bend(semitones);
            }
            vm.note_on(69, 0.8);
            (0..4800).map(|_| vm.render_next()).collect()
        };
        let bent = |semitones: f32| hear(&[], Some(semitones));
        assert!(bent(0.0) != bent(-1.0) && bent(-1.0) != bent(-2.0));
        assert!(hear(&[(true, DOWN)], None) == bent(0.0), "it is still bent");
        assert!(hear(&[(true, DOWN), (false, HALF)], None) == bent(-1.0), "the other moved last");
        assert!(hear(&[(false, HALF), (true, DOWN)], None) == bent(-1.0), "the other is still down");
        assert!(hear(&[(true, DOWN), (false, DOWN)], None) == bent(-2.0), "both at the same place");
        assert!(hear(&[(false, HALF), (true, MIDDLE)], None) == bent(0.0), "it had nothing to let go of");
    }

    #[test]
    fn an_unplugged_keyboard_takes_only_its_own_bend_along() {
        one_lets_go(|vm, gone| unplug(vm, gone));
    }

    #[test]
    fn a_reset_on_one_keyboard_leaves_the_others_bend() {
        one_lets_go(|vm, state| handle_message(vm, state, &[0xb0, 121, 0]));
    }

    /// Reset all controllers puts the player's wheels and pedal back, as in a
    /// host. What a playing song has turned stays, and so does the range.
    #[test]
    fn a_reset_is_for_the_players_wheels_and_pedal() {
        use crate::song::{dispatch, parse_song_text, EventKind, Player};
        const KEY: [u8; 3] = [0x90, 69, 100];
        const DOWN: [u8; 3] = [0xe0, 0, 0];
        const VIBRATO: [u8; 3] = [0xb0, 1, 127];
        const PEDAL: [u8; 3] = [0xb0, 64, 127];
        const LIFT: [u8; 3] = [0xb0, 64, 0];
        const RESET: [u8; 3] = [0xb0, 121, 0];
        let hear = |song: bool, sent: &[[u8; 3]]| -> Vec<(f32, f32)> {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 4)));
            let state = Arc::new(Mutex::new(PortState::default()));
            if song {
                // (bent, trembling, and its note only on its pedal)
                let mut vm = vm.lock();
                let _song = Player::new(&mut vm, parse_song_text("track lead\n  A3:1\n").unwrap());
                for param in [Param::PitchBendSemis, Param::ModWheel, Param::SustainPedal] {
                    dispatch(&mut vm, &EventKind::Param { param, value: 1.0, channel: 0 });
                }
                vm.note_on_channel(57, 0.8, 1);
                vm.note_off_channel(57, 1);
            }
            for message in sent {
                handle_message(&vm, &state, message);
            }
            let mut vm = vm.lock();
            (0..4800).map(|_| vm.render_next()).collect()
        };
        let still = hear(false, &[PEDAL, LIFT, KEY]);
        assert!(still != hear(false, &[VIBRATO, DOWN, KEY]));
        assert!(still == hear(false, &[VIBRATO, DOWN, PEDAL, RESET, KEY]), "something is still turned");
        let [a, b, c] = [[0xb0, 101, 0], [0xb0, 100, 0], [0xb0, 6, 12]];
        assert!(
            hear(false, &[a, b, c, LIFT, KEY, DOWN]) == hear(false, &[a, b, c, RESET, KEY, DOWN]),
            "the reset took the range back"
        );
        let song = hear(true, &[]);
        assert!(song.iter().any(|x| x.0.abs() > 1e-3), "the song's note is over");
        assert!(song == hear(true, &[RESET]), "the reset is not the song's");

        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 4)));
        let state = Arc::new(Mutex::new(PortState::default()));
        for message in [PEDAL, KEY, [0x80, 69, 0]] {
            handle_message(&vm, &state, &message);
        }
        assert!(vm.lock().held_note_states()[69]);
        handle_message(&vm, &state, &RESET);
        assert!(!vm.lock().held_note_states()[69], "the pedal still holds the key");
        assert!(!state.lock().pedal_down);
    }

    #[test]
    fn repeated_live_notes_reach_engine_without_a_queue() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let state = Arc::new(Mutex::new(PortState::default()));
        // Exceed the old undrained queue's 128-message capacity repeatedly.
        for i in 0..1024 {
            let note = 48 + (i % 24) as u8;
            handle_message(&vm, &state, &[0x90, note, 100]);
            handle_message(&vm, &state, &[0x90, note, 100]);
            assert!(vm.lock().held_note_states()[note as usize]);
            assert_eq!(state.lock().keys.iter().filter(|&&down| down).count(), 1);
            let status = if i % 2 == 0 { 0x80 } else { 0x90 };
            handle_message(&vm, &state, &[status, note, 0]);
            assert!(!vm.lock().held_note_states()[note as usize]);
            assert!(!state.lock().keys.iter().any(|&down| down));
        }
    }

    /// Whatever sound was on before, a program change puts every knob where
    /// a click on that patch would.
    #[test]
    fn a_program_change_leaves_nothing_of_the_last_sound() {
        let knobs_after = |programs: &[usize]| {
            let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 1)));
            let state = Arc::new(Mutex::new(PortState::default()));
            for &program in programs {
                handle_message(&vm, &state, &[0xc0, program as u8]);
            }
            let params = vm.lock().params;
            crate::patch::serialize(&params)
        };
        let bank = crate::patch::FACTORY;
        for (b, (name, text)) in bank.iter().enumerate() {
            let alone = knobs_after(&[b]);
            for (a, (before, _)) in bank.iter().enumerate() {
                assert_eq!(
                    knobs_after(&[a, b]),
                    alone,
                    "'{name}' after '{before}' differs from '{name}' alone"
                );
            }
            let mut panel = VoiceManager::new(48000.0, 1);
            crate::patch::load(&mut panel, text).unwrap();
            assert_eq!(
                alone,
                crate::patch::serialize(&panel.params),
                "'{name}' differs from a click on it"
            );
        }
    }

    /// The panel learns which patch it was and where its knobs were, also
    /// when somebody has turned one before it looks.
    #[test]
    fn a_program_change_tells_the_panel_its_patch() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 1)));
        let state = Arc::new(Mutex::new(PortState::default()));
        assert!(vm.lock().program.is_none());
        handle_message(&vm, &state, &[0xc0, 12]);
        let loaded = vm.lock().params;
        vm.lock().set(Param::Volume, loaded.volume * 0.5);
        // Neither the drum channel nor a number past the bank loads anything
        handle_message(&vm, &state, &[0xc9, 3]);
        handle_message(&vm, &state, &[0xc0, 127]);
        let told = vm.lock().program.take();
        assert!(told.is_some_and(|(n, knobs)| n == 12 && knobs == loaded));
        assert!(vm.lock().params != loaded);
    }

    #[test]
    fn a_program_change_on_the_drum_channel_leaves_the_keyboard_alone() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 1)));
        let state = Arc::new(Mutex::new(PortState::default()));
        let knobs = || crate::patch::serialize(&vm.lock().params);
        handle_message(&vm, &state, &[0xc0, 1]);
        let ember = knobs();
        handle_message(&vm, &state, &[0xc9, 12]);
        assert_eq!(knobs(), ember);
        handle_message(&vm, &state, &[0xc0, 12]);
        assert_ne!(knobs(), ember, "the keyboard's own channel still picks");
    }

    #[test]
    fn drum_and_malformed_messages_do_not_hold_keyboard_notes() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let state = Arc::new(Mutex::new(PortState::default()));
        handle_message(&vm, &state, &[]);
        handle_message(&vm, &state, &[0x90, 60]);
        handle_message(&vm, &state, &[0x99, 36, 100]);
        assert!(!state.lock().keys.iter().any(|&down| down));
        assert!(!vm.lock().held_note_states().iter().any(|&down| down));
        let mut vm = vm.lock();
        for _ in 0..128 {
            vm.render_next();
        }
        assert!(vm.drums.activity().iter().any(|&level| level > 0.0));
    }
}

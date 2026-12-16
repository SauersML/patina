// The plug-ins in Patina's bundle: the synth, and instruments that so far only
// songs could play.
//
// An instrument is described as a song describes it, by its `track` line, so
// it is said once and sounds the same in both. A plug-in has all of its
// instruments ready on one engine, and its first knob says which of them the
// next key plays: nothing is built at a switch, and a held note rings out on
// the instrument it began on (keys.rs).
//
// WHAT CAN NEVER CHANGE once somebody has saved a song: a plug-in's codes, the
// order of its instruments, and the order of its knobs. Hosts find automation
// by a knob's place in the list. New knobs go at the end, and into
// tests/data/guitar_knobs.txt or piano_knobs.txt. A choice never gets another
// entry, not even at its end: VST3 stores automation as a share of the way, so
// today's Nylon would become the third guitar. That one takes a knob of its
// own, or a plug-in.

use crate::host_params::{self, ChoiceDef, Display, FloatDef, ParamDef};
use crate::song::{parse_song_text, Param, Player};
use crate::voice_manager::VoiceManager;
use Display::{Fraction, Hertz, Percent, Plain, Seconds};

/// One plug-in.
pub struct Plug {
    pub name: &'static str,
    pub clap_id: &'static str,
    pub vst3_id: [u8; 16],
    /// The Audio Unit's subtype, and the one it has in a "Patina Test" build.
    pub au_subtype: [u8; 4],
    pub au_test_subtype: [u8; 4],
    pub about: &'static str,
    /// The first knob, which chooses among `sounds`.
    choice: (&'static str, &'static str, &'static [&'static str]),
    /// Empty: the synth.
    pub sounds: &'static [Sound],
    knobs: &'static [&'static [Knob]],
    /// Seconds its strings can still ring under the pedal once all keys are up.
    rings: f32,
    /// Building an engine takes so long that the Audio Unit keeps the next one
    /// ready. (CLAP and VST3 always do: they are reset on the audio thread.)
    pub slow: bool,
    /// How large its own window is. None: it has none, and hosts show the list
    /// of its knobs.
    #[cfg(feature = "editor")]
    pub window: Option<(u32, u32)>,
}

/// One instrument of a plug-in.
pub struct Sound {
    /// Its name in the host's preset menu.
    pub preset: &'static str,
    /// What a song would write after `track NAME`.
    track: &'static str,
    /// Where its preset has the knobs that aren't at their default.
    knobs: &'static [(Param, f32)],
}

struct Knob {
    param: Param,
    name: &'static str,
    display: Display,
    /// None: where the Init patch has it.
    default: Option<f32>,
    help: &'static str,
}

const fn knob(param: Param, name: &'static str, display: Display, default: f32, help: &'static str) -> Knob {
    Knob { param, name, display, default: Some(default), help }
}

const fn effect(param: Param, name: &'static str, display: Display, help: &'static str) -> Knob {
    Knob { param, name, display, default: None, help }
}

pub const SYNTH: &Plug = &Plug {
    name: "Patina",
    clap_id: "com.sauers.patina",
    vst3_id: *b"PatinaSynth00001",
    au_subtype: *b"Ptna",
    au_test_subtype: *b"Ptst",
    about: "Circuit-modeled polyphonic synthesizer with tape, spring, and germanium fuzz",
    choice: ("", "", &[]),
    sounds: &[],
    knobs: &[],
    rings: 0.0,
    slow: false,
    #[cfg(feature = "editor")]
    window: Some((crate::editor::EDITOR_WIDTH, crate::editor::EDITOR_HEIGHT)),
};

pub const GUITAR: &Plug = &Plug {
    name: "Patina Guitar",
    clap_id: "com.sauers.patina-guitar",
    vst3_id: *b"PatinaGuitar0001",
    au_subtype: *b"PtGt",
    au_test_subtype: *b"TsGt",
    about: "Steel-string and nylon-string guitar, from the pick to the room",
    choice: ("guitar", "Guitar", &["Steel", "Nylon"]),
    sounds: &[
        Sound { preset: "Steel-String Guitar", track: "guitar=steel gain=1", knobs: &[] },
        Sound {
            preset: "Nylon-String Guitar",
            track: "guitar=nylon gain=1",
            knobs: &[(Param::GtrPos, 0.27), (Param::GtrFinger, 1.0), (Param::GtrEdge, 1.0)],
        },
    ],
    knobs: &[GUITAR_KNOBS, EFFECTS],
    rings: 11.0,
    slow: false,
    #[cfg(feature = "editor")]
    window: None,
};

pub const PIANO: &Plug = &Plug {
    name: "Patina Piano",
    clap_id: "com.sauers.patina-piano",
    vst3_id: *b"PatinaPiano00001",
    au_subtype: *b"PtPn",
    au_test_subtype: *b"TsPn",
    about: "Felt piano and concert grand, from the hammers to the room",
    choice: ("piano", "Piano", &["Felt", "Grand"]),
    sounds: &[
        Sound { preset: "Felt Piano", track: "piano=felt gain=1", knobs: &[] },
        Sound {
            preset: "Grand Piano",
            track: "piano gain=1",
            knobs: &[(Param::PnoMic, 0.35), (Param::PnoWidth, 1.0)],
        },
    ],
    knobs: &[PIANO_KNOBS, EFFECTS],
    rings: 11.0,
    slow: true,
    #[cfg(feature = "editor")]
    window: None,
};

/// All of them, in the order the bundle lists them.
pub const PLUGS: [&Plug; 3] = [SYNTH, GUITAR, PIANO];

// Names differ in their first six letters: a control surface shows no more.

#[rustfmt::skip]
const GUITAR_KNOBS: &[Knob] = &[
    knob(Param::Volume,     "Volume",         Percent, 0.75, "How loud the guitar is."),
    knob(Param::GtrPos,     "Pluck Position", Percent, 0.22, "Where the strings are plucked: near the bridge, thin and bright, to over the neck, round."),
    knob(Param::GtrFinger,  "Pick to Finger", Percent, 0.6,  "What plucks: a pick, quick and crisp, to a fingertip, slow and soft."),
    knob(Param::GtrEdge,    "Nail to Skin",   Percent, 0.35, "What the string slips off: a hard nail to soft skin."),
    knob(Param::GtrPalm,    "Palm Mute",      Percent, 0.0,  "The side of the hand on the strings at the bridge: open to short and thumping."),
    knob(Param::GtrAction,  "String Height",  Percent, 1.0,  "How high the strings lie over the frets. Low ones buzz when you play hard."),
    knob(Param::GtrSlide,   "Slide Time",     Seconds, 0.12, "How long a slide takes. MIDI's portamento switch (CC65) turns slides on."),
    knob(Param::GtrVibRate, "Vibrato Rate",   Hertz,   5.5,  "How fast the vibrato swings. The modulation wheel says how wide."),
    knob(Param::GtrHuman,   "Loose Hands",    Percent, 1.0,  "How much one stroke differs from the next: a machine to a loose player."),
    knob(Param::Width,      "Width",          Percent, 1.0,  "How wide the guitar is between the speakers."),
];

// (Without detune, ringing time, stretch and the soft pedal: they string a key
// anew at its next note, and a chord of those is late in a small buffer.)
#[rustfmt::skip]
const PIANO_KNOBS: &[Knob] = &[
    knob(Param::Volume,     "Volume",           Percent, 0.75, "How loud the piano is."),
    knob(Param::PnoTone,    "Hard Hammers",     Percent, 0.5,  "How hard the hammers' felt is: soft and dark to hard and bright."),
    knob(Param::PnoNoise,   "Key Noise",        Percent, 1.0,  "The knock of the hammers and keys, and the dampers and the pedal moving."),
    knob(Param::PnoLid,     "Open Lid",         Percent, 0.5,  "The lid: closed and covered to open and bright."),
    knob(Param::PnoMic,     "Mic Distance",     Percent, 0.12, "Where the microphones are: inside the lid to out in the room."),
    knob(Param::PnoRes,     "String Resonance", Percent, 1.0,  "How strongly the strings that are free to ring answer the ones you play."),
    knob(Param::PnoWidth,   "Width",            Percent, 0.85, "How wide the piano is between the speakers."),
];

#[rustfmt::skip]
const EFFECTS: &[Knob] = &[
    knob(Param::ReverbWet,    "Reverb",              Percent,      0.25,   "How much of the room is heard."),
    effect(Param::ReverbDecay,  "Decay of Reverb",     Fraction, "How long the room rings."),
    effect(Param::ReverbTone,   "Tone of Reverb",      Hertz, "Above this the room is dark."),
    effect(Param::ReverbPre,    "Pre-Delay of Reverb", Plain(" s"), "How long the room waits before it answers."),
    effect(Param::ReverbLowcut, "Low Cut of Reverb",   Hertz, "Below this the room is silent."),
    effect(Param::EchoWet,      "Echo",                Percent, "How much of the echo is heard."),
    effect(Param::EchoTime,     "Time of Echo",        Seconds, "How long until the echo."),
    effect(Param::EchoFeedback, "Feedback of Echo",    Percent, "How many echoes follow the first."),
    effect(Param::EchoTone,     "High Cut of Echo",    Hertz, "Above this each echo is darker than the last."),
    effect(Param::EchoPingPong, "Ping-Pong Echo",      Percent, "How far the echoes jump from side to side."),
    effect(Param::TapeWow,      "Wow of Tape",         Percent, "The tape's slow drift in pitch."),
    effect(Param::TapeFlutter,  "Flutter of Tape",     Percent, "The tape's fast tremble in pitch."),
    effect(Param::TapeDrive,    "Drive of Tape",       Percent, "How hard the tape is driven: clean to thick."),
    effect(Param::TapeAge,      "Age of Tape",         Percent, "How worn the tape is: hiss, and the highs going."),
];

impl Plug {
    /// Its knobs, as hosts list them.
    pub fn param_defs(&self) -> Vec<ParamDef> {
        if self.sounds.is_empty() {
            return host_params::param_defs();
        }
        let (id, name, variants) = self.choice;
        let choice = ParamDef::Choice(ChoiceDef { id, name, param: None, variants, default: 0 });
        let knobs = self.knobs.iter().copied().flatten().map(|k| {
            let (min, max, _) = k.param.knob_range();
            let Knob { param, name, display, default, .. } = *k;
            let default = default.or_else(|| crate::patch::init_value(param)).expect("Init sets every effect");
            ParamDef::Float(FloatDef { id: param.name(), name, param, min, max, default, display })
        });
        std::iter::once(choice).chain(knobs).collect()
    }

    /// What the knob `id` does, in a sentence. Empty: it's one of the synth's.
    pub fn help(&self, id: &str) -> &'static str {
        if id == self.choice.0 {
            return "Which instrument the next key plays.";
        }
        self.knobs.iter().copied().flatten().find(|k| k.param.name() == id).map_or("", |k| k.help)
    }

    /// The presets a host lists for it.
    pub fn presets(&self) -> Vec<&'static str> {
        if self.sounds.is_empty() {
            return crate::patch::FACTORY.iter().map(|p| p.0).collect();
        }
        self.sounds.iter().map(|s| s.preset).collect()
    }

    /// Where the `n`th of them has every knob of `defs`. None: there is no
    /// such preset.
    pub fn preset(&self, defs: &[ParamDef], n: usize) -> Option<Vec<f32>> {
        if self.sounds.is_empty() {
            let (_, patch) = crate::patch::FACTORY.get(n)?;
            return host_params::patch_values(defs, patch).ok();
        }
        let own = self.sounds.get(n)?.knobs;
        let value = |def: &ParamDef| match def.param() {
            None => n as f32,
            Some(p) => own.iter().find(|k| k.0 == p).map_or(def.default_value(), |k| k.1),
        };
        Some(defs.iter().map(value).collect())
    }

    /// The engine it plays, warmed up as a bounce's is, with all of its
    /// instruments on it. Takes its time and memory: never on the audio thread.
    pub fn engine(&self, sample_rate: f32) -> VoiceManager {
        if self.sounds.is_empty() {
            return host_params::engine(sample_rate);
        }
        // (nobody plays the synth's voice cards)
        let mut vm = VoiceManager::new(sample_rate, 1);
        vm.warm_up();
        let lines: String = self.sounds.iter().enumerate().map(|(i, s)| format!("track sound{i} {}\n", s.track)).collect();
        let song = parse_song_text(&lines).expect("every plug-in is tested");
        let sounds = (0..self.sounds.len()).map(|i| crate::keys::track(&song, &format!("sound{i}")));
        let sounds = sounds.collect::<Result<_, _>>().expect("every plug-in is tested");
        Player::new(&mut vm, song);
        crate::keys::open(sounds, &mut vm);
        crate::patch::load(&mut vm, "").expect("the Init patch loads");
        vm
    }

    /// Seconds until it is quiet after the last key is up, as `value` has the
    /// knobs set (0 for one it doesn't have).
    pub fn tail_seconds(&self, value: impl Fn(Param) -> f32) -> f32 {
        self.rings + host_params::tail_seconds(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_params::{Knobs, Wheels};
    use crate::song::{dispatch, EventKind};
    use std::collections::HashSet;

    const SR: f32 = 48_000.0;

    fn peak(vm: &mut VoiceManager, seconds: f32) -> f32 {
        (0..(seconds * SR) as usize).fold(0.0, |p: f32, _| {
            let (l, r) = vm.render_next();
            p.max(l.abs()).max(r.abs())
        })
    }

    /// An engine with its knobs where the preset of `sound` has them.
    fn ready(plug: &Plug, sound: usize) -> VoiceManager {
        let defs = plug.param_defs();
        let at = plug.preset(&defs, sound).unwrap();
        let mut vm = plug.engine(SR);
        Knobs::new(&defs).turn(&defs, &mut vm, 0, |i| at[i]);
        vm
    }

    /// Hosts and saved projects depend on all of this. The files say what has
    /// shipped: only ever add to their ends.
    #[test]
    fn saved_projects_find_their_knobs_and_instruments() {
        for (plug, shipped) in [
            (GUITAR, include_str!("../tests/data/guitar_knobs.txt")),
            (PIANO, include_str!("../tests/data/piano_knobs.txt")),
        ] {
            let now: Vec<String> = plug.param_defs().iter().map(host_params::shipped_line).collect();
            let then: Vec<&str> = shipped.lines().collect();
            assert_eq!(now.len(), then.len(), "{}: a new knob goes in the file too", plug.name);
            assert_eq!(now, then, "{}", plug.name);
            assert_eq!(plug.sounds.len(), plug.choice.2.len());
        }
    }

    #[test]
    fn no_two_plugins_share_a_code() {
        let codes = PLUGS.iter().flat_map(|p| [p.au_subtype.to_vec(), p.au_test_subtype.to_vec(), p.vst3_id.to_vec()]);
        let ids = PLUGS.iter().flat_map(|p| [p.clap_id.as_bytes().to_vec(), p.name.as_bytes().to_vec()]);
        let all: Vec<Vec<u8>> = codes.chain(ids).collect();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
    }

    /// Every knob is told from the others by its first six letters, starts
    /// within its range, and says what it does.
    #[test]
    fn every_knob_introduces_itself() {
        for plug in &PLUGS[1..] {
            let mut seen = HashSet::new();
            for def in plug.param_defs() {
                let name = match &def {
                    ParamDef::Float(f) => {
                        assert!((f.min..=f.max).contains(&f.default), "{}: `{}`", plug.name, f.id);
                        f.name
                    }
                    ParamDef::Choice(c) => c.name,
                };
                assert!(seen.insert(name.chars().take(6).collect::<String>()), "{}: `{name}`", plug.name);
                assert!(!plug.help(def.id()).is_empty(), "{}: `{name}`", plug.name);
            }
        }
    }

    /// Each instrument waits in silence and answers a key about as loud as the
    /// others.
    #[test]
    fn every_instrument_plays() {
        for plug in &PLUGS[1..] {
            for (sound, Sound { preset, .. }) in plug.sounds.iter().enumerate() {
                let mut vm = ready(plug, sound);
                assert!(peak(&mut vm, 0.1) < 1e-4, "{preset} makes a noise by itself");
                host_params::note_on(&mut vm, 0, 57, 0.8);
                let loud = peak(&mut vm, 0.5);
                assert!((0.02..0.95).contains(&loud), "{preset} peaks at {loud}");
            }
        }
    }

    /// The synth's drums are on MIDI channel 10 and its very lowest keys. A
    /// piano and a guitar have none: channel 10 is like any other, and those
    /// keys, which neither of them has, are silent.
    #[test]
    fn no_key_is_a_drum() {
        for (plug, note) in [(PIANO, 60), (GUITAR, 45)] {
            let mut vm = ready(plug, 0);
            host_params::note_on(&mut vm, 0, 0, 0.8);
            assert!(peak(&mut vm, 0.3) < 1e-4, "{} has a drum", plug.name);
            let play = |channel: u8| {
                let mut vm = ready(plug, 0);
                host_params::note_on(&mut vm, channel, note, 0.8);
                let loud = peak(&mut vm, 0.3);
                assert!(loud > 0.005, "{}: {note} on channel {channel} peaks at {loud}", plug.name);
                host_params::note_off(&mut vm, channel, note);
                (0..9_600).map(|_| vm.render_next()).collect::<Vec<_>>()
            };
            assert!(play(9) == play(0), "{}: {note} is another note on channel 10", plug.name);
        }
    }

    /// Hosts keep a bounce open as long as the plug-in says it rings.
    #[test]
    fn a_bounce_waits_for_the_strings() {
        for plug in &PLUGS[1..] {
            assert!(plug.tail_seconds(|_| 0.0) >= 15.0, "{}", plug.name);
        }
        assert_eq!(SYNTH.tail_seconds(|_| 0.0), host_params::tail_seconds(|_| 0.0));
    }

    /// A key held through a switch stays on its instrument, to the sample; the
    /// next one plays the other.
    #[test]
    fn a_held_note_outlives_the_switch() {
        for plug in &PLUGS[1..] {
            let defs = plug.param_defs();
            let play = |switch: bool, next: bool| {
                let mut vm = ready(plug, 0);
                host_params::note_on(&mut vm, 0, 57, 0.8);
                peak(&mut vm, 0.2);
                if switch {
                    defs[0].apply(&mut vm, 1.0);
                }
                if next {
                    host_params::note_on(&mut vm, 0, 64, 0.8);
                }
                (0..4_800).map(|_| vm.render_next()).collect::<Vec<_>>()
            };
            assert!(play(true, false) == play(false, false), "{}: the switch is heard", plug.name);
            assert!(play(true, true) != play(false, true), "{}: the switch does nothing", plug.name);
        }
    }

    /// The foot comes along to the other piano: a note played there under the
    /// pedal rings on when its key is up. The piano left behind follows the
    /// foot up, all the way or not.
    #[test]
    fn the_foot_comes_along_at_the_switch() {
        let defs = PIANO.param_defs();
        let tap = |vm: &mut VoiceManager| {
            host_params::note_on(vm, 0, 57, 0.8);
            peak(vm, 0.2);
            host_params::note_off(vm, 0, 57);
        };
        let dry = || {
            let mut vm = ready(PIANO, 0);
            Param::ReverbWet.apply(&mut vm, 0.0);
            vm
        };
        let mut wheels = Wheels::default();
        let mut vm = dry();
        wheels.control(&mut vm, 64, 1.0);
        defs[0].apply(&mut vm, 1.0);
        tap(&mut vm);
        peak(&mut vm, 0.8);
        let rings = peak(&mut vm, 0.2);
        wheels.control(&mut vm, 64, 0.0);
        peak(&mut vm, 1.8);
        let after = peak(&mut vm, 0.2);
        assert!(rings > 0.005 && after < 0.1 * rings, "{rings} under the pedal, {after} after it");

        let mut left = |pedal: f32| {
            let mut vm = dry();
            wheels.control(&mut vm, 64, 1.0);
            tap(&mut vm);
            defs[0].apply(&mut vm, 1.0);
            wheels.control(&mut vm, 64, pedal);
            peak(&mut vm, 2.0);
            peak(&mut vm, 0.2)
        };
        let (down, up) = (left(1.0), left(0.05));
        assert!(down > 0.005 && up < 0.1 * down, "{down} with the foot down, {up} with it nearly up");
    }

    /// A piano part in a host is the same sound as in a song, sample by
    /// sample: keys, velocities, and the pedal in all its positions.
    #[test]
    fn a_piano_in_a_host_is_the_piano_of_a_song() {
        for (sound, name) in ["piano=felt", "piano"].into_iter().enumerate() {
            let text = format!(
                "bpm 100\ntrack keys {name} gain=1\nD2:2@0.24 [B1 F#3 D4]:1@0.3 A4:1@0.5\n\
                 automate keys.pno_pedal\n0 0.2 1 1.6 0.4 0.2 1 1.2 0 0.2 1 1\n"
            );
            let song = parse_song_text(&text).unwrap();
            let events = song.events.clone();
            let mut song_vm = VoiceManager::new(SR, 10);
            song_vm.warm_up();
            Player::new(&mut song_vm, song);
            crate::patch::load(&mut song_vm, "volume 0.75\nreverb_wet 0.25").unwrap();
            let mut host_vm = ready(PIANO, sound);
            let mut wheels = Wheels::default();
            let mut next = events.iter().peekable();
            for frame in 0..(3.0 * SR) as usize {
                while let Some(e) = next.next_if(|e| e.time <= frame as f64 / SR as f64) {
                    dispatch(&mut song_vm, &e.kind);
                    match e.kind {
                        EventKind::NoteOn { note, velocity, .. } => host_params::note_on(&mut host_vm, 0, note, velocity),
                        EventKind::NoteOff { note, .. } => host_params::note_off(&mut host_vm, 0, note),
                        EventKind::Param { param: Param::PnoPedal, value, .. } => wheels.control(&mut host_vm, 64, value),
                        _ => {}
                    }
                }
                assert_eq!(host_vm.render_next(), song_vm.render_next(), "{name}: sample {frame}");
            }
            assert!(peak(&mut host_vm, 0.1) > 1e-4, "{name} is silent");
        }
    }

    /// How many semitones the sound lies from `note`.
    fn semitones_off(vm: &mut VoiceManager, note: f32) -> f32 {
        peak(vm, 0.15);
        let x: Vec<f64> = (0..19_200).map(|_| vm.render_next().0 as f64).collect();
        crate::guitar::semitones_off(&x, SR as f64, note as f64) as f32
    }

    #[track_caller]
    fn sounds(vm: &mut VoiceManager, note: f32) {
        let off = semitones_off(vm, note);
        assert!(off.abs() < 0.4, "{off} semitones off {note}");
    }

    /// The low string is let down for the two keys below it, also while it
    /// still rings, and is up again for the next.
    #[test]
    fn a_guitar_reaches_down_to_d() {
        let mut wrong = Vec::new();
        for (sound, name) in GUITAR.presets().into_iter().enumerate().take(GUITAR.sounds.len()) {
            let mut vm = ready(GUITAR, sound);
            Param::ReverbWet.apply(&mut vm, 0.0);
            for key in [38, 40, 39, 43, 38] {
                host_params::note_on(&mut vm, 0, key, 0.7);
                let off = semitones_off(&mut vm, key as f32);
                host_params::note_off(&mut vm, 0, key);
                if off.abs() >= 0.4 {
                    wrong.push(format!("{name}, key {key}: {off} semitones off"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// The same keys with a palm on some of the other strings. The low G sets
    /// the open G string ringing, three times as high as a note two semitones
    /// under D: with that one string held still the guitar is heard at D.
    #[test]
    fn the_open_g_string_rings_along_with_the_low_d() {
        use crate::guitar::{DampHow, GtrEvent};
        let mut wrong = Vec::new();
        for (sound, name) in GUITAR.presets().into_iter().enumerate().take(GUITAR.sounds.len()) {
            for (held, strings) in [
                ("none", &[] as &[u8]),
                ("the G string", &[2][..]),
                ("all but the G string", &[0, 1, 3, 4][..]),
                ("all five", &[0, 1, 2, 3, 4][..]),
            ] {
                let mut vm = ready(GUITAR, sound);
                Param::ReverbWet.apply(&mut vm, 0.0);
                let channel = vm.keys_channel();
                for &s in strings {
                    vm.guitar_event(channel, &GtrEvent::Damp { s, how: DampHow::Palm }, 0.0, 0.0);
                }
                let mut heard = Vec::new();
                for key in [38, 40, 39, 43, 38] {
                    host_params::note_on(&mut vm, 0, key, 0.7);
                    heard.push(semitones_off(&mut vm, key as f32));
                    host_params::note_off(&mut vm, 0, key);
                }
                println!("{name}, held: {held}: {heard:?} semitones off");
                if strings.contains(&2) && heard.iter().any(|off| off.abs() >= 0.4) {
                    wrong.push(format!("{name}, held: {held}: {heard:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Bent up two semitones a string sounds the note two frets higher; one
    /// that is hammered on or pulled off sounds its new note.
    #[test]
    fn a_guitar_bends_and_hammers_on() {
        let (mut vm, mut wheels) = (ready(GUITAR, 0), Wheels::default());
        host_params::note_on(&mut vm, 0, 60, 0.7);
        sounds(&mut vm, 60.0);
        wheels.bend(&mut vm, 1.0);
        sounds(&mut vm, 62.0);
        // (and so does the next key while the wheel is up)
        host_params::note_off(&mut vm, 0, 60);
        host_params::note_on(&mut vm, 0, 60, 0.7);
        sounds(&mut vm, 62.0);
        wheels.bend(&mut vm, 0.0);
        wheels.control(&mut vm, 68, 1.0);
        host_params::note_on(&mut vm, 0, 63, 0.7);
        sounds(&mut vm, 63.0);
        host_params::note_off(&mut vm, 0, 63);
        sounds(&mut vm, 60.0);
    }
}

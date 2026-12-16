// What a plug-in can be: Patina's synth, or an instrument that so far only
// songs could play.
//
// An instrument is described as a song describes it, by its `track` line, so
// a guitar is said once and sounds the same in both. The notes come from the
// host (keys.rs).

use std::sync::OnceLock;

use crate::host_params::{param_defs, ParamDef, NUM_VOICES};
use crate::song::{parse_song_text, Param, Player};
use crate::voice_manager::VoiceManager;

/// Which knobs an instrument has besides the effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Synth,
    Piano,
    Guitar,
    Drums,
}

struct Act {
    name: &'static str,
    family: Family,
    /// What a song would write after `track NAME`.
    track: &'static str,
    /// The effects it comes with, over Init's none, in a patch's words.
    effects: &'static str,
}

const fn act(name: &'static str, family: Family, track: &'static str, effects: &'static str) -> Act {
    Act { name, family, track, effects }
}

/// Every instrument. SAVED PROJECTS HOLD THE POSITION: a new one goes at the
/// end, and into host_params_shipped.txt, and none ever leaves.
const ACTS: &[Act] = &[
    act("Synth", Family::Synth, "", ""),
    act("Felt piano", Family::Piano, "piano=felt gain=1", "reverb_wet 0.3"),
    act("Grand piano", Family::Piano, "piano gain=1", "reverb_wet 0.3"),
    act("Steel guitar", Family::Guitar, "guitar=steel gtr_finger=0.6 gtr_edge=0.35 gtr_pos=0.22", "reverb_wet 0.25"),
    act("Nylon guitar", Family::Guitar, "guitar=nylon gtr_finger=1 gtr_edge=1 gtr_pos=0.27", "reverb_wet 0.25"),
    act("909 kit", Family::Drums, "kit=909 gain=1", ""),
];

const NAME_LIST: [&str; ACTS.len()] = {
    let mut names = [""; ACTS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = ACTS[i].name;
        i += 1;
    }
    names
};

pub const NAMES: &[&str] = &NAME_LIST;

pub fn family(act: usize) -> Family {
    ACTS.get(act).map_or(Family::Synth, |a| a.family)
}

/// The engine a plug-in plays, warmed up as a bounce's is. (A cold one starts
/// 4 cents flat and its filters low, and hosts start a new one with every
/// play, so it never got warm.) Takes its time: never on the audio thread.
pub fn engine(act: usize, sample_rate: f32) -> VoiceManager {
    let act = ACTS.get(act).unwrap_or(&ACTS[0]);
    if act.family == Family::Synth {
        let mut vm = VoiceManager::new(sample_rate, NUM_VOICES);
        vm.warm_up();
        return vm;
    }
    // (an instrument needs none of the synth's voice cards)
    let mut vm = VoiceManager::new(sample_rate, 1);
    vm.warm_up();
    let song = parse_song_text(&format!("track keys {}\n", act.track)).expect("every act is tested");
    let sound = crate::keys::track(&song, "keys").expect("every act is tested");
    Player::new(&mut vm, song);
    sound.open(&mut vm);
    crate::patch::load(&mut vm, act.effects).expect("every act is tested");
    vm
}

/// Where `act`'s knobs stand as it comes, indexed like `param_defs()`. The
/// first call for an instrument builds it, so make that one early, and not on
/// the audio thread.
pub fn start(act: usize) -> &'static [f32] {
    #[allow(clippy::declare_interior_mutable_const)]
    const UNKNOWN: OnceLock<Vec<f32>> = OnceLock::new();
    static STARTS: [OnceLock<Vec<f32>>; ACTS.len()] = [UNKNOWN; ACTS.len()];
    let act = act.min(ACTS.len() - 1);
    STARTS[act].get_or_init(|| {
        let vm = (family(act) != Family::Synth).then(|| engine(act, 44_100.0));
        let value = |def: &ParamDef| match (def.param(), &vm) {
            (None, _) => act as f32,
            (Some(_), Some(vm)) => def.read(vm).unwrap_or(def.default_value()),
            (Some(_), None) => def.default_value(),
        };
        param_defs().iter().map(value).collect()
    })
}

/// What a knob of an instrument's own does, in a sentence. Empty for the
/// synth's and the effects'.
#[rustfmt::skip]
pub fn help(param: Param) -> &'static str {
    match param {
        Param::PnoTone => "How hard the hammers' felt is: soft and dark to hard and bright.",
        Param::PnoCorda => "The left pedal: the hammers miss one string of each note, so it is softer and hollower. MIDI's CC67 moves it too.",
        Param::PnoRes => "How strongly strings that are free to ring answer the ones you play. Most of it is heard with the pedal down.",
        Param::PnoDecay => "How long every note rings.",
        Param::PnoNoise => "The knock of the hammers and keys, and the dampers and pedal moving.",
        Param::PnoLid => "The lid: closed and covered to open and bright.",
        Param::PnoMic => "Where the microphones are: inside the lid to out in the room.",
        Param::PnoWidth => "How wide the piano is between the speakers.",
        Param::PnoDetune => "How far the strings of one note are out of tune with each other: still to swimming.",
        Param::PnoStretch => "The tuner's stretch: low notes a little lower and high ones a little higher than the plain scale.",
        Param::GtrPos => "Where the strings are plucked: near the bridge, thin and bright, to over the neck, round.",
        Param::GtrFinger => "What plucks: a pick, quick and crisp, to a fingertip, slow and soft.",
        Param::GtrEdge => "What the string slips off: a hard nail to soft flesh.",
        Param::GtrPalm => "The side of the hand on the strings at the bridge: open to short and thumping.",
        Param::GtrAction => "How high the strings lie over the frets. Low ones buzz when you play hard.",
        Param::GtrSlide => "The longest a slide takes. Slides need the portamento switch, MIDI's CC65.",
        Param::GtrVibRate => "How fast the vibrato swings. The modulation wheel says how wide.",
        Param::GtrHuman => "How much one stroke differs from the next: a machine to a loose player.",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_params::{self, Knobs};
    use crate::song::{dispatch, EventKind};

    const SR: f32 = 48_000.0;

    fn peak(vm: &mut VoiceManager, seconds: f32) -> f32 {
        (0..(seconds * SR) as usize).fold(0.0, |p: f32, _| {
            let (l, r) = vm.render_next();
            p.max(l.abs()).max(r.abs())
        })
    }

    /// Each one builds, waits in silence, and answers a key about as loud as
    /// the synth does.
    #[test]
    fn every_act_plays() {
        for (act, name) in NAMES.iter().enumerate() {
            let mut vm = engine(act, SR);
            assert!(peak(&mut vm, 0.1) < 1e-4, "{name} makes a noise by itself");
            let note = if family(act) == Family::Drums { 36 } else { 57 };
            host_params::note_on(&mut vm, 0, note, 0.8);
            let loud = peak(&mut vm, 0.5);
            assert!((0.02..0.95).contains(&loud), "{name} peaks at {loud}");
        }
    }

    /// Every knob of an instrument's own says what it does.
    #[test]
    fn every_knob_explains_itself() {
        for def in param_defs() {
            for act in (1..NAMES.len()).filter(|&a| def.is_own(a) && family(a) != Family::Drums) {
                assert!(!help(def.param().unwrap()).is_empty(), "{}: `{}`", NAMES[act], def.id());
            }
        }
    }

    /// The wheels and switches reach the guitar: bent up two semitones, a
    /// string sounds the note two frets higher, and one hammered on is not
    /// plucked again.
    #[test]
    fn a_guitar_bends_and_hammers_on() {
        const STEEL: usize = 3;
        // Hz, by where the sound repeats best
        let pitch = |vm: &mut VoiceManager| {
            let x: Vec<f32> = (0..9_600).map(|_| vm.render_next().0).collect();
            let alike = |lag: usize| -> f64 { (0..4_800).map(|i| (x[i] as f64 - x[i + lag] as f64).powi(2)).sum() };
            let best = (90..260).min_by(|&a, &b| alike(a).total_cmp(&alike(b))).unwrap();
            SR / best as f32
        };
        let near = |hz: f32, note: f32| {
            let want = 440.0 * ((note - 69.0) / 12.0).exp2();
            assert!((12.0 * (hz / want).log2()).abs() < 0.4, "{hz} Hz is not note {note} ({want} Hz)");
        };
        let mut vm = engine(STEEL, SR);
        host_params::note_on(&mut vm, 0, 60, 0.7);
        peak(&mut vm, 0.2);
        near(pitch(&mut vm), 60.0);
        vm.set_pitch_bend(2.0);
        peak(&mut vm, 0.1);
        near(pitch(&mut vm), 62.0);
        vm.set_pitch_bend(0.0);
        host_params::control_change(&mut vm, 68, 1.0);
        host_params::note_on(&mut vm, 0, 63, 0.7);
        peak(&mut vm, 0.1);
        near(pitch(&mut vm), 63.0);
        host_params::note_off(&mut vm, 0, 63);
        peak(&mut vm, 0.1);
        near(pitch(&mut vm), 60.0);
    }

    /// Sending every knob where `start` has it changes nothing: what the host
    /// shows is what plays.
    #[test]
    fn the_knobs_tell_the_truth() {
        let defs = host_params::param_defs();
        for (act, name) in NAMES.iter().enumerate().skip(1) {
            let play = |turned: bool| {
                let mut vm = engine(act, SR);
                if turned {
                    Knobs::new(&defs).turn(&defs, &mut vm, 0, |i| start(act)[i]);
                }
                host_params::note_on(&mut vm, 0, 45, 0.7);
                (0..9_600).map(|_| vm.render_next()).collect::<Vec<_>>()
            };
            assert!(play(true) == play(false), "{name} changes when its knobs are sent");
        }
    }

    /// A piano part in a host is the same sound as in a song, sample by
    /// sample: keys, velocities and the pedal.
    #[test]
    fn a_piano_in_a_host_is_the_piano_of_a_song() {
        const SONG: &str = "\
bpm 100
track keys piano=felt gain=1
D2:2@0.24 [B1 F#3 D4]:1@0.3 A4:1@0.5
automate keys.pno_pedal
0 0.2 1 1.6 0 0.2 1 2
";
        let song = parse_song_text(SONG).unwrap();
        let events = song.events.clone();
        let mut song_vm = VoiceManager::new(SR, 10);
        song_vm.warm_up();
        Player::new(&mut song_vm, song);
        crate::patch::load(&mut song_vm, ACTS[1].effects).unwrap();
        let mut host_vm = engine(1, SR);
        let mut next = events.iter().peekable();
        for frame in 0..(3.0 * SR) as usize {
            while let Some(e) = next.next_if(|e| e.time <= frame as f64 / SR as f64) {
                dispatch(&mut song_vm, &e.kind);
                match e.kind {
                    EventKind::NoteOn { note, velocity, .. } => host_params::note_on(&mut host_vm, 0, note, velocity),
                    EventKind::NoteOff { note, .. } => host_params::note_off(&mut host_vm, 0, note),
                    EventKind::Param { param: Param::PnoPedal, value, .. } => {
                        host_params::control_change(&mut host_vm, 64, value)
                    }
                    _ => {}
                }
            }
            assert_eq!(host_vm.render_next(), song_vm.render_next(), "sample {frame}");
        }
        assert!(peak(&mut host_vm, 0.1) > 1e-4, "the song is silent");
    }
}

// src/guitar/instrument.rs
//
// The whole guitar: six strings on one bridge, the body under it, and the
// two hands. The song's guitar events (score.rs) arrive here; the picking
// hand turns them into plucks (a force at a point, a plectrum's or a
// fingertip's), spreads strums across the strings in time, and the
// fretting hand moves, bends and damps strings.

use super::body::GuitarBody;
use super::hands::{force, Gesture, Hands, Move};
use super::string::{GString, PluckSpec, Touch};
use super::{DampHow, FretMove, GtrEvent, GtrParams, GuitarSpec, Stroke, STRINGS};
use crate::rng::Rng;
use crate::song::Param;

/// Volts on the bus per pascal of sound pressure at the microphones (1 m):
/// a mezzo-forte strum sits near one oscillator's level.
pub(crate) const VOLTS_PER_PA: f64 = 6.0;

/// Coefficient work (bends, vibrato) runs once a block.
const BLOCK: u32 = 16;

/// A touch's damping (N s/m): a fingertip resting on the string, a palm
/// across the strings, a finger touching a harmonic node, a dead note.
const R_LIFT: f64 = 2.5;
const R_STOP: f64 = 3.0;
/// A harmonic's fingertip, a point resistance (see string.rs): a string
/// loses the most energy into one per pass at R = 2 sqrt(T mu), 0.3-2.1
/// N s/m over these strings (impedance 0.17-1.04); a light touch sits in
/// that range. Far above it the finger reflects like a fret and the parts
/// of the string either side ring on until it lifts.
const R_HARMONIC: f64 = 1.0;
/// How long a harmonic's touching finger stays, s, counted from the start
/// of the quickest stroke: it lifts HARMONIC_HOLD_S - quick_stroke after
/// the string is released (62.5 ms after a fingertip, 70.5 after a pick).
const HARMONIC_HOLD_S: f64 = 0.072;

/// How long a fingertip takes to load the string before it lets go, s:
/// Pavlidou (1997) measured 84-170 ms for a guitarist's finger. The push
/// rises slowly enough that the body barely rings under it (the release
/// step is what rings it).
pub const FINGER_ONSET_S: f64 = 0.100;
/// The same for a plectrum: the quickest stroke, 1.5 ms, as before. No
/// published measurement covers a hand-held flatpick; the nearest, a
/// harpsichord quill's 7.7 ms of sticking (Le Carrou et al. 2013, SMAC:
/// 12 +- 2 ms in all, 36% of it slipping), is a key-driven jack, and on
/// the steel low E it put partials 2-8 8-14 dB under the recordings'.
pub const PICK_ONSET_S: f64 = 0.0015;
/// How far ahead of the beat a song tells the guitar what comes (the
/// longest push), so every push can start early and the string is
/// released on the beat.
pub const LEAD_S: f64 = FINGER_ONSET_S;
/// The quickest stroke, s: the push when there is no time ahead for a
/// longer one (a key played live, a note at the very start of a song, a
/// string plucked again before a full push fits). The release then lands
/// this much after the event.
fn quick_stroke(f: f64) -> f64 {
    0.0015 + 0.008 * f
}
/// How the slip (the contact letting go) shortens as the pluck gets
/// harder, relative to a pluck at velocity 0.6 (the checks' finger pluck),
/// where the slip times below were measured. Once the string starts to leave, it moves away at about
/// F / (2 Z) (a point force let go on a string of impedance Z), and the
/// contact unloads as the string leaves its compression d(F), so the slip
/// takes about 2 Z d(F) / F. A linear contact would make that the same at
/// every force; real contacts stiffen:
///   - fingertip pulp: exponential, F = a (exp(d / d0) - 1), so
///     d = d0 ln(1 + F / a) (Serina, Mote & Rempel 1997, J. Biomech. 30
///     1035: a = 0.05-0.25 N over the pulp's first millimeter or so;
///     Pawluk & Howe 1999 the same shape under dynamic loading);
///   - a plectrum's or a nail's rounded edge on the string: a Hertzian
///     contact, d proportional to F^(2/3).
/// So the slip scales as ln(1 + F/a) / F for flesh and F^(-1/3) for an
/// edge, blended by `gtr_finger` as the other contact numbers are. A soft
/// pluck lets go slowly and sounds darker; a hard one snaps. Kept within
/// a factor of 4 either way (a very soft touch is not a slower slip than
/// a slow pull-away of the finger).
fn release_scale(force: f64, fmax: f64, f: f64) -> f64 {
    const PULP_A: f64 = 0.1;
    let fr = fmax * 0.6f64.powf(1.5);
    let force = force.max(1e-3 * fmax);
    let pulp = ((1.0 + force / PULP_A).ln() / force) / ((1.0 + fr / PULP_A).ln() / fr);
    let edge = (fr / force).powf(1.0 / 3.0);
    ((1.0 - f) * edge + f * pulp).clamp(0.25, 4.0)
}

const R_DEAD: f64 = 6.0;

/// How soft the edge the string slips off is, 0 (a plectrum's, or a
/// fingernail's) .. 1 (a fingertip's flesh), when the song set it apart
/// from the hand (`edge`); else the hand's. A nail is hard and thin like
/// a plectrum: the string leaves its edge in about the plectrum's 80 us
/// over about its 2 mm, while the finger behind it still pushes as long
/// as a finger does (the push, the pull's angle, the resting pad's
/// damping and the force stay the hand's). Flesh lets go over about
/// 0.5 ms (Pavlidou 1997) across Woodhouse's 7.5 mm.
fn soft_edge(finger: f64, edge: Option<f64>) -> f64 {
    edge.unwrap_or(finger).clamp(0.0, 1.0)
}

/// How much a player's fretting press varies note to note, as a share of
/// the neck's normal press, at gtr_human 1.
const PRESS_SCATTER: f64 = 0.33;
/// How long before a picked note the fretting hand leaves the string's
/// last note when it changes frets on that string, s: the old finger eases
/// off (the note stops, as at its end) and the new one lands, so the pick
/// meets a quiet string. Measured on a fingerpicked steel-string recording:
/// the old note's upper partials fall 40-80 ms before the pick at every
/// fret change on one string (G#3 -> G3 on string 3 at 82.84 for 82.89;
/// open B3 -> C#4 on string 2 at 83.60-83.66 for 83.72, 84.56-84.58 for
/// 84.63, 52.64-52.68 for 52.72), with no trace of the new note before it.
/// A finger's push starts earlier than this and moves the hand with it.
const LH_LEAD_S: f64 = 0.05;

/// Keys struck at the same moment sound one string after the other, this far
/// apart, the lowest first: no hand puts six fingers down in one sample, and
/// each new fret is work for the processor. A key struck alone never waits.
const ROLL_S: f64 = 0.0014;
/// Keys let go at the same moment leave their strings one after the other, this
/// many samples apart: each lift is work as well.
const LIFT_GAP: u64 = 64;

/// The palm mute at full `gtr_palm`, near the saddle (N s/m).
const R_PALM: f64 = 12.0;

#[derive(Clone, Copy, Debug)]
enum Action {
    /// The picking hand starts loading string `s`; it lets go `stick`
    /// seconds later. `harm`: a finger touches this fret's node first.
    /// `onset`: the note's time (`onset_key`), for its scatter's seed.
    Pluck { s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stroke: Stroke, stick: f64, onset: i64 },
    Untouch { s: usize, who: Touch },
    /// A chuck: the strumming hand lies across the string.
    Mute { s: usize },
    /// The fretting hand leaves string `s` for fret `fret` ahead of its pick
    /// (LH_LEAD_S): the finger on the old note eases off.
    Prepare { s: usize, fret: f32 },
    /// The key of string `s` went up before its pluck had let go: now the note
    /// ends.
    Lift { s: usize },
}

#[derive(Clone, Copy, Debug, Default)]
struct BendState {
    /// semitones now, where the glide started, its target
    now: f64,
    from: f64,
    to: f64,
    /// glide progress 0..1 and its step a sample
    x: f64,
    inc: f64,
    vib_depth: f64,
    vib_phase: f64,
    /// what the string was last told
    sent: f64,
}

/// How fast a string follows the pitch wheel, which comes in steps.
const WHEEL_S: f64 = 0.01;

pub struct GuitarInstrument {
    sr: f64,
    spec: GuitarSpec,
    p: GtrParams,
    strings: Vec<GString>,
    body: GuitarBody,
    bends: [BendState; STRINGS],
    /// the palm or a stop touching a string (cleared on its next pluck)
    stopped: [bool; STRINGS],
    /// a palm-muted pluck's own palm amount per string (until its next
    /// pluck; 0 = none)
    palm_note: [f32; STRINGS],
    /// a harmonic's touch point (m from the saddle) for the next pluck
    harm_pin: [Option<f64>; STRINGS],
    /// the song set the picking point (`gtr_pos`): it then holds for
    /// harmonics too
    pos_set: bool,
    /// the song set `gtr_edge` (else the edge follows the hand)
    edge_set: bool,
    /// who plays it from a keyboard
    hands: Hands,
    /// what is left of a rolled chord, and when its next finger comes
    fingers: [Option<Move>; STRINGS],
    finger_at: Option<u64>,
    /// the hands' moves, by the sample they happen on
    queue: Vec<(u64, Action)>,
    /// events heard ahead of time (a song's), by the sample they are due
    pending: Vec<(u64, GtrEvent)>,
    /// the sample each string's last scheduled pluck lets go
    released: [u64; STRINGS],
    /// samples rendered
    clock: u64,
    /// the strings' summed vertical force on the bridge, last sample, N
    bridge_fz: f64,
    /// (string, sample its push starts, sample it lets go), every pluck
    #[cfg(test)]
    pub(crate) log: Vec<(usize, u64, u64)>,
    /// the scatter's generator, reseeded from each note's key before its
    /// draws
    rng: Rng,
    /// the guitar's track (its scatter's seed)
    human: super::HumanSeed,
    /// note keys heard lately, their time and how many times each came
    /// (the occurrence index that keeps identical notes apart)
    seen: Vec<(u64, i64, u32)>,
    /// every scatter record, in the order drawn
    #[cfg(test)]
    pub(crate) human_log: Vec<HumanRec>,
    /// every raw draw of the scatter's generator, in order
    #[cfg(test)]
    pub(crate) draws: Vec<f32>,
    n: u32,
    quiet: u32,
    asleep: bool,
}

impl GuitarInstrument {
    pub fn new(spec: &GuitarSpec, sr: f32) -> Self {
        let sr = sr as f64;
        let phys = spec.preset.strings_with(spec.gauge6);
        let neck = spec.preset.neck();
        let strings = (0..STRINGS)
            .map(|i| {
                let mut s = GString::new(phys[i], neck, spec.tuning[i], sr, i);
                if spec.capo > 0 {
                    s.set_fret(spec.capo as f32, FretMove::Place);
                }
                s
            })
            .collect();
        GuitarInstrument {
            sr,
            spec: spec.clone(),
            p: GtrParams::default(),
            strings,
            body: GuitarBody::with_size(spec.preset, sr, spec.mics, spec.body_size),
            bends: [BendState::default(); STRINGS],
            stopped: [false; STRINGS],
            palm_note: [0.0; STRINGS],
            harm_pin: [None; STRINGS],
            pos_set: false,
            edge_set: false,
            hands: Hands::default(),
            fingers: [None; STRINGS],
            finger_at: None,
            queue: Vec::with_capacity(64),
            pending: Vec::with_capacity(64),
            released: [0; STRINGS],
            clock: 0,
            bridge_fz: 0.0,
            #[cfg(test)]
            log: Vec::new(),
            rng: Rng::new(crate::rng::seed(0x6017)),
            human: spec.human,
            seen: Vec::with_capacity(256),
            #[cfg(test)]
            human_log: Vec::new(),
            #[cfg(test)]
            draws: Vec::new(),
            n: 0,
            quiet: 0,
            asleep: true,
        }
    }

    pub fn set_param(&mut self, param: Param, v: f32) -> bool {
        match param {
            Param::GtrPos => {
                self.p.pos = v;
                self.pos_set = true;
            }
            Param::GtrFinger => self.p.finger = v,
            Param::GtrEdge => {
                self.p.edge = v;
                self.edge_set = true;
            }
            Param::GtrPalm => {
                self.p.palm = v;
                for s in 0..STRINGS {
                    self.apply_palm(s);
                }
            }
            Param::GtrAction => {
                self.p.action = v;
                for s in &mut self.strings {
                    s.set_action(v as f64);
                }
            }
            Param::GtrStrum => self.p.strum = v,
            Param::GtrHuman => self.p.human = v,
            Param::GtrVibRate => self.p.vib_rate = v,
            Param::GtrAngle => self.p.angle = Some(v),
            Param::GtrPush => self.p.push = v,
            Param::GtrLoss => {
                for string in &mut self.strings {
                    string.set_loss(v as f64);
                }
            }
            Param::GtrSlide => self.p.slide = v,
            _ => return false,
        }
        true
    }

    /// The palm near the saddle, from the lane or a palm-muted note.
    fn apply_palm(&mut self, s: usize) {
        let amt = self.p.palm.max(self.palm_note[s]).clamp(0.0, 1.0) as f64;
        if self.stopped[s] {
            return;
        }
        if amt > 0.0 {
            // a light mute is the palm's edge just touching the strings at
            // the saddle; a heavier one presses more of the palm on them,
            // further from the saddle (16 mm wide at 16 mm at the old fixed
            // amount 0.6), so it reaches the low partials too
            let x = 0.010 + 0.010 * amt;
            let width = 0.010 + 0.010 * amt;
            self.strings[s].touch(Touch::Palm, x, width, R_PALM * amt);
        } else {
            self.strings[s].untouch(Touch::Palm);
        }
    }

    fn fret_of(&self, fret: f32) -> f32 {
        fret + self.spec.capo as f32
    }

    /// Human scatter, +-1 scaled by `gtr_human`.
    fn jitter(&mut self) -> f64 {
        let d = self.rng.bipolar();
        #[cfg(test)]
        self.draws.push(d);
        d as f64 * self.p.human as f64
    }

    /// Per-note seeding: point the scatter at the note whose
    /// key (its identity apart from the track) is `key`, at `onset`. The
    /// k-th note with the same key and time hashes in k as well. Once per
    /// note, never per sample.
    fn seed_note(&mut self, key: u64, onset: i64) {
        // keys more than 2 s from this note's time are not heard again
        // (a song's notes arrive within LEAD_S of their time)
        self.seen.retain(|e| (e.1 - onset).abs() <= 20_000);
        let key = mix(self.human.track, key);
        let k = match self.seen.iter_mut().find(|e| e.0 == key && e.1 == onset) {
            Some(e) => {
                e.2 += 1;
                e.2 - 1
            }
            None => {
                self.seen.push((key, onset, 1));
                0
            }
        };
        let h = mix(key, k as u64);
        self.rng = Rng::new((h ^ (h >> 32)) as u32);
    }

    /// The press scatter's draw (+-1) for a fret change on string `s` to
    /// fret `f`, now: a hash of the track, the string, the fret and the
    /// time, so an edit to one note leaves every other note's press as it
    /// was.
    fn press_draw(&self, s: usize, f: f32) -> f64 {
        let t = onset_key(self.clock as f64 / self.sr);
        let h = mix(mix(self.human.track, PRESS_TAG), mix(mix(s as u64, f.to_bits() as u64), t as u64));
        Rng::new((h ^ (h >> 32)) as u32).bipolar() as f64
    }

    fn wake(&mut self) {
        self.asleep = false;
        self.quiet = 0;
    }

    /// An event that happens now.
    pub fn event(&mut self, ev: &GtrEvent) {
        self.event_ahead(ev, 0.0);
    }

    /// A song's event: `ahead` as `event_ahead`, `at` the song time it is
    /// due, s (its notes' identity for their scatter, so the scatter does
    /// not hang on when the guitar last fell silent).
    pub fn event_song(&mut self, ev: &GtrEvent, ahead: f64, at: f64) {
        self.event_at(ev, ahead, Some(at));
    }

    /// An event due `ahead` seconds from now (a song tells the guitar
    /// `LEAD_S` early): a pluck's push starts before it, so the string is
    /// released when it is due; the rest wait their time. The fretting
    /// hand's moves on a plucked string due by its pluck happen as the
    /// push starts (the finger is down before the string is pulled).
    pub fn event_ahead(&mut self, ev: &GtrEvent, ahead: f64) {
        self.event_at(ev, ahead, None);
    }

    fn event_at(&mut self, ev: &GtrEvent, ahead: f64, at: Option<f64>) {
        self.wake();
        let due = self.clock + (ahead * self.sr).round() as u64;
        // (off a song: the guitar's own clock)
        let onset = onset_key(at.unwrap_or(self.clock as f64 / self.sr + ahead));
        match *ev {
            GtrEvent::Pluck { s, vel, up, dead, harm, palm, stroke } => {
                self.schedule_pluck(s as usize % STRINGS, vel, up, dead, harm, palm, stroke, due, onset, true);
            }
            GtrEvent::Strum { frets, vel, up, top, chuck, stroke } => {
                self.strum(frets, vel, up, top, chuck, stroke, due, onset)
            }
            _ => self.pending.push((due, ev.clone())),
        }
    }

    /// The hand a stroke is played with, 0 plectrum .. 1 fingertip.
    fn finger(&self, stroke: Stroke) -> f64 {
        stroke.finger.unwrap_or(self.p.finger).clamp(0.0, 1.0) as f64
    }

    /// How soft the edge is that the string slips off (`soft_edge`).
    fn edge(&self, stroke: Stroke) -> f64 {
        let set = stroke.edge.or(self.edge_set.then_some(self.p.edge));
        soft_edge(self.finger(stroke), set.map(|e| e as f64))
    }

    /// The picking hand: a push on string `s` that lets go at `due` (or
    /// as soon after as the quickest stroke allows).
    #[allow(clippy::too_many_arguments)]
    /// `hand`: a note of its own (not one string of a strum), so the
    /// fretting hand changes to it ahead of the pick (LH_LEAD_S).
    fn schedule_pluck(&mut self, s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stroke: Stroke, due: u64, note_at: i64, hand: bool) {
        let f = self.finger(stroke);
        // the push: the string's deflection at release over the speed the
        // hand moves. Pavlidou's 84-170 ms is a slow, deliberate classical
        // stroke; a fast thumb in a running bass lets go of a ringing
        // string within ~15-25 ms (its dip in a recording), so a song may
        // set the stroke's length itself (`gtr_push`)
        let push = stroke.push.unwrap_or(self.p.push) as f64;
        let push = if push > 0.0 {
            push.clamp(PICK_ONSET_S, LEAD_S)
        } else {
            (1.0 - f) * PICK_ONSET_S + f * FINGER_ONSET_S
        };
        let onset = (push * self.sr).round() as u64;
        let quick = (quick_stroke(f) * self.sr).round() as u64;
        // not before now, nor before the string's last pluck has let go
        let free = self.clock.max(self.released[s]);
        let start = free.max(due.saturating_sub(onset));
        let release = due.max(start + quick);
        // the slip, and a sample's room, before the next push may start
        // (the slip as pluck_now will make it, at the softest the hand's
        // 6% scatter can make this pluck; off the edge the string slips from)
        let edge = self.edge(stroke);
        let fmax = 4.0 - 1.0 * f;
        let soft = fmax * (0.94 * vel as f64).clamp(0.0, 1.0).powf(1.5);
        let slip = ((0.00008 + 0.0004 * edge) * release_scale(soft, fmax, edge) * self.sr).ceil() as u64;
        self.released[s] = release + slip + 1;
        // the fretting hand's moves on this string up to the beat come
        // first: the finger is down before the string is pulled
        let mut placed = None;
        for e in self.pending.iter_mut() {
            if e.0 > start && e.0 <= due && on_string(&e.1, s) {
                e.0 = start;
                if let GtrEvent::Fret { fret, how: FretMove::Place, .. } = e.1 {
                    placed = Some(fret);
                }
            }
        }
        // a new fret on this string: the hand leaves the old note ahead of
        // the pick (only where the string has sounded that long already, and
        // the push itself starts later)
        if let (true, false, None, Some(fret)) = (hand, dead, harm, placed) {
            let at = due.saturating_sub((LH_LEAD_S * self.sr).round() as u64);
            if at > free && at < start {
                self.queue.push((at, Action::Prepare { s, fret }));
            }
        }
        let stick = (release - start) as f64 / self.sr;
        #[cfg(test)]
        self.log.push((s, start, release));
        self.queue.push((start, Action::Pluck { s, vel, up, dead, harm, palm, stroke, stick, onset: note_at }));
    }

    fn apply(&mut self, ev: &GtrEvent) {
        match *ev {
            GtrEvent::Nop => {}
            GtrEvent::Fret { s, fret, how } => {
                let s = s as usize % STRINGS;
                self.bends[s] = BendState { sent: self.bends[s].sent, ..Default::default() };
                self.strings[s].untouch(Touch::Finger);
                if fret < 0.0 {
                    self.strings[s].set_fret(-1.0, FretMove::Place);
                } else {
                    let f = self.fret_of(fret);
                    // a player presses a little harder or softer each time:
                    // a third of the press either way at gtr_human 1 (an
                    // assumption), about +-1 cent at the low frets
                    let m = 1.0 + PRESS_SCATTER * self.press_draw(s, f) * self.p.human as f64;
                    self.strings[s].set_press(m.max(0.0));
                    self.strings[s].set_fret(f, how);
                }
            }
            GtrEvent::Slide { s, fret, secs } => {
                let f = self.fret_of(fret);
                // the hand takes at most gtr_slide seconds (half the
                // segment otherwise)
                let secs = secs.min(self.p.slide as f64).max(0.005);
                self.strings[s as usize % STRINGS].slide_to(f, secs);
            }
            // (plucks and strums are scheduled as they are heard)
            GtrEvent::Pluck { .. } | GtrEvent::Strum { .. } => unreachable!("plucks are scheduled, not pending"),
            GtrEvent::Bend { s, semis, secs } => {
                let b = &mut self.bends[s as usize % STRINGS];
                b.from = b.now;
                b.to = semis as f64;
                b.x = 0.0;
                b.inc = 1.0 / (secs.max(1e-3) * self.sr);
            }
            GtrEvent::Vibrato { s, depth } => {
                let b = &mut self.bends[s as usize % STRINGS];
                b.vib_depth = depth as f64;
            }
            GtrEvent::Damp { s, how } => {
                let all = s == 255;
                for i in 0..STRINGS {
                    if all || i == s as usize % STRINGS {
                        self.damp(i, how);
                    }
                }
            }
        }
    }

    /// A note ends or the hand stops strings.
    fn damp(&mut self, s: usize, how: DampHow) {
        self.bends[s].vib_depth = 0.0;
        let st = &mut self.strings[s];
        match how {
            DampHow::Lift => {
                let fret = st.fret();
                let cap = self.spec.capo as f32;
                if fret > cap + 0.01 {
                    // the finger eases off: the string leaves the fret and
                    // the fingertip lies on it, just behind the fret
                    let x = st.length() + 0.006;
                    st.set_fret(cap, FretMove::Place);
                    st.touch(Touch::Finger, x, 0.012, R_LIFT);
                } else {
                    // an open string: a free finger of the fretting hand
                    let x = st.length() * 0.8;
                    st.touch(Touch::Finger, x, 0.012, R_LIFT);
                }
            }
            DampHow::Lean(a) => {
                if a > 0.0 {
                    // a point dashpot drains mode k by R sin^2(k pi x / L)
                    // / (mu L): at 3/4 of the length from the saddle the 2nd
                    // partial goes twice as fast as the 1st and the 5th as the
                    // 1st (the recording's open D#4 under a hovering hand)
                    let x = 0.75 * st.length();
                    let r = a as f64 * st.impedance();
                    st.touch(Touch::Finger, x, 0.010, r);
                } else {
                    st.untouch(Touch::Finger);
                }
            }
            DampHow::Palm => {
                let x = st.scale() * 0.12;
                st.touch(Touch::Palm, x, 0.03, R_STOP);
                self.stopped[s] = true;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pluck_now(&mut self, s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stroke: Stroke, stick: f64, onset: i64) {
        self.palm_note[s] = palm;
        if let Some(h) = harm {
            // a finger touches the node over the fret and lifts as soon
            // as the string is away
            let scale = self.strings[s].scale();
            let x = scale * 2f64.powf(-(self.fret_of(h) as f64) / 12.0);
            self.strings[s].touch(Touch::Harmonic, x, 0.004, R_HARMONIC);
            let f = self.finger(stroke);
            let lift = self.clock + ((stick + HARMONIC_HOLD_S - quick_stroke(f)) * self.sr).round() as u64;
            self.queue.push((lift, Action::Untouch { s, who: Touch::Harmonic }));
            self.harm_pin[s] = Some(x);
        }
        if self.stopped[s] {
            self.stopped[s] = false;
            self.strings[s].untouch(Touch::Palm);
        }
        // the fretting finger that rested on the string to end the last
        // note is the one now on the new fret (or clear of the string): it
        // has left before the pick pulls, not 3 ms after the push starts (a
        // plectrum's push is 1.5 ms: the old ramp left it half on the
        // string through the pluck, -4 dB on the fundamental, -10 on h2)
        self.strings[s].lift_now(Touch::Finger);
        self.apply_palm(s);
        let scale = self.strings[s].scale();
        if dead {
            // the fretting hand lies on the string: a thud, no pitch
            let x = (self.strings[s].length() - 0.02).max(0.3 * scale);
            self.strings[s].touch(Touch::Mute, x, 0.015, R_DEAD);
        } else if self.strings[s].fret() >= 0.0 {
            self.strings[s].untouch(Touch::Mute);
        }
        let f = self.finger(stroke);
        // the note: this string, at this time, at the fret it now stands at
        let fret = self.strings[s].fret();
        self.seed_note(mix(mix(PLUCK_TAG, s as u64), mix(onset as u64, fret.to_bits() as u64)), onset);
        let vel = (vel as f64 * (1.0 + 0.06 * self.jitter())).clamp(0.0, 1.0);
        // the plectrum pulls almost along the top, a little into it; the
        // fingertip pulls up and away (free stroke, ~45 degrees)
        let pick_angle = if up { 0.3 } else { -0.3 };
        // unless the song says how the stroke goes: a thumb's rest stroke
        // or a slap pushes the string into the top, toward the frets
        let angle = match stroke.angle.or(self.p.angle) {
            Some(deg) => (deg as f64).to_radians(),
            None => pick_angle * (1.0 - f) + 0.75 * f,
        };
        // the edge the string slips off: flesh, or a nail as hard and thin
        // as a plectrum (`soft_edge`)
        let soft = self.edge(stroke);
        let width = 0.002 + 0.0075 * soft;
        let x = match self.harm_pin[s] {
            // a harmonic: the player picks where the sounded mode moves,
            // its antinode nearest the bridge, L/(2N) (unless the song set
            // the picking point)
            Some(xt) if !self.pos_set && stroke.pos.is_none() => {
                let l = self.strings[s].length();
                let n = sounded_mode(xt, l);
                let x = l / (2.0 * n as f64) + 0.004 * self.jitter();
                assert!(
                    x > width,
                    "string {}: harmonic mode {n} has its antinode {:.1} mm from the bridge, \
                     under the {:.1} mm contact; set gtr_pos to pick it elsewhere",
                    s + 1,
                    1e3 * x,
                    1e3 * width
                );
                x
            }
            _ => (stroke.pos.unwrap_or(self.p.pos) as f64 * scale + 0.004 * self.jitter()).clamp(0.02, 0.5 * self.strings[s].length()),
        };
        #[cfg(test)]
        self.human_log.push(HumanRec::Pluck { s, onset, fret, vel, x });
        let fmax = 4.0 - 1.0 * f;
        let force = fmax * vel.powf(1.5);
        let spec = PluckSpec {
            x,
            force,
            angle,
            // contact width: a plectrum's edge to a fingertip (Woodhouse
            // 2012 uses 7.5 mm for the finger)
            width,
            // stick: the push, scheduled so the string lets go on the beat
            // (schedule_pluck)
            t_stick: stick,
            // slip: ~0.5 ms off a fingertip (Pavlidou 1997), ~80 us off a
            // plectrum's or a nail's edge, at a mezzo-forte force; harder
            // plucks let go faster (release_scale, by the edge's contact)
            t_release: (0.00008 + 0.0004 * soft) * release_scale(force, fmax, soft),
            r_contact: 0.3 + 1.7 * f,
        };
        self.strings[s].pluck(spec);
        // a harmonic: the touching finger holds the string still at the
        // node while the pluck pulls it (a contact, not only a damper), so
        // the string leaves with a kink there and its energy lies in the
        // modes with a node at the touch. The finger's reaction is the
        // static one: F G(x_t, x_p) / G(x_t, x_t), G the string's Green's
        // function, x(L - x') / (T L) for x <= x'.
        if let Some(xt) = self.harm_pin[s].take() {
            let l = self.strings[s].length();
            let xp = spec.x;
            let ratio = if xp <= xt { xp / xt } else { (l - xp) / (l - xt) };
            self.strings[s].pluck(PluckSpec {
                x: xt,
                force: -ratio * spec.force,
                width: 0.004,
                r_contact: 0.0,
                ..spec
            });
        }
    }

    /// A strum: the pick crosses the strings in turn.
    #[allow(clippy::too_many_arguments)]
    fn strum(&mut self, frets: [Option<f32>; STRINGS], vel: f32, up: bool, top: u8, chuck: bool, stroke: Stroke, due: u64, onset: i64) {
        // the strings the pick meets, in turn (index 0 = string 1): a down
        // strum starts at the shape's lowest sounding one
        let low = (0..STRINGS).rev().find(|&i| frets[i].is_some()).unwrap_or(STRINGS - 1);
        let reach = (top as usize).clamp(1, STRINGS);
        let n = if up { reach } else { reach.min(low + 1) };
        // the strum: its time, direction, reach and shape
        let mut key = mix(mix(STRUM_TAG, onset as u64), (up as u64) | ((chuck as u64) << 1) | ((top as u64) << 8));
        for f in frets {
            key = mix(key, f.map_or(u64::MAX, |f| f.to_bits() as u64));
        }
        self.seed_note(key, onset);
        // the sweep: `gtr_strum` across six strings, a harder strum faster
        let sweep = self.p.strum as f64 * (n as f64 - 1.0) / 5.0
            * (1.15 - 0.3 * vel as f64)
            * (1.0 + 0.15 * self.jitter());
        #[cfg(test)]
        let mut gaps = Vec::new();
        let mut t = 0.0;
        for k in 0..n {
            let s = if up { k } else { low - k };
            let dead = chuck || frets[s].is_none();
            // the pick loses a little to each string it crosses
            let v = vel * (1.0 - 0.15 * k as f32 / (n.max(2) - 1) as f32);
            let at = due + (t * self.sr) as u64;
            self.schedule_pluck(s, v, up, dead, None, 0.0, stroke, at, onset, false);
            if chuck {
                // the hand lies across the string as the push starts
                let start = self.queue.last().map_or(at, |q| q.0);
                self.queue.push((start, Action::Mute { s }));
            }
            let gap = sweep / (n.max(2) - 1) as f64;
            let gap = (gap * (1.0 + 0.25 * self.jitter())).max(0.0);
            #[cfg(test)]
            gaps.push(gap);
            t += gap;
        }
        #[cfg(test)]
        self.human_log.push(HumanRec::Strum { onset, sweep, gaps });
    }

    // --- keys (MIDI and plain notes) --------------------------------------

    /// A key without a string: the hands choose one when the next sample is
    /// due (hands.rs).
    pub fn note_on(&mut self, key: u8, _hz: f64, vel: f32) {
        self.wake();
        self.hands.press(key, vel);
    }

    pub fn note_off(&mut self, key: u8) {
        self.hands.lift(key);
    }

    pub fn bend_key(&mut self, key: u8, semitones: f32, seconds: f32) {
        for s in 0..STRINGS {
            if self.hands.key(s) == Some(key) {
                self.event(&GtrEvent::Bend { s: s as u8, semis: semitones, secs: seconds as f64 });
            }
        }
    }

    /// The player's wheels and switches.
    pub fn gesture(&mut self, gesture: Gesture) {
        self.hands.set(gesture);
        for s in 0..STRINGS {
            if self.hands.key(s).is_some() {
                let (semis, depth) = self.hands.sway(s);
                self.apply(&GtrEvent::Bend { s: s as u8, semis, secs: WHEEL_S });
                self.apply(&GtrEvent::Vibrato { s: s as u8, depth });
            }
        }
    }

    /// The keys that moved since the last sample take their strings.
    fn move_hands(&mut self) {
        let open = std::array::from_fn(|s| (self.spec.tuning[s] + self.spec.capo as f32).round());
        let moves = self.hands.moves(&open);
        let chord = moves.iter().flatten().filter(|&&to| to != Move::Lift).count() > 1;
        let mut lifts = 0;
        for (s, to) in moves.into_iter().enumerate() {
            let Some(to) = to else { continue };
            // (what this string still waits for comes first)
            if let Some(waiting) = self.fingers[s].take() {
                self.make(s, waiting);
            }
            if to == Move::Lift {
                self.lift(s, self.clock + lifts * LIFT_GAP);
                lifts += 1;
            } else if chord {
                self.fingers[s] = Some(to);
            } else {
                self.make(s, to);
            }
        }
        if chord && self.finger_at.is_none() {
            self.finger_at = Some(self.clock);
        }
    }

    /// The next finger of a rolled chord.
    fn roll(&mut self) {
        let next = (0..STRINGS).rev().find_map(|s| Some((s, self.fingers[s].take()?)));
        // (never two in one buffer of 64, whatever the sample rate)
        self.finger_at = next.map(|_| self.clock + (ROLL_S * self.sr).round().max(64.0) as u64);
        if let Some((s, to)) = next {
            self.make(s, to);
        }
    }

    /// The note on string `s` ends at sample `at`, or once its pluck has let go:
    /// a pluck still under way would take the damping finger off the string
    /// again and leave it ringing.
    fn lift(&mut self, s: usize, at: u64) {
        self.stay(s);
        match at.max(self.released[s]) {
            at if at > self.clock => self.queue.push((at, Action::Lift { s })),
            _ => self.damp(s, DampHow::Lift),
        }
    }

    /// No lift waits for string `s` any more.
    fn stay(&mut self, s: usize) {
        self.queue.retain(|q| !matches!(q.1, Action::Lift { s: waiting } if waiting == s));
    }

    /// One finger does what it has to.
    fn make(&mut self, s: usize, to: Move) {
        if to == Move::Lift {
            return self.lift(s, self.clock);
        }
        // (a note that was still to end doesn't take the new one's finger away)
        self.stay(s);
        // The string has the wheels' bend before the finger comes: no note
        // glides there, and it is worked out once.
        let (semis, depth) = self.hands.sway(s);
        self.strings[s].set_bend(semis as f64);
        self.bends[s].sent = semis as f64;
        let i = s as u8;
        match to {
            Move::Pluck { fret, .. } => self.apply(&GtrEvent::Fret { s: i, fret, how: FretMove::Place }),
            Move::Hammer { fret, vel } => self.apply(&GtrEvent::Fret { s: i, fret, how: FretMove::HammerForce(force(vel)) }),
            Move::Pull { fret, vel } => self.apply(&GtrEvent::Fret { s: i, fret, how: FretMove::PullForce(force(vel)) }),
            Move::Slide { fret } => self.apply(&GtrEvent::Slide { s: i, fret, secs: self.p.slide as f64 }),
            Move::Lift => {}
        }
        // (a new fret lets go of a bend; the wheels hold on to it)
        let bend = &mut self.bends[s];
        (bend.now, bend.inc) = (semis as f64, 0.0);
        self.apply(&GtrEvent::Vibrato { s: i, depth });
        if let Move::Pluck { vel, .. } = to {
            self.event(&GtrEvent::pluck(i, vel));
        }
    }

    /// The strings' summed vertical force on the bridge in the sample just
    /// rendered, N (for measuring the sound chain: force, body, microphones).
    pub fn bridge_force(&self) -> f64 {
        self.bridge_fz
    }

    pub fn is_silent(&self) -> bool {
        self.asleep
    }

    /// One stereo sample, volts.
    pub fn render(&mut self) -> (f32, f32) {
        if self.asleep {
            self.clock += 1;
            return (0.0, 0.0);
        }
        if self.hands.waiting() {
            self.move_hands();
        }
        if self.finger_at.is_some_and(|at| at <= self.clock) {
            self.roll();
        }
        // what the song said is due now, in the order it said it
        while let Some(i) = self.pending.iter().position(|e| e.0 <= self.clock) {
            let (_, ev) = self.pending.remove(i);
            self.apply(&ev);
        }
        // then the hands' scheduled moves
        if self.queue.iter().any(|q| q.0 <= self.clock) {
            let now = self.clock;
            let mut i = 0;
            while i < self.queue.len() {
                if self.queue[i].0 <= now {
                    let (_, a) = self.queue.remove(i);
                    match a {
                        Action::Pluck { s, vel, up, dead, harm, palm, stroke, stick, onset } => {
                            self.pluck_now(s, vel, up, dead, harm, palm, stroke, stick, onset)
                        }
                        Action::Untouch { s, who } => self.strings[s].untouch(who),
                        Action::Lift { s } => self.damp(s, DampHow::Lift),
                        Action::Mute { s } => {
                            let x = 0.5 * self.strings[s].scale();
                            self.strings[s].touch(Touch::Mute, x, 0.06, R_DEAD);
                        }
                        Action::Prepare { s, fret } => {
                            // still on another fret (or open): that finger
                            // eases off and lies on the string, as at a
                            // note's end; the new one presses as the push
                            // starts
                            let now = self.strings[s].fret();
                            if now >= 0.0 && (now - self.fret_of(fret)).abs() > 0.01 {
                                self.damp(s, DampHow::Lift);
                            }
                        }
                    }
                } else {
                    i += 1;
                }
            }
        }
        self.clock += 1;
        // bends and vibrato, once a block
        if self.n % BLOCK == 0 {
            let dt = BLOCK as f64 / self.sr;
            let rate = self.p.vib_rate as f64;
            for s in 0..STRINGS {
                let b = &mut self.bends[s];
                if b.x < 1.0 && b.inc > 0.0 {
                    b.x = (b.x + b.inc * BLOCK as f64).min(1.0);
                    let e = 0.5 - 0.5 * (std::f64::consts::PI * b.x).cos();
                    b.now = b.from + (b.to - b.from) * e;
                }
                let mut semis = b.now;
                if b.vib_depth > 0.0 || b.vib_phase != 0.0 {
                    b.vib_phase += rate * dt;
                    if b.vib_depth == 0.0 && b.vib_phase.fract() < rate * dt {
                        b.vib_phase = 0.0;
                    }
                    b.vib_phase = b.vib_phase.fract();
                    // a steel-string vibrato is a small repeated bend: up only
                    semis += b.vib_depth * (0.5 - 0.5 * (std::f64::consts::TAU * b.vib_phase).cos());
                }
                if (semis - b.sent).abs() > 1e-5 {
                    b.sent = semis;
                    self.strings[s].set_bend(semis);
                }
            }
        }
        self.n = self.n.wrapping_add(1);

        // 1. the strings push on the bridge
        let mut f = [(0.0, 0.0); STRINGS];
        let mut w = [(0.0, 0.0); STRINGS];
        for s in 0..STRINGS {
            w[s] = self.body.bridge(s);
            f[s] = self.strings[s].bridge_force(w[s].0, w[s].1);
        }
        self.bridge_fz = f.iter().map(|x| x.0).sum();
        // 2. the body moves
        self.body.step(&f);
        // 3. the strings feel the bridge move
        for s in 0..STRINGS {
            let (az, ay) = self.body.accel(s);
            self.strings[s].step(w[s].0, w[s].1, az, ay);
        }
        let (l, r) = self.body.out();

        // sleep once everything has died away and nothing is pending
        if self.n % 256 == 0 {
            let e: f64 = self.strings.iter().map(|s| s.energy()).sum();
            if e < 1e-13 && self.queue.is_empty() && self.pending.is_empty() && (l.abs() + r.abs()) < 1e-7 {
                self.quiet += 1;
                if self.quiet > 8 {
                    self.asleep = true;
                }
            } else {
                self.quiet = 0;
            }
        }
        ((l * VOLTS_PER_PA) as f32, (r * VOLTS_PER_PA) as f32)
    }
}

/// Domain tags: a pluck's key and a strum's never meet.
const PLUCK_TAG: u64 = 0x706c_7563_6b00_0001;
const STRUM_TAG: u64 = 0x7374_7275_6d00_0002;
const PRESS_TAG: u64 = 0x7072_6573_7300_0003;

/// A note's time as its key holds it: song seconds to 0.1 ms (the same at
/// any sample rate).
fn onset_key(t: f64) -> i64 {
    (t * 1e4).round() as i64
}

/// Fold `x` into the hash `h` (splitmix64's finalizer).
fn mix(h: u64, x: u64) -> u64 {
    let mut z = (h ^ x).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// One note's scatter as drawn (tests compare them across edits).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HumanRec {
    /// a pluck: its string, time, fret, and the force (velocity) and
    /// picking point the scatter gave it
    Pluck { s: usize, onset: i64, fret: f32, vel: f64, x: f64 },
    /// a strum: its time, sweep and the gaps between its strings
    Strum { onset: i64, sweep: f64, gaps: Vec<f64> },
}

/// The mode a harmonic touch at `xt` (m from the saddle) sounds on a
/// vibrating length `l`: the lowest N with a node k l / N under the
/// fingertip's pad (within half its 4 mm of the touch).
pub(crate) fn sounded_mode(xt: f64, l: f64) -> u32 {
    assert!(xt > 0.0 && xt < l, "harmonic touch at {xt} m on a {l} m string");
    let mut n = 2u32;
    loop {
        let k = (xt * n as f64 / l).round();
        if k >= 1.0 && (xt - k * l / n as f64).abs() < 0.002 {
            return n;
        }
        n += 1;
    }
}

/// Whether `ev` moves string `s` (the fretting hand's moves and damps
/// that go with a pluck on it).
fn on_string(ev: &GtrEvent, s: usize) -> bool {
    match *ev {
        GtrEvent::Fret { s: t, .. } | GtrEvent::Slide { s: t, .. } | GtrEvent::Damp { s: t, .. } => t as usize % STRINGS == s && t != 255,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{parse_song_text, render_offline, EventKind};
    use std::collections::BTreeMap;

    const SR: f64 = 48000.0;

    /// A song's first track (a guitar) through the instrument as the
    /// engine sends it: its scatter records and raw draws.
    fn play(text: &str) -> (Vec<HumanRec>, Vec<f32>) {
        let song = parse_song_text(text).unwrap();
        let crate::physical::InstrumentKind::Guitar(spec) = &song.instruments[0].kind else {
            panic!("not a guitar")
        };
        let mut g = GuitarInstrument::new(spec, SR as f32);
        let end = song.events.iter().map(|e| e.at()).fold(0.0, f64::max) + 0.2;
        let mut next = 0;
        for i in 0..(end * SR) as usize {
            let t = i as f64 / SR;
            while next < song.events.len() && song.events[next].time <= t {
                match &song.events[next].kind {
                    EventKind::Guitar { ev, ahead, at, .. } => g.event_song(ev, *ahead, *at),
                    EventKind::Param { param, value, .. } => {
                        g.set_param(*param, *value);
                    }
                    _ => {}
                }
                next += 1;
            }
            g.render();
        }
        (g.human_log, g.draws)
    }

    /// Each note's scatter by its identity (kind, string, time, fret, k-th
    /// of that key), its values as bits.
    fn by_note(log: &[HumanRec]) -> BTreeMap<(u8, usize, i64, u32, usize), Vec<u64>> {
        let mut m = BTreeMap::new();
        for r in log {
            let (id, v) = match r {
                HumanRec::Pluck { s, onset, fret, vel, x } => {
                    ((0, *s, *onset, fret.to_bits(), 0), vec![vel.to_bits(), x.to_bits()])
                }
                HumanRec::Strum { onset, sweep, gaps } => {
                    let mut v = vec![sweep.to_bits()];
                    v.extend(gaps.iter().map(|g| g.to_bits()));
                    ((1, 0, *onset, 0, 0), v)
                }
            };
            let mut id = id;
            while m.contains_key(&id) {
                id.4 += 1;
            }
            m.insert(id, v);
        }
        m
    }

    /// The notes whose scatter differs between two renders: present in
    /// one only, or with other values.
    fn changed(a: &[HumanRec], b: &[HumanRec]) -> Vec<(u8, usize, i64, u32, usize)> {
        let (a, b) = (by_note(a), by_note(b));
        let mut out: Vec<_> = a.keys().chain(b.keys()).filter(|k| a.get(k) != b.get(k)).copied().collect();
        out.sort();
        out.dedup();
        out
    }

    const BASE: &str = "3/5:0.5 2/7:0.5 R:0.5 1/5:0.5 Am:2=d.du 4/2:0.5 3/2:0.5 5/2:0.5 4/2:0.5 G:2=dudu 2/8:0.5 1/0:0.5 6/3:1";

    fn song(tokens: &str) -> String {
        format!("bpm 120\ntrack g guitar=steel\n{tokens}\n")
    }

    /// A lift releases the fret. The next visit to the same fret must
    /// put the finger back, even if no other fret intervened.
    #[test]
    fn refret_after_lift() {
        let (log, _) = play(&song("2/3:0.25 R:0.25 2/3:0.25 3/2:0.25 2/3:0.25"));
        let frets: Vec<_> = log.iter().filter_map(|r| match r {
            HumanRec::Pluck { s: 1, fret, .. } => Some(*fret),
            _ => None,
        }).collect();
        assert_eq!(frets, [3.0, 3.0, 3.0]);
    }

    /// Editing exactly one note (adding one in a rest, removing one,
    /// changing one's fret, changing one's velocity) leaves every other
    /// note's scatter (force, picking point, strum sweep and gaps)
    /// bit-identical.
    #[test]
    fn one_edited_note_changes_only_its_own_scatter() {
        let (base, _) = play(&song(BASE));
        let plucks = base.iter().filter(|r| matches!(r, HumanRec::Pluck { .. })).count();
        let strums = base.iter().filter(|r| matches!(r, HumanRec::Strum { .. })).count();
        assert!(plucks > 20 && strums >= 5, "{plucks} plucks, {strums} strums");
        // the edit and the note it touches (seconds, string index; a beat
        // is 0.5 s)
        let edits: [(&str, String, (f64, usize)); 4] = [
            ("add", BASE.replacen("R:0.5", "5/3:0.5", 1), (0.5, 4)),
            ("remove", BASE.replacen("2/7:0.5", "R:0.5", 1), (0.25, 1)),
            ("change fret", BASE.replacen("3/5:0.5", "3/7:0.5", 1), (0.0, 2)),
            ("change velocity", BASE.replacen("1/5:0.5", "1/5:0.5@0.4", 1), (0.75, 0)),
        ];
        for (what, tokens, (t, s)) in edits {
            assert_ne!(tokens, BASE);
            let (edited, _) = play(&song(&tokens));
            let diff = changed(&base, &edited);
            let want = vec![(s, onset_key(t))];
            let got: Vec<(usize, i64)> = diff.iter().map(|k| (k.1, k.2)).collect();
            assert!(diff.iter().all(|k| k.0 == 0), "{what}: a strum's scatter moved: {diff:?}");
            let mut g = got.clone();
            g.dedup();
            assert_eq!(g, want, "{what}: the notes whose scatter changed: {diff:?}");
            println!("{what}: {} of {} notes changed, only the edited one", diff.len(), by_note(&base).len());
        }
    }

    /// A stroke does for one note what the same knobs on the track do, to
    /// the bit: each field alone, all together, on a harmonic and a strum too.
    #[test]
    fn a_stroke_plays_as_the_tracks_knobs_would() {
        let render = |head: &str, knobs: &str, mark: &str| -> Vec<(f32, f32)> {
            let text = format!("bpm 120\ntail 0.5\n{head}track g guitar{knobs}\n6/0:1{mark} 3/12*:0.5{mark} C:1{mark}\n");
            render_offline(&parse_song_text(&text).unwrap(), SR as f32).collect()
        };
        let plain = render("", "", "");
        let all = "finger=0.6 edge=0.3 pos=0.25 angle=-15 push=0.02";
        for fields in all.split(' ').chain([all]) {
            let knobs: String = fields.split(' ').map(|f| format!(" gtr_{f}")).collect();
            let track = render("", &knobs, "");
            assert!(track != plain, "{fields}: the knobs do nothing here");
            assert!(render(&format!("stroke thumb {fields}\n"), "", "'thumb") == track, "{fields}");
        }
    }

    /// Thumb and nail at the same moment on one guitar: each string is
    /// plucked where its own stroke says, as on a track set to that point.
    /// A note without a stroke keeps the track's.
    #[test]
    fn two_strokes_at_once() {
        let x = |text: &str, string: usize| -> f64 {
            let plucked = |r: &HumanRec| match r {
                HumanRec::Pluck { s, x, .. } if *s == string => Some(*x),
                _ => None,
            };
            play(text).0.iter().find_map(plucked).unwrap()
        };
        let both = "bpm 120\nstroke thumb pos=0.3\nstroke nail pos=0.1\n\
                    track g guitar gtr_human=0 gtr_pos=0.2\n>1 6/0:1'thumb >1 1/0:1'nail >1 4/0:1\n";
        for (string, pos) in [(5, 0.3), (0, 0.1), (3, 0.2)] {
            let alone = format!("bpm 120\ntrack g guitar gtr_human=0 gtr_pos={pos}\n>1 {}/0:1\n", string + 1);
            assert_eq!(x(both, string), x(&alone, string), "string {}", string + 1);
        }
    }

    /// Two notes with one key (one string, one time, one fret, written
    /// twice with a seek) still get scatter of their own, the same in
    /// every render.
    #[test]
    fn identical_notes_differ_deterministically() {
        let text = song("1/0:1 2/1:1 >0 1/0:1 >1 2/1:1");
        let (a, _) = play(&text);
        let (b, _) = play(&text);
        assert_eq!(by_note(&a), by_note(&b));
        let xs: Vec<(usize, i64, u64)> = a
            .iter()
            .filter_map(|r| match r {
                HumanRec::Pluck { s, onset, x, .. } => Some((*s, *onset, x.to_bits())),
                _ => None,
            })
            .collect();
        assert_eq!(xs.len(), 4, "{xs:?}");
        for s in [0, 1] {
            let same: Vec<_> = xs.iter().filter(|p| p.0 == s).collect();
            assert_eq!(same.len(), 2);
            assert_eq!(same[0].1, same[1].1, "one time");
            assert_ne!(same[0].2, same[1].2, "string {}: the twin notes drew the same scatter", s + 1);
        }
    }

    /// The sound: a note added in a first passage leaves a second one (after
    /// a stop and four seconds' rest) as it was, to the residue of the
    /// stopped strings.
    #[test]
    fn an_added_note_leaves_later_audio_alone() {
        let a = "3/5:0.5 2/7:0.5 R:0.5 1/5:0.5 Am:2=d.du X:1 R:8 1/0:0.5 2/1:0.5 3/2:0.5 4/2:0.5 C:2=d.du";
        let b = a.replacen("R:0.5", "5/3:0.5", 1);
        // the second passage: from beat 13 (6.5 s), its pushes from 6.4 s
        let from = (6.4 * SR) as usize;
        let diff = || -> (f64, f64) {
            let r = |t: &str| -> Vec<f32> {
                let s = parse_song_text(&format!("tail 1\n{}", song(t))).unwrap();
                render_offline(&s, SR as f32).map(|(l, r)| 0.5 * (l + r)).collect()
            };
            let (x, y) = (r(a), r(&b));
            assert_eq!(x.len(), y.len());
            let peak = x[from..].iter().fold(0.0f64, |m, &v| m.max(v.abs() as f64));
            let d = x[from..].iter().zip(&y[from..]).fold(0.0f64, |m, (&p, &q)| m.max((p - q).abs() as f64));
            (d, peak)
        };
        let (dn, pn) = diff();
        let db = |d: f64, p: f64| 20.0 * (d.max(1e-30) / p).log10();
        println!("second passage, max |a-b| under its peak: {:.1} dB", db(dn, pn));
        assert!(pn > 1e-3, "the second passage sounds: {pn}");
        assert!(db(dn, pn) < -80.0, "the later passage moved");
    }

    /// Six keys go up at one moment: one string is let go at once, each next one
    /// in a later buffer of 64. The same chord again meanwhile rings whole.
    #[test]
    fn a_chord_is_let_go_string_by_string() {
        let spec = GuitarSpec {
            preset: crate::guitar::presets::Preset::Nylon,
            tuning: [64.0, 59.0, 55.0, 50.0, 45.0, 40.0],
            capo: 0,
            gauge6: Default::default(),
            mics: None,
            body_size: 1.0,
            human: Default::default(),
        };
        let mut guitar = GuitarInstrument::new(&spec, SR as f32);
        // (F major, a finger on every string)
        let chord = [41, 48, 53, 57, 60, 65];
        chord.iter().for_each(|&key| guitar.note_on(key, 0.0, 0.8));
        let open = |guitar: &GuitarInstrument| guitar.strings.iter().filter(|s| s.fret() == 0.0).count();
        for _ in 0..4_800 {
            guitar.render();
        }
        assert_eq!(open(&guitar), 0);
        chord.iter().for_each(|&key| guitar.note_off(key));
        let mut let_go = Vec::new();
        for _ in 0..STRINGS {
            guitar.render();
            let_go.push(open(&guitar));
            for _ in 0..63 {
                guitar.render();
            }
        }
        assert_eq!(let_go, [1, 2, 3, 4, 5, 6]);

        // (100 samples after the keys went up, four lifts still wait)
        let mut guitar = GuitarInstrument::new(&spec, SR as f32);
        let mut rings = Vec::new();
        for _ in 0..2 {
            chord.iter().for_each(|&key| guitar.note_on(key, 0.0, 0.8));
            for _ in 0..2_400 {
                guitar.render();
            }
            assert_eq!(open(&guitar), 0, "a lift took a finger of the new chord away");
            rings.push(guitar.strings.iter().map(|s| s.energy()).collect::<Vec<_>>());
            chord.iter().for_each(|&key| guitar.note_off(key));
            for _ in 0..100 {
                guitar.render();
            }
        }
        for (s, (first, again)) in rings[0].iter().zip(&rings[1]).enumerate() {
            assert!(*again > 0.1 * first, "string {s}: {again} J, {first} J the first time");
        }
    }

    /// D and D sharp, by the force of the low string alone, and by the sound of
    /// the guitar while the other strings are held still: open ones ring along.
    #[test]
    fn the_low_string_alone_sounds_d() {
        use crate::guitar::presets::Preset;
        let mut wrong = Vec::new();
        for preset in [Preset::Steel, Preset::Nylon] {
            let spec = GuitarSpec {
                preset,
                tuning: [64.0, 59.0, 55.0, 50.0, 45.0, 40.0],
                capo: 0,
                gauge6: Default::default(),
                mics: None,
                body_size: 1.0,
                human: Default::default(),
            };
            for still in [false, true] {
                let mut guitar = GuitarInstrument::new(&spec, SR as f32);
                if still {
                    (0..STRINGS - 1).for_each(|s| guitar.damp(s, DampHow::Palm));
                }
                for key in [38, 40, 39, 43, 38] {
                    guitar.note_on(key, 0.0, 0.7);
                    let (mut force, mut sound) = (Vec::new(), Vec::new());
                    for _ in 0..26_400 {
                        sound.push(guitar.render().0 as f64);
                        force.push(guitar.strings[STRINGS - 1].bridge_force(0.0, 0.0).0);
                    }
                    guitar.note_off(key);
                    let off = |x: &[f64]| crate::guitar::semitones_off(&x[7_200..], SR, key as f64);
                    let (string, whole) = (off(&force), off(&sound));
                    let line = format!("{preset:?}, key {key}, others still {still}: string {string}, guitar {whole} semitones off");
                    println!("{line}");
                    if string.abs() >= 0.4 || still && whole.abs() >= 0.4 {
                        wrong.push(line);
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Six keys at one moment: every string is plucked, the lowest at once,
    /// each next one in a later buffer of 64, also if a key goes up meanwhile.
    /// A key alone never waits, and one let go before its finger came still
    /// had its note, which ends.
    #[test]
    fn a_chord_under_the_keys_is_rolled() {
        let spec = GuitarSpec {
            preset: crate::guitar::presets::Preset::Steel,
            tuning: [64.0, 59.0, 55.0, 50.0, 45.0, 40.0],
            capo: 0,
            gauge6: Default::default(),
            mics: None,
            body_size: 1.0,
            human: Default::default(),
        };
        let mut guitar = GuitarInstrument::new(&spec, SR as f32);
        for key in [65, 41, 48, 60, 53, 57] {
            guitar.note_on(key, 0.0, 0.8);
        }
        guitar.render();
        guitar.note_off(41);
        for _ in 0..480 {
            guitar.render();
        }
        let begun: Vec<(usize, u64)> = guitar.log.iter().map(|&(s, start, _)| (s, start)).collect();
        assert_eq!(begun.iter().map(|b| b.0).collect::<Vec<_>>(), [5, 4, 3, 2, 1, 0]);
        assert_eq!(begun[0].1, 0);
        assert!(begun.windows(2).all(|w| w[1].1 >= w[0].1 + 64), "{begun:?}");
        assert!(begun[5].1 < 480, "{begun:?}");

        let mut guitar = GuitarInstrument::new(&spec, SR as f32);
        guitar.note_on(43, 0.0, 0.8);
        guitar.note_on(67, 0.0, 0.8);
        guitar.render();
        assert_eq!(guitar.log.len(), 1);
        guitar.note_on(55, 0.0, 0.8);
        guitar.render();
        assert_eq!((guitar.log.len(), guitar.log[1].1), (2, 1), "a key alone waited");
        guitar.note_off(67);
        guitar.render();
        assert_eq!(guitar.log.len(), 3, "a short note was lost");

        // a pick is quick, a fingertip pushes for longer
        for finger in [0.0, 1.0] {
            let mut guitar = GuitarInstrument::new(&spec, SR as f32);
            guitar.set_param(Param::GtrFinger, finger);
            guitar.note_on(43, 0.0, 0.8);
            guitar.note_on(67, 0.0, 0.8);
            guitar.render();
            guitar.note_off(67);
            let mut loudest = |seconds: f64| {
                (0..(seconds * SR) as usize).fold(0.0f64, |top, _| {
                    guitar.render();
                    top.max(guitar.strings[0].energy())
                })
            };
            let struck = loudest(0.1);
            loudest(0.5);
            let left = loudest(0.01);
            assert!(struck > 0.0 && left < 0.01 * struck, "finger {finger}: {left} J of {struck} J ring on without a key");
        }
    }
}

// src/guitar/instrument.rs
//
// The whole guitar: six strings on one bridge, the body under it, and the
// two hands. The song's guitar events (score.rs) arrive here; the picking
// hand turns them into plucks (a force at a point, a plectrum's or a
// fingertip's), spreads strums across the strings in time, and the
// fretting hand moves, bends and damps strings.

use super::body::GuitarBody;
use super::string::{GString, PluckSpec, Touch};
use super::{DampHow, FretMove, GtrEvent, GtrParams, GuitarSpec, STRINGS};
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
/// The palm mute at full `gtr_palm`, near the saddle (N s/m).
const R_PALM: f64 = 12.0;

#[derive(Clone, Copy, Debug)]
enum Action {
    /// The picking hand starts loading string `s`; it lets go `stick`
    /// seconds later. `harm`: a finger touches this fret's node first.
    Pluck { s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stick: f64 },
    Untouch { s: usize, who: Touch },
    /// A chuck: the strumming hand lies across the string.
    Mute { s: usize },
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
    /// which string a MIDI-style key is sounding on
    keys: [Option<u8>; STRINGS],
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
    rng: Rng,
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
            body: GuitarBody::with_mics(spec.preset, sr, spec.mics),
            bends: [BendState::default(); STRINGS],
            stopped: [false; STRINGS],
            palm_note: [0.0; STRINGS],
            harm_pin: [None; STRINGS],
            pos_set: false,
            edge_set: false,
            keys: [None; STRINGS],
            queue: Vec::with_capacity(64),
            pending: Vec::with_capacity(64),
            released: [0; STRINGS],
            clock: 0,
            bridge_fz: 0.0,
            #[cfg(test)]
            log: Vec::new(),
            rng: Rng::new(crate::rng::seed(0x6017)),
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
            Param::GtrPush => self.p.push = v,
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
        self.rng.bipolar() as f64 * self.p.human as f64
    }

    fn wake(&mut self) {
        self.asleep = false;
        self.quiet = 0;
    }

    /// An event that happens now.
    pub fn event(&mut self, ev: &GtrEvent) {
        self.event_ahead(ev, 0.0);
    }

    /// An event due `ahead` seconds from now (a song tells the guitar
    /// `LEAD_S` early): a pluck's push starts before it, so the string is
    /// released when it is due; the rest wait their time. The fretting
    /// hand's moves on a plucked string due by its pluck happen as the
    /// push starts (the finger is down before the string is pulled).
    pub fn event_ahead(&mut self, ev: &GtrEvent, ahead: f64) {
        self.wake();
        let due = self.clock + (ahead * self.sr).round() as u64;
        match *ev {
            GtrEvent::Pluck { s, vel, up, dead, harm, palm } => {
                self.schedule_pluck(s as usize % STRINGS, vel, up, dead, harm, palm, due);
            }
            GtrEvent::Strum { frets, vel, up, top, chuck } => self.strum(frets, vel, up, top, chuck, due),
            _ => self.pending.push((due, ev.clone())),
        }
    }

    /// The picking hand: a push on string `s` that lets go at `due` (or
    /// as soon after as the quickest stroke allows).
    #[allow(clippy::too_many_arguments)]
    fn schedule_pluck(&mut self, s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, due: u64) {
        let f = self.p.finger.clamp(0.0, 1.0) as f64;
        // the push: the string's deflection at release over the speed the
        // hand moves. Pavlidou's 84-170 ms is a slow, deliberate classical
        // stroke; a fast thumb in a running bass lets go of a ringing
        // string within ~15-25 ms (its dip in a recording), so a song may
        // set the stroke's length itself (`gtr_push`)
        let push = if self.p.push > 0.0 {
            (self.p.push as f64).clamp(PICK_ONSET_S, LEAD_S)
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
        let edge = soft_edge(f, self.edge_set.then_some(self.p.edge as f64));
        let fmax = 4.0 - 1.0 * f;
        let soft = fmax * (0.94 * vel as f64).clamp(0.0, 1.0).powf(1.5);
        let slip = ((0.00008 + 0.0004 * edge) * release_scale(soft, fmax, edge) * self.sr).ceil() as u64;
        self.released[s] = release + slip + 1;
        // the fretting hand's moves on this string up to the beat come
        // first: the finger is down before the string is pulled
        for e in self.pending.iter_mut() {
            if e.0 > start && e.0 <= due && on_string(&e.1, s) {
                e.0 = start;
            }
        }
        let stick = (release - start) as f64 / self.sr;
        #[cfg(test)]
        self.log.push((s, start, release));
        self.queue.push((start, Action::Pluck { s, vel, up, dead, harm, palm, stick }));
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
                    self.strings[s].set_fret(f, how);
                }
            }
            GtrEvent::Slide { s, fret, secs } => {
                let f = self.fret_of(fret);
                self.strings[s as usize % STRINGS].slide_to(f, secs.max(0.005));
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
    fn pluck_now(&mut self, s: usize, vel: f32, up: bool, dead: bool, harm: Option<f32>, palm: f32, stick: f64) {
        self.palm_note[s] = palm;
        if let Some(h) = harm {
            // a finger touches the node over the fret and lifts as soon
            // as the string is away
            let scale = self.strings[s].scale();
            let x = scale * 2f64.powf(-(self.fret_of(h) as f64) / 12.0);
            self.strings[s].touch(Touch::Harmonic, x, 0.004, R_HARMONIC);
            let f = self.p.finger.clamp(0.0, 1.0) as f64;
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
        let f = self.p.finger.clamp(0.0, 1.0) as f64;
        let vel = (vel as f64 * (1.0 + 0.06 * self.jitter())).clamp(0.0, 1.0);
        // the plectrum pulls almost along the top, a little into it; the
        // fingertip pulls up and away (free stroke, ~45 degrees)
        let pick_angle = if up { 0.3 } else { -0.3 };
        let angle = pick_angle * (1.0 - f) + 0.75 * f;
        // the edge the string slips off: flesh, or a nail as hard and thin
        // as a plectrum (`soft_edge`)
        let soft = soft_edge(f, self.edge_set.then_some(self.p.edge as f64));
        let width = 0.002 + 0.0075 * soft;
        let x = match self.harm_pin[s] {
            // a harmonic: the player picks where the sounded mode moves,
            // its antinode nearest the bridge, L/(2N) (unless the song set
            // the picking point)
            Some(xt) if !self.pos_set => {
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
            _ => (self.p.pos as f64 * scale + 0.004 * self.jitter()).clamp(0.02, 0.5 * self.strings[s].length()),
        };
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
    fn strum(&mut self, frets: [Option<f32>; STRINGS], vel: f32, up: bool, top: u8, chuck: bool, due: u64) {
        // strings in the order the pick meets them (index 0 = string 1)
        let mut order: Vec<usize> = if up {
            (0..(top as usize).clamp(1, STRINGS)).collect()
        } else {
            // a down strum starts at the shape's lowest sounding string
            let low = (0..STRINGS).rev().find(|&i| frets[i].is_some()).unwrap_or(STRINGS - 1);
            let first = low.min(STRINGS - 1);
            let reach = (top as usize).clamp(1, STRINGS);
            (0..=first).rev().take(reach).collect()
        };
        if order.is_empty() {
            return;
        }
        if up {
            order.sort_unstable();
        }
        let n = order.len();
        // the sweep: `gtr_strum` across six strings, a harder strum faster
        let sweep = self.p.strum as f64 * (n as f64 - 1.0) / 5.0
            * (1.15 - 0.3 * vel as f64)
            * (1.0 + 0.15 * self.jitter());
        let mut t = 0.0;
        for (k, &s) in order.iter().enumerate() {
            let dead = chuck || frets[s].is_none();
            // the pick loses a little to each string it crosses
            let v = vel * (1.0 - 0.15 * k as f32 / (n.max(2) - 1) as f32);
            let at = due + (t * self.sr) as u64;
            self.schedule_pluck(s, v, up, dead, None, 0.0, at);
            if chuck {
                // the hand lies across the string as the push starts
                let start = self.queue.last().map_or(at, |q| q.0);
                self.queue.push((start, Action::Mute { s }));
            }
            let gap = sweep / (n.max(2) - 1) as f64;
            t += (gap * (1.0 + 0.25 * self.jitter())).max(0.0);
        }
    }

    // --- keys (MIDI and plain notes) --------------------------------------

    /// A key without a string: the string where it lies lowest on the neck
    /// (a free one first).
    pub fn note_on(&mut self, key: u8, _hz: f64, vel: f32) {
        let mut best: Option<(i32, usize)> = None;
        for s in 0..STRINGS {
            // (a string tuned some cents off still frets the same notes)
            let open = (self.spec.tuning[s] + self.spec.capo as f32).round();
            let fret = key as f32 - open;
            if !(0.0..=19.0).contains(&fret) {
                continue;
            }
            let busy = self.keys[s].is_some() as i32 * 100;
            let score = busy + fret as i32;
            if best.map_or(true, |b| score < b.0) {
                best = Some((score, s));
            }
        }
        let Some((_, s)) = best else { return };
        self.keys[s] = Some(key);
        let fret = key as f32 - (self.spec.tuning[s] + self.spec.capo as f32).round();
        self.event(&GtrEvent::Fret { s: s as u8, fret, how: FretMove::Place });
        self.event(&GtrEvent::Pluck { s: s as u8, vel, up: false, dead: false, harm: None, palm: 0.0 });
    }

    pub fn note_off(&mut self, key: u8) {
        for s in 0..STRINGS {
            if self.keys[s] == Some(key) {
                self.keys[s] = None;
                self.damp(s, DampHow::Lift);
            }
        }
    }

    pub fn bend_key(&mut self, key: u8, semitones: f32, seconds: f32) {
        for s in 0..STRINGS {
            if self.keys[s] == Some(key) {
                self.event(&GtrEvent::Bend { s: s as u8, semis: semitones, secs: seconds as f64 });
            }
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
                        Action::Pluck { s, vel, up, dead, harm, palm, stick } => {
                            self.pluck_now(s, vel, up, dead, harm, palm, stick)
                        }
                        Action::Untouch { s, who } => self.strings[s].untouch(who),
                        Action::Mute { s } => {
                            let x = 0.5 * self.strings[s].scale();
                            self.strings[s].touch(Touch::Mute, x, 0.06, R_DEAD);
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

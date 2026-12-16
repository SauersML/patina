// src/guitar/string.rs
//
// One guitar string: a modal model over the vibrating length L, bridge at
// x = 0, fret (or nut) at x = L. The displacement in each polarization is
//
//   u(x, t) = w(t) (1 - x/L) + sum_k q_k(t) sin(k pi x / L)
//
// with w the bridge's displacement at this string: z normal to the top
// (+ away from it, toward the player), y along the top. Both polarizations
// share the mode frequencies (Woodhouse 2004a: the splitting a real bridge
// adds is a fraction of a hertz; the body model's own in-plane admittance
// gives what there is).
//
// Mode k of a stiff string under tension T (linear density mu, bending
// stiffness EI): f_k = k c / (2L) sqrt(1 + B k^2), c = sqrt(T/mu),
// B = pi^2 EI / (T L^2). The tension is solved so the first partial is
// exactly the tuned pitch: T = 4 L0^2 mu f1^2 - pi^2 EI / L0^2.
//
// Losses: Woodhouse et al. 2012 (Acta Acust. 98 455) eq. 4, per string,
// with their measured friction, air and bending terms:
//   eta_k = [T (eta_F + eta_A / omega_k) + EI eta_B kappa_k^2] / [T + EI kappa_k^2]
// (kappa_k = k pi / L), decay rate sigma_k = omega_k eta_k / 2.
//
// Each mode steps exactly under a force held constant over a sample (zero-
// order hold): q[n+1] = a1 q[n] - a2 q[n-1] + b0 u[n] + b1 u[n-1], where u
// is the modal acceleration (force projected on the mode over its modal
// mass mu L / 2), and a1, a2, b0, b1 come from the mode's step response.
// So pitch and decay are right at any sample rate, up to the 0.45 sr
// (or 18 kHz) the mode set stops at.
//
// What acts on the modes:
//   the bridge moving    - the end's acceleration, projected: -2/(k pi) a
//   plucks               - a force at a point (a Gaussian of the contact
//                          width), building while the string is held, then
//                          let go; the holding finger or pick damps it meanwhile
//   touches              - fingers, the palm, a dead-note hand: soft pads,
//                          a dashpot density over their width, taken on the
//                          diagonal of the modal damping (each mode damped
//                          by its own shape there); every change ramps over
//                          3 ms
//   a harmonic's finger  - a fingertip resting on a node: one body that
//                          resists the mean velocity under it, a dashpot
//                          solved in time against all the modes at once
//                          (rank one, implicit). A mode with its node there
//                          feels nothing; the others lose their energy into
//                          the finger as a string does into a point
//                          resistance (most per pass near R = 2 sqrt(T mu)).
//                          On the diagonal instead, each mode would be
//                          damped by its own shape over the pad's width, the
//                          harmonic too, and a resistance above the
//                          string's impedance overdamps and freezes modes a
//                          point contact reflects
//   tension modulation   - Kirchhoff-Carrier: the stretch of a big swing
//                          raises the tension, dT = (EA/4) sum kappa^2 q^2,
//                          so a hard pluck starts sharp and falls in pitch
//   the frets            - one-sided springs under the string (buzz)
//
// Intonation: the fretting finger pushes the string below the fret's crown
// (Neck::press), so a fretted string is longer than its rest line and its
// tension rises by EA dL / L, evenly along it (it slides over the crown;
// Varieschi & Gower 2010, Am. J. Phys. 78 47). The saddle is set back from
// the scale length the way a luthier intonates it: until the 12th fret,
// pressed so, sounds the octave of the open string, with the strings at
// the pitch they are made for (StringPhys::note). So low frets play a few
// cents sharp and a string tuned down from its design pitch plays sharp
// all the way up the neck (lower tension, the same stretch).
//
// Frets: a fret change re-terminates the string. The state (displacement
// and velocity) is projected from the old modes onto the new ones on a
// grid (the old string beyond its end at rest; the part cut off by a
// shorter length is lost, as the finger pins it). Slides change L smoothly
// and keep each mode's adiabatic invariant (energy / frequency); bends
// raise T the same way.
//
// A setup change (gtr_action) or a new fret under the string moves an
// obstacle, and an obstacle moved into the string does work on it, F v,
// with v the step over one sample (a lane step of 1 mm is 48 m/s at
// 48 kHz, faster than the string ever moves): the contact spring throws
// the string off, each step harder than the last on a slack string, until
// the state runs to infinity. A fret is only moved through empty space
// instead: one that would come up inside the string is put where the
// string is and rises the rest of the way as the string moves off it, so
// the contact only ever takes energy (an obstacle standing still, solved
// implicitly). The string still lands on the closer frets on its next
// swing down; nothing strikes it.

use super::presets::{Neck, StringPhys};
use super::{pairwise, FretMove};
use std::f64::consts::PI;

/// Mode cap.
pub const MAX_MODES: usize = 256;

/// The highest mode frequency kept (and never above 0.45 of the sample
/// rate): beyond hearing, and the step response stays well resolved.
const F_TOP: f64 = 18000.0;

/// Coefficient work (ramps, slides, bends) runs once every BLOCK samples,
/// and only while something moves.
const BLOCK: u32 = 16;

/// Damping changes (touches, a pluck's hold) ramp over this long, so
/// nothing clicks.
const RAMP_S: f64 = 0.003;

/// Frets watched for buzz each sample: the ones the string reaches first,
/// least clearance over the larger of the fundamental's shape and the last
/// pluck's (a triangle peaked under the picking hand: a stroke over the end
/// of the fingerboard reaches the frets under it first).
const BUZZ_FRETS: usize = 8;

/// Plucks one string has at once, as a rule: a pick, a harmonic's finger, a
/// hammer-on, a slide's click (a further one is allocated).
const PLUCKS: usize = 6;

/// Share of the tension change that rocks the bridge vertically (the
/// string pulls over a saddle the height of the bridge above the top, so
/// a stretch also presses on it). An assumption, not a measured number:
/// small, so it adds the 2f "tension" component without dominating.
const ROCK: f64 = 0.05;

/// Where the fretting fingertip presses, as a share of the fret gap behind
/// the fret (players are taught to press just behind it).
const PRESS_BEHIND: f64 = 0.25;

/// A hammer-on: the fingertip strikes the string onto the fret with about
/// this force for about a millisecond (a fixed moderate strike).
const HAMMER_N: f64 = 4.0;
/// A pull-off: the leaving fingertip pulls the string sideways this hard.
const PULL_N: f64 = 1.5;
/// The fretting fingertip's centre behind its fret wire, m (as `Lift`).
const TIP_BEHIND: f64 = 0.006;
/// A fingertip's flesh on the string damps it this much, N s/m (the
/// contact damping of a pick at gtr_finger 1 in `instrument.rs`).
const R_FLESH: f64 = 2.0;
/// A slide's fret crossing ticks the string this hard (a small click).
const SLIDE_CLICK_N: f64 = 0.15;

/// A pluck, as the picking hand makes it.
#[derive(Clone, Copy, Debug)]
pub struct PluckSpec {
    /// contact point, m from the saddle
    pub x: f64,
    /// force at release, N
    pub force: f64,
    /// direction of the pull, radians from the top's plane (+ away from the top)
    pub angle: f64,
    /// contact width, m (plectrum ~2 mm, fingertip ~10 mm)
    pub width: f64,
    /// seconds the force builds while the string is held
    pub t_stick: f64,
    /// seconds the force takes to let go
    pub t_release: f64,
    /// damping of the holding finger or pick on the string meanwhile, N s/m
    pub r_contact: f64,
}

/// Who is touching the string (each a damping region; set again to move it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Palm,
    Finger,
    Harmonic,
    Mute,
}

/// The inharmonicity coefficient B of `p` over `length` m when its first
/// partial sounds at `f1` Hz (the tension solved for that pitch).
pub fn inharmonicity(p: &StringPhys, length: f64, f1: f64) -> f64 {
    let ei = p.ei();
    let t = solve_tension(p.mu, ei, length, f1);
    PI * PI * ei / (t * length * length)
}

/// How much longer string `index` (0 = high e) is, nut to saddle, with a
/// finger pressing it at fret position `f` than along its rest line, m.
/// The rest line and the crowns are `frets_under`'s; the fingertip sits
/// PRESS_BEHIND of the fret gap behind the fret, `press` m below its crown.
fn press_dl(nk: &Neck, action: f64, index: usize, f: f64, comp: f64, press: f64) -> f64 {
    if f <= 0.0 || press <= 0.0 {
        return 0.0;
    }
    let sc = nk.scale;
    let total = sc + comp;
    let fret_s = |j: f64| sc * (1.0 - 2f64.powf(-j / 12.0));
    let s_end = fret_s(nk.frets as f64);
    let crown = |s: f64| {
        let u = (s / s_end).clamp(0.0, 1.0);
        -4.0 * nk.relief * u * (1.0 - u)
    };
    let t = index as f64 / 5.0;
    let lerp = |(bass, treble): (f64, f64)| treble + t * (bass - treble);
    let (s1, s12) = (fret_s(1.0), fret_s(12.0));
    let h1 = action * lerp(nk.nut_action) + crown(s1);
    let h12 = action * lerp(nk.action12) + crown(s12);
    let h = |s: f64| h1 + (s - s1) * (h12 - h1) / (s12 - s1);
    let sn = fret_s(f);
    let sf = sn - PRESS_BEHIND * (sn - fret_s((f - 1.0).max(0.0)));
    let pts = [(0.0, h(0.0)), (sf, crown(sn) - press), (sn, crown(sn)), (total, h(total))];
    let mut l = 0.0;
    for w in pts.windows(2) {
        l += (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
    }
    (l - total.hypot(h(total) - h(0.0))).max(0.0)
}

/// The saddle's setback past the scale length, m: a luthier's intonation
/// at the 12th fret for this string at the pitch it is made for (its
/// `note`), the factory action and the neck's press. The octave needs
/// sqrt(T12 / T0) (L + c) = 2 (L/2 + c), so c = L (r - 1) / (2 - r) with
/// r = sqrt(T12 / T0); a few rounds, as T0 and the stretch move with c. A
/// saddle slot leaves about 6 mm: a string that would need more (a heavy
/// baritone string on a standard bridge) stays sharp up the neck.
pub(crate) fn saddle_setback(p: &StringPhys, nk: &Neck, index: usize) -> f64 {
    let ei = p.ei();
    let ea = p.ea();
    let f1 = 440.0 * 2f64.powf((p.note as f64 - 69.0) / 12.0);
    let sc = nk.scale;
    let mut c = 0.0;
    for _ in 0..6 {
        let total = sc + c;
        let t0 = solve_tension(p.mu, ei, total, f1);
        let r = (1.0 + ea * press_dl(nk, 1.0, index, 12.0, c, nk.press) / (total * t0)).sqrt();
        c = (r - 1.0) * sc / (2.0 - r);
    }
    c.clamp(0.0, 0.006)
}

/// The tension that puts the first partial of a stiff string at `f1`.
fn solve_tension(mu: f64, ei: f64, l: f64, f1: f64) -> f64 {
    4.0 * l * l * mu * f1 * f1 - PI * PI * ei / (l * l)
}

fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// The fret whose wire stops the string while a sliding finger is at
/// `hand` (fret positions) on its way from `from` to `to`. A fretting finger
/// sits between two wires and presses the string onto the one on the
/// bridge side, so the stop moves on by one fret as the finger crosses the
/// wire between two fretting positions, half-way from one to the next; the
/// slide starts and ends exactly on `from` and `to` (fractional ones too).
fn stopped_fret(from: f64, to: f64, hand: f64) -> f64 {
    let k = (hand + 0.5).floor();
    if k == (from + 0.5).floor() {
        from
    } else if k == (to + 0.5).floor() {
        to
    } else {
        k
    }
}

/// A local dashpot on the string: a Gaussian of standard deviation `sw`
/// at `x`, resistance `r` N s/m now, gliding to `target`.
#[derive(Clone, Copy, Debug, Default)]
struct Damper {
    x: f64,
    sw: f64,
    r: f64,
    target: f64,
    rate: f64,
}

/// What a contact takes from each mode for each N s/m of its resistance,
/// kept while it and the string stay where they are.
struct Pad {
    /// where it was worked out: centre and deviation, m
    at: Option<(f64, f64)>,
    share: Vec<f64>,
}

impl Pad {
    fn new() -> Self {
        Pad { at: None, share: vec![0.0; MAX_MODES] }
    }

    /// Add a dashpot R spread as a Gaussian about x to the modes' losses: it
    /// damps mode k by R <sin^2(kappa x)> / (mu L), its share of the modal
    /// mass `m` = mu L.
    fn press(&mut self, x: f64, sw: f64, r: f64, kap: &[f64], m: f64, sigma: &mut [f64]) {
        if self.at != Some((x, sw)) {
            self.at = Some((x, sw));
            for (o, &kap) in self.share.iter_mut().zip(kap) {
                let k2 = kap * kap;
                *o = 0.5 * (1.0 - (2.0 * kap * x).cos() * (-2.0 * k2 * sw * sw).exp());
            }
        }
        for (s, share) in sigma.iter_mut().zip(&self.share) {
            *s += r * share / m;
        }
    }
}

/// A pluck in flight: its spec, time since it began, its force's projection
/// on each mode (sin(kappa x) times the Gaussian's transform), and what the
/// contact that holds the string takes.
struct Pluck {
    spec: PluckSpec,
    t: f64,
    resistance: f64,
    shape: Vec<f64>,
    pad: Pad,
}

impl Pluck {
    fn new() -> Self {
        let spec = PluckSpec { x: 0.0, force: 0.0, angle: 0.0, width: 0.0, t_stick: 0.0, t_release: 0.0, r_contact: 0.0 };
        Pluck { spec, t: 0.0, resistance: 0.0, shape: vec![0.0; MAX_MODES], pad: Pad::new() }
    }

    /// The force now, N.
    fn force(&self) -> f64 {
        let s = &self.spec;
        if self.t < s.t_stick {
            s.force * 0.5 * (1.0 - (PI * self.t / s.t_stick).cos())
        } else if self.t < s.t_stick + s.t_release {
            s.force * 0.5 * (1.0 + (PI * (self.t - s.t_stick) / s.t_release).cos())
        } else {
            0.0
        }
    }
    /// The holding contact's damping now, N s/m: in over the first part of
    /// the hold, out as the string slips away.
    fn contact(&self) -> f64 {
        let s = &self.spec;
        if self.t < s.t_stick {
            s.r_contact * smoothstep(self.t / RAMP_S.min(0.5 * s.t_stick))
        } else if self.t < s.t_stick + s.t_release {
            s.r_contact * 0.5 * (1.0 + (PI * (self.t - s.t_stick) / s.t_release).cos())
        } else {
            0.0
        }
    }
    fn done(&self) -> bool {
        self.t >= self.spec.t_stick + self.spec.t_release
    }
}

/// A fret the string may buzz on: position (m from the saddle) and the
/// string's clearance over its crown at rest.
#[derive(Clone, Copy, Debug, Default)]
struct BuzzFret {
    x: f64,
    /// the clearance the setup asks for
    target: f64,
    /// the clearance now: above `target` only while a fret that came up
    /// under the string waits for the string to make room (it never moves
    /// into the string, so the contact does no work)
    clear: f64,
    /// the point's displacement after one step per newton of force on it
    /// (sum over modes of (2/(mu L)) b0 sin^2): the implicit contact solve.
    /// None until the string touches it (`fret_gives`)
    compliance: Option<f64>,
}

/// A slide in flight, in fret positions.
#[derive(Clone, Copy, Debug)]
struct Slide {
    from: f64,
    to: f64,
    t: f64,
    secs: f64,
}

pub struct GString {
    p: StringPhys,
    neck: Neck,
    dt: f64,
    index: usize,
    mu: f64,
    ei: f64,
    ea: f64,
    /// tension at the open pitch, and now (bends)
    t0: f64,
    tension: f64,
    /// the saddle's setback past the scale length, m (intonation)
    comp: f64,
    /// the tension the fretting finger's press adds now, N
    press_dt: f64,
    /// this note's press over the neck's normal one (a player's hand varies)
    press_scale: f64,
    /// what the fretting hand asked for (negative = muted)
    fret: f32,
    /// the fret position the length comes from (slides move it)
    fret_pos: f64,
    muted: bool,
    len: f64,
    slide: Option<Slide>,
    action: f64,
    /// Additional high-frequency internal loss factor (dimensionless).
    extra_loss: f64,
    /// modes in use
    k: usize,
    // per mode
    kap: Vec<f64>,
    /// kappa^2 (the stretch's weights)
    kap2: Vec<f64>,
    kap3: Vec<f64>,
    end: Vec<f64>,
    w0: Vec<f64>,
    /// the string's own loss, and with everything that touches it, 1/s
    own: Vec<f64>,
    sigma: Vec<f64>,
    wd: Vec<f64>,
    cs: Vec<f64>,
    sn: Vec<f64>,
    a1: Vec<f64>,
    a2: Vec<f64>,
    lim: Vec<f64>,
    b0: Vec<f64>,
    b1: Vec<f64>,
    da1: Vec<f64>,
    qz: Vec<f64>,
    qz1: Vec<f64>,
    qy: Vec<f64>,
    qy1: Vec<f64>,
    uz: Vec<f64>,
    uz1: Vec<f64>,
    uy: Vec<f64>,
    uy1: Vec<f64>,
    // scratch for a new length: all fields before and after (`rebase`),
    // velocities and old L omega (`retune`)
    was: Vec<Fields>,
    now: Vec<Fields>,
    vz: Vec<f64>,
    vy: Vec<f64>,
    lw: Vec<f64>,
    tmp: Vec<f64>,
    touches: [Damper; 4],
    pads: [Pad; 4],
    plucks: Vec<Pluck>,
    /// plucks over and done, to be used again: a note allocates nothing
    spare: Vec<Pluck>,
    buzz: [BuzzFret; BUZZ_FRETS],
    nbuzz: usize,
    buzz_sin: Vec<f64>,
    /// the harmonic finger's projection on each mode, and the string's
    /// compliance there over one sample (sum of g b0 p^2), None until it is
    /// asked for (`tip_gives`)
    tip: Vec<f64>,
    tip_at: Option<(f64, f64)>,
    tip_c: Option<f64>,
    min_clear: f64,
    /// where the last pluck held the string, m from the saddle (0: none)
    pluck_x: f64,
    /// a fret's clearance is above its target (it waits under the string)
    raised: bool,
    kc: f64,
    rc: f64,
    // the state's sums for the bridge force and the tension modulation
    dtm: f64,
    sz1: f64,
    sz3: f64,
    sy1: f64,
    sy3: f64,
    contact: f64,
    tick: u32,
    dirty_geom: bool,
    dirty_damp: bool,
    /// the string's own loss, or which frets are nearest, may have changed
    dirty_loss: bool,
    dirty_frets: bool,
    /// a slide crossed a fret this block
    click: bool,
    /// the length the coefficients were made for
    len_at_last: f64,
}

impl GString {
    /// `index` 0 = string 1 (high e); `open_midi` the open pitch it is tuned to.
    pub fn new(p: StringPhys, neck: Neck, open_midi: f32, sr: f64, index: usize) -> Self {
        let ei = p.ei();
        let f1 = 440.0 * 2f64.powf((open_midi as f64 - 69.0) / 12.0);
        let comp = saddle_setback(&p, &neck, index);
        let open_len = neck.scale + comp;
        let t0 = solve_tension(p.mu, ei, open_len, f1);
        let z = || vec![0.0; MAX_MODES];
        let end = (0..MAX_MODES).map(|i| 2.0 / ((i + 1) as f64 * PI)).collect();
        let mut s = GString {
            p,
            neck,
            dt: 1.0 / sr,
            index,
            mu: p.mu,
            ei,
            ea: p.ea(),
            t0,
            tension: t0,
            comp,
            press_dt: 0.0,
            press_scale: 1.0,
            fret: 0.0,
            fret_pos: 0.0,
            muted: false,
            len: open_len,
            slide: None,
            action: 1.0,
            extra_loss: 0.0,
            k: 0,
            kap: z(),
            kap2: z(),
            kap3: z(),
            end,
            w0: z(),
            own: z(),
            sigma: z(),
            wd: z(),
            cs: z(),
            sn: z(),
            a1: z(),
            a2: z(),
            lim: z(),
            b0: z(),
            b1: z(),
            da1: z(),
            qz: z(),
            qz1: z(),
            qy: z(),
            qy1: z(),
            uz: z(),
            uz1: z(),
            uy: z(),
            uy1: z(),
            was: vec![[0.0; FIELDS]; MAX_MODES],
            now: vec![[0.0; FIELDS]; MAX_MODES],
            vz: z(),
            vy: z(),
            lw: z(),
            tmp: z(),
            touches: [Damper::default(); 4],
            pads: std::array::from_fn(|_| Pad::new()),
            plucks: Vec::with_capacity(PLUCKS),
            spare: (0..PLUCKS).map(|_| Pluck::new()).collect(),
            buzz: [BuzzFret::default(); BUZZ_FRETS],
            nbuzz: 0,
            buzz_sin: vec![0.0; BUZZ_FRETS * MAX_MODES],
            tip: vec![0.0; MAX_MODES],
            tip_at: None,
            tip_c: None,
            min_clear: 0.0,
            pluck_x: 0.0,
            raised: false,
            kc: 0.0,
            rc: 0.0,
            dtm: 0.0,
            sz1: 0.0,
            sz3: 0.0,
            sy1: 0.0,
            sy3: 0.0,
            contact: 0.0,
            tick: 0,
            dirty_geom: true,
            dirty_damp: false,
            dirty_loss: false,
            dirty_frets: false,
            click: false,
            len_at_last: open_len,
        };
        s.recompute();
        // (asked here once, since the first answer takes the longest and
        // `step` runs in the callback)
        #[cfg(target_arch = "x86_64")]
        let _ = std::is_x86_feature_detected!("avx2");
        s
    }

    /// The fretting hand moves it (fret 0 open, fractional ok).
    pub fn set_fret(&mut self, fret: f32, how: FretMove) {
        self.slide = None;
        if fret < 0.0 {
            // muted: the hand lies across the string near where it frets
            // (over the 3rd fret, or just short of the stopping finger),
            // three wave impedances strong (a dashpot of 2 Z absorbs the
            // most of a passing wave; more pins the string toward a node)
            self.fret = fret;
            self.muted = true;
            if self.press_dt != 0.0 {
                // the hand lies across: no finger presses to a fret
                self.press_dt = 0.0;
                self.dirty_geom = true;
            }
            let x = self.stop_len(3.0).min(0.9 * self.len);
            let z = (self.tension * self.mu).sqrt();
            self.touch(Touch::Mute, x, 0.03, 3.0 * z);
            return;
        }
        if self.muted {
            self.muted = false;
            self.untouch(Touch::Mute);
        }
        let old = self.len;
        self.fret = fret;
        self.fret_pos = fret as f64;
        let new = self.stop_len(fret as f64);
        let press = self.press_at(fret as f64);
        if (press - self.press_dt).abs() > 1e-12 * self.t0 {
            self.press_dt = press;
            self.dirty_geom = true;
        }
        if (new - old).abs() < 1e-9 {
            return;
        }
        self.rebase(new);
        // Scale only the extra impulse from the left hand. The wave already
        // on the string survives even a feather-light legato transition.
        let force_scale = match how {
            FretMove::HammerForce(x) | FretMove::PullForce(x) => x.clamp(0.0, 2.0) as f64,
            _ => 1.0,
        };
        if force_scale == 0.0 {
            return;
        }
        match how {
            FretMove::Place => {}
            FretMove::Hammer | FretMove::HammerForce(_) => self.pluck(PluckSpec {
                x: new - 0.005,
                force: HAMMER_N * force_scale,
                angle: -0.5 * PI,
                width: 0.008,
                t_stick: 0.0005,
                t_release: 0.0005,
                r_contact: 0.0,
            }),
            FretMove::Pull | FretMove::PullForce(_) => {
                if new > old {
                    // the fingertip, just behind the old fret, pulls the
                    // string sideways as it goes. (The string also leaves
                    // the old crown, under the new rest line by its
                    // clearance there; released at once that snap made
                    // pull-offs 5-10 dB too strong against a recording's
                    // 27 pull-offs; likely the flesh carries it up.)
                    // It is a fingertip's flesh on the string, so it holds
                    // it with a fingertip pluck's contact damping (as a
                    // pick at gtr_finger 1), not a nail's none.
                    let tip = (old + TIP_BEHIND).min(new - 0.002);
                    self.pluck(PluckSpec {
                        x: tip,
                        force: PULL_N * force_scale,
                        angle: 0.0,
                        width: 0.008,
                        t_stick: 0.003,
                        t_release: 0.0005,
                        r_contact: R_FLESH,
                    })
                }
            }
        }
    }

    /// Slide to `fret` over `secs`.
    pub fn slide_to(&mut self, fret: f32, secs: f64) {
        if self.muted {
            self.muted = false;
            self.untouch(Touch::Mute);
        }
        if secs <= BLOCK as f64 * self.dt {
            self.fret = fret;
            self.fret_pos = fret.max(0.0) as f64;
            self.len = self.stop_len(self.fret_pos);
            self.press_dt = self.press_at(self.fret_pos);
            self.dirty_geom = true;
            self.retune();
            return;
        }
        self.fret = fret;
        self.slide = Some(Slide { from: self.fret_pos, to: fret.max(0.0) as f64, t: 0.0, secs });
    }

    /// Tension raised so the pitch is `semis` sharp (bends, vibrato); called at block rate.
    pub fn set_bend(&mut self, semis: f64) {
        let t = self.t0 * 2f64.powf(semis / 6.0);
        if (t - self.tension).abs() > 1e-12 * self.t0 {
            self.tension = t;
            self.dirty_geom = true;
        }
    }

    /// Extra internal dissipation, independent of palm or finger contact.
    /// The loss factor rolls into its plateau over the upper partials;
    /// 600 Hz and the maximum loss are voicing choices, not measurements.
    pub fn set_loss(&mut self, amount: f64) {
        let loss = 0.004 * amount.clamp(0.0, 1.0);
        if loss != self.extra_loss {
            self.extra_loss = loss;
            self.dirty_damp = true;
            self.dirty_loss = true;
        }
    }

    /// Setup height scale (gtr_action).
    pub fn set_action(&mut self, scale: f64) {
        self.action = scale.max(0.0);
        self.dirty_damp = true;
        self.dirty_frets = true;
        // a higher string is pressed further: fretted notes go sharper
        // (the saddle keeps its factory setback)
        if !self.muted {
            let press = self.press_at(self.fret_pos);
            if (press - self.press_dt).abs() > 1e-12 * self.t0 {
                self.press_dt = press;
                self.dirty_geom = true;
            }
        }
    }

    /// Vibrating length at fret position `f`: the fret to the (set back) saddle, m.
    fn stop_len(&self, f: f64) -> f64 {
        self.neck.scale * 2f64.powf(-f / 12.0) + self.comp
    }

    /// The tension a finger pressing at fret position `f` adds, N (0 open).
    fn press_at(&self, f: f64) -> f64 {
        let press = self.neck.press * self.press_scale;
        self.ea * press_dl(&self.neck, self.action, self.index, f, self.comp, press) / (self.neck.scale + self.comp)
    }

    /// How hard the next fretting presses, times the neck's normal press
    /// (it takes effect at the next fret change).
    pub fn set_press(&mut self, scale: f64) {
        self.press_scale = scale.max(0.0);
    }

    pub fn pluck(&mut self, mut spec: PluckSpec) {
        assert!(spec.x > 0.0 && spec.x < self.len, "pluck at {} m on a {} m string", spec.x, self.len);
        spec.t_stick = spec.t_stick.max(2.0 * self.dt);
        spec.t_release = spec.t_release.max(self.dt);
        let mut p = self.spare.pop().unwrap_or_else(Pluck::new);
        (p.spec, p.t, p.resistance, p.pad.at) = (spec, 0.0, 0.0, None);
        pluck_shape(&spec, &self.kap[..self.k], &mut p.shape);
        self.plucks.push(p);
        let moved = (spec.x - self.pluck_x).abs() > 0.005;
        self.pluck_x = spec.x;
        self.dirty_frets = true;
        if moved {
            self.frets_under();
        }
    }

    /// Place (or move) a damping touch: centre x (m from saddle), width (m), resistance (N s/m).
    pub fn touch(&mut self, who: Touch, x: f64, width: f64, r: f64) {
        let d = &mut self.touches[who as usize];
        d.x = x;
        assert!(width > 0.0 && r >= 0.0, "touch width {width} m, resistance {r} N s/m");
        d.sw = 0.25 * width;
        d.target = r;
        d.rate = (d.target - d.r).abs() / RAMP_S;
        self.dirty_damp = true;
    }

    /// Take a touch away at once (no ramp): the hand has already left.
    pub fn lift_now(&mut self, who: Touch) {
        let d = &mut self.touches[who as usize];
        if d.target != 0.0 || d.r != 0.0 {
            d.target = 0.0;
            d.r = 0.0;
            d.rate = 0.0;
            self.dirty_damp = true;
        }
    }

    pub fn untouch(&mut self, who: Touch) {
        let d = &mut self.touches[who as usize];
        if d.target != 0.0 || d.r != 0.0 {
            d.target = 0.0;
            d.rate = d.r / RAMP_S;
            self.dirty_damp = true;
        }
    }

    /// Force on the bridge (vertical z, horizontal y), N, given the bridge's displacement here.
    pub fn bridge_force(&self, wz: f64, wy: f64) -> (f64, f64) {
        // the end's slope pulls with the whole tension (the stretch's
        // included); the bending stiffness adds its shear EI kappa^3 q
        let t = self.tension + self.press_dt + self.dtm;
        let fz = t * (self.sz1 - wz / self.len) + self.ei * self.sz3 + ROCK * self.dtm;
        let fy = t * (self.sy1 - wy / self.len) + self.ei * self.sy3;
        (fz, fy)
    }

    /// One sample: the bridge at this string is at (wz, wy) and accelerates at (az, ay).
    pub fn step(&mut self, wz: f64, wy: f64, az: f64, ay: f64) {
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: the feature is there
            return unsafe { self.step_avx2(wz, wy, az, ay) };
        }
        self.step_plain(wz, wy, az, ay)
    }

    /// `step` with four modes in a register instead of two. The sums keep
    /// their LANES and nothing is fused, so the bits are the same.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn step_avx2(&mut self, wz: f64, wy: f64, az: f64, ay: f64) {
        self.step_plain(wz, wy, az, ay)
    }

    #[inline(always)]
    fn step_plain(&mut self, wz: f64, wy: f64, az: f64, ay: f64) {
        // Contact follows the pluck, not the phase of the control block.
        // The force can let go in just four samples. Keep its damper in
        // sync, including the first zero after release. No coefficient
        // updates on the (typically much longer) constant hold.
        let mut changed = false;
        for p in &mut self.plucks {
            if p.spec.r_contact > 0.0 {
                let r = p.contact();
                if r != p.resistance {
                    p.resistance = r;
                    changed = true;
                }
            }
        }
        if self.tick % BLOCK == 0 {
            self.dirty_damp |= changed;
            self.block();
        } else if changed && !self.dirty_geom {
            self.recompute();
        }
        self.tick = self.tick.wrapping_add(1);
        // (wy enters only through the bridge force: no frets sideways)
        let _ = wy;
        let k = self.k;
        let g = 2.0 / (self.mu * self.len);
        let dt = self.dt;

        // forcing: the end's acceleration and the plucks in flight. With
        // no pluck pushing, the end's share is made inside the mode loop.
        let forced = self.plucks.iter().any(|p| p.force() != 0.0);
        if forced {
            let (uz, uy, end) = (&mut self.uz[..k], &mut self.uy[..k], &self.end[..k]);
            for i in 0..k {
                uz[i] = -az * end[i];
                uy[i] = -ay * end[i];
            }
            for p in self.plucks.iter() {
                let f = p.force();
                if f != 0.0 {
                    let (s, c) = p.spec.angle.sin_cos();
                    let (fz, fy) = (g * f * s, g * f * c);
                    let sh = &p.shape[..k];
                    for i in 0..k {
                        uz[i] += fz * sh[i];
                        uy[i] += fy * sh[i];
                    }
                }
            }
        }
        for p in self.plucks.iter_mut() {
            p.t += dt;
        }

        // every mode one exact step; the stretch shifts each frequency
        // through a1 (dT is slow beside the modes, so this is the mode at
        // its momentary tension, and it cannot gain energy the way a
        // stiffness fed back as a force would). The new state's sums ride
        // along in LANES interleaved partial sums (see `state_sums`).
        let dtm = self.dtm;
        {
            let (a1v, a2, b0, b1, da1, lim) = (
                &self.a1[..k],
                &self.a2[..k],
                &self.b0[..k],
                &self.b1[..k],
                &self.da1[..k],
                &self.lim[..k],
            );
            let end = &self.end[..k];
            let (qz, qz1, uz, uz1) = (&mut self.qz[..k], &mut self.qz1[..k], &self.uz[..k], &mut self.uz1[..k]);
            let (qy, qy1, uy, uy1) = (&mut self.qy[..k], &mut self.qy1[..k], &self.uy[..k], &mut self.uy1[..k]);
            // no sums in this loop, so it runs as SIMD
            macro_rules! modes {
                ($forced:expr) => {
                    for i in 0..k {
                        let (ezi, eyi) = if $forced { (uz[i], uy[i]) } else { (-az * end[i], -ay * end[i]) };
                        let a1 = clamp(a1v[i] + dtm * da1[i], lim[i]);
                        let z = a1 * qz[i] - a2[i] * qz1[i] + b0[i] * ezi + b1[i] * uz1[i];
                        let y = a1 * qy[i] - a2[i] * qy1[i] + b0[i] * eyi + b1[i] * uy1[i];
                        qz1[i] = qz[i];
                        qz[i] = z;
                        uz1[i] = ezi;
                        qy1[i] = qy[i];
                        qy[i] = y;
                        uy1[i] = eyi;
                    }
                };
            }
            if forced {
                modes!(true);
            } else {
                modes!(false);
            }
        }
        let (l1, s2, z1, z3, y1, y3) = self.state_sums();
        self.dtm = 0.25 * self.ea * s2;
        (self.sz1, self.sz3, self.sy1, self.sy3) = (z1, z3, y1, y3);

        // a harmonic's fingertip: force -R v at the tip, v from where the
        // string will be with that force on it (implicit: stable at any R)
        let r_tip = self.touches[Touch::Harmonic as usize].r;
        if r_tip > 0.0 {
            let give = self.tip_gives();
            self.tip_c = Some(give);
            let tip = &self.tip[..k];
            let gain = r_tip / dt / (1.0 + r_tip * give / dt);
            let dz = dot_diff(tip, &self.qz[..k], &self.qz1[..k]);
            let dy = dot_diff(tip, &self.qy[..k], &self.qy1[..k]);
            let (gz, gy) = (-g * gain * dz, -g * gain * dy);
            for i in 0..k {
                self.qz[i] += self.b0[i] * gz * tip[i];
                self.uz1[i] += gz * tip[i];
                self.qy[i] += self.b0[i] * gy * tip[i];
                self.uy1[i] += gy * tip[i];
            }
            self.sums();
        }

        // the frets: one-sided springs under the string, solved against
        // where the string will be (implicit penalty: stable at any
        // stiffness, where an explicit spring would pump energy in)
        self.contact = 0.0;
        if l1 + wz.abs() > self.min_clear {
            let mut raised = false;
            // Every fret reads the same string until one of them pushes it:
            // `FRETS` at a time, each its own sum
            let (mut sums, mut fresh) = ([0.0; FRETS], 0..0);
            for j in 0..self.nbuzz {
                let b = self.buzz[j];
                let sv = &self.buzz_sin[j * MAX_MODES..j * MAX_MODES + k];
                let wend = wz * (1.0 - b.x / self.len);
                if !fresh.contains(&j) {
                    fresh = j..j + FRETS;
                    let rows = std::array::from_fn(|f| {
                        // (past the last fret, any row: nobody reads its sum)
                        let j = (j + f).min(BUZZ_FRETS - 1);
                        &self.buzz_sin[j * MAX_MODES..j * MAX_MODES + k]
                    });
                    sums = dot_rows(rows, &self.qz[..k]);
                }
                let zn = wend + sums[j - fresh.start];
                // a fret moved up under the string rises only as far as
                // the string has left it room (see the header)
                let mut clear = b.clear;
                if clear > b.target {
                    clear = b.target.max(clear.min(-zn));
                    self.buzz[j].clear = clear;
                    raised |= clear > b.target;
                }
                let pen = -clear - zn;
                if pen <= 0.0 {
                    continue;
                }
                // (where it was a sample ago: only a fret it touches asks)
                let zo = wend + dot_rows([sv], &self.qz1[..k])[0];
                let give = self.fret_gives(j);
                self.buzz[j].compliance = Some(give);
                let f = (self.kc * pen - self.rc * (zn - zo) / dt) / (1.0 + self.kc * give + self.rc * give / dt);
                if f <= 0.0 {
                    continue;
                }
                let gf = g * f;
                for i in 0..k {
                    self.qz[i] += self.b0[i] * gf * sv[i];
                    self.uz1[i] += gf * sv[i];
                }
                fresh = 0..0;
                self.contact += f;
            }
            self.raised = raised;
            if self.contact > 0.0 {
                self.sums();
            }
        } else if self.raised {
            // the string is clear of every fret's target: all are home
            for b in &mut self.buzz[..self.nbuzz] {
                b.clear = b.target;
            }
            self.raised = false;
        }
    }

    /// The current fret (0 open).
    pub fn fret(&self) -> f32 {
        if self.muted || self.slide.is_none() {
            self.fret
        } else {
            self.fret_pos as f32
        }
    }

    /// Vibrating length now, m.
    pub fn length(&self) -> f64 {
        self.len
    }

    /// Open vibrating length, nut to the (set back) saddle, m.
    pub fn scale(&self) -> f64 {
        self.neck.scale + self.comp
    }

    /// The saddle's setback past the scale length, m (intonation).
    pub fn saddle_setback(&self) -> f64 {
        self.comp
    }

    /// The tension the fretting finger's press adds now, N.
    pub fn press_tension(&self) -> f64 {
        self.press_dt
    }

    /// Total modal energy, J (for sleeping).
    pub fn energy(&self) -> f64 {
        let mut e = 0.0;
        for i in 0..self.k {
            let w2 = self.w0[i] * self.w0[i];
            let vz = self.velocity(i, self.qz[i], self.qz1[i]);
            let vy = self.velocity(i, self.qy[i], self.qy1[i]);
            e += vz * vz + vy * vy + w2 * (self.qz[i] * self.qz[i] + self.qy[i] * self.qy[i]);
        }
        0.25 * self.mu * self.len * e
    }

    /// Total fret contact force in the last sample, N (0 = no buzz).
    pub fn contact_force(&self) -> f64 {
        self.contact
    }

    /// Tension now (bend included; the press and the stretch not), N.
    pub fn tension(&self) -> f64 {
        self.tension
    }

    /// The string's wave impedance sqrt(T mu), N s/m.
    pub fn impedance(&self) -> f64 {
        (self.tension * self.mu).sqrt()
    }

    /// The model's decay rate of partial `k` (1-based) as it stands, 1/s.
    pub fn decay_rate(&self, k: usize) -> f64 {
        let i = k - 1;
        let a2 = self.a2[i];
        -0.5 * a2.ln() / self.dt
    }

    /// The model's frequency of partial `k` (1-based) as it stands, Hz.
    pub fn partial_hz(&self, k: usize) -> f64 {
        self.wd[k - 1] / (2.0 * PI)
    }

    // --- internals ---------------------------------------------------------

    /// Mode i's velocity from two successive samples: exact for a free
    /// mode (the phase-space form of the two-step recurrence), a
    /// difference when the mode is overdamped.
    fn velocity(&self, i: usize, q: f64, q1: f64) -> f64 {
        if self.sn[i] > 1e-6 {
            -self.wd[i] * (q * self.cs[i] - q1) / self.sn[i]
        } else {
            (q - q1) / self.dt
        }
    }

    /// The earlier sample that gives mode i velocity v at displacement q.
    fn previous(&self, i: usize, q: f64, v: f64) -> f64 {
        if self.sn[i] > 1e-6 {
            q * self.cs[i] + v * self.sn[i] / self.wd[i]
        } else {
            q - v * self.dt
        }
    }

    /// Block-rate work: slides, ramps, the plucks' holds, coefficients.
    fn block(&mut self) {
        let bt = BLOCK as f64 * self.dt;
        if let Some(mut sl) = self.slide {
            sl.t += bt;
            let done = sl.t >= sl.secs;
            // the hand moves smoothly, but on a fretted neck the string is
            // stopped by the wire on the bridge side of the finger: the
            // sounding length changes in steps, one fret at a time, as the
            // finger passes over each wire, and each step re-terminates the
            // string at once (projected, as a fret put down), with a tick as
            // it rides over the crown. (A smooth glide is a bottleneck's.)
            let hand = sl.from + (sl.to - sl.from) * smoothstep(sl.t / sl.secs);
            let stop = if done { sl.to } else { stopped_fret(sl.from, sl.to, hand) };
            if (stop - self.fret_pos).abs() > 1e-9 {
                if stop.max(self.fret_pos) >= 1.0 {
                    self.click = true;
                }
                self.fret_pos = stop;
                // the finger keeps pressing as it slides
                let press = self.press_at(stop);
                if (press - self.press_dt).abs() > 1e-12 * self.t0 {
                    self.press_dt = press;
                    self.dirty_geom = true;
                }
                self.rebase(self.stop_len(stop));
            }
            self.slide = if done { None } else { Some(sl) };
        }
        for d in self.touches.iter_mut() {
            if d.r != d.target {
                let step = d.rate * bt;
                d.r = if d.r < d.target { (d.r + step).min(d.target) } else { (d.r - step).max(d.target) };
                self.dirty_damp = true;
            }
        }
        let mut i = 0;
        while i < self.plucks.len() {
            if self.plucks[i].done() {
                let p = self.plucks.remove(i);
                self.spare.push(p);
            } else {
                i += 1;
            }
        }
        if self.dirty_geom {
            self.retune();
        } else if self.dirty_damp {
            self.recompute();
        }
        if std::mem::take(&mut self.click) {
            let x = self.len - 0.003;
            self.pluck(PluckSpec {
                x,
                force: SLIDE_CLICK_N,
                angle: -0.5 * PI,
                width: 0.004,
                t_stick: 0.0002,
                t_release: 0.0001,
                r_contact: 0.0,
            });
        }
    }

    /// Length or tension changed smoothly: each mode keeps its phase and
    /// its adiabatic invariant E / omega (amplitude^2 times modal mass
    /// mu L / 2 times omega), as a string being slid or bent does.
    fn retune(&mut self) {
        let k_old = self.k;
        for i in 0..k_old {
            self.vz[i] = self.velocity(i, self.qz[i], self.qz1[i]);
            self.vy[i] = self.velocity(i, self.qy[i], self.qy1[i]);
            self.lw[i] = self.len_at_last * self.w0[i];
        }
        // old omega_d for the velocity rescale
        self.tmp[..k_old].copy_from_slice(&self.wd[..k_old]);
        self.recompute();
        let k = self.k;
        for i in 0..k.min(k_old) {
            let g = (self.lw[i] / (self.len * self.w0[i])).sqrt();
            let r = if self.tmp[i] > 0.0 && self.wd[i] > 0.0 { self.wd[i] / self.tmp[i] } else { 1.0 };
            let (qz, qy) = (g * self.qz[i], g * self.qy[i]);
            let (vz, vy) = (g * r * self.vz[i], g * r * self.vy[i]);
            self.qz[i] = qz;
            self.qy[i] = qy;
            self.qz1[i] = self.previous(i, qz, vz);
            self.qy1[i] = self.previous(i, qy, vy);
        }
        for i in k_old..k {
            self.clear_mode(i);
        }
        self.sums();
    }

    /// A new vibrating length at once (a fret put down or lifted): the
    /// displacement and velocity fields are projected onto the new modes.
    fn rebase(&mut self, new_len: f64) {
        let k_old = self.k;
        let l_old = self.len;
        let (mut was, mut now) = (std::mem::take(&mut self.was), std::mem::take(&mut self.now));
        for (i, was) in was[..k_old].iter_mut().enumerate() {
            let (qz, qy) = (self.qz[i], self.qy[i]);
            *was = [qz, self.velocity(i, qz, self.qz1[i]), qy, self.velocity(i, qy, self.qy1[i])];
        }
        self.len = new_len;
        self.recompute_geom(true);
        let k = self.k;
        project(&was[..k_old], l_old, &mut now[..k], new_len);
        for (i, &[qz, vz, qy, vy]) in now[..k].iter().enumerate() {
            (self.qz[i], self.qz1[i]) = (qz, self.previous(i, qz, vz));
            (self.qy[i], self.qy1[i]) = (qy, self.previous(i, qy, vy));
            self.uz1[i] = 0.0;
            self.uy1[i] = 0.0;
        }
        (self.was, self.now) = (was, now);
        for i in k..k_old.max(k) {
            self.clear_mode(i);
        }
        self.sums();
    }

    fn clear_mode(&mut self, i: usize) {
        self.qz[i] = 0.0;
        self.qz1[i] = 0.0;
        self.qy[i] = 0.0;
        self.qy1[i] = 0.0;
        self.uz1[i] = 0.0;
        self.uy1[i] = 0.0;
    }

    fn recompute(&mut self) {
        let geom = std::mem::take(&mut self.dirty_geom);
        self.recompute_geom(geom);
    }

    /// Every coefficient from the length, tension, dampers and setup now.
    /// `geom`: the length or tension changed (plucks' shapes follow). While
    /// a pick loads the string its damping moves every sample and nothing
    /// else does, so what hangs on the geometry is kept until that changes.
    fn recompute_geom(&mut self, geom: bool) {
        self.dirty_geom = false;
        self.dirty_damp = false;
        if geom | std::mem::take(&mut self.dirty_loss) {
            self.lay_modes();
        }
        if geom {
            self.tip_at = None;
            let pads = self.plucks.iter_mut().map(|p| &mut p.pad).chain(&mut self.pads);
            pads.for_each(|p| p.at = None);
        }
        let (l, mu, dt, k) = (self.len, self.mu, self.dt, self.k);

        // the dampers: touches and the plucks' holding contacts
        let (kap, sigma) = (&self.kap[..k], &mut self.sigma[..k]);
        sigma.copy_from_slice(&self.own[..k]);
        for (who, (d, pad)) in self.touches.iter().zip(&mut self.pads).enumerate() {
            if d.r > 0.0 && who != Touch::Harmonic as usize {
                pad.press(d.x, d.sw, d.r, kap, mu * l, sigma);
            }
        }
        for p in &mut self.plucks {
            if p.resistance > 0.0 {
                p.pad.press(p.spec.x, 0.25 * p.spec.width.max(4e-4), p.resistance, kap, mu * l, sigma);
            }
        }
        // (MAX_MODES is whole groups, so what runs past k is room, not modes)
        for at in (0..k).step_by(TURNS) {
            let of = |v: &[f64]| -> [f64; TURNS] { v[at..at + TURNS].try_into().unwrap() };
            let (w0, sigma, k2) = (of(&self.w0), of(&self.sigma), of(&self.kap2));
            let (mut wd, mut fall, mut turn) = ([0.0; TURNS], [0.0; TURNS], [0.0; TURNS]);
            for q in 0..TURNS {
                wd[q] = (w0[q] * w0[q] - sigma[q] * sigma[q]).sqrt();
                (fall[q], turn[q]) = (sigma[q] * dt, wd[q] * dt);
            }
            let (r, (s1, c1)) = (exp_neg(fall), sin_cos(turn));
            let [mut a1, mut a2, mut lim, mut b0, mut b1, mut da1] = [[0.0; TURNS]; 6];
            for q in 0..TURNS {
                let (r, s1, c1, w2) = (r[q], s1[q], c1[q], w0[q] * w0[q]);
                let (s2, c2) = (2.0 * s1 * c1, (c1 - s1) * (c1 + s1));
                let (r2, lean) = (r * r, sigma[q] / wd[q]);
                // unit step response (1/w0^2)(1 - e^{-sigma t}(cos + sigma/wd sin))
                let step1 = (1.0 - r * (c1 + lean * s1)) / w2;
                let step2 = (1.0 - r2 * (c2 + lean * s2)) / w2;
                a1[q] = 2.0 * r * c1;
                a2[q] = r2;
                lim[q] = 2.0 * r;
                b0[q] = step1;
                b1[q] = step2 - (1.0 + a1[q]) * step1;
                // d a1 / dT: the frequency's share of the stretch
                da1[q] = -r * dt * s1 / wd[q] * k2[q] / mu;
            }
            for (to, v) in [
                (&mut self.wd, wd),
                (&mut self.cs, c1),
                (&mut self.sn, s1),
                (&mut self.a1, a1),
                (&mut self.a2, a2),
                (&mut self.lim, lim),
                (&mut self.b0, b0),
                (&mut self.b1, b1),
                (&mut self.da1, da1),
            ] {
                to[at..at + TURNS].copy_from_slice(&v);
            }
        }
        for i in 0..k {
            let (w0, sigma) = (self.w0[i], self.sigma[i]);
            let w2 = w0 * w0;
            if sigma >= w0 * (1.0 - 1e-9) {
                // overdamped (a heavy touch): two real decays
                let root = (sigma * sigma - w2).max(1e-12 * w2).sqrt();
                let l2 = -sigma - root;
                let l1 = -w2 / (sigma + root);
                let (e1, e2) = ((l1 * dt).exp(), (l2 * dt).exp());
                let step = |tt: f64| (1.0 + (l2 * (l1 * tt).exp() - l1 * (l2 * tt).exp()) / (l1 - l2)) / w2;
                let a1 = e1 + e2;
                self.wd[i] = 0.0;
                self.cs[i] = 1.0;
                self.sn[i] = 0.0;
                self.a1[i] = a1;
                self.a2[i] = e1 * e2;
                self.lim[i] = a1.abs();
                self.b0[i] = step(dt);
                self.b1[i] = step(2.0 * dt) - (1.0 + a1) * step(dt);
                self.da1[i] = 0.0;
            }
        }
        // the harmonic finger: a Gaussian pad of the touch's width moving
        // as one, so its projection is the pluck's
        let h = self.touches[Touch::Harmonic as usize];
        if self.tip_at != Some((h.x, h.sw)) {
            self.tip_at = Some((h.x, h.sw));
            for i in 0..k {
                let kap = self.kap[i];
                self.tip[i] = (kap * h.x).sin() * (-0.5 * kap * kap * h.sw * h.sw).exp();
            }
        }
        self.tip_c = None;
        if geom {
            for pl in self.plucks.iter_mut() {
                pl.spec.x = pl.spec.x.min(l - 0.0005);
                pluck_shape(&pl.spec, &self.kap[..k], &mut pl.shape);
            }
        }
        if geom | std::mem::take(&mut self.dirty_frets) {
            self.frets_under();
        } else {
            self.buzz[..self.nbuzz].iter_mut().for_each(|b| b.compliance = None);
        }
    }

    /// The modes the string has at this length and tension, and what it
    /// loses by itself.
    fn lay_modes(&mut self) {
        self.len_at_last = self.len;
        let (l, t, mu, ei, dt) = (self.len, self.tension + self.press_dt, self.mu, self.ei, self.dt);
        let f_max = F_TOP.min(0.45 / dt);
        let b = PI * PI * ei / (t * l * l);
        let f0 = (t / mu).sqrt() / (2.0 * l);
        let mut k = 0;
        while k < MAX_MODES {
            let n = (k + 1) as f64;
            if n * f0 * (1.0 + b * n * n).sqrt() > f_max {
                break;
            }
            k += 1;
        }
        self.k = k.max(1);
        let p = self.p;
        for i in 0..self.k {
            let kap = (i + 1) as f64 * PI / l;
            let k2 = kap * kap;
            let w0 = ((t * k2 + ei * k2 * k2) / mu).sqrt();
            // Woodhouse 2012 eq. 4
            let eta = (t * (p.eta_f + p.eta_a / w0) + ei * p.eta_b * k2) / (t + ei * k2);
            let mut sigma = 0.5 * w0 * eta;
            // An optional smooth high-frequency loss shelf. As with the
            // preset loss, sigma = omega * eta / 2, not an output filter:
            // the bridge and sympathetic strings hear the shorter decay.
            if self.extra_loss > 0.0 {
                const WC: f64 = 2.0 * PI * 600.0;
                let w2 = w0 * w0;
                sigma += 0.5 * w0 * self.extra_loss * w2 / (w2 + WC * WC);
            }
            self.kap[i] = kap;
            self.kap2[i] = kap * kap;
            self.kap3[i] = kap * k2;
            self.w0[i] = w0;
            self.own[i] = sigma;
        }
    }

    /// The frets the string may hit, their clearances, and the contact
    /// spring. Geometry (s = distance from the nut): the fret crowns lie
    /// on a plane bowed by the relief, 4 r u (1 - u) deep along the board;
    /// the string's rest line meets the measured heights over fret 1 and
    /// fret 12 (interpolated across the strings, scaled by the action) and
    /// runs on to the saddle. A fretted string runs from the saddle to the
    /// crown under the finger.
    fn frets_under(&mut self) {
        let nk = self.neck;
        let sc = nk.scale;
        let fret_s = |j: f64| sc * (1.0 - 2f64.powf(-j / 12.0));
        let s_end = fret_s(nk.frets as f64);
        let crown = |s: f64| {
            let u = (s / s_end).clamp(0.0, 1.0);
            -4.0 * nk.relief * u * (1.0 - u)
        };
        let t = self.index as f64 / 5.0;
        let lerp = |(bass, treble): (f64, f64)| treble + t * (bass - treble);
        let (s1, s12) = (fret_s(1.0), fret_s(12.0));
        let h1 = self.action * lerp(nk.nut_action) + crown(s1);
        let h12 = self.action * lerp(nk.action12) + crown(s12);
        let h = |s: f64| h1 + (s - s1) * (h12 - h1) / (s12 - s1);
        // nut to the saddle, set back past the scale length
        let total = sc + self.comp;
        let h_saddle = h(total);
        let l = self.len;
        let s_stop = total - l;
        let fretted = s_stop > 1e-6;
        let rest = |s: f64| {
            if fretted {
                let c = crown(s_stop);
                c + (s - s_stop) / (total - s_stop) * (h_saddle - c)
            } else {
                h(s)
            }
        };
        // candidates: frets between the stop and the saddle, ranked by
        // clearance over the fundamental's shape there
        let mut cand = [(f64::INFINITY, 0.0f64, 0.0f64); 32];
        let mut nc = 0;
        for j in 1..=nk.frets.min(31) {
            let x = sc * 2f64.powf(-(j as f64) / 12.0) + self.comp;
            if x >= l - 0.001 {
                continue;
            }
            let s = total - x;
            let clear = (rest(s) - crown(s)).max(0.05e-3);
            let px = self.pluck_x;
            let tri = if px > 0.0 && px < l {
                if x <= px {
                    x / px
                } else {
                    (l - x) / (l - px)
                }
            } else {
                0.0
            };
            let shape = (PI * x / l).sin().max(tri).max(1e-3);
            cand[nc] = (clear / shape, x, clear);
            nc += 1;
        }
        cand[..nc].sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let k = self.k;
        // where the frets stand now: a fret the string was watching keeps
        // its clearance if the new one is closer (it waits for the string,
        // see the header); one new to the watch waits wherever it stands
        let (old, n_old) = (self.buzz, self.nbuzz);
        let now = |x: f64| old[..n_old].iter().find(|b| b.x == x).map_or(f64::INFINITY, |b| b.clear);
        self.nbuzz = nc.min(BUZZ_FRETS);
        self.min_clear = f64::INFINITY;
        self.raised = false;
        for j in 0..self.nbuzz {
            let (_, x, target) = cand[j];
            let sv = &mut self.buzz_sin[j * MAX_MODES..(j + 1) * MAX_MODES];
            for (s, kap) in sv.iter_mut().zip(&self.kap[..k]) {
                *s = (kap * x).sin();
            }
            let clear = target.max(now(x));
            self.buzz[j] = BuzzFret { x, target, clear, compliance: None };
            self.min_clear = self.min_clear.min(target);
            self.raised |= clear > target;
        }
        // the spring: half the explicit stability limit for the point's
        // effective mass mu L / K, with light (5% critical) contact damping
        let m_eff = self.mu * l / k as f64;
        self.kc = 0.5 * m_eff / (self.dt * self.dt);
        self.rc = 2.0 * 0.05 * (self.kc * m_eff).sqrt();
    }

    /// How far the string gives at fret `j` of those in one step. A pick on
    /// the string changes it every sample, for all of them, and few are ever
    /// touched meanwhile: so it is worked out for the one that is.
    fn fret_gives(&self, j: usize) -> f64 {
        self.buzz[j].compliance.unwrap_or_else(|| self.gives(&self.buzz_sin[j * MAX_MODES..]))
    }

    /// The same at the harmonic finger.
    fn tip_gives(&self) -> f64 {
        self.tip_c.unwrap_or_else(|| self.gives(&self.tip))
    }

    /// How far the string gives in one step where `shape` projects on it.
    fn gives(&self, shape: &[f64]) -> f64 {
        let g = 2.0 / (self.mu * self.len);
        shape[..self.k].iter().zip(&self.b0).fold(0.0, |sum, (s, b0)| sum + g * b0 * s * s)
    }

    /// The state's sums: the stretch dT and the bridge-end slopes.
    #[inline(always)]
    fn sums(&mut self) {
        let (_, s2, z1, z3, y1, y3) = self.state_sums();
        self.dtm = 0.25 * self.ea * s2;
        self.sz1 = z1;
        self.sz3 = z3;
        self.sy1 = y1;
        self.sy3 = y3;
    }

    /// sum |qz| (the fret watch), sum kappa^2 (qz^2 + qy^2) and the
    /// bridge-end slopes. Each sum runs in LANES interleaved partial sums
    /// (mode i into lane i % LANES), added pairwise at the end, then the
    /// modes past the last whole group: a fixed order, so the same bits on
    /// every machine and run, and SIMD where one running sum was a chain
    /// of dependent adds.
    #[inline(always)]
    fn state_sums(&self) -> (f64, f64, f64, f64, f64, f64) {
        let k = self.k;
        let (kap, kap2, kap3, qz, qy) = (&self.kap[..k], &self.kap2[..k], &self.kap3[..k], &self.qz[..k], &self.qy[..k]);
        let mut acc = [[0.0f64; LANES]; 6];
        let whole = k - k % LANES;
        for c in (0..whole).step_by(LANES) {
            let g = c..c + LANES;
            let (z4, y4) = (&qz[g.clone()], &qy[g.clone()]);
            let (k1, k2, k3) = (&kap[g.clone()], &kap2[g.clone()], &kap3[g]);
            for l in 0..LANES {
                let (z, y) = (z4[l], y4[l]);
                acc[0][l] += z.abs();
                acc[1][l] += k2[l] * (z * z + y * y);
                acc[2][l] += k1[l] * z;
                acc[3][l] += k3[l] * z;
                acc[4][l] += k1[l] * y;
                acc[5][l] += k3[l] * y;
            }
        }
        let mut r = pairwise(&acc);
        for i in whole..k {
            let (z, y) = (qz[i], qy[i]);
            r[0] += z.abs();
            r[1] += kap2[i] * (z * z + y * y);
            r[2] += kap[i] * z;
            r[3] += kap3[i] * z;
            r[4] += kap[i] * y;
            r[5] += kap3[i] * y;
        }
        (r[0], r[1], r[2], r[3], r[4], r[5])
    }
}

/// Lanes of the partial sums in the dot products below (and `state_sums`).
const LANES: usize = 4;

/// Frets measured against the string at once.
const FRETS: usize = 4;

/// sum w a for each row of weights w, in LANES interleaved partial sums,
/// added pairwise, then the tail: a fixed order, SIMD. A sum waits on its
/// own last addition, so four rows take little longer than one.
#[inline(always)]
fn dot_rows<const N: usize>(w: [&[f64]; N], a: &[f64]) -> [f64; N] {
    let k = a.len();
    let whole = k - k % LANES;
    let w = w.map(|w| &w[..k]);
    let at = |v: &[f64], i: usize| -> [f64; LANES] { v[i..i + LANES].try_into().unwrap() };
    let mut s = [[0.0f64; LANES]; N];
    for i in (0..whole).step_by(LANES) {
        let a4 = at(a, i);
        for f in 0..N {
            let w4 = at(w[f], i);
            for l in 0..LANES {
                s[f][l] += a4[l] * w4[l];
            }
        }
    }
    let mut r = pairwise(&s);
    for f in 0..N {
        for i in whole..k {
            r[f] += a[i] * w[f][i];
        }
    }
    r
}

/// sum w (a - b), as `dot_rows`.
#[inline(always)]
fn dot_diff(w: &[f64], a: &[f64], b: &[f64]) -> f64 {
    let k = w.len();
    let (a, b) = (&a[..k], &b[..k]);
    let mut s = [0.0f64; LANES];
    let whole = k - k % LANES;
    for ((w4, a4), b4) in w[..whole].chunks_exact(LANES).zip(a.chunks_exact(LANES)).zip(b.chunks_exact(LANES)) {
        for l in 0..LANES {
            s[l] += w4[l] * (a4[l] - b4[l]);
        }
    }
    let mut r = (s[0] + s[1]) + (s[2] + s[3]);
    for i in whole..k {
        r += w[i] * (a[i] - b[i]);
    }
    r
}

/// `x.clamp(-lim, lim)` for lim > 0 without clamp's ordering assert, so a
/// loop of them vectorizes; the same value for every non-NaN x.
#[inline(always)]
fn clamp(x: f64, lim: f64) -> f64 {
    let x = if x < -lim { -lim } else { x };
    if x > lim {
        lim
    } else {
        x
    }
}

/// A pluck's projection on each mode: sin(kappa x) times the transform of
/// a unit-area Gaussian of standard deviation width/4 (its ends ~2 sigma).
fn pluck_shape(spec: &PluckSpec, kap: &[f64], out: &mut [f64]) {
    let sw = 0.25 * spec.width.max(4e-4);
    for (o, &k) in out.iter_mut().zip(kap) {
        *o = (k * spec.x).sin() * (-0.5 * k * k * sw * sw).exp();
    }
}

/// Modes whose decay and turn are worked out abreast.
const TURNS: usize = 4;

/// e^-x of every lane, for 0 <= x < 700, within a unit in the last place or
/// two: a power of two times a Taylor series. A pick on the string asks for
/// this and for `sin_cos` of every mode in every sample, and the C library
/// answers one at a time.
#[inline(always)]
fn exp_neg(x: [f64; TURNS]) -> [f64; TURNS] {
    // 1/n!, from n = 13 down
    const INV: [f64; 14] = {
        let mut c = [1.0; 14];
        let mut i = 13;
        while i > 0 {
            c[i - 1] = c[i] * (14 - i) as f64;
            i -= 1;
        }
        let mut n = 0;
        while n < 14 {
            c[n] = 1.0 / c[n];
            n += 1;
        }
        c
    };
    let mut out = [0.0; TURNS];
    for q in 0..TURNS {
        let near = x[q] * std::f64::consts::LOG2_E + ROUND;
        let k = near - ROUND;
        let r = (k * 0.6931471803691238 - x[q]) + k * 1.9082149292705877e-10;
        let mut p = 0.0;
        for c in INV {
            p = p * r + c;
        }
        // (the low bits of `near` are k)
        out[q] = p * f64::from_bits(1023u64.wrapping_sub(near.to_bits() & 0xfff) << 52);
    }
    out
}

/// Sine and cosine of every lane, for 0 <= x < 3.9, as `exp_neg`: the
/// polynomials are fdlibm's.
#[inline(always)]
fn sin_cos(x: [f64; TURNS]) -> ([f64; TURNS], [f64; TURNS]) {
    const S: [f64; 6] = [
        1.58969099521155010221e-10,
        -2.50507602534068634195e-08,
        2.75573137070700676789e-06,
        -1.98412698298579493134e-04,
        8.33333333332248946124e-03,
        -1.66666666666666324348e-01,
    ];
    const C: [f64; 6] = [
        -1.13596475577881948265e-11,
        2.08757232129817482790e-09,
        -2.75573143513906633035e-07,
        2.48015872894767294178e-05,
        -1.38888888888741095749e-03,
        4.16666666666666019037e-02,
    ];
    let (mut sin, mut cos) = ([0.0; TURNS], [0.0; TURNS]);
    for q in 0..TURNS {
        // quarter turns, and what is left of the angle
        let k = (x[q] * std::f64::consts::FRAC_2_PI + ROUND) - ROUND;
        let r = (x[q] - k * 1.5707963267341256) - k * 6.077100506506192e-11;
        let z = r * r;
        let (mut s, mut c) = (0.0, 0.0);
        for n in 0..6 {
            s = s * z + S[n];
            c = c * z + C[n];
        }
        let (s, c) = (r + r * z * s, (1.0 - 0.5 * z) + z * z * c);
        let (up, over) = (k == 1.0, k == 2.0);
        sin[q] = if up { c } else if over { -s } else { s };
        cos[q] = if up { -s } else if over { -c } else { c };
    }
    (sin, cos)
}

/// Adding it and taking it away again rounds to a whole number.
const ROUND: f64 = 6755399441055744.0;

/// What every mode of a string holds, side by side: displacement and velocity
/// away from the top, then the same two along it.
const FIELDS: usize = 4;
type Fields = [f64; FIELDS];
/// Grid points `project` works abreast.
const ABREAST: usize = 4;

/// Project the fields sum_i a[i] sin((i+1) pi x / l_old), at rest beyond
/// l_old, onto the modes of length l_new (out[j], j < out.len()), by the
/// midpoint rule on a grid of 2K + 32 points (exact for the sines when the
/// lengths agree). When the string got shorter the finger pins it at the
/// new end: the kept part takes the string's static response to a force
/// there, a straight line from the bridge, so the field less
/// u(l_new) x / l_new (cutting it off instead, or easing it to zero over a
/// few mm, makes a kink whose stretch is new energy: 7x the string's in a
/// test). Sines come from recurrences: no trig per point. The fields share
/// them, and a few grid points go abreast, because a recurrence waits for
/// itself: six frets put down at once took longer than 64 frames. Every sum
/// is still made in the order of the grid.
fn project(a: &[Fields], l_old: f64, out: &mut [Fields], l_new: f64) {
    let n = 2 * a.len().max(out.len()) + 32;
    let dx = l_new / n as f64;
    out.fill([0.0; FIELDS]);
    let (ds_o, dc_o) = (PI * dx / l_old).sin_cos();
    let (ds_n, dc_n) = (PI * dx / l_new).sin_cos();
    let (mut so, mut co) = (0.5 * PI * dx / l_old).sin_cos();
    let (mut sn, mut cn) = (0.5 * PI * dx / l_new).sin_cos();
    // the fields at the new end (zero unless the string got shorter)
    let mut u_end = [0.0; FIELDS];
    if l_new < l_old {
        let (s1, c1) = (PI * l_new / l_old).sin_cos();
        let (mut sp, mut s) = (0.0, s1);
        for a in a {
            for (u, a) in u_end.iter_mut().zip(a) {
                *u += a * s;
            }
            let nx = 2.0 * c1 * s - sp;
            sp = s;
            s = nx;
        }
    }
    let w = 2.0 / n as f64;
    let mut i = 0;
    while i < n {
        // the next points on the old string: where they are, and the sine and
        // twice the cosine each recurrence starts from (0 on lanes left over)
        let mut x = [0.0; ABREAST];
        let (mut old, mut new) = ([[0.0; ABREAST]; 2], [[0.0; ABREAST]; 2]);
        for (q, x) in x.iter_mut().enumerate() {
            let at = (i as f64 + 0.5) * dx;
            if i == n || at >= l_old {
                i = n;
                break;
            }
            *x = at;
            (old[0][q], old[1][q]) = (so, 2.0 * co);
            (new[0][q], new[1][q]) = (sn, 2.0 * cn);
            (so, co) = (so * dc_o + co * ds_o, co * dc_o - so * ds_o);
            (sn, cn) = (sn * dc_n + cn * ds_n, cn * dc_n - sn * ds_n);
            i += 1;
        }
        // the fields there
        let mut u = [[0.0; ABREAST]; FIELDS];
        let (mut sp, [mut s, two_c]) = ([0.0; ABREAST], old);
        for a in a {
            for (u, a) in u.iter_mut().zip(a) {
                for q in 0..ABREAST {
                    u[q] += a * s[q];
                }
            }
            for q in 0..ABREAST {
                (sp[q], s[q]) = (s[q], two_c[q] * s[q] - sp[q]);
            }
        }
        let mut wu = [[0.0; FIELDS]; ABREAST];
        for q in 0..ABREAST {
            for f in 0..FIELDS {
                wu[q][f] = w * (u[f][q] - u_end[f] * x[q] / l_new);
            }
        }
        // and what each new mode has of them, point after point
        let (mut sp, [mut s, two_c]) = ([0.0; ABREAST], new);
        for o in out.iter_mut() {
            for (wu, s) in wu.iter().zip(&s) {
                for f in 0..FIELDS {
                    o[f] += wu[f] * s;
                }
            }
            for q in 0..ABREAST {
                (sp[q], s[q]) = (s[q], two_c[q] * s[q] - sp[q]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guitar::presets::Preset;
    use crate::physical::tests::{level_at, measure_hz};

    const SR: f64 = 48000.0;

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    fn midi_hz(m: f64) -> f64 {
        440.0 * 2f64.powf((m - 69.0) / 12.0)
    }

    /// String `i` (0 = high e) of a preset, standard tuning.
    fn string(preset: Preset, i: usize) -> GString {
        let p = preset.strings()[i];
        GString::new(p, preset.neck(), p.note, SR, i)
    }

    fn pluck_at(x: f64, force: f64, angle: f64) -> PluckSpec {
        PluckSpec { x, force, angle, width: 0.002, t_stick: 0.002, t_release: 0.0002, r_contact: 0.0 }
    }

    /// The bridge force (z, y) over `secs`, the bridge held still.
    fn run(s: &mut GString, secs: f64) -> (Vec<f32>, Vec<f32>) {
        let n = (secs * SR) as usize;
        let (mut z, mut y) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for _ in 0..n {
            let (fz, fy) = s.bridge_force(0.0, 0.0);
            z.push(fz as f32);
            y.push(fy as f32);
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        (z, y)
    }

    #[test]
    fn tensions_match_the_charts() {
        // D'Addario charts at 25.5" (647.7 mm); ours are at the necks' own
        // scales (steel 645.16 mm: T ~0.8% lower), the stiffness term apart
        let ej16 = [103.9, 103.7, 133.6, 133.1, 128.7, 111.0];
        let ej45 = [16.23, 12.04, 11.88, 15.62, 15.89, 14.19].map(|lb| lb * 4.448);
        for (preset, chart, scale_ref) in [(Preset::Steel, ej16, 0.6477), (Preset::Nylon, ej45, 0.650)] {
            for i in 0..6 {
                let s = string(preset, i);
                // the open length runs to the saddle, set back past the scale
                let l = s.scale();
                let want = chart[i] * (l / scale_ref).powi(2);
                let got = s.tension();
                println!("{preset:?} string {}: T {got:.1} N (chart {want:.1}), B {:.2e}", i + 1, inharmonicity(&s.p, l, midi_hz(s.p.note as f64)));
                assert!((got / want - 1.0).abs() < 0.03, "{preset:?} {i}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn open_and_fretted_pitch() {
        for preset in [Preset::Steel, Preset::Nylon] {
            for i in 0..6 {
                let mut s = string(preset, i);
                s.pluck(pluck_at(0.12, 0.05, 0.5 * PI));
                let (z, _) = run(&mut s, 1.6);
                let want = midi_hz(s.p.note as f64);
                let got = measure_hz(&z, SR as f32, want, 0.3, 1.3);
                println!("{preset:?} open {}: {:.3} cents", i + 1, cents(got, want));
                assert!(cents(got, want).abs() < 0.5, "{preset:?} {i}: {got} vs {want}");
            }
        }
        // fretted: the press raises the tension, the saddle's setback puts
        // the 12th fret back on the octave, so the low frets play sharp
        // (about 3.4 cents at the 5th on the low E; the 1st, 6.6)
        for (fret, lo, hi) in [(1.0f32, 4.0, 9.0), (5.0, 1.5, 5.5), (12.0, -0.5, 0.5)] {
            let mut s = string(Preset::Steel, 5);
            s.set_fret(fret, FretMove::Place);
            s.pluck(pluck_at(0.1, 0.05, 0.5 * PI));
            let (z, _) = run(&mut s, 1.6);
            let want = midi_hz(40.0 + fret as f64);
            let got = measure_hz(&z, SR as f32, want, 0.3, 1.3);
            let c = cents(got, want);
            println!("low E fret {fret}: {c:.3} cents (press {:.2} N, saddle back {:.2} mm)", s.press_tension(), 1e3 * s.saddle_setback());
            assert!(c > lo && c < hi, "fret {fret}: {got} vs {want} ({c:.2} c)");
        }
    }

    /// The saddle a luthier would cut for this set intonated at the 12th
    /// fret: about 2-3 mm back on the high e, the B string 1.5-2.5 mm behind
    /// it (the usual step in a compensated saddle), 4-5 mm on the low E.
    #[test]
    fn saddle_setback_is_a_compensated_saddle() {
        let c: Vec<f64> = (0..6).map(|i| 1e3 * string(Preset::Steel, i).saddle_setback()).collect();
        println!("saddle setback, mm, e..E: {c:.2?}");
        assert!((1.5..3.5).contains(&c[0]), "{c:?}");
        assert!(c[1] - c[0] > 1.0 && c[1] - c[0] < 3.0, "{c:?}");
        assert!((3.5..6.0).contains(&c[5]), "{c:?}");
        // an open string is untouched by the press
        let s = string(Preset::Steel, 0);
        assert_eq!(s.press_tension(), 0.0);
    }

    #[test]
    fn partials_stretch_as_b_says() {
        let mut s = string(Preset::Steel, 5);
        let l = s.length();
        s.pluck(pluck_at(0.093 * l, 0.05, 0.5 * PI));
        let (z, _) = run(&mut s, 1.6);
        let f1 = midi_hz(40.0);
        let b = inharmonicity(&s.p, l, f1);
        for k in 1..=12 {
            let kf = k as f64;
            let want = kf * f1 * ((1.0 + b * kf * kf) / (1.0 + b)).sqrt();
            let got = measure_hz(&z, SR as f32, want, 0.2, 1.2);
            let harm = cents(want, kf * f1);
            println!("partial {k}: {:.2} cents off B's, stretch {harm:.2} cents", cents(got, want));
            assert!(cents(got, want).abs() < 1.5, "partial {k}: {got} vs {want}");
        }
    }

    #[test]
    fn extra_loss_shortens_upper_partials_without_retuning() {
        let mut s = string(Preset::Steel, 5);
        let before = s.a2.clone();
        let frequencies = s.w0.clone();
        s.set_loss(1.0);
        s.recompute();
        // a2 = exp(-2 sigma dt); compare actual pole radii, per second.
        let extra = |i: usize| (before[i] / s.a2[i]).ln() / (2.0 * s.dt);
        assert!(extra(0) > 0.0 && extra(0) < 0.05);
        assert!(extra(11) > 8.0);
        assert_eq!(s.w0, frequencies);
        s.set_loss(0.0);
        s.recompute();
        assert_eq!(s.a2, before);
    }

    #[test]
    fn decay_matches_the_loss_model() {
        for (preset, i) in [(Preset::Steel, 5), (Preset::Steel, 0), (Preset::Nylon, 2)] {
            let mut s = string(preset, i);
            let l = s.length();
            s.pluck(pluck_at(0.11 * l, 0.05, 0.5 * PI));
            let (z, _) = run(&mut s, 2.0);
            for k in [1usize, 5] {
                let hz = s.partial_hz(k);
                let (a, b) = (level_at(&z, SR as f32, hz, 0.3), level_at(&z, SR as f32, hz, 1.3));
                let got = (a / b).ln();
                // the model: Woodhouse 2012 eq. 4 straight from the presets
                let p = s.p;
                let (t, ei) = (s.tension(), p.ei());
                let kap = k as f64 * PI / l;
                let w = 2.0 * PI * hz;
                let eta = (t * (p.eta_f + p.eta_a / w) + ei * p.eta_b * kap * kap) / (t + ei * kap * kap);
                let want = 0.5 * w * eta;
                println!("{preset:?} string {} partial {k}: sigma {got:.3} /s, model {want:.3}", i + 1);
                assert!((got / want - 1.0).abs() < 0.1, "{preset:?} {i} k{k}: {got} vs {want}");
            }
        }
    }

    /// `project` as it was: one field, one grid point at a time.
    fn project_alone(a: &[f64], l_old: f64, out: &mut [f64], l_new: f64) {
        let (ko, kn) = (a.len(), out.len());
        let n = 2 * ko.max(kn) + 32;
        let dx = l_new / n as f64;
        out.fill(0.0);
        let (ds_o, dc_o) = (PI * dx / l_old).sin_cos();
        let (ds_n, dc_n) = (PI * dx / l_new).sin_cos();
        let (mut so, mut co) = (0.5 * PI * dx / l_old).sin_cos();
        let (mut s_n, mut c_n) = (0.5 * PI * dx / l_new).sin_cos();
        // the field at the new end (zero unless the string got shorter)
        let mut u_end = 0.0;
        if l_new < l_old {
            let (s1, c1) = (PI * l_new / l_old).sin_cos();
            let (mut sp, mut s) = (0.0, s1);
            for &ai in a {
                u_end += ai * s;
                let nx = 2.0 * c1 * s - sp;
                sp = s;
                s = nx;
            }
        }
        let w = 2.0 / n as f64;
        for i in 0..n {
            let x = (i as f64 + 0.5) * dx;
            if x >= l_old {
                break;
            }
            let mut u = 0.0;
            let (mut sp, mut s, two_c) = (0.0, so, 2.0 * co);
            for &ai in a {
                u += ai * s;
                let nx = two_c * s - sp;
                sp = s;
                s = nx;
            }
            u -= u_end * x / l_new;
            let wu = w * u;
            let (mut sp, mut s, two_c) = (0.0, s_n, 2.0 * c_n);
            for o in out.iter_mut() {
                *o += wu * s;
                let nx = two_c * s - sp;
                sp = s;
                s = nx;
            }
            let (a_s, a_c) = (so * dc_o + co * ds_o, co * dc_o - so * ds_o);
            so = a_s;
            co = a_c;
            let (b_s, b_c) = (s_n * dc_n + c_n * ds_n, c_n * dc_n - s_n * ds_n);
            s_n = b_s;
            c_n = b_c;
        }
    }

    /// Four fields and several grid points abreast give what each field gives
    /// on its own, to the bit: longer, shorter, equal, and by a hair.
    #[test]
    fn fields_projected_together_are_each_as_if_alone() {
        let mut r = crate::rng::Rng::new(crate::rng::seed(77));
        for (ko, kn) in [(1, 1), (53, 67), (67, 53), (100, 101), (147, 60), (60, 147), (MAX_MODES, MAX_MODES)] {
            for (l_old, l_new) in [(0.65, 0.65), (0.65, 0.5474), (0.5474, 0.65), (0.65, 0.2), (0.2, 0.65), (0.6, 0.6001)] {
                let a: Vec<Fields> = (0..ko).map(|i| std::array::from_fn(|_| r.bipolar() as f64 / (1.0 + i as f64))).collect();
                let mut out = vec![[1.0; FIELDS]; kn];
                project(&a, l_old, &mut out, l_new);
                for f in 0..FIELDS {
                    let one: Vec<f64> = a.iter().map(|a| a[f]).collect();
                    let mut alone = vec![0.0; kn];
                    project_alone(&one, l_old, &mut alone, l_new);
                    let same = out.iter().zip(&alone).all(|(o, b)| o[f].to_bits() == b.to_bits());
                    assert!(same, "{ko} modes at {l_old} m onto {kn} at {l_new} m, field {f}");
                }
            }
        }
    }

    #[test]
    fn projection_is_exact_at_the_same_length() {
        let a: Vec<f64> = (0..100).map(|i| ((i * 37 % 11) as f64 - 5.0) / (1.0 + i as f64)).collect();
        // (every field the same)
        let all = |a: &[f64], l_new: f64| -> Vec<f64> {
            let a: Vec<Fields> = a.iter().map(|&x| [x; FIELDS]).collect();
            let mut out = vec![[0.0; FIELDS]; 100];
            project(&a, 0.6, &mut out, l_new);
            out.iter().map(|o| o[0]).collect()
        };
        let out = all(&a, 0.6);
        let err = a.iter().zip(&out).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        println!("projection identity error {err:.2e}");
        assert!(err < 1e-9, "{err}");
        // a single mode onto a string 3/4 as long: the norm cannot grow
        let mut b = vec![0.0; 100];
        b[0] = 1.0;
        let out = all(&b, 0.45);
        let n2: f64 = out.iter().map(|x| x * x).sum();
        println!("mode 1 onto 3/4 length: |q|^2 {n2:.3}, first {:?}", &out[..4]);
        assert!(n2 < 1.0);
    }

    #[test]
    fn fret_change_keeps_energy_plausible() {
        let mut s = string(Preset::Steel, 5);
        s.pluck(pluck_at(0.1, 1.0, 0.5 * PI));
        run(&mut s, 0.2);
        let e0 = s.energy();
        s.set_fret(5.0, FretMove::Place);
        let e1 = s.energy();
        println!("energy before {e0:.3e} J, after fret 5 {e1:.3e} ({:.2})", e1 / e0);
        assert!(e1 < 1.02 * e0 && e1 > 0.2 * e0, "{e0} -> {e1}");
        // and it now sounds at fret 5 (a few cents sharp: the press)
        let (z, _) = run(&mut s, 1.4);
        let want = midi_hz(45.0);
        let got = measure_hz(&z, SR as f32, want, 0.2, 1.2);
        assert!(cents(got, want) > 1.0 && cents(got, want) < 6.0, "{got} vs {want}");
        // lifting back to open: nothing is gained from nowhere
        let e2 = s.energy();
        s.set_fret(0.0, FretMove::Place);
        let e3 = s.energy();
        println!("lift: {e2:.3e} -> {e3:.3e}");
        assert!(e3 < 1.02 * e2 && e3 > 0.5 * e2, "{e2} -> {e3}");
        // a hammer-on from silence speaks
        let mut h = string(Preset::Steel, 5);
        h.set_fret(3.0, FretMove::Hammer);
        run(&mut h, 0.01);
        assert!(h.energy() > 0.0);
    }

    #[test]
    fn legato_force_controls_the_extra_impulse() {
        for (full, scaled, from, to) in [
            (FretMove::Hammer, FretMove::HammerForce as fn(f32) -> FretMove, 0.0, 3.0),
            (FretMove::Pull, FretMove::PullForce as fn(f32) -> FretMove, 5.0, 2.0),
        ] {
            let energy = |how| {
                let mut s = string(Preset::Steel, 1);
                s.set_fret(from, FretMove::Place);
                s.set_fret(to, how);
                run(&mut s, 0.02);
                assert_eq!(s.fret(), to);
                s.energy()
            };
            let normal = energy(full);
            assert_eq!(energy(scaled(1.0)), normal);
            assert_eq!(energy(scaled(0.0)), 0.0);
            let soft = energy(scaled(0.4));
            assert!(soft > 0.0 && soft < normal, "{soft} vs {normal}");
        }
    }

    #[test]
    fn nail_release_does_not_depend_on_block_phase() {
        // A hard nail at 48 kHz slips in about four samples. Moving the
        // same isolated note through a block must not change its tone.
        let mut levels = Vec::new();
        for phase in 0..BLOCK {
            let mut s = string(Preset::Steel, 0);
            for _ in 0..phase { s.step(0.0, 0.0, 0.0, 0.0); }
            s.pluck(PluckSpec {
                t_stick: 0.014, t_release: 0.00008, r_contact: 1.7,
                ..pluck_at(0.105, 0.35, 0.5 * PI)
            });
            let (z, _) = run(&mut s, 0.036);
            let e: f64 = z[(0.015 * SR) as usize..].iter().map(|&v| (v as f64).powi(2)).sum();
            levels.push(10.0 * e.log10());
        }
        let spread = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - levels.iter().copied().fold(f64::INFINITY, f64::min);
        println!("nail release block-phase spread: {spread:.4} dB");
        assert!(spread < 0.05);
    }

    #[test]
    fn slide_steps_through_the_frets() {
        // the finger slides 10 -> 12 over 60 ms: the string sounds fret 10,
        // then 11, then 12, never in between (the recording's own slide,
        // ref 3.49-3.56 s: C#6 1131 Hz, D6 1192-1204 Hz for 25-30 ms, D#6
        // 1267 Hz), and keeps sounding
        let mut s = string(Preset::Steel, 0);
        s.set_fret(10.0, FretMove::Place);
        s.pluck(pluck_at(0.1, 0.5, 0.5 * PI));
        run(&mut s, 0.1);
        let e0 = s.energy();
        s.slide_to(12.0, 0.06);
        let mut seen = Vec::new();
        let mut at11 = 0usize;
        let n = (0.07 * SR) as usize;
        for _ in 0..n {
            s.step(0.0, 0.0, 0.0, 0.0);
            let f = s.fret() as f64;
            if seen.last() != Some(&f) {
                seen.push(f);
            }
            if f == 11.0 {
                at11 += 1;
            }
        }
        let share = at11 as f64 / (0.06 * SR);
        println!("slide 10 -> 12: frets {seen:?}, {:.0}% of the slide on 11", 100.0 * share);
        assert_eq!(seen, vec![10.0, 11.0, 12.0]);
        assert!(share > 0.2 && share < 0.6, "{share}");
        let e1 = s.energy();
        println!("energy {e0:.3e} -> {e1:.3e}");
        assert!(e1 > 0.2 * e0 && e1 < 1.5 * e0, "{e0} -> {e1}");
        let (z, _) = run(&mut s, 1.0);
        let want = midi_hz(s.p.note as f64 + 12.0);
        let got = measure_hz(&z, SR as f32, want, 0.1, 0.9);
        assert!(cents(got, want).abs() < 1.0, "{got} vs {want}");
    }

    #[test]
    fn hard_pluck_on_low_action_buzzes() {
        let peak = |action: f64, force: f64| {
            let mut s = string(Preset::Steel, 5);
            s.set_fret(3.0, FretMove::Place);
            s.set_action(action);
            s.pluck(pluck_at(0.1, force, 0.5 * PI));
            let mut m: f64 = 0.0;
            for _ in 0..(0.5 * SR) as usize {
                s.step(0.0, 0.0, 0.0, 0.0);
                m = m.max(s.contact_force());
            }
            (m, s.energy())
        };
        let (hard, e_hard) = peak(0.3, 5.0);
        let (soft, _) = peak(1.0, 0.3);
        println!("buzz: hard low action {hard:.3} N peak (energy {e_hard:.2e}), soft normal {soft:.3} N");
        assert!(hard > 0.01, "{hard}");
        assert_eq!(soft, 0.0);
        assert!(e_hard.is_finite() && e_hard < 1e-2);
    }

    /// The action stepped 2.0 <-> 0.2 at 27 Hz under a ringing slack
    /// string (string 2 let down to A1): the frets come up under it and
    /// drop away 54 times a second. A setup change does no work on the
    /// string, so once the pluck has let go its energy never grows (it
    /// used to: each step put the frets inside the string and the contact
    /// spring threw it off, more each time, until it ran to infinity).
    #[test]
    fn stepped_action_on_a_slack_string_adds_no_energy() {
        let p = Preset::Steel.strings()[1];
        let mut s = GString::new(p, Preset::Steel.neck(), 33.0, SR, 1);
        s.set_action(0.2);
        s.pluck(pluck_at(0.06, 0.1, 0.5 * PI));
        for _ in 0..(0.01 * SR) as usize {
            s.step(0.0, 0.0, 0.0, 0.0);
        }
        let e0 = s.energy();
        let (mut e_max, mut buzzed) = (0.0f64, 0.0f64);
        let half = (SR / 54.0) as usize;
        for n in 0..(2.0 * SR) as usize {
            if n % half == 0 {
                s.set_action(if (n / half) % 2 == 0 { 2.0 } else { 0.2 });
            }
            s.step(0.0, 0.0, 0.0, 0.0);
            e_max = e_max.max(s.energy());
            buzzed = buzzed.max(s.contact_force());
        }
        println!("stepped action, slack string: energy {e0:.3e} after the pluck, {e_max:.3e} max, contact {buzzed:.3} N peak");
        assert!(e_max.is_finite() && e_max < 1.25 * e0, "{e0} -> {e_max}");
        assert!(buzzed > 0.0, "the slack string never met a fret");
    }

    #[test]
    fn rest_stroke_over_the_board_end_slaps_the_frets() {
        // a hard thumb at 0.38 of the scale (over frets 17-18 on a 14-fret
        // body) on the open D string at the setup's normal action: pulled
        // mostly along the top it grazes the frets under the hand (about
        // 1 N peak); pushed into the top (a rest stroke or slap) it hits
        // them several times harder
        let peak = |angle: f64| {
            let mut s = string(Preset::Steel, 3);
            s.pluck(pluck_at(0.245, 4.0, angle));
            let mut m: f64 = 0.0;
            for _ in 0..(0.3 * SR) as usize {
                s.step(0.0, 0.0, 0.0, 0.0);
                m = m.max(s.contact_force());
            }
            (m, s.energy())
        };
        let (free, _) = peak(0.33);
        let (slap, e) = peak(-1.2);
        println!("thumb 4 N at 0.245 m: free stroke {free:.3} N fret contact, slap {slap:.3} N");
        assert!(slap > 0.5 && slap > 4.0 * free, "free {free} slap {slap}");
        assert!(e.is_finite());
    }

    #[test]
    fn tension_modulation_starts_sharp() {
        let early = |force: f64| {
            let mut s = string(Preset::Steel, 5);
            s.pluck(pluck_at(0.13, force, 0.0));
            let (_, y) = run(&mut s, 1.5);
            let f1 = midi_hz(40.0);
            (cents(measure_hz(&y, SR as f32, f1, 0.02, 0.12), f1), cents(measure_hz(&y, SR as f32, f1, 1.0, 1.35), f1))
        };
        let (hard, hard_late) = early(4.0);
        let (soft, _) = early(0.1);
        println!("tension modulation: hard {hard:.2} cents early, {hard_late:.2} late; soft {soft:.3}");
        assert!(hard > 3.0, "{hard}");
        assert!(hard_late < hard);
        assert!(soft.abs() < 0.5, "{soft}");
    }

    #[test]
    fn natural_harmonic_leaves_the_octave() {
        let mut s = string(Preset::Steel, 5);
        let l = s.length();
        s.touch(Touch::Harmonic, 0.5 * l, 0.004, 6.0);
        s.pluck(pluck_at(0.12, 1.0, 0.5 * PI));
        let (mut z, _) = run(&mut s, 0.1);
        s.untouch(Touch::Harmonic);
        let (z2, _) = run(&mut s, 1.0);
        z.extend(z2);
        let f1 = midi_hz(40.0);
        let p1 = level_at(&z, SR as f32, s.partial_hz(1), 0.5);
        let p2 = level_at(&z, SR as f32, s.partial_hz(2), 0.5);
        println!("harmonic: partial 2 over 1 by {:.1} dB (f1 {f1:.1})", 20.0 * (p2 / p1).log10());
        assert!(p2 > 10.0 * p1, "{p1} {p2}");
    }

    /// A row's sum has the same bits alone and beside others.
    #[test]
    fn a_row_is_summed_the_same_in_any_company() {
        let mut r = crate::rng::Rng::new(9);
        for k in 0..40 {
            let mut v = || (0..k).map(|_| r.bipolar() as f64).collect::<Vec<f64>>();
            let (a, w) = (v(), [v(), v(), v(), v()]);
            let together = dot_rows([&w[0], &w[1], &w[2], &w[3]], &a);
            for (w, sum) in w.iter().zip(together) {
                assert_eq!(dot_rows([w], &a)[0].to_bits(), sum.to_bits(), "{k} modes");
            }
        }
    }

    /// Whatever the machine has, a string that is plucked, buzzes on its
    /// frets, is held to a harmonic and slides moves as the plain code says.
    #[test]
    fn a_wider_machine_plays_the_same_string() {
        for (preset, index) in [(Preset::Steel, 5), (Preset::Nylon, 0)] {
            let play = |step: fn(&mut GString, f64, f64, f64, f64)| -> Vec<u64> {
                let mut s = string(preset, index);
                s.set_action(0.3);
                s.pluck(PluckSpec { r_contact: 2.0, ..pluck_at(0.12, 6.0, 1.2) });
                let mut heard = Vec::new();
                let mut buzzed = false;
                for n in 0..12_000 {
                    match n {
                        3_000 => s.touch(Touch::Harmonic, 0.5 * s.length(), 0.01, 1.0),
                        5_000 => s.lift_now(Touch::Harmonic),
                        6_000 => s.slide_to(3.0, 0.05),
                        _ => {}
                    }
                    let push = 1e-6 * (0.05 * n as f64).sin();
                    step(&mut s, push, 0.0, 0.3 * push, -0.2 * push);
                    buzzed |= s.contact_force() > 0.0;
                    let (z, y) = s.bridge_force(0.0, 0.0);
                    heard.extend([z.to_bits(), y.to_bits()]);
                }
                assert!(buzzed, "string {index} met no fret");
                heard
            };
            assert!(play(GString::step) == play(GString::step_plain), "string {index}");
        }
    }

    /// The lanes' exponential, sine and cosine against the C library's.
    #[test]
    fn lanes_turn_as_the_library_does() {
        let (mut fall, mut turn) = (0.0f64, 0.0f64);
        for n in 0..200_000 {
            let x = std::array::from_fn(|q| (n * TURNS + q) as f64 * 4.8e-6);
            let (e, (s, c)) = (exp_neg(x), sin_cos(x));
            for q in 0..TURNS {
                fall = fall.max((e[q] / (-x[q]).exp() - 1.0).abs());
                turn = turn.max((s[q] - x[q].sin()).abs()).max((c[q] - x[q].cos()).abs());
            }
        }
        for x in [20.0, 300.0, 690.0f64] {
            fall = fall.max((exp_neg([x; TURNS])[0] / (-x).exp() - 1.0).abs());
        }
        println!("exp {fall:.1e}, sin and cos {turn:.1e}");
        assert!(fall < 1e-15 && turn < 5e-16, "{fall:e} {turn:e}");
    }

    /// Every mode's step is what the formulas say with the C library's
    /// functions, held by nothing, by a finger, and by a heavy palm that
    /// leaves some modes no turn at all.
    #[test]
    fn a_held_string_takes_the_step_it_should() {
        let mut stopped = 0;
        for (index, hold) in [(0, 0.0), (0, 2.0), (3, 0.3), (5, 2.0), (5, 400.0)] {
            let mut s = string(Preset::Steel, index);
            if hold > 0.0 {
                s.touch(Touch::Palm, 0.02, 0.02, hold);
                run(&mut s, 0.1);
            }
            let dt = s.dt;
            for i in 0..s.k {
                let (w0, sigma) = (s.w0[i], s.sigma[i]);
                if sigma >= w0 * (1.0 - 1e-9) {
                    stopped += 1;
                    assert_eq!(s.wd[i], 0.0);
                    continue;
                }
                let wd = (w0 * w0 - sigma * sigma).sqrt();
                let step = |t: f64| (1.0 - (-sigma * t).exp() * ((wd * t).cos() + sigma / wd * (wd * t).sin())) / (w0 * w0);
                let a1 = 2.0 * (-sigma * dt).exp() * (wd * dt).cos();
                let b1 = step(2.0 * dt) - (1.0 + a1) * step(dt);
                for (what, got, want, of) in [
                    ("a1", s.a1[i], a1, 1.0),
                    ("a2", s.a2[i], (-2.0 * sigma * dt).exp(), 1.0),
                    ("b0", s.b0[i], step(dt), step(dt)),
                    ("b1", s.b1[i], b1, step(dt)),
                ] {
                    assert!((got - want).abs() < 1e-10 * of.abs(), "string {index} held {hold}, mode {i}: {what} {got:e} for {want:e}");
                }
            }
        }
        assert!(stopped > 0, "the palm was too light");
    }

    /// What `recompute_geom` keeps while a contact's damping moves is what it
    /// would work out afresh, to the bit, whatever moved in the meantime.
    #[test]
    fn what_is_kept_is_what_would_be_worked_out() {
        fn all(s: &GString) -> Vec<u64> {
            let per_mode = [&s.kap, &s.own, &s.sigma, &s.a1, &s.a2, &s.b0, &s.b1, &s.da1, &s.tip];
            let mut v: Vec<f64> = vec![s.k as f64, s.tip_gives(), s.min_clear];
            for c in per_mode.into_iter().chain(s.plucks.iter().map(|p| &p.shape)) {
                v.extend_from_slice(&c[..s.k]);
            }
            for (j, b) in s.buzz[..s.nbuzz].iter().enumerate() {
                v.extend([b.x, b.clear, s.fret_gives(j)]);
            }
            v.iter().map(|x| x.to_bits()).collect()
        }
        let finger = |x: f64| PluckSpec { t_stick: 0.02, r_contact: R_FLESH, ..pluck_at(x, 1.0, 0.3) };
        let mut s = string(Preset::Steel, 4);
        let (mut compared, mut held) = (0, 0);
        for n in 0..18_000 {
            match n {
                1_000 => s.pluck(finger(0.12)),
                // a palm lands while the finger holds, and moves as it lands
                1_300 => s.touch(Touch::Palm, 0.01, 0.02, 0.5),
                1_360 => s.touch(Touch::Palm, 0.03, 0.02, 1.0),
                // the next finger is far from the last, then close to it
                3_000 => s.pluck(finger(0.14)),
                3_300 => s.set_bend(0.5),
                3_500 => s.set_loss(0.5),
                3_700 => s.set_action(0.7),
                5_000 => s.pluck(finger(0.142)),
                6_000 => s.slide_to(5.0, 0.05),
                6_500 => s.pluck(finger(0.1)),
                9_000 => s.touch(Touch::Harmonic, 0.2, 0.004, 5.0),
                9_060 => s.touch(Touch::Harmonic, 0.16, 0.004, 5.0),
                10_000 => s.set_fret(7.0, FretMove::Hammer),
                11_000 => s.set_fret(3.0, FretMove::Pull),
                12_000 => s.untouch(Touch::Palm),
                13_000 => s.set_fret(-1.0, FretMove::Place),
                14_000 => s.set_fret(0.0, FretMove::Place),
                15_000 => s.pluck(finger(0.12)),
                _ => {}
            }
            s.step(0.0, 0.0, 0.0, 0.0);
            // (a change still waiting for its block is not worked out yet)
            let waiting = s.dirty_geom | s.dirty_damp | s.dirty_loss | s.dirty_frets;
            if n % 97 == 0 && !waiting {
                let kept = all(&s);
                held += s.plucks.iter().any(|p| p.resistance > 0.0) as usize;
                s.recompute_geom(true);
                assert!(all(&s) == kept, "sample {n}: something was kept too long");
                compared += 1;
            }
        }
        assert!(compared > 120 && held > 15, "{compared} compared, {held} of them while a finger held the string");
    }

    #[test]
    fn slide_and_bend_arrive_in_tune() {
        let mut s = string(Preset::Steel, 2);
        s.pluck(pluck_at(0.12, 0.05, 0.5 * PI));
        run(&mut s, 0.05);
        s.slide_to(2.0, 0.1);
        run(&mut s, 0.15);
        let (z, _) = run(&mut s, 1.0);
        let want = midi_hz(57.0);
        let slid = measure_hz(&z, SR as f32, want, 0.1, 0.8);
        // the finger presses as it slides: fret 2 plays a few cents sharp
        println!("slide to fret 2: {:.3} cents, energy {:.2e}", cents(slid, want), s.energy());
        assert!(cents(slid, want) > 1.0 && cents(slid, want) < 7.0, "{slid} vs {want}");
        s.set_bend(1.0);
        let (z, _) = run(&mut s, 0.9);
        let got = measure_hz(&z, SR as f32, slid * 2f64.powf(1.0 / 12.0), 0.1, 0.7);
        println!("bend +1: {:.3} cents over the slid note", cents(got, slid) - 100.0);
        // bending raises B too, and the press's share of the tension does
        // not bend: a few tenths of a cent under a semitone
        assert!((cents(got, slid) - 100.0).abs() < 1.0, "{got} vs {slid}");
    }

    #[test]
    fn faster_than_real_time() {
        for (force, what) in [(2.0, "hard (frets watched)"), (0.05, "soft")] {
            let mut s = string(Preset::Steel, 5);
            s.pluck(pluck_at(0.12, force, 0.3));
            let t = std::time::Instant::now();
            run(&mut s, 2.0);
            let secs = t.elapsed().as_secs_f64();
            println!("low E {what}, {} modes: {:.1}x real time per string", s.k, 2.0 / secs);
        }
    }
}

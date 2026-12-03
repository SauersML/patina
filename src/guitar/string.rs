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
// Frets: a fret change re-terminates the string. The state (displacement
// and velocity) is projected from the old modes onto the new ones on a
// grid (the old string beyond its end at rest; the part cut off by a
// shorter length is lost, as the finger pins it). Slides change L smoothly
// and keep each mode's adiabatic invariant (energy / frequency); bends
// raise T the same way.

use super::presets::{Neck, StringPhys};
use super::FretMove;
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

/// Frets watched for buzz each sample: the ones the fundamental reaches
/// first (least clearance over its mode shape).
const BUZZ_FRETS: usize = 4;

/// Share of the tension change that rocks the bridge vertically (the
/// string pulls over a saddle the height of the bridge above the top, so
/// a stretch also presses on it). An assumption, not a measured number:
/// small, so it adds the 2f "tension" component without dominating.
const ROCK: f64 = 0.05;

/// A hammer-on: the fingertip strikes the string onto the fret with about
/// this force for about a millisecond (a fixed moderate strike).
const HAMMER_N: f64 = 4.0;
/// A pull-off: the leaving fingertip pulls the string sideways this hard.
const PULL_N: f64 = 1.5;
/// Fret height over the board, m (medium steel-string wire, 0.043").
/// A pull-off drags the string along the board: under the leaving
/// fingertip it lies this far below the crowns when it lets go.
const FRET_H: f64 = 1.1e-3;
/// The fretting fingertip's centre behind its fret wire, m (as `Lift`).
const TIP_BEHIND: f64 = 0.006;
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

/// A pluck in flight: its spec, time since it began, and its force's
/// projection on each mode (sin(kappa x) times the Gaussian's transform).
struct Pluck {
    spec: PluckSpec,
    t: f64,
    shape: Vec<f64>,
}

impl Pluck {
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
    clear: f64,
    /// the point's displacement after one step per newton of force on it
    /// (sum over modes of (2/(mu L)) b0 sin^2): the implicit contact solve
    compliance: f64,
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
    /// what the fretting hand asked for (negative = muted)
    fret: f32,
    /// the fret position the length comes from (slides move it)
    fret_pos: f64,
    muted: bool,
    len: f64,
    slide: Option<Slide>,
    action: f64,
    /// modes in use
    k: usize,
    // per mode
    kap: Vec<f64>,
    /// kappa^2 (the stretch's weights)
    kap2: Vec<f64>,
    kap3: Vec<f64>,
    end: Vec<f64>,
    w0: Vec<f64>,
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
    // scratch for re-basing (velocities, old L omega)
    vz: Vec<f64>,
    vy: Vec<f64>,
    lw: Vec<f64>,
    tmp: Vec<f64>,
    touches: [Damper; 4],
    plucks: Vec<Pluck>,
    /// a pluck's holding contact was damping at the last recompute
    held: bool,
    buzz: [BuzzFret; BUZZ_FRETS],
    nbuzz: usize,
    buzz_sin: Vec<f64>,
    /// the harmonic finger's projection on each mode, and the string's
    /// compliance there over one sample (sum of g b0 p^2)
    tip: Vec<f64>,
    tip_c: f64,
    min_clear: f64,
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
        let t0 = solve_tension(p.mu, ei, neck.scale, f1);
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
            fret: 0.0,
            fret_pos: 0.0,
            muted: false,
            len: neck.scale,
            slide: None,
            action: 1.0,
            k: 0,
            kap: z(),
            kap2: z(),
            kap3: z(),
            end,
            w0: z(),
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
            vz: z(),
            vy: z(),
            lw: z(),
            tmp: z(),
            touches: [Damper::default(); 4],
            plucks: Vec::with_capacity(4),
            held: false,
            buzz: [BuzzFret::default(); BUZZ_FRETS],
            nbuzz: 0,
            buzz_sin: vec![0.0; BUZZ_FRETS * MAX_MODES],
            tip: vec![0.0; MAX_MODES],
            tip_c: 0.0,
            min_clear: 0.0,
            kc: 0.0,
            rc: 0.0,
            dtm: 0.0,
            sz1: 0.0,
            sz3: 0.0,
            sy1: 0.0,
            sy3: 0.0,
            contact: 0.0,
            tick: 0,
            dirty_geom: false,
            dirty_damp: false,
            click: false,
            len_at_last: neck.scale,
        };
        s.recompute();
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
            let x = (self.neck.scale * 2f64.powf(-3.0 / 12.0)).min(0.9 * self.len);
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
        let new = self.neck.scale * 2f64.powf(-fret as f64 / 12.0);
        if (new - old).abs() < 1e-9 {
            return;
        }
        self.rebase(new);
        match how {
            FretMove::Place => {}
            FretMove::Hammer => self.pluck(PluckSpec {
                x: new - 0.005,
                force: HAMMER_N,
                angle: -0.5 * PI,
                width: 0.008,
                t_stick: 0.0005,
                t_release: 0.0005,
                r_contact: 0.0,
            }),
            FretMove::Pull => {
                if new > old {
                    // the string was held down on the old crown and, under
                    // the fingertip behind it, against the board; it leaves
                    // that shape at rest (the vertical snap), and the tip
                    // pulls it sideways as it goes
                    let tip = (old + TIP_BEHIND).min(new - 0.002);
                    self.snap_from_fret(old, tip);
                    self.pluck(PluckSpec {
                        x: tip,
                        force: PULL_N,
                        angle: 0.0,
                        width: 0.008,
                        t_stick: 0.003,
                        t_release: 0.0005,
                        r_contact: 0.0,
                    })
                }
            }
        }
    }

    /// Heights at `s` m from the nut: the string's rest line at its
    /// present length, and the fret crowns' plane (as in `frets_under`).
    fn rest_and_crown(&self, s: f64) -> (f64, f64) {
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
        let s_stop = sc - self.len;
        let rest = if s_stop > 1e-6 {
            let c = crown(s_stop);
            c + (s - s_stop) / (sc - s_stop) * (h(sc) - c)
        } else {
            h(s)
        };
        (rest, crown(s))
    }

    /// A pull-off lets the string go from the shape the old fretting
    /// finger held: down on the crown at `x_fret` (m from the saddle) and,
    /// under the fingertip at `x_tip`, on the board (a fret height lower),
    /// straight lines between, measured from the new rest line. It leaves
    /// at rest, so the shape adds to the displacement (toward the top, -z)
    /// and the velocity is kept. Call after `rebase` to the new length.
    fn snap_from_fret(&mut self, x_fret: f64, x_tip: f64) {
        let l = self.len;
        if !(x_fret > 0.0 && x_tip > x_fret && x_tip < l) {
            return;
        }
        let sc = self.neck.scale;
        let (rf, cf) = self.rest_and_crown(sc - x_fret);
        let (rt, ct) = self.rest_and_crown(sc - x_tip);
        let d_fret = (rf - cf).max(0.0);
        let d_tip = (rt - ct + FRET_H).max(d_fret);
        let depth = |x: f64| {
            if x <= x_fret {
                d_fret * x / x_fret
            } else if x <= x_tip {
                d_fret + (d_tip - d_fret) * (x - x_fret) / (x_tip - x_fret)
            } else {
                d_tip * (l - x) / (l - x_tip)
            }
        };
        let k = self.k;
        let n = 8 * k + 64;
        let dx = l / n as f64;
        let mut a = std::mem::take(&mut self.tmp);
        a[..k].fill(0.0);
        for j in 0..n {
            let x = (j as f64 + 0.5) * dx;
            let u = depth(x) * 2.0 * dx / l;
            for (i, ai) in a[..k].iter_mut().enumerate() {
                *ai += u * (self.kap[i] * x).sin();
            }
        }
        for i in 0..k {
            let v = self.velocity(i, self.qz[i], self.qz1[i]);
            self.qz[i] -= a[i];
            self.qz1[i] = self.previous(i, self.qz[i], v);
            self.uz1[i] = 0.0;
        }
        self.tmp = a;
        self.sums();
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
            self.len = self.neck.scale * 2f64.powf(-self.fret_pos / 12.0);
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

    /// Setup height scale (gtr_action).
    pub fn set_action(&mut self, scale: f64) {
        self.action = scale.max(0.0);
        self.dirty_damp = true;
    }

    pub fn pluck(&mut self, mut spec: PluckSpec) {
        assert!(spec.x > 0.0 && spec.x < self.len, "pluck at {} m on a {} m string", spec.x, self.len);
        spec.t_stick = spec.t_stick.max(2.0 * self.dt);
        spec.t_release = spec.t_release.max(self.dt);
        let mut shape = vec![0.0; MAX_MODES];
        pluck_shape(&spec, &self.kap[..self.k], &mut shape);
        if spec.r_contact > 0.0 {
            self.dirty_damp = true;
        }
        self.plucks.push(Pluck { spec, t: 0.0, shape });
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
        let t = self.tension + self.dtm;
        let fz = t * (self.sz1 - wz / self.len) + self.ei * self.sz3 + ROCK * self.dtm;
        let fy = t * (self.sy1 - wy / self.len) + self.ei * self.sy3;
        (fz, fy)
    }

    /// One sample: the bridge at this string is at (wz, wy) and accelerates at (az, ay).
    pub fn step(&mut self, wz: f64, wy: f64, az: f64, ay: f64) {
        if self.tick % BLOCK == 0 {
            self.block();
        }
        self.tick = self.tick.wrapping_add(1);
        // (wy enters only through the bridge force: no frets sideways)
        let _ = wy;
        let k = self.k;
        let g = 2.0 / (self.mu * self.len);
        let dt = self.dt;

        // forcing: the end's acceleration and the plucks in flight
        {
            let (uz, uy, end) = (&mut self.uz[..k], &mut self.uy[..k], &self.end[..k]);
            for i in 0..k {
                uz[i] = -az * end[i];
                uy[i] = -ay * end[i];
            }
            for p in self.plucks.iter_mut() {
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
                p.t += dt;
            }
        }

        // every mode one exact step; the stretch shifts each frequency
        // through a1 (dT is slow beside the modes, so this is the mode at
        // its momentary tension, and it cannot gain energy the way a
        // stiffness fed back as a force would)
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
            let (qz, qz1, uz, uz1) = (&mut self.qz[..k], &mut self.qz1[..k], &self.uz[..k], &mut self.uz1[..k]);
            let (qy, qy1, uy, uy1) = (&mut self.qy[..k], &mut self.qy1[..k], &self.uy[..k], &mut self.uy1[..k]);
            // no sums in this loop, so it runs as SIMD: each mode's arithmetic
            // is the same as written per mode (bit for bit)
            for i in 0..k {
                let a1 = clamp(a1v[i] + dtm * da1[i], lim[i]);
                let z = a1 * qz[i] - a2[i] * qz1[i] + b0[i] * uz[i] + b1[i] * uz1[i];
                let y = a1 * qy[i] - a2[i] * qy1[i] + b0[i] * uy[i] + b1[i] * uy1[i];
                qz1[i] = qz[i];
                qz[i] = z;
                uz1[i] = uz[i];
                qy1[i] = qy[i];
                qy[i] = y;
                uy1[i] = uy[i];
            }
        }
        // the new state's sums, in mode order (see `sums`)
        let (l1, s2, z1, z3, y1, y3) = self.state_sums();
        self.dtm = 0.25 * self.ea * s2;
        (self.sz1, self.sz3, self.sy1, self.sy3) = (z1, z3, y1, y3);

        // a harmonic's fingertip: force -R v at the tip, v from where the
        // string will be with that force on it (implicit: stable at any R)
        let r_tip = self.touches[Touch::Harmonic as usize].r;
        if r_tip > 0.0 {
            let tip = &self.tip[..k];
            let gain = r_tip / dt / (1.0 + r_tip * self.tip_c / dt);
            let (mut dz, mut dy) = (0.0, 0.0);
            for i in 0..k {
                dz += tip[i] * (self.qz[i] - self.qz1[i]);
                dy += tip[i] * (self.qy[i] - self.qy1[i]);
            }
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
            for j in 0..self.nbuzz {
                let b = self.buzz[j];
                let sv = &self.buzz_sin[j * MAX_MODES..j * MAX_MODES + k];
                let wend = wz * (1.0 - b.x / self.len);
                let (mut zn, mut zo) = (wend, wend);
                for i in 0..k {
                    zn += self.qz[i] * sv[i];
                    zo += self.qz1[i] * sv[i];
                }
                let pen = -b.clear - zn;
                if pen <= 0.0 {
                    continue;
                }
                let f = (self.kc * pen - self.rc * (zn - zo) / dt)
                    / (1.0 + self.kc * b.compliance + self.rc * b.compliance / dt);
                if f <= 0.0 {
                    continue;
                }
                let gf = g * f;
                for i in 0..k {
                    self.qz[i] += self.b0[i] * gf * sv[i];
                    self.uz1[i] += gf * sv[i];
                }
                self.contact += f;
            }
            if self.contact > 0.0 {
                self.sums();
            }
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

    /// Scale length (open), m.
    pub fn scale(&self) -> f64 {
        self.neck.scale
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

    /// Tension now (bend included, stretch not), N.
    pub fn tension(&self) -> f64 {
        self.tension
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
                self.rebase(self.neck.scale * 2f64.powf(-stop / 12.0));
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
        let holding = self.plucks.iter().any(|p| p.spec.r_contact > 0.0 && !p.done());
        if holding || self.held {
            self.dirty_damp = true;
        }
        self.plucks.retain(|p| !p.done());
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
        for i in 0..k_old {
            self.vz[i] = self.velocity(i, self.qz[i], self.qz1[i]);
            self.vy[i] = self.velocity(i, self.qy[i], self.qy1[i]);
        }
        self.len = new_len;
        self.recompute_geom(true);
        let k = self.k;
        let mut out = std::mem::take(&mut self.tmp);
        for (src_is_v, pol) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
            let src: &[f64] = match (src_is_v, pol) {
                (false, 0) => &self.qz,
                (true, 0) => &self.vz,
                (false, _) => &self.qy,
                (true, _) => &self.vy,
            };
            project(&src[..k_old], l_old, &mut out[..k], new_len);
            let dst = match (src_is_v, pol) {
                (false, 0) => &mut self.qz,
                (true, 0) => &mut self.vz,
                (false, _) => &mut self.qy,
                (true, _) => &mut self.vy,
            };
            dst[..k].copy_from_slice(&out[..k]);
        }
        self.tmp = out;
        for i in 0..k {
            self.qz1[i] = self.previous(i, self.qz[i], self.vz[i]);
            self.qy1[i] = self.previous(i, self.qy[i], self.vy[i]);
            self.uz1[i] = 0.0;
            self.uy1[i] = 0.0;
        }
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
    /// `geom`: the length or tension changed (plucks' shapes follow).
    fn recompute_geom(&mut self, geom: bool) {
        self.dirty_geom = false;
        self.dirty_damp = false;
        self.len_at_last = self.len;
        let (l, t, mu, ei, dt) = (self.len, self.tension, self.mu, self.ei, self.dt);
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
        let k = self.k;

        // the dampers: touches and the plucks' holding contacts
        let mut damp = [(0.0f64, 0.0f64, 0.0f64); 8];
        let mut nd = 0;
        for (who, d) in self.touches.iter().enumerate() {
            if d.r > 0.0 && who != Touch::Harmonic as usize {
                damp[nd] = (d.x, d.sw, d.r);
                nd += 1;
            }
        }
        self.held = false;
        for p in &self.plucks {
            let r = p.contact();
            if r > 0.0 && nd < damp.len() {
                damp[nd] = (p.spec.x, 0.25 * p.spec.width.max(4e-4), r);
                nd += 1;
                self.held = true;
            }
        }
        let p = self.p;
        for i in 0..k {
            let kap = (i + 1) as f64 * PI / l;
            let k2 = kap * kap;
            let w0 = ((t * k2 + ei * k2 * k2) / mu).sqrt();
            // Woodhouse 2012 eq. 4
            let eta = (t * (p.eta_f + p.eta_a / w0) + ei * p.eta_b * k2) / (t + ei * k2);
            let mut sigma = 0.5 * w0 * eta;
            // a dashpot R spread as a Gaussian about x damps mode k by
            // R <sin^2(kappa x)> / (mu L) (its share of the modal mass)
            for &(x, sw, r) in &damp[..nd] {
                let avg = 0.5 * (1.0 - (2.0 * kap * x).cos() * (-2.0 * k2 * sw * sw).exp());
                sigma += r * avg / (mu * l);
            }
            self.kap[i] = kap;
            self.kap2[i] = kap * kap;
            self.kap3[i] = kap * k2;
            self.w0[i] = w0;
            let w2 = w0 * w0;
            if sigma < w0 * (1.0 - 1e-9) {
                let wd = (w2 - sigma * sigma).sqrt();
                let r = (-sigma * dt).exp();
                let (s1, c1) = (wd * dt).sin_cos();
                let (s2, c2) = (2.0 * wd * dt).sin_cos();
                let r2 = r * r;
                // unit step response (1/w0^2)(1 - e^{-sigma t}(cos + sigma/wd sin))
                let step1 = (1.0 - r * (c1 + sigma / wd * s1)) / w2;
                let step2 = (1.0 - r2 * (c2 + sigma / wd * s2)) / w2;
                let a1 = 2.0 * r * c1;
                self.wd[i] = wd;
                self.cs[i] = c1;
                self.sn[i] = s1;
                self.a1[i] = a1;
                self.a2[i] = r2;
                self.lim[i] = 2.0 * r;
                self.b0[i] = step1;
                self.b1[i] = step2 - (1.0 + a1) * step1;
                // d a1 / dT: the frequency's share of the stretch
                self.da1[i] = -r * dt * s1 / wd * k2 / mu;
            } else {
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
        let g = 2.0 / (mu * l);
        self.tip_c = 0.0;
        for i in 0..k {
            let kap = self.kap[i];
            let p = (kap * h.x).sin() * (-0.5 * kap * kap * h.sw * h.sw).exp();
            self.tip[i] = p;
            self.tip_c += g * self.b0[i] * p * p;
        }
        if geom {
            for pl in self.plucks.iter_mut() {
                pl.spec.x = pl.spec.x.min(l - 0.0005);
                pluck_shape(&pl.spec, &self.kap[..k], &mut pl.shape);
            }
        }
        self.frets_under();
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
        let h_saddle = h(sc);
        let l = self.len;
        let s_stop = sc - l;
        let fretted = s_stop > 1e-6;
        let rest = |s: f64| {
            if fretted {
                let c = crown(s_stop);
                c + (s - s_stop) / (sc - s_stop) * (h_saddle - c)
            } else {
                h(s)
            }
        };
        // candidates: frets between the stop and the saddle, ranked by
        // clearance over the fundamental's shape there
        let mut cand = [(f64::INFINITY, 0.0f64, 0.0f64); 32];
        let mut nc = 0;
        for j in 1..=nk.frets.min(31) {
            let x = sc * 2f64.powf(-(j as f64) / 12.0);
            if x >= l - 0.001 {
                continue;
            }
            let s = sc - x;
            let clear = (rest(s) - crown(s)).max(0.05e-3);
            let shape = (PI * x / l).sin().max(1e-3);
            cand[nc] = (clear / shape, x, clear);
            nc += 1;
        }
        cand[..nc].sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let k = self.k;
        let g = 2.0 / (self.mu * l);
        self.nbuzz = nc.min(BUZZ_FRETS);
        self.min_clear = f64::INFINITY;
        for j in 0..self.nbuzz {
            let (_, x, clear) = cand[j];
            let sv = &mut self.buzz_sin[j * MAX_MODES..(j + 1) * MAX_MODES];
            let mut comp = 0.0;
            for i in 0..k {
                let s = (self.kap[i] * x).sin();
                sv[i] = s;
                comp += g * self.b0[i] * s * s;
            }
            self.buzz[j] = BuzzFret { x, clear, compliance: comp };
            self.min_clear = self.min_clear.min(clear);
        }
        // the spring: half the explicit stability limit for the point's
        // effective mass mu L / K, with light (5% critical) contact damping
        let m_eff = self.mu * l / k as f64;
        self.kc = 0.5 * m_eff / (self.dt * self.dt);
        self.rc = 2.0 * 0.05 * (self.kc * m_eff).sqrt();
    }

    /// The state's sums: the stretch dT and the bridge-end slopes.
    fn sums(&mut self) {
        let (_, s2, z1, z3, y1, y3) = self.state_sums();
        self.dtm = 0.25 * self.ea * s2;
        self.sz1 = z1;
        self.sz3 = z3;
        self.sy1 = y1;
        self.sy3 = y3;
    }

    /// sum |qz| (the fret watch), sum kappa^2 (qz^2 + qy^2) and the
    /// bridge-end slopes, each in mode order.
    #[inline(always)]
    fn state_sums(&self) -> (f64, f64, f64, f64, f64, f64) {
        let k = self.k;
        let (mut l1, mut s2, mut z1, mut z3, mut y1, mut y3) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let (kap, kap2, kap3, qz, qy) = (&self.kap[..k], &self.kap2[..k], &self.kap3[..k], &self.qz[..k], &self.qy[..k]);
        for i in 0..k {
            let (z, y) = (qz[i], qy[i]);
            l1 += z.abs();
            s2 += kap2[i] * (z * z + y * y);
            z1 += kap[i] * z;
            z3 += kap3[i] * z;
            y1 += kap[i] * y;
            y3 += kap3[i] * y;
        }
        (l1, s2, z1, z3, y1, y3)
    }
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

/// Project the field sum_i a[i] sin((i+1) pi x / l_old), at rest beyond
/// l_old, onto the modes of length l_new (out[j], j < out.len()), by the
/// midpoint rule on a grid of 2K + 32 points (exact for the sines when the
/// lengths agree). When the string got shorter the finger pins it at the
/// new end: the kept part takes the string's static response to a force
/// there, a straight line from the bridge, so the field less
/// u(l_new) x / l_new (cutting it off instead, or easing it to zero over a
/// few mm, makes a kink whose stretch is new energy: 7x the string's in a
/// test). Sines come from recurrences: no trig per point.
fn project(a: &[f64], l_old: f64, out: &mut [f64], l_new: f64) {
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
                let l = preset.neck().scale;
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
        for fret in [5.0f32, 12.0] {
            let mut s = string(Preset::Steel, 5);
            s.set_fret(fret, FretMove::Place);
            s.pluck(pluck_at(0.1, 0.05, 0.5 * PI));
            let (z, _) = run(&mut s, 1.6);
            let want = midi_hz(40.0 + fret as f64);
            let got = measure_hz(&z, SR as f32, want, 0.3, 1.3);
            println!("low E fret {fret}: {:.3} cents", cents(got, want));
            assert!(cents(got, want).abs() < 0.5, "fret {fret}: {got} vs {want}");
        }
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

    #[test]
    fn projection_is_exact_at_the_same_length() {
        let a: Vec<f64> = (0..100).map(|i| ((i * 37 % 11) as f64 - 5.0) / (1.0 + i as f64)).collect();
        let mut out = vec![0.0; 100];
        project(&a, 0.6, &mut out, 0.6);
        let err = a.iter().zip(&out).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        println!("projection identity error {err:.2e}");
        assert!(err < 1e-9, "{err}");
        // a single mode onto a string 3/4 as long: the norm cannot grow
        let mut b = vec![0.0; 100];
        b[0] = 1.0;
        project(&b, 0.6, &mut out, 0.45);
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
        // and it now sounds at fret 5
        let (z, _) = run(&mut s, 1.4);
        let want = midi_hz(45.0);
        let got = measure_hz(&z, SR as f32, want, 0.2, 1.2);
        assert!(cents(got, want).abs() < 0.5, "{got} vs {want}");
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
    fn a_pull_off_from_a_quiet_string_still_sounds() {
        // B string held at fret 3 with nothing ringing, then pulled off to
        // fret 2: the snap off the board drives the top (z) like a soft pick
        let rms = |v: &[f32]| (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        let mut s = string(Preset::Steel, 1);
        s.set_fret(3.0, FretMove::Place);
        s.set_fret(2.0, FretMove::Pull);
        let (z, y) = run(&mut s, 0.1);
        let mut p = string(Preset::Steel, 1);
        p.set_fret(2.0, FretMove::Place);
        p.pluck(pluck_at(0.09, 1.0, -0.3));
        let (zp, _) = run(&mut p, 0.1);
        let (rz, ry, rp) = (rms(&z), rms(&y), rms(&zp));
        println!("pull-off from rest: bridge force z {rz:.3e} y {ry:.3e} N rms; a 1 N pick z {rp:.3e} ({:+.1} dB)", 20.0 * (rz / rp).log10());
        assert!(rz.is_finite() && rz > 0.1 * rp && rz < 3.0 * rp, "{rz} vs {rp}");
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

    #[test]
    fn slide_and_bend_arrive_in_tune() {
        let mut s = string(Preset::Steel, 2);
        s.pluck(pluck_at(0.12, 0.05, 0.5 * PI));
        run(&mut s, 0.05);
        s.slide_to(2.0, 0.1);
        run(&mut s, 0.15);
        let (z, _) = run(&mut s, 1.0);
        let want = midi_hz(57.0);
        let got = measure_hz(&z, SR as f32, want, 0.1, 0.8);
        println!("slide to fret 2: {:.3} cents, energy {:.2e}", cents(got, want), s.energy());
        assert!(cents(got, want).abs() < 0.5, "{got} vs {want}");
        s.set_bend(1.0);
        let (z, _) = run(&mut s, 0.9);
        let want = midi_hz(58.0);
        let got = measure_hz(&z, SR as f32, want, 0.1, 0.7);
        println!("bend +1: {:.3} cents", cents(got, want));
        // bending raises B too, so a few hundredths of a cent over
        assert!(cents(got, want).abs() < 1.0, "{got} vs {want}");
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

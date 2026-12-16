// The VCF: TWO white-box circuit emulations, selected by CircuitModel.
//
// == Moog transistor ladder ==
//
// The large-signal ODE system of the ladder (D'Angelo & Valimaki 2014; the
// form used in Paschou, Esqueda, Valimaki & Mourjopoulos, APSIPA 2017,
// eqs. 1-4), in real electrical units:
//
//   (1/wc) dV1/dt = -tanh(A*V1) - tanh(A*(Vin + k*V4))
//   (1/wc) dV2/dt =  tanh(A*V1) - tanh(A*V2)
//   (1/wc) dV3/dt =  tanh(A*V2) - tanh(A*V3)
//   (1/wc) dV4/dt =  tanh(A*V3) - tanh(A*V4)
//
// with A = 1/(2*VT), VT = 25.85 mV thermal voltage, k in [0,4] the feedback
// coefficient, output from V4 (inverted). DC solution: V4 = -Vin/(1+k).
// Both stage currents saturate INDEPENDENTLY (two tanh terms of absolute
// stage voltages), so the ladder colors the signal even in its flat
// passband — the "warmth" is structural, not an add-on.
//
// == ARP 4072 (the post-lawsuit, genuinely-ARP circuit) ==
//
// Traced from the Yusynth 4072 clone schematic (Yves Usson, 2006, from the
// potted module) and the 2600 service manual section 2.9: four identical
// cascaded sections, each a matched differential pair driving an op-amp
// integrator (470 pF selected/matched caps) — a gm-C cascade, NOT a ladder:
//
//   (1/wc) dV1/dt = S(Vin - k*V4 - V1)      S(x) = 2*VT*tanh(x/(2*VT))
//   (1/wc) dVi/dt = S(V(i-1) - Vi)          i = 2..4
//
// The pair sees only the DIFFERENCE between adjacent stages. In the
// passband the stages track their inputs and the difference is tiny, so
// the 4072 stays clean where the ladder already saturates; distortion
// appears only where the filter is actually working (near and above fc).
// That is the honest, derivable reason the ARP sounds "cleaner/darker"
// and the Moog "warmer" — not a marketing adjective, a topology.
// (The pairs carry 220R emitter degeneration, but at audio-cutoff tail
// currents I*RE << VT, so the knee stays at ~2*VT — DERIVED.)
//
// Resonance: DC-coupLED feedback (no Moog-style 2.5 uF regeneration cap)
// from stage 4 to the first pair's opposite base through a DUAL-GANG pot
// whose second gang compensates the output level — the 4072 keeps its
// bass at high resonance where the Moog thins by 1/(1+k). The service
// manual's own checkout targets: unity passband gain (R163 trim), 24
// dB/oct, self-oscillation 13-14 V p-p, fc range 10 Hz - 10 kHz (the
// famously miscalculated bandwidth ceiling of the original 4072).
//
// == Method (both circuits) ==
//
// IMPLICIT MIDPOINT RULE (A-stable), keeping the resonance path inside the
// numerical solution instead of inserting an artificial unit delay. The
// nonlinear system is solved each step by Newton-Raphson with the analytic
// Jacobian; both circuits' Jacobians are lower-bidiagonal plus one corner
// entry (the feedback), so J*delta = -F is solved in CLOSED FORM by
// forward elimination — no matrix library, O(1) per iteration. Cutoff is
// placed exactly by tan() prewarping. 2x oversampled.
//
// Epistemic status:
//   DERIVED    both ODE systems, midpoint discretization, Newton solves,
//              prewarping, passband/rolloff/oscillation behavior, the
//              4072 pair knee at 2*VT despite degeneration
//   SCHEMATIC  ladder: AC-coupled regeneration (2.5 uF, dwg #1149),
//              SELECTED threshold trim, oscillation below knob max;
//              4072: gm-C topology, DC-coupled feedback, dual-gang
//              level compensation, ~100:1 input divider (R6 100K/R7 1K),
//              ~10 kHz cutoff ceiling, 13-14 V p-p self-oscillation and
//              unity passband gain (service manual checkout 2.9.3)
//   CHOICE     the FS-to-volts drive mapping, the ladder's partial
//              resonance make-up (labeled convenience), the exact
//              compensation-gang law (0.9*k), both output stages
//
// Runs 2x oversampled to control aliasing from the tanh harmonics, per the
// literature's recommendation for nonlinear ladder models.

use std::f32::consts::PI;

use crate::adaa::AdaaTanh;
use crate::lanes::{self, select};
use crate::oscillator::CircuitModel;

/// Lambert's continued fraction for tanh, evaluated as an 11/10 rational
/// polynomial. Maximum absolute error is below 1e-6 in f32; saturation
/// beyond eight differs from tanh by less than 2.3e-7. The Newton loop
/// evaluates this for every transistor pair, so avoiding libm calls here
/// saves work without lowering oversampling or the solver's tolerance.
#[inline]
fn transistor_tanh(x: f32) -> f32 {
    let x = x.clamp(-8.0, 8.0);
    let z = x * x;
    let numerator =
        13749310575.0 + z * (1964187225.0 + z * (64324260.0 + z * (675675.0 + z * (2145.0 + z))));
    let denominator = 13749310575.0
        + z * (6547290750.0 + z * (413513100.0 + z * (7567560.0 + z * (45045.0 + z * 66.0))));
    (x * numerator / denominator).clamp(-1.0, 1.0)
}

/// Thermal voltage at room temperature, volts.
const VT: f32 = 0.02585;
/// The input attenuation stage: program level (10 V p-p) is dropped to
/// ladder operating level before the differential pairs. The literature
/// had to fit this empirically too ("preceded by a passive attenuation
/// stage... the attenuation value was chosen empirically" — Paschou et
/// al.); ours is voiced so a full 5 V swing lands at tanh argument 0.4
/// with drive = 1, the operating point the patches were built around.
const INPUT_ATTEN: f32 = 0.4 * 2.0 * VT / crate::oscillator::PROGRAM_V;
/// 4072 input divider: the op-amp mixer runs at program level, then R6
/// (100K) into R7 (1K) drops it to pair level (SCHEMATIC, Yusynth trace).
const ARP_ATTEN: f32 = 1.0 / 101.0;
/// The 4072's miscalculated bandwidth ceiling: the service manual gives
/// the VCF range as 10 Hz - 10 kHz, and the design error capping the
/// original 4072's top end is documented lore ARP later fixed. Patina
/// keeps the flaw — it is part of what that filter is.
const ARP_FC_MAX: f32 = 10_500.0;
/// Where the 4072's op-amp output stages run out of rail (+/-15 V supply).
const ARP_RAIL: f32 = 13.5;
/// Newton-Raphson stopping tolerance on the residual, volts.
const NEWTON_TOL: f32 = 1e-6;
const NEWTON_MAX_ITERS: usize = 8;
/// Panel slew on cutoff, resonance, drive and output saturation: enough to de-zipper stepped
/// automation, short enough to still feel immediate. A TIME, derived per
/// rate — a hardcoded coefficient made a swept cutoff arrive twice as
/// fast at 96 kHz, so the same automation rendered differently.
const PARAM_SLEW_TAU_S: f32 = 0.004;
/// Crossfade time of the output saturation stage's bypass (see `sat_fade`).
const SAT_FADE_S: f32 = 0.002;
/// Where the digital filter is fully out of the path: the top of the
/// cutoff knob (`process_digital`).
const DIGITAL_OPEN_HZ: f32 = 20_000.0;
/// The digital ladder's loop gain ceiling, just under the threshold of
/// self-oscillation (4) where a linear loop would grow without bound.
const DIGITAL_K_MAX: f32 = 3.98;

#[derive(Clone)]
pub struct LadderFilter {
    model: CircuitModel,
    sample_rate: f32,
    target_cutoff: f32,
    cutoff: f32, // smoothed
    target_resonance: f32,
    resonance: f32, // smoothed, knob 0..4
    target_drive: f32,
    drive: f32, // smoothed
    drive_makeup: f32,
    target_saturation: f32,
    saturation: f32, // smoothed
    /// Ladder state, volts.
    v: [f32; 4],
    /// Previous ladder input, volts (the midpoint rule averages the input).
    vin_prev: f32,
    /// Per-stage cutoff tolerance (capacitor/transistor spread, +/-0.4%).
    mismatch: [f32; 4],
    /// Per-unit regeneration threshold trim (the SELECTED resistor).
    res_cal: f32,
    /// AC-coupled regeneration: tracked DC of the feedback tap (~25 Hz).
    fb_dc: f32,
    fb_dc_a: f32,
    thermal_drift: f32,
    /// Panel-slew coefficient for `PARAM_SLEW_TAU_S` at this rate.
    param_slew_k: f32,
    rng: u32,
    sat_adaa: AdaaTanh,
    /// How much of the Moog output saturation stage is heard, 0..1. The
    /// stage fades in and out over SAT_FADE_S as it crosses its 0.02
    /// bypass threshold: its antialiasing adds half a sample of delay the
    /// bypass does not have, which switched in as a step.
    sat_fade: f32,
    sat_fade_step: f32,
    /// Diagnostic: worst Newton iteration count since last read.
    #[cfg(test)]
    max_iters_seen: usize,
}

use crate::rng::unipolar as rand01;

impl LadderFilter {
    pub fn new(sample_rate: f32, seed: u32) -> Self {
        let mut rng = seed.wrapping_mul(0x85EB_CA6B) | 1;
        let mut mismatch = [1.0f32; 4];
        for m in &mut mismatch {
            *m = 1.0 + (rand01(&mut rng) - 0.5) * 0.004;
        }
        let res_cal = 1.0 + (rand01(&mut rng) - 0.5) * 0.03;
        Self {
            model: CircuitModel::Moog,
            sample_rate,
            target_cutoff: 15000.0,
            cutoff: 15000.0,
            target_resonance: 0.0,
            resonance: 0.0,
            target_drive: 1.0,
            drive: 1.0,
            drive_makeup: 1.0,
            target_saturation: 1.0,
            saturation: 1.0,
            v: [0.0; 4],
            vin_prev: 0.0,
            mismatch,
            res_cal,
            fb_dc: 0.0,
            // Updated once per 2x substep, so the rate is 2*sample_rate
            fb_dc_a: 1.0 - (-2.0 * PI * 25.0 / (2.0 * sample_rate)).exp(),
            thermal_drift: 0.0,
            param_slew_k: crate::voice::smoothing_coef(PARAM_SLEW_TAU_S, sample_rate),
            rng,
            sat_adaa: AdaaTanh::new(),
            sat_fade: 1.0,
            sat_fade_step: 1.0 / (SAT_FADE_S * sample_rate).max(1.0),
            #[cfg(test)]
            max_iters_seen: 0,
        }
    }

    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.target_cutoff = cutoff.clamp(16.0, self.sample_rate * 0.45);
    }

    pub fn set_model(&mut self, model: CircuitModel) {
        self.model = model;
    }

    /// Change the circuit under a note, at the level it stands at: each
    /// keeps its charge on a scale of its own, and the Moog's upside down.
    pub fn go_on_as(&mut self, model: CircuitModel) {
        if model == self.model {
            return;
        }
        let had = self.level_per_charge();
        self.model = model;
        let scale = had / self.level_per_charge();
        for v in &mut self.v {
            *v *= scale;
        }
        self.vin_prev = 0.0;
        self.fb_dc = 0.0;
        // (the output stage's shaper remembers its last input)
        let out = self.v[3] * self.level_per_charge();
        match model {
            CircuitModel::Moog => {
                self.sat_adaa.seed(out * self.saturation.max(0.02) / crate::oscillator::PROGRAM_V)
            }
            CircuitModel::Arp => self.sat_adaa.seed(out / ARP_RAIL),
            CircuitModel::Digital => {}
        }
    }

    /// Program volts at the output for one volt on the last stage.
    fn level_per_charge(&self) -> f32 {
        let r = self.resonance;
        match self.model {
            CircuitModel::Moog => -(1.0 + 0.3 * r) / (INPUT_ATTEN * self.drive_makeup),
            CircuitModel::Arp => {
                (1.0 + 0.65 * r * self.res_cal * 1.02) / (ARP_ATTEN * self.drive_makeup)
            }
            CircuitModel::Digital => 1.0 + 0.5 * r.clamp(0.0, DIGITAL_K_MAX),
        }
    }

    pub fn set_resonance(&mut self, resonance: f32) {
        self.target_resonance = resonance.clamp(0.0, 4.0);
    }

    /// Drive and saturation slew like cutoff: the ladder state holds the
    /// signal at the OLD input scale, so a jumped make-up gain rescaled it
    /// in one sample (drive 4 -> 1 doubled the output at once), and a
    /// jumped saturation moved the shaper's input between two samples of
    /// its antiderivative quotient.
    pub fn set_drive(&mut self, drive: f32) {
        self.target_drive = drive.clamp(0.1, 10.0);
    }

    pub fn set_saturation(&mut self, saturation: f32) {
        self.target_saturation = saturation.clamp(0.0, 2.0);
    }

    /// A card that changes hands starts from its new patch's knobs and a
    /// discharged ladder, not from the last patch's: the slewed knobs
    /// snap to their targets (a cutoff gliding down from the previous
    /// patch's 20 kHz let a driven sine's harmonics through as a click)
    /// and the stages, the feedback DC and the output stage empty.
    pub fn settle(&mut self) {
        self.cutoff = self.target_cutoff;
        self.resonance = self.target_resonance;
        self.drive = self.target_drive;
        self.drive_makeup = self.drive.sqrt().max(0.5);
        self.saturation = self.target_saturation;
        self.sat_fade = if self.saturation > 0.02 { 1.0 } else { 0.0 };
        self.sat_adaa = AdaaTanh::new();
        self.v = [0.0; 4];
        self.vin_prev = 0.0;
        self.fb_dc = 0.0;
    }

    #[cfg(test)]
    pub(crate) fn charges(&self) -> [f32; 4] {
        self.v
    }

    /// Diagnostic for tests: worst Newton iteration count since last call.
    #[cfg(test)]
    fn take_max_iters(&mut self) -> usize {
        std::mem::replace(&mut self.max_iters_seen, 0)
    }

    /// One implicit-midpoint step of period `t_step` toward input `vin`
    /// (volts). `g_base` = tan(pi * fc * t_step), the prewarped one-pole
    /// coefficient; per-stage g_i = g_base * mismatch_i. `k` is the
    /// feedback coefficient; `fb_dc` has already been subtracted from the
    /// feedback tap outside.
    #[inline]
    fn midpoint_step(&mut self, vin_avg_a: f32, g: [f32; 4], k: f32) {
        let a_half = 0.5 / (2.0 * VT); // A/2, for midpoint state averages
        let p = self.v;
        // c_i = 4*VT*g_i converts the unit-tanh drive to volts per step
        let c = [
            4.0 * VT * g[0],
            4.0 * VT * g[1],
            4.0 * VT * g[2],
            4.0 * VT * g[3],
        ];
        // gj_i = c_i * A/2, the Jacobian scale per row: equals g_i exactly
        let gj = g;

        // Warm start from the previous state
        let mut v = p;
        let mut iters = 0;
        loop {
            iters += 1;
            // Midpoint arguments
            let s0 =
                vin_avg_a + (0.5 / (2.0 * VT)) * k * (v[3] + p[3]) - self.fb_dc * k / (2.0 * VT);
            let s1 = a_half * (v[0] + p[0]);
            let s2 = a_half * (v[1] + p[1]);
            let s3 = a_half * (v[2] + p[2]);
            let s4 = a_half * (v[3] + p[3]);
            let t0 = transistor_tanh(s0);
            let t1 = transistor_tanh(s1);
            let t2 = transistor_tanh(s2);
            let t3 = transistor_tanh(s3);
            let t4 = transistor_tanh(s4);

            // Residuals (eqs. 15)
            let f1 = v[0] - p[0] + c[0] * (t1 + t0);
            let f2 = v[1] - p[1] - c[1] * (t1 - t2);
            let f3 = v[2] - p[2] - c[2] * (t2 - t3);
            let f4 = v[3] - p[3] - c[3] * (t3 - t4);

            let worst = f1.abs().max(f2.abs()).max(f3.abs()).max(f4.abs());
            if worst < NEWTON_TOL || iters > NEWTON_MAX_ITERS {
                #[cfg(test)]
                if iters > self.max_iters_seen {
                    self.max_iters_seen = iters;
                }
                break;
            }

            // Analytic Jacobian, sech^2 terms
            let u0 = 1.0 - t0 * t0;
            let u1 = 1.0 - t1 * t1;
            let u2 = 1.0 - t2 * t2;
            let u3 = 1.0 - t3 * t3;
            let u4 = 1.0 - t4 * t4;

            let d1 = 1.0 + gj[0] * u1;
            let d2 = 1.0 + gj[1] * u2;
            let d3 = 1.0 + gj[2] * u3;
            let d4 = 1.0 + gj[3] * u4;
            // dF1/dV4: the feedback corner entry
            let e = gj[0] * k * u0;

            // Solve J*delta = -F by forward elimination: rows 2-4 make
            // delta_2..4 affine in delta_1; substitute into row 1.
            let b2 = gj[1] * u1 / d2;
            let a2 = -f2 / d2;
            let b3 = gj[2] * u2 * b2 / d3;
            let a3 = (-f3 + gj[2] * u2 * a2) / d3;
            let b4 = gj[3] * u3 * b3 / d4;
            let a4 = (-f4 + gj[3] * u3 * a3) / d4;

            let delta1 = (-f1 - e * a4) / (d1 + e * b4);
            let delta2 = a2 + b2 * delta1;
            let delta3 = a3 + b3 * delta1;
            let delta4 = a4 + b4 * delta1;

            v[0] += delta1;
            v[1] += delta2;
            v[2] += delta3;
            v[3] += delta4;
        }
        self.v = v;
    }

    /// One implicit-midpoint step of the 4072 gm-C cascade. Each stage's
    /// pair sees the DIFFERENCE of adjacent stage voltages inside a single
    /// tanh; the resonance feedback k*V4 sums (DC-coupled) against the
    /// input at the first pair. `vin_avg` is the midpoint-averaged input,
    /// volts at pair level.
    #[inline]
    fn midpoint_step_arp(&mut self, vin_avg: f32, g: [f32; 4], k: f32) {
        let a = 1.0 / (2.0 * VT);
        let p = self.v;
        // 4*VT*g * tanh(x/(2VT)) linearizes to 2*g*x: a trapezoidal
        // one-pole with exact tan() prewarping, same scaling as the ladder
        let c = [
            4.0 * VT * g[0],
            4.0 * VT * g[1],
            4.0 * VT * g[2],
            4.0 * VT * g[3],
        ];

        let mut v = p;
        let mut iters = 0;
        loop {
            iters += 1;
            let m1 = 0.5 * (v[0] + p[0]);
            let m2 = 0.5 * (v[1] + p[1]);
            let m3 = 0.5 * (v[2] + p[2]);
            let m4 = 0.5 * (v[3] + p[3]);
            // Stage drive differences, pair-level volts
            let x1 = vin_avg - k * m4 - m1;
            let x2 = m1 - m2;
            let x3 = m2 - m3;
            let x4 = m3 - m4;
            let t1 = transistor_tanh(a * x1);
            let t2 = transistor_tanh(a * x2);
            let t3 = transistor_tanh(a * x3);
            let t4 = transistor_tanh(a * x4);

            let f1 = v[0] - p[0] - c[0] * t1;
            let f2 = v[1] - p[1] - c[1] * t2;
            let f3 = v[2] - p[2] - c[2] * t3;
            let f4 = v[3] - p[3] - c[3] * t4;

            let worst = f1.abs().max(f2.abs()).max(f3.abs()).max(f4.abs());
            if worst < NEWTON_TOL || iters > NEWTON_MAX_ITERS {
                #[cfg(test)]
                if iters > self.max_iters_seen {
                    self.max_iters_seen = iters;
                }
                break;
            }

            let u1 = 1.0 - t1 * t1;
            let u2 = 1.0 - t2 * t2;
            let u3 = 1.0 - t3 * t3;
            let u4 = 1.0 - t4 * t4;

            // J: dFi/dvi = 1 + g_i*u_i, dFi/dv(i-1) = -g_i*u_i, and the
            // feedback corner dF1/dv4 = +g_1*u_1*k — bidiagonal plus
            // corner, eliminated in closed form exactly like the ladder
            let d1 = 1.0 + g[0] * u1;
            let d2 = 1.0 + g[1] * u2;
            let d3 = 1.0 + g[2] * u3;
            let d4 = 1.0 + g[3] * u4;
            let e = g[0] * u1 * k;

            let b2 = g[1] * u2 / d2;
            let a2 = -f2 / d2;
            let b3 = g[2] * u3 * b2 / d3;
            let a3 = (-f3 + g[2] * u3 * a2) / d3;
            let b4 = g[3] * u4 * b3 / d4;
            let a4 = (-f4 + g[3] * u4 * a3) / d4;

            let delta1 = (-f1 - e * a4) / (d1 + e * b4);
            v[0] += delta1;
            v[1] += a2 + b2 * delta1;
            v[2] += a3 + b3 * delta1;
            v[3] += a4 + b4 * delta1;
        }
        self.v = v;
    }

    /// The panel's slews and the thermal walk, once a sample.
    #[inline]
    fn slew(&mut self) {
        // Slow thermal drift, bounded random walk (SCHEMATIC: matched-pair
        // temperature sensitivity; magnitude as before)
        self.thermal_drift = (self.thermal_drift + (rand01(&mut self.rng) - 0.5) * 1e-4) * 0.9995;

        // PARAM_SLEW_TAU_S panel slew removes zipper noise from stepped
        // automation
        self.cutoff += (self.target_cutoff - self.cutoff) * self.param_slew_k;
        self.resonance += (self.target_resonance - self.resonance) * self.param_slew_k;
        if self.drive != self.target_drive {
            self.drive += (self.target_drive - self.drive) * self.param_slew_k;
            if (self.target_drive - self.drive).abs() < 1e-6 {
                self.drive = self.target_drive;
            }
            self.drive_makeup = self.drive.sqrt().max(0.5);
        }
        self.saturation += (self.target_saturation - self.saturation) * self.param_slew_k;
    }

    /// Where the cutoff stands this sample.
    #[inline]
    fn cutoff_hz(&self, cutoff_mult: f32) -> f32 {
        (self.cutoff * cutoff_mult * (1.0 + self.thermal_drift)).clamp(16.0, self.fc_top())
    }

    #[inline]
    fn fc_top(&self) -> f32 {
        match self.model {
            // The 4072's documented bandwidth ceiling
            CircuitModel::Arp => ARP_FC_MAX.min(self.sample_rate * 0.49),
            CircuitModel::Moog | CircuitModel::Digital => self.sample_rate * 0.49,
        }
    }

    /// Program volts into the Moog ladder: (the midpoint input in units of
    /// 2 VT, the feedback coefficient).
    #[inline]
    fn moog_in(&mut self, input: f32) -> (f32, f32) {
        // Regeneration pot R22 is 50K REVERSE-AUDIO (dwg #1149):
        // feedback rises fast in the first half of travel and
        // creeps at the top. Scaled so the oscillation threshold
        // (k=4) lands at knob 3/4 — the service manual's
        // "regeneration 7-8 of 10" falls out of the taper instead
        // of being pasted on (SCHEMATIC)
        let x = self.resonance * 0.25;
        let k = 4.267 * self.res_cal * (1.0 - (1.0 - x) * (1.0 - x));

        // Program volts through the input attenuator; drive is the
        // attenuator's setting (more drive = more ladder current)
        let vin = input * INPUT_ATTEN * self.drive;
        let vin_avg_a = (vin + self.vin_prev) * 0.5 / (2.0 * VT);
        self.vin_prev = vin;
        (vin_avg_a, k)
    }

    /// The Moog ladder's state back to program volts.
    #[inline]
    fn moog_out(&mut self) -> f32 {
        // Output: -V4, back to program level. sqrt(drive) make-up
        // keeps the drive knob about grit rather than volume
        // (CHOICE); unity through-gain at resonance minimum per
        // the 904A calibration
        let mut out = -self.v[3] / (INPUT_ATTEN * self.drive_makeup);

        // Partial make-up for the exact 1/(1+k) passband loss. The
        // hardware does NOT do this — players ride the volume;
        // labeled a convenience (CHOICE)
        out *= 1.0 + self.resonance * 0.3;

        // Output saturation stage with antiderivative antialiasing,
        // referenced to program level
        let was_heard = self.sat_fade > 0.0;
        self.sat_fade = if self.saturation > 0.02 {
            (self.sat_fade + self.sat_fade_step).min(1.0)
        } else {
            (self.sat_fade - self.sat_fade_step).max(0.0)
        };
        if self.sat_fade > 0.0 {
            let pv = crate::oscillator::PROGRAM_V;
            let sat = self.saturation.max(0.02);
            let x = out * sat / pv;
            // Coming back from bypass, the stage's last input is
            // stale, and dividing by a saturation near the 0.02
            // threshold magnified that one bad quotient ~50x
            if !was_heard {
                self.sat_adaa.seed(x);
            }
            let shaped = pv * self.sat_adaa.process(x) / sat;
            out += (shaped - out) * self.sat_fade;
        }
        out
    }

    /// Program volts into the ARP cascade: (pair-level volts, feedback).
    #[inline]
    fn arp_in(&mut self, input: f32) -> (f32, f32) {
        // The 2600's resonance slider is 100K LINEAR (panel silk):
        // k rises evenly along the whole travel, reaching the
        // oscillation threshold only at the top — "when the Q is
        // at maximum, the VCF will oscillate". The margin is
        // trimmed (service manual 'VCF cal') so the oscillation
        // settles at the spec'd 13-14 V p-p, not more (SCHEMATIC)
        let k = self.resonance * self.res_cal * 1.02;

        let vin = input * ARP_ATTEN * self.drive;
        let vin_avg = (vin + self.vin_prev) * 0.5;
        self.vin_prev = vin;
        (vin_avg, k)
    }

    /// The ARP cascade's state back to program volts, at feedback `k`.
    #[inline]
    fn arp_out(&mut self, k: f32) -> f32 {
        // Back to program level (gain trimmed for unity passband,
        // service manual 2.9.3 step 4), plus the dual-gang pot's
        // level compensation: the second resonance gang restores
        // what 1/(1+k) takes away, so the 4072 keeps its body at
        // high resonance. The gang law 0.65*k is the one constant
        // jointly trimmed to BOTH manual specs: passband held near
        // unity under resonance AND 13-14 V p-p self-oscillation
        let mut out = self.v[3] / (ARP_ATTEN * self.drive_makeup);
        out *= 1.0 + 0.65 * k;

        // The TL074/LM3900 output stages clip at the +/-15 V
        // rails; transparent at program level, engaged by
        // self-oscillation (which the manual specs at 13-14 V p-p)
        out = ARP_RAIL * self.sat_adaa.process(out / ARP_RAIL);
        out
    }

    /// Which circuit this is, for whoever sorts filters into batches.
    pub(crate) fn model(&self) -> CircuitModel {
        self.model
    }

    /// Process one sample. `cutoff_mult` is the per-sample modulation
    /// multiplier on the (smoothed) base cutoff — filter envelope, key
    /// tracking, velocity, LFO, substrate all arrive through it.
    pub fn process(&mut self, input: f32, cutoff_mult: f32) -> f32 {
        self.slew();

        if self.model == CircuitModel::Digital {
            return self.process_digital(input, cutoff_mult);
        }

        let fc = self.cutoff_hz(cutoff_mult);

        // 2x oversampling; exact placement via tan prewarp per substep
        let t_step = 0.5 / self.sample_rate;
        let [g_base] = lanes::tan([PI * fc * t_step]);
        let g = [
            g_base * self.mismatch[0],
            g_base * self.mismatch[1],
            g_base * self.mismatch[2],
            g_base * self.mismatch[3],
        ];

        match self.model {
            CircuitModel::Moog => {
                let (vin_avg_a, k) = self.moog_in(input);
                for _ in 0..2 {
                    self.midpoint_step(vin_avg_a, g, k);
                    // AC-coupled regeneration (dwg #1149): track the
                    // feedback tap's DC so only audio circulates
                    self.fb_dc += self.fb_dc_a * (self.v[3] - self.fb_dc);
                }

                self.moog_out()
            }
            CircuitModel::Arp => {
                let (vin_avg, k) = self.arp_in(input);

                // DC-coupled feedback: no regeneration-cap tracking. The
                // manual's checkout self-oscillates the VCF at 10 Hz —
                // only a DC-coupled loop can do that.
                for _ in 0..2 {
                    self.midpoint_step_arp(vin_avg, g, k);
                }

                self.arp_out(k)
            }
            CircuitModel::Digital => unreachable!("handled above"),
        }
    }

    /// The digital circuit's filter: a LINEAR four-pole ladder, each pole
    /// a trapezoidal (topology-preserving) integrator and the resonance
    /// loop solved in closed form, so there is no unit delay in the loop
    /// and the cutoff lands exactly where it is set (Zavalishin, "The Art
    /// of VA Filter Design", the linear ladder). No transistors: no
    /// saturation, no mismatch, no thermal drift; `drive` and `saturation`
    /// do nothing here (the voice's shaper is the distortion stage).
    /// The resonance knob (0..4) is the loop gain itself, held just under
    /// the self-oscillation threshold of 4 where a linear loop would grow
    /// without bound, and half of the 1/(1+k) passband loss is made up.
    ///
    /// At the top of the knob the filter leaves the path: over the last
    /// third of an octave below `DIGITAL_OPEN_HZ` (or 0.45 of the rate,
    /// if lower) the output crossfades to the unfiltered input, and at
    /// the top it IS the input, so a wide-open digital voice is its
    /// oscillators exactly, as a software synth with its filter switched
    /// off. The poles keep running underneath, so a cutoff coming back
    /// down picks up a settled state.
    fn process_digital(&mut self, input: f32, cutoff_mult: f32) -> f32 {
        // (`process` has already slewed the panel controls)
        let open = DIGITAL_OPEN_HZ.min(0.45 * self.sample_rate);
        let fc = (self.cutoff * cutoff_mult).clamp(16.0, open);
        let g = (PI * fc / self.sample_rate).tan();
        let a = g / (1.0 + g);
        let b = 1.0 / (1.0 + g);
        let k = self.resonance.clamp(0.0, DIGITAL_K_MAX);
        // Each pole answers y = a x + b s, so the last pole's output is
        // a^4 u + (what the states alone contribute), u the loop's input
        let s = self.v;
        let from_states = b * (a * a * a * s[0] + a * a * s[1] + a * s[2] + s[3]);
        let a4 = a * a * a * a;
        let mut x = (input - k * from_states) / (1.0 + k * a4);
        for st in &mut self.v {
            let v = (x - *st) * a;
            let y = v + *st;
            *st = y + v;
            x = y;
        }
        let wet = x * (1.0 + 0.5 * k);
        // 0 a third of an octave below the top, 1 at it (smoothstep in
        // octaves): how much of the dry input replaces the poles
        let t = ((fc / open).log2() * 3.0 + 1.0).clamp(0.0, 1.0);
        let dry = t * t * (3.0 - 2.0 * t);
        wet + (input - wet) * dry
    }
}

/// How strongly a quiet tone of `freq` hertz comes through with the knobs at
/// `cutoff` and `resonance`, 1 being as loud as it went in: the curve to draw.
/// What is loud bends the transistors, and the curve with them.
pub fn response(model: CircuitModel, cutoff: f32, resonance: f32, freq: f32) -> f32 {
    // The loop's gain, what makes up for the loss, and the highest cutoff,
    // as in `moog_in`, `arp_in` and `process_digital`
    let (k, make_up, top) = match model {
        CircuitModel::Moog => {
            let left = 1.0 - resonance * 0.25;
            (4.267 * (1.0 - left * left), 1.0 + 0.3 * resonance, f32::MAX)
        }
        CircuitModel::Arp => {
            let k = resonance * 1.02;
            (k, 1.0 + 0.65 * k, ARP_FC_MAX)
        }
        CircuitModel::Digital => {
            let k = resonance.min(DIGITAL_K_MAX);
            (k, 1.0 + 0.5 * k, DIGITAL_OPEN_HZ)
        }
    };
    let cutoff = cutoff.min(top);
    // make_up / ((1 + i f/fc)^4 + k)
    let square = |(re, im): (f32, f32)| (re * re - im * im, 2.0 * re * im);
    let (re, im) = square(square((1.0, freq / cutoff)));
    let re = re + k;
    let size = (re * re + im * im).max(1e-9);
    let (re, im) = (make_up * re / size, make_up * im / size);
    let dry = if model == CircuitModel::Digital {
        let t = ((cutoff / top).log2() * 3.0 + 1.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    } else {
        0.0
    };
    (re + (1.0 - re) * dry).hypot(im * (1.0 - dry))
}

/// Filters a batch steps at once.
pub(crate) const BATCH: usize = 8;

/// One sample of up to `BATCH` analog filters of one circuit, their Newton
/// solves side by side: `load` each, `solve`, `store` each. It is
/// `LadderFilter::process` to the bit (`a_batch_is_the_filters_one_by_one`)
/// at a fraction of the cost, because a voice's four stages are a chain but
/// the voices are not one another's.
pub(crate) struct LadderBatch {
    moog: bool,
    octaves: [f32; BATCH],
    /// Base cutoff, drift, circuit ceiling, and pi times the half step.
    cutoff: [f32; BATCH],
    drift: [f32; BATCH],
    top: [f32; BATCH],
    sample_rate: [f32; BATCH],
    mismatch: [[f32; BATCH]; 4],
    drive: [f32; BATCH],
    k: [f32; BATCH],
    v: [[f32; BATCH]; 4],
    fb_dc: [f32; BATCH],
    fb_dc_a: [f32; BATCH],
}

impl LadderBatch {
    pub(crate) fn new(model: CircuitModel) -> Self {
        debug_assert!(model != CircuitModel::Digital);
        // Unused lanes hold a closed filter at rest, which converges at once
        Self {
            moog: model == CircuitModel::Moog,
            octaves: [0.0; BATCH],
            cutoff: [16.0; BATCH],
            drift: [1.0; BATCH],
            top: [16.0; BATCH],
            sample_rate: [48000.0; BATCH],
            mismatch: [[1.0; BATCH]; 4],
            drive: [0.0; BATCH],
            k: [0.0; BATCH],
            v: [[0.0; BATCH]; 4],
            fb_dc: [0.0; BATCH],
            fb_dc_a: [0.0; BATCH],
        }
    }

    /// Filter `f`'s next sample into lane `i`: its input, and the octaves
    /// its cutoff is modulated by.
    #[inline]
    pub(crate) fn load(&mut self, i: usize, f: &mut LadderFilter, input: f32, octaves: f32) {
        f.slew();
        self.octaves[i] = octaves;
        self.cutoff[i] = f.cutoff;
        self.drift[i] = 1.0 + f.thermal_drift;
        self.top[i] = f.fc_top();
        self.sample_rate[i] = f.sample_rate;
        (self.drive[i], self.k[i]) = if self.moog { f.moog_in(input) } else { f.arp_in(input) };
        self.fb_dc[i] = f.fb_dc;
        self.fb_dc_a[i] = f.fb_dc_a;
        for s in 0..4 {
            self.mismatch[s][i] = f.mismatch[s];
            self.v[s][i] = f.v[s];
        }
    }

    pub(crate) fn solve(&mut self) {
        let mult = lanes::exp2(self.octaves);
        let mut x = [0.0; BATCH];
        for i in 0..BATCH {
            let fc = self.cutoff[i] * mult[i] * self.drift[i];
            let fc = select(fc < 16.0, 16.0, fc);
            let fc = select(fc > self.top[i], self.top[i], fc);
            x[i] = PI * fc * (0.5 / self.sample_rate[i]);
        }
        let g_base = lanes::tan(x);
        let mut g = [[0.0; BATCH]; 4];
        for s in 0..4 {
            for i in 0..BATCH {
                g[s][i] = g_base[i] * self.mismatch[s][i];
            }
        }
        for _ in 0..2 {
            if self.moog {
                midpoint_batch::<true>(&mut self.v, &self.drive, &g, &self.k, &self.fb_dc);
                for i in 0..BATCH {
                    self.fb_dc[i] += self.fb_dc_a[i] * (self.v[3][i] - self.fb_dc[i]);
                }
            } else {
                midpoint_batch::<false>(&mut self.v, &self.drive, &g, &self.k, &self.fb_dc);
            }
        }
    }

    /// Lane `i`'s state back into its filter; the filter's output.
    #[inline]
    pub(crate) fn store(&self, i: usize, f: &mut LadderFilter) -> f32 {
        for s in 0..4 {
            f.v[s] = self.v[s][i];
        }
        f.fb_dc = self.fb_dc[i];
        if self.moog {
            f.moog_out()
        } else {
            f.arp_out(self.k[i])
        }
    }
}

/// `midpoint_step` (MOOG) or `midpoint_step_arp` of every lane. A lane that
/// has converged keeps its state while the others go on.
#[inline(always)]
fn midpoint_batch<const MOOG: bool>(
    v: &mut [[f32; BATCH]; 4],
    drive: &[f32; BATCH],
    g: &[[f32; BATCH]; 4],
    k: &[f32; BATCH],
    fb_dc: &[f32; BATCH],
) {
    let p = *v;
    let mut done = [0u32; BATCH];
    for iter in 1.. {
        let mut stop = [0u32; BATCH];
        let mut step = [[0.0f32; BATCH]; 4];
        for i in 0..BATCH {
            let c = |s: usize| 4.0 * VT * g[s][i];
            // (t0 is the Moog pair's own feedback term; the ARP has none)
            let (t, f) = if MOOG {
                let a_half = 0.5 / (2.0 * VT);
                let s0 = drive[i] + (0.5 / (2.0 * VT)) * k[i] * (v[3][i] + p[3][i])
                    - fb_dc[i] * k[i] / (2.0 * VT);
                let half = |s: usize| tanh_lane(a_half * (v[s][i] + p[s][i]));
                let t = [tanh_lane(s0), half(0), half(1), half(2), half(3)];
                let f = [
                    v[0][i] - p[0][i] + c(0) * (t[1] + t[0]),
                    v[1][i] - p[1][i] - c(1) * (t[1] - t[2]),
                    v[2][i] - p[2][i] - c(2) * (t[2] - t[3]),
                    v[3][i] - p[3][i] - c(3) * (t[3] - t[4]),
                ];
                (t, f)
            } else {
                let a = 1.0 / (2.0 * VT);
                let m = |s: usize| 0.5 * (v[s][i] + p[s][i]);
                let t = [
                    0.0,
                    tanh_lane(a * (drive[i] - k[i] * m(3) - m(0))),
                    tanh_lane(a * (m(0) - m(1))),
                    tanh_lane(a * (m(1) - m(2))),
                    tanh_lane(a * (m(2) - m(3))),
                ];
                let f = std::array::from_fn(|s| v[s][i] - p[s][i] - c(s) * t[s + 1]);
                (t, f)
            };
            let f: [f32; 4] = f;
            let mut worst = f[0].abs();
            for r in &f[1..] {
                worst = select(r.abs() > worst, r.abs(), worst);
            }
            stop[i] = (worst < NEWTON_TOL) as u32;

            let u = [1.0 - t[0] * t[0], 1.0 - t[1] * t[1], 1.0 - t[2] * t[2], 1.0 - t[3] * t[3], 1.0 - t[4] * t[4]];
            let g = [g[0][i], g[1][i], g[2][i], g[3][i]];
            let d = [1.0 + g[0] * u[1], 1.0 + g[1] * u[2], 1.0 + g[2] * u[3], 1.0 + g[3] * u[4]];
            // The two circuits' Jacobians differ in which pair couples a
            // stage to the one before it, and in the feedback corner
            let (e, q) = if MOOG {
                (g[0] * k[i] * u[0], [g[1] * u[1], g[2] * u[2], g[3] * u[3]])
            } else {
                (g[0] * u[1] * k[i], [g[1] * u[2], g[2] * u[3], g[3] * u[4]])
            };
            let b2 = q[0] / d[1];
            let a2 = -f[1] / d[1];
            let b3 = q[1] * b2 / d[2];
            let a3 = (-f[2] + q[1] * a2) / d[2];
            let b4 = q[2] * b3 / d[3];
            let a4 = (-f[3] + q[2] * a3) / d[3];
            let delta = (-f[0] - e * a4) / (d[0] + e * b4);
            step[0][i] = delta;
            step[1][i] = a2 + b2 * delta;
            step[2][i] = a3 + b3 * delta;
            step[3][i] = a4 + b4 * delta;
        }
        let mut left = 0;
        for i in 0..BATCH {
            done[i] |= stop[i];
            left += 1 - done[i];
        }
        if left == 0 || iter > NEWTON_MAX_ITERS {
            return;
        }
        for s in 0..4 {
            for i in 0..BATCH {
                v[s][i] = select(done[i] != 0, v[s][i], v[s][i] + step[s][i]);
            }
        }
    }
}

/// `transistor_tanh`, its clamps written as selections.
#[inline(always)]
fn tanh_lane(x: f32) -> f32 {
    let x = select(x < -8.0, -8.0, x);
    let x = select(x > 8.0, 8.0, x);
    let z = x * x;
    let numerator =
        13749310575.0 + z * (1964187225.0 + z * (64324260.0 + z * (675675.0 + z * (2145.0 + z))));
    let denominator = 13749310575.0
        + z * (6547290750.0 + z * (413513100.0 + z * (7567560.0 + z * (45045.0 + z * 66.0))));
    let y = x * numerator / denominator;
    let y = select(y < -1.0, -1.0, y);
    select(y > 1.0, 1.0, y)
}

#[cfg(test)]
mod tests {
    /// Batched filters are the same filters: states, noise walks and
    /// outputs, both circuits, loud, self-oscillating and swept.
    #[test]
    fn a_batch_is_the_filters_one_by_one() {
        for model in [CircuitModel::Moog, CircuitModel::Arp] {
            for n in [3, 8] {
                let new = || -> Vec<LadderFilter> {
                    (0..n)
                        .map(|i| {
                            let mut f = LadderFilter::new(48000.0, i as u32);
                            f.set_model(model);
                            f.set_cutoff(200.0 * (i + 1) as f32 * (i + 1) as f32);
                            f.set_resonance(0.55 * i as f32);
                            f.set_drive(1.0 + i as f32);
                            f
                        })
                        .collect()
                };
                let (mut one, mut many) = (new(), new());
                for t in 0..20000 {
                    let mut io = [(0.0, 0.0); BATCH];
                    for i in 0..n {
                        let x = (TAU * 110.0 * (i + 1) as f32 * t as f32 / 48000.0).sin();
                        io[i] = (x * i as f32 * 3.0, 3.0 * (t as f32 * 1e-3 + i as f32).sin());
                    }
                    let want: Vec<f32> = one.iter_mut().zip(&io).map(|(f, x)| f.process(x.0, lanes::exp2([x.1])[0])).collect();
                    let mut batch = LadderBatch::new(model);
                    for i in 0..n {
                        batch.load(i, &mut many[i], io[i].0, io[i].1);
                    }
                    batch.solve();
                    for i in 0..n {
                        io[i].0 = batch.store(i, &mut many[i]);
                    }
                    for i in 0..n {
                        assert_eq!(io[i].0.to_bits(), want[i].to_bits(), "{model:?} {i} of {n} at {t}");
                    }
                }
            }
        }
    }

    /// Changed at the crest of a slow wave, every circuit goes on from
    /// where any other stood. (Each holds its charge on its own scale, and
    /// the Moog's is upside down.)
    #[test]
    fn a_circuit_goes_on_where_the_last_one_stood() {
        const ALL: [CircuitModel; 3] = [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital];
        let mut jumps = Vec::new();
        for from in ALL {
            for to in ALL {
                let mut f = LadderFilter::new(48000.0, 3);
                f.set_model(from);
                f.set_cutoff(500.0);
                f.set_resonance(0.2);
                f.set_saturation(0.0);
                let mut wave = (0..).map(|t| 2.0 * (TAU * 50.0 * t as f32 / 48000.0).sin());
                let mut step = |f: &mut LadderFilter| f.process(wave.next().unwrap(), 1.0);
                for _ in 0..48000 {
                    step(&mut f);
                }
                let (mut last, mut now) = (step(&mut f), step(&mut f));
                while now < 1.0 || now > last {
                    (last, now) = (now, step(&mut f));
                }
                f.go_on_as(to);
                let next = step(&mut f);
                if (next - now).abs() > 0.05 * now {
                    jumps.push(format!("{from:?} to {to:?}: from {now} V to {next} V"));
                }
            }
        }
        assert!(jumps.is_empty(), "{jumps:#?}");
    }

    #[test]
    fn transistor_curve_matches_tanh_across_operating_range() {
        for i in -100000..=100000 {
            let x = i as f32 * 0.0001;
            let y = super::transistor_tanh(x);
            assert!((y - x.tanh()).abs() < 1e-6, "x={x}, approximation={y}");
            assert!(y.abs() <= 1.0);
        }
        assert_eq!(super::transistor_tanh(f32::INFINITY), 1.0);
        assert_eq!(super::transistor_tanh(f32::NEG_INFINITY), -1.0);
    }

    use super::*;
    use std::f32::consts::TAU;

    /// Steady-state amplitude of `freq` through the filter at the given
    /// settings, measured over the second half of a one-second run.
    fn gain_at(filter_cfg: impl Fn(&mut LadderFilter), freq: f32, level: f32) -> f32 {
        let sr = 88200.0; // high rate so measurements sit far from Nyquist
        let mut f = LadderFilter::new(sr, 3);
        f.set_saturation(0.0);
        filter_cfg(&mut f);
        let mut peak = 0.0f32;
        let n = sr as usize;
        for i in 0..n {
            let x = level * (TAU * freq * i as f32 / sr).sin();
            let y = f.process(x, 1.0);
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        peak / level
    }

    /// The digital ladder at the top of its knob is out of the path: the
    /// output is the input, sample for sample.
    #[test]
    fn digital_wide_open_is_the_input() {
        let sr = 48000.0;
        let mut f = LadderFilter::new(sr, 3);
        f.set_model(CircuitModel::Digital);
        f.set_cutoff(20_000.0);
        f.set_resonance(0.0);
        for _ in 0..4800 {
            f.process(0.0, 1.0);
        }
        for i in 0..4800 {
            let x = (TAU * 37.0 * i as f32 / sr).sin() * 0.7 + if i % 97 == 0 { 0.3 } else { 0.0 };
            let y = f.process(x, 1.0);
            assert!((y - x).abs() < 1e-6, "sample {i}: {y} vs {x}");
        }
    }

    /// The digital ladder is linear and zero-delay: -12 dB at the set
    /// cutoff relative to its own passband, at any level.
    #[test]
    fn digital_cutoff_lands_where_it_is_set() {
        for level in [0.05, 2.0] {
            let cfg = |f: &mut LadderFilter| {
                f.set_model(CircuitModel::Digital);
                f.set_cutoff(1000.0);
                f.set_resonance(0.0);
            };
            let db = 20.0 * (gain_at(cfg, 1000.0, level) / gain_at(cfg, 62.5, level)).log10();
            assert!((-12.3..=-11.7).contains(&db), "level {level}: {db:.2} dB at fc");
        }
    }

    /// The curve the panel draws is what a tone meets in the engine: one of a
    /// volt, too soft to bend the transistors. (A hundredth of one is lost in
    /// the analog ladders, whose solver takes a microvolt for nothing.)
    #[test]
    fn the_drawn_curve_is_the_played_filter() {
        for model in [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital] {
            for resonance in [0.0, 1.0] {
                for freq in [250.0, 1000.0, 3000.0] {
                    let cfg = |f: &mut LadderFilter| {
                        f.set_model(model);
                        f.set_cutoff(1000.0);
                        f.set_resonance(resonance);
                    };
                    let played = gain_at(cfg, freq, 1.0);
                    let drawn = response(model, 1000.0, resonance, freq);
                    let db = 20.0 * (drawn / played).log10();
                    assert!(
                        db.abs() < 0.5,
                        "resonance {resonance}, {freq} Hz: plays {played:.3}, draws {drawn:.3}"
                    );
                }
            }
        }
    }

    /// A drive or saturation move under a held note must glide, not step:
    /// the ladder holds the signal at the old input scale, so an instant
    /// make-up change rescaled it within one sample.
    #[test]
    fn drive_and_saturation_moves_do_not_click() {
        let sr = 48000.0;
        for model in [CircuitModel::Moog, CircuitModel::Arp] {
            for (knob, from, to) in [("drive", 4.0, 1.0), ("drive", 1.0, 4.0), ("sat", 0.0, 1.5), ("sat", 1.5, 0.0)] {
                let mut f = LadderFilter::new(sr, 7);
                f.set_model(model);
                f.set_cutoff(3000.0);
                let set = |f: &mut LadderFilter, v: f32| {
                    if knob == "drive" {
                        f.set_drive(v)
                    } else {
                        f.set_saturation(v)
                    }
                };
                set(&mut f, from);
                let (mut p1, mut p2) = (0.0f32, 0.0f32);
                let (mut steady, mut moved) = (0.0f32, 0.0f32);
                for n in 0..24000 {
                    if n == 12000 {
                        set(&mut f, to);
                    }
                    let x = (TAU * 220.0 * n as f32 / sr).sin() * 2.0;
                    let y = f.process(x, 1.0);
                    let d2 = (y - 2.0 * p1 + p2).abs();
                    (p2, p1) = (p1, y);
                    if (6000..12000).contains(&n) {
                        steady = steady.max(d2);
                    } else if (12000..12100).contains(&n) {
                        moved = moved.max(d2);
                    }
                }
                assert!(
                    moved < 2.0 * steady,
                    "{model:?} {knob} {from}->{to}: step {moved} vs steady {steady}"
                );
            }
        }
    }

    /// Four cascaded one-poles: |H(fc)|/|H(passband)| = (1/sqrt(2))^4 =
    /// -12 dB exactly. This is the service manual's own calibration
    /// definition of cutoff. Measured relative to the filter's own
    /// passband so the drive law cancels.
    #[test]
    fn minus_12_db_lands_on_the_set_cutoff() {
        let cfg = |f: &mut LadderFilter| {
            f.set_cutoff(1000.0);
            f.set_resonance(0.0);
            f.set_drive(0.2); // small signal: linear regime
        };
        let g_fc = gain_at(cfg, 1000.0, 0.5);
        let g_pass = gain_at(cfg, 62.5, 0.5);
        let db = 20.0 * (g_fc / g_pass).log10();
        assert!(
            (-13.5..=-10.5).contains(&db),
            "gain at fc should be -12 dB re passband, got {db:.2} dB"
        );
    }

    /// 24 dB/octave: between 2*fc and 4*fc the exact 4-pole ratio is
    /// (1+4)^2 / (1+16)^2 = 25/289 ~ -21.3 dB (approaching the asymptote).
    #[test]
    fn rolloff_is_four_pole() {
        let cfg = |f: &mut LadderFilter| {
            f.set_cutoff(1000.0);
            f.set_resonance(0.0);
            f.set_drive(0.2);
        };
        let g2 = gain_at(cfg, 2000.0, 0.5);
        let g4 = gain_at(cfg, 4000.0, 0.5);
        let ratio = g4 / g2;
        assert!(
            (0.05..=0.13).contains(&ratio),
            "expected ~25/289 between 2fc and 4fc, got {ratio:.4}"
        );
    }

    /// The ODE's DC solution is V4 = -Vin/(1+k): resonance thins the
    /// passband by exactly 1/(1+k) (before the labeled make-up gain).
    #[test]
    fn passband_matches_the_ode_dc_solution() {
        // 400 Hz: deep in the passband of an 8 kHz cutoff, but far enough
        // above the 25 Hz AC-coupled regeneration corner that the feedback
        // is effectively full-strength
        let knob = 3.0f32;
        let g0 = gain_at(
            |f| {
                f.set_cutoff(8000.0);
                f.set_resonance(0.0);
                f.set_drive(0.2);
            },
            400.0,
            0.25,
        );
        let gk = gain_at(
            |f| {
                f.set_cutoff(8000.0);
                f.set_resonance(knob);
                f.set_drive(0.2);
            },
            400.0,
            0.25,
        );
        // knob -> k through the reverse-audio taper of R22
        let x = knob * 0.25;
        let k = 4.267 * (1.0 - (1.0 - x) * (1.0 - x));
        let expected = (1.0 + 0.3 * knob) / (1.0 + k); // make-up * ODE loss
        let measured = gk / g0;
        assert!(
            (measured / expected - 1.0).abs() < 0.15,
            "passband ratio should track 1/(1+k): measured {measured:.3}, expected {expected:.3}"
        );
    }

    /// Symmetric tanh saturation produces odd-dominant distortion: driven
    /// hard, the third harmonic must dominate the second (the APSIPA
    /// measurement result for the real filter).
    #[test]
    fn distortion_is_odd_dominant() {
        let sr = 88200.0;
        let mut f = LadderFilter::new(sr, 3);
        f.set_cutoff(8000.0);
        f.set_resonance(0.0);
        f.set_drive(6.0);
        f.set_saturation(0.0);
        let f0 = 441.0;
        let n = sr as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let x = 4.5 * (TAU * f0 * i as f32 / sr).sin();
            out.push(f.process(x, 1.0));
        }
        let goertzel = |freq: f32| -> f32 {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, &s) in out[n / 2..].iter().enumerate() {
                let a = TAU * freq * i as f32 / sr;
                re += s * a.cos();
                im += s * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        let h2 = goertzel(2.0 * f0);
        let h3 = goertzel(3.0 * f0);
        assert!(
            h3 > 2.0 * h2,
            "odd harmonics should dominate: H2={h2:.1}, H3={h3:.1}"
        );
    }

    /// At k = 4 the linearized poles reach the imaginary axis; the tanh
    /// nonlinearity settles the oscillation to finite amplitude.
    #[test]
    fn self_oscillates_at_max_resonance() {
        let sr = 44100.0;
        let mut filter = LadderFilter::new(sr, 7);
        filter.set_cutoff(1500.0);
        filter.set_resonance(4.0);
        for _ in 0..8000 {
            filter.process(0.0, 1.0);
        }
        filter.process(2.5, 1.0);
        let mut tail = 0.0f32;
        for i in 0..44100 {
            let y = filter.process(0.0, 1.0);
            assert!(y.is_finite());
            if i > 44100 - 4410 {
                tail = tail.max(y.abs());
            }
        }
        assert!(
            tail > 0.01,
            "filter should self-oscillate at resonance 4, tail peak = {tail}"
        );
    }

    /// The reverse-audio regeneration pot puts the ladder's oscillation
    /// threshold at knob ~3/4 ("regeneration 7-8 of 10"), NOT at the top:
    /// knob 3.4/4 must scream, knob 2/4 must not.
    #[test]
    fn moog_oscillation_threshold_sits_at_seven_of_ten() {
        let sr = 44100.0;
        let tail_at = |knob: f32| -> f32 {
            let mut f = LadderFilter::new(sr, 7);
            f.set_cutoff(1500.0);
            f.set_resonance(knob);
            for _ in 0..8000 {
                f.process(0.0, 1.0);
            }
            f.process(2.5, 1.0);
            let mut tail = 0.0f32;
            for i in 0..44100 {
                let y = f.process(0.0, 1.0);
                if i > 44100 - 4410 {
                    tail = tail.max(y.abs());
                }
            }
            tail
        };
        let above = tail_at(3.4);
        let below = tail_at(2.0);
        assert!(
            above > 0.05 && below < 0.01,
            "oscillation should start near knob 3/4: at 3.4 tail={above:.4}, at 2.0 tail={below:.4}"
        );
    }

    /// Resonance at the bottom of the range separates the circuits: the
    /// Moog's regeneration is AC-coupled (2.5 uF, ~25 Hz corner) so the
    /// loop cannot sustain oscillation at a 20 Hz cutoff; the ARP's
    /// DC-coupled feedback self-oscillates all the way down (the manual's
    /// own checkout produces a 10 Hz sine).
    #[test]
    fn low_cutoff_resonance_separates_the_circuits() {
        let sr = 44100.0;
        let tail_of = |model: CircuitModel| -> f32 {
            let mut f = LadderFilter::new(sr, 7);
            f.set_model(model);
            f.set_cutoff(20.0);
            f.set_resonance(4.0);
            for _ in 0..12000 {
                f.process(0.0, 1.0);
            }
            // Prime the loop with a driven 20 Hz burst (growth from a
            // one-sample ping is far too slow at this cutoff), then let
            // go: a sustaining loop holds the amplitude, a lossy one
            // rings down
            for i in 0..44100 {
                let x = 4.0 * (TAU * 20.0 * i as f32 / sr).sin();
                f.process(x, 1.0);
            }
            let mut tail = 0.0f32;
            let n = 3 * 44100; // a 20 Hz cycle is 2205 samples
            for i in 0..n {
                let y = f.process(0.0, 1.0);
                assert!(y.is_finite());
                if i > n - 8820 {
                    tail = tail.max(y.abs());
                }
            }
            tail
        };
        let arp = tail_of(CircuitModel::Arp);
        let moog = tail_of(CircuitModel::Moog);
        assert!(
            arp > 1.0 && moog < 0.25 * arp,
            "at 20 Hz cutoff the ARP should oscillate and the Moog's AC-coupled loop should not: arp {arp:.3} V, moog {moog:.3} V"
        );
    }

    #[test]
    fn passband_is_transparent_at_zero_resonance() {
        let g = gain_at(
            |f| {
                f.set_cutoff(12000.0);
                f.set_resonance(0.0);
            },
            220.0,
            0.5,
        );
        assert!(
            (0.7..=1.3).contains(&g),
            "passband gain should be near unity, got {g}"
        );
    }

    /// The 4072 gm-C cascade is still four one-poles: same -12 dB at fc,
    /// same 24 dB/oct — the topologies differ in nonlinearity and
    /// feedback behavior, not in the small-signal transfer function.
    #[test]
    fn arp_rolloff_is_four_pole() {
        let cfg = |f: &mut LadderFilter| {
            f.set_model(CircuitModel::Arp);
            f.set_cutoff(1000.0);
            f.set_resonance(0.0);
            f.set_drive(0.2);
        };
        let g_fc = gain_at(cfg, 1000.0, 0.5);
        let g_pass = gain_at(cfg, 62.5, 0.5);
        let db_fc = 20.0 * (g_fc / g_pass).log10();
        assert!(
            (-13.5..=-10.5).contains(&db_fc),
            "4072 gain at fc should be -12 dB re passband, got {db_fc:.2} dB"
        );
        let g2 = gain_at(cfg, 2000.0, 0.5);
        let g4 = gain_at(cfg, 4000.0, 0.5);
        let ratio = g4 / g2;
        assert!(
            (0.05..=0.13).contains(&ratio),
            "expected ~25/289 between 2fc and 4fc, got {ratio:.4}"
        );
    }

    /// THE audible difference between the circuits, derived from topology:
    /// the ladder's stages saturate on absolute voltages (colors the
    /// passband); the 4072's pairs see only adjacent-stage differences
    /// (clean in the passband). Same hot signal, same settings: the
    /// ladder must produce far more passband harmonic distortion.
    #[test]
    fn arp_is_cleaner_than_the_ladder_in_the_passband() {
        let sr = 88200.0;
        let f0 = 441.0;
        let n = sr as usize;
        let h3_of = |model: CircuitModel| -> f32 {
            let mut f = LadderFilter::new(sr, 3);
            f.set_model(model);
            f.set_cutoff(8000.0);
            f.set_resonance(0.0);
            f.set_drive(6.0);
            f.set_saturation(0.0);
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let x = 4.5 * (TAU * f0 * i as f32 / sr).sin();
                out.push(f.process(x, 1.0));
            }
            let goertzel = |freq: f32| -> f32 {
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, &s) in out[n / 2..].iter().enumerate() {
                    let a = TAU * freq * i as f32 / sr;
                    re += s * a.cos();
                    im += s * a.sin();
                }
                (re * re + im * im).sqrt()
            };
            goertzel(3.0 * f0) / goertzel(f0).max(1e-9)
        };
        let moog = h3_of(CircuitModel::Moog);
        let arp = h3_of(CircuitModel::Arp);
        assert!(
            arp < 0.25 * moog,
            "4072 should be far cleaner in the passband: ladder H3/H1={moog:.4}, 4072 H3/H1={arp:.4}"
        );
    }

    /// The dual-gang resonance pot's compensation: the 4072 keeps its
    /// passband body at high resonance where the ladder thins toward
    /// 1/(1+k).
    #[test]
    fn arp_passband_holds_at_high_resonance() {
        let ratio_of = |model: CircuitModel| -> f32 {
            let g0 = gain_at(
                |f| {
                    f.set_model(model);
                    f.set_cutoff(8000.0);
                    f.set_resonance(0.0);
                    f.set_drive(0.2);
                },
                400.0,
                0.25,
            );
            let gk = gain_at(
                |f| {
                    f.set_model(model);
                    f.set_cutoff(8000.0);
                    f.set_resonance(3.0);
                    f.set_drive(0.2);
                },
                400.0,
                0.25,
            );
            gk / g0
        };
        let arp = ratio_of(CircuitModel::Arp);
        let moog = ratio_of(CircuitModel::Moog);
        // (the ladder figure includes its labeled partial make-up gain;
        // its raw ODE loss at this k is 1/(1+3.36) ~ 0.23)
        assert!(
            arp > 0.65 && arp > 1.4 * moog,
            "compensated 4072 passband should hold where the ladder thins: 4072 {arp:.3}, ladder {moog:.3}"
        );
    }

    /// Service manual 2.9.3 step 15: resonance max, output "a 13-14 volt
    /// peak to peak sine wave". DC-coupled feedback self-oscillates.
    #[test]
    fn arp_self_oscillates_hot() {
        let sr = 44100.0;
        let mut filter = LadderFilter::new(sr, 7);
        filter.set_model(CircuitModel::Arp);
        filter.set_cutoff(500.0);
        filter.set_resonance(4.0);
        for _ in 0..8000 {
            filter.process(0.0, 1.0);
        }
        filter.process(2.5, 1.0);
        let (mut hi, mut lo) = (0.0f32, 0.0f32);
        for i in 0..44100 {
            let y = filter.process(0.0, 1.0);
            assert!(y.is_finite());
            if i > 44100 - 8820 {
                hi = hi.max(y);
                lo = lo.min(y);
            }
        }
        let pp = hi - lo;
        assert!(
            (9.0..=16.0).contains(&pp),
            "4072 self-oscillation should be ~13-14 V p-p, got {pp:.1}"
        );
    }

    /// The 4072's documented flaw: cutoff tops out around 10 kHz however
    /// far the control is pushed. The ladder opens fully.
    #[test]
    fn arp_cutoff_ceiling_is_real() {
        let g_of = |model: CircuitModel| -> f32 {
            gain_at(
                |f| {
                    f.set_model(model);
                    f.set_cutoff(20000.0);
                    f.set_resonance(0.0);
                    f.set_drive(0.2);
                },
                15000.0,
                0.25,
            ) / gain_at(
                |f| {
                    f.set_model(model);
                    f.set_cutoff(20000.0);
                    f.set_resonance(0.0);
                    f.set_drive(0.2);
                },
                1000.0,
                0.25,
            )
        };
        let arp = g_of(CircuitModel::Arp);
        let moog = g_of(CircuitModel::Moog);
        assert!(
            arp < 0.2 && moog > 0.3,
            "15 kHz through a 'fully open' filter: 4072 should be capped ({arp:.3}), ladder open ({moog:.3})"
        );
    }

    /// Newton must converge fast everywhere musical: sweep cutoff and
    /// resonance under hot drive and confirm the iteration cap is never
    /// the thing that stops it.
    #[test]
    fn newton_converges_across_the_map() {
        let sr = 44100.0;
        let mut f = LadderFilter::new(sr, 11);
        f.set_drive(8.0);
        let mut worst = 0usize;
        for (cut, res) in [
            (60.0, 0.0),
            (60.0, 4.0),
            (1000.0, 3.9),
            (8000.0, 4.0),
            (18000.0, 2.0),
            (18000.0, 4.0),
        ] {
            f.set_cutoff(cut);
            f.set_resonance(res);
            for i in 0..22050 {
                let x = 4.75 * (TAU * 220.0 * i as f32 / sr).sin();
                f.process(x, 1.0);
            }
            worst = worst.max(f.take_max_iters());
        }
        assert!(
            worst <= NEWTON_MAX_ITERS,
            "Newton hit the iteration cap: {worst}"
        );
    }

    /// The panel slew is a TIME. As a bare per-sample coefficient the
    /// same automated cutoff sweep arrived in 3.8 ms at 44.1 kHz and
    /// 1.7 ms at 96 kHz — the same song rendered differently.
    #[test]
    fn the_panel_slew_takes_the_same_time_at_every_rate() {
        let settle_ms = |sr: f32| -> f32 {
            let mut f = LadderFilter::new(sr, 3);
            f.set_cutoff(200.0);
            for _ in 0..(sr as usize) {
                f.process(0.0, 1.0);
            }
            f.set_cutoff(8000.0);
            // One time constant covers 63.2% of the step
            let target = 200.0 + 0.632 * (8000.0 - 200.0);
            let mut n = 0usize;
            while f.cutoff < target {
                f.process(0.0, 1.0);
                n += 1;
                assert!(n < sr as usize, "the cutoff slew never arrived");
            }
            n as f32 / sr * 1000.0
        };
        let a = settle_ms(44100.0);
        let b = settle_ms(96000.0);
        let want = PARAM_SLEW_TAU_S * 1000.0;
        assert!(
            (a / want - 1.0).abs() < 0.05 && (a / b - 1.0).abs() < 0.05,
            "cutoff slew took {a:.2} ms at 44.1 kHz and {b:.2} ms at 96 kHz, \
             expected {want:.2} ms at both"
        );
    }
}

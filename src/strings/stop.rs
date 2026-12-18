// src/strings/stop.rs
//
// Concrete enum stopping models for acoustic strings (zero dynamic dispatch):
//   - StopModel::Fretted(Fretboard): discrete fret wires, implicit one-sided
//     fret buzz springs, behind-fret pitch rise, fret-crossing slide ticks
//   - StopModel::Fretless(Fingerboard): continuous semitone stopping, click-free
//     glissando & symmetric vibrato, viscoelastic fingertip HF damping vs bright
//     open string, natural & artificial harmonic (flageolet) nodes
//   - StopModel::Open(OpenDamper): fixed open string length + optional harp/piano
//     felt damper

use super::{dot2, smoothstep, Neck};
use std::f64::consts::PI;

/// Maximum number of fret crowns watched for buzz per sample.
pub const BUZZ_FRETS: usize = 8;

/// Stopping model of a `ModalString`.
pub enum StopModel {
    /// Guitar, mandolin, banjo, lute: discrete frets + implicit buzz springs.
    Fretted(Fretboard),
    /// Violin, viola, cello, contrabass: continuous fingerboard + soft fingertip HF loss.
    Fretless(Fingerboard),
    /// Harp, piano, sympathetic strings: fixed open length + optional felt damper.
    Open(OpenDamper),
}

impl StopModel {
    /// Open scale length `L0`, m.
    #[inline]
    pub fn scale(&self) -> f64 {
        match self {
            StopModel::Fretted(fb) => fb.neck.scale,
            StopModel::Fretless(fb) => fb.scale,
            StopModel::Open(od) => od.scale,
        }
    }

    /// Extra per-mode loss factor `Delta eta_tip` contributed by a soft stopping
    /// fingertip (`0.0` for fretted/open strings and open fretless strings).
    #[inline]
    pub fn tip_loss_factor(&self, w0: f64, kap: f64, len: f64, wave_speed: f64) -> f64 {
        match self {
            StopModel::Fretless(fb) => fb.tip_loss_factor(w0, kap, len, wave_speed),
            StopModel::Fretted(_) | StopModel::Open(_) => 0.0,
        }
    }

    /// Pitch offset in semitones from behind-fret finger pressure (0 for fretless/open).
    #[inline]
    pub fn behind_fret_semis(&self) -> f64 {
        match self {
            StopModel::Fretted(fb) => fb.behind_fret_semis,
            StopModel::Fretless(_) | StopModel::Open(_) => 0.0,
        }
    }
}

// ============================================================================
// 1. Fretted fingerboard (guitar, mandolin, banjo, lute)
// ============================================================================

/// A fret crown watched for one-sided buzz contact.
#[derive(Clone, Copy, Debug, Default)]
pub struct BuzzFret {
    pub x: f64,
    /// Setup target clearance, m.
    pub target: f64,
    /// Active clearance now (rises only through empty space so obstacles do zero work).
    pub clear: f64,
    /// One-step point compliance `sum_i g * b0_i * sin^2(kappa_i * x)`.
    pub compliance: f64,
}

/// Active fret-to-fret slide.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    pub from: f64,
    pub to: f64,
    pub t: f64,
    pub secs: f64,
}

/// Fretted fingerboard state and implicit buzz contact model.
pub struct Fretboard {
    pub neck: Neck,
    pub index: usize,
    pub num_strings: usize,
    pub fret: f32,
    pub fret_pos: f64,
    pub muted: bool,
    pub action: f64,
    /// Optional behind-fret pitch rise from finger pressure behind a tall fret, semitones.
    pub behind_fret_semis: f64,
    pub slide: Option<Slide>,
    pub click: bool,
    pub buzz: [BuzzFret; BUZZ_FRETS],
    pub nbuzz: usize,
    pub buzz_sin: Vec<f64>,
    pub min_clear: f64,
    pub pluck_x: f64,
    pub raised: bool,
    pub kc: f64,
    pub rc: f64,
    pub contact: f64,
}

impl Fretboard {
    pub fn new(neck: Neck, index: usize, num_strings: usize, max_modes: usize) -> Self {
        Fretboard {
            neck,
            index,
            num_strings: num_strings.max(1),
            fret: 0.0,
            fret_pos: 0.0,
            muted: false,
            action: 1.0,
            behind_fret_semis: 0.0,
            slide: None,
            click: false,
            buzz: [BuzzFret::default(); BUZZ_FRETS],
            nbuzz: 0,
            buzz_sin: vec![0.0; BUZZ_FRETS * max_modes],
            min_clear: f64::INFINITY,
            pluck_x: 0.0,
            raised: false,
            kc: 0.0,
            rc: 0.0,
            contact: 0.0,
        }
    }

    /// Recompute the watched frets, their clearances, and implicit contact spring.
    pub fn update_frets_under(
        &mut self,
        len: f64,
        k: usize,
        mu: f64,
        dt: f64,
        kap: &[f64],
        b0: &[f64],
        max_modes: usize,
    ) {
        let nk = self.neck;
        let sc = nk.scale;
        let fret_s = |j: f64| sc * (1.0 - 2f64.powf(-j / 12.0));
        let s_end = fret_s(nk.frets as f64);
        let crown = |s: f64| {
            let u = (s / s_end).clamp(0.0, 1.0);
            -4.0 * nk.relief * u * (1.0 - u)
        };
        let denom = (self.num_strings.saturating_sub(1)).max(1) as f64;
        let t = (self.index as f64 / denom).clamp(0.0, 1.0);
        let lerp = |(bass, treble): (f64, f64)| treble + t * (bass - treble);
        let (s1, s12) = (fret_s(1.0), fret_s(12.0));
        let h1 = self.action * lerp(nk.nut_action) + crown(s1);
        let h12 = self.action * lerp(nk.action12) + crown(s12);
        let h = |s: f64| h1 + (s - s1) * (h12 - h1) / (s12 - s1);
        let h_saddle = h(sc);
        let s_stop = sc - len;
        let fretted = s_stop > 1e-6;
        let rest = |s: f64| {
            if fretted {
                let c = crown(s_stop);
                c + (s - s_stop) / (sc - s_stop) * (h_saddle - c)
            } else {
                h(s)
            }
        };

        let mut cand = [(f64::INFINITY, 0.0f64, 0.0f64); 32];
        let mut nc = 0;
        for j in 1..=nk.frets.min(31) {
            let x = sc * 2f64.powf(-(j as f64) / 12.0);
            if x >= len - 0.001 {
                continue;
            }
            let s = sc - x;
            let clear = (rest(s) - crown(s)).max(0.05e-3);
            let px = self.pluck_x;
            let tri = if px > 0.0 && px < len {
                if x <= px {
                    x / px
                } else {
                    (len - x) / (len - px)
                }
            } else {
                0.0
            };
            let shape = (PI * x / len).sin().max(tri).max(1e-3);
            cand[nc] = (clear / shape, x, clear);
            nc += 1;
        }
        cand[..nc].sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());

        let g = 2.0 / (mu * len);
        let (old, n_old) = (self.buzz, self.nbuzz);
        let now = |x: f64| old[..n_old].iter().find(|b| b.x == x).map_or(f64::INFINITY, |b| b.clear);

        self.nbuzz = nc.min(BUZZ_FRETS);
        self.min_clear = f64::INFINITY;
        self.raised = false;
        for j in 0..self.nbuzz {
            let (_, x, target) = cand[j];
            let sv = &mut self.buzz_sin[j * max_modes..(j + 1) * max_modes];
            let mut comp = 0.0;
            for i in 0..k {
                let s = (kap[i] * x).sin();
                sv[i] = s;
                comp += g * b0[i] * s * s;
            }
            let clear = target.max(now(x));
            self.buzz[j] = BuzzFret {
                x,
                target,
                clear,
                compliance: comp,
            };
            self.min_clear = self.min_clear.min(target);
            self.raised |= clear > target;
        }

        let m_eff = mu * len / k.max(1) as f64;
        self.kc = 0.5 * m_eff / (dt * dt);
        self.rc = 2.0 * 0.05 * (self.kc * m_eff).sqrt();
    }

    /// Advance a fret-to-fret slide by `bt` seconds. Returns `Some(new_len)` if moved.
    pub fn step_slide(&mut self, bt: f64) -> Option<f64> {
        let mut sl = self.slide?;
        sl.t += bt;
        let pos = sl.from + (sl.to - sl.from) * smoothstep(sl.t / sl.secs);
        if pos.floor() != self.fret_pos.floor() && pos.max(self.fret_pos) >= 1.0 {
            self.click = true;
        }
        self.fret_pos = pos;
        let new_len = self.neck.scale * 2f64.powf(-pos / 12.0);
        self.slide = if sl.t >= sl.secs { None } else { Some(sl) };
        Some(new_len)
    }

    /// Implicit one-sided fret buzz contact pass. Returns `true` if any contact occurred.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn apply_buzz(
        &mut self,
        l1: f64,
        wz: f64,
        len: f64,
        k: usize,
        g: f64,
        dt: f64,
        max_modes: usize,
        b0: &[f64],
        qz: &mut [f64],
        qz1: &[f64],
        uz1: &mut [f64],
    ) -> bool {
        self.contact = 0.0;
        if l1 + wz.abs() > self.min_clear {
            let mut raised = false;
            for j in 0..self.nbuzz {
                let b = self.buzz[j];
                let sv = &self.buzz_sin[j * max_modes..j * max_modes + k];
                let wend = wz * (1.0 - b.x / len);
                let (zn, zo) = dot2(sv, &qz[..k], &qz1[..k]);
                let (zn, zo) = (wend + zn, wend + zo);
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
                let f = (self.kc * pen - self.rc * (zn - zo) / dt)
                    / (1.0 + self.kc * b.compliance + self.rc * b.compliance / dt);
                if f <= 0.0 {
                    continue;
                }
                let gf = g * f;
                for i in 0..k {
                    qz[i] += b0[i] * gf * sv[i];
                    uz1[i] += gf * sv[i];
                }
                self.contact += f;
            }
            self.raised = raised;
            self.contact > 0.0
        } else {
            if self.raised {
                for b in &mut self.buzz[..self.nbuzz] {
                    b.clear = b.target;
                }
                self.raised = false;
            }
            false
        }
    }
}

// ============================================================================
// 2. Fretless fingerboard (violin, viola, cello, contrabass)
// ============================================================================

/// Active continuous glissando / portamento on a fretless board.
#[derive(Clone, Copy, Debug)]
pub struct Gliss {
    pub from: f64,
    pub to: f64,
    pub t: f64,
    pub secs: f64,
}

/// Fretless fingerboard with continuous stopping position, symmetric vibrato,
/// click-free glissando, viscoelastic fingertip HF damping, and harmonic nodes.
#[derive(Clone, Debug)]
pub struct Fingerboard {
    /// Open scale length `L0`, m (e.g. `0.328` m for violin).
    pub scale: f64,
    /// Base stopping position in semitones above open string (`0.0` = open, up to `36.0`).
    pub pos: f64,
    /// Active glissando glide, if any.
    pub gliss: Option<Gliss>,
    /// Target vibrato half-peak depth in semitones (`0.0` = off; symmetric `±depth` on stopped notes).
    pub vib_depth: f64,
    /// Smoothed current vibrato depth (avoids robotic step-on snaps).
    pub vib_depth_now: f64,
    /// Vibrato rate, Hz (typical violin: `5.5..6.2 Hz`).
    pub vib_rate: f64,
    /// Vibrato oscillator phase in `[0, 1)`.
    pub vib_phase: f64,
    /// Slow organic drift clock (s) for human rate/depth micro-variation.
    pub vib_drift_t: f64,
    /// Amount of organic human micro-variation on vibrato (`0.0` pure sine .. `1.0` natural).
    pub vib_human: f64,
    /// Soft fingertip effective damping length `alpha_tip`, m (RFC §3.3: `1.2e-3`).
    pub alpha_tip: f64,
    /// Fingertip viscoelastic corner frequency `f_tip`, Hz (RFC §3.3: `1800.0`).
    pub f_tip: f64,
    /// Last effective stopping position (base + vibrato) sent to the string.
    pub effective_pos: f64,
}

impl Fingerboard {
    pub fn new(scale: f64) -> Self {
        Fingerboard {
            scale,
            pos: 0.0,
            gliss: None,
            vib_depth: 0.0,
            vib_depth_now: 0.0,
            vib_rate: 5.8,
            vib_phase: 0.0,
            vib_drift_t: 0.0,
            vib_human: 0.7,
            alpha_tip: 1.2e-3,
            f_tip: 1800.0,
            effective_pos: 0.0,
        }
    }

    /// Vibrating length `L(p) = L0 * 2^(-p/12)` for stopping position `p` semitones.
    #[inline]
    pub fn length_for_pos(&self, p: f64) -> f64 {
        self.scale * 2f64.powf(-p.clamp(0.0, 36.0) / 12.0)
    }

    /// Current effective vibrating length (including vibrato).
    #[inline]
    pub fn current_length(&self) -> f64 {
        self.length_for_pos(self.effective_pos)
    }

    /// Set stopping position immediately (semitones above open string).
    pub fn set_pos(&mut self, semitones: f64) -> f64 {
        self.gliss = None;
        self.pos = semitones.clamp(0.0, 36.0);
        self.effective_pos = self.pos;
        self.current_length()
    }

    /// Start a smooth click-free glissando to `semitones` over `secs` seconds.
    pub fn gliss_to(&mut self, semitones: f64, secs: f64) {
        let to = semitones.clamp(0.0, 36.0);
        if secs <= 1e-4 {
            self.gliss = None;
            self.pos = to;
            self.effective_pos = to;
        } else {
            self.gliss = Some(Gliss {
                from: self.pos,
                to,
                t: 0.0,
                secs,
            });
        }
    }

    /// Configure symmetric finger-roll vibrato (`depth` in semitones, `rate` in Hz).
    pub fn set_vibrato(&mut self, depth: f64, rate: f64) {
        self.vib_depth = depth.clamp(0.0, 2.0);
        self.vib_rate = rate.clamp(0.5, 15.0);
    }

    /// Advance glissando and symmetric vibrato by one block (`bt` seconds).
    /// Returns `Some(new_len)` whenever the vibrating length moved.
    pub fn step_block(&mut self, bt: f64) -> Option<f64> {
        let mut changed = false;
        if let Some(mut gl) = self.gliss {
            gl.t += bt;
            self.pos = gl.from + (gl.to - gl.from) * smoothstep(gl.t / gl.secs);
            self.gliss = if gl.t >= gl.secs { None } else { Some(gl) };
            changed = true;
        }

        // Open strings (pos <= 0.05) do not vibrate; smoothly gate vibrato in above open.
        let stop_gate = smoothstep((self.pos - 0.05) / 0.15);
        let target_depth = self.vib_depth * stop_gate;
        // Smooth 55 ms depth slew so vibrato enters/exits organically without clicks.
        let slew = 1.0 - (-bt / 0.055).exp();
        self.vib_depth_now += (target_depth - self.vib_depth_now) * slew;
        if self.vib_depth_now < 1e-5 && target_depth == 0.0 {
            self.vib_depth_now = 0.0;
        }
        let eff_depth = self.vib_depth_now;
        let vib_offset = if eff_depth > 0.0 || self.vib_phase > 0.0 {
            self.vib_drift_t += bt;
            let h = self.vib_human.clamp(0.0, 1.5);
            // Gentle irrational-ratio drift in rate (±5.5%) and depth (±9%) so vibrato breathes.
            let rate_mod = 1.0 + h * (0.035 * (2.0 * PI * 0.43 * self.vib_drift_t).sin()
                + 0.022 * (2.0 * PI * 1.17 * self.vib_drift_t).sin());
            let depth_mod = 1.0 + h * (0.065 * (2.0 * PI * 0.61 * self.vib_drift_t + 0.9).sin()
                + 0.030 * (2.0 * PI * 1.53 * self.vib_drift_t + 2.1).sin());
            let inst_rate = (self.vib_rate * rate_mod).clamp(0.5, 15.0);
            self.vib_phase = (self.vib_phase + inst_rate * bt).fract();
            if eff_depth == 0.0 && self.vib_phase < inst_rate * bt {
                self.vib_phase = 0.0;
            }
            // Slight asymmetry (real fingertip rolls slightly flatter more easily than sharper)
            let ph = 2.0 * PI * self.vib_phase;
            let wave = ph.sin() - 0.06 * h * (1.0 - (2.0 * ph).cos());
            eff_depth * depth_mod * wave
        } else {
            0.0
        };

        let new_eff = (self.pos + vib_offset).clamp(0.0, 36.0);
        if (new_eff - self.effective_pos).abs() > 1e-6 || changed {
            self.effective_pos = new_eff;
            Some(self.length_for_pos(new_eff))
        } else {
            None
        }
    }

    /// Viscoelastic fingertip termination loss factor per mode (RFC §3.3):
    ///
    /// `Delta eta_tip,i = (2 * alpha_tip / L) * (w0/w_tip)^2 / (1 + (w0/w_tip)^2) * kap^2 / (kap^2 + kap_tip^2)`
    ///
    /// Zero on open strings (`pos <= 0.05`), smoothly blended in across `[0.05, 0.15]` st.
    #[inline]
    pub fn tip_loss_factor(&self, w0: f64, kap: f64, len: f64, wave_speed: f64) -> f64 {
        if self.effective_pos <= 0.05 || self.alpha_tip <= 0.0 {
            return 0.0;
        }
        let gate = smoothstep((self.effective_pos - 0.05) / 0.10);
        let w_tip = 2.0 * PI * self.f_tip;
        let rw = w0 / w_tip;
        let rw2 = rw * rw;
        let kap_tip = w_tip / wave_speed.max(1.0);
        let rk2 = (kap / kap_tip) * (kap / kap_tip);
        gate * (2.0 * self.alpha_tip / len) * (rw2 / (1.0 + rw2)) * (rk2 / (1.0 + rk2))
    }

    /// Distance from the bridge `x_h` for the `n`-th harmonic (`n >= 2`) of the
    /// current vibrating length `L` (works for both natural harmonics at `pos == 0`
    /// and artificial harmonics when stopped at `pos > 0`).
    #[inline]
    pub fn harmonic_node_x(&self, harmonic: usize) -> f64 {
        let n = harmonic.max(2) as f64;
        self.current_length() * (1.0 - 1.0 / n)
    }
}

// ============================================================================
// 3. Open string + optional felt damper (harp, piano, sympathetic)
// ============================================================================

/// Open string stopping model with an optional harp/piano felt damper.
#[derive(Clone, Copy, Debug)]
pub struct OpenDamper {
    /// Fixed open vibrating length `L0`, m.
    pub scale: f64,
    /// Whether the felt damper is currently resting on the string.
    pub damper_engaged: bool,
    /// Damper contact position as a fraction of scale length from the bridge (default `0.14`).
    pub damper_frac: f64,
    /// Damper felt width, m (default `0.030`).
    pub damper_width: f64,
    /// Damper resistance in multiples of wave impedance `Z0` (default `3.5`).
    pub damper_z_mult: f64,
}

impl OpenDamper {
    pub fn new(scale: f64) -> Self {
        OpenDamper {
            scale,
            damper_engaged: false,
            damper_frac: 0.14,
            damper_width: 0.030,
            damper_z_mult: 3.5,
        }
    }

    /// `(x, width, resistance)` for the felt damper touch.
    #[inline]
    pub fn damper_touch(&self, z0: f64) -> (f64, f64, f64) {
        let r = if self.damper_engaged {
            self.damper_z_mult * z0
        } else {
            0.0
        };
        (self.damper_frac * self.scale, self.damper_width, r)
    }
}

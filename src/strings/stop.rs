// src/strings/stop.rs
//
// Where the left hand stops a string: anywhere on the board, still, sliding or
// with vibrato, and how a soft fingertip dulls it beside the bright open string.

use super::smoothstep;
use std::f64::consts::PI;

/// A slide under way.
#[derive(Clone, Copy, Debug)]
pub struct Gliss {
    pub from: f64,
    pub to: f64,
    pub t: f64,
    pub secs: f64,
}

/// One string's finger on the board.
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

    /// Set stopping position immediately (semitones above open string): the length now.
    pub fn set_pos(&mut self, semitones: f64) -> f64 {
        self.gliss = None;
        self.pos = semitones.clamp(0.0, 36.0);
        self.effective_pos = self.pos;
        self.length_for_pos(self.pos)
    }

    /// Start a smooth click-free glissando to `semitones` over `secs` seconds.
    pub fn gliss_to(&mut self, semitones: f64, secs: f64) {
        self.gliss = Some(Gliss { from: self.pos, to: semitones.clamp(0.0, 36.0), t: 0.0, secs });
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
}

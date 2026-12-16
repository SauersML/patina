// Hi-hats (the creative section: metal bank, 909 post-processing)

use super::{accent_of, performance_gain, rc_coef, white};
use crate::hpf::HighPassLadder;

/// Six-oscillator metal bank -> steep high-pass -> two VCAs (closed/open)
/// with the hardware's choke: a closed hit slams the open VCA shut.
///
/// The bank frequencies are inharmonic on purpose (no two share a small
/// integer ratio), so their sum beats into the dense clangy spectrum that
/// reads as "cymbal" once everything below ~5 kHz is thrown away. METAL
/// blends the bank against plain white noise: 1.0 is all bank (606-like
/// ping), 0.0 is all noise (softer, tape-ish), the default sits mostly
/// metal. All CHOICE by design — this replaces the 909's ROMs.
pub(super) struct Hats {
    sample_rate: f32,
    phases: [f32; 6],
    pub(super) rng: u32,
    hpf: HighPassLadder,
    /// Post one-pole high-pass (~2.5 kHz): the board's coupling caps into
    /// the VCA add another corner on top of the swept ladder, and the
    /// bank's fundamentals must be gone-gone, not just -60 dB.
    post_hp: f32,
    lp: f32, // gentle top rolloff so the bank doesn't saw at the ear
    pub(super) ch_env: f32,
    ch_coef: f32,
    pub(super) oh_env: f32,
    pub(super) oh_coef: f32,
    oh_fast: f32, // the open hat's initial transient stage
    accent_ch: f32,
    pub(super) accent_oh: f32,
    pub(super) level: f32,
    pub(super) tune: f32,
    pub(super) metal: f32,
    pub(super) ch_decay: f32,
    pub(super) oh_decay: f32,
}

/// The bank (Hz at TUNE center). Chosen inharmonic, dense above 300 Hz;
/// the HPF keeps only their beating upper structure.
const HAT_BANK: [f32; 6] = [325.7, 447.8, 615.6, 812.3, 1214.9, 1618.2];

impl Hats {
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut hpf = HighPassLadder::new(sample_rate);
        hpf.set_cutoff(5200.0);
        Self {
            sample_rate,
            phases: [0.13, 0.41, 0.71, 0.02, 0.55, 0.87],
            rng: 0x9E37_79B1,
            hpf,
            post_hp: 0.0,
            lp: 0.0,
            ch_env: 0.0,
            ch_coef: 0.0,
            oh_env: 0.0,
            oh_coef: 0.0,
            oh_fast: 0.0,
            accent_ch: 0.0,
            accent_oh: 0.0,
            level: 0.7,
            tune: 0.5,
            metal: 0.65,
            ch_decay: 0.35,
            oh_decay: 0.5,
        }
    }

    pub(super) fn trigger_closed(&mut self, vel: f32) {
        self.accent_ch = accent_of(vel);
        self.ch_env = (0.6 + 0.4 * self.accent_ch) * performance_gain(self.accent_ch);
        // CH T60 ~25..140 ms
        let t60 = 0.025 + 0.115 * self.ch_decay;
        self.ch_coef = rc_coef(t60 / 6.91, self.sample_rate);
        // THE CHOKE: the closed stick chokes the open hat's VCA (shared
        // envelope hardware on the board) — the disco "tss-t"
        if self.oh_env > 1e-4 {
            self.oh_coef = rc_coef(0.008 / 6.91, self.sample_rate);
        }
    }

    pub(super) fn trigger_open(&mut self, vel: f32) {
        self.accent_oh = accent_of(vel);
        self.oh_env = (0.55 + 0.45 * self.accent_oh) * performance_gain(self.accent_oh);
        self.oh_fast = 0.5;
        // OH T60 ~0.15..1.0 s
        let t60 = 0.15 + 0.85 * self.oh_decay;
        self.oh_coef = rc_coef(t60 / 6.91, self.sample_rate);
    }

    #[inline]
    pub(super) fn render(&mut self) -> f32 {
        if self.ch_env < 1e-5 && self.oh_env < 1e-5 {
            return 0.0;
        }
        // Band-limit each edge before the steep hat filter: a digital
        // discontinuity otherwise folds into the very band we keep.
        #[inline]
        fn edge(t: f32, dt: f32) -> f32 {
            if t < dt {
                -(1.0 - t / dt).powi(2)
            } else if t > 1.0 - dt {
                (1.0 + (t - 1.0) / dt).powi(2)
            } else {
                0.0
            }
        }
        let tune_mult = 0.75 + 0.6 * self.tune;
        let mut bank = 0.0;
        for (i, f) in HAT_BANK.iter().enumerate() {
            let dt = f * tune_mult / self.sample_rate;
            let t = (self.phases[i] + dt).fract();
            self.phases[i] = t;
            let square = if t < 0.5 { 1.0 } else { -1.0 };
            bank += square + edge(t, dt) - edge((t + 0.5).fract(), dt);
        }
        bank /= 6.0;
        let noise = white(&mut self.rng);
        let source = bank * self.metal + noise * (1.0 - self.metal);

        // 909 post-processing: steep high-pass (TUNE rides the corner),
        // then the two VCAs off the shared source
        self.hpf.set_cutoff(5200.0 * (0.7 + 0.6 * self.tune));
        let bright = self.hpf.process(source);
        let hp_k = 1.0 - (-std::f32::consts::TAU * 2500.0 / self.sample_rate).exp();
        self.post_hp += hp_k * (bright - self.post_hp);
        let bright = bright - self.post_hp;
        // Top rolloff rides the accent: soft hats are duller, not just
        // quieter — same stick-energy physics as the snare coupling.
        // A dead open hat must not keep a soft closed hat bright forever.
        let acc = (self.ch_env * self.accent_ch + self.oh_env * self.accent_oh)
            / (self.ch_env + self.oh_env).max(1e-9);
        // After the stick transient the diffuse metal wash is darker.
        let glint = (self.ch_env + self.oh_fast * 2.0).min(1.0);
        let lp_fc = (8200.0 + 5000.0 * glint) * (0.43 + 0.57 * acc);
        let lp_k = 1.0 - (-std::f32::consts::TAU * lp_fc / self.sample_rate).exp();
        self.lp += lp_k * (bright - self.lp);

        self.ch_env *= self.ch_coef;
        self.oh_env *= self.oh_coef;
        // The open hat's two-stage decay: a fast sizzle settling into the
        // long ring (audible on every 909 record's off-beat)
        self.oh_fast *= rc_coef(0.030, self.sample_rate);
        let env = self.ch_env + self.oh_env * (1.0 + self.oh_fast);

        self.lp * env * 6.65 * self.level
    }
}

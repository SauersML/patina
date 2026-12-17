// src/tape.rs — the Ferric engine
//
// A depth-resolved, explicitly-biased physical simulation of a compact
// cassette. Where previous real-time tape emulations model the oxide as a
// single hysteresis curve and design the loss effects as EQ, this engine
// simulates the mechanisms and lets the effects emerge:
//
//   TRANSPORT      wow (pinch roller, 1.17 Hz at 4.76 cm/s), capstan flutter
//                  (5.05 Hz), 1/f speed drift, random jitter — plus a
//                  stick-slip friction relaxation oscillator (Stribeck curve,
//                  ~3.4 kHz) for scrape flutter: the actual mechanism of tape
//                  squeal, not filtered noise. One modulated delay shared by
//                  both channels; azimuth error skews the right channel.
//
//   RECORD HEAD    the program passes an EXACTLY-reciprocal 120 us emphasis
//                  shelf (its inverse sits in the playback amp, so the pair
//                  cancels to numerical precision — in-band coloration is
//                  physics, never filters), then two record-EQ trimmers whose
//                  gains the deck solves from its own layer geometry at
//                  construction, like a technician with two trim pots. Then
//                  8x upsampling through polyphase half-band allpass
//                  cascades, and an explicit AC bias oscillator running
//                  BIAS-COHERENTLY: exactly one bias cycle per output sample,
//                  so every bias harmonic that the hysteresis generates
//                  aliases onto DC or Nyquist — nothing lands in the audio
//                  band, by construction instead of by filter.
//
//   THE OXIDE      simulated as N depth sublayers, each with its own
//                  Jiles-Atherton hysteresis state (differential
//                  magnetization with true remanence and minor loops, RK2
//                  along the field path). The head field decays with depth,
//                  so deep layers run underbiased and record poorly — which
//                  is WHY tape has thickness loss; here it emerges instead of
//                  being an EQ. Barkhausen noise is generated from the
//                  physics: magnetization moves in discrete particle
//                  avalanches, so each layer contributes noise proportional
//                  to sqrt(|dM|). Bias cycling alone therefore produces the
//                  hiss floor, and program material modulates it — hiss and
//                  asperity noise from one mechanism, spectrally shaped by
//                  the same playback path as the music.
//
//   PLAYBACK HEAD  per-layer Wallace spacing loss f0 = v/(2*pi*d) at the
//                  oversampled rate (d = base spacing + layer depth + wear
//                  + dropout lift), then decimation, gap loss as literal
//                  flux averaging over the gap transit (fractional boxcar —
//                  the true sinc response), head-bump resonance, playback
//                  de-emphasis, DC servo.
//
//   THE REEL       Poisson-scheduled dropouts modeled as the tape lifting
//                  off the head (level dip AND spacing-loss rise together),
//                  print-through post-echo from adjacent winds, and
//                  low-frequency interchannel crosstalk.
//
// The deck is calibrated: record EQ from layer geometry, makeup gain from a
// table of what a 1 kHz alignment tone brings back through the full biased
// magnetic path (quadrature projection, so bias residue is rejected). All
// four knobs at zero leaves the unit transparent, and every parameter is
// freely automatable.

use crate::oxide::Oxide;
use crate::rng::Rng;
use std::f32::consts::PI;

// --- Transport ---
/// Cassette tape speed in um/s (1-7/8 ips).
const TAPE_SPEED_UM_S: f32 = 47600.0;
/// Pinch-roller rotation: 47.6 mm/s over a ~13 mm roller.
const WOW_HZ: f32 = 1.17;
/// Capstan rotation: 47.6 mm/s over a ~3 mm capstan.
const FLUTTER_HZ: f32 = 5.05;
const CENTER_DELAY_S: f32 = 0.006;
/// +-3.5 ms at 1.17 Hz ~= +-44 cents of pitch swing at full wow.
const WOW_DEPTH_S: f32 = 0.0035;
const DRIFT_DEPTH_S: f32 = 0.0015;
const FLUTTER_DEPTH_S: f32 = 0.00012;
const JITTER_DEPTH_S: f32 = 0.00008;
/// Scrape-flutter delay contribution per unit of oscillator displacement.
const SCRAPE_DEPTH_S: f32 = 0.0000012;

// --- Magnetics ---
const OS: usize = 8;
const N_LAYERS: usize = crate::oxide::LAYERS;
/// Depth of each oxide sublayer's center below the surface, in um.
const LAYER_DEPTH_UM: [f32; N_LAYERS] = [0.4, 1.7, 3.5];
/// Head-field decay into the coating: H(d) = H0 / (1 + d / FIELD_DEPTH_UM).
const FIELD_DEPTH_UM: f32 = 1.2;
const DEPTH_FACTOR: [f32; N_LAYERS] = [
    1.0 / (1.0 + LAYER_DEPTH_UM[0] / FIELD_DEPTH_UM),
    1.0 / (1.0 + LAYER_DEPTH_UM[1] / FIELD_DEPTH_UM),
    1.0 / (1.0 + LAYER_DEPTH_UM[2] / FIELD_DEPTH_UM),
];
/// AC bias runs BIAS-COHERENTLY: exactly one bias cycle per output sample
/// (bias frequency = the output sample rate, e.g. 48 kHz — a legitimate
/// cassette bias). The hysteresis loop turns the bias into a harmonic-rich
/// magnetization wave whose components alias at the oversampled rate; with
/// a coherent bias every one of those aliases lands on DC or the Nyquist
/// edge — nothing in the audio band, by construction instead of by filter.
const BIAS_AMP: f32 = 0.30;
/// Barkhausen noise scale: particle-avalanche noise per unit sqrt(|dM|).
/// Calibrated against published Type I cassette SNR: ~52-55 dB below
/// program level on a worn reel, measured on rendered output.
const BARKHAUSEN: f32 = 0.0016;

// --- Playback ---
/// Playback head gap length, um.
const GAP_UM: f32 = 1.2;
/// Whole taps the gap window can span. The transit is 1.2 samples at
/// 48 kHz and 2.4 at 96 kHz; 16 carries the model past 600 kHz.
const GAP_MAX_TAPS: usize = 16;
/// Effective head-to-tape spacing, um: fresh/clean vs worn/dirty.
const SPACING_NEW_UM: f32 = 0.05;
const SPACING_WORN_UM: f32 = 1.5;
/// Extra spacing while the tape lifts off the head during a dropout.
const SPACING_DROPOUT_UM: f32 = 8.0;
/// LF interchannel crosstalk (track fringing), linear gain below ~300 Hz.
const CROSSTALK: f32 = 0.02;
/// How fast the tape lifts off the head and settles back: the mechanical
/// ramp of a dropout, not a filter coefficient. Was a hard-coded
/// 0.004/sample, which is this at 48 kHz.
const DROPOUT_RAMP_S: f32 = 0.0052;
/// Playback head + preamp noise, per sample, entering after the tape (so
/// it rides the playback EQ but not the dropouts). Calibrated to sit ~12 dB
/// under a fresh tape's hiss, the usual gap between a Type I tape's floor
/// and the deck electronics behind it.
const HEAD_NOISE: f32 = 3.55e-5;
/// The range a dropout's depth is drawn from (see `sample_dropout_depth`).
const DROPOUT_DEPTH_MIN: f32 = 0.05;
const DROPOUT_DEPTH_MAX: f32 = 0.85;
/// Print-through: adjacent-wind echo delay and base level.
const PRINT_DELAY_S: f32 = 1.35;
const PRINT_LEVEL: f32 = 0.0035;
/// Record-alignment trimmer pivots (the deck's two "trim pots").
const TRIM_LOW_HZ: f32 = 2500.0;
const TRIM_HIGH_HZ: f32 = 9000.0;
/// Engaging or leaving the deck crossfades over this long. An idle deck is
/// a wire, but the running transport reads CENTER_DELAY_S behind it and the
/// recorded path adds its own filter latency, so switching either stage in
/// or out mid-program jumped the output by up to the full signal swing.
const ENGAGE_S: f32 = 0.01;
/// Silence recorded through a freshly engaged oxide before it is heard: a
/// virgin core magnetizes asymmetrically for its first bias cycles, and at
/// low field the makeup gain (up to x60) turned that into a -19 dBFS thump
/// at the moment tape_age or tape_drive left zero.
const PREROLL_S: f32 = 0.03;
/// Frames of that silence recorded per sample once the deck is in use. All
/// of it in one sample was a late buffer, so the recorded path now comes in
/// 7.5 ms after the knob leaves zero. A deck switched on before its first
/// sample still does it at once.
const PREROLL_STEP: usize = 4;
/// Wow and flutter depths glide over this long. Their depth IS the read
/// point's excursion, so a jump moved the read point up to 3.5 ms in one
/// sample; a glide this slow bends the pitch by a few percent at most.
const DEPTH_GLIDE_S: f32 = 0.1;
/// The head's angle, as how much later the right channel is read: at most
/// this, s. A turn takes DEPTH_GLIDE_S for all of it.
const AZIMUTH_MAX_S: f32 = 1e-4;

pub struct Tape {
    sample_rate: f32,
    wow: f32,
    flutter: f32,
    drive: f32,
    age: f32,

    // Transport
    buffer_left: Vec<f32>,
    buffer_right: Vec<f32>,
    size: usize,
    write: usize,
    wow_phase: f32,
    flutter_phase: f32,
    drift: SmoothedNoise,
    jitter: SmoothedNoise,
    scrape: ScrapeOscillator,
    azimuth_skew: f32, // right-channel read offset that comes with age, samples
    /// The same, set by hand, gliding toward its knob.
    azimuth: f32,
    azimuth_heard: f32,

    // Record side
    record_eq: [Shelf; 2],
    trim_low: [OnePoleHighPass; 2],
    trim_high: [OnePoleHighPass; 2],
    trim_gains: (f32, f32),
    field_scale: f32,
    makeup: f32,

    // The oxide
    bias_table: [f32; OS],
    up1: [Halfband; 2],
    up2: [Halfband; 2],
    up3: [Halfband; 2],
    /// Both channels' layers: hysteresis and spacing loss (oxide.rs).
    oxide: Oxide,
    barkhausen_level: f32,
    noise_rng: Rng,
    wallace_stale: bool,
    down1: [Halfband; 2],
    down2: [Halfband; 2],
    down3: [Halfband; 2],

    // The reel
    /// The reel's own PRNG: dropout schedule and depth. Separate from the
    /// oxide's so a dropout never perturbs the Barkhausen noise stream.
    reel_rng: Rng,
    /// The playback head and preamp's own noise stream: electrical, after
    /// the tape, so a dropout can dull the hiss but never silence the deck.
    head_rng: Rng,
    /// Per-sample ramp coefficient for the tape lifting off / settling back
    /// onto the head. A real dropout is a mechanical event with a duration;
    /// derived from the rate so it stays ~5 ms instead of halving at 96 kHz.
    dropout_k: f32,
    dropout_env: f32,
    dropout_target: f32,
    dropout_remaining: f32,
    next_dropout: f32,
    spacing_age_um: f32,
    azimuth_spacing_factor: f32,
    print_buffer: [Vec<f32>; 2],
    print_index: usize,
    print_lp: [OnePole; 2],
    print_level: f32,

    // Playback side
    /// Whole taps of the gap window, and the fractional remainder.
    gap_taps: usize,
    gap_frac: f32,
    /// 1 / gap_samples: the boxcar's normalisation.
    gap_norm: f32,
    /// `gap_hist[ch][k]` is the flux `k+1` samples ago.
    gap_hist: [[f32; GAP_MAX_TAPS]; 2],
    head_bump: [PeakingFilter; 2],
    playback_eq: [Shelf; 2],
    dc_block: [OnePoleHighPass; 2],
    crosstalk_lp: [OnePole; 2],
    prev_out: (f32, f32),

    // Engagement
    /// Per-sample step of the ENGAGE_S crossfades.
    engage_step: f32,
    /// 0 = wire, 1 = the transport's output.
    transport_mix: f32,
    /// 0 = the transport's unrecorded read, 1 = the recorded path.
    record_mix: f32,
    /// Silence still to record before the oxide is heard, and how much of it
    /// each sample takes on, in frames.
    preroll_left: usize,
    preroll_step: usize,
    /// A drive move glides the record field and its calibrated makeup
    /// together over ENGAGE_S, from these values to the new calibration:
    /// the oxide's magnetization carries over, so jumping the makeup under
    /// it scaled the whole held signal at once (a x4 step leaving drive
    /// 0.3 for 0). 1 = settled.
    drive_glide: f32,
    glide_from: (f32, f32),
    glide_to: (f32, f32),
    /// The wear the heads currently see, gliding toward `age` at the
    /// ENGAGE_S rate: a jump moved the right channel's azimuth read point
    /// and every layer's spacing loss in one sample.
    age_heard: f32,
    /// The transport's wow and flutter depths, gliding toward the knobs
    /// (see DEPTH_GLIDE_S).
    wow_heard: f32,
    flutter_heard: f32,
    depth_step: f32,
}

impl Tape {
    pub fn new(sample_rate: f32) -> Self {
        let size = (sample_rate * CENTER_DELAY_S * 2.0) as usize + 8;
        let print_len = (sample_rate * PRINT_DELAY_S) as usize + 1;
        let mut bias_table = [0.0f32; OS];
        for (i, b) in bias_table.iter_mut().enumerate() {
            *b = BIAS_AMP * (2.0 * PI * i as f32 / OS as f32).sin();
        }

        // Gap loss as flux averaging over the gap transit time: the head
        // reads the MEAN magnetization under a GAP_UM-long window, which at
        // tape speed spans `gap_samples` samples. A boxcar of that
        // (non-integer) length is the physical integral, and its sinc
        // rolloff IS the gap-loss curve — no EQ anywhere.
        //
        // The window is 1.11 samples at 44.1 kHz and 1.21 at 48 kHz, which a
        // two-tap fractional average realizes exactly. It is 2.42 samples at
        // 96 kHz, where a two-tap average silently stops being the model:
        // the window saturates, the integral is taken over half the transit
        // it should be, and the deck keeps a top end the physics says it has
        // already lost. Averaging over as many whole taps as the window
        // actually covers plus the remainder is the same filter at every
        // rate, and collapses back to the two-tap form at 44.1 and 48 kHz.
        let gap_samples = (GAP_UM / TAPE_SPEED_UM_S) * sample_rate;
        let gap_taps = (gap_samples.floor() as usize).clamp(1, GAP_MAX_TAPS - 1);
        let gap_frac = (gap_samples - gap_taps as f32).clamp(0.0, 1.0);
        let gap_norm = 1.0 / (gap_taps as f32 + gap_frac);

        // Self-alignment, step 1: the deck derives its record EQ from its
        // own fresh-tape layer geometry, exactly like a technician with two
        // trim pots: two high-pass trimmers, gains solved so the system
        // measures flat against the 1 kHz reference at 5 and 13 kHz.
        let trim_gains = align_record_trim();

        // The 120 us emphasis pair is EXACTLY reciprocal (pole/zero swap),
        // so record and playback EQ cancel to numerical precision in-band;
        // any in-band coloration that remains is physics, not filters.
        let record_shelf = Shelf::high_boost(sample_rate, 1326.0, 8000.0);
        let playback_shelf = record_shelf.inverse();

        let mut tape = Self {
            sample_rate,
            wow: 0.0,
            flutter: 0.0,
            drive: 0.0,
            age: 0.0,
            buffer_left: vec![0.0; size],
            buffer_right: vec![0.0; size],
            size,
            write: 0,
            wow_phase: 0.0,
            flutter_phase: 0.0,
            drift: SmoothedNoise::new(sample_rate, 0.3),
            jitter: SmoothedNoise::new(sample_rate, 12.0),
            scrape: ScrapeOscillator::new(sample_rate),
            azimuth_skew: 0.0,
            azimuth: 0.0,
            azimuth_heard: 0.0,
            record_eq: [record_shelf; 2],
            trim_low: [OnePoleHighPass::new(sample_rate, TRIM_LOW_HZ); 2],
            trim_high: [OnePoleHighPass::new(sample_rate, TRIM_HIGH_HZ); 2],
            trim_gains,
            field_scale: 0.0,
            makeup: 1.0,
            bias_table,
            up1: [Halfband::new(); 2],
            up2: [Halfband::new(); 2],
            up3: [Halfband::new(); 2],
            oxide: Oxide::new(DEPTH_FACTOR),
            barkhausen_level: 0.0,
            noise_rng: Rng::new(0x0DDB_1A5E),
            wallace_stale: true,
            down1: [Halfband::new(); 2],
            down2: [Halfband::new(); 2],
            down3: [Halfband::new(); 2],
            reel_rng: Rng::new(crate::rng::seed(0x2EE1_C0DE)),
            head_rng: Rng::new(crate::rng::seed(0x4EAD_0015)),
            dropout_k: crate::smoothing::approach(DROPOUT_RAMP_S, sample_rate),
            dropout_env: 1.0,
            dropout_target: 1.0,
            dropout_remaining: 0.0,
            next_dropout: f32::MAX,
            spacing_age_um: SPACING_NEW_UM,
            azimuth_spacing_factor: 1.0,
            print_buffer: [vec![0.0; print_len], vec![0.0; print_len]],
            print_index: 0,
            print_lp: [OnePole::new(sample_rate, 2500.0); 2],
            print_level: 0.0,
            gap_taps,
            gap_frac,
            gap_norm,
            gap_hist: [[0.0; GAP_MAX_TAPS]; 2],
            head_bump: [PeakingFilter::new(); 2],
            playback_eq: [playback_shelf; 2],
            dc_block: [OnePoleHighPass::new(sample_rate, 10.0); 2],
            crosstalk_lp: [OnePole::new(sample_rate, 300.0); 2],
            prev_out: (0.0, 0.0),
            engage_step: 1.0 / (ENGAGE_S * sample_rate).max(1.0),
            transport_mix: 0.0,
            record_mix: 0.0,
            preroll_left: (PREROLL_S * sample_rate) as usize,
            preroll_step: usize::MAX,
            drive_glide: 1.0,
            glide_from: (0.0, 1.0),
            glide_to: (0.0, 1.0),
            age_heard: 0.0,
            wow_heard: 0.0,
            flutter_heard: 0.0,
            depth_step: 1.0 / (DEPTH_GLIDE_S * sample_rate).max(1.0),
        };
        tape.update_drive();
        tape.update_age();
        tape
    }

    pub fn set_wow(&mut self, wow: f32) {
        self.wow = wow.clamp(0.0, 1.0);
    }

    pub fn set_flutter(&mut self, flutter: f32) {
        self.flutter = flutter.clamp(0.0, 1.0);
    }

    pub fn set_drive(&mut self, drive: f32) {
        // House rule: automation re-asserts values every block; an unchanged
        // one must not start the glide again
        let drive = drive.clamp(0.0, 1.0);
        if drive == self.drive {
            return;
        }
        self.drive = drive;
        self.update_drive();
    }

    pub fn set_age(&mut self, age: f32) {
        let age = age.clamp(0.0, 1.0);
        if age == self.age {
            return;
        }
        self.age = age;
        self.update_age();
    }

    /// How late the right channel is read, in microseconds (negative: early): a
    /// head that stands askew. It is the transport's doing, nothing is recorded.
    pub fn set_azimuth(&mut self, us: f32) {
        self.azimuth = (us * 1e-6).clamp(-AZIMUTH_MAX_S, AZIMUTH_MAX_S) * self.sample_rate;
    }

    fn update_drive(&mut self) {
        self.glide_to = (field_scale(self.drive), makeup(self.drive));
        if self.record_mix > 0.0 {
            self.glide_from = (self.field_scale, self.makeup);
            self.drive_glide = 0.0;
        } else {
            // Nothing is being heard from the oxide: take the new
            // alignment at once
            (self.field_scale, self.makeup) = self.glide_to;
            self.drive_glide = 1.0;
        }

        // The head-bump contour is a playback-geometry effect; it fades in
        // quickly with record level only so a barely-engaged deck stays
        // near-transparent
        let bump_db = 2.5 * self.drive.sqrt();
        for filter in &mut self.head_bump {
            filter.set_peaking(self.sample_rate, 60.0, 1.2, bump_db);
        }
    }

    fn update_age(&mut self) {
        if self.transport_mix == 0.0 {
            // The heads are idle: take the new wear at once
            self.hear_age(self.age);
        }

        // Reschedule so raising AGE from zero doesn't wait on a stale
        // (effectively infinite) arrival time
        self.next_dropout = self.sample_dropout_interval();
    }

    /// Set the head/tape geometry and oxide quality for a wear of `age`.
    fn hear_age(&mut self, age: f32) {
        self.age_heard = age;
        self.spacing_age_um = SPACING_NEW_UM + (SPACING_WORN_UM - SPACING_NEW_UM) * age;
        // Azimuth error: worse effective spacing on the outer track...
        self.azimuth_spacing_factor = 1.0 + 0.5 * age;
        // ...and an interchannel timing skew, up to ~0.1 ms
        self.azimuth_skew = age * 0.0001 * self.sample_rate;

        // Particle quality: worn oxide switches in coarser avalanches
        self.barkhausen_level = BARKHAUSEN * (0.4 + 1.6 * age * age);

        self.print_level = PRINT_LEVEL * age * age;
        self.wallace_stale = true;
    }

    /// How far the next dropout lifts the tape (0 = contact, 1 = the full
    /// SPACING_DROPOUT_UM, with the level dipping by the same fraction).
    /// Real dropouts are heavy-tailed: most are a fleck of dust or shed
    /// oxide that dulls the top for a moment, and only a few are a crease
    /// that pulls the whole signal down. The draw used to be uniform over
    /// 0.25..0.85, so a typical dropout halved the tape signal and took the
    /// hiss with it — on a worn reel, the noise audibly cut out every few
    /// seconds. Cubing the draw keeps the same range but puts the median at
    /// ~0.15 (~1.4 dB, ~1.2 um of lift, a few dB off the top octave) and
    /// leaves a deep lift (> 0.5) about one time in six.
    fn sample_dropout_depth(&mut self) -> f32 {
        let u = self.reel_rng.range(0.0, 1.0);
        DROPOUT_DEPTH_MIN + (DROPOUT_DEPTH_MAX - DROPOUT_DEPTH_MIN) * u * u * u
    }

    /// Poisson arrival time for the next oxide dropout, in samples.
    /// Drawn from the deck's own reel PRNG: this is reached from `process`
    /// every time a dropout ends, so it must not touch a thread-local.
    fn sample_dropout_interval(&mut self) -> f32 {
        let rate_per_second = self.age * self.age * 0.35;
        if rate_per_second < 1e-4 {
            return f32::MAX;
        }
        let u = self.reel_rng.range(1e-6, 1.0);
        -u.ln() * self.sample_rate / rate_per_second
    }

    /// How far behind its input the deck plays with the sizes of its knobs adding up to
    /// `knobs`: an idle one is a wire. (The record path's filters add another
    /// 0.07 ms.)
    pub fn delay_s(knobs: f32) -> f32 {
        if knobs >= 1e-4 {
            CENTER_DELAY_S
        } else {
            0.0
        }
    }

    /// Is anything recorded, or does the program only pass the heads?
    fn records(&self) -> bool {
        self.drive + self.age >= 5e-3
    }

    /// The transport over one sample: how far behind the input the left head
    /// reads, in samples. None while the deck is a wire.
    #[inline]
    fn roll(&mut self) -> Option<f32> {
        let transport_on = Self::delay_s(self.wow + self.flutter + self.drive + self.age + self.azimuth.abs()) > 0.0;
        self.transport_mix = if transport_on {
            (self.transport_mix + self.engage_step).min(1.0)
        } else {
            (self.transport_mix - self.engage_step).max(0.0)
        };
        if self.transport_mix == 0.0 {
            self.record_mix = 0.0;
            self.rewind_preroll();
            if self.age_heard != self.age {
                self.hear_age(self.age);
            }
            self.wow_heard = self.wow;
            self.flutter_heard = self.flutter;
            self.azimuth_heard = self.azimuth;
            return None;
        }
        let glide = |heard: f32, knob: f32, step: f32| {
            if knob > heard {
                (heard + step).min(knob)
            } else {
                (heard - step).max(knob)
            }
        };
        self.wow_heard = glide(self.wow_heard, self.wow, self.depth_step);
        self.flutter_heard = glide(self.flutter_heard, self.flutter, self.depth_step);
        let azimuth_step = self.depth_step * AZIMUTH_MAX_S * self.sample_rate;
        self.azimuth_heard = glide(self.azimuth_heard, self.azimuth, azimuth_step);
        if self.age_heard != self.age {
            self.hear_age(glide(self.age_heard, self.age, self.engage_step));
        }

        // --- Transport: one tape speed, both channels ---
        self.wow_phase = (self.wow_phase + WOW_HZ / self.sample_rate).fract();
        self.flutter_phase = (self.flutter_phase + FLUTTER_HZ / self.sample_rate).fract();

        let wow_sq = self.wow_heard * self.wow_heard; // perceptual taper
        let flutter_sq = self.flutter_heard * self.flutter_heard;
        let scrape_amp = self.flutter_heard * (0.2 + 0.8 * self.age_heard);
        let delay_seconds = CENTER_DELAY_S
            + wow_sq * WOW_DEPTH_S * (2.0 * PI * self.wow_phase).sin()
            + wow_sq * DRIFT_DEPTH_S * self.drift.next()
            + flutter_sq * FLUTTER_DEPTH_S * (2.0 * PI * self.flutter_phase).sin()
            + flutter_sq * JITTER_DEPTH_S * self.jitter.next()
            + scrape_amp * SCRAPE_DEPTH_S * self.scrape.next();
        Some((delay_seconds * self.sample_rate).clamp(2.0, self.size as f32 - 4.0))
    }

    /// Dropouts over one sample: the tape lifts across its full width.
    #[inline]
    fn drop_out(&mut self) {
        if self.dropout_remaining > 0.0 {
            self.dropout_remaining -= 1.0;
            if self.dropout_remaining <= 0.0 {
                self.dropout_target = 1.0;
                self.next_dropout = self.sample_dropout_interval();
            }
        } else if self.next_dropout != f32::MAX {
            self.next_dropout -= 1.0;
            if self.next_dropout <= 0.0 {
                self.dropout_target = 1.0 - self.sample_dropout_depth();
                self.dropout_remaining = self.reel_rng.range(0.002, 0.045) * self.sample_rate;
            }
        }
        self.dropout_env += self.dropout_k * (self.dropout_target - self.dropout_env);
    }

    /// One sample of the deck running unheard: its speed, its dropouts and its
    /// noise go on as under silence, without the work of recording it.
    pub(crate) fn run_on(&mut self) {
        // (where the heads read is rounded, and how depends on where this stands)
        self.write = (self.write + 1) % self.size;
        if self.roll().is_some() && self.records() {
            self.drop_out();
            // (what `Oxide::record` and `play` draw for two channels)
            for _ in 0..2 * OS * N_LAYERS {
                self.noise_rng.next_u32();
            }
            for _ in 0..2 {
                self.head_rng.next_u32();
            }
        }
    }

    pub fn process(&mut self, input_left: f32, input_right: f32) -> (f32, f32) {
        // Nothing non-finite gets onto the tape. The transport delay would
        // otherwise hold it for ~12 ms and the print-through wind for 1.35 s
        // (see `process_channel`), long after the fault that produced it.
        let input_left = if input_left.is_finite() {
            input_left
        } else {
            0.0
        };
        let input_right = if input_right.is_finite() {
            input_right
        } else {
            0.0
        };

        // Keep the transport rolling even when idle so turning a knob up
        // never reads stale audio out of the delay line
        self.buffer_left[self.write] = input_left;
        self.buffer_right[self.write] = input_right;
        self.write = (self.write + 1) % self.size;

        let Some(delay) = self.roll() else { return (input_left, input_right) };
        let delay_right = (delay + self.azimuth_skew + self.azimuth_heard).clamp(2.0, self.size as f32 - 4.0);

        let left = read_fractional(&self.buffer_left, self.write, delay, self.size);
        let right = read_fractional(&self.buffer_right, self.write, delay_right, self.size);

        // Transport-only mode: nothing is being recorded, pass the wobbled
        // program straight through
        self.record_mix = if self.records() {
            (self.record_mix + self.engage_step).min(1.0)
        } else {
            (self.record_mix - self.engage_step).max(0.0)
        };
        let t = self.transport_mix;
        let unrecorded = (
            input_left + (left - input_left) * t,
            input_right + (right - input_right) * t,
        );
        if self.record_mix == 0.0 {
            self.rewind_preroll();
            self.prev_out = (left, right);
            return unrecorded;
        }

        self.drop_out();

        // --- Per-layer Wallace spacing loss, f0 = v / (2 pi d). Dropout lift
        // raises d for every layer while it lasts; the six exp() calls only
        // run while spacing is actually moving ---
        let lift = (1.0 - self.dropout_env) * SPACING_DROPOUT_UM;
        if self.wallace_stale || lift > 1e-4 {
            let os_rate = self.sample_rate * OS as f32;
            for ch in 0..2 {
                let az = if ch == 1 {
                    self.azimuth_spacing_factor
                } else {
                    1.0
                };
                for l in 0..N_LAYERS {
                    let d = (self.spacing_age_um + LAYER_DEPTH_UM[l] + lift) * az;
                    let f0 = TAPE_SPEED_UM_S / (2.0 * PI * d);
                    self.oxide.alpha[ch][l] = one_pole_alpha(os_rate, f0);
                }
            }
            self.wallace_stale = lift > 1e-4;
        }

        if self.preroll_left > 0 {
            self.preroll_oxide();
            if self.preroll_left > 0 {
                self.record_mix = 0.0;
                self.prev_out = (left, right);
                return unrecorded;
            }
        }
        if self.drive_glide < 1.0 {
            self.drive_glide = (self.drive_glide + self.engage_step).min(1.0);
            let (p, (f0, m0), (f1, m1)) = (self.drive_glide, self.glide_from, self.glide_to);
            self.field_scale = f0 + (f1 - f0) * p;
            self.makeup = m0 * (m1 / m0).powf(p);
        }

        let bias_sub = self.bias_table;

        let mut out = self.record_and_play([left, right], &bias_sub);
        for (ch, sample) in out.iter_mut().enumerate() {
            if !sample.is_finite() {
                // Safety net for a live audio path: flush and go quiet for
                // one sample rather than emit garbage
                self.reset_channel(ch);
                *sample = 0.0;
            }
        }

        // --- LF crosstalk: track fringing bleeds bass between channels ---
        let bleed_into_l = self.crosstalk_lp[0].process(self.prev_out.1) * CROSSTALK;
        let bleed_into_r = self.crosstalk_lp[1].process(self.prev_out.0) * CROSSTALK;
        out[0] += bleed_into_l;
        out[1] += bleed_into_r;

        self.prev_out = (out[0], out[1]);
        let r = self.record_mix;
        let tape_left = left + (out[0] - left) * r;
        let tape_right = right + (out[1] - right) * r;
        (
            input_left + (tape_left - input_left) * t,
            input_right + (tape_right - input_right) * t,
        )
    }

    /// The oxide is not heard: it starts over with a pre-roll next time.
    fn rewind_preroll(&mut self) {
        self.preroll_left = (PREROLL_S * self.sample_rate) as usize;
        self.preroll_step = PREROLL_STEP;
    }

    /// Record some of PREROLL_S of silence so the oxide, the resamplers and
    /// the playback filters reach their biased steady state before the
    /// recorded path is heard.
    fn preroll_oxide(&mut self) {
        let bias_sub = self.bias_table;
        let frames = self.preroll_left.min(self.preroll_step);
        for _ in 0..frames {
            self.record_and_play([0.0; 2], &bias_sub);
        }
        self.preroll_left -= frames;
    }

    /// One sample of both channels onto the tape and off it again.
    fn record_and_play(&mut self, x: [f32; 2], bias_sub: &[f32; OS]) -> [f32; 2] {
        let mut field = [[0.0f32; OS]; 2];
        for ch in 0..2 {
            field[ch] = self.record_field(x[ch], ch, bias_sub);
        }
        // --- The oxide: bias + program through depth-resolved hysteresis ---
        let gain = self.makeup / N_LAYERS as f32;
        let rng = &mut self.noise_rng;
        let mag = self.oxide.record(&field, self.barkhausen_level, gain, &mut || rng.bipolar());
        [self.play(&mag[0], 0), self.play(&mag[1], 1)]
    }

    /// The record side: program in, the biased field at the head out, at
    /// the oversampled rate.
    #[inline]
    fn record_field(&mut self, x: f32, ch: usize, bias_sub: &[f32; OS]) -> [f32; OS] {
        // --- Record side: exact 120 us emphasis, then the alignment trims ---
        let shelved = self.record_eq[ch].process(x);
        let emphasized = shelved
            + self.trim_gains.0 * self.trim_low[ch].process(shelved)
            + self.trim_gains.1 * self.trim_high[ch].process(shelved);

        // --- Upsample 8x (polyphase half-band allpass cascade) ---
        let (a, b) = self.up1[ch].up(emphasized);
        let (c, d) = self.up2[ch].up(a);
        let (e, f) = self.up2[ch].up(b);
        let mut sub = [0.0f32; OS];
        for (i, s) in [c, d, e, f].into_iter().enumerate() {
            let (p, q) = self.up3[ch].up(s);
            sub[2 * i] = p;
            sub[2 * i + 1] = q;
        }
        for (s, bias) in sub.iter_mut().zip(bias_sub) {
            *s = *s * self.field_scale + bias;
        }
        sub
    }

    /// The playback side: the layers' summed flux in, the deck's output.
    #[inline]
    fn play(&mut self, mag: &[f32; OS], ch: usize) -> f32 {
        // --- Decimate back to base rate (bias vanishes in the cascade) ---
        let d4 = [
            self.down3[ch].down(mag[0], mag[1]),
            self.down3[ch].down(mag[2], mag[3]),
            self.down3[ch].down(mag[4], mag[5]),
            self.down3[ch].down(mag[6], mag[7]),
        ];
        let d2 = [
            self.down2[ch].down(d4[0], d4[1]),
            self.down2[ch].down(d4[2], d4[3]),
        ];
        let recorded = self.down1[ch].down(d2[0], d2[1]);

        // The finiteness net in `process` restores the magnetic path, but it
        // runs AFTER this sample has already been laid down on the reel —
        // and it does not reach the print-through wind. A non-finite
        // `recorded` therefore came back as `echo` 1.35 s later, poisoned
        // `print_lp`'s state permanently (a one-pole never leaves NaN), and
        // from then on every sample tripped the net: the deck went silent
        // for the life of the process. Screen it where the magnetic path
        // ends, before anything stores it.
        let recorded = if recorded.is_finite() { recorded } else { 0.0 };

        // --- The reel: print-through from adjacent winds, then dropouts ---
        let echo = self.print_buffer[ch][self.print_index];
        self.print_buffer[ch][self.print_index] = recorded;
        if ch == 1 {
            self.print_index = (self.print_index + 1) % self.print_buffer[0].len();
        }
        let with_echo = recorded + self.print_lp[ch].process(echo) * self.print_level;
        let tape_signal = with_echo * self.dropout_env;

        // --- Playback head: gap flux averaging, bump; playback amp: EQ, DC ---
        // The head and preamp add their own noise after the tape: it is
        // there whether or not the tape is touching the head.
        let gapped = self.gap_average(ch, tape_signal) + self.head_rng.bipolar() * HEAD_NOISE;
        let bumped = self.head_bump[ch].process(gapped);
        let de_emphasized = self.playback_eq[ch].process(bumped);
        self.dc_block[ch].process(de_emphasized)
    }

    /// Fractional-length boxcar over the gap transit (see `Tape::new`).
    #[inline]
    fn gap_average(&mut self, ch: usize, x: f32) -> f32 {
        let taps = self.gap_taps;
        let hist = &mut self.gap_hist[ch];
        // x[n], plus the whole taps behind it, plus the fractional one
        let mut acc = x;
        for h in hist.iter().take(taps - 1) {
            acc += *h;
        }
        acc += self.gap_frac * hist[taps - 1];
        for k in (1..taps).rev() {
            hist[k] = hist[k - 1];
        }
        hist[0] = x;
        acc * self.gap_norm
    }

    fn reset_channel(&mut self, ch: usize) {
        self.oxide.erase(ch);
        self.up1[ch] = Halfband::new();
        self.up2[ch] = Halfband::new();
        self.up3[ch] = Halfband::new();
        self.down1[ch] = Halfband::new();
        self.down2[ch] = Halfband::new();
        self.down3[ch] = Halfband::new();
        self.gap_hist[ch] = [0.0; GAP_MAX_TAPS];
        self.head_bump[ch] = {
            let mut f = PeakingFilter::new();
            f.set_peaking(self.sample_rate, 60.0, 1.2, 2.5 * self.drive.sqrt());
            f
        };
        let record_shelf = Shelf::high_boost(self.sample_rate, 1326.0, 8000.0);
        self.record_eq[ch] = record_shelf;
        self.playback_eq[ch] = record_shelf.inverse();
        self.trim_low[ch] = OnePoleHighPass::new(self.sample_rate, TRIM_LOW_HZ);
        self.trim_high[ch] = OnePoleHighPass::new(self.sample_rate, TRIM_HIGH_HZ);
        self.dc_block[ch] = OnePoleHighPass::new(self.sample_rate, 10.0);
        // The print-through lowpass is part of this channel's retained
        // state too: leaving it out let one bad sample survive the flush.
        self.print_lp[ch] = OnePole::new(self.sample_rate, 2500.0);
    }
}

/// How hard the program drives the oxide at a setting of the drive knob.
fn field_scale(drive: f32) -> f32 {
    0.05 + 0.5 * drive
}

/// Makeup gain times field scale, at even steps of the drive knob from 0 to 1:
/// what `calibrate_makeup` measures at 48 kHz (`the_makeup_is_the_alignment`).
/// The oxide is nearly linear for a small tone, so it is nearly constant, and
/// straight lines between these points are within 0.002 dB.
const ALIGNMENT: [f32; 33] = [
    0.569507, 0.571586, 0.572932, 0.573855, 0.574517, 0.575000, 0.575360, 0.575627,
    0.575823, 0.575962, 0.576055, 0.576109, 0.576129, 0.576119, 0.576083, 0.576024,
    0.575943, 0.575843, 0.575726, 0.575591, 0.575442, 0.575277, 0.575099, 0.574909,
    0.574706, 0.574491, 0.574266, 0.574031, 0.573786, 0.573532, 0.573270, 0.573000,
    0.572722,
];

/// The makeup gain that brings the alignment tone back to unity at `drive`.
fn makeup(drive: f32) -> f32 {
    let x = drive * (ALIGNMENT.len() - 1) as f32;
    let i = (x as usize).min(ALIGNMENT.len() - 2);
    let (a, b) = (ALIGNMENT[i], ALIGNMENT[i + 1]);
    (a + (b - a) * (x - i as f32)) / field_scale(drive)
}

/// Record a 1 kHz alignment tone through the full biased multi-layer
/// magnetic path and return the makeup gain that brings it back to unity.
#[cfg(test)]
fn calibrate_makeup(field_scale: f32, sample_rate: f32) -> f32 {
    let os_rate = sample_rate * OS as f32;
    let mut ja = [JilesAtherton::new(); N_LAYERS];

    let period = (os_rate / 1000.0) as usize;
    let total = period * 6;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let mut count = 0usize;
    for n in 0..total {
        let bias = BIAS_AMP * (2.0 * PI * (n % OS) as f32 / OS as f32).sin();
        let phase = 2.0 * PI * (n % period) as f32 / period as f32;
        let h_surface = 0.1 * phase.sin() * field_scale + bias;
        let mut acc = 0.0;
        for l in 0..N_LAYERS {
            let depth_factor = 1.0 / (1.0 + LAYER_DEPTH_UM[l] / FIELD_DEPTH_UM);
            acc += ja[l].step(h_surface * depth_factor);
        }
        acc /= N_LAYERS as f32;
        if n >= total - 2 * period {
            re += (acc * phase.sin()) as f64;
            im += (acc * phase.cos()) as f64;
            count += 1;
        }
    }
    let amp = 2.0 * ((re * re + im * im).sqrt() as f32) / count as f32;
    (0.1 / amp.max(1e-5)).min(60.0)
}

/// Solve the deck's two record-EQ trimmer gains so the fresh-tape system
/// response measures flat against the 1 kHz reference at 5 and 13 kHz.
/// Pure analysis of the layer geometry (complex frequency responses), run
/// once at construction — the digital equivalent of a two-pot alignment.
fn align_record_trim() -> (f32, f32) {
    // Just enough complex arithmetic for frequency responses
    #[derive(Clone, Copy)]
    struct C(f32, f32);
    impl C {
        fn mul(self, o: C) -> C {
            C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
        }
        fn div(self, o: C) -> C {
            let d = o.0 * o.0 + o.1 * o.1;
            C(
                (self.0 * o.0 + self.1 * o.1) / d,
                (self.1 * o.0 - self.0 * o.1) / d,
            )
        }
        fn add(self, o: C) -> C {
            C(self.0 + o.0, self.1 + o.1)
        }
        fn scale(self, s: f32) -> C {
            C(self.0 * s, self.1 * s)
        }
        fn norm(self) -> f32 {
            (self.0 * self.0 + self.1 * self.1).sqrt()
        }
    }
    let one = C(1.0, 0.0);

    // Fresh-tape layer sum: each layer is two cascaded Wallace poles
    let layers = |f: f32| -> C {
        let mut sum = C(0.0, 0.0);
        for l in 0..N_LAYERS {
            let d = SPACING_NEW_UM + LAYER_DEPTH_UM[l];
            let f0 = TAPE_SPEED_UM_S / (2.0 * PI * d);
            let pole = C(1.0, f / f0);
            sum = sum.add(one.div(pole.mul(pole)));
        }
        sum.scale(1.0 / N_LAYERS as f32)
    };
    // One-pole high-pass trimmer response
    let hp = |f: f32, pivot: f32| -> C {
        let r = f / pivot;
        C(0.0, r).div(C(1.0, r))
    };
    // Solve |1 + g h| = t for the smallest non-negative g
    let solve_gain = |t: f32, h: C| -> f32 {
        let (a, b) = (h.0 * h.0 + h.1 * h.1, h.0);
        let disc = b * b - a * (1.0 - t * t);
        if disc <= 0.0 {
            return 0.0;
        }
        ((disc.sqrt() - b) / a).max(0.0)
    };

    let (fa, fb) = (5000.0, 13000.0);
    let (mut g_low, mut g_high) = (0.0f32, 0.0f32);
    for _ in 0..40 {
        let system = |gl: f32, gh: f32, f: f32| {
            one.add(hp(f, TRIM_LOW_HZ).scale(gl))
                .mul(one.add(hp(f, TRIM_HIGH_HZ).scale(gh)))
                .mul(layers(f))
                .norm()
        };
        let reference = system(g_low, g_high, 1000.0);
        let needed = reference
            / one
                .add(hp(fa, TRIM_HIGH_HZ).scale(g_high))
                .mul(layers(fa))
                .norm();
        g_low = solve_gain(needed, hp(fa, TRIM_LOW_HZ));

        let reference = system(g_low, g_high, 1000.0);
        let needed = reference
            / one
                .add(hp(fb, TRIM_LOW_HZ).scale(g_low))
                .mul(layers(fb))
                .norm();
        g_high = solve_gain(needed, hp(fb, TRIM_HIGH_HZ));
    }
    (g_low.clamp(0.0, 6.0), g_high.clamp(0.0, 10.0))
}

/// First-order shelving filter with an EXACT inverse: one zero, one pole,
/// each placed by its own bilinear map so the corner frequencies land
/// precisely. `high_boost(fz, fp)` boosts highs by fp/fz; `inverse()` swaps
/// pole and zero, so the pair cancels to numerical precision.
#[derive(Clone, Copy)]
struct Shelf {
    b0: f32,
    b1: f32,
    a1: f32,
    x1: f32,
    y1: f32,
}

impl Shelf {
    fn high_boost(sample_rate: f32, f_zero: f32, f_pole: f32) -> Self {
        let z0 = bilinear_root(sample_rate, f_zero);
        let p0 = bilinear_root(sample_rate, f_pole);
        let g = (1.0 - p0) / (1.0 - z0); // unity gain at DC
        Self {
            b0: g,
            b1: -g * z0,
            a1: -p0,
            x1: 0.0,
            y1: 0.0,
        }
    }

    fn inverse(&self) -> Self {
        Self {
            b0: 1.0 / self.b0,
            b1: self.a1 / self.b0,
            a1: self.b1 / self.b0,
            x1: 0.0,
            y1: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Real-axis z-plane root for a first-order factor at `freq`, prewarped.
///
/// The corner is pinned under Nyquist first. `tan` runs to infinity at
/// Nyquist and comes back NEGATIVE beyond it, which puts the root outside
/// the unit circle — the record shelf's 8 kHz pole becomes an oscillator
/// at every host rate below 16 kHz (measured: the tape stage reached
/// 3e5 within a second at 8 kHz, from a half-scale sine). The host picks
/// the rate, so a corner written in Hz cannot be trusted to sit in band.
/// Record and playback shelves are clamped identically, so they still
/// cancel exactly.
fn bilinear_root(sample_rate: f32, freq: f32) -> f32 {
    let freq = freq.clamp(0.0, 0.45 * sample_rate);
    let t = (PI * freq / sample_rate).tan();
    (1.0 - t) / (1.0 + t)
}

// ---------------------------------------------------------------------------
// Jiles-Atherton hysteresis
// ---------------------------------------------------------------------------

/// (One cell, for the tests: the tape itself runs six at once,
/// the same arithmetic, in oxide.rs.)
/// Jiles-Atherton magnetic hysteresis, normalized to saturation
/// magnetization Ms = 1. Parameters follow published tape-oxide fits
/// (Chowdhury 2019, scaled by Ms): `a` domain density, `k` coercivity,
/// `c` reversibility, `alpha` mean-field coupling.
///
/// Quasi-static form: dM/dH depends only on the field path, not on time,
/// which is physically exact for audio-rate (and bias-rate) fields.
/// One RK2 step per oversampled sub-sample.
#[cfg(test)]
#[derive(Clone, Copy)]
struct JilesAtherton {
    m: f32,
    h_prev: f32,
    a: f32,
    k: f32,
    c: f32,
    alpha: f32,
}

#[cfg(test)]
impl JilesAtherton {
    fn new() -> Self {
        Self {
            m: 0.0,
            h_prev: 0.0,
            a: crate::oxide::A,
            k: crate::oxide::K,
            c: crate::oxide::C,
            alpha: crate::oxide::ALPHA,
        }
    }

    #[inline]
    fn dm_dh(&self, m: f32, h: f32, delta: f32) -> f32 {
        let he = h + self.alpha * m;
        let x = he / self.a;
        let (man, lang_deriv) = langevin_pair(x);
        let dman_dh = lang_deriv / self.a;
        let dm = man - m;
        // The irreversible term only acts when the field pushes the
        // magnetization toward the anhysteretic curve; the guard removes the
        // non-physical negative-susceptibility branch
        let irreversible = if dm * delta > 0.0 {
            let denom = (1.0 - self.c) * delta * self.k - self.alpha * dm;
            if denom.abs() < 1e-9 {
                0.0
            } else {
                (1.0 - self.c) * dm / denom
            }
        } else {
            0.0
        };
        irreversible + self.c * dman_dh
    }

    #[inline]
    fn step(&mut self, h: f32) -> f32 {
        let dh = h - self.h_prev;
        if dh.abs() < 1e-9 {
            self.h_prev = h;
            return self.m;
        }
        let delta = dh.signum();
        let k1 = self.dm_dh(self.m, self.h_prev, delta);
        let k2 = self.dm_dh(self.m + 0.5 * dh * k1, self.h_prev + 0.5 * dh, delta);
        self.m = (self.m + dh * k2).clamp(-1.2, 1.2);
        self.h_prev = h;
        self.m
    }
}

/// Langevin function L(x) = coth(x) - 1/x and its derivative, computed
/// together. L is the anhysteretic magnetization curve of the oxide
/// particles, so it must be smooth: any step in it is a step in the
/// magnetization every time the field crosses that point.
///
/// Below |x| = 0.8 the Taylor series (to x^9, error < 3e-6) avoids the
/// coth - 1/x cancellation. Above it coth comes exactly from one
/// exponential, e = exp(-2|x|): coth = (1 + e) / (1 - e) and
/// csch^2 = 4e / (1 - e)^2, with no cancellation left to fear. This used
/// to hand over at |x| = 0.6 to a rational tanh whose 1% error the
/// subtraction magnified: L stepped from 0.1953 to 0.1755 and its slope
/// by a quarter at the join, a kink the tape laid down as a tick on loud
/// program (Ember's chords, 21 dB under the music).
#[cfg(test)]
fn langevin_pair(x: f32) -> (f32, f32) {
    let ax = x.abs();
    if ax < 0.8 {
        let x2 = x * x;
        (
            x * (1.0 / 3.0
                + x2 * (-1.0 / 45.0
                    + x2 * (2.0 / 945.0 + x2 * (-1.0 / 4725.0 + x2 * (2.0 / 93555.0))))),
            1.0 / 3.0
                + x2 * (-1.0 / 15.0
                    + x2 * (2.0 / 189.0 + x2 * (-1.0 / 675.0 + x2 * (2.0 / 10395.0)))),
        )
    } else {
        let [e] = crate::lanes::exp([-2.0 * ax]);
        let one_minus = 1.0 - e;
        let coth = (1.0 + e) / one_minus;
        let inv_x = 1.0 / ax;
        let l = coth - inv_x;
        // L'(x) = 1/x^2 - csch^2(x)
        let lp = inv_x * inv_x - 4.0 * e / (one_minus * one_minus);
        (l.copysign(x), lp.max(0.0))
    }
}

// ---------------------------------------------------------------------------
// Stick-slip scrape-flutter oscillator
// ---------------------------------------------------------------------------

/// Tape squeal is a friction relaxation oscillation: the tape element at the
/// head sticks and slips against a friction force that falls with sliding
/// speed (Stribeck curve), pumping energy into the tape's longitudinal
/// resonance (~3.4 kHz for cassette). This models exactly that: a resonator
/// with velocity-dependent friction whose negative damping self-excites and
/// whose nonlinearity limits the amplitude. Output is the position error of
/// the tape at the head, in normalized units.
struct ScrapeOscillator {
    u: f32, // displacement (normalized so u and w share a scale)
    w: f32, // velocity, normalized to tape speed
    dt: f32,
    w0: f32,
    friction_at_rest: f32,
    rng: Rng,
}

const SCRAPE_HZ: f32 = 3400.0;
const MU_DELTA: f32 = 0.3; // static-over-kinetic friction excess
const STRIBECK_V: f32 = 0.35; // friction decay speed, in tape speeds
const SCRAPE_FORCE: f32 = 12500.0;
const SCRAPE_DAMPING: f32 = 400.0;

impl ScrapeOscillator {
    fn new(sample_rate: f32) -> Self {
        Self {
            u: 0.0,
            w: 0.0,
            dt: 1.0 / sample_rate,
            w0: 2.0 * PI * SCRAPE_HZ,
            friction_at_rest: MU_DELTA * (-1.0 / STRIBECK_V).exp(),
            rng: Rng::new(0x5C4A_9E17),
        }
    }

    fn next(&mut self) -> f32 {
        // Sliding speed of tape over head, normalized (1 = nominal)
        let v_rel = (1.0 + self.w).max(0.0);
        let friction = MU_DELTA * (-v_rel / STRIBECK_V).exp() - self.friction_at_rest;
        let seed = self.rng.bipolar() * 1e-3;
        // Semi-implicit Euler in normalized coordinates (u' = w0*w,
        // w' = -w0*u - ...): stable for a ~3.4 kHz resonance at audio rates
        self.w += self.dt * (-self.w0 * self.u - SCRAPE_FORCE * friction - SCRAPE_DAMPING * self.w)
            + seed;
        self.w = self.w.clamp(-0.9, 0.9);
        self.u = (self.u + self.dt * self.w0 * self.w).clamp(-3.0, 3.0);
        self.u
    }
}

// ---------------------------------------------------------------------------
// Polyphase half-band resampler (allpass cascade)
// ---------------------------------------------------------------------------

/// Classic elliptic half-band built from two allpass branches, two
/// first-order (in the branch domain) sections each: ~69 dB stopband.
/// The same structure serves as a 2x interpolator (`up`) and a 2x
/// decimator (`down`).
#[derive(Clone, Copy)]
pub(crate) struct Halfband {
    a: [AllpassSection; 2],
    b: [AllpassSection; 2],
}

#[derive(Clone, Copy, Default)]
struct AllpassSection {
    c: f32,
    x1: f32,
    y1: f32,
}

impl AllpassSection {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.c * (x - self.y1) + self.x1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

impl Halfband {
    pub(crate) fn new() -> Self {
        let mk = |c: f32| AllpassSection {
            c,
            x1: 0.0,
            y1: 0.0,
        };
        Self {
            a: [mk(0.079_866_43), mk(0.545_353_65)],
            b: [mk(0.283_829_34), mk(0.834_411_89)],
        }
    }

    /// One low-rate sample in, two high-rate samples out.
    /// H(z) = (A(z^2) + z^-1 B(z^2)) / 2: even outputs from the direct
    /// branch, odd outputs from the delayed branch.
    #[inline]
    pub(crate) fn up(&mut self, x: f32) -> (f32, f32) {
        let mut p = x;
        for s in &mut self.a {
            p = s.process(p);
        }
        let mut q = x;
        for s in &mut self.b {
            q = s.process(q);
        }
        (p, q)
    }

    /// Two high-rate samples in (x0 earlier, x1 later), one low-rate sample
    /// out. The z^-1 on the B branch means it takes the earlier sample.
    #[inline]
    pub(crate) fn down(&mut self, x0: f32, x1: f32) -> f32 {
        let mut p = x1;
        for s in &mut self.a {
            p = s.process(p);
        }
        let mut q = x0;
        for s in &mut self.b {
            q = s.process(q);
        }
        0.5 * (p + q)
    }

    /// Settle every section on a steady input `v` (the decimator then
    /// puts out `v` at once).
    pub(crate) fn prime(&mut self, v: f32) {
        for s in self.a.iter_mut().chain(self.b.iter_mut()) {
            s.x1 = v;
            s.y1 = v;
        }
    }
}

// ---------------------------------------------------------------------------
// Small shared pieces
// ---------------------------------------------------------------------------

fn one_pole_alpha(sample_rate: f32, cutoff: f32) -> f32 {
    (1.0 - (-2.0 * PI * cutoff / sample_rate).exp()).min(1.0)
}

fn read_fractional(buffer: &[f32], write: usize, delay: f32, size: usize) -> f32 {
    // The newest sample sits at write-1. Interpolate at the true fractional
    // position (frac of the position, not of the delay — using delay.fract()
    // mirrors the sub-sample offset and clicks at every integer crossing).
    let pos = write as f32 - 1.0 - delay + 2.0 * size as f32;
    let read = pos as usize % size;
    let frac = pos.fract();
    cubic_interpolate(
        &[
            buffer[(read + size - 1) % size],
            buffer[read],
            buffer[(read + 1) % size],
            buffer[(read + 2) % size],
        ],
        frac,
    )
}

fn cubic_interpolate(y: &[f32; 4], mu: f32) -> f32 {
    let mu2 = mu * mu;
    let a0 = y[3] - y[2] - y[0] + y[1];
    let a1 = y[0] - y[1] - a0;
    let a2 = y[2] - y[0];
    let a3 = y[1];
    a0 * mu * mu2 + a1 * mu2 + a2 * mu + a3
}

/// White noise through two cascaded one-pole lowpasses, normalized to roughly
/// +-1: the slow 1/f-ish component of transport speed error.
struct SmoothedNoise {
    stage1: f32,
    stage2: f32,
    alpha: f32,
    gain: f32,
    rng: Rng,
}

impl SmoothedNoise {
    fn new(sample_rate: f32, cutoff: f32) -> Self {
        let alpha = 1.0 - (-2.0 * PI * cutoff / sample_rate).exp();
        Self {
            stage1: 0.0,
            stage2: 0.0,
            alpha,
            gain: 1.0 / (0.577 * (alpha / 2.0).sqrt().max(1e-6)),
            rng: Rng::new((cutoff * 1000.0) as u32),
        }
    }

    fn next(&mut self) -> f32 {
        let white = self.rng.bipolar();
        self.stage1 += self.alpha * (white - self.stage1);
        self.stage2 += self.alpha * (self.stage1 - self.stage2);
        (self.stage2 * self.gain).clamp(-1.0, 1.0)
    }
}

#[derive(Clone, Copy)]
struct OnePole {
    state: f32,
    alpha: f32,
}

impl OnePole {
    fn new(sample_rate: f32, cutoff: f32) -> Self {
        Self {
            state: 0.0,
            alpha: one_pole_alpha(sample_rate, cutoff),
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        self.state += self.alpha * (input - self.state);
        self.state
    }
}

#[derive(Clone, Copy)]
struct OnePoleHighPass {
    prev_input: f32,
    prev_output: f32,
    alpha: f32,
}

impl OnePoleHighPass {
    fn new(sample_rate: f32, cutoff: f32) -> Self {
        let rc = 1.0 / (2.0 * PI * cutoff);
        let dt = 1.0 / sample_rate;
        Self {
            prev_input: 0.0,
            prev_output: 0.0,
            alpha: rc / (rc + dt),
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let output = self.alpha * (self.prev_output + input - self.prev_input);
        self.prev_input = input;
        self.prev_output = output;
        output
    }
}

/// RBJ peaking EQ biquad, used for the playback-head bump.
#[derive(Clone, Copy)]
struct PeakingFilter {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
    double: bool,
    wide: [f64; 2],
}

impl PeakingFilter {
    fn new() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
            double: false,
            wide: [0.0; 2],
        }
    }

    fn set_peaking(&mut self, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        let amp = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha / amp;
        self.b0 = (1.0 + alpha * amp) / a0;
        self.b1 = (-2.0 * w0.cos()) / a0;
        self.b2 = (1.0 - alpha * amp) / a0;
        self.a1 = (-2.0 * w0.cos()) / a0;
        self.a2 = (1.0 - alpha / amp) / a0;
    }

    fn process(&mut self, input: f32) -> f32 {
        if self.double {
            let [y1, y2] = self.wide;
            let y = self.b0 as f64 * input as f64 + self.b1 as f64 * self.x1 as f64 + self.b2 as f64 * self.x2 as f64
                - self.a1 as f64 * y1
                - self.a2 as f64 * y2;
            self.wide = [y, y1];
            self.x2 = self.x1;
            self.x1 = input;
            return y as f32;
        }
        let output = self.b0 * input + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = input;
        self.y2 = self.y1;
        self.y1 = output;
        output
    }
}

// ---------------------------------------------------------------------------
// Tests: every physical claim above gets measured
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48000.0;

    /// The makeup table is what the alignment tone measures, at its points and
    /// between them, at every usual sample rate.
    #[test]
    fn the_makeup_is_the_alignment() {
        for rate in [44_100.0, FS, 96_000.0] {
            for n in 0..=64 {
                let drive = n as f32 / 64.0;
                let tone = calibrate_makeup(field_scale(drive), rate);
                let db = 20.0 * (makeup(drive) / tone).log10();
                assert!(
                    db.abs() < 0.01,
                    "drive {drive} at {rate} Hz is {db} dB off: ALIGNMENT should be {:.6} there",
                    tone * field_scale(drive)
                );
            }
        }
    }

    /// The anhysteretic curve is exact and seamless: it matches coth - 1/x
    /// everywhere and has no step anywhere, including at the branch join.
    #[test]
    fn the_langevin_curve_is_exact_and_seamless() {
        let exact = |x: f64| 1.0 / x.tanh() - 1.0 / x;
        let dexact = |x: f64| 1.0 / (x * x) - 1.0 / (x.sinh() * x.sinh());
        let mut prev = langevin_pair(0.0005).0;
        for i in 2..20000 {
            let x = i as f32 * 0.0005;
            let (l, lp) = langevin_pair(x);
            assert!((l as f64 - exact(x as f64)).abs() < 2e-5, "L({x}) = {l}");
            assert!(
                (lp as f64 - dexact(x as f64)).abs() < 2e-4,
                "L'({x}) = {lp}"
            );
            assert!(
                (langevin_pair(-x).0 + l).abs() < 1e-7,
                "L must be odd at {x}"
            );
            // one 0.0005 step of a curve whose slope is at most 1/3
            assert!((l - prev).abs() < 0.0005 / 3.0 + 1e-6, "L stepped at {x}");
            prev = l;
        }
    }

    fn sine(n: usize, freq: f32) -> impl Iterator<Item = f32> {
        (0..n).map(move |i| (2.0 * PI * freq * i as f32 / FS).sin() * 0.5)
    }

    /// Project a signal onto harmonics 1..=n_harm of f0 and return
    /// (fundamental rms, harmonic-distortion rms, residual noise rms).
    fn harmonic_split(signal: &[f32], f0: f32, n_harm: usize) -> (f32, f32, f32) {
        let n = signal.len();
        let mut residual: Vec<f32> = signal.to_vec();
        let mut fundamental_rms = 0.0f32;
        let mut harmonic_power = 0.0f64;
        for k in 1..=n_harm {
            let wk = 2.0 * PI * f0 * k as f32 / FS;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &x) in signal.iter().enumerate() {
                let ph = wk * i as f32;
                re += (x * ph.sin()) as f64;
                im += (x * ph.cos()) as f64;
            }
            let (a, b) = ((2.0 * re / n as f64) as f32, (2.0 * im / n as f64) as f32);
            for (i, r) in residual.iter_mut().enumerate() {
                let ph = wk * i as f32;
                *r -= a * ph.sin() + b * ph.cos();
            }
            if k == 1 {
                fundamental_rms = ((a * a + b * b) / 2.0).sqrt();
            } else {
                harmonic_power += ((a * a + b * b) / 2.0) as f64;
            }
        }
        let res_rms =
            (residual.iter().map(|x| (x * x) as f64).sum::<f64>() / n as f64).sqrt() as f32;
        (fundamental_rms, harmonic_power.sqrt() as f32, res_rms)
    }

    fn rms(signal: &[f32]) -> f32 {
        (signal.iter().map(|x| (x * x) as f64).sum::<f64>() / signal.len() as f64).sqrt() as f32
    }

    /// Correlate `signal` against a sine at `freq` (rate `fs`) and return
    /// the component's amplitude.
    fn tone_amplitude(signal: &[f32], freq: f32, fs: f32) -> f32 {
        let w = 2.0 * PI * freq / fs;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &x) in signal.iter().enumerate() {
            re += (x * (w * i as f32).sin()) as f64;
            im += (x * (w * i as f32).cos()) as f64;
        }
        let n = signal.len() as f64;
        (2.0 * (re * re + im * im).sqrt() / n) as f32
    }

    /// Regression: the finiteness net in `process` flushed the magnetic
    /// path but not the reel. One non-finite sample was laid down on the
    /// print-through wind, came back as `echo` PRINT_DELAY_S later, poisoned
    /// `print_lp`'s state for good, and from then on every single sample
    /// tripped the net — the deck went permanently silent 1.35 s after the
    /// fault. Measured before the fix: 1.59 s and counting of hard zero at
    /// the end of a 3 s run.
    #[test]
    fn one_nan_does_not_silence_the_deck_a_wind_later() {
        for (drive, age) in [(0.5f32, 0.0f32), (0.5, 0.9)] {
            let mut tape = Tape::new(FS);
            tape.set_drive(drive);
            tape.set_age(age);
            tape.process(f32::NAN, f32::NAN);
            tape.process(f32::INFINITY, -f32::INFINITY);
            // Well past PRINT_DELAY_S, where the poisoned wind comes back
            let total = (PRINT_DELAY_S * FS) as usize + FS as usize;
            let mut energy = 0.0f64;
            let mut longest_silence = 0usize;
            let mut run = 0usize;
            for (i, x) in sine(total, 220.0).enumerate() {
                let (l, r) = tape.process(x, x);
                assert!(l.is_finite() && r.is_finite(), "non-finite at {i}");
                if l == 0.0 {
                    run += 1;
                    longest_silence = longest_silence.max(run);
                } else {
                    run = 0;
                }
                if i > total / 2 {
                    energy += (l * l) as f64;
                }
            }
            assert!(
                longest_silence < (0.05 * FS) as usize,
                "deck went silent for {} samples (drive={drive} age={age})",
                longest_silence
            );
            assert!(
                energy > 1.0,
                "deck should still be recording (drive={drive} age={age}): {energy}"
            );
        }
    }

    /// Regression: gap loss is a boxcar over the gap TRANSIT, and the
    /// transit is 1.2 samples at 48 kHz but 2.4 at 96 kHz and 4.8 at
    /// 192 kHz. The two-tap form clamped its window to 2 samples, so above
    /// ~79 kHz the deck integrated over less of the gap than the physics
    /// says and kept a top end it should already have lost. Measured at
    /// 96 kHz before the fix: 13 kHz sat at +0.14 dB against the 1 kHz
    /// reference where 48 kHz had it at -1.89; after, -0.77.
    ///
    /// The window must also still be EXACTLY the old two-tap average at
    /// 44.1 and 48 kHz, where it was already correct — this generalization
    /// is not allowed to revoice the deck at the rates people use.
    #[test]
    fn gap_loss_tracks_the_transit_at_every_rate() {
        // The window the model intends, straight from the head geometry
        let window = |sr: f32| (GAP_UM / TAPE_SPEED_UM_S) * sr;
        for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 192000.0] {
            let tape = Tape::new(sr);
            let realized = tape.gap_taps as f32 + tape.gap_frac;
            assert!(
                (realized - window(sr)).abs() < 1e-4,
                "at {sr} Hz the gap window is {realized} samples, physics says {}",
                window(sr)
            );
            assert!((tape.gap_norm - 1.0 / realized).abs() < 1e-6);
        }
        // ...and at the rates it already handled, it is still literally the
        // two-tap fractional average it always was
        for sr in [44100.0f32, 48000.0] {
            assert_eq!(
                Tape::new(sr).gap_taps,
                1,
                "{sr} Hz must stay a two-tap average"
            );
        }
    }

    /// The deck claims +-2.5 dB across the band (see
    /// `frequency_response_meets_cassette_spec`, which measures 48 kHz).
    /// It has to hold that claim at EVERY rate a host might hand it, or the
    /// model is quietly a different deck at 96 kHz. This pins the spread so
    /// it cannot silently widen. Measured after the oxide curve was made
    /// exact: the worst point is +2.0 dB at 8 kHz (44.1 kHz), and 13 kHz
    /// spreads 1 dB across rates. The old +2.8 dB presence bump at 5 kHz
    /// came from the rational-tanh kink in the curve, and it went with it.
    #[test]
    fn the_deck_holds_its_spec_at_every_sample_rate() {
        for sr in [44100.0f32, 48000.0, 88200.0, 96000.0] {
            let gain_at = |freq: f32| {
                let mut tape = Tape::new(sr);
                tape.set_drive(0.3);
                let n = sr as usize;
                let mut out = Vec::with_capacity(n / 2);
                for i in 0..n {
                    let x = (2.0 * PI * freq * i as f32 / sr).sin() * 0.5 * 0.06;
                    let (l, _) = tape.process(x, x);
                    if i >= n / 2 {
                        out.push(l);
                    }
                }
                tone_amplitude(&out, freq, sr) / 0.03
            };
            let reference = gain_at(1000.0);
            for freq in [200.0, 500.0, 2000.0, 5000.0, 8000.0, 11000.0, 13000.0] {
                let db = 20.0 * (gain_at(freq) / reference).log10();
                assert!(
                    db.abs() < 2.5,
                    "at {sr} Hz, {freq} Hz is {db:+.2} dB against the 1 kHz reference"
                );
            }
        }
    }

    #[test]
    fn halfband_decimator_passes_band_and_rejects_aliases() {
        // 96 kHz -> 48 kHz. A 5 kHz tone must survive at unity; a 30 kHz
        // tone would alias to 18 kHz and must be crushed.
        let run = |freq: f32| {
            let mut hb = Halfband::new();
            let n = 16384;
            let mut out = Vec::with_capacity(n / 2);
            for i in 0..n / 2 {
                let x0 = (2.0 * PI * freq * (2 * i) as f32 / 96000.0).sin();
                let x1 = (2.0 * PI * freq * (2 * i + 1) as f32 / 96000.0).sin();
                out.push(hb.down(x0, x1));
            }
            out
        };
        let pass = tone_amplitude(&run(5000.0)[512..], 5000.0, 48000.0);
        let alias = tone_amplitude(&run(30000.0)[512..], 18000.0, 48000.0);
        assert!((0.9..1.1).contains(&pass), "passband gain {}", pass);
        assert!(alias < 0.01, "alias must be rejected, leaked {}", alias);
    }

    #[test]
    fn halfband_interpolator_rejects_images() {
        // 48 kHz -> 96 kHz. A 1 kHz tone must survive; its image at 47 kHz
        // must be crushed.
        let mut hb = Halfband::new();
        let n = 16384;
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let x = (2.0 * PI * 1000.0 * i as f32 / 48000.0).sin();
            let (y0, y1) = hb.up(x);
            out.push(y0);
            out.push(y1);
        }
        let pass = tone_amplitude(&out[1024..], 1000.0, 96000.0);
        let image = tone_amplitude(&out[1024..], 47000.0, 96000.0);
        assert!((0.9..1.1).contains(&pass), "passband gain {}", pass);
        assert!(image < 0.01, "image must be rejected, leaked {}", image);
    }

    /// A deck that ran on unheard is where one that recorded the silence is.
    #[test]
    fn a_deck_runs_on_unheard() {
        let sr = 48000.0;
        let deck = || {
            let mut t = Tape::new(sr);
            t.set_wow(0.5);
            t.set_flutter(0.5);
            t.set_drive(0.3);
            t.set_age(0.7);
            t
        };
        let (mut heard, mut unheard, mut fresh) = (deck(), deck(), deck());
        for _ in 0..12 * 48000 {
            heard.process(0.0, 0.0);
            unheard.run_on();
        }
        let (mut off, mut wrong) = (0.0f32, 0.0f32);
        for n in 0..2 * 48000 {
            let x = 0.3 * (2.0 * PI * 440.0 * n as f32 / sr).sin();
            let (a, b, c) = (heard.process(x, x), unheard.process(x, x), fresh.process(x, x));
            if n > 4800 {
                off = off.max((a.0 - b.0).abs()).max((a.1 - b.1).abs());
                wrong = wrong.max((a.0 - c.0).abs());
            }
        }
        let speed = |t: &Tape| [t.wow_phase, t.flutter_phase, t.drift.stage2, t.jitter.stage2, t.scrape.u];
        assert_eq!(speed(&heard), speed(&unheard));
        let dropouts = |t: &Tape| [t.next_dropout, t.dropout_remaining, t.dropout_env];
        assert_eq!(dropouts(&heard), dropouts(&unheard));
        assert_eq!(heard.noise_rng.next_u32(), unheard.noise_rng.next_u32(), "the oxide's noise");
        assert_eq!(heard.head_rng.next_u32(), unheard.head_rng.next_u32(), "the head's noise");
        assert!(off < 1e-5, "{off} off a deck that recorded the silence");
        assert!(wrong > 1e-2, "a fresh deck is only {wrong} off");
    }

    /// Lab only: which part of the deck keeps the two apart?
    #[test]
    fn where_the_difference_comes_from() {
        let sr = 48000.0;
        for case in [
            "as it is", "spacing loss copied", "oxide copied", "bell copied", "dc and eq copied", "all copied",
            "bell flat", "bell in double", "both heard, one step", "both heard, one step, double",
        ] {
            let deck = || {
                let mut t = Tape::new(sr);
                t.set_wow(0.5);
                t.set_flutter(0.5);
                t.set_drive(0.3);
                t.set_age(0.7);
                if case == "bell flat" {
                    t.head_bump = [PeakingFilter::new(); 2];
                }
                for bell in &mut t.head_bump {
                    bell.double = case.ends_with("double");
                }
                t
            };
            let (mut a, mut b) = (deck(), deck());
            let both = case.starts_with("both");
            for _ in 0..12 * 48000 {
                a.process(0.0, 0.0);
                if both {
                    b.process(0.0, 0.0);
                } else {
                    b.run_on();
                }
            }
            let mut rest = 0.0f32;
            for _ in 0..24000 {
                let (x, y) = (a.process(0.0, 0.0), b.process(0.0, 0.0));
                rest = (x.0 - y.0).abs().max((x.1 - y.1).abs());
            }
            let all = case == "all copied";
            if all || case == "spacing loss copied" {
                b.oxide.alpha = a.oxide.alpha;
                b.wallace_stale = a.wallace_stale;
            }
            if all || case == "oxide copied" {
                b.oxide = a.oxide.clone();
                b.wallace_stale = a.wallace_stale;
            }
            if all || case == "bell copied" {
                b.head_bump = a.head_bump;
            }
            if all || case == "dc and eq copied" {
                b.dc_block = a.dc_block;
                b.playback_eq = a.playback_eq;
            }
            if all {
                (b.down1, b.down2, b.down3) = (a.down1, a.down2, a.down3);
                b.gap_hist = a.gap_hist;
                b.print_buffer = a.print_buffer.clone();
                b.print_index = a.print_index;
                b.print_lp = a.print_lp;
                b.crosstalk_lp = a.crosstalk_lp;
                b.prev_out = a.prev_out;
            }
            let mut apart = [0.0f32; 16];
            for n in 0..4 * 48000usize {
                let x = 0.3 * (2.0 * PI * 440.0 * n as f32 / sr).sin();
                let y = if both && n == 1000 { f32::from_bits(x.to_bits() + 1) } else { x };
                let (p, q) = (a.process(x, x), b.process(y, y));
                let slot = &mut apart[n / 12000];
                *slot = slot.max((p.0 - q.0).abs()).max((p.1 - q.1).abs());
            }
            let line: Vec<String> = apart.iter().map(|d| format!("{d:.1e}")).collect();
            println!("{case:30} rest {rest:.0e} | {}", line.join(" "));
        }
    }

    #[test]
    fn transparent_when_idle() {
        let mut tape = Tape::new(FS);
        for x in sine(4800, 440.0) {
            let (l, r) = tape.process(x, x);
            assert_eq!(l, x);
            assert_eq!(r, x);
        }
    }

    /// The head askew, and nothing else: the left channel comes out as it went
    /// in, the right one as loud and that much later, at every pitch.
    #[test]
    fn an_askew_head_makes_the_right_channel_late() {
        for us in [30.0f32, -100.0] {
            let mut tape = Tape::new(FS);
            tape.set_azimuth(us);
            for freq in [500.0f32, 5000.0, 14000.0] {
                let input: Vec<f32> = sine(9600, freq).collect();
                let out: Vec<(f32, f32)> = input.iter().map(|&x| tape.process(x, x)).collect();
                let centre = (CENTER_DELAY_S * FS).round() as usize;
                let (mut left_off, mut cos, mut sin) = (0.0f32, 0.0f64, 0.0f64);
                for n in 4800..9600 {
                    left_off = left_off.max((out[n].0 - input[n - centre]).abs());
                    // (the right channel against a sine that starts with the left)
                    let phase = 2.0 * std::f64::consts::PI * freq as f64 * (n - centre) as f64 / FS as f64;
                    sin += out[n].1 as f64 * phase.sin();
                    cos += out[n].1 as f64 * phase.cos();
                }
                // (in periods of the tone, and whole periods don't show)
                let late = -cos.atan2(sin) / (2.0 * std::f64::consts::PI);
                let off = late - us as f64 * 1e-6 * freq as f64;
                let off_us = (off - off.round()) / freq as f64 * 1e6;
                let level = 20.0 * (sin.hypot(cos) / 2400.0 / rms(&input[4800..]) as f64 / 2f64.sqrt()).log10();
                assert!(left_off < 1e-3, "{us} us, {freq} Hz: the left channel is off by {left_off}");
                assert!(off_us.abs() < 3.0, "{us} us, {freq} Hz: late by {off_us} us too much");
                assert!(level.abs() < 1.0, "{us} us, {freq} Hz: the right channel is {level} dB off");
            }
        }
    }

    /// Turning any tape knob up from zero, or back down, mid-program must
    /// not click: the idle wire, the delayed transport and the recorded
    /// path are crossfaded, and the oxide is pre-rolled before it is heard.
    #[test]
    fn engaging_and_leaving_the_deck_is_click_free() {
        for (drive, age, wow) in [
            (0.3, 0.0, 0.0),
            (0.0, 0.2, 0.0),
            (0.01, 0.0, 0.0),
            (0.0, 0.0, 0.3),
        ] {
            // In silence, engaging the oxide is inaudible
            let mut tape = Tape::new(FS);
            for _ in 0..4800 {
                tape.process(0.0, 0.0);
            }
            tape.set_drive(drive);
            tape.set_age(age);
            tape.set_wow(wow);
            let thump = (0..960)
                .map(|_| tape.process(0.0, 0.0).0.abs())
                .fold(0.0f32, f32::max);
            assert!(
                thump < 0.003,
                "engaging drive {drive} age {age}: thump {thump}"
            );

            // Under a sine, no step at either switch exceeds the sine's own
            let mut tape = Tape::new(FS);
            let (mut prev, mut steady, mut switched) = (0.0f32, 0.0f32, 0.0f32);
            for (n, x) in sine(24000, 220.0).enumerate() {
                if n == 12000 {
                    tape.set_drive(drive);
                    tape.set_age(age);
                    tape.set_wow(wow);
                }
                if n == 18000 {
                    tape.set_drive(0.0);
                    tape.set_age(0.0);
                    tape.set_wow(0.0);
                }
                let y = tape.process(x, x).0;
                let step = (y - prev).abs();
                prev = y;
                if (4000..11000).contains(&n) {
                    steady = steady.max(step);
                } else if (12000..13000).contains(&n) || (18000..19000).contains(&n) {
                    switched = switched.max(step);
                }
            }
            assert!(
                switched < 1.5 * steady,
                "drive {drive} age {age} wow {wow}: switching step {switched} vs sine step {steady}"
            );
        }
    }

    /// Switched on while playing, the deck pre-rolls a little each sample; set
    /// before the first sample, it is ready at once.
    #[test]
    fn the_preroll_is_spread_once_the_deck_is_in_use() {
        let total = (PREROLL_S * FS) as usize;
        let mut tape = Tape::new(FS);
        tape.set_drive(0.5);
        tape.process(0.0, 0.0);
        assert_eq!(tape.preroll_left, 0);

        let mut tape = Tape::new(FS);
        tape.process(0.0, 0.0);
        tape.set_drive(0.5);
        for n in 1..=total.div_ceil(PREROLL_STEP) {
            assert_eq!(tape.record_mix, 0.0);
            tape.process(0.0, 0.0);
            assert_eq!(tape.preroll_left, total.saturating_sub(n * PREROLL_STEP));
        }
        assert!(tape.record_mix > 0.0);
    }

    /// The vector oxide is the scalar one, every bit: field, hysteresis,
    /// avalanche noise and spacing loss, loud and quiet, through a still
    /// field too (which must leave a cell as it is).
    #[test]
    fn the_lanes_are_the_scalar_oxide() {
        let alpha = [[0.3, 0.2, 0.1], [0.25, 0.15, 0.05]];
        let mut lanes = Oxide::new(DEPTH_FACTOR);
        lanes.alpha = alpha;
        let mut cells = [[JilesAtherton::new(); N_LAYERS]; 2];
        let mut poles = [[[0.0f32; 2]; N_LAYERS]; 2];
        let (mut a, mut b) = (Rng::new(77), Rng::new(77));
        for n in 0..4000 {
            let level = if n < 2000 { 0.7 } else { 0.01 };
            let field: [[f32; OS]; 2] = std::array::from_fn(|ch| {
                std::array::from_fn(|s| {
                    let t = (n * OS + s) as f32;
                    if n % 500 == 0 {
                        return 0.1;
                    }
                    level * (t * (0.01 + 0.003 * ch as f32)).sin() + BIAS_AMP * (t * PI / 4.0).sin()
                })
            });
            let got = lanes.record(&field, BARKHAUSEN, 0.7, &mut || a.bipolar());
            for ch in 0..2 {
                for s in 0..OS {
                    let mut acc = 0.0;
                    for l in 0..N_LAYERS {
                        let cell = &mut cells[ch][l];
                        let before = cell.m;
                        let m = cell.step(field[ch][s] * DEPTH_FACTOR[l]);
                        let noisy = m + b.bipolar() * BARKHAUSEN * (m - before).abs().sqrt();
                        let st = &mut poles[ch][l];
                        st[0] += alpha[ch][l] * (noisy - st[0]);
                        st[1] += alpha[ch][l] * (st[0] - st[1]);
                        acc += st[1];
                    }
                    assert_eq!(got[ch][s].to_bits(), (acc * 0.7).to_bits(), "frame {n} channel {ch} step {s}");
                }
            }
        }
    }

    #[test]
    fn hysteresis_has_remanence() {
        // The signature of magnetic recording: sweep the field up and back
        // to zero, and magnetization remains
        let mut ja = JilesAtherton::new();
        for i in 0..=1000 {
            ja.step(i as f32 / 1000.0);
        }
        for i in 0..=1000 {
            ja.step(1.0 - i as f32 / 1000.0);
        }
        assert!(ja.m > 0.05, "no remanence: M = {}", ja.m);
        assert!(ja.m < 1.0);
    }

    #[test]
    fn bias_linearizes_recording() {
        // The whole point of AC bias: recording through raw hysteresis is
        // grossly distorted, but with bias the transfer goes clean. Distortion
        // must be low at moderate drive and rise sharply when slammed.
        let thd_at = |drive: f32, amp: f32| {
            let mut tape = Tape::new(FS);
            tape.set_drive(drive);
            let mut out = Vec::with_capacity(24000);
            for (i, x) in sine(48000, 1000.0).enumerate() {
                let (l, _) = tape.process(x * amp * 2.0, x * amp * 2.0);
                if i >= 24000 {
                    out.push(l);
                }
            }
            let (fund, harm, _) = harmonic_split(&out, 1000.0, 20);
            harm / fund.max(1e-9)
        };
        let clean = thd_at(0.3, 0.5);
        let slammed = thd_at(1.0, 0.9);
        assert!(
            clean < 0.2,
            "biased recording should be clean, THD+N {}",
            clean
        );
        assert!(
            slammed > clean * 1.5,
            "drive must saturate: clean {} slammed {}",
            clean,
            slammed
        );
    }

    #[test]
    fn small_signals_pass_at_unity() {
        let mut tape = Tape::new(FS);
        tape.set_drive(0.4);
        let mut in_e = 0.0f32;
        let mut out_e = 0.0f32;
        for (i, x) in sine(96000, 440.0).enumerate() {
            let (l, _) = tape.process(x * 0.2, x * 0.2);
            if i > 24000 {
                in_e += (x * 0.2) * (x * 0.2);
                out_e += l * l;
            }
        }
        let gain = (out_e / in_e).sqrt();
        assert!(
            (0.5..1.8).contains(&gain),
            "small-signal gain should be near unity, got {}",
            gain
        );
    }

    #[test]
    fn saturation_is_bounded_and_finite() {
        let mut tape = Tape::new(FS);
        tape.set_drive(1.0);
        tape.set_age(0.7);
        tape.set_wow(0.8);
        tape.set_flutter(0.8);
        let mut peak = 0.0f32;
        for x in sine(48000, 220.0) {
            let (l, r) = tape.process(x * 2.0, x * 2.0); // hit it hard
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs());
        }
        assert!(peak > 0.05, "signal should pass through, peak {}", peak);
        assert!(peak < 2.5, "magnetization must stay bounded, peak {}", peak);
    }

    #[test]
    fn barkhausen_noise_modulates_with_signal() {
        // Real tape noise is not a constant hiss bed: program material
        // increases particle switching, so the noise floor breathes with the
        // signal. Measure residual noise with and without a tone.
        let residual = |with_tone: bool| {
            let mut tape = Tape::new(FS);
            tape.set_drive(0.4);
            tape.set_age(0.6);
            let mut out = Vec::with_capacity(24000);
            for (i, x) in sine(72000, 1000.0).enumerate() {
                let inp = if with_tone { x * 0.6 } else { 0.0 };
                let (l, _) = tape.process(inp, inp);
                if i >= 48000 {
                    out.push(l);
                }
            }
            let (_, _, resid) = harmonic_split(&out, 1000.0, 23);
            resid
        };
        let silent_floor = residual(false);
        let modulated = residual(true);
        assert!(
            silent_floor > 1e-6,
            "bias cycling must produce a hiss floor"
        );
        assert!(
            modulated > silent_floor * 1.3,
            "noise must ride the signal: silent {} modulated {}",
            silent_floor,
            modulated
        );
    }

    /// Dropouts are mostly shallow with a rare deep one — never a uniform
    /// spread that makes the typical dropout gut the signal.
    /// The head and preamp keep hissing while the tape lifts: the deepest
    /// dropout the reel can draw dulls the floor, it never silences the deck.
    #[test]
    fn a_deep_dropout_leaves_the_deck_noise_floor() {
        let floor = |lift: bool| {
            let mut tape = Tape::new(48000.0);
            tape.set_drive(0.3);
            tape.set_age(0.5);
            tape.next_dropout = f32::MAX;
            for _ in 0..24000 {
                tape.process(0.0, 0.0);
            }
            if lift {
                tape.dropout_target = 1.0 - DROPOUT_DEPTH_MAX;
                tape.dropout_remaining = 48000.0;
            }
            let mut e = 0.0f64;
            for i in 0..24000 {
                let (l, _) = tape.process(0.0, 0.0);
                if i > 4800 {
                    e += (l * l) as f64;
                }
            }
            10.0 * (e / 19199.0).log10()
        };
        let (normal, lifted) = (floor(false), floor(true));
        let drop = normal - lifted;
        assert!(drop > 3.0, "a deep dropout should dull the hiss: {drop:.1} dB");
        assert!(drop < 18.0, "the deck's own noise must remain under a dropout: {drop:.1} dB");
    }

    #[test]
    fn dropouts_are_mostly_shallow_and_rarely_deep() {
        let mut tape = Tape::new(48000.0);
        let depths: Vec<f32> = (0..4000).map(|_| tape.sample_dropout_depth()).collect();
        let mut sorted = depths.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = sorted[sorted.len() / 2];
        let deep = depths.iter().filter(|&&d| d > 0.5).count() as f32 / depths.len() as f32;
        assert!(depths.iter().all(|&d| (DROPOUT_DEPTH_MIN..=DROPOUT_DEPTH_MAX).contains(&d)));
        assert!(median < 0.22, "typical dropout too deep: median {median}");
        assert!((0.08..0.28).contains(&deep), "deep dropouts should be rare, not absent: {deep}");
    }

    #[test]
    fn aged_tape_hisses_and_dulls() {
        let mut tape = Tape::new(FS);
        tape.set_age(1.0);
        tape.set_drive(0.3);
        let mut samples = Vec::with_capacity(48000);
        let mut hp = OnePoleHighPass::new(FS, 9000.0);
        let mut high_energy = 0.0f32;
        for _ in 0..48000 {
            let (l, _) = tape.process(0.0, 0.0);
            let h = hp.process(l);
            high_energy += h * h;
            samples.push(l);
        }
        let hiss = rms(&samples);
        let energy = samples.iter().map(|x| x * x).sum::<f32>();
        assert!(hiss > 1e-5 && hiss < 5e-3, "hiss rms {}", hiss);
        assert!(
            high_energy < energy * 0.2,
            "hiss must be dull, not white: high fraction {}",
            high_energy / energy.max(1e-12)
        );

        // Emergent frequency response: fresh tape holds its top end (the
        // deck's self-derived record EQ compensates layer losses), worn
        // tape loses it
        // Response ratios measured at low level, fundamental only — at hot
        // levels HF saturation would masquerade as frequency response
        let hf_ratio = |age: f32| {
            let gain_at = |freq: f32| {
                let mut tape = Tape::new(FS);
                tape.set_age(age);
                tape.set_drive(0.3);
                let n = 48000;
                let mut out = Vec::with_capacity(n / 2);
                for (i, x) in sine(n, freq).enumerate() {
                    let (l, _) = tape.process(x * 0.2, x * 0.2);
                    if i >= n / 2 {
                        out.push(l);
                    }
                }
                tone_amplitude(&out, freq, FS) / 0.1
            };
            gain_at(10000.0) / gain_at(400.0)
        };
        let fresh = hf_ratio(0.0);
        let worn = hf_ratio(1.0);
        assert!(
            fresh > 0.25,
            "fresh tape should keep its top end: {}",
            fresh
        );
        assert!(
            worn < fresh * 0.5,
            "worn tape must dull: fresh {} worn {}",
            fresh,
            worn
        );
    }

    #[test]
    fn frequency_response_meets_cassette_spec() {
        // A fresh, aligned deck must hold +-2.5 dB against the 1 kHz
        // reference across the audible band (Type I cassettes were specced
        // around 30 Hz - 14 kHz +-3 dB; we verify 200 Hz - 13 kHz, clear of
        // the head-bump region below and the spec edge above). Measured the
        // way the real spec is measured: at low level (~-30 VU), because
        // nearer reference level cassette HF genuinely saturates (13 kHz
        // reads -3.6 dB at twice this level, through the 120 us record
        // boost) — that is compression, not frequency response.
        let gain_at = |freq: f32| {
            let mut tape = Tape::new(FS);
            tape.set_drive(0.3);
            let n = 48000;
            let mut out = Vec::with_capacity(n / 2);
            for (i, x) in sine(n, freq).enumerate() {
                let (l, _) = tape.process(x * 0.06, x * 0.06);
                if i >= n / 2 {
                    out.push(l);
                }
            }
            tone_amplitude(&out, freq, FS) / 0.03
        };
        let reference = gain_at(1000.0);
        for freq in [200.0, 500.0, 2000.0, 5000.0, 8000.0, 11000.0, 13000.0] {
            let db = 20.0 * (gain_at(freq) / reference).log10();
            assert!(
                db.abs() < 2.5,
                "{} Hz is {:+.2} dB against the 1 kHz reference",
                freq,
                db
            );
        }
    }

    #[test]
    fn emphasis_pair_is_exactly_reciprocal() {
        // Record shelf into playback shelf must cancel to numerical
        // precision — any in-band color the tape adds is physics, not EQ
        let mut record = Shelf::high_boost(FS, 1326.0, 8000.0);
        let mut playback = record.inverse();
        let mut worst = 0.0f32;
        let mut rng = Rng::new(12345);
        for i in 0..4096 {
            let x = rng.bipolar();
            let y = playback.process(record.process(x));
            if i > 16 {
                worst = worst.max((y - x).abs());
            }
        }
        assert!(worst < 1e-4, "pair must cancel, worst error {}", worst);
    }

    #[test]
    fn wow_modulates_pitch() {
        let period_spread = |wow: f32| {
            let mut tape = Tape::new(FS);
            tape.set_wow(wow);
            tape.set_drive(0.05);
            let mut periods = vec![];
            let mut prev = 0.0f32;
            let mut last_cross = 0usize;
            for (i, x) in sine(FS as usize * 4, 440.0).enumerate() {
                let (l, _) = tape.process(x, x);
                if prev <= 0.0 && l > 0.0 && i > last_cross + 10 {
                    if last_cross > 0 {
                        periods.push((i - last_cross) as f32);
                    }
                    last_cross = i;
                }
                prev = l;
            }
            let mean = periods.iter().sum::<f32>() / periods.len() as f32;
            let var =
                periods.iter().map(|p| (p - mean).powi(2)).sum::<f32>() / periods.len() as f32;
            var.sqrt()
        };
        let s1 = period_spread(1.0);
        let s0 = period_spread(0.0);
        assert!(s1 > 2.0 * s0, "wow must wander the pitch: {} vs {}", s1, s0);
    }

    #[test]
    fn scrape_oscillator_self_excites_near_resonance() {
        let mut scrape = ScrapeOscillator::new(FS);
        let mut prev = 0.0f32;
        let mut crossings = 0usize;
        let mut sum_sq = 0.0f32;
        let n = 48000;
        for i in 0..n * 2 {
            let u = scrape.next();
            assert!(u.is_finite());
            if i >= n {
                sum_sq += u * u;
                if prev <= 0.0 && u > 0.0 {
                    crossings += 1;
                }
                prev = u;
            }
        }
        let u_rms = (sum_sq / n as f32).sqrt();
        assert!(u_rms > 1e-4, "oscillator must self-excite, rms {}", u_rms);
        assert!(u_rms < 3.0, "and stay bounded, rms {}", u_rms);
        assert!(
            (1800..6000).contains(&crossings),
            "should oscillate near the tape resonance, got {} Hz",
            crossings
        );
    }

    #[test]
    fn crosstalk_bleeds_bass_between_channels() {
        let mut tape = Tape::new(FS);
        tape.set_drive(0.4);
        let mut l_e = 0.0f32;
        let mut r_e = 0.0f32;
        for (i, x) in sine(48000, 150.0).enumerate() {
            let (l, r) = tape.process(x, 0.0); // left only
            if i > 12000 {
                l_e += l * l;
                r_e += r * r;
            }
        }
        let bleed = (r_e / l_e.max(1e-12)).sqrt();
        assert!(
            (0.002..0.2).contains(&bleed),
            "LF crosstalk should sit tens of dB down, got {}",
            bleed
        );
    }

    #[test]
    fn print_through_echoes_after_the_wind_delay() {
        let mut tape = Tape::new(FS);
        tape.set_drive(0.5);
        tape.set_age(0.9);
        let burst_len = (0.3 * FS) as usize;
        let total = (2.6 * FS) as usize;
        let mut out = Vec::with_capacity(total);
        for i in 0..total {
            let x = if i < burst_len {
                (2.0 * PI * 300.0 * i as f32 / FS).sin() * 0.5
            } else {
                0.0
            };
            let (l, _) = tape.process(x, x);
            out.push(l);
        }
        // Echo of the burst arrives PRINT_DELAY_S after the burst itself
        let echo_start = (PRINT_DELAY_S * FS) as usize;
        let echo = rms(&out[echo_start..echo_start + burst_len]);
        let quiet = rms(&out[echo_start - burst_len..echo_start]);
        assert!(
            echo > quiet * 1.5,
            "print-through echo should rise above the floor: echo {} floor {}",
            echo,
            quiet
        );
        assert!(echo < 0.05, "but stay a ghost, got {}", echo);
    }

    #[test]
    fn runs_faster_than_realtime() {
        let mut tape = Tape::new(FS);
        tape.set_wow(0.7);
        tape.set_flutter(0.7);
        tape.set_drive(0.7);
        tape.set_age(0.7);
        let n = if cfg!(debug_assertions) { 4800 } else { 96000 };
        let start = std::time::Instant::now();
        let mut acc = 0.0f32;
        for x in sine(n, 440.0) {
            let (l, r) = tape.process(x, x);
            acc += l + r;
        }
        assert!(acc.is_finite());
        let elapsed = start.elapsed().as_secs_f32();
        let audio_time = n as f32 / FS;
        println!(
            "ferric engine: {:.1}x realtime ({} ch pairs, {}x OS, {} layers)",
            audio_time / elapsed,
            2,
            OS,
            N_LAYERS
        );
        if !cfg!(debug_assertions) {
            assert!(
                elapsed < audio_time * 0.5,
                "full engine must run well under realtime: {}s for {}s of audio",
                elapsed,
                audio_time
            );
        }
    }

    #[test]
    fn the_deck_is_stable_across_the_supported_rate_band() {
        // The record shelf's pole sits at 8 kHz — above Nyquist for every
        // host rate under 16 kHz, where the bilinear root left the unit
        // circle and the deck became an oscillator (measured: 3e5).
        for sr in [
            crate::MIN_SAMPLE_RATE as f32,
            11025.0,
            12000.0,
            16000.0,
            22050.0,
            44100.0,
            96000.0,
        ] {
            let mut t = Tape::new(sr);
            t.set_drive(0.7);
            t.set_age(0.5);
            t.set_wow(0.5);
            t.set_flutter(0.5);
            let mut peak = 0.0f32;
            for k in 0..(sr as usize) {
                let x = (std::f32::consts::TAU * 220.0 * k as f32 / sr).sin() * 0.5;
                let (l, r) = t.process(x, x);
                assert!(
                    l.is_finite() && r.is_finite(),
                    "tape sr {sr} non-finite at {k}"
                );
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(peak < 100.0, "tape sr {sr} blew up, peak {peak}");
        }
    }
}

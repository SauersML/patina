use crate::rng::Rng;
use crate::smoothing::flush;
use std::f32::consts::PI;

/// The BBD clock LFO is one shape, used by BOTH channels.
///
/// The Juno's chorus LFO is a triangle from an imperfect analog core, so
/// this blends the fundamental with a second partial at an incommensurate
/// ratio: the sweep wanders and never quite repeats, which is the whole
/// character of the effect. Both partials are unipolar `sin*0.5 + 0.5`, so
/// the result spans exactly [0, 1] and the delay it commands spans exactly
/// [0, depth].
///
/// The channels are decorrelated by PHASE and RATE (independent random
/// start phases, and `rate_left`/`rate_right` detuned per voice) — NOT by
/// giving one channel a different LFO shape. That distinction is the point
/// of this constant existing: L and R must have the same MEAN delay.
/// A Juno-style BBD chorus derives its stereo image from one delay line
/// whose wet signal is inverted into the right output, and a Dimension-D
/// style unit runs two lines whose LFOs are in antiphase about a COMMON
/// mean; neither produces a permanent L/R mean-delay offset. This code
/// used to carry one — `sin*0.51 + 0.5` on the left (amplitude 0.51, so
/// the LFO went slightly negative and the delay clamp had to catch it) and
/// `sin*0.5 + 0.51` on the right (a +0.005 mean offset), i.e. the same
/// stray "0.51" landing in two different slots, with `1.101` against `1.1`
/// as the third variant. Measured: left mean 0.5038, right mean 0.5138 —
/// a standing ~2% mean-delay difference nothing in the model asks for.
const LFO_PARTIAL_RATIO: f32 = 1.1;

/// One channel's BBD clock LFO: the fundamental and the incommensurate
/// partial, EACH with its own phase wrapped on its own cycle.
///
/// They used to share one phase, with the partial read as
/// `sin(2π·1.1·phase)`. Wrapping that shared phase from 1 back to 0 left the
/// fundamental continuous but snapped the partial from sin(0.2π) = 0.59 to
/// 0, so once per LFO cycle the commanded delay stepped by ~15% of the
/// depth (half a millisecond at a typical setting) inside a single sample,
/// which is a click on every chorused patch, every 1-2 seconds. The two
/// phases now live together and advance together, and neither can be
/// wrapped in terms of the other.
#[derive(Clone, Copy)]
struct ClockLfo {
    fundamental: f32,
    partial: f32,
}

impl ClockLfo {
    fn at(phase: f32) -> Self {
        Self {
            fundamental: phase.fract(),
            partial: (phase * LFO_PARTIAL_RATIO).fract(),
        }
    }

    fn advance(&mut self, turns: f32) {
        self.fundamental = (self.fundamental + turns).fract();
        self.partial = (self.partial + turns * LFO_PARTIAL_RATIO).fract();
    }

    /// Unipolar [0, 1] clock sweep.
    #[inline]
    fn value(&self) -> f32 {
        let fundamental = (2.0 * PI * self.fundamental).sin() * 0.5 + 0.5;
        let partial = (2.0 * PI * self.partial).sin() * 0.5 + 0.5;
        (fundamental + partial) * 0.5
    }
}

pub struct Chorus {
    buffer_left: Vec<f32>,
    buffer_right: Vec<f32>,
    index: usize,
    size: usize,
    mode: ChorusMode,
    sample_rate: f32,
    // Separate filter state per channel; sharing one filter between left and
    // right corrupts both channels' state
    low_pass_left: LowPassFilter,
    low_pass_right: LowPassFilter,
    high_pass_left: HighPassFilter,
    high_pass_right: HighPassFilter,
    noise_generator: NoiseGenerator,
    saturation: Saturation,
    /// The BBD board's component-tolerance PRNG: per-voice LFO detune and
    /// start phase. Separate from the hiss generator's so that moving a
    /// knob cannot shift the noise stream.
    rng: Rng,
    feedback: f32,
    voices: Vec<Voice>,
    /// The voices of the mode before, while they fade out under the new ones.
    /// Both read the same line, so after the fade nothing is left of it.
    leaving: Vec<Voice>,
    /// 1 when the fade starts, 0 when it is over
    leaving_share: f32,
    leaving_step: f32,
    /// A mode asked for during that fade; the last one asked for wins
    waiting: Vec<Voice>,
    /// Whether `voices` have played a sample. Until then they can be changed
    /// in place.
    voices_heard: bool,
    /// Panel overrides of the mode presets. `None` = the knob has never
    /// been touched, so the selected mode's own preset stands; `Some` = a
    /// knob position that must survive a switch throw (see `set_mode`).
    rate: Option<f32>,
    depth: Option<f32>,
    /// Depth-knob de-zipper coefficient. The LFO swing feeds a delay read,
    /// so a step in it is an audible pitch jump; derived from the rate so
    /// the glide lasts the same time at every sample rate.
    depth_smooth_k: f32,
    wet_dry_mix: f32,
    /// The insert mix actually heard, gliding toward `wet_dry_mix` (0 while
    /// Off) at the knob rate. The switch used to step the output from dry
    /// to (1 - m) dry + wet, half the signal swing in one sample, and Off
    /// dropped the voices along with the whole wet signal at once.
    mix_heard: f32,
    /// The same for what the tracks send: 1 from the first send on, 0 once
    /// Off has faded it out. The sends used to stop within one sample.
    send_heard: f32,
    /// Samples since something was last sent, up to the length of the line
    unsent: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChorusMode {
    Off,
    I,
    II,
    III,
    IV,
}

/// The swing of a line's delay at depth 1, s: the scale of the modes' own.
const FULL_DEPTH_S: f32 = 0.010;

impl ChorusMode {
    /// The mode at a position of the switch.
    pub(crate) fn of(position: f32) -> Self {
        match position.round() as i32 {
            i32::MIN..=0 => ChorusMode::Off,
            1 => ChorusMode::I,
            2 => ChorusMode::II,
            3 => ChorusMode::III,
            _ => ChorusMode::IV,
        }
    }

    /// (left rate, right rate, depth) of each BBD line, and their share of the mix.
    fn preset(self) -> (&'static [(f32, f32, f32)], f32) {
        match self {
            ChorusMode::Off => (&[], 0.0),
            ChorusMode::I => (&[(0.513, 0.515, 0.00535)], 0.5),
            ChorusMode::II => (&[(0.863, 0.865, 0.00535)], 0.8),
            ChorusMode::III => (&[(0.513, 0.515, 0.0037), (0.863, 0.865, 0.0037)], 0.5),
            ChorusMode::IV => (
                &[
                    (0.5, 0.502, 0.007),
                    (0.75, 0.752, 0.006),
                    (1.0, 1.002, 0.005),
                    (1.25, 1.252, 0.004),
                ],
                0.6,
            ),
        }
    }

    /// Where the rate and depth knobs would stand for what this mode does until
    /// somebody turns them: the middle of its lines, to three places.
    pub(crate) fn own(self) -> Option<(f32, f32)> {
        let (lines, _) = self.preset();
        let middle = |of: fn(&(f32, f32, f32)) -> f32| {
            let sum: f32 = lines.iter().map(of).sum();
            (sum / lines.len() as f32 * 1000.0).round() / 1000.0
        };
        (!lines.is_empty()).then(|| (middle(|l| l.0), middle(|l| l.2 / FULL_DEPTH_S)))
    }
}

struct LowPassFilter {
    prev: f32,
    alpha: f32,
}

struct HighPassFilter {
    prev_input: f32,
    prev_output: f32,
    cutoff: f32,
}

struct NoiseGenerator {
    level: f32,
    prev: f32,
    rng: Rng,
}

struct Saturation {
    drive: f32,
}

struct Voice {
    lfo_left: ClockLfo,
    lfo_right: ClockLfo,
    rate_left: f32,
    rate_right: f32,
    depth: f32,
    smooth_depth: f32,
}

impl Chorus {
    pub fn new(sample_rate: f32) -> Self {
        let max_delay_ms = 40.0;
        let size = (sample_rate * max_delay_ms / 1000.0) as usize;
        let mut rng = Rng::new(crate::rng::seed(0x_B8D_0B0A));
        // Room for the largest mode, so a switch throw never allocates
        let mut voices = Vec::with_capacity(4);
        voices.extend(
            [(0.513, 0.515, 0.007), (0.75, 0.753, 0.006), (0.95, 0.953, 0.005)]
                .map(|(l, r, depth)| Voice::new(l, r, depth, &mut rng)),
        );
        Self {
            buffer_left: vec![0.0; size],
            buffer_right: vec![0.0; size],
            index: 0,
            size,
            mode: ChorusMode::Off,
            sample_rate,
            low_pass_left: LowPassFilter::new(sample_rate),
            low_pass_right: LowPassFilter::new(sample_rate),
            high_pass_left: HighPassFilter::new(sample_rate),
            high_pass_right: HighPassFilter::new(sample_rate),
            noise_generator: NoiseGenerator::new(),
            saturation: Saturation::new(),
            rng,
            feedback: 0.25,
            rate: None,
            depth: None,
            depth_smooth_k: crate::smoothing::approach(
                crate::smoothing::KNOB_SMOOTH_S,
                sample_rate,
            ),
            voices,
            leaving: Vec::with_capacity(4),
            leaving_share: 0.0,
            leaving_step: 1.0 / (crate::smoothing::KNOB_SMOOTH_S * sample_rate),
            waiting: Vec::with_capacity(4),
            voices_heard: false,
            wet_dry_mix: 0.5,
            mix_heard: 0.0,
            send_heard: 0.0,
            unsent: size,
        }
    }

    /// Whether nobody has turned the rate, and the depth: the mode's own play.
    pub(crate) fn untouched(&self) -> (bool, bool) {
        (self.rate.is_none(), self.depth.is_none())
    }

    pub fn set_rate(&mut self, rate: f32) {
        // House rule: automation re-asserts values every block; a setter
        // that re-randomizes (or resets) state must early-return on an
        // unchanged value, or the per-voice detune re-rolls continuously
        let rate = rate.clamp(0.1, 10.0);
        if self.rate == Some(rate) {
            return;
        }
        self.rate = Some(rate);
        self.apply_rate();
    }

    /// The line's noise floor relative to a nominal chip (1 = as modeled,
    /// 0 = a hypothetically silent line). Only the hiss moves: the stream
    /// itself is untouched, so turning the trim never reshuffles the noise.
    pub fn set_hiss(&mut self, hiss: f32) {
        self.noise_generator.level = BBD_HISS * hiss.max(0.0);
    }

    pub fn set_depth(&mut self, depth: f32) {
        let depth = depth.clamp(0.0, 1.0);
        if self.depth == Some(depth) {
            return;
        }
        self.depth = Some(depth);
        self.apply_depth();
    }

    fn apply_rate(&mut self) {
        let Some(rate) = self.rate else { return };
        let rng = &mut self.rng;
        for voice in newest(&mut self.voices, &mut self.waiting) {
            voice.rate_left = rate * rng.range(0.9, 1.1);
            voice.rate_right = rate * rng.range(0.9, 1.1);
        }
    }

    fn apply_depth(&mut self) {
        let Some(depth) = self.depth else { return };
        let rng = &mut self.rng;
        for voice in newest(&mut self.voices, &mut self.waiting) {
            // Knob is 0..1; voice depth is the LFO delay swing in seconds.
            voice.depth = depth * FULL_DEPTH_S * rng.range(0.9, 1.1);
        }
    }

    pub fn set_mode(&mut self, mode: ChorusMode) {
        // Re-asserting the current mode (song automation does, every
        // block) must not rebuild the BBD voices — that resets their
        // delay-line state mid-note — and must not stomp a chorus_mix
        // override. Only an actual switch throw re-derives anything.
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        let (voices, mix) = mode.preset();
        if mode == ChorusMode::Off {
            // The voices keep running while the wet signal fades out
            self.wet_dry_mix = 0.0;
            return;
        }
        // Voices swapped under a held note jump to another delay: a pop. So
        // the old ones fade out while the new ones fade in, one fade at a time.
        if self.voices_heard && self.leaving.is_empty() {
            self.let_voices_leave();
        }
        let arriving = if self.voices_heard { &mut self.waiting } else { &mut self.voices };
        let rng = &mut self.rng;
        arriving.clear();
        arriving.extend(voices.iter().map(|&(l, r, depth)| Voice::new(l, r, depth, rng)));
        self.wet_dry_mix = mix;
        // A switch throw rebuilds the BBD voices from the mode's own
        // preset, which used to silently DISCARD the rate and depth knobs:
        // the setters early-return on an unchanged value (they must, they
        // re-roll per-voice detune), so re-asserting the same knob position
        // afterwards -- which is exactly what song automation and the UI's
        // apply-all do, every block -- was a no-op and the panel controls
        // stayed dead until someone physically moved them. Re-derive the
        // overrides here so the knobs survive the switch.
        self.apply_rate();
        self.apply_depth();
    }

    /// Start the fade: `voices` is free for the next mode's (nothing is
    /// allocated, the three lists only trade places)
    fn let_voices_leave(&mut self) {
        std::mem::swap(&mut self.voices, &mut self.leaving);
        self.leaving_share = 1.0;
        self.voices_heard = false;
    }

    /// Override the insert mix set by the mode switch: `0` keeps the bus
    /// completely dry while the BBD still runs, so per-channel sends can
    /// be chorused alone. Selecting a mode afterwards re-derives its
    /// default mix, matching the hardware's switch behavior.
    pub fn set_mix(&mut self, mix: f32) {
        self.wet_dry_mix = mix.clamp(0.0, 1.0);
    }

    pub fn process(&mut self, input_left: f32, input_right: f32) -> (f32, f32) {
        self.process_with_send(input_left, input_right, 0.0, 0.0)
    }

    /// The BBD line is fed by the global bus scaled by the insert mix
    /// PLUS the per-channel send bus at unity — so `chorus_mode` on with
    /// `chorus_mix 0` chews only what the tracks send it.
    pub fn process_with_send(
        &mut self,
        input_left: f32,
        input_right: f32,
        send_left: f32,
        send_right: f32,
    ) -> (f32, f32) {
        let off = self.mode == ChorusMode::Off;
        let sent = send_left != 0.0 || send_right != 0.0;
        if sent && !off && self.unsent == self.size {
            // (nothing was sounding: a note keeps its attack)
            self.send_heard = 1.0;
        } else if sent || off {
            let target = if off { 0.0 } else { 1.0 };
            self.send_heard += (target - self.send_heard) * self.depth_smooth_k;
        }
        self.unsent = if sent { 0 } else { (self.unsent + 1).min(self.size) };
        if off {
            self.mix_heard += (0.0 - self.mix_heard) * self.depth_smooth_k;
            // (the sends well past hearing: what they left in the line loses
            // only 12 dB a round, and emptying it cuts that off)
            if self.mix_heard < 1e-4 && self.send_heard < 1e-8 {
                if self.mix_heard != 0.0 || self.send_heard != 0.0 {
                    // Faded out: empty the line, so switching back on
                    // starts from silence rather than replaying the audio
                    // it held when it was switched off
                    self.mix_heard = 0.0;
                    self.send_heard = 0.0;
                    self.buffer_left.fill(0.0);
                    self.buffer_right.fill(0.0);
                    self.low_pass_left.prev = 0.0;
                    self.low_pass_right.prev = 0.0;
                    self.high_pass_left.prev_input = 0.0;
                    self.high_pass_left.prev_output = 0.0;
                    self.high_pass_right.prev_input = 0.0;
                    self.high_pass_right.prev_output = 0.0;
                }
                self.voices_heard = false;
                self.leaving.clear();
                self.waiting.clear();
                return (input_left, input_right);
            }
        } else {
            self.mix_heard += (self.wet_dry_mix - self.mix_heard) * self.depth_smooth_k;
        }
        // The BBD line feeds back on itself, so one non-finite sample
        // circulates forever and the chorus never produces audio again.
        // Screening the input is O(1) and makes it a one-sample dropout.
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
        let send_left = if send_left.is_finite() {
            send_left
        } else {
            0.0
        };
        let send_right = if send_right.is_finite() {
            send_right
        } else {
            0.0
        };

        let m = self.mix_heard.clamp(0.0, 1.0);
        let fed_left = input_left * m + send_left * self.send_heard;
        let fed_right = input_right * m + send_right * self.send_heard;

        let high_passed_left = self.high_pass_left.process(fed_left);
        let high_passed_right = self.high_pass_right.process(fed_right);
        let filtered_input_left = self.low_pass_left.process(high_passed_left);
        let filtered_input_right = self.low_pass_right.process(high_passed_right);

        let feedback_left = self.buffer_left[self.index];
        let feedback_right = self.buffer_right[self.index];
        let feedback = (feedback_left + feedback_right) * 0.5;
        let input_with_feedback_left =
            filtered_input_left + (self.feedback * feedback).clamp(-1.0, 1.0);
        let input_with_feedback_right =
            filtered_input_right + (self.feedback * feedback).clamp(-1.0, 1.0);

        self.buffer_left[self.index] = input_with_feedback_left;
        self.buffer_right[self.index] = input_with_feedback_right;
        self.index = (self.index + 1) % self.size;

        let (left_output, right_output) =
            self.calculate_delay_samples(input_with_feedback_left, input_with_feedback_right);

        // BBD hiss rides the line at the level the line is actually fed
        let n_gain = if send_left != 0.0 || send_right != 0.0 {
            m.max(0.25 * self.send_heard)
        } else {
            m
        };
        let noise = self.noise_generator.generate() * n_gain;
        let left_output = left_output + noise;
        let right_output = right_output + noise;

        let left_output = self.saturation.process(left_output);
        let right_output = self.saturation.process(right_output);

        let left = (1.0 - m) * input_left + left_output;
        let right = (1.0 - m) * input_right + right_output;

        // (No clamp: this is the mix bus on its way to the compressor and the
        // tape. Peaks are the output stage's business, chorus on or off.)
        (left, right)
    }

    fn calculate_delay_samples(&mut self, input_left: f32, input_right: f32) -> (f32, f32) {
        let mut left_output = 0.0;
        let mut right_output = 0.0;
        let (mut left_before, mut right_before) = (0.0, 0.0);
        let depth_smooth_k = self.depth_smooth_k;

        self.voices_heard = true;
        let count = self.voices.len();
        for (n, voice) in self.voices.iter_mut().chain(&mut self.leaving).enumerate() {
            voice.lfo_left.advance(voice.rate_left / self.sample_rate);
            voice.lfo_right.advance(voice.rate_right / self.sample_rate);

            voice.smooth_depth += (voice.depth - voice.smooth_depth) * depth_smooth_k;

            // One shape, two phases: see LFO_PARTIAL_RATIO
            let lfo_left = voice.lfo_left.value();
            let lfo_right = voice.lfo_right.value();

            let max_delay = self.size as f32 - 3.0;
            let delay_left =
                (voice.smooth_depth * self.sample_rate * lfo_left).clamp(1.0, max_delay);
            let delay_right =
                (voice.smooth_depth * self.sample_rate * lfo_right).clamp(1.0, max_delay);

            // The newest sample sits at index-1 (the write pointer has
            // already advanced). Interpolate at the true fractional position
            // so a sweeping delay never jumps at integer boundaries.
            let pos_left = self.index as f32 - 1.0 - delay_left + 2.0 * self.size as f32;
            let pos_right = self.index as f32 - 1.0 - delay_right + 2.0 * self.size as f32;

            let index_left = pos_left as usize % self.size;
            let index_right = pos_right as usize % self.size;

            let frac_left = pos_left.fract();
            let frac_right = pos_right.fract();

            let sample_left = cubic_interpolate(
                &[
                    self.buffer_left[(index_left + self.size - 1) % self.size],
                    self.buffer_left[index_left],
                    self.buffer_left[(index_left + 1) % self.size],
                    self.buffer_left[(index_left + 2) % self.size],
                ],
                frac_left,
            );

            let sample_right = cubic_interpolate(
                &[
                    self.buffer_right[(index_right + self.size - 1) % self.size],
                    self.buffer_right[index_right],
                    self.buffer_right[(index_right + 1) % self.size],
                    self.buffer_right[(index_right + 2) % self.size],
                ],
                frac_right,
            );

            if n < count {
                left_output += sample_left;
                right_output += sample_right;
            } else {
                left_before += sample_left;
                right_before += sample_right;
            }
        }

        if count > 0 {
            left_output /= count as f32;
            right_output /= count as f32;
            if !self.leaving.is_empty() {
                let (s, before) = (self.leaving_share, self.leaving.len() as f32);
                let share = s * s * (3.0 - 2.0 * s);
                left_output += (left_before / before - left_output) * share;
                right_output += (right_before / before - right_output) * share;
                self.leaving_share -= self.leaving_step;
                if self.leaving_share <= 0.0 {
                    self.leaving.clear();
                    if !self.waiting.is_empty() {
                        self.let_voices_leave();
                        std::mem::swap(&mut self.voices, &mut self.waiting);
                    }
                }
            }
            left_output += input_left * 0.5;
            right_output += input_right * 0.5;
        } else {
            left_output = input_left;
            right_output = input_right;
        }

        (left_output, right_output)
    }
}

/// The voices of the mode asked for last: the ones a knob turns
fn newest<'a>(voices: &'a mut [Voice], waiting: &'a mut [Voice]) -> &'a mut [Voice] {
    if waiting.is_empty() { voices } else { waiting }
}

fn cubic_interpolate(y: &[f32; 4], mu: f32) -> f32 {
    let mu2 = mu * mu;
    let a0 = y[3] - y[2] - y[0] + y[1];
    let a1 = y[0] - y[1] - a0;
    let a2 = y[2] - y[0];
    let a3 = y[1];
    a0 * mu * mu2 + a1 * mu2 + a2 * mu + a3
}

impl LowPassFilter {
    fn new(sample_rate: f32) -> Self {
        // BBD-style darkening of the wet path: one pole at 8 kHz
        Self {
            prev: 0.0,
            alpha: 1.0 - (-2.0 * PI * 8000.0 / sample_rate).exp(),
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        self.prev = flush(self.prev + self.alpha * (input - self.prev));
        self.prev
    }
}

/// The BBD line's input coupling. This is a DC blocker, not a tone
/// control: the corner sits below anything the chorus is asked to carry.
/// The literal here is omega/fs, so the bare `20.0` it replaces was NOT
/// 20 Hz -- it was 20/2pi = 3.2 Hz. Same filter, honest label.
const BBD_INPUT_DC_BLOCK_HZ: f32 = 3.2;

impl HighPassFilter {
    fn new(sample_rate: f32) -> Self {
        Self {
            prev_input: 0.0,
            prev_output: 0.0,
            cutoff: std::f32::consts::TAU * BBD_INPUT_DC_BLOCK_HZ / sample_rate,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let alpha = 1.0 / (1.0 + self.cutoff);
        let output = flush(alpha * (self.prev_output + input - self.prev_input));
        self.prev_input = input;
        self.prev_output = output;
        output
    }
}

/// The BBD's hiss floor at unit trim: ~-66 dBFS at the line, as measured on
/// the nominal chip. Real MN3009-class lines spread widely from part to part
/// and with age, which is what `set_hiss` trims.
const BBD_HISS: f32 = 0.0005;

impl NoiseGenerator {
    fn new() -> Self {
        Self {
            level: BBD_HISS,
            prev: 0.0,
            rng: Rng::new(crate::rng::seed(0xB8D_1155)),
        }
    }

    /// Runs once per sample on the audio thread. It used to open
    /// `rand::thread_rng()` here — a thread-local lookup, an `Rc` refcount
    /// touch and a ChaCha block state, every single sample, for one number
    /// that ends up at -66 dBFS. That is exactly the kind of per-sample
    /// overhead that gets a plugin killed by its host.
    fn generate(&mut self) -> f32 {
        let new_noise = self.rng.bipolar() * self.level;
        let output = (self.prev + new_noise) * 0.5;
        self.prev = new_noise;
        output
    }
}

impl Saturation {
    fn new() -> Self {
        Self { drive: 1.2 }
    }

    fn process(&self, input: f32) -> f32 {
        (input * self.drive).tanh()
    }
}

impl Voice {
    /// Start phases are independent per channel: this, plus the per-voice
    /// rate detune, is the ONLY thing that decorrelates left from right
    /// (see LFO_PARTIAL_RATIO).
    fn new(rate_left: f32, rate_right: f32, depth: f32, rng: &mut Rng) -> Self {
        Self {
            lfo_left: ClockLfo::at(rng.unipolar()),
            lfo_right: ClockLfo::at(rng.unipolar()),
            rate_left,
            rate_right,
            depth,
            smooth_depth: depth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Song automation re-asserts chorus_mode with every plain set; the
    /// switch must treat a no-op re-assert as nothing — not rebuild the
    /// BBD voices (resetting their state mid-note) and not stomp a
    /// chorus_mix override. The setter-idempotence house rule.
    #[test]
    fn reasserting_the_same_mode_is_a_no_op() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::II);
        chorus.set_mix(0.12);
        for n in 0..4800 {
            let x = (n as f32 * 0.05).sin() * 0.4;
            chorus.process(x, x);
        }
        let phase_before = chorus.voices[0].lfo_left.fundamental;
        chorus.set_mode(ChorusMode::II);
        assert_eq!(chorus.wet_dry_mix, 0.12, "mix override must survive");
        assert_eq!(
            chorus.voices[0].lfo_left.fundamental, phase_before,
            "voices must not rebuild"
        );
    }

    /// Regression: a mode switch rebuilds the voices from the mode preset,
    /// and the rate/depth setters early-return on an unchanged value. The
    /// combination used to leave both knobs DEAD after every switch throw —
    /// re-asserting the same knob position (which song automation and the
    /// UI's apply-all do every block) changed nothing, so `chorus_depth 1.0`
    /// silently played at the preset's 0.4-0.7 ms.
    #[test]
    fn rate_and_depth_knobs_survive_a_mode_switch() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::II);
        chorus.set_rate(4.0);
        chorus.set_depth(0.9);

        chorus.set_mode(ChorusMode::IV);
        // ...automation re-asserts the same values on the next block
        chorus.set_rate(4.0);
        chorus.set_depth(0.9);

        assert_eq!(chorus.voices.len(), 4, "mode IV still builds four voices");
        for v in &chorus.voices {
            // 9 ms +-10% per-voice detune, NOT the 4-7 ms mode preset
            assert!(
                (0.0081..=0.0099).contains(&v.depth),
                "depth knob was discarded by the switch: {}",
                v.depth
            );
            // 4 Hz +-10%, NOT the mode's 0.5/0.75/1.0/1.25 Hz preset
            assert!(
                (3.6..=4.4).contains(&v.rate_left) && (3.6..=4.4).contains(&v.rate_right),
                "rate knob was discarded by the switch: {} / {}",
                v.rate_left,
                v.rate_right
            );
        }
    }

    /// ...but a knob nobody has touched must not override anything: the
    /// mode presets are the hardware's character and have to survive.
    #[test]
    fn untouched_knobs_leave_the_mode_preset_alone() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::III);
        assert_eq!(chorus.voices.len(), 2);
        for v in &chorus.voices {
            assert_eq!(v.depth, 0.0037, "mode III's own depth preset");
        }
        assert_eq!(chorus.voices[0].rate_left, 0.513);
        assert_eq!(chorus.voices[1].rate_left, 0.863);
    }

    /// A single non-finite sample used to circulate in the BBD feedback
    /// line forever — the chorus never produced audio again for the life of
    /// the process. It must cost one sample, not the session.
    #[test]
    fn a_nan_does_not_kill_the_bbd_line() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::III);
        chorus.process(f32::NAN, f32::INFINITY);
        chorus.process_with_send(0.0, 0.0, f32::NAN, f32::NAN);
        let mut energy = 0.0f32;
        for n in 0..48000 {
            let x = (2.0 * PI * 220.0 * n as f32 / 48000.0).sin() * 0.5;
            let (l, r) = chorus.process(x, x);
            assert!(l.is_finite() && r.is_finite(), "poisoned at sample {n}");
            if n > 4800 {
                energy += l * l;
            }
        }
        assert!(
            energy > 1.0,
            "chorus should be passing audio again: {energy}"
        );
    }

    /// The mix bus runs through here, and a loud one is louder than 1.0.
    /// Switching the chorus on must not clip it: with the insert mix at 0 the
    /// bus comes out as it went in, and with the chorus in it keeps its peaks.
    #[test]
    fn a_loud_bus_is_not_clipped() {
        let peak = |mix: f32| {
            let mut chorus = Chorus::new(48000.0);
            chorus.set_mode(ChorusMode::I);
            chorus.set_mix(mix);
            let mut peak = 0.0f32;
            for n in 0..48000 {
                let x = 2.0 * (2.0 * PI * 220.0 * n as f32 / 48000.0).sin();
                let (l, r) = chorus.process(x, x);
                if mix == 0.0 {
                    assert_eq!((l, r), (x, x), "sample {n}");
                }
                // (once the chorus has faded in: before that the bus is dry)
                if n >= 9600 {
                    peak = peak.max(l.abs()).max(r.abs());
                }
            }
            peak
        };
        assert!(peak(0.0) > 1.99);
        assert!(peak(0.3) > 1.4, "{}", peak(0.3));
    }

    /// The BBD clock LFO must be ONE shape: same span, same mean, for both
    /// channels. Left and right are decorrelated by phase and rate, never
    /// by a standing mean-delay offset (see LFO_PARTIAL_RATIO). Before this
    /// was settled the two channels ran different arithmetic — a stray
    /// "0.51" in two different slots — and measured left mean 0.5038 against
    /// right mean 0.5138, with the left LFO dipping below zero.
    #[test]
    fn the_clock_lfo_spans_exactly_zero_to_one() {
        let (mut lo, mut hi, mut sum) = (f32::MAX, f32::MIN, 0.0f64);
        let n = 1_000_000;
        for i in 0..n {
            // sweep phase incommensurately with the partial ratio
            let v = ClockLfo::at(i as f32 * 0.0007).value();
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v as f64;
        }
        assert!(lo >= 0.0, "LFO commands a negative delay: {lo}");
        assert!(hi <= 1.0, "LFO overshoots full depth: {hi}");
        assert!(
            lo < 0.02 && hi > 0.98,
            "LFO should use its full span: {lo}..{hi}"
        );
        let mean = sum / n as f64;
        assert!(
            (mean - 0.5).abs() < 0.01,
            "LFO mean must sit at half depth, got {mean}"
        );
    }

    /// The clock sweep is continuous across every cycle wrap: over a long
    /// run, no single sample moves the LFO by more than the steepest slope
    /// its two sines can reach. The shared-phase version stepped by ~0.15
    /// once per cycle.
    #[test]
    fn the_clock_lfo_never_steps() {
        let rate = 0.6f32;
        let turns = rate / 48000.0;
        let max_slope = PI * turns * (1.0 + LFO_PARTIAL_RATIO) * 0.5;
        let mut lfo = ClockLfo::at(0.93);
        let mut prev = lfo.value();
        for _ in 0..48000 * 10 {
            lfo.advance(turns);
            let v = lfo.value();
            assert!(
                (v - prev).abs() <= max_slope * 1.01 + 1e-6,
                "clock LFO stepped by {} in one sample",
                (v - prev).abs()
            );
            prev = v;
        }
    }

    /// ...and both channels of a running chorus must therefore agree on
    /// mean delay. Measured on the voice state, which is what the delay
    /// read actually uses.
    #[test]
    fn the_two_channels_share_one_mean_delay() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::I);
        chorus.set_depth(1.0);
        // Drive both channels' phase accumulators exactly as process does,
        // and integrate the delay each one commands.
        let (mut sum_l, mut sum_r) = (0.0f64, 0.0f64);
        let n = 480_000;
        for _ in 0..n {
            let v = &mut chorus.voices[0];
            v.lfo_left.advance(v.rate_left / 48000.0);
            v.lfo_right.advance(v.rate_right / 48000.0);
            sum_l += v.lfo_left.value() as f64;
            sum_r += v.lfo_right.value() as f64;
        }
        let (mean_l, mean_r) = (sum_l / n as f64, sum_r / n as f64);
        assert!(
            (mean_l - mean_r).abs() < 0.01,
            "standing L/R mean-delay offset: {mean_l} vs {mean_r}"
        );
    }

    /// Throwing the switch on or off mid-note fades the chorus in or out
    /// instead of stepping, and a chorus switched back on never replays
    /// the audio its line held when it was switched off.
    #[test]
    fn switching_fades_and_never_replays_old_audio() {
        let sr = 48000.0;
        let mut chorus = Chorus::new(sr);
        let sine = |n: usize| (std::f32::consts::TAU * 220.0 * n as f32 / sr).sin() * 0.5;
        let (mut p1, mut p2) = (0.0f32, 0.0f32);
        let (mut steady, mut switched) = (0.0f32, 0.0f32);
        for n in 0..48000 {
            if n == 12000 {
                chorus.set_mode(ChorusMode::II);
            }
            if n == 36000 {
                chorus.set_mode(ChorusMode::Off);
            }
            let (y, _) = chorus.process(sine(n), sine(n));
            let d2 = (y - 2.0 * p1 + p2).abs();
            (p2, p1) = (p1, y);
            if (2000..11000).contains(&n) {
                steady = steady.max(d2);
            } else if (12000..12500).contains(&n) || (36000..36500).contains(&n) {
                switched = switched.max(d2);
            }
        }
        assert!(
            switched < 3.0 * steady,
            "switch step {switched} vs sine {steady}"
        );

        // Silence for a while, then back on: nothing but hiss comes out
        for _ in 0..48000 {
            chorus.process(0.0, 0.0);
        }
        chorus.set_mode(ChorusMode::II);
        let ghost = (0..4800)
            .map(|_| chorus.process(0.0, 0.0).0.abs())
            .fold(0.0f32, f32::max);
        assert!(
            ghost < 0.01,
            "re-engaged chorus replayed old audio: {ghost}"
        );
    }

    /// `count` samples of a sine that is only sent, from sample `n` on, and
    /// the largest second difference in what comes out.
    fn send_sine(chorus: &mut Chorus, hz: f32, n: &mut usize, last: &mut [f32; 2], count: usize) -> f32 {
        let mut step = 0.0f32;
        for _ in 0..count {
            // (whole periods in 2400 samples: five at 100 Hz, eleven at 220)
            let x = (std::f32::consts::TAU * hz * (*n % 2400) as f32 / 48000.0).sin() * 0.5;
            let (y, _) = chorus.process_with_send(0.0, 0.0, x, x);
            step = step.max((y - 2.0 * last[0] + last[1]).abs());
            *last = [y, last[0]];
            *n += 1;
        }
        step
    }

    /// The switch fades what the tracks send as it fades the bus, off and on
    /// again under a held note, also with the bus kept dry (`chorus_mix 0`).
    /// At 100 Hz the rounds in the line add up, so that emptying it would show.
    #[test]
    fn the_sends_fade_with_the_switch() {
        for (mix, hz, place) in (0..40).map(|i| ([0.0, 0.8][i / 20], [100.0, 220.0][i / 10 % 2], i % 10)) {
            let mut chorus = Chorus::new(48000.0);
            chorus.set_hiss(0.0);
            let (mut n, mut last) = (0, [0.0; 2]);
            chorus.set_mode(ChorusMode::II);
            chorus.set_mix(mix);
            send_sine(&mut chorus, hz, &mut n, &mut last, 4800);
            let steady = send_sine(&mut chorus, hz, &mut n, &mut last, 24_000 + place * 1009);
            assert!(steady > 1e-4, "nothing is heard: {steady}");
            chorus.set_mode(ChorusMode::Off);
            let off = send_sine(&mut chorus, hz, &mut n, &mut last, 4800);
            let emptied = send_sine(&mut chorus, hz, &mut n, &mut last, 19_200);
            assert_eq!(last, [0.0; 2], "off, and still heard");
            chorus.set_mode(ChorusMode::II);
            chorus.set_mix(mix);
            let on = send_sine(&mut chorus, hz, &mut n, &mut last, 4800);
            // (a glide sets in with a corner of its own, up to twice as sharp)
            assert!(
                off < 4.0 * steady && emptied < 0.2 * steady && on < 4.0 * steady,
                "mix {mix}, {hz} Hz, place {place}: {off} going off, {emptied} at its end, {on} coming on; steady {steady}"
            );
        }
    }

    /// Switched off, the line forgets what was sent, and the next note after
    /// a silence is sent in full from its first sample.
    #[test]
    fn a_switched_off_line_keeps_no_sends() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_hiss(0.0);
        let (mut n, mut last) = (0, [0.0; 2]);
        chorus.set_mode(ChorusMode::II);
        chorus.set_mix(0.0);
        send_sine(&mut chorus, 220.0, &mut n, &mut last, 9600);
        chorus.set_mode(ChorusMode::Off);
        send_sine(&mut chorus, 220.0, &mut n, &mut last, 24_000);
        chorus.set_mode(ChorusMode::II);
        chorus.set_mix(0.0);
        let old = (0..4800).map(|_| chorus.process(0.0, 0.0).0.abs()).fold(0.0, f32::max);
        assert_eq!(old, 0.0, "it played old audio");
        // What the first sample of a send leaves in the line
        let first = |c: &mut Chorus| {
            c.process_with_send(0.0, 0.0, 0.5, 0.5);
            c.buffer_left[(c.index + c.size - 1) % c.size]
        };
        let mut fresh = Chorus::new(48000.0);
        fresh.set_mode(ChorusMode::II);
        assert_eq!(first(&mut chorus), first(&mut fresh), "the note lost its attack");
    }

    /// A held sine through the chorus, on the bus or as a send, while the
    /// modes in `turns` come in at their samples. The largest second
    /// difference around the changes (from the second one on), and the
    /// largest elsewhere.
    fn held_note(turns: &[(usize, ChorusMode)], send: bool) -> (f32, f32, Chorus) {
        let sr = 48000.0;
        let mut chorus = Chorus::new(sr);
        let (first, last) = (turns[1].0, turns[turns.len() - 1].0);
        let (mut p1, mut p2) = (0.0f32, 0.0f32);
        let (mut steady, mut changing) = (0.0f32, 0.0f32);
        for n in 0..last + 48000 {
            for &(_, mode) in turns.iter().filter(|t| t.0 == n) {
                chorus.set_mode(mode);
            }
            let x = (std::f32::consts::TAU * 220.0 * n as f32 / sr).sin() * 0.5;
            let (y, _) = if send {
                chorus.process_with_send(0.0, 0.0, x, x)
            } else {
                chorus.process(x, x)
            };
            let d2 = (y - 2.0 * p1 + p2).abs();
            (p2, p1) = (p1, y);
            if (first..last + 4800).contains(&n) {
                changing = changing.max(d2);
            } else if n >= 9600 {
                steady = steady.max(d2);
            }
        }
        (changing, steady, chorus)
    }

    /// One mode after another under a held note glides from the old voices to
    /// the new. They used to change places within one sample, and each reads
    /// the line at a delay of its own: a pop. How loud depends on where the
    /// sweep stands, hence ten places along it.
    #[test]
    fn a_new_mode_under_a_held_note_does_not_pop() {
        use ChorusMode::*;
        for (from, to) in [(II, I), (I, III)] {
            for send in [false, true] {
                for at in (0..10).map(|n| 24000 + n * 9001) {
                    let (changing, steady, _) = held_note(&[(0, from), (at, to)], send);
                    assert!(
                        changing < 3.0 * steady,
                        "{from:?} to {to:?} at {at}, send {send}: {changing} vs {steady}"
                    );
                }
            }
        }
    }

    /// Two more changes while the first still glides (a switch swept by a
    /// hand or a lane) don't pop either, and the last mode asked for stays.
    #[test]
    fn the_last_mode_asked_for_stays() {
        use ChorusMode::*;
        for at in (0..10).map(|n| 24000 + n * 9001) {
            let turns = [(0, II), (at, I), (at + 240, III), (at + 480, IV)];
            let (changing, steady, chorus) = held_note(&turns, false);
            assert!(changing < 3.0 * steady, "at {at}: {changing} vs {steady}");
            assert_eq!(chorus.voices.len(), 4, "mode IV has four voices");
            assert!(chorus.leaving.is_empty() && chorus.waiting.is_empty());
        }
    }

    /// The rate and depth knobs turn the voices of the mode asked for last,
    /// also when it still waits for a fade to end: turned before the changes,
    /// or while it waits.
    #[test]
    fn the_knobs_reach_a_mode_that_waits() {
        use ChorusMode::*;
        for turned in [4800, 10_080] {
            let mut chorus = Chorus::new(48000.0);
            for n in 0..14_400 {
                match n {
                    0 => chorus.set_mode(II),
                    9600 => chorus.set_mode(I),
                    9840 => chorus.set_mode(IV),
                    _ => {}
                }
                if n == turned {
                    chorus.set_rate(4.0);
                    chorus.set_depth(0.9);
                }
                chorus.process(0.1, 0.1);
            }
            assert_eq!(chorus.voices.len(), 4, "mode IV has four voices");
            for v in &chorus.voices {
                // (as in `rate_and_depth_knobs_survive_a_mode_switch`)
                assert!((0.0081..=0.0099).contains(&v.depth), "turned at {turned}: depth {}", v.depth);
                assert!(
                    (3.6..=4.4).contains(&v.rate_left) && (3.6..=4.4).contains(&v.rate_right),
                    "turned at {turned}: rates {} and {}",
                    v.rate_left,
                    v.rate_right
                );
            }
        }
    }

    /// The hiss trim scales the BBD floor and nothing else: unit trim is the
    /// untouched chip, half trim is 6 dB down, zero is a silent line.
    #[test]
    fn hiss_trim_scales_only_the_floor() {
        let floor = |hiss: Option<f32>| {
            let mut chorus = Chorus::new(48000.0);
            chorus.set_mode(ChorusMode::II);
            if let Some(h) = hiss {
                chorus.set_hiss(h);
            }
            let out: Vec<f32> = (0..96000).map(|_| chorus.process(0.0, 0.0).0).collect();
            let tail = &out[48000..];
            (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
        };
        let untouched = floor(None);
        assert!(untouched > 0.0, "the nominal chip must hiss");
        assert_eq!(floor(Some(1.0)), untouched, "unit trim must be the chip as modeled");
        let half = 20.0 * (floor(Some(0.5)) / untouched).log10();
        assert!((half + 6.02).abs() < 0.1, "half trim should sit 6 dB down, got {half:.2}");
        assert_eq!(floor(Some(0.0)), 0.0, "zero trim is a silent line");
    }

    #[test]
    fn off_is_transparent() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::Off);
        for n in 0..1000 {
            let x = (n as f32 * 0.03).sin() * 0.8;
            let (l, r) = chorus.process(x, x);
            assert_eq!(l, x);
            assert_eq!(r, x);
        }
    }

    /// The depth knob is 0..1 and must map to a few milliseconds of LFO
    /// swing, never past the delay buffer (it used to be taken as seconds).
    #[test]
    fn full_depth_stays_bounded() {
        let mut chorus = Chorus::new(48000.0);
        chorus.set_mode(ChorusMode::IV);
        chorus.set_rate(6.0);
        chorus.set_depth(1.0);
        let mut peak = 0.0f32;
        for n in 0..96000 {
            let x = (2.0 * PI * 440.0 * n as f32 / 48000.0).sin() * 0.5;
            let (l, r) = chorus.process(x, x);
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0.1 && peak <= 1.0, "peak out of range: {peak}");
    }
}

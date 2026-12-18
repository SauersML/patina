// One channel's strip on the desk: its inserts, fader, duck, compressor, pan and
// sends in signal order (`ahead_of_the_fader`, `strip_one`, `behind_the_fader`),
// and how a song sets them. voice_manager.rs plays the channels into it.

use super::{ChannelMap, Tap, VoiceManager, MIX_CHANNEL};
use crate::drums::DrumVoice;
use crate::oscillator::PROGRAM_V;
use crate::sampler::slot_for_channel;

/// One track's mixer strip, in signal order: the inserts (EQ, the drive
/// stage, the three bands of `ott=`, the filter), the fader (`gain`, times
/// the duck and the volume shaper), the strip compressor, `pan`, and the sends into the spring,
/// echo, reverb and chorus. `duck` is the sidechain: a key trigger (every
/// kick, or the notes of the track named by `duck_from=`) runs the
/// envelope through attack, hold and release, and the strip's gain dips
/// by `duck * env`. With several keys, each as deep as it says, the
/// deepest counts at every moment.
#[derive(Clone)]
pub struct ChannelMix {
    pub gain: f32,
    pub pan: f32,
    /// The sends into the spring, the echo, the reverb, the chorus and the
    /// granular send engine: where they are set, and where they stand on
    /// their way there.
    pub(super) sends: [f32; 5],
    pub(super) cur_sends: [f32; 5],
    /// Samples until every send has arrived; at 0 they stand where they are
    /// set.
    pub(super) gliding: u32,
    /// When a note last started on this track, or on one of this bus's, in
    /// samples rendered.
    struck: u64,
    /// A guitar or a violin plays here, or on this bus. Its strokes are sent
    /// ahead of their beat, so the desk can't tell when one starts, and the
    /// sends jump.
    pub(super) strokes: bool,
    pub duck: f32,
    /// It has a key, or something has fired its duck. Until then the envelope
    /// rests at 0, and so does `dip`, whatever `duck` says.
    ducks: bool,
    duck_times: DuckTimes,
    /// The level, dBFS, from which a `.level` key dips all the way.
    pub(super) duck_level: f32,
    pub(super) cur_gain: f32,
    pub(super) cur_pan: f32,
    /// Fired by the kick, the listed hits, and every key at full depth.
    duck_env: DuckEnv,
    /// Nothing has sounded on this channel yet. While that holds, a fader,
    /// pan or send move lands where it is set instead of gliding there from
    /// unity: the de-zipper is for moves under sound, and gliding from 1
    /// let a kit track's first hit (`gain=0.2`, or `gain=0` meant to mute
    /// it) through at full level. A strip first set after its channel has
    /// played still glides from unity, where the channel stood.
    pub(super) fresh: bool,
    /// What it takes off the gain this sample, worked out once by
    /// `advance_duck`: `duck` times the deepest envelope with no band.
    pub(super) dip: f32,
    /// What keys the duck: none = every kit's kick.
    pub(super) duck_keys: Vec<KeyedDuck>,
    /// The strip in parts, if a key names a band: it takes `dip` off too.
    duck_split: Option<Box<crate::inserts::SplitDuck>>,
    /// `duck_at=` hits key it (the song's DuckHit events), so the kick
    /// does not unless `duck_from=` asks.
    pub(super) duck_listed: bool,
    /// The strip's own compressor (`comp=`), out when None.
    pub(super) comp: Option<Box<crate::buscomp::BusComp>>,
    /// Where it waits while it is out: a lane or a macro may bring it back
    /// while the song plays, when nothing may ask for memory.
    comp_spare: Option<Box<crate::buscomp::BusComp>>,
    /// Its threshold (0 = out) and any knob a song has turned on it.
    pub(super) comp_threshold: f32,
    comp_knobs: StripCompKnobs,
    eq: Option<Box<crate::inserts::Eq3>>,
    dist: Option<Box<crate::inserts::Dist>>,
    ott: crate::inserts::Ott,
    pub(super) filter: Option<Box<crate::inserts::StripFilter>>,
    /// The tempo-synced volume shaper (`shape=`) and its smoothed gain.
    pub(super) shaper: Option<Box<(crate::inserts::Shaper, f32)>>,
    shape_depth: f32,
    shape_k: f32,
    /// This sample's voice cards on the channel, summed: a strip with a
    /// stateful insert processes the channel's mix once a sample (see
    /// `ChannelMix::stateful`), and `voice_fed` marks it a voice channel
    /// so it runs on through silence and lets its tails ring out.
    pub(super) voice_sum: (f32, f32),
    pub(super) voice_fed: bool,
    /// The worn cassette the part comes off (worn.rs), ahead of every insert.
    worn: Option<Box<crate::worn::Worn>>,
    /// The glitch insert (glitch.rs: beat repeat, reverse, tape stop),
    /// first of the inserts; None until a song touches it.
    pub(super) glitch: Option<Box<crate::glitch::Glitch>>,
    /// Cross-track routing (xmod.rs): the tap this strip lends, and the
    /// FM, filter FM, ring and feed its own routes bring it. None unless
    /// a route touches the strip.
    pub(super) xmod: Option<Box<crate::xmod::StripXmod>>,
    /// The granular engine (granular.rs), after the glitch insert.
    pub(super) gran: Option<Box<crate::granular::Granular>>,
    /// The spectral inserts (spectral_fx.rs), after the grains, and the
    /// morph source's sound this sample (see `VoiceManager::taps`).
    spec: Option<Box<crate::spectral_fx::SpectralFx>>,
    pub(super) side: (f32, f32),
    /// Binaural placement (binaural.rs), in place of the pan.
    bin: Option<Box<crate::binaural::Binaural>>,
    /// The body the track sounds inside (`body=glass`), if any.
    pub(super) body: Option<Box<crate::body::Body>>,
    /// Turns an s down (`deess=`), behind the compressor.
    deess: crate::deess::DeEss,
    /// The stereo image (`stereo=`), before the pan; out until set.
    image: Option<Box<crate::inserts::Imager>>,
    /// ...and no side below a frequency (`mono_below=`).
    mono_below: crate::inserts::MonoBelow,
    /// Runs through silence like a strip with a ringing insert, for an
    /// engine that stands in for the desk (`hold_strip_open`).
    pub(super) held_open: bool,
    /// Someone has fetched the strip to put an insert on it (`strip_mut`).
    /// Until then it has none, and no sample asks after them one by one.
    pub(super) inserts: bool,
}

/// The duck envelope's stage. Release is where it rests (decaying toward
/// 0); a trigger with no attack and no hold snaps to full and releases
/// from the very next sample, exactly the original kick duck.
#[derive(Clone, Copy, PartialEq)]
enum DuckStage {
    Attack,
    Hold,
    Release,
}

/// The times all of a strip's duck envelopes keep.
#[derive(Clone, Copy)]
pub(super) struct DuckTimes {
    /// Rise per sample (0 = it snaps to full, the kick duck's original
    /// behavior).
    pub(super) attack_step: f32,
    /// Samples it holds at full before it releases.
    pub(super) hold: u32,
    pub(super) decay: f32,
}

#[derive(Clone, Copy)]
pub(super) struct DuckEnv {
    pub(super) level: f32,
    stage: DuckStage,
    hold_left: u32,
}

impl DuckEnv {
    pub(super) fn new() -> Self {
        Self { level: 0.0, stage: DuckStage::Release, hold_left: 0 }
    }

    /// A key trigger: run the envelope from where it stands.
    pub(super) fn trigger(&mut self, times: DuckTimes) {
        if times.attack_step > 0.0 {
            self.stage = DuckStage::Attack;
        } else {
            self.level = 1.0;
            self.start_hold(times);
        }
    }

    fn start_hold(&mut self, times: DuckTimes) {
        if times.hold > 0 {
            self.stage = DuckStage::Hold;
            self.hold_left = times.hold;
        } else {
            self.stage = DuckStage::Release;
        }
    }

    /// One sample.
    #[inline]
    fn advance(&mut self, times: DuckTimes) {
        match self.stage {
            DuckStage::Release => {
                self.level = crate::smoothing::flush(self.level * times.decay);
            }
            DuckStage::Attack => {
                self.level += times.attack_step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.start_hold(times);
                }
            }
            DuckStage::Hold => {
                if self.hold_left > 0 {
                    self.hold_left -= 1;
                } else {
                    self.stage = DuckStage::Release;
                    self.level *= times.decay;
                }
            }
        }
    }

    /// One sample behind a level instead of a trigger: down with it as fast
    /// as the attack lets it (`quickest` a sample if there is none), and up
    /// again after the hold, at the release.
    #[inline]
    pub(super) fn follow(&mut self, to: f32, quickest: f32, times: DuckTimes) {
        if to >= self.level {
            let step = if times.attack_step > 0.0 { times.attack_step } else { quickest };
            self.level = (self.level + step).min(to);
            self.hold_left = times.hold;
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
        } else {
            self.level = crate::smoothing::flush(self.level * times.decay).max(to);
        }
    }
}

/// One of a strip's sidechain keys at work.
#[derive(Clone)]
pub(super) struct KeyedDuck {
    pub(super) key: DuckKey,
    /// Its own envelope, unless it dips the whole strip all the way: then it
    /// fires the strip's. A level always has its own, to follow.
    env: Option<DuckEnv>,
    pub(super) ear: Ear,
}

/// What a key listens to: note-ons, or its channel's raw output (read from
/// the channel's tap, one sample late).
#[derive(Clone)]
pub(super) enum Ear {
    Notes,
    /// `duck_from=TRACK.onset`
    Onset(Box<crate::inserts::OnsetDetector>),
    /// `duck_from=TRACK.level`
    Level(crate::inserts::LevelKey),
}

/// One of a strip's sidechain keys (`duck_from=`): the note-ons of one
/// channel, optionally only one drum voice or one note of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckKey {
    pub channel: u16,
    pub filter: KeyFilter,
    /// Its share of the strip's `duck=` (over 0, to 1), however hard the
    /// note is struck.
    pub depth: f32,
    /// What of the strip it dips, from and to in Hz (0 and infinity: an open
    /// end); None is all of it.
    pub band: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyFilter {
    Any,
    Note(u8),
    Drum(DrumVoice),
    /// The channel's audio, not its notes: an onset detector on its raw
    /// output (`duck_from=TRACK.onset`).
    Onset,
    /// How loud that audio is (`duck_from=TRACK.level`).
    Level,
}

impl DuckKey {
    pub(super) fn hears(&self, channel: u16, note: u8) -> bool {
        channel == self.channel
            && match self.filter {
                KeyFilter::Any => true,
                KeyFilter::Note(n) => n == note,
                KeyFilter::Drum(v) => DrumVoice::for_note(note) == Some(v),
                KeyFilter::Onset | KeyFilter::Level => false,
            }
    }
}

/// The bus compressor's knobs as a song has set them on one strip's
/// compressor (`automate drums.comp_ratio`); None keeps the strip's
/// channel-compressor voicing (see `ChannelMix::apply_comp`).
#[derive(Clone, Copy, Default)]
struct StripCompKnobs {
    /// N:1.
    ratio: Option<f32>,
    pub(super) attack: Option<usize>,
    pub(super) release: Option<usize>,
    makeup: Option<f32>,
    mix: Option<f32>,
    sc_hpf: Option<f32>,
}

/// A send set this soon after a note's start belongs to that note, s. (A note
/// goes out ahead of its beat where it plays off a worn tape, by 27 ms at most
/// for its track's and as much again for its bus's.)
const WITH_A_NOTE_S: f32 = 0.06;
/// How long a send glides, s: twelve times the glide's time constant. Before
/// that `f32` has stopped getting nearer, 90 dB under the send, and it lands.
const SEND_GLIDE_S: f32 = 0.25;

/// Take the glitch from `there`, or the stages that this one doesn't have.
pub(super) fn take_glitch(here: &mut Option<Box<crate::glitch::Glitch>>, there: &mut Option<Box<crate::glitch::Glitch>>) {
    if here.is_none() {
        std::mem::swap(here, there);
    } else if let (Some(here), Some(there)) = (here, there) {
        here.take_missing(there);
    }
}

impl ChannelMix {
    pub(super) fn new(sample_rate: f32) -> Self {
        ChannelMix {
            gain: 1.0,
            pan: 0.0,
            sends: [0.0; 5],
            cur_sends: [0.0; 5],
            gliding: 0,
            struck: 0,
            strokes: false,
            duck: 0.0,
            ducks: false,
            duck_times: DuckTimes {
                attack_step: 0.0,
                hold: 0,
                decay: duck_decay_for(0.18, sample_rate),
            },
            duck_level: crate::inserts::LevelKey::FULL_DB,
            cur_gain: 1.0,
            cur_pan: 0.0,
            duck_env: DuckEnv::new(),
            dip: 0.0,
            fresh: true,
            duck_keys: Vec::new(),
            duck_split: None,
            duck_listed: false,
            comp: None,
            comp_spare: None,
            comp_threshold: 0.0,
            comp_knobs: StripCompKnobs::default(),
            eq: None,
            dist: None,
            ott: crate::inserts::Ott::new(sample_rate),
            filter: None,
            shaper: None,
            shape_depth: 1.0,
            shape_k: crate::smoothing::approach(0.002, sample_rate),
            voice_sum: (0.0, 0.0),
            voice_fed: false,
            worn: None,
            glitch: None,
            xmod: None,
            gran: None,
            spec: None,
            side: (0.0, 0.0),
            bin: None,
            body: None,
            image: None,
            mono_below: crate::inserts::MonoBelow::new(sample_rate),
            deess: crate::deess::DeEss::new(sample_rate),
            held_open: false,
            inserts: false,
        }
    }

    /// False: nothing that `stateful` or `rings_on` asks after is there.
    #[inline]
    fn may_have_inserts(&self) -> bool {
        #[cfg(test)]
        assert!(self.inserts || self.comp.is_none() && !self.any_that_ring(), "an insert came in by `plain_strip`");
        self.inserts
    }

    /// Set a send (in `sends`' order) at the sample `now`. Under a held sound
    /// it glides, or the room would ring with the click. Set together with a
    /// note it lands: that note's attack is what a throw on the beat is for,
    /// and it covers the step. (A legato note has none; there it just jumps.)
    pub(super) fn set_send(&mut self, i: usize, value: f32, now: u64, sample_rate: f32) {
        self.sends[i] = value;
        let since = now.saturating_sub(self.struck) as f32;
        if self.fresh || self.strokes || since < WITH_A_NOTE_S * sample_rate {
            self.cur_sends[i] = value;
        } else if self.cur_sends[i] != value {
            self.gliding = (SEND_GLIDE_S * sample_rate) as u32;
        }
    }

    /// A note starts at the sample `now`: a send still on its way lands.
    pub(super) fn land_sends(&mut self, now: u64) {
        self.struck = now;
        self.cur_sends = self.sends;
        self.gliding = 0;
    }

    /// Take the inserts from `with` that are missing here, as they were built.
    pub(super) fn take_missing(&mut self, with: &mut ChannelMix) {
        fn take<T>(here: &mut Option<T>, there: &mut Option<T>) {
            if here.is_none() {
                std::mem::swap(here, there);
            }
        }
        take(&mut self.eq, &mut with.eq);
        take(&mut self.dist, &mut with.dist);
        take(&mut self.filter, &mut with.filter);
        take(&mut self.image, &mut with.image);
        take_glitch(&mut self.glitch, &mut with.glitch);
        if self.comp.is_none() {
            let one = if with.comp.is_some() { &mut with.comp } else { &mut with.comp_spare };
            take(&mut self.comp_spare, one);
        }
        self.inserts |= with.inserts;
    }

    #[cfg(test)]
    pub(crate) fn has_built(&self) -> bool {
        let glitch = self.glitch.as_ref().is_some_and(|g| g.stages().contains(&true));
        self.eq.is_some() || self.dist.is_some() || self.filter.is_some() || self.image.is_some() || self.comp_spare.is_some() || glitch
    }

    /// Put the strip's compressor in at `threshold` dBFS (0 = out).
    fn set_comp(&mut self, threshold: f32, sample_rate: f32) {
        self.comp_threshold = threshold;
        self.apply_comp(sample_rate);
    }

    /// (Re)voice the strip compressor. Unless a song turns its knobs, the
    /// voicing is a channel compressor on a drum loop: 4:1 with the fastest
    /// attack (0.1 ms) so it catches the hits' peaks — a drum's peak lives in
    /// its first millisecond, and anything slower lets it through while the
    /// body is clamped, which makes the part spikier, not denser (measured:
    /// 1 ms raised a 909 loop's crest from 11.6 to 15.5 dB) — program-
    /// dependent release so the room and tails come back up between hits,
    /// and make-up for about a third of the threshold. Every setter it
    /// calls stores a value (set_makeup is guarded), so re-asserting is
    /// free.
    fn apply_comp(&mut self, sample_rate: f32) {
        let threshold = self.comp_threshold;
        if threshold >= -0.01 {
            self.comp_spare = self.comp.take().or(self.comp_spare.take());
            return;
        }
        let k = self.comp_knobs;
        let comp = self
            .comp
            .get_or_insert_with(|| {
                let new = crate::buscomp::BusComp::new(sample_rate);
                match self.comp_spare.take() {
                    Some(mut spare) => {
                        *spare = new;
                        spare
                    }
                    None => Box::new(new),
                }
            });
        comp.set_threshold(threshold);
        comp.set_ratio_value(k.ratio.unwrap_or(crate::buscomp::RATIOS[1]));
        comp.set_attack(k.attack.unwrap_or(0));
        comp.set_release(k.release.unwrap_or(4));
        comp.set_makeup(k.makeup.unwrap_or((-threshold * 0.33).min(12.0)));
        if let Some(mix) = k.mix {
            comp.set_mix(mix);
        }
        if let Some(hz) = k.sc_hpf {
            comp.set_sc_hpf(hz);
        }
        comp.set_engaged(true);
    }

    /// The strip holds an insert with memory (an EQ's filters, the drive
    /// stage's antialiasing and hold, the compressor's detector, the
    /// glitch insert's recorded slice). Such a
    /// strip must hear its channel's mix once a sample: run per voice
    /// card, as a plain strip is, its state would advance once per card
    /// and mix the cards' samples (a 4-note chord drove an EQ's biquad at
    /// four times the rate; a sample-rate reducer held one card's sample
    /// for all of them, +2.5 dB), and its nonlinearity would distort each
    /// note alone instead of the chord.
    pub(super) fn stateful(&self) -> bool {
        self.may_have_inserts() && (self.comp.is_some() || self.any_that_ring())
    }

    /// The inserts that keep sounding after their input stops (filters
    /// ringing, a recorded slice, a grain cloud, a routed feedback loop):
    /// a sampler slot's strip with one runs on through the slot's silence.
    pub(super) fn rings_on(&self) -> bool {
        self.may_have_inserts() && self.any_that_ring()
    }

    fn any_that_ring(&self) -> bool {
        self.held_open
            || self.duck_split.is_some()
            || self.eq.is_some()
            || self.dist.is_some()
            || self.ott.is_active()
            || self.filter.is_some()
            || self.worn.is_some()
            || self.glitch.is_some()
            || self.xmod.is_some()
            || self.gran.is_some()
            || self.spec.is_some()
            || self.bin.is_some()
            || self.body.is_some()
            || self.image.is_some()
            || self.mono_below.is_active()
            || self.deess.is_active()
    }

    /// The kick, or a listed hit: the strip's duck fires.
    pub(super) fn trigger_duck(&mut self) {
        self.ducks = true;
        self.duck_env.trigger(self.duck_times);
    }

    /// Fire the duck of every key that `hears`.
    #[inline]
    pub(super) fn key_duck(&mut self, mut hears: impl FnMut(&mut KeyedDuck) -> bool) {
        for k in &mut self.duck_keys {
            if hears(k) {
                k.env.as_mut().unwrap_or(&mut self.duck_env).trigger(self.duck_times);
            }
        }
    }

    /// One sample of the duck envelopes.
    #[inline]
    pub(super) fn advance_duck(&mut self) {
        if !self.ducks {
            return;
        }
        self.duck_env.advance(self.duck_times);
        for k in &mut self.duck_keys {
            match (&mut k.env, &k.ear) {
                (Some(env), Ear::Level(source)) => env.follow(source.depth, source.quickest, self.duck_times),
                (Some(env), _) => env.advance(self.duck_times),
                (None, _) => {}
            }
        }
        self.dip = self.duck * self.duck_dip();
        // ...and in each band the deepest of those that reach it
        if let Some(split) = self.duck_split.as_mut() {
            split.set_all(1.0 - self.dip);
            for k in &self.duck_keys {
                if let (Some(env), Some(band)) = (&k.env, k.key.band) {
                    split.dip(band, self.duck * k.key.depth * env.level);
                }
            }
        }
    }

    /// How far the whole strip is ducked, 0..1 of its `duck`: the deepest key
    /// with no band.
    #[inline]
    pub(super) fn duck_dip(&self) -> f32 {
        self.duck_keys.iter().fold(self.duck_env.level, |dip, k| match &k.env {
            Some(env) if k.key.band.is_none() => dip.max(k.key.depth * env.level),
            _ => dip,
        })
    }

    /// One sample of the volume shaper at song beat `beat`.
    #[inline]
    pub(super) fn advance_shaper(&mut self, beat: f64) {
        if let Some(sh) = self.shaper.as_mut() {
            let target = 1.0 - self.shape_depth * (1.0 - sh.0.level(beat));
            sh.1 += (target - sh.1) * self.shape_k;
        }
    }
}

pub(super) fn duck_decay_for(release_secs: f32, sample_rate: f32) -> f32 {
    (-1.0 / (release_secs.max(0.01) * sample_rate)).exp()
}

/// The effect-send buses, accumulated in volts like the main bus.
#[derive(Clone, Copy, Default)]
pub(super) struct SendBus {
    pub(super) spring: (f32, f32),
    pub(super) echo: (f32, f32),
    pub(super) reverb: (f32, f32),
    pub(super) chorus: (f32, f32),
    /// The granular send engine's input (read only when a song builds it)
    pub(super) gran: (f32, f32),
}

impl SendBus {
    pub(super) fn add(&mut self, o: &SendBus) {
        for (a, b) in [
            (&mut self.spring, o.spring),
            (&mut self.echo, o.echo),
            (&mut self.reverb, o.reverb),
            (&mut self.chorus, o.chorus),
            (&mut self.gran, o.gran),
        ] {
            a.0 += b.0;
            a.1 += b.1;
        }
    }
}

/// Strips run in volts; thresholds and drive are dBFS at the bus (after the
/// summing amp converts volts to sample units at unity volume). Detecting in
/// volts read every part ~20 dB hot.
pub(super) const TO_BUS: f32 = 0.7 / PROGRAM_V;

/// The inserts a strip's fader comes after.
fn ahead_of_the_fader(m: &mut ChannelMix, mut l: f32, mut r: f32) -> (f32, f32) {
    // A routed feed comes in and the ring modulator multiplies, ahead of
    // every insert (xmod.rs)
    if let Some(x) = m.xmod.as_mut() {
        (l, r) = x.input(l, r);
    }
    // The tape the part was recorded on, before anything the desk does
    if let Some(w) = m.worn.as_mut() {
        (l, r) = w.process(l, r);
    }
    // The glitch insert comes next, so everything else on the strip (EQ,
    // drive, fader, compressor, sends) hears the repeat, the reversal or
    // the stop, as a beat-repeat pedal patched into the channel would be
    if let Some(g) = m.glitch.as_mut() {
        (l, r) = g.process(l, r);
    }
    // ...then the grain cloud, which hears the glitch's output
    if let Some(g) = m.gran.as_mut() {
        (l, r) = g.process(l, r);
    }
    // ...then the spectral inserts, a frame late
    if let Some(s) = m.spec.as_mut() {
        (l, r) = s.process(l, r, m.side);
    }
    // ...then the body the track sounds inside (before the EQ and the
    // drive, as an instrument's body comes before the desk)
    if let Some(b) = m.body.as_mut() {
        (l, r) = b.process(l, r);
    }
    // The inserts sit before the fader, as on a console channel: the EQ,
    // then the drive stage (so the EQ shapes what distorts)
    if let Some(eq) = m.eq.as_mut() {
        if eq.is_active() {
            (l, r) = eq.process(l, r);
        }
    }
    if let Some(d) = m.dist.as_mut() {
        if d.is_active() {
            let (dl, dr) = d.process(l * TO_BUS, r * TO_BUS);
            (l, r) = (dl / TO_BUS, dr / TO_BUS);
        }
    }
    // (ahead of the fader and the duck, which it would undo)
    if m.ott.is_active() {
        let (ol, or) = m.ott.process(l * TO_BUS, r * TO_BUS);
        (l, r) = (ol / TO_BUS, or / TO_BUS);
    }
    if let Some(flt) = m.filter.as_mut() {
        if flt.is_active() {
            let (fl, fr) = flt.process(l * TO_BUS, r * TO_BUS);
            (l, r) = (fl / TO_BUS, fr / TO_BUS);
        }
    }
    // What this strip lends the tracks it drives: after the inserts,
    // before the fader
    if let Some(x) = m.xmod.as_mut() {
        x.tap = (l, r);
    }
    (l, r)
}

/// The inserts between a strip's fader and its pan.
fn behind_the_fader(m: &mut ChannelMix, mut l: f32, mut r: f32) -> (f32, f32) {
    // the strip's compressor sits after the fader and before pan and sends,
    // so the rooms hear the compressed part
    if let Some(c) = m.comp.as_mut() {
        let (cl, cr) = c.process(l * TO_BUS, r * TO_BUS);
        (l, r) = (cl / TO_BUS, cr / TO_BUS);
    }
    // (last of what shapes the tone, so it meets the s that the EQ, the
    // drive and the compressor made, and the rooms hear it tamed)
    if m.deess.is_active() {
        (l, r) = m.deess.process(l, r);
    }
    // the image comes before the pan and the sends: a widened part fills
    // the rooms as wide as it sounds dry
    if let Some(im) = m.image.as_mut() {
        (l, r) = im.process(l, r);
    }
    if m.mono_below.is_active() {
        (l, r) = m.mono_below.process(l, r);
    }
    (l, r)
}

/// One strip, one stereo sample (see `strip`).
#[inline]
pub(super) fn strip_one(m: &mut ChannelMix, l: f32, r: f32, sends: &mut SendBus) -> (f32, f32) {
    let (mut l, mut r) = (l, r);
    // Not every track plays notes: a guitar and a violin send events, ahead
    // of their beat, and the voice box speaks. They have entered once they
    // are heard.
    m.fresh &= l == 0.0 && r == 0.0;
    if m.may_have_inserts() {
        (l, r) = ahead_of_the_fader(m, l, r);
    }
    let mut g = m.cur_gain;
    match m.duck_split.as_mut() {
        Some(split) => (l, r) = split.process(l, r),
        None => g *= 1.0 - m.dip,
    }
    if let Some(sh) = m.shaper.as_ref() {
        g *= sh.1;
    }
    let (mut l, mut r) = (l * g, r * g);
    if m.may_have_inserts() {
        (l, r) = behind_the_fader(m, l, r);
    }
    // A placed track goes to its point around the head instead of the
    // pan, and its sends hear the source at a constant level (the room
    // fills the same however far away it stands)
    let room = if let Some(b) = m.bin.as_mut() {
        let ((bl, br), room) = b.process(l, r);
        (l, r) = (bl, br);
        room
    } else {
        if m.cur_pan > 0.0 {
            l *= 1.0 - m.cur_pan;
        } else {
            r *= 1.0 + m.cur_pan;
        }
        (l, r)
    };
    let tap = |bus: &mut (f32, f32), amount: f32| {
        bus.0 += room.0 * amount;
        bus.1 += room.1 * amount;
    };
    let [spring, echo, reverb, chorus, gran] = m.cur_sends;
    tap(&mut sends.spring, spring);
    tap(&mut sends.echo, echo);
    tap(&mut sends.reverb, reverb);
    tap(&mut sends.chorus, chorus);
    tap(&mut sends.gran, gran);
    (l, r)
}

/// Pass one channel's contribution through its mixer strip: ducked gain,
/// constant-center balance pan, and taps into the send buses.
pub(super) fn strip(
    mixes: &mut ChannelMap<ChannelMix>,
    ch: u16,
    l: f32,
    r: f32,
    sends: &mut SendBus,
) -> (f32, f32) {
    match mixes.get_mut(&ch) {
        Some(m) => strip_one(m, l, r, sends),
        None => (l, r),
    }
}

impl VoiceManager {
    pub fn set_track_mix(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let sr = self.sample_rate;
        // one clamp, from the table row of whichever strip control this is
        let value = param.clamp(value);
        if let Some(knob) = crate::inserts::EqKnob::of_param(param) {
            // (the mix's own sits in the master chain, not on the desk)
            let eq: &mut crate::inserts::Eq3 = match channel {
                MIX_CHANNEL => &mut self.mix_eq,
                _ => {
                    let strip = self.strip_mut(channel);
                    strip.eq.get_or_insert_with(|| Box::new(crate::inserts::Eq3::new(sr)))
                }
            };
            eq.set(knob, value);
            return;
        }
        if param == P::ReverbSend {
            if let Some(voice) = self.aside.iter_mut().find(|a| a.0 == channel) {
                voice.1 = value;
                self.keep_aside();
                return;
            }
        }
        let now = self.samples_rendered;
        // (these build nothing; one missing here only has its strip asked)
        let plain = matches!(
            param,
            P::TrackGain
                | P::TrackPan
                | P::SpringSend
                | P::EchoSend
                | P::ReverbSend
                | P::ChorusSend
                | P::GranSend
                | P::DuckAmount
                | P::DuckRelease
                | P::DuckAttack
                | P::DuckHold
                | P::DuckLevel
                | P::ShapeDepth
                | P::ShapeSmooth
        );
        let m = match plain {
            true => self.plain_strip(channel),
            false => self.strip_mut(channel),
        };
        fn dist(m: &mut ChannelMix, sr: f32) -> &mut crate::inserts::Dist {
            m.dist
                .get_or_insert_with(|| Box::new(crate::inserts::Dist::new(sr)))
        }
        fn flt(m: &mut ChannelMix, sr: f32) -> &mut crate::inserts::StripFilter {
            m.filter
                .get_or_insert_with(|| Box::new(crate::inserts::StripFilter::new(sr)))
        }
        match param {
            P::TrackGain => {
                m.gain = value;
                if m.fresh {
                    m.cur_gain = value;
                }
            }
            P::TrackPan => {
                m.pan = value;
                if m.fresh {
                    m.cur_pan = value;
                }
            }
            P::TrackStereo => {
                // out (bit-identical) until a song moves it off 1
                if m.image.is_some() || value != 1.0 {
                    m.image
                        .get_or_insert_with(|| Box::new(crate::inserts::Imager::new(sr)))
                        .set_width(value);
                }
            }
            P::StereoFrom => {
                let at_once = m.fresh;
                if m.image.is_some() || value != 0.0 {
                    m.image
                        .get_or_insert_with(|| Box::new(crate::inserts::Imager::new(sr)))
                        .set_from(value, at_once);
                }
            }
            P::MonoBelow => m.mono_below.set(value, m.fresh),
            P::SpringSend => m.set_send(0, value, now, sr),
            P::EchoSend => m.set_send(1, value, now, sr),
            P::ReverbSend => m.set_send(2, value, now, sr),
            P::ChorusSend => m.set_send(3, value, now, sr),
            P::GranSend => m.set_send(4, value, now, sr),
            P::DuckAmount => m.duck = value,
            P::DuckRelease => m.duck_times.decay = duck_decay_for(value, sr),
            P::DuckAttack => {
                m.duck_times.attack_step = if value > 0.0 {
                    1.0 / (value * sr)
                } else {
                    0.0
                }
            }
            P::DuckHold => m.duck_times.hold = (value * sr).round() as u32,
            P::DuckLevel => m.duck_level = value,
            P::TrackComp | P::CompThreshold => m.set_comp(value, sr),
            P::CompRatio => {
                m.comp_knobs.ratio = Some(value);
                m.apply_comp(sr);
            }
            P::CompAttack => {
                m.comp_knobs.attack = Some(value.round() as usize);
                m.apply_comp(sr);
            }
            P::CompRelease => {
                m.comp_knobs.release = Some(value.round() as usize);
                m.apply_comp(sr);
            }
            P::CompMakeup => {
                m.comp_knobs.makeup = Some(value);
                m.apply_comp(sr);
            }
            P::CompMix => {
                m.comp_knobs.mix = Some(value);
                m.apply_comp(sr);
            }
            P::CompScHpf => {
                m.comp_knobs.sc_hpf = Some(value);
                m.apply_comp(sr);
            }
            P::ShapeDepth => m.shape_depth = value,
            P::ShapeSmooth => m.shape_k = crate::smoothing::approach(value, sr),
            P::Dist => dist(m, sr).set_amount(value),
            P::DistMode => dist(m, sr).set_mode(value),
            P::DistMix => dist(m, sr).set_mix(value),
            P::Ott => m.ott.set_amount(value, m.fresh),
            P::DeEss => m.deess.set(value, m.fresh),
            P::FltMode => flt(m, sr).set_mode(value),
            P::FltCutoff => flt(m, sr).set_cutoff(value),
            P::FltQ => flt(m, sr).set_q(value),
            P::FltDrive => flt(m, sr).set_drive(value),
            P::FltMix => flt(m, sr).set_mix(value),
            P::TrackWow | P::TrackFlutter | P::TrackAge | P::TrackHiss => {
                // out (bit-identical) until a song turns one up; a song's
                // machines are there from its start (`arm_worn`)
                if m.worn.is_none() && value > 0.0 {
                    self.arm_worn(channel, crate::worn::steps(1.0, 1.0));
                }
                if let Some(w) = &mut self.strip_mut(channel).worn {
                    w.set(param, value);
                }
            }
            P::XFm
            | P::XFilterFm
            | P::XRing
            | P::Feed
            | P::FeedTime
            | P::FeedTone
            | P::FeedLimit => m
                .xmod
                .get_or_insert_with(Default::default)
                .set(param, value, sr),
            _ => {}
        }
    }

    /// Turn a glitch knob (`stutter`, `reverse`, `tape_stop`) on a track's
    /// strip, or with channel 0 on the bus insert. A stutter and a stop
    /// start from the moment they engage, so their insert is built at the
    /// first value that engages one, and until then a lane's zeros cost
    /// nothing. The reverser plays back the slice before it engaged, so
    /// any value builds it, and a lane's opening 0 sets it listening.
    pub fn set_glitch(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let build = value != 0.0 || param == P::Reverse;
        let sr = self.sample_rate;
        let spb = 1.0 / self.beat_step;
        let slot = if channel == 0 || channel == MIX_CHANNEL {
            &mut self.bus_glitch
        } else {
            if !build && self.channel_mix.get(&channel).map_or(true, |m| m.glitch.is_none()) {
                return;
            }
            &mut self.strip_mut(channel).glitch
        };
        if !build && slot.is_none() {
            return;
        }
        let g = slot.get_or_insert_with(|| {
            let mut g = crate::glitch::Glitch::new(sr);
            g.set_tempo(spb);
            Box::new(g)
        });
        match param {
            P::Stutter => g.set_stutter(value),
            P::StutterHalve => g.set_stutter_halve(value),
            P::TapeStopCurve => g.set_tape_stop_curve(value),
            P::Reverse => g.set_reverse(value),
            P::TapeStop => g.set_tape_stop(value),
            _ => {}
        }
    }

    /// Put a track's (or a bus's) worn cassette on its strip, playing `steps`
    /// late (worn.rs). The song player does it before the first sample.
    pub fn arm_worn(&mut self, channel: u16, steps: u32) {
        let sr = self.sample_rate;
        let full = PROGRAM_V / 0.7;
        self.strip_mut(channel)
            .worn
            .get_or_insert_with(|| Box::new(crate::worn::Worn::new(sr, channel, steps, full)));
    }

    /// Build a channel's granular engine (channel 0: the bus engine;
    /// GRAN_SEND_CHANNEL: the send engine, open at full return) at its
    /// defaults, so it records from now on. The song player arms every
    /// channel a granular lane touches at the downbeat.
    pub fn arm_granular(&mut self, channel: u16) {
        use crate::granular::{Granular, GRAN_SEND_CHANNEL};
        let sr = self.sample_rate;
        if channel == GRAN_SEND_CHANNEL {
            self.send_gran.get_or_insert_with(|| Box::new(Granular::new_send(sr)));
            return;
        }
        let slot = if channel == 0 {
            &mut self.bus_gran
        } else {
            &mut self.strip_mut(channel).gran
        };
        slot.get_or_insert_with(|| Box::new(Granular::new(sr)));
    }

    /// The engine behind a granular channel, if built.
    fn granular_mut(&mut self, channel: u16) -> Option<&mut crate::granular::Granular> {
        match channel {
            0 => self.bus_gran.as_deref_mut(),
            crate::granular::GRAN_SEND_CHANNEL => self.send_gran.as_deref_mut(),
            _ => self.channel_mix.get_mut(&channel).and_then(|m| m.gran.as_deref_mut()),
        }
    }

    /// A granular engine's pitch set (`gran_pitches=`), building it first.
    pub fn set_gran_pitches(&mut self, channel: u16, set: &[f32]) {
        self.arm_granular(channel);
        if let Some(g) = self.granular_mut(channel) {
            g.set_pitches(set);
        }
    }

    /// Turn a granular knob on a track's strip, or with channel 0 on the
    /// bus engine, building it at its defaults on first touch.
    pub fn set_granular(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::granular::Knob;
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::Gran => Knob::Mix,
            P::GranSize => Knob::Size,
            P::GranDensity => Knob::Density,
            P::GranPos => Knob::Pos,
            P::GranSpray => Knob::Spray,
            P::GranPitch => Knob::Pitch,
            P::GranPitchScatter => Knob::PitchScatter,
            P::GranPanScatter => Knob::PanScatter,
            P::GranReverse => Knob::Reverse,
            P::GranFreeze => Knob::Freeze,
            P::GranJitter => Knob::Jitter,
            _ => return,
        };
        self.arm_granular(channel);
        if let Some(g) = self.granular_mut(channel) {
            g.set(knob, value);
        }
    }

    /// Build a channel's spectral insert (channel 0: the bus one) at rest.
    /// The song player arms every channel a spectral lane touches before
    /// the first sample, so its frame of delay never appears mid-song.
    pub fn arm_spectral(&mut self, channel: u16) {
        let sr = self.sample_rate;
        let slot = if channel == 0 {
            &mut self.bus_spec
        } else {
            &mut self.strip_mut(channel).spec
        };
        slot.get_or_insert_with(|| Box::new(crate::spectral_fx::SpectralFx::new(sr)));
    }

    /// Turn a spectral knob on a track's strip, or with channel 0 on the
    /// bus insert, building it at rest on first touch.
    pub fn set_spectral(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        use crate::spectral_fx::Knob;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::SpecFreeze => Knob::Freeze,
            P::SpecBlur => Knob::Blur,
            P::SpecShift => Knob::Shift,
            P::SpecPitch => Knob::Pitch,
            P::SpecMorph => Knob::Morph,
            P::SpecGate => Knob::Gate,
            P::SpecTilt => Knob::Tilt,
            P::SpecMix => Knob::Mix,
            _ => return,
        };
        self.arm_spectral(channel);
        let slot = if channel == 0 {
            self.bus_spec.as_mut()
        } else {
            self.channel_mix.get_mut(&channel).and_then(|m| m.spec.as_mut())
        };
        if let Some(s) = slot {
            s.set(knob, value);
        }
    }

    /// Put a track's strip on the binaural placement (in place of its pan).
    /// The song player arms every placed track at the downbeat.
    pub fn arm_binaural(&mut self, channel: u16) {
        if channel == 0 {
            return;
        }
        let sr = self.sample_rate;
        self.strip_mut(channel)
            .bin
            .get_or_insert_with(|| Box::new(crate::binaural::Binaural::new(sr)));
    }

    /// Move a placed track (`automate bird.azimuth`); the bus has no
    /// placement, so channel 0 does nothing.
    pub fn set_binaural(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::binaural::Knob;
        use crate::song::Param as P;
        if value.is_nan() || channel == 0 {
            return;
        }
        let value = param.clamp(value);
        let knob = match param {
            P::Azimuth => Knob::Azimuth,
            P::Elevation => Knob::Elevation,
            P::Distance => Knob::Distance,
            P::Orbit => Knob::Orbit,
            P::PosX => Knob::PosX,
            P::PosY => Knob::PosY,
            P::PosZ => Knob::PosZ,
            P::Doppler => Knob::Doppler,
            _ => return,
        };
        self.arm_binaural(channel);
        if let Some(b) = self.channel_mix.get_mut(&channel).and_then(|m| m.bin.as_mut()) {
            b.set(knob, value);
        }
    }

    /// Put a track's strip (channel 0: the mix bus) inside a body, or a
    /// morph from `a` to `b`. Every response is generated here.
    pub fn arm_body(
        &mut self,
        channel: u16,
        a: crate::body::BodyKind,
        b: Option<crate::body::BodyKind>,
    ) {
        let mut body = Box::new(crate::body::Body::new(self.sample_rate, a, b));
        body.sit(usize::from(channel));
        if channel == 0 {
            self.bus_body = Some(body);
        } else {
            self.strip_mut(channel).body = Some(body);
        }
    }

    /// Turn a body's mix or morph; a strip with no body ignores it (the
    /// parser refuses a body lane without one).
    pub fn set_body(&mut self, channel: u16, param: crate::song::Param, value: f32) {
        use crate::song::Param as P;
        if value.is_nan() {
            return;
        }
        let value = param.clamp(value);
        let slot = if channel == 0 {
            self.bus_body.as_mut()
        } else {
            self.channel_mix.get_mut(&channel).and_then(|m| m.body.as_mut())
        };
        if let Some(b) = slot {
            match param {
                P::BodyMix => b.set_mix(value),
                P::BodyMorph => b.set_morph(value),
                _ => {}
            }
        }
    }

    /// Feed `source`'s raw sound into `channel`'s spectral insert as the
    /// morph target (`spec_from=`).
    pub fn set_spec_source(&mut self, channel: u16, source: u16) {
        if channel == 0 || channel == source {
            return;
        }
        self.arm_spectral(channel);
        if let Some(s) = self.channel_mix.get_mut(&channel).and_then(|m| m.spec.as_mut()) {
            s.set_side(true);
        }
        self.spec_links.retain(|&(c, _)| c != channel);
        self.spec_links.push((channel, source));
        if !self.taps.iter().any(|t| t.channel == source) {
            self.taps.push(Tap {
                channel: source,
                cur: (0.0, 0.0),
                prev: (0.0, 0.0),
            });
        }
    }

    /// A channel's strip, to put an insert on it.
    pub(super) fn strip_mut(&mut self, channel: u16) -> &mut ChannelMix {
        let m = self.plain_strip(channel);
        m.inserts = true;
        m
    }

    /// A channel's strip, set up at unity on first use, for what is not an
    /// insert: fader, pan, sends, duck and shaper.
    pub(super) fn plain_strip(&mut self, channel: u16) -> &mut ChannelMix {
        let sr = self.sample_rate;
        let fresh = !self.sounded.contains_key(&channel);
        if let Some(slot) = slot_for_channel(channel) {
            self.sampler.use_slot(slot);
        }
        self.channel_mix.entry(channel).or_insert_with(|| {
            let mut m = ChannelMix::new(sr);
            m.fresh = fresh;
            m
        })
    }

    /// Key a strip's duck off another channel's note-ons (`duck_from=`),
    /// next to the keys it has, instead of every kit's kick.
    pub fn add_duck_key(&mut self, channel: u16, key: DuckKey) {
        let ear = match key.filter {
            KeyFilter::Onset => Ear::Onset(Box::new(crate::inserts::OnsetDetector::new(self.sample_rate))),
            KeyFilter::Level => Ear::Level(crate::inserts::LevelKey::new(self.sample_rate)),
            _ => Ear::Notes,
        };
        if !matches!(ear, Ear::Notes) && !self.taps.iter().any(|t| t.channel == key.channel) {
            self.taps.push(Tap {
                channel: key.channel,
                cur: (0.0, 0.0),
                prev: (0.0, 0.0),
            });
        }
        let whole = key.depth == 1.0 && key.band.is_none() && key.filter != KeyFilter::Level;
        let env = (!whole).then(DuckEnv::new);
        let sr = self.sample_rate;
        let m = self.plain_strip(channel);
        if let Some(band) = key.band {
            m.inserts = true;
            m.duck_split
                .get_or_insert_with(|| Box::new(crate::inserts::SplitDuck::new(sr)))
                .split(band);
        }
        m.duck_keys.push(KeyedDuck { key, env, ear });
        m.ducks = true;
    }

    /// The strip's duck fires on the song's listed hits (`duck_at=`), not
    /// on every kick.
    pub fn set_duck_listed(&mut self, channel: u16) {
        self.plain_strip(channel).duck_listed = true;
    }

    /// One listed hit (`duck_at=`): the strip's duck fires now.
    pub fn duck_hit(&mut self, channel: u16) {
        if let Some(m) = self.channel_mix.get_mut(&channel) {
            m.trigger_duck();
        }
    }

    /// Give a strip a tempo-synced volume shaper (`shape=`).
    pub fn set_shaper(&mut self, channel: u16, shaper: crate::inserts::Shaper) {
        let beat = self.song_beat;
        let m = self.plain_strip(channel);
        let start = 1.0 - m.shape_depth * (1.0 - shaper.level(beat));
        m.shaper = Some(Box::new((shaper, start)));
    }
}

// `patina listen x.song`: what a mixing engineer would notice, in words, with
// the tracks and beats it is about and a line to try. Four things: a track
// hidden behind another, two that fight in the low end, one that cancels in
// mono, and a mix too hot for the output stage.
//
// It plays the song once and measures every track where it leaves its strip,
// so faders, EQs, ducks and buses count; the rooms and what is done to the
// whole mix do not.
//
//   heard  How much of a track's loudness is left among the others: partial
//          loudness after Moore, Glasberg and Baer (J. Audio Eng. Soc. 45,
//          1997, p. 224, equation 17) on bands one ERB wide (Glasberg and
//          Moore, Hear. Res. 47, 1990, p. 103), the mix at LISTENING_DB.
//          Simplified: one growth of loudness at every frequency, both ears
//          as one (so panning two tracks apart changes nothing). Two equally
//          loud tracks in the same bands leave each other about a quarter; in
//          exactly the same bands one 3 dB softer is gone.
//   mono   What it loses when left and right are added up, K-weighted: 0 dB
//          in the middle, -3 for two unrelated sides, less when they cancel.

use crate::drums::{kit_for_channel, DrumVoice};
use crate::render::Meter;
use crate::song::{EventKind, Param, Song};
use crate::voice_manager::{bus_for_channel, VoiceManager, MIX_CHANNEL};
use std::fmt::Write as _;
use std::ops::Range;

const RATE: f32 = 48000.0;
/// The spectra: 85 ms long, one every 43 ms.
const N: usize = 4096;
const HOP: usize = N / 2;
/// Bands one ERB wide, from 26 Hz to 15 kHz; the low end is the first few,
/// up to 163 Hz.
const BANDS: usize = 38;
const LOW_BANDS: usize = 4;
/// How loud the mix is taken to be played, dB SPL.
const LISTENING_DB: f32 = 75.0;
/// A place in the song is this many beats long, or seconds in a MIDI file.
const PLACE_BEATS: usize = 4;
const PLACE_S: usize = 2;
/// What is worth a sentence: less of a track heard, more lost in mono, more
/// rounded off a peak.
const HEARD_LEAST: f32 = 0.15;
const MONO_LOSS_DB: f32 = -6.0;
const SHAVED_DB: f32 = 1.0;
/// A sound is gone in a band where the others have this many times its power:
/// K of the 1997 model above 1 kHz, -3 dB. The model lets K rise to 13.5 dB at
/// 50 Hz, but that is for a tone in noise: two equally loud basses would each
/// be hidden by the other.
const HIDES: f32 = 0.5;

const USAGE: &str = "\
patina listen <song>: what a mixing engineer would notice, in words

    level    how loud the track is while it plays, against the whole mix
    heard    how much of its loudness is left among the other tracks; two
             equally loud ones in the same range leave each other about 25 %
    mono     what it loses on one loudspeaker; below -6 dB its sides cancel
    most at  the frequency where most of it is

Not counted: reverb and echo, panning (two tracks apart count as on top of
each other), and what is done to the whole mix (compressor, tape, `bus mix`).
In exactly the same range a track only 3 dB softer already counts as hidden.
`--range 64..96` lets you hear a place.
These are measurements: nobody has listened, and a mix may break every rule
on purpose.
";

pub fn cli(args: &[String]) -> Result<(), String> {
    match args {
        [a] if a == "--help" || a == "-h" => print!("{USAGE}"),
        [path] if !path.starts_with('-') => {
            let song = crate::song::load_song(path)?;
            print!("{}", hear(&song).report());
        }
        _ => return Err(format!("listen takes one song\n\n{USAGE}")),
    }
    Ok(())
}

/// The ear's bands: which bins of a spectrum fall into each, how loud they
/// count, and how far one is heard into the next.
struct Bank {
    window: Vec<f32>,
    band: Vec<Option<usize>>,
    centre: [f32; BANDS],
    /// K-weighting, as power.
    weight: [f32; BANDS],
    /// Of the excitation of band i, how much band k's power makes.
    spread: [[f32; BANDS]; BANDS],
    /// Power at the threshold of hearing, dB SPL.
    quiet: [f32; BANDS],
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Bank {
    fn new() -> Self {
        // Frequency to ERB number and back, and the width of a band there
        let number = |hz: f32| 21.4 * (1.0 + 0.00437 * hz).log10();
        let hz = |number: f32| (10f32.powf(number / 21.4) - 1.0) / 0.00437;
        let width = |hz: f32| 24.7 * (1.0 + 0.00437 * hz);
        let centre: [f32; BANDS] = std::array::from_fn(|b| hz(b as f32 + 1.5));
        let band = (0..HOP)
            .map(|k| number(k as f32 * RATE / N as f32) as usize)
            .enumerate()
            .map(|(k, b)| (k > 0 && b <= BANDS).then(|| b.max(1) - 1))
            .collect();
        let spread = std::array::from_fn(|i| {
            // a rounded-exponential filter around band i
            let p = 4.0 * centre[i] / width(centre[i]);
            let row: [f32; BANDS] = std::array::from_fn(|k| {
                let g = (centre[k] - centre[i]).abs() / centre[i];
                (1.0 + p * g) * (-p * g).exp()
            });
            let sum: f32 = row.iter().sum();
            row.map(|w| w / sum)
        });
        Self {
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
                .collect(),
            band,
            centre,
            // (asked of the meter itself, a tone at a time)
            weight: centre.map(|f| {
                let mut meter = Meter::default();
                for i in 0..48000 {
                    let x = (std::f32::consts::TAU * f * i as f32 / RATE).sin();
                    meter.push((x, x));
                }
                10f32.powf((meter.levels(1.0).2 + 0.691) / 10.0)
            }),
            spread,
            // Terhardt's curve (Hear. Res. 1, 1979, p. 155)
            quiet: centre.map(|f| {
                let k = f / 1000.0;
                3.64 * k.powf(-0.8) - 6.5 * (-0.6 * (k - 3.3).powi(2)).exp() + 1e-3 * k.powi(4)
            }),
            re: vec![0.0; N],
            im: vec![0.0; N],
        }
    }

    fn weigh(&self, power: &[f32; BANDS]) -> f32 {
        power.iter().zip(&self.weight).map(|(p, w)| p * w).sum()
    }
}

/// How loud a band of excitation `e` is beside `other` tracks' (both over the
/// threshold of hearing, times QUIET), and 0 when it is hidden.
fn partial_loudness(e: f32, other: f32) -> f32 {
    /// The model's excitation at the threshold of hearing, and its constant A.
    const QUIET: f32 = 2.36;
    const A: f32 = 4.72;
    let (e, other) = (e * QUIET, other * QUIET);
    let hidden = HIDES * other + QUIET;
    if e <= hidden {
        return 0.0;
    }
    let n = |x: f32| (x + A).powf(0.2);
    (n(e + other) - A.powf(0.2) - (n(other + hidden) - n(QUIET)) * (hidden / e).powf(0.3)).max(0.0)
}

type Spectrum = [f32; BANDS];

/// One stereo signal, as its power in every band every HOP samples: of both
/// sides, and of their sum (so scaled that a centred signal has as much).
struct Ear {
    left: Vec<f32>,
    right: Vec<f32>,
    at: usize,
    power: Vec<Spectrum>,
    mono: Vec<Spectrum>,
}

impl Ear {
    fn new() -> Self {
        // (half a window of silence first: spectrum f stands for sample f HOP)
        Self { left: vec![0.0; N], right: vec![0.0; N], at: HOP, power: Vec::new(), mono: Vec::new() }
    }

    #[inline]
    fn push(&mut self, (l, r): (f32, f32), bank: &mut Bank) {
        self.left[self.at] = l;
        self.right[self.at] = r;
        self.at += 1;
        if self.at == N {
            self.look(bank);
            self.left.copy_within(HOP.., 0);
            self.right.copy_within(HOP.., 0);
            self.at = HOP;
        }
    }

    fn look(&mut self, bank: &mut Bank) {
        let (mut power, mut mono) = ([0.0; BANDS], [0.0; BANDS]);
        if self.left.iter().chain(&self.right).any(|x| *x != 0.0) {
            let Bank { window, band, re, im, .. } = bank;
            for i in 0..N {
                (re[i], im[i]) = (self.left[i] * window[i], self.right[i] * window[i]);
            }
            // both sides in one transform: L = (Z + Z*) / 2, R = (Z - Z*) / 2i
            crate::spectral::fft(re, im, false);
            for (k, b) in band.iter().enumerate() {
                let Some(b) = *b else { continue };
                let (a, b0, c, d) = (re[k], im[k], re[N - k], im[N - k]);
                power[b] += 0.5 * (a * a + b0 * b0 + c * c + d * d);
                mono[b] += ((a + c + b0 + d).powi(2) + (b0 - d - a + c).powi(2)) / 8.0;
            }
            // to the mean square (a Hann window's squares average 3/8)
            let scale = 2.0 / (N as f32 * N as f32 * 0.375);
            power.iter_mut().chain(&mut mono).for_each(|p| *p *= scale);
        }
        self.power.push(power);
        self.mono.push(mono);
    }

    /// Mean K-weighted power while it plays: without what lies 10 dB or more
    /// under the mean, as BS.1770 gates a programme.
    fn level(&self, bank: &Bank) -> f32 {
        let all: Vec<f32> = self.power.iter().map(|p| bank.weigh(p)).collect();
        let mean = |floor: f32| {
            let (sum, n) =
                all.iter().filter(|&&p| p > floor).fold((0.0f32, 0usize), |(s, n), p| (s + p, n + 1));
            sum / n.max(1) as f32
        };
        mean(0.1 * mean(0.0))
    }
}

fn db(ratio: f32) -> f32 {
    10.0 * ratio.max(1e-12).log10()
}

struct Track {
    name: String,
    channel: u16,
    /// Something already ducks it.
    ducks: bool,
    /// It is a kit that plays its bass drum, which others can duck under.
    kick: bool,
    ear: Ear,
}

/// A song, heard: all that `report` needs.
struct Heard {
    bank: Bank,
    tracks: Vec<Track>,
    /// The tracks' plain sum, before the effects.
    dry: Ear,
    meter: Meter,
    /// What the output stage took off the highest peak of every HOP, dB
    /// (None: a clipper or limiter stands in its place, or a filter after it).
    shaved: Option<Vec<f32>>,
    /// The song sets the mix's fader itself (`bus mix gain=`, or a lane).
    mix_fader: bool,
    /// Where each place starts, seconds.
    places: Vec<f64>,
    /// They are beats: a song text, with lines to change (not a MIDI file).
    beats: bool,
    samples: usize,
}

/// Play `song` once and listen to it.
fn hear(song: &Song) -> Heard {
    let mut channels: Vec<(String, u16)> = Vec::new();
    let panel = song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { channel: 0, .. }));
    let named = song.tracks.iter().cloned().chain(panel.then(|| ("(no track)".to_string(), 0)));
    for (name, channel) in named {
        if channel != MIX_CHANNEL && !channels.iter().any(|(_, c)| *c == channel) {
            channels.push((name, channel));
        }
    }
    let sets = |wanted: fn(Param, f32) -> bool, on: Option<u16>| {
        song.events.iter().any(|e| {
            matches!(e.kind, EventKind::Param { param, value, channel }
                if wanted(param, value) && on.unwrap_or(channel) == channel)
        })
    };
    let limited = sets(|p, v| (p == Param::Limit && v < 0.0) || (p == Param::Clip && v > 0.0), None);
    let tracks = channels
        .iter()
        .map(|(name, channel)| Track {
            name: name.clone(),
            channel: *channel,
            ducks: sets(|p, v| p == Param::DuckAmount && v > 0.0, Some(*channel)),
            kick: kit_for_channel(*channel).is_some()
                && song.events.iter().any(|e| match e.kind {
                    EventKind::NoteOn { note, channel: c, .. } => {
                        c == *channel && matches!(DrumVoice::for_note(note), Some(DrumVoice::Kick))
                    }
                    _ => false,
                }),
            ear: Ear::new(),
        })
        .collect();
    let total = crate::song::offline_frames(song, RATE);
    let seconds = total as f64 / RATE as f64;
    let start = |k: usize| match &song.clock.time_of {
        Some(time_of) => time_of((k * PLACE_BEATS) as f64),
        None => (k * PLACE_S) as f64,
    };
    let mut heard = Heard {
        bank: Bank::new(),
        tracks,
        dry: Ear::new(),
        meter: Meter::default(),
        shaved: (!limited && song.recording_chain.is_none()).then(Vec::new),
        mix_fader: sets(|p, _| p == Param::TrackGain, Some(MIX_CHANNEL)),
        places: (0..).map(start).take_while(|&t| t < seconds).collect(),
        beats: song.clock.time_of.is_some(),
        samples: 0,
    };
    let channels: Vec<u16> = channels.iter().map(|(_, c)| *c).collect();
    play(song, &channels, |strips, dry, out| heard.push(strips, dry, out));
    heard.share_the_buses(&song.mix.buses);
    heard
}

/// The serial render loop (song.rs), with the strips tapped on the way:
/// `each` gets every track's sample, their sum, and the finished mix's.
fn play(song: &Song, channels: &[u16], mut each: impl FnMut(&[(f32, f32)], (f32, f32), (f32, f32))) {
    let mut vm = VoiceManager::new(RATE, crate::song::OFFLINE_CARDS);
    vm.set_solo(None);
    vm.warm_up();
    crate::song::register_part(&mut vm, song, crate::song::Part::Whole);
    crate::song::lead_in(&mut vm, song, RATE as f64);
    vm.tap_stems(channels);
    let mut chain =
        song.recording_chain.as_ref().map(|c| crate::recchain::ChainFilter::new(c, RATE as f64));
    let mut strips = vec![(0.0, 0.0); channels.len()];
    let mut next = 0;
    for frame in 0..crate::song::offline_frames(song, RATE) {
        let t = frame as f64 / RATE as f64;
        while next < song.events.len() && song.events[next].time <= t {
            crate::song::dispatch(&mut vm, &song.events[next].kind);
            next += 1;
        }
        let desk = vm.desk_next();
        for (s, f) in strips.iter_mut().zip(vm.stem_frames()) {
            *s = (f.left, f.right);
        }
        let dry = (desk.left, desk.right);
        let master = vm.master_effects(desk);
        let (l, r) = vm.master_out(master);
        each(&strips, dry, chain.as_mut().map_or((l, r), |c| c.process(l, r)));
    }
}

/// Stretches of at least two places in a row (of one, in a song that short)
/// where `flags` holds, one place without it allowed in between.
fn runs(flags: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for i in (0..flags.len()).filter(|&i| flags[i]) {
        match out.last_mut() {
            Some(r) if i <= r.end + 1 => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out.retain(|r| r.len() >= flags.len().min(2));
    out
}

/// How much of the song it touches (0 to 1), and the sentence.
type Finding = (f32, String);

/// A track in one place: how loud it would be alone, and how much is left.
#[derive(Clone, Copy, Default)]
struct Left {
    alone: f32,
    left: f32,
}

impl Heard {
    fn push(&mut self, strips: &[(f32, f32)], dry: (f32, f32), out: (f32, f32)) {
        for (track, s) in self.tracks.iter_mut().zip(strips) {
            track.ear.push(*s, &mut self.bank);
        }
        self.dry.push(dry, &mut self.bank);
        self.meter.push(out);
        if let Some(shaved) = self.shaved.as_mut() {
            // The output stage is a tanh: what went in is the atanh
            let y = out.0.abs().max(out.1.abs()).clamp(1e-6, 0.999_999);
            let took = 20.0 * (y.atanh() / y).log10();
            if self.samples % HOP == 0 {
                shaved.push(took);
            } else if let Some(most) = shaved.last_mut() {
                *most = most.max(took);
            }
        }
        self.samples += 1;
    }

    /// A track on a group bus is heard through it: hand what each bus does to
    /// its sum on to its tracks, and drop the buses.
    fn share_the_buses(&mut self, buses: &[(u16, Vec<u16>)]) {
        for (bus, members) in buses {
            let Some(b) = self.tracks.iter().position(|t| t.channel == *bus) else {
                continue;
            };
            let bus = self.tracks.remove(b).ear;
            let mut on: Vec<&mut Ear> = self
                .tracks
                .iter_mut()
                .filter(|t| members.contains(&t.channel))
                .map(|t| &mut t.ear)
                .collect();
            for (f, out) in bus.power.iter().enumerate() {
                for band in 0..BANDS {
                    let into: f32 = on.iter().map(|e| e.power[f][band]).sum();
                    let gain = if into > 0.0 { out[band] / into } else { 0.0 };
                    for e in on.iter_mut() {
                        e.power[f][band] *= gain;
                        e.mono[f][band] *= gain;
                    }
                }
            }
        }
        self.tracks.retain(|t| bus_for_channel(t.channel).is_none());
    }

    /// Where a run of places is, as `--range` takes it, and how many more
    /// there are.
    fn say(&self, at: &Range<usize>, runs: usize) -> String {
        let more = match runs {
            0 | 1 => String::new(),
            2 => " and one more place".into(),
            n => format!(" and {} more places", n - 1),
        };
        match self.beats {
            true => format!("beats {}..{}{more}", at.start * PLACE_BEATS, at.end * PLACE_BEATS),
            false => format!("{}s..{}s{more}", at.start * PLACE_S, at.end * PLACE_S),
        }
    }

    /// The spectra that belong to these places.
    fn frames(&self, places: Range<usize>) -> Range<usize> {
        let all = self.dry.power.len();
        let first = |place: usize| match self.places.get(place) {
            Some(t) => ((t * RATE as f64 / HOP as f64).ceil() as usize).min(all),
            None => all,
        };
        first(places.start)..first(places.end)
    }

    /// Every track's excitation at spectrum `f`, over the threshold of
    /// hearing when the mix is as loud as LISTENING_DB; `gain` does that.
    fn excite(&self, f: usize, gain: &Spectrum) -> Vec<Spectrum> {
        let one = |t: &Track| -> Spectrum {
            let power = &t.ear.power[f];
            std::array::from_fn(|i| {
                gain[i] * self.bank.spread[i].iter().zip(power).map(|(w, p)| w * p).sum::<f32>()
            })
        };
        self.tracks.iter().map(one).collect()
    }

    fn gain(&self) -> Spectrum {
        let level = db(self.dry.level(&self.bank));
        self.bank.quiet.map(|q| 10f32.powf((LISTENING_DB - level - q) / 10.0))
    }

    /// How much of each track is left in each place: [track][place].
    fn left(&self) -> Vec<Vec<Left>> {
        let gain = self.gain();
        let mut out = vec![vec![Left::default(); self.places.len()]; self.tracks.len()];
        for place in 0..self.places.len() {
            for f in self.frames(place..place + 1) {
                let tracks = self.excite(f, &gain);
                for band in 0..BANDS {
                    let all: f32 = tracks.iter().map(|t| t[band]).sum();
                    for (t, out) in tracks.iter().zip(&mut out) {
                        out[place].alone += partial_loudness(t[band], 0.0);
                        out[place].left += partial_loudness(t[band], (all - t[band]).max(0.0));
                    }
                }
            }
        }
        out
    }

    /// Who hides track `t` in these places the most, and at which frequency.
    fn who_hides(&self, t: usize, places: Range<usize>) -> (usize, f32) {
        let gain = self.gain();
        let mut lost = vec![[0.0f32; BANDS]; self.tracks.len()];
        for f in self.frames(places) {
            let tracks = self.excite(f, &gain);
            for band in 0..BANDS {
                let all: f32 = tracks.iter().map(|t| t[band]).sum();
                let e = tracks[t][band];
                let other = (all - e).max(1e-20);
                let gone = partial_loudness(e, 0.0) - partial_loudness(e, other);
                for (j, track) in tracks.iter().enumerate().filter(|(j, _)| *j != t) {
                    lost[j][band] += gone * track[band] / other;
                }
            }
        }
        let sum = |j: usize| lost[j].iter().sum::<f32>();
        let who =
            (0..lost.len()).filter(|&j| j != t).max_by(|&a, &b| sum(a).total_cmp(&sum(b))).unwrap_or(t);
        let worst = (0..BANDS).max_by(|&a, &b| lost[who][a].total_cmp(&lost[who][b])).unwrap_or(0);
        (who, self.bank.centre[worst])
    }

    fn hidden_tracks(&self, left: &[Vec<Left>], out: &mut Vec<Finding>) {
        let song: f32 = left.iter().flatten().map(|l| l.alone).sum();
        for (t, places) in left.iter().enumerate() {
            let most = places.iter().map(|l| l.alone).fold(0.0, f32::max);
            let flags: Vec<bool> =
                places.iter().map(|l| l.alone > 0.1 * most && l.left < HEARD_LEAST * l.alone).collect();
            let runs = runs(&flags);
            let gone = |r: &Range<usize>| places[r.clone()].iter().map(|l| l.alone - l.left).sum::<f32>();
            let Some(worst) = runs.iter().max_by(|a, b| gone(a).total_cmp(&gone(b))) else {
                continue;
            };
            let (who, at_hz) = self.who_hides(t, worst.clone());
            let heard: f32 = places[worst.clone()].iter().map(|l| l.left).sum::<f32>()
                / places[worst.clone()].iter().map(|l| l.alone).sum::<f32>();
            let (name, by) = (&self.tracks[t].name, &self.tracks[who].name);
            let at = self.say(worst, runs.len());
            out.push((
                runs.iter().map(gone).sum::<f32>() / song,
                format!(
                    "{name} is hidden in {at}: {:.0} % of its loudness is left. {by} covers it most, around {}.\n   \
                     Try: {name} louder, or {by} with {}",
                    100.0 * heard,
                    hz(at_hz),
                    match at_hz {
                        // (the bell goes no lower than 100 Hz)
                        f if f < 150.0 => "eq_low=-4 eq_low_freq=150".to_string(),
                        f => format!("eq_mid=-4 eq_mid_freq={:.0}", f.min(10_000.0)),
                    },
                ),
            ));
        }
    }

    /// Two tracks that are both strong in the same low band at the same time.
    fn low_end(&self, out: &mut Vec<Finding>) {
        let low = |t: &Track, f: usize| -> [f32; LOW_BANDS] { std::array::from_fn(|b| t.ear.power[f][b]) };
        // The strongest low band of any track at each moment
        let top: Vec<f32> = (0..self.dry.power.len())
            .map(|f| self.tracks.iter().flat_map(|t| low(t, f)).fold(0.0, f32::max))
            .collect();
        let floor = 1e-3 * top.iter().fold(0.0f32, |m, p| m.max(*p));
        for (i, a) in self.tracks.iter().enumerate() {
            for b in &self.tracks[i + 1..] {
                let mut at = [0usize; LOW_BANDS];
                let flags: Vec<bool> = (0..self.places.len())
                    .map(|place| {
                        let frames = self.frames(place..place + 1);
                        let mut both = 0;
                        for f in frames.clone() {
                            let (x, y) = (low(a, f), low(b, f));
                            // both within 6 dB of the strongest
                            let fights = |k: &usize| x[*k].min(y[*k]) > 0.25 * top[f].max(floor);
                            if let Some(k) = (0..LOW_BANDS).find(fights) {
                                at[k] += 1;
                                both += 1;
                            }
                        }
                        both > 0 && both * 4 >= frames.len()
                    })
                    .collect();
                let runs = runs(&flags);
                let Some(longest) = runs.iter().max_by_key(|r| r.len()) else {
                    continue;
                };
                let band = (0..LOW_BANDS).max_by_key(|&k| at[k]).unwrap_or(0);
                let give_way = |to: &Track, t: &Track| match t.ducks {
                    true => format!("a deeper duck= on {}", t.name),
                    false => format!("{} with duck=0.5 duck_from={}.BD", t.name, to.name),
                };
                let advice = match (a.kick, b.kick) {
                    (true, false) => give_way(a, b),
                    (false, true) => give_way(b, a),
                    _ => {
                        let sum = |t: &Track| t.ear.power.iter().map(|p| p[band]).sum::<f32>();
                        let less = if sum(a) < sum(b) { a } else { b };
                        format!("{} with eq_low=-6 eq_low_freq=150", less.name)
                    }
                };
                out.push((
                    0.5 * runs.iter().map(|r| r.len()).sum::<usize>() as f32 / flags.len() as f32,
                    format!(
                        "{} and {} are about equally strong around {} at the same time in {}.\n   Try: {advice}",
                        a.name,
                        b.name,
                        hz(self.bank.centre[band]),
                        self.say(longest, runs.len()),
                    ),
                ));
            }
        }
    }

    /// What `ear` loses in mono, dB, in these spectra.
    fn mono_loss(&self, ear: &Ear, frames: Range<usize>) -> f32 {
        let sum = |s: &[Spectrum]| s.iter().map(|p| self.bank.weigh(p)).sum::<f32>();
        let both = sum(&ear.power[frames.clone()]);
        if both <= 0.0 {
            return 0.0;
        }
        db(sum(&ear.mono[frames]) / both)
    }

    fn mono(&self, left: &[Vec<Left>], out: &mut Vec<Finding>) {
        let song: f32 = left.iter().flatten().map(|l| l.alone).sum();
        for (t, places) in self.tracks.iter().zip(left) {
            let most = places.iter().map(|l| l.alone).fold(0.0, f32::max);
            let loss = |r: Range<usize>| self.mono_loss(&t.ear, self.frames(r));
            let flags: Vec<bool> = (0..places.len())
                .map(|p| places[p].alone > 0.1 * most && loss(p..p + 1) < MONO_LOSS_DB)
                .collect();
            let runs = runs(&flags);
            let Some(worst) = runs.iter().min_by(|a, b| loss((*a).clone()).total_cmp(&loss((*b).clone())))
            else {
                continue;
            };
            let touched: f32 = runs.iter().flat_map(|r| &places[r.clone()]).map(|l| l.alone).sum();
            out.push((
                touched / song,
                format!(
                    "On one loudspeaker {} loses {:.0} dB in {}: its two sides cancel.\n   Try: {} with stereo=0.5",
                    t.name,
                    -loss(worst.clone()),
                    self.say(worst, runs.len()),
                    t.name,
                ),
            ));
        }
    }

    fn output_stage(&self, out: &mut Vec<Finding>) {
        let Some(shaved) = &self.shaved else { return };
        let of = |p: usize| shaved[self.frames(p..p + 1)].iter().fold(0.0f32, |m, s| m.max(*s));
        let places: Vec<f32> = (0..self.places.len()).map(of).collect();
        let Some(worst) = (0..places.len()).max_by(|&a, &b| places[a].total_cmp(&places[b])) else {
            return;
        };
        let many = places.iter().filter(|s| **s > SHAVED_DB).count();
        if many == 0 {
            return;
        }
        out.push((
            (places[worst] / 6.0).min(1.0) * many as f32 / places.len() as f32,
            format!(
                "The mix is too hot for the output stage: it rounds {:.1} dB off the highest peak ({}), and more than \
                 {SHAVED_DB:.0} dB in {many} of {} stretches this long.\n   Try: {}",
                places[worst],
                self.say(&(worst..worst + 1), 1),
                places.len(),
                if self.mix_fader { "mix.gain 3 dB lower there" } else { "bus mix gain=0.7" },
            ),
        ));
    }

    fn report(&self) -> String {
        let (_, _, lufs) = self.meter.levels(1.0);
        if lufs <= -70.0 {
            return "silent: no track makes a sound\n".into();
        }
        let mut s = format!("{lufs:.1} LUFS\n");
        let everything = 0..self.dry.power.len();
        let left = self.left();
        let whole = self.dry.level(&self.bank).max(1e-20);
        let wide = self.tracks.iter().map(|t| t.name.chars().count()).max().unwrap_or(0).max(5);
        let _ = writeln!(
            s,
            "\n{:<wide$}  {:>8}  {:>6}  {:>8}  {:>8}",
            "track", "level", "heard", "mono", "most at"
        );
        for (t, left) in self.tracks.iter().zip(&left) {
            let (alone, rest) = left.iter().fold((0.0f32, 0.0f32), |(a, b), l| (a + l.alone, b + l.left));
            let level = t.ear.level(&self.bank);
            if level <= 0.0 {
                let _ = writeln!(s, "{:<wide$}  silent", t.name);
                continue;
            }
            let in_band = |b: usize| self.bank.weight[b] * t.ear.power.iter().map(|p| p[b]).sum::<f32>();
            let top = (0..BANDS).max_by(|&a, &b| in_band(a).total_cmp(&in_band(b))).unwrap_or(0);
            let _ = writeln!(
                s,
                "{:<wide$}  {:>5.1} LU  {:>4.0} %  {:>5.1} dB  {:>8}",
                t.name,
                db(level / whole),
                100.0 * rest / alone.max(1e-20),
                self.mono_loss(&t.ear, everything.clone()),
                hz(self.bank.centre[top]),
            );
        }

        let mut found = Vec::new();
        self.hidden_tracks(&left, &mut found);
        self.low_end(&mut found);
        self.mono(&left, &mut found);
        self.output_stage(&mut found);
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        s.push('\n');
        if found.is_empty() {
            s.push_str("Nothing stands out.\n");
        }
        for (i, (_, text)) in found.iter().enumerate() {
            let text = if self.beats { text.as_str() } else { text.split('\n').next().unwrap_or(text) };
            let _ = writeln!(s, "{}. {text}", i + 1);
        }
        s
    }
}

fn hz(f: f32) -> String {
    match f {
        f if f < 1000.0 => format!("{f:.0} Hz"),
        f => format!("{:.1} kHz", f / 1000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDS: usize = 16;

    type Sound<'a> = (&'a str, u16, &'a dyn Fn(f32) -> (f32, f32));

    /// A made-up song at 120 bpm, each track a function of the time.
    fn song(tracks: &[Sound]) -> Heard {
        let track = |t: &Sound| Track {
            name: t.0.into(),
            channel: t.1,
            ducks: false,
            kick: kit_for_channel(t.1).is_some(),
            ear: Ear::new(),
        };
        let mut heard = Heard {
            bank: Bank::new(),
            tracks: tracks.iter().map(track).collect(),
            dry: Ear::new(),
            meter: Meter::default(),
            shaved: Some(Vec::new()),
            mix_fader: false,
            places: (0..SECONDS / 2).map(|k| k as f64 * 2.0).collect(),
            beats: true,
            samples: 0,
        };
        for i in 0..SECONDS * RATE as usize {
            let at = i as f32 / RATE;
            let strips: Vec<_> = tracks.iter().map(|t| t.2(at)).collect();
            let sum = strips.iter().fold((0.0, 0.0), |s, x| (s.0 + x.0, s.1 + x.1));
            heard.push(&strips, sum, (sum.0.tanh(), sum.1.tanh()));
        }
        heard
    }

    fn sine(hz: f32, t: f32) -> f32 {
        (std::f32::consts::TAU * hz * t).sin()
    }

    fn both(x: f32) -> (f32, f32) {
        (x, x)
    }

    /// The share of track `t` that is heard over the whole song.
    fn share(heard: &Heard, t: usize) -> f32 {
        let left = heard.left();
        left[t].iter().map(|l| l.left).sum::<f32>() / left[t].iter().map(|l| l.alone).sum::<f32>()
    }

    /// The bands hold the power of what is put in, both sides counted, and a
    /// centred signal has as much of it in mono.
    #[test]
    fn a_tone_has_its_own_power() {
        let heard = song(&[
            ("tone", 1, &|t| both(0.3 * sine(1000.0, t))),
            ("side", 2, &|t| (0.3 * sine(500.0, t), 0.0)),
        ]);
        let total = |s: &Spectrum| s.iter().sum::<f32>();
        let (tone, side) = (&heard.tracks[0].ear, &heard.tracks[1].ear);
        assert!((total(&tone.power[100]) / 0.09 - 1.0).abs() < 0.01, "{}", total(&tone.power[100]));
        assert!((total(&tone.mono[100]) / 0.09 - 1.0).abs() < 0.01);
        assert!((total(&side.power[100]) / 0.045 - 1.0).abs() < 0.01);
        assert!((heard.mono_loss(side, 0..200) + 3.01).abs() < 0.05);
    }

    #[test]
    fn a_track_far_from_the_others_is_heard_whole() {
        let heard = song(&[
            ("bass", 1, &|t| both(0.2 * sine(80.0, t))),
            ("bell", 2, &|t| both(0.05 * sine(3000.0, t))),
        ]);
        assert!(
            share(&heard, 0) > 0.9 && share(&heard, 1) > 0.9,
            "{} {}",
            share(&heard, 0),
            share(&heard, 1)
        );
        assert!(heard.report().contains("Nothing stands out"), "{}", heard.report());
    }

    /// 1000 and 1040 Hz share a band: equally loud they leave each other
    /// about a quarter, 20 dB down one is gone, and 20 dB up it is nearly whole.
    #[test]
    fn a_track_hides_in_a_louder_one_beside_it() {
        let share = |level: f32| {
            share(
                &song(&[
                    ("a", 1, &|t| both(0.1 * level * sine(1000.0, t))),
                    ("b", 2, &|t| both(0.1 * sine(1040.0, t))),
                ]),
                0,
            )
        };
        let (down, equal, up) = (share(0.1), share(1.0), share(10.0));
        assert!(down < 0.01, "{down}");
        assert!((0.15..0.4).contains(&equal), "{equal}");
        assert!(up > 0.8, "{up}");
    }

    /// The pad drowns from second 4 to 12 only: beats 8 to 24.
    #[test]
    fn it_says_who_hides_whom_and_where() {
        let organ = |t: f32| if (4.0..12.0).contains(&t) { 0.3 } else { 0.001 };
        let report = song(&[
            ("pad", 1, &|t| both(0.02 * sine(640.0, t))),
            ("organ", 2, &|t| both(organ(t) * sine(660.0, t))),
            ("bell", 3, &|t| both(0.05 * sine(4000.0, t))),
        ])
        .report();
        assert!(report.contains("1. pad is hidden in beats 8..24"), "{report}");
        assert!(report.contains("organ covers it most"), "{report}");
        assert!(report.contains("eq_mid_freq=6"), "{report}");
    }

    /// Two equally loud basses fight, but neither is gone.
    #[test]
    fn two_equal_basses_do_not_hide_each_other() {
        let heard = song(&[
            ("a", 1, &|t| both(0.2 * sine(60.0, t))),
            ("b", 2, &|t| both(0.2 * sine(62.4, t))),
        ]);
        let (a, b) = (share(&heard, 0), share(&heard, 1));
        assert!((0.2..0.45).contains(&a) && (0.2..0.45).contains(&b), "{a} {b}");
        let report = heard.report();
        assert!(!report.contains("is hidden") && report.contains("a and b are about equally"), "{report}");
    }

    #[test]
    fn it_names_the_low_end_that_fights() {
        let report = song(&[
            ("beat", crate::drums::DRUM_CHANNEL, &|t| both(0.3 * sine(60.0, t))),
            ("bass", 2, &|t| both(if t < 8.0 { 0.25 } else { 0.05 } * sine(65.0, t))),
        ])
        .report();
        assert!(report.contains("beat and bass are about equally strong"), "{report}");
        assert!(report.contains("in beats 0..16"), "{report}");
        assert!(report.contains("bass with duck=0.5 duck_from=beat.BD"), "{report}");
    }

    #[test]
    fn sides_that_cancel_are_found() {
        let wide = |t: f32| {
            let (m, s) = (0.02 * sine(440.0, t), 0.1 * sine(445.0, t));
            (m + s, m - s)
        };
        let report = song(&[("pad", 1, &wide), ("bell", 2, &|t| both(0.05 * sine(3000.0, t)))]).report();
        assert!(report.contains("On one loudspeaker pad loses 14 dB in beats 0..32"), "{report}");
        assert!(report.contains("pad with stereo=0.5"), "{report}");
    }

    #[test]
    fn a_hot_mix_is_found() {
        let loud = |t: f32| both(if t < 6.0 { 1.5 } else { 0.2 } * sine(440.0, t));
        let mut heard = song(&[("loud", 1, &loud)]);
        let report = heard.report();
        // atanh(tanh(1.5)) / tanh(1.5) = 4.4 dB
        assert!(report.contains("it rounds 4.4 dB off the highest peak"), "{report}");
        assert!(report.contains("in 3 of 8 stretches"), "{report}");
        assert!(report.contains("Try: bus mix gain=0.7\n"), "{report}");
        // a fader that is written already, and may move, gets no new value
        heard.mix_fader = true;
        assert!(heard.report().contains("Try: mix.gain 3 dB lower there\n"));
        // a MIDI file has no line to change
        heard.beats = false;
        assert!(!heard.report().contains("Try"));
    }

    #[test]
    fn places_in_a_row_make_one_run() {
        let flags = |s: &str| s.bytes().map(|b| b == b'x').collect::<Vec<_>>();
        assert_eq!(runs(&flags("..xx.x...x..")), vec![2..6]);
        assert_eq!(runs(&flags("x")), vec![0..1]);
        assert!(runs(&flags("x...x")).is_empty() && runs(&[]).is_empty());
    }

    /// What it hears is the render, to the bit; and a track on a bus is heard
    /// at the bus's level.
    #[test]
    fn it_hears_the_very_same_song() {
        let song = crate::song::parse_song_text(
            "bpm 120\ntail 0.5\nautomate reverb_wet\n0.2\n\
             track beat kit=909\nBD CH BD OH\n\
             track low gain=0.5\nA2:2 C3:2\n\
             track high gain=0.5\nA4:2 C5:2\n\
             bus soft tracks=high gain=0.1\n",
        )
        .unwrap();
        let channels: Vec<u16> = song.tracks.iter().map(|t| t.1).collect();
        let mut heard = Vec::new();
        play(&song, &channels, |_, _, out| heard.push(out));
        assert_eq!(heard, crate::song::render_offline(&song, RATE).collect::<Vec<_>>());

        let heard = hear(&song);
        let names: Vec<&str> = heard.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["beat", "low", "high"]);
        let level = |t: usize| db(heard.tracks[t].ear.level(&heard.bank));
        assert!(level(1) - level(2) > 10.0, "{} {}", level(1), level(2));
        assert!(heard.report().contains("LUFS"));
    }

    #[test]
    fn it_knows_a_mix_fader_that_is_written() {
        let fader = |line: &str| {
            let text = format!("bpm 120\ntail 0\ntrack a\nC4:4\n{line}");
            hear(&crate::song::parse_song_text(&text).unwrap()).mix_fader
        };
        assert!(!fader("") && !fader("bus mix duck=0.1\n"));
        assert!(fader("bus mix gain=0.8\n") && fader("bus mix\nautomate mix.gain\n0.2 1:4\n"));
    }

    #[test]
    fn a_song_without_notes_is_called_silent() {
        // (a text with rests and nothing else is refused before it gets here)
        let song = crate::song::parse_song_text("bpm 120\ntail 2\nautomate waveform\n1\ntrack a\nR:4\n").unwrap();
        assert!(hear(&song).report().contains("silent"));
    }
}

// `patina listen x.song`: a song in numbers and words, for somebody who
// cannot hear it (yet): how loud each track is in each section, what is
// hidden and behind what, which attacks drown, what the peaks do, which notes
// make no sound or never end, what is out of tune, and the few things most
// worth changing, each with its place and a line to paste.
//
// It plays the song once and measures every track where it leaves its strip,
// so faders, EQs, ducks and buses count; the rooms and what is done to the
// whole mix do not.
//
//   heard    How much of a track's loudness is left among the others: partial
//            loudness after Moore, Glasberg and Baer (J. Audio Eng. Soc. 45,
//            1997, p. 224, equation 17) on bands one ERB wide (Glasberg and
//            Moore, Hear. Res. 47, 1990, p. 103), the mix at LISTENING_DB.
//            Simplified: one growth of loudness at every frequency, both ears
//            as one (so panning two tracks apart changes nothing). Two equally
//            loud tracks in the same bands leave each other about a quarter;
//            in exactly the same bands one 3 dB softer is gone.
//   attacks  The same, of what a note adds in its first 60 ms (attack.rs).
//            What a suggested `gain=` would let through is worked out the
//            same way, and printed with it.
//   in tune  Where the partials of its held notes are, against where the
//            score puts them (pitch.rs).
//
// score.rs reads the notes, findings.rs decides what is worth a sentence,
// beside.rs says who is in front of whom, say.rs prints. In which bar what stands comes
// from the song's text (look.rs).

mod attack;
mod beside;
mod findings;
mod pitch;
mod say;
mod score;

use crate::audition::{Audition, Cut};
use crate::drums::kit_for_channel;
use crate::hand::Hand;
use crate::look;
use crate::mastering::TruePeak;
use crate::pipeline::Pipeline;
use crate::render::Meter;
use crate::shelf::Shelf;
use crate::song::{EventKind, Param, Song};
use crate::voice_manager::{bus_for_channel, BusFrame, DuckKey, KeyFilter, MIX_CHANNEL};
use score::Note;
use std::ops::Range;
use std::path::Path;
use std::sync::{mpsc::sync_channel, Arc};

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
/// A place in the song is a bar, where the song counts bars, else this many
/// beats long, or seconds in a MIDI file.
const PLACE_BEATS: usize = 4;
const PLACE_S: usize = 2;
/// What starts later than this before the end of what is heard, in seconds,
/// can't be judged: an attack takes 64 ms, a spectrum 85.
const TOO_LATE_S: f64 = 0.1;
/// A track, or an attack, is lost when less of it than this is heard.
const HEARD_LEAST: f32 = 0.15;
/// A whole song below this, LUFS, may be bare notes that are mixed somewhere
/// else. Of the 65 public songs that sound, half lie above -22, and all but
/// one above -31.2 (dub-generation, at -34.6).
const VERY_QUIET: f32 = -32.0;
/// Samples handed from the engine to the ears at a time, and how many such
/// blocks may wait.
const BLOCK: usize = 8192;
const WAITING: usize = 4;
/// Of so many bars it is said beat by beat what stands in them.
const MOST_BARS: u32 = 16;
/// A sound is gone in a band where the others have this many times its power:
/// K of the 1997 model above 1 kHz, -3 dB. The model lets K rise to 13.5 dB at
/// 50 Hz, but that is for a tone in noise: two equally loud basses would each
/// be hidden by the other.
const HIDES: f32 = 0.5;

const USAGE: &str = "\
patina listen <song> [options]: a song in numbers and words

    --json              everything as JSON, for a program or an agent
    --range <A..B>      only this span: beats, bars (m5..m9), a section
    --balance <WISH>    the gain= that gets you there, ready to paste:
                        \"lead over pads by 4\" (dB, while both play).
                        Again for another wish
    --all               every finding, not only the first few

    LUFS     how loud the track is in the finished mix, while it plays
    heard    how much of its loudness gets through the other tracks; two
             equally loud ones in the same range leave each other about 25 %
    attacks heard  how many of its attacks get through the others
    most at  the frequency where most of it is
    in tune  how far its held notes sound from their written pitch, cents

Under the table it says in words who is in front of whom, and at the end of up to
16 bars (a short song, or a --range) what each beat of a track holds: D4,E4 are
half a beat each, C4+E4 begin together, - is held on, . is a rest, and what is off
every grid has a ~. These two are not in the JSON.

What it tells you to try was tried, on paper: the hidden track up, by at most
10 dB. The smallest step that lets 30 % through and hides nobody else is
printed; when none does, it says what is heard where the other one rests.
What the output stage takes and what is lost on one loudspeaker are told when
they matter.

Not counted: reverb and echo, panning (two tracks apart count as on top of
each other), and what is done to the whole mix (compressor, tape, `bus mix`).
In exactly the same range a track only 3 dB softer already counts as hidden.
`--range 64..96` lets you hear a place, with --play and --render too.
These are measurements: nobody has listened, and a mix may break every rule
on purpose.

What guitars, pianos, bowed strings and plates played is kept for the next
time, up to 1 GB, on a Mac in ~/Library/Caches/Patina. It may be deleted at any
time; PATINA_CACHE=off keeps nothing.
";

pub fn cli(args: &[String]) -> Result<(), String> {
    let mut args = args.to_vec();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(());
    }
    let mut flag = |name: &str| {
        let at = args.iter().position(|a| a == name);
        at.map(|i| args.remove(i)).is_some()
    };
    let (json, all) = (flag("--json"), flag("--all"));
    let mut wishes = Vec::new();
    while let Some(i) = args.iter().position(|a| a == "--balance") {
        args.remove(i);
        if i == args.len() {
            return Err("--balance needs a wish, e.g. --balance \"lead over pads by 4\"".into());
        }
        wishes.push(findings::Wish::read(&args.remove(i))?);
    }
    let audition = Audition::from_args(&mut args)?;
    let [path] = args.as_slice() else {
        return Err(format!("listen takes one song\n\n{USAGE}"));
    };
    if path.starts_with('-') {
        return Err(format!("listen has no {path}\n\n{USAGE}"));
    }
    let mut song = match crate::song::load_song(path) {
        Err(e) if e.contains("song contains no events") => {
            println!("Nothing to hear: this song has only rests.");
            return Ok(());
        }
        song => song?,
    };
    let cut = audition.cut(&mut song)?;
    let shelf = Shelf::open();
    let heard = hear(&song, &cut, shelf.as_ref());
    if let Some(shelf) = shelf {
        shelf.tidy_up();
    }
    let wishes = wishes.iter().map(|w| heard.grant(w)).collect::<Result<Vec<_>, _>>()?;
    match json {
        true => print!("{}", heard.json(path, &wishes)),
        false => {
            print!("{}", heard.report(all, &wishes));
            if let Some(bars) = heard.bar_by_bar(path) {
                print!("\nBeat by beat:\n{bars}");
            }
            println!("\nWhat the columns mean: patina listen --help");
        }
    }
    Ok(())
}

/// `F#4`, as a song writes it.
pub(crate) fn note_name(pitch: f32) -> String {
    score::name(pitch)
}

/// Frequency to ERB number and back.
fn erb_number(hz: f32) -> f32 {
    21.4 * (1.0 + 0.00437 * hz).log10()
}

fn erb_hz(number: f32) -> f32 {
    (10f32.powf(number / 21.4) - 1.0) / 0.00437
}

/// Of the excitation at each of these frequencies, how much the power at each
/// of them makes: a rounded-exponential filter.
fn ear_filter<const B: usize>(centre: &[f32; B]) -> [[f32; B]; B] {
    std::array::from_fn(|i| {
        let width = 24.7 * (1.0 + 0.00437 * centre[i]);
        let p = 4.0 * centre[i] / width;
        let row: [f32; B] = std::array::from_fn(|k| {
            let g = (centre[k] - centre[i]).abs() / centre[i];
            (1.0 + p * g) * (-p * g).exp()
        });
        let sum: f32 = row.iter().sum();
        row.map(|w| w / sum)
    })
}

/// The threshold of hearing, dB SPL: Terhardt's curve (Hear. Res. 1, 1979,
/// p. 155).
fn quiet_db(hz: f32) -> f32 {
    let k = hz / 1000.0;
    3.64 * k.powf(-0.8) - 6.5 * (-0.6 * (k - 3.3).powi(2)).exp() + 1e-3 * k.powi(4)
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect()
}

/// The ear's bands: which bins of a spectrum fall into each, how loud they
/// count, and how far one is heard into the next.
#[derive(Clone)]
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
        let centre: [f32; BANDS] = std::array::from_fn(|b| erb_hz(b as f32 + 1.5));
        let band = (0..HOP)
            .map(|k| erb_number(k as f32 * RATE / N as f32) as usize)
            .enumerate()
            .map(|(k, b)| (k > 0 && b <= BANDS).then(|| b.max(1) - 1))
            .collect();
        Self {
            window: hann(N),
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
            spread: ear_filter(&centre),
            quiet: centre.map(quiet_db),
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
    fn push(&mut self, (l, r): (f32, f32), bank: &mut Bank, tuner: &mut pitch::Tuner) {
        self.left[self.at] = l;
        self.right[self.at] = r;
        self.at += 1;
        if self.at == N {
            self.look(bank, tuner);
            self.left.copy_within(HOP.., 0);
            self.right.copy_within(HOP.., 0);
            self.at = HOP;
        }
    }

    fn look(&mut self, bank: &mut Bank, tuner: &mut pitch::Tuner) {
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
            tuner.look(self.power.len(), |k| {
                let (a, b0, c, d) = (re[k], im[k], re[N - k], im[N - k]);
                a * a + b0 * b0 + c * c + d * d
            });
        }
        self.power.push(power);
        self.mono.push(mono);
    }

    /// Mean K-weighted power in these spectra while it plays: without what
    /// lies 10 dB or more under the mean, as BS.1770 gates a programme.
    fn level(&self, bank: &Bank, frames: Range<usize>) -> f32 {
        let all: Vec<f32> = self.power[frames].iter().map(|p| bank.weigh(p)).collect();
        let mean = |floor: f32| {
            let (sum, n) =
                all.iter().filter(|&&p| p > floor).fold((0.0f32, 0usize), |(s, n), p| (s + p, n + 1));
            sum / n.max(1) as f32
        };
        mean(0.1 * mean(0.0))
    }

    fn whole(&self) -> Range<usize> {
        0..self.power.len()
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
    /// The tracks it ducks under as a whole. (A dip from a drum or from one
    /// note is short: what it ducks is still to be heard.)
    makes_way_for: Vec<u16>,
    /// It is a kit that plays its bass drum, which others can duck under.
    kick: bool,
    /// Where its fader stands at the start, whether the song moves it, and the
    /// highest it goes.
    fader: f32,
    rides: bool,
    top: f32,
    /// When the song has it at less than 1/50 of its highest: a fade from or
    /// to nothing.
    down: Vec<Range<f64>>,
    /// Its `stereo=`, and its `eq_low=`, if the song has one, and whether it
    /// moves.
    stereo: f32,
    eq_low: Option<(f32, bool)>,
    /// Another track is keyed, excited or bent by it: it may be silent.
    feeds: bool,
    /// It sounds because of another: an exciter, a route.
    fed: bool,
    ear: Ear,
    near: attack::Near,
    tuner: pitch::Tuner,
}

impl Track {
    fn listen(&mut self, block: &[(f32, f32)], bank: &mut Bank, near: &attack::Bank) {
        for s in block {
            self.ear.push(*s, bank, &mut self.tuner);
            self.near.push(*s, near);
        }
    }
}

/// What has the last word on the mix's peaks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The output's own rounding, a tanh.
    Tanh,
    Limiter,
    /// A clipper, or a filter after the output: not measured.
    Other,
}

/// The finished mix.
struct Mix {
    ear: Ear,
    /// (a mix has no notes to tune)
    nobody: pitch::Tuner,
    meter: Meter,
    peak: TruePeak,
    stage: Stage,
    /// What the stage took off the highest peak of every HOP, dB.
    taken: Vec<f32>,
    samples: usize,
    /// The sum of squares of the last tenth of a second, and of the one
    /// before it that is still being filled.
    end: (f32, f32),
}

impl Mix {
    fn new(stage: Stage) -> Self {
        Self {
            ear: Ear::new(),
            nobody: pitch::Tuner::default(),
            meter: Meter::default(),
            peak: TruePeak::new(),
            stage,
            taken: Vec::new(),
            samples: 0,
            end: (0.0, 0.0),
        }
    }

    fn push(&mut self, out: (f32, f32), held: f32, bank: &mut Bank) {
        self.ear.push(out, bank, &mut self.nobody);
        self.meter.push(out);
        self.peak.push(out);
        let took = match self.stage {
            // The output stage is a tanh: what went in is the atanh
            Stage::Tanh => {
                let y = out.0.abs().max(out.1.abs()).clamp(1e-6, 0.999_999);
                20.0 * (y.atanh() / y).log10()
            }
            Stage::Limiter => -20.0 * held.max(1e-6).log10(),
            Stage::Other => 0.0,
        };
        if self.samples % HOP == 0 {
            self.taken.push(took);
        } else if let Some(most) = self.taken.last_mut() {
            *most = most.max(took);
        }
        if self.samples % (RATE as usize / 10) == 0 {
            self.end = (self.end.1, 0.0);
        }
        self.end.1 += out.0 * out.0 + out.1 * out.1;
        self.samples += 1;
    }

    /// The most that the stage took, dB.
    fn most_taken(&self) -> f32 {
        self.taken.iter().fold(0.0, |m, t| m.max(*t))
    }

    /// How loud it still is where it stops, dB on the scale of LUFS.
    fn ending(&self) -> f32 {
        db(self.end.0.max(self.end.1) / (0.1 * RATE)) - 0.691
    }
}

/// A song, heard: all that a report needs.
struct Heard {
    bank: Bank,
    near: attack::Bank,
    tracks: Vec<Track>,
    /// The tracks' plain sum, before the effects.
    dry: Ear,
    mix: Mix,
    /// The fader of `bus mix`, and whether the song moves it.
    mix_gain: (f32, bool),
    notes: Vec<Note>,
    /// When each track starts something: a note, a chord, a strum.
    onsets: Vec<(u16, f64)>,
    /// Where each place starts, in seconds of what was listened to, and on
    /// which beat of the song.
    places: Vec<(f64, f64)>,
    /// They are beats: a song text, with lines to change (not a MIDI file).
    beats: bool,
    /// They are bars.
    bars: bool,
    sections: Vec<(String, Range<f64>)>,
    /// The song's own end was heard.
    ends: bool,
    /// Every track was, from start to end.
    whole: bool,
    warnings: Vec<String>,
    /// See `excited`.
    excited: std::cell::OnceCell<Vec<Vec<Spectrum>>>,
}

/// Play `song`, or what `cut` keeps of it, once and listen to it.
/// Instruments that have not changed come from the `shelf`.
fn hear(song: &Song, cut: &Cut, shelf: Option<&Shelf>) -> Heard {
    let mut channels: Vec<(String, u16)> = Vec::new();
    let panel = song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { channel: 0, .. }));
    let named = song.tracks.iter().cloned().chain(panel.then(|| ("(no track)".to_string(), 0)));
    let wanted = |ch: u16| {
        ch != MIX_CHANNEL && (bus_for_channel(ch).is_some() || cut.heard.as_ref().is_none_or(|h| h.contains(&ch)))
    };
    for (name, channel) in named {
        if wanted(channel) && !channels.iter().any(|(_, c)| *c == channel) {
            channels.push((name, channel));
        }
    }
    let sets = |wanted: fn(Param, f32) -> bool, on: Option<u16>| {
        song.events.iter().any(|e| {
            matches!(e.kind, EventKind::Param { param, value, channel }
                if wanted(param, value) && on.unwrap_or(channel) == channel)
        })
    };
    let stage = match () {
        _ if sets(|p, v| p == Param::Limit && v < 0.0, None) => Stage::Limiter,
        _ if sets(|p, v| p == Param::Clip && v > 0.0, None) || song.recording_chain.is_some() => Stage::Other,
        _ => Stage::Tanh,
    };

    let (skip, samples) = cut.frames(crate::song::offline_frames(song, RATE));
    let (zero, seconds) = (skip as f64 / RATE as f64, samples as f64 / RATE as f64);
    let mut notes = score::notes(song, zero);
    notes.retain(|n| n.start < seconds && n.end > 0.0);
    let onsets = onsets(&notes, seconds);
    let moments = attack::Moments::new(onsets.iter().map(|o| o.1), samples);

    // A channel's knob: where it stands at the first sample, and whether it is
    // somewhere else later
    let knob = |param: Param, channel: u16| {
        let mut set = song.events.iter().filter_map(|e| match e.kind {
            EventKind::Param { param: p, value, channel: c } if (p, c) == (param, channel) => {
                Some((e.time - zero, value))
            }
            _ => None,
        });
        let mut at = 1.0;
        let later = set.by_ref().find(|(t, v)| {
            if *t <= 1e-6 {
                at = *v;
            }
            *t > 1e-6
        });
        (at, later.into_iter().chain(set).any(|(_, v)| v != at))
    };
    let fader = |channel: u16| knob(Param::TrackGain, channel);
    let top_and_down = |channel: u16| -> (f32, Vec<Range<f64>>) {
        let set = song.events.iter().filter_map(|e| match e.kind {
            EventKind::Param { param: Param::TrackGain, value, channel: c } if c == channel => Some((e.time - zero, value)),
            _ => None,
        });
        let set: Vec<(f64, f32)> = set.collect();
        let until = |k: usize| set.get(k + 1).map_or(f64::INFINITY, |s| s.0);
        // (a `gain=` that a lane replaces on the first beat never sounds)
        let lasts = set.iter().enumerate().filter(|(k, s)| until(*k) > s.0);
        let top = lasts.map(|(_, s)| s.1).fold(0.0, f32::max);
        let down = set.iter().enumerate().filter(|(_, s)| s.1 < 0.02 * top).map(|(k, s)| s.0..until(k));
        (top.max(fader(channel).0), down.collect())
    };
    // Those that something else listens to: a duck's key, an exciter, a route
    let mix = &song.mix;
    let mut feeds: Vec<u16> = mix.duck_keys.iter().map(|k| k.1.channel).collect();
    feeds.extend(mix.routes.iter().map(|r| r.src));
    feeds.extend(mix.spec_sources.iter().map(|s| s.1));
    feeds.extend(song.instruments.iter().filter_map(|i| i.excite));
    let driven = song.instruments.iter().enumerate().filter(|(_, i)| i.excite.is_some());
    let driven = driven.map(|(k, _)| crate::physical::INSTRUMENT_CHANNEL_BASE + k as u16);
    let fed: Vec<u16> = mix.routes.iter().map(|r| r.dst).chain(driven).collect();
    let ducks = |channel: u16| sets(|p, v| p == Param::DuckAmount && v > 0.0, Some(channel));
    let whole = |k: &DuckKey| {
        let all_of_it = matches!(k.filter, KeyFilter::Any | KeyFilter::Level) && k.band.is_none();
        all_of_it && kit_for_channel(k.channel).is_none()
    };
    let makes_way_for = |channel: u16| {
        let keys = mix.duck_keys.iter().filter(|(c, k)| *c == channel && whole(k) && ducks(channel));
        keys.map(|(_, k)| k.channel).collect()
    };
    let mut tracks: Vec<Track> = channels
        .iter()
        .map(|(name, channel)| Track {
            name: name.clone(),
            channel: *channel,
            ducks: ducks(*channel),
            makes_way_for: makes_way_for(*channel),
            kick: notes.iter().any(|n| n.kick && n.channel == *channel),
            fader: fader(*channel).0,
            rides: fader(*channel).1,
            top: top_and_down(*channel).0,
            down: top_and_down(*channel).1,
            stereo: knob(Param::TrackStereo, *channel).0,
            eq_low: sets(|p, _| p == Param::EqLow, Some(*channel)).then(|| knob(Param::EqLow, *channel)),
            feeds: feeds.contains(channel),
            fed: fed.contains(channel),
            ear: Ear::new(),
            near: attack::Near::new(Arc::clone(&moments)),
            tuner: pitch::Tuner::new(&notes, *channel),
        })
        .collect();

    // Every track has an ear of its own on a thread of its own, and so have
    // their sum and the mix
    let (bank, near) = (Bank::new(), attack::Bank::new());
    let (mut dry, mut mix) = (Ear::new(), Mix::new(stage));
    let channels: Vec<u16> = channels.iter().map(|(_, c)| *c).collect();
    let steals = std::thread::scope(|scope| {
        let mut feeds = Vec::new();
        let mut feed = || {
            let (feed, blocks) = sync_channel::<Arc<Block>>(WAITING);
            feeds.push(feed);
            (blocks, bank.clone())
        };
        for (k, track) in tracks.iter_mut().enumerate() {
            let ((blocks, mut bank), near) = (feed(), &near);
            scope.spawn(move || blocks.iter().for_each(|b| track.listen(&b.strips[k], &mut bank, near)));
        }
        let ((blocks, mut bank), dry) = (feed(), &mut dry);
        scope.spawn(move || {
            let mut nobody = pitch::Tuner::default();
            blocks.iter().for_each(|b| b.dry.iter().for_each(|s| dry.push(*s, &mut bank, &mut nobody)))
        });
        let ((blocks, mut bank), mix) = (feed(), &mut mix);
        scope.spawn(move || {
            blocks.iter().for_each(|b| b.out.iter().for_each(|(s, held)| mix.push(*s, *held, &mut bank)))
        });
        play(song, &channels, cut, shelf, |block| {
            let block = Arc::new(block);
            feeds.iter().for_each(|f| f.send(Arc::clone(&block)).expect("an ear stopped listening"));
        })
    });

    let clock = &song.clock;
    let bars = clock.bars.written();
    let beat = |k: usize| match bars {
        true => clock.bars.beat(&format!("m{}", k + 1)).unwrap_or(0.0),
        false => (k * PLACE_BEATS) as f64,
    };
    // (`cut` moved the song: what it calls this beat is `from_s` earlier)
    let time = |beat: f64| clock.time_of.as_ref().map(|time_of| time_of(beat) - cut.from_s);
    let start = |k: usize| match time(beat(k)) {
        Some(t) => (t, beat(k)),
        None => ((k * PLACE_S) as f64 - cut.from_s, 0.0),
    };
    let places: Vec<(f64, f64)> = (0..).map(start).take_while(|p| p.0 < seconds).collect();
    let mut sections: Vec<(String, Range<f64>)> = clock
        .sections
        .iter()
        .filter_map(|(name, (a, b))| Some((name.clone(), time(*a)?.max(0.0)..time(*b)?.min(seconds))))
        .filter(|(_, at)| at.end - at.start > 0.1)
        .collect();
    sections.sort_by(|a, b| a.1.start.total_cmp(&b.1.start).then(b.1.end.total_cmp(&a.1.end)));
    let mut heard = Heard {
        bank,
        near,
        tracks,
        dry,
        mix,
        mix_gain: fader(MIX_CHANNEL),
        notes,
        onsets,
        places,
        beats: clock.time_of.is_some(),
        bars,
        sections,
        ends: cut.length_s.is_none(),
        whole: *cut == Cut::default(),
        warnings: crate::song::steal_warnings(&steals, &song.tracks, crate::song::OFFLINE_CARDS),
        excited: Default::default(),
    };
    heard.share_the_buses(&song.mix.buses);
    heard
}

/// When each channel starts something in so many seconds: notes within 15 ms
/// are one chord.
fn onsets(notes: &[Note], seconds: f64) -> Vec<(u16, f64)> {
    let mut out: Vec<(u16, f64)> = Vec::new();
    // (one that starts with a range may come out a hair before it)
    let judged = -0.005..seconds - TOO_LATE_S;
    for n in notes.iter().filter(|n| judged.contains(&n.start)) {
        // (they come in order: a chord's first note is not far back)
        if !out.iter().rev().take_while(|o| n.start - o.1 < 0.015).any(|o| o.0 == n.channel) {
            out.push((n.channel, n.start.max(0.0)));
        }
    }
    out
}

/// What the engine hands on, BLOCK samples of it or a few more.
struct Block {
    /// Of every track.
    strips: Vec<Vec<(f32, f32)>>,
    dry: Vec<(f32, f32)>,
    /// The finished mix, and the gain the limiter holds it at.
    out: Vec<((f32, f32), f32)>,
}

impl Block {
    fn new(tracks: usize) -> Self {
        let empty = || Vec::with_capacity(2 * BLOCK);
        Self { strips: (0..tracks).map(|_| empty()).collect(), dry: empty(), out: Vec::with_capacity(2 * BLOCK) }
    }
}

/// Render the song on every core (pipeline.rs), with the strips tapped on the
/// way. Says which notes were lost to the voice cap.
fn play(
    song: &Song,
    channels: &[u16],
    cut: &Cut,
    shelf: Option<&Shelf>,
    mut each: impl FnMut(Block),
) -> Vec<crate::voice_manager::VoiceSteal> {
    let (skip, samples) = cut.frames(crate::song::offline_frames(song, RATE));
    let threads = crate::render::default_threads();
    let mut render =
        Pipeline::listening(song, RATE, skip + samples, threads, cut.heard.clone(), channels, shelf);
    let mut chain =
        song.recording_chain.as_ref().map(|c| crate::recchain::ChainFilter::new(c, RATE as f64));
    let mut block = Block::new(channels.len());
    let mut at = 0;
    while render.next_heard(|desk, out, held| {
        for (i, (&(l, r), &held)) in out.iter().zip(held).enumerate() {
            let out = chain.as_mut().map_or((l, r), |c| c.process(l, r));
            at += 1;
            if at > skip {
                let both = |f: &BusFrame| (f.left, f.right);
                block.dry.push(both(&desk[0][i]));
                block.strips.iter_mut().zip(&desk[1..]).for_each(|(s, d)| s.push(both(&d[i])));
                block.out.push((out, held));
            }
        }
    }) {
        if block.out.len() >= BLOCK {
            each(std::mem::replace(&mut block, Block::new(channels.len())));
        }
    }
    if !block.out.is_empty() {
        each(block);
    }
    render.stats().1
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

/// A track in one place: how loud it would be alone, and how much is left.
#[derive(Clone, Copy, Default)]
struct Left {
    alone: f32,
    left: f32,
}

/// What if: these tracks with so many times their power.
type Turned<'a> = (&'a [usize], f32);
const NOTHING: Turned = (&[], 1.0);

/// What a bus makes of the sum of its members, in every spectrum and band.
fn bus_gain<const B: usize>(bus: &[[f32; B]], members: &[&[[f32; B]]]) -> Vec<[f32; B]> {
    let gain = |(f, out): (usize, &[f32; B])| -> [f32; B] {
        std::array::from_fn(|b| {
            let into: f32 = members.iter().filter_map(|m| m.get(f)).map(|m| m[b]).sum();
            if into > 0.0 { out[b] / into } else { 0.0 }
        })
    };
    bus.iter().enumerate().map(gain).collect()
}

fn scale<const B: usize>(power: &mut [[f32; B]], gain: &[[f32; B]]) {
    for (p, g) in power.iter_mut().zip(gain) {
        p.iter_mut().zip(g).for_each(|(p, g)| *p *= g);
    }
}

impl Heard {
    /// A track on a group bus is heard through it: hand what each bus does to
    /// its sum on to its tracks, and drop the buses.
    fn share_the_buses(&mut self, buses: &[(u16, Vec<u16>)]) {
        for (bus, members) in buses {
            let Some(b) = self.tracks.iter().position(|t| t.channel == *bus) else {
                continue;
            };
            let bus = self.tracks.remove(b);
            let on = |t: &&Track| members.contains(&t.channel);
            let (slow, quick) = (
                bus_gain(&bus.ear.power, &self.tracks.iter().filter(on).map(|t| &t.ear.power[..]).collect::<Vec<_>>()),
                bus_gain(&bus.near.power, &self.tracks.iter().filter(on).map(|t| &t.near.power[..]).collect::<Vec<_>>()),
            );
            for t in self.tracks.iter_mut().filter(|t| members.contains(&t.channel)) {
                scale(&mut t.ear.power, &slow);
                scale(&mut t.ear.mono, &slow);
                scale(&mut t.near.power, &quick);
            }
        }
        self.tracks.retain(|t| bus_for_channel(t.channel).is_none());
    }

    /// What stands in which bar of what was listened to, if it is short enough.
    fn bar_by_bar(&self, path: &str) -> Option<String> {
        let text = std::fs::read_to_string(path).ok().filter(|_| self.beats)?;
        let hand = Hand::read(&text, Path::new(path).parent()).ok()?;
        let to = (!self.whole).then_some(self.places.len() as u32);
        let wanted = |name: &str| self.tracks.iter().any(|track| track.name == name);
        look::table(&hand, (self.place(0.0) as u32 + 1, to), MOST_BARS, wanted)
    }

    /// Where a run of places is, as `--range` takes it, and how many more
    /// there are.
    fn say(&self, at: &Range<usize>, runs: usize) -> String {
        let more = match runs {
            0 | 1 => String::new(),
            2 => " and one more place".into(),
            n => format!(" and {} more places", n - 1),
        };
        // (people count bars, tracks are written in beats)
        let beats = match self.beats && self.bars {
            true => format!(" (beats {}..{})", self.beat(at.start), self.beat(at.end)),
            false => String::new(),
        };
        format!("{}{beats}{more}", self.span(at))
    }

    /// The beat a place begins at; the one after the last is as long as that.
    fn beat(&self, place: usize) -> f64 {
        let at = |k: usize| self.places.get(k).map_or(0.0, |p| p.1);
        let last = self.places.len().max(1) - 1;
        let beat = match place > last {
            true => 2.0 * at(last) - at(last.saturating_sub(1)),
            false => at(place),
        };
        (beat * 100.0).round() / 100.0
    }

    fn span(&self, at: &Range<usize>) -> String {
        match (self.beats, self.bars) {
            (true, true) => format!("m{}..m{}", at.start + 1, at.end + 1),
            (true, false) => format!("beats {}..{}", at.start * PLACE_BEATS, at.end * PLACE_BEATS),
            _ => format!("{}s..{}s", at.start * PLACE_S, at.end * PLACE_S),
        }
    }

    /// The place this moment is in.
    fn place(&self, t: f64) -> usize {
        self.places.partition_point(|p| p.0 <= t + 1e-6).max(1) - 1
    }

    /// A moment as a song writes it: `m17+1.5`, or `beat 65.5`.
    fn moment(&self, t: f64) -> String {
        let k = self.place(t);
        let (Some(a), true) = (self.places.get(k), self.beats) else {
            return format!("{t:.1}s");
        };
        // (the beats of the place before it stand in for the last one's)
        let (from, to) = match self.places.get(k + 1) {
            Some(b) => (a, b),
            None if k > 0 => (&self.places[k - 1], a),
            None => return format!("{t:.1}s"),
        };
        let into = (t - a.0) / (to.0 - from.0) * (to.1 - from.1);
        let tidy = |beats: f64| (beats * 20.0).round() / 20.0;
        match (self.bars, tidy(into) > 0.0) {
            (true, true) => format!("m{}+{}", k + 1, tidy(into)),
            (true, false) => format!("m{}", k + 1),
            _ => format!("beat {}", tidy(a.1 + into)),
        }
    }

    /// The spectra from one moment to another.
    fn between(&self, at: &Range<f64>) -> Range<usize> {
        let all = self.dry.power.len();
        let frame = |t: f64| ((t * RATE as f64 / HOP as f64).ceil() as usize).min(all);
        frame(at.start)..frame(at.end).max(frame(at.start))
    }

    /// The spectra that belong to these places.
    fn frames(&self, places: Range<usize>) -> Range<usize> {
        let at = |place: usize| self.places.get(place).map_or(f64::INFINITY, |p| p.0);
        self.between(&(at(places.start)..at(places.end)))
    }

    /// Every track's excitation at every spectrum, over the threshold of
    /// hearing when the mix is as loud as LISTENING_DB.
    fn excited(&self) -> &[Vec<Spectrum>] {
        self.excited.get_or_init(|| {
            let gain = self.gain();
            let one = |t: &Track, f: usize| -> Spectrum {
                std::array::from_fn(|i| {
                    let into = self.bank.spread[i].iter().zip(&t.ear.power[f]);
                    gain[i] * into.map(|(w, p)| w * p).sum::<f32>()
                })
            };
            (0..self.dry.power.len()).map(|f| self.tracks.iter().map(|t| one(t, f)).collect()).collect()
        })
    }

    /// How loud the tracks are together, dB.
    fn loudness(&self) -> f32 {
        db(self.dry.level(&self.bank, self.dry.whole()))
    }

    fn gain(&self) -> Spectrum {
        let level = self.loudness();
        self.bank.quiet.map(|q| 10f32.powf((LISTENING_DB - level - q) / 10.0))
    }

    /// How much of each track is left in each place then: [track][place].
    fn left(&self, (who, times): Turned) -> Vec<Vec<Left>> {
        let by: Vec<f32> = (0..self.tracks.len()).map(|t| if who.contains(&t) { times } else { 1.0 }).collect();
        let mut out = vec![vec![Left::default(); self.places.len()]; self.tracks.len()];
        for place in 0..self.places.len() {
            for tracks in &self.excited()[self.frames(place..place + 1)] {
                for band in 0..BANDS {
                    let all: f32 = tracks.iter().zip(&by).map(|(t, by)| t[band] * by).sum();
                    for ((t, by), out) in tracks.iter().zip(&by).zip(&mut out) {
                        let own = t[band] * by;
                        out[place].alone += partial_loudness(own, 0.0);
                        out[place].left += partial_loudness(own, (all - own).max(0.0));
                    }
                }
            }
        }
        out
    }

    /// The share of track `t` that would be heard in these places then.
    fn share_if(&self, t: usize, places: &Range<usize>, (who, times): Turned) -> f32 {
        let by: Vec<f32> = (0..self.tracks.len()).map(|t| if who.contains(&t) { times } else { 1.0 }).collect();
        let (mut alone, mut left) = (0.0, 0.0);
        for tracks in &self.excited()[self.frames(places.clone())] {
            for band in 0..BANDS {
                let all: f32 = tracks.iter().zip(&by).map(|(t, by)| t[band] * by).sum();
                let own = tracks[t][band] * by[t];
                alone += partial_loudness(own, 0.0);
                left += partial_loudness(own, (all - own).max(0.0));
            }
        }
        left / alone.max(1e-20)
    }

    /// Who hides track `t` in these places the most, and at which frequency.
    fn who_hides(&self, t: usize, places: Range<usize>) -> (usize, f32) {
        let mut lost = vec![[0.0f32; BANDS]; self.tracks.len()];
        for tracks in &self.excited()[self.frames(places)] {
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

    /// What `ear` loses in mono, dB, in these spectra.
    fn mono_loss(&self, ear: &Ear, frames: Range<usize>) -> f32 {
        let sum = |s: &[Spectrum]| s.iter().map(|p| self.bank.weigh(p)).sum::<f32>();
        let both = sum(&ear.power[frames.clone()]);
        if both <= 0.0 {
            return 0.0;
        }
        db(sum(&ear.mono[frames]) / both)
    }

    /// The same of the finished mix below 160 Hz, unweighted.
    fn low_mono_loss(&self) -> f32 {
        let sum = |s: &[Spectrum]| s.iter().flat_map(|p| &p[..LOW_BANDS]).sum::<f32>();
        let both = sum(&self.mix.ear.power);
        if both <= 0.0 {
            return 0.0;
        }
        db(sum(&self.mix.ear.mono) / both)
    }

    /// The loudness range, LU: how far the quiet parts lie under the loud ones
    /// (EBU Tech 3342: the middle of what is heard in windows of 3 s).
    fn range(&self) -> Option<f32> {
        const WINDOW: usize = (3.0 * RATE) as usize / HOP;
        let all: Vec<f32> = self.mix.ear.power.iter().map(|p| self.bank.weigh(p)).collect();
        let mut windows: Vec<f32> = all.windows(WINDOW).map(|w| w.iter().sum::<f32>() / WINDOW as f32).collect();
        windows.retain(|p| db(*p) - 0.691 > -70.0);
        let mean = windows.iter().sum::<f32>() / windows.len().max(1) as f32;
        windows.retain(|p| *p > 0.01 * mean);
        windows.sort_by(f32::total_cmp);
        let at = |share: f32| windows.get((share * (windows.len().max(1) - 1) as f32).round() as usize);
        Some(db(at(0.95)? / at(0.10)?))
    }
}

fn hz(f: f32) -> String {
    match f {
        f if f < 1000.0 => format!("{f:.0} Hz"),
        f => format!("{:.1} kHz", f / 1000.0),
    }
}

/// The middle of a band so many ERB wide, and down where one band holds half
/// an octave the notes that lie in it: `71 Hz (A1 to F2)`.
fn band(f: f32, wide: f32) -> String {
    let half = 0.5 * wide * 24.7 * (1.0 + 0.00437 * f);
    let note = |f: f32| score::name(69.0 + 12.0 * (f / 440.0).log2());
    match f {
        f if f < 200.0 => format!("{} ({} to {})", hz(f), note(f - half), note(f + half)),
        f => hz(f),
    }
}

/// `v` in whole steps, and never -0.
fn tidy(v: f32, step: f32) -> f32 {
    (v / step).round() * step + 0.0
}

/// How much of a track is heard in these places.
fn share(left: &[Left]) -> f32 {
    let (alone, rest) = left.iter().fold((0.0f32, 0.0f32), |(a, b), l| (a + l.alone, b + l.left));
    rest / alone.max(1e-20)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDS: usize = 16;

    type Sound<'a> = (&'a str, u16, &'a dyn Fn(f32) -> (f32, f32));

    /// A made-up song at 120 bpm, each track a function of the time,
    /// with these notes on paper.
    fn song_with(tracks: &[Sound], notes: Vec<Note>) -> Heard {
        let onsets = onsets(&notes, SECONDS as f64);
        let moments = attack::Moments::new(onsets.iter().map(|o| o.1), SECONDS * RATE as usize);
        let track = |t: &Sound| Track {
            name: t.0.into(),
            channel: t.1,
            ducks: false,
            makes_way_for: Vec::new(),
            kick: kit_for_channel(t.1).is_some(),
            fader: 1.0,
            rides: false,
            top: 1.0,
            down: Vec::new(),
            stereo: 1.0,
            eq_low: None,
            feeds: false,
            fed: false,
            ear: Ear::new(),
            near: attack::Near::new(moments.clone()),
            tuner: pitch::Tuner::new(&notes, t.1),
        };
        let mut heard = Heard {
            bank: Bank::new(),
            near: attack::Bank::new(),
            tracks: tracks.iter().map(track).collect(),
            dry: Ear::new(),
            mix: Mix::new(Stage::Tanh),
            mix_gain: (1.0, false),
            onsets,
            notes,
            places: (0..SECONDS / 2).map(|k| (k as f64 * 2.0, k as f64 * 4.0)).collect(),
            beats: true,
            bars: false,
            sections: Vec::new(),
            ends: false,
            whole: false,
            warnings: Vec::new(),
            excited: Default::default(),
        };
        let mut nobody = pitch::Tuner::default();
        for i in 0..SECONDS * RATE as usize {
            let at = i as f32 / RATE;
            let mut sum = (0.0, 0.0);
            for (sound, t) in tracks.iter().zip(&mut heard.tracks) {
                let s = sound.2(at);
                sum = (sum.0 + s.0, sum.1 + s.1);
                t.listen(&[s], &mut heard.bank, &heard.near);
            }
            heard.dry.push(sum, &mut heard.bank, &mut nobody);
            heard.mix.push((sum.0.tanh(), sum.1.tanh()), 1.0, &mut heard.bank);
        }
        heard
    }

    fn song(tracks: &[Sound]) -> Heard {
        song_with(tracks, Vec::new())
    }

    fn note(channel: u16, start: f64, end: f64, pitch: f32) -> Note {
        Note { channel, start, end, pitch: Some(pitch), moves: false, held: true, kick: false }
    }

    fn sine(hz: f32, t: f32) -> f32 {
        (std::f32::consts::TAU * hz * t).sin()
    }

    fn both(x: f32) -> (f32, f32) {
        (x, x)
    }

    /// The share of track `t` that is heard over the whole song.
    fn share(heard: &Heard, t: usize) -> f32 {
        let left = heard.left(NOTHING);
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
        assert!(heard.report(false, &[]).contains("Nothing stands out"), "{}", heard.report(false, &[]));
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
        .report(false, &[]);
        assert!(report.contains("1. pad is hidden in beats 8..24"), "{report}");
        assert!(report.contains("organ covers it most"), "{report}");
        // 23 dB down: no fader brings that back, and it says so
        assert!(report.contains("\n   Turning pad up "), "{report}");
        // the organ away, the pad is all there is at its pitch
        assert!(report.contains("Let organ rest there (then 100 % of pad gets through), or try pad in"), "{report}");
    }

    /// What ducks under the organ is meant to: a question, and only the other
    /// one is a finding.
    #[test]
    fn a_track_that_makes_way_is_only_a_question() {
        let mut heard = song(&[
            ("organ", 1, &|t| both(0.15 * sine(1000.0, t))),
            ("a", 2, &|t| both(0.01 * sine(850.0, t))),
            ("b", 3, &|t| both(0.01 * sine(1176.0, t))),
        ]);
        let report = heard.report(false, &[]);
        assert!(report.contains("1. organ covers "), "{report}");
        heard.tracks[1].makes_way_for = vec![1];
        let report = heard.report(false, &[]);
        assert!(report.contains("1. b is hidden") && report.contains(" - a ("), "{report}");
        assert!(report.contains(") ducks under organ and is hidden there: meant?"), "{report}");
        let without = |report: &str| -> f32 {
            let share = report.split("Without organ ").nth(1).and_then(|s| s.split(' ').next()?.parse().ok());
            share.unwrap_or_else(|| panic!("{report}"))
        };
        assert!(without(&report) > 50.0, "{report}");
        heard.tracks[2].makes_way_for = vec![1];
        let report = heard.report(false, &[]);
        assert!(report.contains("Nothing stands out.") && report.contains(") duck under organ and are"), "{report}");
        // a reed hides it as well: it is no more to be heard without the organ
        let mut heard = song(&[
            ("organ", 1, &|t| both(0.15 * sine(1000.0, t))),
            ("a", 2, &|t| both(0.01 * sine(850.0, t))),
            ("reed", 3, &|t| both(0.12 * sine(1000.0, t))),
        ]);
        heard.tracks[1].makes_way_for = vec![1];
        let report = heard.report(false, &[]);
        assert!(without(&report) < 15.0, "{report}");
    }

    #[test]
    fn it_knows_what_a_track_makes_way_for() {
        let ways = |line: &str| {
            let text = format!(
                "bpm 120\ntail 0\ntrack tune\nC5:4\ntrack beat kit=909\nBD BD BD BD\ntrack pad {line}\nC4:4\n"
            );
            let heard = hear(&crate::song::parse_song_text(&text).unwrap(), &Cut::default(), None);
            let of = |name: &str| heard.tracks.iter().find(|t| t.name == name).unwrap();
            assert!(!of("pad").makes_way_for.contains(&of("beat").channel), "{line}");
            of("pad").makes_way_for.contains(&of("tune").channel)
        };
        assert!(ways("duck=0.5 duck_from=tune") && ways("duck=0.5 duck_from=beat.BD,tune.level"));
        // (no depth, one note, one band, a drum)
        assert!(!ways("") && !ways("duck_from=tune") && !ways("duck=0.5 duck_from=tune.C5"));
        assert!(!ways("duck=0.5 duck_from=tune:..200") && !ways("duck=0.5 duck_from=beat.BD"));
    }

    /// What it says to try does what it says.
    #[test]
    fn a_suggestion_is_the_smallest_step_and_works() {
        let hear = |gain: f32| {
            let bass = move |t: f32| both(0.112 * gain * sine(60.0, t));
            let pad = |t: f32| both(0.15 * sine(66.0, t) + 0.15 * sine(500.0, t));
            song(&[("bass", 1, &bass), ("pad", 2, &pad)])
        };
        let mut before = hear(1.0);
        let report = before.report(false, &[]);
        assert!(report.contains("1. bass is hidden"), "{report}");
        let gain = report.split("Try: bass gain=").nth(1).and_then(|s| s.split(' ').next()?.parse().ok());
        let after = hear(gain.unwrap_or_else(|| panic!("{report}"))).report(false, &[]);
        assert!(!after.contains("is hidden"), "{after}");
        // a fader at its end leaves the other one
        before.tracks[0].top = 4.0;
        let report = before.report(false, &[]);
        assert!(report.contains("There is no room to turn bass up. Let pad rest there"), "{report}");
    }

    #[test]
    fn numbers_are_written_for_people() {
        assert_eq!([band(71.0, 1.0), band(479.0, 1.0)], ["71 Hz (A1 to F2)", "479 Hz"]);
        assert_eq!(format!("{:+.1} {:+.0}", tidy(-0.04, 0.1), tidy(-0.4, 1.0)), "+0.0 +0");
        // (a column in which no track has anything to tell is left out)
        let mut heard = song(&[("bell", 1, &|t| both(0.1 * sine(3000.0, t)))]);
        let report = heard.report(false, &[]);
        assert!(report.contains("  heard") && !report.contains("attacks heard"), "{report}");
        assert!(!report.contains("limiter"), "{report}");
        heard.mix.stage = Stage::Limiter;
        heard.mix.taken[3] = 7.3;
        assert!(heard.report(false, &[]).lines().next().is_some_and(|l| l.ends_with("the limiter takes up to 7.3 dB off")));
    }

    /// The pad comes out from under the organ with 8 dB more, and hides a flute
    /// 16 beats after the organ has stopped.
    #[test]
    fn what_a_fader_hides_later_is_told() {
        let pad = |t: f32| both(0.02 * sine(850.0, t));
        let organ = |t: f32| both(if t < 8.0 { 0.15 } else { 0.0 } * sine(1000.0, t));
        let flute = |t: f32| both(if t < 12.0 { 0.0 } else { 0.022 } * sine(850.0, t));
        let alone = song(&[("pad", 1, &pad), ("organ", 2, &organ)]).report(false, &[]);
        assert!(alone.contains("Try: pad gain=2.51 (now 1, +8 dB) lets"), "{alone}");
        let report = song(&[("pad", 1, &pad), ("organ", 2, &organ), ("flute", 3, &flute)]).report(false, &[]);
        let told = "Turning pad up 8 dB would do, but then flute is hidden in beats 24..32.";
        assert!(!report.contains("flute is hidden in beats 24..32: ") && report.contains(told), "{report}");
        // and that one is hidden for longer, where it is for a while already
        let swells = |t: f32| both(if t < 8.0 { 0.0 } else if t < 12.0 { 0.012 } else { 0.022 } * sine(850.0, t));
        let report = song(&[("pad", 1, &pad), ("organ", 2, &organ), ("flute", 3, &swells)]).report(true, &[]);
        assert!(report.contains("but then flute is hidden for longer, in beats 16..32."), "{report}");
    }

    /// A fader that an automation moves goes no further than its highest value
    /// lets it: the pad needs 8 dB.
    #[test]
    fn a_lane_has_an_end_too() {
        let organ = |t: f32| both(if t < 8.0 { 0.15 } else { 0.0 } * sine(1000.0, t));
        let mut heard = song(&[("pad", 1, &|t| both(0.02 * sine(850.0, t))), ("organ", 2, &organ)]);
        heard.tracks[0].rides = true;
        let report = heard.report(false, &[]);
        assert!(report.contains("Try: every value of pad.gain times 2.51 lets"), "{report}");
        heard.tracks[0].top = 2.0;
        let report = heard.report(false, &[]);
        assert!(report.contains("Turning pad up is not enough: 6 dB bring out "), "{report}");
    }

    /// The pad covers two tracks at once: told once, with both faders and what
    /// they let through.
    #[test]
    fn one_that_covers_two_is_told_once() {
        let report = |hz: [f32; 2], level: f32| {
            let heard = song(&[
                ("pad", 1, &|t| both(0.15 * sine(1000.0, t))),
                ("a", 2, &|t| both(level * sine(hz[0], t))),
                ("b", 3, &|t| both(level * sine(hz[1], t))),
            ]);
            assert_eq!(heard.account().findings.iter().filter(|f| f.kind == "hidden").count(), 1);
            heard.report(false, &[])
        };
        let one = report([850.0, 1176.0], 0.02);
        assert!(one.contains("1. pad covers a (") || one.contains("1. pad covers b ("), "{one}");
        assert!(one.contains("Try: a gain=") || one.contains("Try: b gain="), "{one}");
        assert!(one.contains(" % of a and ") || one.contains(" % of b and "), "{one}");
        // so near each other that no fader helps
        let near = report([960.0, 1040.0], 0.05);
        assert!(near.contains("Turning them up "), "{near}");
    }

    /// A track with notes and no sound comes first, unless another listens to it.
    #[test]
    fn a_track_without_a_sound_is_told_first() {
        let notes = (0..4).map(|k| note(2, k as f64, k as f64 + 1.0, 60.0)).collect();
        let mut heard = song_with(&[("lead", 1, &|t| both(0.1 * sine(1000.0, t))), ("ghost", 2, &|_| both(0.0))], notes);
        heard.tracks[1].fader = 0.0;
        let report = heard.report(false, &[]);
        assert!(report.contains("1. ghost plays 4 notes and makes no sound.\n   Try: ghost gain=1 (now 0)"), "{report}");
        heard.tracks[1].feeds = true;
        assert!(!heard.report(false, &[]).contains("makes no sound"));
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
        let report = heard.report(false, &[]);
        assert!(!report.contains("is hidden") && report.contains("a and b are about equally"), "{report}");
        // three of them are told once
        let bass = |hz: f32| move |t: f32| both(0.2 * sine(hz, t));
        let three = song(&[("a", 1, &bass(60.0)), ("b", 2, &bass(61.2)), ("c", 3, &bass(62.4))]);
        let lows = three.account().findings.into_iter().filter(|f| f.kind == "low end").collect::<Vec<_>>();
        assert!(lows.len() <= 1 && lows.iter().all(|f| f.tracks.len() > 1), "{lows:?}");
        // two fights of one track, one after the other, are two
        let half = |hz: f32, second: bool| move |t: f32| both(if (t < 8.0) != second { 0.2 } else { 0.0 } * sine(hz, t));
        let turns = song(&[("a", 1, &bass(60.0)), ("b", 2, &half(62.4, false)), ("c", 3, &half(62.4, true))]);
        assert_eq!(turns.account().findings.iter().filter(|f| f.kind == "low end").count(), 2);
    }

    /// The bass is the weaker of the two down there, and it is the pad that gives way.
    #[test]
    fn the_bass_keeps_its_low_end() {
        let pad = |t: f32| both(0.2 * sine(60.0, t) + 0.2 * sine(500.0, t));
        let mut heard = song(&[("bass", 1, &|t| both(0.19 * sine(62.4, t))), ("pad", 2, &pad)]);
        // an EQ that is there is turned, not written twice, to a value that is
        // short, and that the knob has
        for (eq_low, told) in [
            (None, "Try: pad with eq_low=-6 eq_low_freq=150\n"),
            (Some((0.3, false)), "Try: pad with eq_low=-5.7 (now 0.3)\n"),
            (Some((-23.0, false)), "Try: a lower eq_low on pad\n"),
            (Some((0.3, true)), "Try: a lower eq_low on pad\n"),
        ] {
            heard.tracks[1].eq_low = eq_low;
            let report = heard.report(false, &[]);
            assert!(report.contains(told), "{told}{report}");
        }
    }

    #[test]
    fn it_names_the_low_end_that_fights() {
        let report = song(&[
            ("beat", crate::drums::DRUM_CHANNEL, &|t| both(0.3 * sine(60.0, t))),
            ("bass", 2, &|t| both(if t < 8.0 { 0.25 } else { 0.05 } * sine(65.0, t))),
        ])
        .report(false, &[]);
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
        let report = song(&[("pad", 1, &wide), ("bell", 2, &|t| both(0.05 * sine(3000.0, t)))]).report(false, &[]);
        assert!(report.contains("On one loudspeaker pad loses 14 dB in beats 0..32"), "{report}");
        assert!(report.contains("pad with stereo=0.2: 3 dB are lost then"), "{report}");
    }

    #[test]
    fn a_hot_mix_is_found() {
        let loud = |t: f32| both(if t < 6.0 { 1.5 } else { 0.2 } * sine(440.0, t));
        let mut heard = song(&[("loud", 1, &loud)]);
        let report = heard.report(false, &[]);
        // atanh(tanh(1.5)) / tanh(1.5) = 4.4 dB
        assert!(report.contains("it rounds 4.4 dB off the highest peak"), "{report}");
        assert!(report.contains("in 3 of 8 stretches"), "{report}");
        assert!(report.contains("Try: bus mix gain=0.41: it rounds 1 dB off then\n"), "{report}");
        // 1 dB, as after that advice, is fine; so are 1.9 dB in one place, and
        // 1.5 dB in two, though they are a quarter of this short song
        for (peak, until, told) in
            [(0.612, 5.9, false), (0.88, 1.9, false), (0.95, 1.9, true), (0.77, 3.9, false), (0.77, 5.9, true)]
        {
            let heard = song(&[("loud", 1, &|t: f32| both(if t < until { peak } else { 0.2 } * sine(440.0, t)))]);
            assert_eq!(heard.report(false, &[]).contains("too hot"), told, "{peak} for {until} s");
        }
        // a fader that moves gets no new value
        heard.mix_gain = (0.8, true);
        assert!(heard.report(false, &[]).contains("Try: mix.gain times 0.41 there: it rounds 1 dB off then\n"));
        // a MIDI file has no line to change
        heard.beats = false;
        assert!(!heard.report(false, &[]).contains("Try"));
    }

    /// Eight plucks under an organ on their own pitch, then eight without it;
    /// the harp's faint high tone is heard all the time.
    #[test]
    fn attacks_that_drown_are_counted_and_a_fader_is_suggested() {
        let pluck = |t: f32| {
            let into = t % 1.0;
            let open = 0.5 - 0.5 * (std::f32::consts::PI * (into / 0.008).min(1.0)).cos();
            0.05 * open * sine(660.0, t) * (-into * 9.0).exp()
        };
        let harp = |t: f32| both(pluck(t) + 0.005 * sine(3000.0, t));
        let organ = |t: f32| both(if t < 8.0 { 0.15 } else { 0.0 } * sine(640.0, t));
        let plucked = |k: usize| Note { held: false, ..note(1, k as f64, k as f64 + 1.0, 76.0) };
        let notes: Vec<Note> = (0..SECONDS).map(plucked).collect();
        let heard = song_with(&[("harp", 1, &harp), ("organ", 2, &organ)], notes.clone());
        let account = heard.account();
        let lost = account.attacks[0].iter().filter(|a| !a.1.heard).count();
        assert!((7..=8).contains(&lost) && account.attacks[0].len() == SECONDS, "{lost}");
        assert!(account.attacks[1].is_empty());
        let report = heard.report(true, &[]);
        assert!(report.contains("attacks of harp are lost") && report.contains("organ covers them"), "{report}");
        assert!(report.contains("attacks heard"), "{report}");
        // 6 dB are enough, and 4 are not
        assert!(report.contains("Try: harp gain=2 "), "{report}");
        // Its fader at its end: what the organ's rest brings back is counted
        // where the organ is, and not where a reed covers it later
        let reed = |t: f32| both(if t >= 12.0 { 0.15 } else { 0.0 } * sine(640.0, t));
        let mut three = song_with(&[("harp", 1, &harp), ("organ", 2, &organ), ("reed", 3, &reed)], notes.clone());
        three.tracks[0].top = 4.0;
        let report = three.report(true, &[]);
        let rests = "no room to turn harp up. Let organ rest there (then 100 % of the ones lost there are heard), or try";
        assert!(report.contains(rests), "{report}");
        // (and if the harp sounds because of the organ, nobody knows)
        (three.tracks[0].fed, three.tracks[1].feeds) = (true, true);
        let report = three.report(true, &[]);
        assert!(report.contains("no room to turn harp up. Try harp in another octave."), "{report}");
        // Where another organ covers them as well, the first one's rest brings
        // none of them back
        let other = |t: f32| both(if t < 8.0 { 0.12 } else { 0.0 } * sine(640.0, t));
        let mut two = song_with(&[("harp", 1, &harp), ("organ", 2, &organ), ("other", 3, &other)], notes.clone());
        two.tracks[0].top = 4.0;
        let report = two.report(true, &[]);
        let none = "no room to turn harp up. Even without organ none of the ones lost there are heard. Try harp in";
        assert!(report.contains(none), "{report}");
        // The organ hides all of the harp and no fader helps; the attacks that
        // the reed covers are told with that, with their number and place
        let pipes = |t: f32| both(if t < 8.0 { 0.6 } else { 0.0 } * sine(640.0, t));
        let sounds: [Sound; 3] = [("harp", 1, &|t| both(pluck(t))), ("organ", 2, &pipes), ("reed", 3, &reed)];
        let report = song_with(&sounds, notes.clone()).report(true, &[]);
        let besides = "Besides, 4 more of the 16 attacks of harp are lost, most in beats 24..32 under reed: harp gain=";
        assert!(report.contains(besides) && report.matches("attacks of harp").count() == 1, "{report}");
        // a harp that goes under as a whole is told once
        let alone = |t: f32| both(pluck(t));
        let gone = song_with(&[("harp", 1, &alone), ("organ", 2, &organ)], notes).account();
        let of_the_harp = |f: &&findings::Finding| f.tracks.first().is_some_and(|t| t == "harp");
        assert_eq!(gone.findings.iter().filter(of_the_harp).count(), 1, "{:?}", gone.findings);
    }

    #[test]
    fn another_octave_is_for_one_or_two_tunes() {
        const TONES: [f32; 3] = [300.0, 800.0, 2000.0];
        let organ = |t: f32| both(TONES.iter().map(|hz| 0.2 * sine(*hz, t)).sum());
        let soft = TONES.map(|hz| move |t: f32| both(0.003 * sine(hz, t)));
        let told = |channels: &[u16]| {
            let mut sounds: Vec<Sound> = vec![("organ", 1, &organ)];
            for (k, channel) in channels.iter().enumerate() {
                sounds.push((["one", "two", "three"][k], *channel, &soft[k]));
            }
            let report = song(&sounds).report(true, &[]);
            assert!(report.contains("Let organ rest there"), "{report}");
            report.contains("in another octave")
        };
        assert_eq!([told(&[2]), told(&[2, 3]), told(&[2, 3, 4])], [true, true, false]);
        assert!(!told(&[crate::drums::DRUM_CHANNEL]));
    }

    /// A bass note that starts with the kick is covered by it: no lost attack,
    /// and a question when it is so for most of them.
    #[test]
    fn a_kick_may_cover_the_bass_it_plays_with() {
        let hit = |t: f32| (-(t % 1.0) * 9.0).exp();
        let kick = |t: f32| both(0.5 * hit(t) * sine(100.0, t));
        let bass = |t: f32| both(0.05 * hit(t) * sine(104.0, t) + 0.005 * sine(3000.0, t));
        let beat = crate::drums::DRUM_CHANNEL;
        // is it told as lost attacks, and as a question about the kick?
        let told = |late: f64, every: usize| {
            let of = |channel: u16, late: f64, kick: bool, every: usize| {
                (0..SECONDS).step_by(every).map(move |k| {
                    let at = k as f64 + late;
                    Note { held: false, kick, ..note(channel, at, at + 0.9, 38.0) }
                })
            };
            // (and a hat with every bass note, which is no excuse)
            let hats = of(beat, 0.0, false, 1);
            let notes = of(beat, late, true, every).chain(hats).chain(of(2, 0.0, false, 1)).collect();
            let account = song_with(&[("beat", beat, &kick), ("bass", 2, &bass)], notes).account();
            ["attacks", "under the kick"].map(|kind| account.findings.iter().any(|f| f.kind == kind))
        };
        assert_eq!(told(0.0, 1), [false, true]);
        // (the same sound, with the kick written elsewhere, or with every third note)
        assert_eq!([told(0.05, 1), told(-0.1, 1), told(0.0, 3)], [[true, false]; 3]);
    }

    /// Two tracks on one key, one of them 30 cents flat; a key that makes no
    /// sound; and a tone that goes on long after its key was let go.
    #[test]
    fn tuning_missing_and_stuck_notes_are_found() {
        let low = 440.0 * (-30f32 / 1200.0).exp2();
        let flat = |t: f32| both(0.1 * sine(low, t) + 0.03 * sine(2.0 * low, t));
        let true_a = |t: f32| both(if t < 4.0 { 0.1 } else { 0.0 } * sine(440.0, t));
        let notes = vec![note(1, 0.0, 3.0, 69.0), note(2, 0.0, 3.5, 69.0), note(2, 8.0, 9.0, 69.0)];
        let heard = song_with(&[("flat", 1, &flat), ("true", 2, &true_a)], notes);
        let account = heard.account();
        let cents = |t: usize| account.cents[t].unwrap();
        assert!((cents(0) + 30.0).abs() < 2.0 && cents(1).abs() < 2.0, "{:?}", account.cents);
        let kinds: Vec<&str> = account.findings.iter().map(|f| f.kind).collect();
        for kind in ["tuning", "silent notes", "stuck note"] {
            assert_eq!(kinds.iter().filter(|k| **k == kind).count(), 1, "{kind} in {kinds:?}");
        }
        let report = heard.report(true, &[]);
        assert!(report.contains("cents lower than it is written. It beats against true: A4 and A4 at beat 0"), "{report}");
        assert!(report.contains("A note of true makes no sound, at beat 16"), "{report}");
        assert!(report.contains("flat sounds on for 13 s after its last note at beat 6"), "{report}");
        let json = heard.json("a.song", &[]);
        assert!(json.contains("\"silent_notes\": [\"beat 16\"]"), "{json}");
    }

    /// A song that stops in full sound, a bass whose sides cancel, and two held
    /// notes a semitone apart.
    #[test]
    fn a_cut_off_end_a_bass_lost_in_mono_and_a_rub_are_found() {
        let bass = |t: f32| (0.2 * sine(65.0, t), -0.1 * sine(65.0, t));
        let sounds: [Sound; 3] = [
            ("bass", 1, &bass),
            ("pad", 2, &|t| both(0.1 * sine(329.6, t))),
            ("lead", 3, &|t| both(0.1 * sine(349.2, t))),
        ];
        let end = SECONDS as f64;
        let mut heard = song_with(&sounds, vec![note(1, 0.0, end, 36.0), note(2, 0.0, end, 64.0), note(3, 1.0, 4.0, 65.0)]);
        assert!(!heard.report(true, &[]).contains("stops while"));
        heard.ends = true;
        let report = heard.report(true, &[]);
        assert!(report.contains("The song stops while it still sounds"), "{report}");
        assert!(report.contains("The low end (under 160 Hz) loses 10 dB on one loudspeaker"), "{report}");
        // (a question, after all that is worth changing)
        assert!(report.ends_with("\nAlso:\n - pad E4 rubs against lead F4 for 3.0 s from beat 2: meant?\n"), "{report}");
    }

    #[test]
    fn a_wish_for_a_balance_names_the_fader() {
        let mut heard = song(&[
            ("lead", 1, &|t| both(0.1 * sine(1000.0, t))),
            ("pads", 2, &|t| both(0.1 * sine(1100.0, t))),
        ]);
        heard.tracks[0].fader = 0.5;
        let wish = findings::Wish::read("lead over pads by 6").unwrap();
        let granted = heard.grant(&wish).unwrap();
        assert!(granted.now.abs() < 0.5, "{}", granted.now);
        assert!((granted.either[0].2 - 1.0).abs() < 0.06 && (granted.either[1].2 - 0.5).abs() < 0.03);
        assert!(heard.report(false, &[granted]).contains("lead gain="));
        // a fader ends at 4, so only the other one can do this
        let far = heard.grant(&findings::Wish::read("lead over pads by 20").unwrap()).unwrap();
        assert!(far.either.len() == 1 && far.either[0].0 == "pads", "{}", far.text);
        assert!(far.text.contains("pads gain=") && !far.text.contains("lead gain="), "{}", far.text);
        assert!(heard.grant(&findings::Wish::read("lead over bass by 6").unwrap()).is_err());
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
        play(&song, &channels, &Cut::default(), None, |b| heard.extend(b.out.iter().map(|o| o.0)));
        assert_eq!(heard, crate::song::render_offline(&song, RATE).collect::<Vec<_>>());

        let heard = hear(&song, &Cut::default(), None);
        let names: Vec<&str> = heard.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["beat", "low", "high"]);
        let level = |t: usize| db(heard.tracks[t].ear.level(&heard.bank, heard.tracks[t].ear.whole()));
        assert!(level(1) - level(2) > 10.0, "{} {}", level(1), level(2));
        assert!(heard.report(false, &[]).contains("LUFS"));
    }

    /// `--range` hears what a render of that range has, and calls its places
    /// by their names in the whole song; bars count where the song counts.
    #[test]
    fn a_range_keeps_its_place_in_the_song() {
        let text = "bpm 120\nmeter 3/4\ntail 0.5\nsection A m1..m5\nsection B m5..m9\n\
                    track low gain=0.5\n(A2:1 C3:2)x8\ntrack high gain=0.25\n>B (A4:3)x4\n\
                    automate high.gain\n0.25 >m7 0.5\n";
        let mut song = crate::song::parse_song_text(text).unwrap();
        let audition = Audition { range: Some("B".into()), ..Audition::default() };
        let cut = audition.cut(&mut song).unwrap();
        let heard = hear(&song, &cut, None);
        assert_eq!(heard.mix.samples, 288_000);
        assert_eq!(heard.sections.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["B"]);
        assert_eq!((heard.span(&(4..6)), heard.moment(1.75)), ("m5..m7".into(), "m6+0.5".into()));
        assert_eq!(heard.say(&(4..6), 3), "m5..m7 (beats 12..18) and 2 more places");
        assert!((heard.tracks[0].fader, heard.tracks[0].rides) == (0.5, false));
        assert!((heard.tracks[1].fader, heard.tracks[1].rides) == (0.25, true));
        assert_eq!(heard.onsets.iter().filter(|o| o.0 == heard.tracks[1].channel).count(), 4);
        assert!(heard.report(false, &[]).contains("LUFS"));
    }

    /// A note that starts 20 ms before a range ends has no time to be heard in
    /// it, and is not called silent; nor is a track that has no other there.
    #[test]
    fn a_note_on_the_edge_of_a_range_is_not_missing() {
        let text = "bpm 120\ntail 1\ntrack low gain=0.5\nA2:3.96 C3:4\ntrack high gain=0.5\nR:3.96 C5:4\n";
        let mut song = crate::song::parse_song_text(text).unwrap();
        let audition = Audition { range: Some("0..4".into()), ..Audition::default() };
        let cut = audition.cut(&mut song).unwrap();
        let heard = hear(&song, &cut, None);
        assert_eq!((heard.notes.len(), heard.onsets.len()), (3, 1));
        let report = heard.report(true, &[]);
        assert!(!report.contains("no sound"), "{report}");
    }

    #[test]
    fn a_very_quiet_song_may_be_mixed_elsewhere() {
        let says = |gain: &str, range: Option<&str>| {
            let text = format!("bpm 120\ntail 0\ntrack a gain={gain}\n(A2:1 E3:1)x8\n");
            let mut song = crate::song::parse_song_text(&text).unwrap();
            let audition = Audition { range: range.map(String::from), ..Audition::default() };
            let cut = audition.cut(&mut song).unwrap();
            let heard = hear(&song, &cut, None);
            let quiet = heard.mix.meter.levels(1.0).2 < VERY_QUIET;
            (quiet, heard.report(false, &[]).contains("This is very quiet."))
        };
        assert_eq!([says("4", None), says("0.02", None)], [(false, false), (true, true)]);
        assert_eq!(says("0.02", Some("0..8")), (true, false));
    }

    #[test]
    fn it_knows_the_eq_that_is_written() {
        let eq = |line: &str, more: &str| {
            let text = format!("bpm 120\ntail 0\ntrack a {line}\nC4:4\n{more}");
            hear(&crate::song::parse_song_text(&text).unwrap(), &Cut::default(), None).tracks[0].eq_low
        };
        assert_eq!([eq("eq_high=3", ""), eq("eq_low=-4", "")], [None, Some((-4.0, false))]);
        assert_eq!(eq("eq_low=-4", "automate a.eq_low\n-4 -8:2\n"), Some((-4.0, true)));
    }

    #[test]
    fn it_knows_a_mix_fader_that_is_written() {
        let fader = |line: &str| {
            let text = format!("bpm 120\ntail 0\ntrack a\nC4:4\n{line}");
            hear(&crate::song::parse_song_text(&text).unwrap(), &Cut::default(), None).mix_gain
        };
        assert_eq!([fader(""), fader("bus mix duck=0.1\n")], [(1.0, false); 2]);
        assert_eq!(fader("bus mix gain=0.8\n"), (0.8, false));
        assert_eq!(fader("bus mix\nautomate mix.gain\n0.2 1:4\n"), (0.2, true));
    }

    /// A track that fades in from nothing is meant to begin without a sound.
    #[test]
    fn a_fade_from_nothing_has_no_silent_notes() {
        let silent_and_top = |lane: &str| {
            let text = format!("bpm 120\ntail 1\ntrack a gain=3\n(A4:0.5)x32\nautomate a.gain\n{lane}\n");
            let heard = hear(&crate::song::parse_song_text(&text).unwrap(), &Cut::default(), None);
            (heard.account().silent[0].len(), heard.tracks[0].top)
        };
        assert_eq!(silent_and_top("0 1:16@smooth").0, 0);
        // nor has one that is taken out for a while
        assert_eq!([silent_and_top("1 R:4 0 R:4 2"), silent_and_top("1")], [(0, 2.0), (0, 1.0)]);
    }

    #[test]
    fn a_song_without_notes_is_called_silent() {
        // (a text with rests and nothing else is refused before it gets here)
        let song = crate::song::parse_song_text("bpm 120\ntail 2\nautomate waveform\n1\ntrack a\nR:4\n").unwrap();
        assert!(hear(&song, &Cut::default(), None).report(false, &[]).contains("silent"));
    }
}

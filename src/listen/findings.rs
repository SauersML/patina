// What is worth a sentence, how much it matters, and what to try.

use super::attack::{self, Attack};
use super::score::name;
use super::*;

/// Less than this in mono, more than this off a peak.
const MONO_LOSS_DB: f32 = -6.0;
const LOW_MONO_LOSS_DB: f32 = -2.0;
const SHAVED_DB: f32 = 1.0;
/// A limiter may do more before it is heard: this much, for this share of
/// the song.
const LIMITED_DB: f32 = 3.0;
const LIMITED_SHARE: f32 = 0.1;
/// Heard well enough: what a suggested fader aims at.
const HEARD_WELL: f32 = 0.3;
/// How far a suggested fader goes, dB.
const STEPS_DB: [f32; 7] = [2.0, 3.0, 4.0, 6.0, 8.0, 10.0, 12.0];
/// A note this far under its track's level makes no sound.
const SILENT_DB: f32 = -45.0;
/// Two notes an octave or nothing apart that differ by this much beat; a
/// track this far off its written pitch is out of tune.
const CLASH_CENTS: f32 = 12.0;
const OFF_CENTS: f32 = 10.0;
/// A song that stops while it is this near its own loudness is cut off.
const CUT_OFF_DB: f32 = -40.0;

#[derive(Debug)]
pub(super) struct Finding {
    /// How much of the song it touches, 0 to 1: the order they are told in.
    pub weight: f32,
    pub kind: &'static str,
    pub tracks: Vec<String>,
    /// Where it is worst, a run of places.
    pub at: Option<Range<usize>>,
    pub text: String,
    pub advice: Option<String>,
}

/// Everything a report says, worked out once.
pub(super) struct Account {
    pub left: Vec<Vec<Left>>,
    /// Of every track: when it attacks, and how that fares.
    pub attacks: Vec<Vec<(f64, Attack)>>,
    /// Of every track: when it plays and nothing sounds.
    pub silent: Vec<Vec<f64>>,
    /// Of every track: how far off its notes sound, cents.
    pub cents: Vec<Option<f32>>,
    pub findings: Vec<Finding>,
}

/// `lead over pads by 4`: how far one track should stand over another, dB.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wish {
    a: String,
    b: String,
    db: f32,
}

/// What it takes.
pub(super) struct Granted {
    /// How far `a` stands over `b` now, while both play, dB.
    pub now: f32,
    /// The one fader or the other: track, where it is, where it should be.
    pub either: [(String, f32, f32); 2],
    pub text: String,
}

impl Wish {
    pub fn read(text: &str) -> Result<Self, String> {
        let bad = || format!("'{text}': a wish is \"lead over pads by 4\" or \"pads under lead by 4\", in dB");
        let words: Vec<&str> = text.split_whitespace().collect();
        let (a, how, b, db) = match words.as_slice() {
            [a, how, b, "by", db] | [a, how, b, "by", db, "dB" | "db"] => (a, how, b, db),
            _ => return Err(bad()),
        };
        let db: f32 = db.trim_end_matches("dB").parse().ok().filter(|d: &f32| d.abs() <= 60.0).ok_or_else(bad)?;
        let (a, b) = match *how {
            "over" => (a, b),
            "under" => (b, a),
            _ => return Err(bad()),
        };
        Ok(Self { a: a.to_string(), b: b.to_string(), db })
    }
}

/// A fader value, short.
pub(super) fn fader(v: f32) -> String {
    let v = if v < 0.1 { (v * 1000.0).round() / 1000.0 } else { (v * 100.0).round() / 100.0 };
    format!("{v}")
}

impl Heard {
    pub fn account(&self) -> Account {
        let (left, attacks) = (self.left(), self.attacks());
        let silent = self.silent_notes();
        let readings: Vec<(usize, f32)> = self.tracks.iter().flat_map(|t| t.tuner.readings()).collect();
        let cents = self.tracks.iter().map(|t| {
            let mut own: Vec<f32> =
                readings.iter().filter(|(i, _)| self.notes[*i].channel == t.channel).map(|r| r.1).collect();
            own.sort_by(f32::total_cmp);
            own.get(own.len() / 2).copied()
        });
        let cents: Vec<Option<f32>> = cents.collect();
        let mut found = Vec::new();
        self.hidden_tracks(&left, &mut found);
        self.drowned_attacks(&attacks, &mut found);
        self.low_end(&mut found);
        self.mono(&left, &mut found);
        self.output_stage(&mut found);
        self.missing_notes(&silent, &mut found);
        self.stuck_notes(&mut found);
        self.out_of_tune(&cents, &mut found);
        self.clashes(&readings, &mut found);
        self.rubs(&mut found);
        self.the_end(&mut found);
        for w in &self.warnings {
            // (a cut tail is rarely heard, a held note is)
            let weight = if w.contains("held note at") { 0.2 } else { 0.01 };
            found.push(Finding {
                weight,
                kind: "voices",
                tracks: Vec::new(),
                at: None,
                text: format!("{w}."),
                advice: None,
            });
        }
        // A track that is hidden loses its attacks too: told once
        let hidden: Vec<String> = found.iter().filter(|f| f.kind == "hidden").map(|f| f.tracks[0].clone()).collect();
        for f in found.iter_mut().filter(|f| f.kind == "attacks" && hidden.contains(&f.tracks[0])) {
            f.weight *= 0.2;
        }
        found.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        Account { left, attacks, silent, cents, findings: found }
    }

    /// The line that turns a track up by `db`.
    fn turn(&self, t: &Track, db: f32) -> String {
        let times = 10f32.powf(db / 20.0);
        match t.rides {
            true => format!("every value of {}.gain times {}", t.name, fader(times)),
            false => format!(
                "{} gain={} (now {}, {db:+.0} dB)",
                t.name,
                fader((t.fader * times).min(4.0)),
                fader(t.fader)
            ),
        }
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
            let eq = match at_hz {
                // (the bell goes no lower than 100 Hz)
                f if f < 150.0 => "eq_low=-4 eq_low_freq=150".to_string(),
                f => format!("eq_mid=-4 eq_mid_freq={:.0}", f.min(10_000.0)),
            };
            let louder = STEPS_DB.iter().find_map(|&up| {
                let share = self.share_at(t, worst, 10f32.powf(up / 10.0));
                (share >= HEARD_WELL).then(|| format!("{}: {:.0} % left", self.turn(&self.tracks[t], up), 100.0 * share))
            });
            out.push(Finding {
                weight: runs.iter().map(gone).sum::<f32>() / song,
                kind: "hidden",
                tracks: vec![name.clone(), by.clone()],
                at: Some(worst.clone()),
                text: format!(
                    "{name} is hidden in {}: {:.0} % of its loudness is left. {by} covers it most, around {}.",
                    self.say(worst, runs.len()),
                    100.0 * heard,
                    hz(at_hz),
                ),
                advice: Some(match louder {
                    Some(louder) => format!("{louder}. Or {by} with {eq}"),
                    None => format!("another octave for {name}, or {by} with {eq}: 12 dB more would not free it"),
                }),
            });
        }
    }

    /// How every attack of every track fares.
    fn attacks(&self) -> Vec<Vec<(f64, Attack)>> {
        let near: Vec<&attack::Near> = self.tracks.iter().map(|t| &t.near).collect();
        let gain = attack::gain(&self.near, self.loudness());
        (0..self.tracks.len())
            .map(|t| {
                self.starts(t)
                    .filter_map(|at| Some((at, attack::judge(&near, t, at, 1.0, &self.near, &gain)?)))
                    .collect()
            })
            .collect()
    }

    /// When track `t` starts something.
    fn starts(&self, t: usize) -> impl Iterator<Item = f64> + '_ {
        let channel = self.tracks[t].channel;
        self.onsets.iter().filter(move |o| o.0 == channel).map(|o| o.1)
    }

    fn drowned_attacks(&self, attacks: &[Vec<(f64, Attack)>], out: &mut Vec<Finding>) {
        let song: usize = attacks.iter().map(Vec::len).sum();
        let near: Vec<&attack::Near> = self.tracks.iter().map(|t| &t.near).collect();
        let gain = attack::gain(&self.near, self.loudness());
        for (t, own) in attacks.iter().enumerate() {
            let lost: Vec<&(f64, Attack)> = own.iter().filter(|a| !a.1.heard).collect();
            if lost.len() < 3 || lost.len() * 5 < own.len() {
                continue;
            }
            let mut per_place = vec![(0usize, 0usize); self.places.len()];
            for (at, a) in own {
                let p = &mut per_place[self.place(*at)];
                *p = (p.0 + !a.heard as usize, p.1 + 1);
            }
            let flags: Vec<bool> = per_place.iter().map(|(lost, all)| lost * 2 >= *all && *lost > 0).collect();
            let count = |r: &Range<usize>| per_place[r.clone()].iter().map(|p| p.0).sum::<usize>();
            let runs = runs(&flags);
            let single = (0..per_place.len()).max_by_key(|&p| per_place[p].0).map(|p| p..p + 1);
            let Some(worst) = runs.iter().max_by_key(|r| count(r)).cloned().or(single) else { continue };
            let most = |votes: Vec<usize>| {
                votes.iter().copied().max_by_key(|v| votes.iter().filter(|w| *w == v).count()).unwrap_or(0)
            };
            let by = most(lost.iter().map(|a| a.1.by).collect());
            let band = most(lost.iter().filter(|a| a.1.by == by).map(|a| a.1.band).collect());
            // (sixty of them are enough to try a fader on)
            let tried: Vec<f64> = lost.iter().step_by(lost.len().div_ceil(60)).map(|a| a.0).collect();
            let enough = STEPS_DB.iter().find(|&&up| {
                let boost = 10f32.powf(up / 10.0);
                let heard = |at: &&f64| {
                    attack::judge(&near, t, **at, boost, &self.near, &gain).is_some_and(|a| a.heard)
                };
                tried.iter().filter(heard).count() * 3 >= tried.len() * 2
            });
            let (name, by) = (&self.tracks[t].name, &self.tracks[by].name);
            out.push(Finding {
                weight: 0.5 * lost.len() as f32 / song.max(1) as f32,
                kind: "attacks",
                tracks: vec![name.clone(), by.clone()],
                at: Some(worst.clone()),
                text: format!(
                    "{} of {} attacks of {name} are lost, most in {}: {by} covers them, around {}.",
                    lost.len(),
                    own.len(),
                    self.say(&worst, runs.len()),
                    hz(self.near.centre[band]),
                ),
                advice: Some(match enough {
                    Some(&up) => format!("{} brings most of them out", self.turn(&self.tracks[t], up)),
                    None => format!("{name} at another moment or in another octave: 12 dB more would not do"),
                }),
            });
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
                out.push(Finding {
                    weight: 0.5 * runs.iter().map(|r| r.len()).sum::<usize>() as f32 / flags.len() as f32,
                    kind: "low end",
                    tracks: vec![a.name.clone(), b.name.clone()],
                    at: Some(longest.clone()),
                    text: format!(
                        "{} and {} are about equally strong around {} at the same time in {}.",
                        a.name,
                        b.name,
                        hz(self.bank.centre[band]),
                        self.say(longest, runs.len()),
                    ),
                    advice: Some(advice),
                });
            }
        }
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
            out.push(Finding {
                weight: touched / song,
                kind: "mono",
                tracks: vec![t.name.clone()],
                at: Some(worst.clone()),
                text: format!(
                    "On one loudspeaker {} loses {:.0} dB in {}: its two sides cancel.",
                    t.name,
                    -loss(worst.clone()),
                    self.say(worst, runs.len()),
                ),
                advice: Some(format!("{} with stereo=0.5", t.name)),
            });
        }
        let loss = self.low_mono_loss();
        if loss < LOW_MONO_LOSS_DB {
            let side = |t: &&Track| {
                let low = |s: &[Spectrum]| s.iter().flat_map(|p| &p[..LOW_BANDS]).sum::<f32>();
                low(&t.ear.power) - low(&t.ear.mono)
            };
            let widest = self.tracks.iter().max_by(|a, b| side(a).total_cmp(&side(b)));
            out.push(Finding {
                weight: 0.2,
                kind: "low end in mono",
                tracks: widest.iter().map(|t| t.name.clone()).collect(),
                at: None,
                text: format!("The low end (under 160 Hz) loses {:.0} dB on one loudspeaker.", -loss),
                advice: widest.map(|t| format!("{} with a smaller stereo=: it is widest there", t.name)),
            });
        }
    }

    fn output_stage(&self, out: &mut Vec<Finding>) {
        let taken = &self.mix.taken;
        let of = |p: usize| taken[self.frames(p..p + 1)].iter().fold(0.0f32, |m, s| m.max(*s));
        let places: Vec<f32> = (0..self.places.len()).map(of).collect();
        let Some(worst) = (0..places.len()).max_by(|&a, &b| places[a].total_cmp(&places[b])) else {
            return;
        };
        let (most, at) = (places[worst], worst..worst + 1);
        let finding = |weight: f32, text: String, advice: String| Finding {
            weight,
            kind: "peaks",
            tracks: Vec::new(),
            at: Some(at.clone()),
            text,
            advice: Some(advice),
        };
        match self.mix.stage {
            Stage::Tanh => {
                let many = places.iter().filter(|s| **s > SHAVED_DB).count();
                if many > 0 {
                    out.push(finding(
                        (most / 6.0).min(1.0) * many as f32 / places.len() as f32,
                        format!(
                            "The mix is too hot for the output stage: it rounds {most:.1} dB off the highest peak ({}), \
                             and more than {SHAVED_DB:.0} dB in {many} of {} stretches this long.",
                            self.span(&at),
                            places.len(),
                        ),
                        match self.mix_gain {
                            (_, true) => "mix.gain 3 dB lower there".into(),
                            (g, false) => format!("bus mix gain={}", fader(0.7 * g)),
                        },
                    ));
                }
            }
            Stage::Limiter => {
                let share = taken.iter().filter(|s| **s > LIMITED_DB).count() as f32 / taken.len().max(1) as f32;
                if share > LIMITED_SHARE {
                    out.push(finding(
                        (most / 12.0).min(1.0) * share,
                        format!(
                            "The limiter works hard: it takes up to {most:.1} dB off ({}), and more than {LIMITED_DB:.0} dB \
                             for {:.0} % of the song.",
                            self.span(&at),
                            100.0 * share,
                        ),
                        "a limit= nearer 0, or the loudest attacks lower".into(),
                    ));
                }
            }
            Stage::Other => {}
        }
    }

    /// When each track starts a note and nothing sounds.
    fn silent_notes(&self) -> Vec<Vec<f64>> {
        let of = |t: usize| -> Vec<f64> {
            let ear = &self.tracks[t].ear;
            let floor = ear.level(&self.bank, ear.whole()) * 10f32.powf(SILENT_DB / 10.0);
            if floor <= 0.0 {
                return Vec::new();
            }
            let channel = self.tracks[t].channel;
            let sounds = |at: &f64| {
                let ends = |n: &&Note| n.channel == channel && (n.start - at).abs() < 0.015;
                let end = self.notes.iter().filter(ends).map(|n| n.end).fold(at + 0.25, f64::max);
                let frames = self.between(&(at - 0.02..end.min(at + 1.5)));
                ear.power[frames].iter().any(|p| self.bank.weigh(p) > floor)
            };
            self.starts(t).filter(|at| !sounds(at)).collect()
        };
        (0..self.tracks.len()).map(of).collect()
    }

    fn missing_notes(&self, silent: &[Vec<f64>], out: &mut Vec<Finding>) {
        for (t, silent) in silent.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let (name, all) = (&self.tracks[t].name, self.starts(t).count());
            let first = self.place(silent[0]);
            out.push(Finding {
                weight: 0.1 + 0.4 * silent.len() as f32 / all.max(1) as f32,
                kind: "silent notes",
                tracks: vec![name.clone()],
                at: Some(first..first + 1),
                text: match silent.len() {
                    1 => format!("A note of {name} makes no sound, at {}.", self.moment(silent[0])),
                    n => format!("{n} of {all} notes of {name} make no sound, the first at {}.", self.moment(silent[0])),
                },
                advice: Some(format!("look at {name}'s fader, gates and ducks there, and at its range")),
            });
        }
    }

    /// A track that sounds on, no softer, long after its last note.
    fn stuck_notes(&self, out: &mut Vec<Finding>) {
        let end = self.dry.power.len() as f64 * HOP as f64 / RATE as f64;
        for t in &self.tracks {
            // (a recording plays on by itself, a voice box breathes)
            if crate::sampler::slot_for_channel(t.channel).is_some() || t.channel == crate::vox::VOX_CHANNEL {
                continue;
            }
            let level = db(t.ear.level(&self.bank, t.ear.whole()));
            let mut until = f64::NEG_INFINITY;
            let mut own: Vec<&Note> = self.notes.iter().filter(|n| n.channel == t.channel).collect();
            own.sort_by(|a, b| a.start.total_cmp(&b.start));
            let starts = own.iter().map(|n| (n.start, if n.held { n.end } else { n.start + 0.5 }));
            for (start, ends) in starts.chain([(end, end)]) {
                if until.is_finite() && start - until > 4.0 {
                    let at = |a: f64| {
                        let frames = self.between(&(a..a + 1.0));
                        let n = frames.len().max(1) as f32;
                        db(t.ear.power[frames].iter().map(|p| self.bank.weigh(p)).sum::<f32>() / n)
                    };
                    let (first, last) = (at(until + 1.0), at(start - 1.1));
                    if last > level - 20.0 && last > first - 3.0 {
                        let from = self.place(until);
                        out.push(Finding {
                            weight: 0.5,
                            kind: "stuck note",
                            tracks: vec![t.name.clone()],
                            at: Some(from..self.place(start - 0.1) + 1),
                            text: format!(
                                "{} sounds on for {:.0} s after its last note at {} without getting softer: a stuck note?",
                                t.name,
                                start - until,
                                self.moment(until),
                            ),
                            advice: Some(format!("a shorter release on {}, or a note-off that is missing", t.name)),
                        });
                        break;
                    }
                }
                until = until.max(ends);
            }
        }
    }

    fn out_of_tune(&self, cents: &[Option<f32>], out: &mut Vec<Finding>) {
        for (t, cents) in self.tracks.iter().zip(cents) {
            let Some(c) = cents.filter(|c| c.abs() > OFF_CENTS) else { continue };
            out.push(Finding {
                weight: 0.1 + (c.abs() / 200.0).min(0.3),
                kind: "out of tune",
                tracks: vec![t.name.clone()],
                at: None,
                text: format!(
                    "{} sounds {:.0} cents {} than it is written, in the middle of its notes.",
                    t.name,
                    c.abs(),
                    if c > 0.0 { "higher" } else { "lower" },
                ),
                advice: None,
            });
        }
    }

    /// Pairs of tracks whose notes are the same or octaves apart on paper and
    /// not in sound.
    fn clashes(&self, readings: &[(usize, f32)], out: &mut Vec<Finding>) {
        let mut read: Vec<(&Note, f32, f32)> = readings
            .iter()
            .filter_map(|&(i, c)| Some((&self.notes[i], self.notes[i].pitch?, c)))
            .collect();
        read.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
        let index = |n: &Note| self.tracks.iter().position(|t| t.channel == n.channel).unwrap_or(0);
        // [pair]: seconds together, seconds apart, and the worst
        type Pair = (f64, f64, f32, usize, usize);
        let mut pairs: std::collections::BTreeMap<(usize, usize), Pair> = Default::default();
        for (i, (a, pa, ca)) in read.iter().enumerate() {
            for (j, (b, pb, cb)) in read.iter().enumerate().skip(i + 1) {
                if b.start >= a.end {
                    break;
                }
                let (keys, apart) = ((pa - pb).round(), 100.0 * (pa - pb) + ca - cb);
                let together = a.end.min(b.end) - b.start;
                if a.channel == b.channel || keys % 12.0 != 0.0 || together < 0.3 {
                    continue;
                }
                let apart = apart - 100.0 * keys;
                let (x, y) = (index(a), index(b));
                let (pair, i, j) = if x < y { ((x, y), i, j) } else { ((y, x), j, i) };
                let p = pairs.entry(pair).or_insert((0.0, 0.0, 0.0, i, j));
                p.0 += together;
                if apart.abs() > CLASH_CENTS {
                    p.1 += together;
                    if apart.abs() > p.2 {
                        (p.2, p.3, p.4) = (apart.abs(), i, j);
                    }
                }
            }
        }
        for ((x, y), (together, apart, most, i, j)) in pairs {
            if apart < 1.0 || apart < 0.2 * together {
                continue;
            }
            let ((a, pa, ca), (b, pb, cb)) = (read[i], read[j]);
            let (off, c) = if ca.abs() > cb.abs() { (x, ca) } else { (y, cb) };
            let high = pitch::hz(pa.max(pb));
            let at = self.place(a.start.max(b.start));
            out.push(Finding {
                weight: 0.1 + 0.3 * (apart / together) as f32,
                kind: "tuning",
                tracks: vec![self.tracks[x].name.clone(), self.tracks[y].name.clone()],
                at: Some(at..at + 1),
                text: format!(
                    "{} {} and {} {} are {most:.0} cents out at {}, which beats {:.1} times a second; \
                     so are {:.0} % of the notes they share.",
                    self.tracks[x].name,
                    name(pa),
                    self.tracks[y].name,
                    name(pb),
                    self.moment(a.start.max(b.start)),
                    high * ((most / 1200.0).exp2() - 1.0),
                    100.0 * apart / together,
                ),
                advice: Some(format!("{} is the one off its written pitch, by {c:+.0} cents", self.tracks[off].name)),
            });
        }
    }

    /// Two tracks a semitone apart (or a ninth of that kind) for a second or
    /// more: often meant, sometimes a wrong note.
    fn rubs(&self, out: &mut Vec<Finding>) {
        let mut found: Vec<(f64, &Note, &Note)> = Vec::new();
        for (i, a) in self.notes.iter().enumerate() {
            for b in self.notes[i + 1..].iter().take_while(|b| b.start < a.end) {
                let (Some(p), Some(q), true) = (a.pitch, b.pitch, a.channel != b.channel) else { continue };
                // (a string that rings on has died away soon enough)
                let ends = |n: &Note| if n.held { n.end } else { n.end.min(n.start + 1.5) };
                let long = ends(a).min(ends(b)) - b.start.max(0.0);
                if matches!((p - q).abs().round() as i32, 1 | 13) && long >= 1.0 {
                    found.push((long, a, b));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let track = |n: &Note| self.tracks.iter().find(|t| t.channel == n.channel);
        let Some(&(long, a, b)) = found.first() else { return };
        let (Some(x), Some(y)) = (track(a), track(b)) else { return };
        let more = match found.len() {
            1 => String::new(),
            n => format!(" ({} more like it)", n - 1),
        };
        let at = self.place(b.start);
        out.push(Finding {
            weight: 0.02,
            kind: "semitone",
            tracks: vec![x.name.clone(), y.name.clone()],
            at: Some(at..at + 1),
            text: format!(
                "{} {} rubs against {} {} for {long:.1} s from {}{more}: meant?",
                x.name,
                name(a.pitch.unwrap_or(0.0)),
                y.name,
                name(b.pitch.unwrap_or(0.0)),
                self.moment(b.start.max(0.0)),
            ),
            advice: None,
        });
    }

    fn the_end(&self, out: &mut Vec<Finding>) {
        let under = self.mix.ending() - self.mix.meter.levels(1.0).2;
        if self.ends && under > CUT_OFF_DB {
            out.push(Finding {
                weight: 0.25,
                kind: "ending",
                tracks: Vec::new(),
                at: None,
                text: format!("The song stops while it still sounds, only {:.0} dB under its loudness.", -under),
                advice: Some("a longer `tail`".into()),
            });
        }
    }

    /// The faders that grant a wish.
    pub fn grant(&self, wish: &Wish) -> Result<Granted, String> {
        let find = |n: &str| {
            self.tracks.iter().find(|t| t.name == n).ok_or_else(|| {
                let known: Vec<&str> = self.tracks.iter().map(|t| t.name.as_str()).collect();
                format!("--balance: no track named '{n}' (tracks: {})", known.join(" "))
            })
        };
        let (a, b) = (find(&wish.a)?, find(&wish.b)?);
        let weigh = |t: &Track| -> Vec<f32> { t.ear.power.iter().map(|p| self.bank.weigh(p)).collect() };
        let plays = |t: &Track| 0.1 * t.ear.level(&self.bank, t.ear.whole());
        let (pa, pb, la, lb) = (weigh(a), weigh(b), plays(a), plays(b));
        if la <= 0.0 || lb <= 0.0 {
            return Err(format!("--balance: {} is silent", if la <= 0.0 { &a.name } else { &b.name }));
        }
        let (mut sum, mut n) = ((0.0, 0.0), 0);
        for (x, y) in pa.iter().zip(&pb).filter(|(x, y)| **x > la && **y > lb) {
            (sum, n) = ((sum.0 + x, sum.1 + y), n + 1);
        }
        let together = n >= 10;
        let now = if together { db(sum.0 / sum.1) } else { db(la / lb) };
        let need = wish.db - now;
        let moved = |t: &Track, by: f32| (t.name.clone(), t.fader, t.fader * 10f32.powf(by / 20.0));
        Ok(Granted {
            text: format!(
                "{} is {now:+.1} dB over {}{}. For {:+.1}: {}, or {}",
                a.name,
                b.name,
                if together { " while both play" } else { " (they never play together)" },
                wish.db,
                self.turn(a, need),
                self.turn(b, -need),
            ),
            now,
            either: [moved(a, need), moved(b, -need)],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_is_read_both_ways() {
        let wish = |a: &str, b: &str, db: f32| Ok(Wish { a: a.into(), b: b.into(), db });
        assert_eq!(Wish::read("lead over pads by 4"), wish("lead", "pads", 4.0));
        assert_eq!(Wish::read("pads under lead by 2.5 dB"), wish("lead", "pads", 2.5));
        assert!(Wish::read("lead louder").is_err() && Wish::read("a over b by loud").is_err());
        assert_eq!([fader(1.2345), fader(0.05432), fader(2.0)], ["1.23", "0.054", "2"]);
    }
}

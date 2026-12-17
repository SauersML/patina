// What is worth a sentence, how much it matters, and what to try.

use super::attack::{self, Attack};
use super::score::name;
use super::*;
use crate::physical::instrument_for_channel;
use crate::sampler::slot_for_channel;

/// What is told first: how bad a kind of finding is, times the share of the
/// song it holds in (0 to 1). What is broken, whatever the taste, comes before
/// all of that. These are guesses, not measurements.
const BROKEN: f32 = 1.0;
const HIDDEN: f32 = 0.8;
const TOO_HOT: f32 = 0.6;
const LOW_END: f32 = 0.5;
const ATTACKS: f32 = 0.4;
const MONO: f32 = 0.4;
const TUNING: f32 = 0.3;

/// Less than this in mono, more than this off a peak.
const MONO_LOSS_DB: f32 = -6.0;
const LOW_MONO_LOSS_DB: f32 = -2.0;
const SHAVED_DB: f32 = 1.0;
/// That much is told when it is so for this share of the places and in this
/// many, or when one peak loses SHAVED_ONCE_DB. The limits come from the numbers
/// of 71 songs in the repo, of which 6 are told; nobody has checked them by ear.
/// (A steady sine with such a peak gets 3 % of distortion at 1 dB, 6 % at 2.)
const SHAVED_SHARE: f32 = 0.25;
const SHAVED_PLACES: usize = 3;
const SHAVED_ONCE_DB: f32 = 2.0;
/// Heard well enough: what a suggestion has to reach, and the share of the
/// lost attacks it has to bring out.
const HEARD_WELL: f32 = 0.3;
const MOST: f32 = 0.66;
/// How far a suggested fader goes up, dB, and the end of its way. (What needs
/// more needs something else.)
const STEPS_DB: [f32; 6] = [2.0, 3.0, 4.0, 6.0, 8.0, 10.0];
const FADER_TOP: f32 = 4.0;
/// Two that fight in the low end for less of the song than this may; one of
/// them is told to have so much less there.
const LOW_END_SHARE: f32 = 0.1;
const LESS_LOW_DB: f32 = 6.0;
/// A kick that covers more of a bass's attacks than this is told, if they are
/// that many. A bass has most of its loudness below BASS_HZ.
const UNDER_THE_KICK: f32 = 0.4;
const UNDER_THE_KICK_LEAST: usize = 5;
const BASS_HZ: f32 = 200.0;
/// A narrower `stereo=` than this is no cure: the two sides are opposite.
const NARROWEST: f32 = 0.195;
/// A note this far under its track's level makes no sound. (A ghost note on a
/// hat is easily 50 dB under a drum track with its kick.)
const SILENT_DB: f32 = -70.0;
/// Two notes an octave or nothing apart that differ by this much beat, on two
/// instruments and with a synth, whose own oscillators are often 14 cents
/// apart; a track this far off its written pitch is out of tune.
const CLASH_CENTS: f32 = 12.0;
const SYNTH_CLASH_CENTS: f32 = 20.0;
const OFF_CENTS: f32 = 15.0;
/// A song that stops while it is this near its own loudness is cut off.
const CUT_OFF_DB: f32 = -40.0;

#[derive(Debug)]
pub(super) struct Finding {
    /// The order they are told in.
    pub weight: f32,
    pub kind: &'static str,
    pub tracks: Vec<String>,
    /// Where it is worst, a run of places.
    pub at: Option<Range<usize>>,
    pub text: String,
    pub advice: Option<Advice>,
}

/// What to do about it.
#[derive(Debug)]
pub(super) enum Advice {
    /// A line to paste, or where to look.
    Try(String),
    /// What was tried and is not enough.
    Tried(String),
}

impl From<String> for Advice {
    fn from(text: String) -> Self {
        Self::Try(text)
    }
}

/// Faders up by `db`, and how that turned out.
struct Raised {
    db: f32,
    /// How much is heard then, 0 to 1, and whether that will do.
    heard: f32,
    enough: bool,
    /// Another track that is hidden then, and where, in words.
    hides: Option<String>,
}

/// Where a track is hidden, for two places or more.
fn hidden_in(places: &[Left]) -> Vec<Range<usize>> {
    let most = places.iter().map(|l| l.alone).fold(0.0, f32::max);
    let flags: Vec<bool> = places.iter().map(|l| l.alone > 0.1 * most && l.left < HEARD_LEAST * l.alone).collect();
    runs(&flags)
}

/// A track that others hide, and where.
struct Hidden {
    track: usize,
    runs: Vec<Range<usize>>,
    worst: Range<usize>,
    left: f32,
    by: usize,
    at_hz: f32,
}

impl Hidden {
    fn places(&self) -> usize {
        self.runs.iter().map(|r| r.len()).sum()
    }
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
    /// The one fader or the other, if it goes that far: track, where it is,
    /// where it should be.
    pub either: Vec<(String, f32, f32)>,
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

/// Two tracks on one key that beat, `off` further from it than `with`.
struct Clash {
    off: usize,
    with: usize,
    cents: f32,
    notes: String,
    at: f64,
    beats: f32,
}

/// `a, b and c`.
fn and(all: impl Iterator<Item = String>) -> String {
    let mut all: Vec<String> = all.collect();
    let last = all.pop().unwrap_or_default();
    match all.is_empty() {
        true => last,
        false => format!("{} and {last}", all.join(", ")),
    }
}

/// The gain that makes a tanh that rounds `db` off a peak round 1 dB off it.
fn cooler(db: f32) -> f32 {
    // (what goes in, for so much to go missing)
    let into = |db: f32| {
        let (mut lo, mut hi) = (0.0f32, 20.0f32);
        for _ in 0..40 {
            let x = 0.5 * (lo + hi);
            *(if 20.0 * (x / x.tanh()).log10() < db { &mut lo } else { &mut hi }) = x;
        }
        hi
    };
    (into(SHAVED_DB) / into(db)).min(1.0)
}

/// Track `t` can be turned up by `db`, wherever its fader is in the song.
fn has_room(t: &Track, db: f32) -> bool {
    t.top * 10f32.powf(db / 20.0) <= FADER_TOP
}

/// A fader value, short.
pub(super) fn fader(v: f32) -> String {
    let v = if v < 0.1 { (v * 1000.0).round() / 1000.0 } else { (v * 100.0).round() / 100.0 };
    format!("{v}")
}

impl Heard {
    pub fn account(&self) -> Account {
        let (left, attacks) = (self.left(NOTHING), self.attacks());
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
        let hidden = self.hidden_tracks(&left);
        self.masking(&left, &hidden, &mut found);
        self.drowned_attacks(&left, &attacks, &hidden, &mut found);
        self.low_end(&hidden, &mut found);
        self.under_the_kick(&attacks, &hidden, &mut found);
        self.mono(&left, &mut found);
        self.output_stage(&mut found);
        self.missing_notes(&silent, &mut found);
        self.stuck_notes(&mut found);
        self.tuning(&cents, &readings, &left, &mut found);
        self.rubs(&mut found);
        self.the_end(&mut found);
        for w in &self.warnings {
            // (a cut tail is rarely heard, a held note is)
            let weight = if w.contains("held note at") { BROKEN } else { 0.01 };
            found.push(Finding {
                weight,
                kind: "voices",
                tracks: Vec::new(),
                at: None,
                text: format!("{w}."),
                advice: None,
            });
        }
        found.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        Account { left, attacks, silent, cents, findings: found }
    }

    /// The line that turns a track up by `db`.
    fn turn(&self, t: &Track, db: f32) -> String {
        let times = 10f32.powf(db / 20.0);
        match t.rides {
            true => format!("every value of {}.gain times {}", t.name, fader(times)),
            false => {
                let (then, now) = (fader(t.fader * times), fader(t.fader));
                format!("{} gain={then} (now {now}, {:+.0} dB)", t.name, tidy(db, 1.0))
            }
        }
    }

    /// The lines that turn all of these up.
    fn turn_all(&self, who: &[usize], db: f32) -> String {
        and(who.iter().map(|t| self.turn(&self.tracks[*t], db)))
    }

    /// Track `t` with less low end: its EQ's low shelf, from where the song has
    /// it, if it uses it.
    fn less_low_end(&self, t: usize) -> String {
        let Track { name, eq_low, .. } = &self.tracks[t];
        match *eq_low {
            None => format!("{name} with eq_low={} eq_low_freq=150", -LESS_LOW_DB),
            Some((now, false)) if now - LESS_LOW_DB >= Param::EqLow.range().0 => {
                // (divided, not times 0.01: that would leave a tail of digits)
                let to = ((now - LESS_LOW_DB) * 100.0).round() / 100.0 + 0.0;
                format!("{name} with eq_low={to} (now {now})")
            }
            // an automation moves it, or the knob ends
            _ => format!("a lower eq_low on {name}"),
        }
    }

    /// The smallest step up that brings the tracks `under` out and hides nobody
    /// else; if there is none, the one that does most. None: there is no room
    /// above their faders. `heard` says how much a change brings out, and
    /// whether that will do.
    fn way_up(
        &self,
        left: &[Vec<Left>],
        under: &[usize],
        heard: impl Fn(Turned) -> (f32, bool),
    ) -> Option<Raised> {
        let room = |db: &f32| under.iter().all(|t| has_room(&self.tracks[*t], *db));
        let mut most: Option<Raised> = None;
        for db in STEPS_DB.into_iter().filter(room) {
            let up = (under, 10f32.powf(db / 10.0));
            let (heard, enough) = heard(up);
            if enough {
                // (further up is only more of it)
                let hides = self.hides(left, up);
                return Some(Raised { db, heard, enough: hides.is_none(), hides });
            }
            if !most.as_ref().is_some_and(|m| m.heard >= heard) {
                most = Some(Raised { db, heard, enough, hides: None });
            }
        }
        most
    }

    /// Another track that is hidden then, anywhere in the song, for two places
    /// where it is not now: a fader is turned for the whole song.
    fn hides(&self, left: &[Vec<Left>], turned: Turned) -> Option<String> {
        let then = self.left(turned);
        (0..self.tracks.len()).filter(|t| !turned.0.contains(t)).find_map(|t| {
            let now = hidden_in(&left[t]);
            let new = |r: &Range<usize>| r.clone().filter(|p| !now.iter().any(|n| n.contains(p))).count();
            let most = hidden_in(&then[t]).into_iter().max_by_key(new)?;
            let longer = if new(&most) < most.len() { " for longer," } else { "" };
            (new(&most) >= self.places.len().min(2))
                .then(|| format!("{} is hidden{longer} in {}", self.tracks[t].name, self.say(&most, 1)))
        })
    }

    /// One of these may sound because of `by`, an exciter or a route: nobody
    /// knows what is left of it where `by` rests.
    fn drives(&self, by: usize, them: &[usize]) -> bool {
        self.tracks[by].feeds && them.iter().any(|t| self.tracks[*t].fed)
    }

    /// The last word when turning the tracks `who` up is not enough: the most
    /// that it does, and what is heard of them where `by` rests, and whether
    /// that is enough. (What another octave does is not worked out. A drum has
    /// none to go to, and three tracks at once nobody moves.)
    fn nothing_helps(
        &self,
        up: Option<&Raised>,
        brings: &str,
        who: &[usize],
        by: usize,
        rest: Option<(bool, String)>,
    ) -> Advice {
        let them = match who {
            [one] => self.tracks[*one].name.as_str(),
            _ => "them",
        };
        let has_octaves = |t: &usize| {
            let channel = self.tracks[*t].channel;
            kit_for_channel(channel).is_none() && slot_for_channel(channel).is_none()
        };
        let octave = who.len() < 3 && who.iter().all(has_octaves);
        let up = match up {
            None => format!("There is no room to turn {them} up."),
            Some(Raised { db, hides: Some(hides), .. }) => {
                format!("Turning {them} up {db} dB would do, but then {hides}.")
            }
            Some(up) if up.heard < 0.01 => format!("Turning {them} up does not help."),
            Some(up) => format!("Turning {them} up is not enough: {} dB bring out {brings}.", up.db),
        };
        let by = &self.tracks[by].name;
        Advice::Tried(match rest {
            Some((true, heard)) => {
                let or = if octave { format!(", or try {them} in another octave") } else { String::new() };
                format!("{up} Let {by} rest there (then {heard}){or}.")
            }
            rest => {
                let without = rest.map_or(String::new(), |(_, heard)| {
                    let only = if heard.starts_with("none") { "" } else { "only " };
                    format!(" Even without {by} {only}{heard}.")
                });
                let last = match who.len() {
                    _ if octave => format!(" Try {them} in another octave."),
                    3.. => " Too much plays there at once.".to_string(),
                    _ => String::new(),
                };
                format!("{up}{without}{last}")
            }
        })
    }

    /// The tracks that others hide for two places or more.
    fn hidden_tracks(&self, left: &[Vec<Left>]) -> Vec<Hidden> {
        let mut out = Vec::new();
        for (track, places) in left.iter().enumerate() {
            let runs = hidden_in(places);
            let gone = |r: &Range<usize>| places[r.clone()].iter().map(|l| l.alone - l.left).sum::<f32>();
            let Some(worst) = runs.iter().max_by(|a, b| gone(a).total_cmp(&gone(b))).cloned() else {
                continue;
            };
            let (by, at_hz) = self.who_hides(track, worst.clone());
            let left = self.share_if(track, &worst, NOTHING);
            out.push(Hidden { track, runs, worst, left, by, at_hz });
        }
        out
    }

    /// Track `t` ducks under `by`: that it goes under there is meant.
    fn makes_way(&self, t: usize, by: usize) -> bool {
        self.tracks[t].makes_way_for.contains(&self.tracks[by].channel)
    }

    /// Who hides whom: a track that hides several is told once, and what makes
    /// way for it is a question.
    fn masking(&self, left: &[Vec<Left>], hidden: &[Hidden], out: &mut Vec<Finding>) {
        for by in 0..self.tracks.len() {
            let mut under: Vec<&Hidden> = hidden.iter().filter(|h| h.by == by).collect();
            under.sort_by(|a, b| b.places().cmp(&a.places()));
            let (meant, under): (Vec<&Hidden>, Vec<&Hidden>) =
                under.into_iter().partition(|h| self.makes_way(h.track, by));
            let all = self.places.len().max(1) as f32;
            let share = under.iter().map(|h| h.places() as f32 * (1.0 - h.left)).sum::<f32>() / all;
            let name = |t: usize| self.tracks[t].name.clone();
            let each = |them: &[&Hidden]| {
                and(them.iter().map(|h| {
                    let at = self.say(&h.worst, h.runs.len());
                    format!("{} ({:.0} % gets through in {at})", name(h.track), 100.0 * h.left)
                }))
            };
            if let Some(first) = meant.first() {
                let (ducks, is) = if meant.len() > 1 { ("duck", "are") } else { ("ducks", "is") };
                let tracks: Vec<usize> = meant.iter().map(|h| h.track).collect();
                // (others may hide them as well: then the duck is not why)
                let without = meant.iter().map(|h| 100.0 * self.share_if(h.track, &h.worst, (&[by], 0.0)));
                let (least, most) = without.fold((f32::MAX, 0.0f32), |(a, b), s| (a.min(s), b.max(s)));
                let share = match (format!("{least:.0}"), format!("{most:.0}")) {
                    (a, b) if a == b => a,
                    (a, b) => format!("{a} to {b}"),
                };
                let without = match self.drives(by, &tracks) {
                    true => String::new(),
                    false => format!(" Without {} {share} % would get through.", name(by)),
                };
                out.push(Finding {
                    weight: 0.0,
                    kind: "makes way",
                    tracks: meant.iter().map(|h| name(h.track)).chain([name(by)]).collect(),
                    at: Some(first.worst.clone()),
                    text: format!("{} {ducks} under {} and {is} hidden there: meant?{without}", each(&meant), name(by)),
                    advice: None,
                });
            }
            let text = match under.as_slice() {
                [] => continue,
                [h] => format!(
                    "{} is hidden in {}: {:.0} % of it gets through. {} covers it most, around {}.",
                    name(h.track),
                    self.say(&h.worst, h.runs.len()),
                    100.0 * h.left,
                    name(by),
                    band(h.at_hz, 1.0),
                ),
                many => format!("{} covers {}.", name(by), each(many)),
            };
            out.push(Finding {
                weight: HIDDEN * share.min(1.0),
                kind: "hidden",
                tracks: under.iter().map(|h| name(h.track)).chain([name(by)]).collect(),
                at: Some(under[0].worst.clone()),
                text,
                advice: Some(self.free(left, by, &under)),
            });
        }
    }

    /// What brings these out from under `by`: enough is when each of them is
    /// heard, and at least half of them well.
    fn free(&self, left: &[Vec<Left>], by: usize, under: &[&Hidden]) -> Advice {
        let tracks: Vec<usize> = under.iter().map(|h| h.track).collect();
        let shares = |turned: Turned| -> Vec<f32> {
            under.iter().map(|h| self.share_if(h.track, &h.worst, turned)).collect()
        };
        let judge = |shares: &[f32]| {
            let least = shares.iter().copied().fold(1.0, f32::min);
            let well = shares.iter().filter(|s| **s >= HEARD_WELL).count();
            (least, least >= HEARD_LEAST && 2 * well >= shares.len())
        };
        let each = |shares: &[f32]| {
            let one = |(h, s): (&&Hidden, &f32)| format!("{:.0} % of {}", 100.0 * s, self.tracks[h.track].name);
            and(under.iter().zip(shares).map(one))
        };
        let up = self.way_up(left, &tracks, |turned| judge(&shares(turned)));
        let brings = up.as_ref().map_or(String::new(), |up| each(&shares((&tracks, 10f32.powf(up.db / 10.0)))));
        if let Some(up) = up.as_ref().filter(|up| up.enough) {
            let lets = if tracks.len() > 1 { "let" } else { "lets" };
            return Advice::Try(format!("{} {lets} {brings} through", self.turn_all(&tracks, up.db)));
        }
        let gets = if tracks.len() > 1 { "get" } else { "gets" };
        let rest = (!self.drives(by, &tracks)).then(|| {
            let rest = shares((&[by], 0.0));
            (judge(&rest).1, format!("{} {gets} through", each(&rest)))
        });
        self.nothing_helps(up.as_ref(), &brings, &tracks, by, rest)
    }

    /// How every attack of every track fares.
    fn attacks(&self) -> Vec<Vec<(f64, Attack)>> {
        let near: Vec<&attack::Near> = self.tracks.iter().map(|t| &t.near).collect();
        let gain = attack::gain(&self.near, self.loudness());
        (0..self.tracks.len())
            .map(|t| {
                self.starts(t)
                    .filter_map(|at| Some((at, attack::judge(&near, t, at, NOTHING, &self.near, &gain)?)))
                    .collect()
            })
            .collect()
    }

    /// When track `t` starts something, its own fader being up.
    fn starts(&self, t: usize) -> impl Iterator<Item = f64> + '_ {
        let t = &self.tracks[t];
        let up = move |at: &f64| !t.down.iter().any(|r| r.contains(at));
        self.onsets.iter().filter(move |o| o.0 == t.channel).map(|o| o.1).filter(up)
    }

    fn drowned_attacks(
        &self,
        left: &[Vec<Left>],
        attacks: &[Vec<(f64, Attack)>],
        hidden: &[Hidden],
        out: &mut Vec<Finding>,
    ) {
        let near: Vec<&attack::Near> = self.tracks.iter().map(|t| &t.near).collect();
        let gain = attack::gain(&self.near, self.loudness());
        for (t, own) in attacks.iter().enumerate() {
            // Not those that start with a kick that covers them (under_the_kick),
            // nor those under what the track makes way for
            let told = |a: &(f64, Attack)| {
                self.goes_with_its_track(t, a, hidden) || self.starts_with_the_kick(a) || self.makes_way(t, a.1.by)
            };
            let lost: Vec<&(f64, Attack)> = own.iter().filter(|a| !a.1.heard && !told(a)).collect();
            if lost.len() < 3 || lost.len() * 5 < own.len() {
                continue;
            }
            let mut per_place = vec![(0usize, 0usize); self.places.len()];
            own.iter().for_each(|a| per_place[self.place(a.0)].1 += 1);
            lost.iter().for_each(|a| per_place[self.place(a.0)].0 += 1);
            let flags: Vec<bool> = per_place.iter().map(|(lost, all)| lost * 2 >= *all && *lost > 0).collect();
            let count = |r: &Range<usize>| per_place[r.clone()].iter().map(|p| p.0).sum::<usize>();
            let runs = runs(&flags);
            let single = (0..per_place.len()).max_by_key(|&p| per_place[p].0).map(|p| p..p + 1);
            let Some(worst) = runs.iter().max_by_key(|r| count(r)).cloned().or(single) else { continue };
            let most = |votes: Vec<usize>| {
                votes.iter().copied().max_by_key(|v| votes.iter().filter(|w| *w == v).count()).unwrap_or(0)
            };
            let by = most(lost.iter().map(|a| a.1.by).collect());
            let at_hz = self.near.centre[most(lost.iter().filter(|a| a.1.by == by).map(|a| a.1.band).collect())];
            let lost_at: Vec<f64> = lost.iter().map(|a| a.0).collect();
            let try_on = |lost_at: &[f64], turned: Turned| {
                // (sixty of them are enough)
                let some: Vec<f64> = lost_at.iter().copied().step_by(lost_at.len().div_ceil(60).max(1)).collect();
                let heard = |at: &&f64| attack::judge(&near, t, **at, turned, &self.near, &gain).is_some_and(|a| a.heard);
                let heard = some.iter().filter(heard).count() as f32 / some.len().max(1) as f32;
                (heard, heard >= MOST)
            };
            let up = self.way_up(left, &[t], |turned| try_on(&lost_at, turned));
            let name = &self.tracks[t].name;
            let weight = ATTACKS * flags.iter().filter(|f| **f).count() as f32 / flags.len() as f32;
            // (those that go under with their track or with a kick are not in it)
            let all_lost = own.iter().filter(|a| !a.1.heard).count();
            let lost_of = format!("{}{} of", lost.len(), if all_lost > lost.len() { " more" } else { "" });
            let (all, at, cover) = (own.len(), self.say(&worst, runs.len()), &self.tracks[by].name);
            // Where nothing is enough for the track as a whole, that and what
            // helps its attacks are one piece of advice: two would seem to
            // disagree
            let whole = out.iter_mut().filter(|f| f.kind == "hidden").find(|f| {
                let under = &f.tracks[..f.tracks.len() - 1];
                under.contains(name)
            });
            if let (Some(up), Some(Finding { advice: Some(Advice::Tried(said)), weight: whole, .. })) =
                (up.as_ref().filter(|up| up.enough), whole)
            {
                let line = self.turn_all(&[t], up.db);
                said.push_str(&format!(
                    " Besides, {lost_of} the {all} attacks of {name} are lost, most in {at} under {cover}: {line} brings \
                     {:.0} % of them out.",
                    100.0 * up.heard
                ));
                *whole = whole.max(weight);
                continue;
            }
            let brings = up.as_ref().map_or(String::new(), |up| format!("{:.0} % of them", 100.0 * up.heard));
            let advice = match &up {
                Some(up) if up.enough => Advice::Try(format!("{} brings {brings} out", self.turn_all(&[t], up.db))),
                up => {
                    let rest = (!self.drives(by, &[t])).then(|| {
                        let there: Vec<f64> =
                            lost_at.iter().copied().filter(|at| worst.contains(&self.place(*at))).collect();
                        let (heard, enough) = try_on(&there, (&[by], 0.0));
                        let share = if heard > 0.0 { format!("{:.0} %", 100.0 * heard) } else { "none".into() };
                        (enough, format!("{share} of the ones lost there are heard"))
                    });
                    self.nothing_helps(up.as_ref(), &brings, &[t], by, rest)
                }
            };
            out.push(Finding {
                weight,
                kind: "attacks",
                tracks: vec![name.clone(), cover.clone()],
                at: Some(worst.clone()),
                text: format!(
                    "{lost_of} {all} attacks of {name} are lost, most in {at}: {cover} covers them, around {}.",
                    band(at_hz, 2.0),
                ),
                advice: Some(advice),
            });
        }
    }

    /// This attack of track `t` goes under where the whole track does, by the
    /// same one: told already.
    fn goes_with_its_track(&self, t: usize, a: &(f64, Attack), hidden: &[Hidden]) -> bool {
        let place = self.place(a.0);
        let same = |h: &&Hidden| (h.track, h.by) == (t, a.1.by);
        hidden.iter().filter(same).any(|h| h.runs.iter().any(|r| r.contains(&place)))
    }

    /// The one that covers this attack is a kick that starts with it.
    fn starts_with_the_kick(&self, a: &(f64, Attack)) -> bool {
        let by = self.tracks[a.1.by].channel;
        self.notes.iter().any(|n| n.kick && n.channel == by && (n.start - a.0).abs() < 0.03)
    }

    /// A bass and a kick share the beat, and the kick may cover a third of the
    /// bass's attacks; where it is many more, that is worth a question. (Not
    /// where the two are told to fight in the low end.)
    fn under_the_kick(&self, attacks: &[Vec<(f64, Attack)>], hidden: &[Hidden], out: &mut Vec<Finding>) {
        for (t, own) in attacks.iter().enumerate() {
            let under = |a: &&(f64, Attack)| {
                !a.1.heard && self.starts_with_the_kick(a) && !self.goes_with_its_track(t, a, hidden)
            };
            let lost: Vec<&(f64, Attack)> = own.iter().filter(under).collect();
            let Some(first) = lost.first() else { continue };
            let (track, kick) = (&self.tracks[t], &self.tracks[first.1.by].name);
            let told = |f: &Finding| f.kind == "low end" && [&track.name, kick].iter().all(|n| f.tracks.contains(n));
            let many = lost.len() >= UNDER_THE_KICK_LEAST && lost.len() as f32 > UNDER_THE_KICK * own.len() as f32;
            if !many || self.most_at(track) > BASS_HZ || out.iter().any(told) {
                continue;
            }
            let mut places: Vec<usize> = lost.iter().map(|a| self.place(a.0)).collect();
            places.dedup();
            let at = places[0]..places[0] + 1;
            out.push(Finding {
                weight: 0.5 * ATTACKS * places.len() as f32 / self.places.len() as f32,
                kind: "under the kick",
                tracks: vec![track.name.clone(), kick.clone()],
                text: format!(
                    "{} of {} attacks of {} start under the kick of {kick} and are not heard on their own, the first in {}: \
                     meant?",
                    lost.len(),
                    own.len(),
                    track.name,
                    self.say(&at, 1),
                ),
                at: Some(at),
                // (louder does not separate the two)
                advice: Some(Advice::Try(match track.ducks {
                    true => format!("if not, a deeper duck= on {}, or its notes a sixteenth later", track.name),
                    false => format!(
                        "if not, {} with duck=0.5 duck_from={kick}.BD, or its notes a sixteenth later",
                        track.name
                    ),
                })),
            });
        }
    }

    /// Tracks that are strong in the same low band at the same time. Where one
    /// of them hides the other, that is told already.
    fn low_end(&self, hidden: &[Hidden], out: &mut Vec<Finding>) {
        let low = |t: &Track, f: usize| -> [f32; LOW_BANDS] { std::array::from_fn(|b| t.ear.power[f][b]) };
        // The strongest low band of any track at each moment
        let top: Vec<f32> = (0..self.dry.power.len())
            .map(|f| self.tracks.iter().flat_map(|t| low(t, f)).fold(0.0, f32::max))
            .collect();
        let floor = 1e-3 * top.iter().fold(0.0f32, |m, p| m.max(*p));
        let places = |runs: &[Range<usize>]| runs.iter().map(|r| r.len()).sum::<usize>();
        // Who, where, and in which band
        let mut pairs: Vec<(Vec<usize>, Vec<Range<usize>>, usize)> = Vec::new();
        for (i, a) in self.tracks.iter().enumerate() {
            for (j, b) in self.tracks.iter().enumerate().skip(i + 1) {
                let told = |place: usize| {
                    let both = |h: &&Hidden| (h.track, h.by) == (i, j) || (h.track, h.by) == (j, i);
                    hidden.iter().filter(both).any(|h| h.runs.iter().any(|r| r.contains(&place)))
                };
                let mut at = [0usize; LOW_BANDS];
                let flags: Vec<bool> = (0..self.places.len())
                    .map(|place| {
                        if told(place) {
                            return false;
                        }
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
                if places(&runs) as f32 >= LOW_END_SHARE * self.places.len() as f32 && !runs.is_empty() {
                    pairs.push((vec![i, j], runs, (0..LOW_BANDS).max_by_key(|&k| at[k]).unwrap_or(0)));
                }
            }
        }
        // Three that fight in one place are three pairs, and one finding. (Half
        // of a pair's places have to be the fight's.)
        pairs.sort_by_key(|p| std::cmp::Reverse(places(&p.1)));
        let mut fights: Vec<(Vec<usize>, Vec<Range<usize>>, usize)> = Vec::new();
        for pair in pairs {
            let shared = |with: &[Range<usize>]| {
                let both = |a: &Range<usize>, b: &Range<usize>| a.end.min(b.end).saturating_sub(a.start.max(b.start));
                pair.1.iter().flat_map(|a| with.iter().map(move |b| both(a, b))).sum::<usize>()
            };
            let same = |f: &&mut (Vec<usize>, Vec<Range<usize>>, usize)| {
                f.2 == pair.2 && pair.0.iter().any(|t| f.0.contains(t)) && 2 * shared(&f.1) >= places(&pair.1)
            };
            match fights.iter_mut().find(same) {
                Some(f) => pair.0.iter().for_each(|t| {
                    if !f.0.contains(t) {
                        f.0.push(*t);
                    }
                }),
                None => fights.push(pair),
            }
        }
        for (who, runs, low) in fights {
            let Some(longest) = runs.iter().max_by_key(|r| r.len()) else { continue };
            let names = |of: &[usize]| and(of.iter().map(|t| self.tracks[*t].name.clone()));
            let kicks: Vec<usize> = who.iter().copied().filter(|t| self.tracks[*t].kick).collect();
            let advice = match kicks.as_slice() {
                [kick] => and(who.iter().filter(|t| *t != kick).map(|t| match &self.tracks[*t] {
                    t if t.ducks => format!("a deeper duck= on {}", t.name),
                    t => format!("{} with duck=0.5 duck_from={}.BD", t.name, self.tracks[*kick].name),
                })),
                _ => {
                    // the one that lives down there stays, whichever is louder
                    let share = |t: usize| {
                        let sum = |of: Range<usize>| {
                            self.tracks[t].ear.power.iter().flat_map(|p| &p[of.clone()]).sum::<f32>()
                        };
                        sum(0..LOW_BANDS) / sum(0..BANDS).max(1e-20)
                    };
                    let most = who.iter().copied().max_by(|a, b| share(*a).total_cmp(&share(*b)));
                    let less: Vec<usize> = who.iter().copied().filter(|t| Some(*t) != most).collect();
                    and(less.iter().map(|t| self.less_low_end(*t)))
                }
            };
            out.push(Finding {
                weight: LOW_END * places(&runs) as f32 / self.places.len() as f32,
                kind: "low end",
                tracks: who.iter().map(|t| self.tracks[*t].name.clone()).collect(),
                at: Some(longest.clone()),
                text: format!(
                    "{} are about equally strong around {} at the same time in {}.",
                    names(&who),
                    band(self.bank.centre[low], 1.0),
                    self.say(longest, runs.len()),
                ),
                advice: Some(advice.into()),
            });
        }
    }

    fn mono(&self, left: &[Vec<Left>], out: &mut Vec<Finding>) {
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
            let touched: usize = runs.iter().map(|r| r.len()).sum();
            // mid and side add up; so narrow that their sum loses 3 dB
            let width = t.stereo / (10f32.powf(-loss(worst.clone()) / 10.0) - 1.0).sqrt();
            out.push(Finding {
                weight: MONO * touched as f32 / places.len() as f32,
                kind: "mono",
                tracks: vec![t.name.clone()],
                at: Some(worst.clone()),
                text: format!(
                    "On one loudspeaker {} loses {:.0} dB in {}: its two sides cancel.",
                    t.name,
                    -loss(worst.clone()),
                    self.say(worst, runs.len()),
                ),
                advice: Some(Advice::Try(match width {
                    w if w < NARROWEST => format!("another width effect on {}: its sides are opposite", t.name),
                    w => format!("{} with stereo={}: 3 dB are lost then", t.name, fader(w)),
                })),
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
                weight: MONO * 0.5,
                kind: "low end in mono",
                tracks: widest.iter().map(|t| t.name.clone()).collect(),
                at: None,
                text: format!("The low end (under 160 Hz) loses {:.0} dB on one loudspeaker.", -loss),
                advice: widest.map(|t| format!("{} with a smaller stereo=: it is widest there", t.name).into()),
            });
        }
    }

    /// A mix that the output's tanh rounds off. (What a limiter takes is a number
    /// in the first line.)
    fn output_stage(&self, out: &mut Vec<Finding>) {
        if self.mix.stage != Stage::Tanh {
            return;
        }
        let of = |p: usize| self.mix.taken[self.frames(p..p + 1)].iter().fold(0.0f32, |m, s| m.max(*s));
        let places: Vec<f32> = (0..self.places.len()).map(of).collect();
        let Some(worst) = (0..places.len()).max_by(|&a, &b| places[a].total_cmp(&places[b])) else {
            return;
        };
        let (most, at) = (places[worst], worst..worst + 1);
        let many = places.iter().filter(|s| **s > SHAVED_DB).count();
        let often = many >= SHAVED_PLACES && many as f32 >= SHAVED_SHARE * places.len() as f32;
        if !often && most < SHAVED_ONCE_DB {
            return;
        }
        let advice = match self.mix_gain {
            (_, true) => format!("mix.gain times {} there: it rounds 1 dB off then", fader(cooler(most))),
            (g, false) => format!("bus mix gain={}: it rounds 1 dB off then", fader(cooler(most) * g)),
        };
        out.push(Finding {
            weight: TOO_HOT * (most / 6.0).min(1.0) * many as f32 / places.len() as f32,
            kind: "peaks",
            tracks: Vec::new(),
            text: format!(
                "The mix is too hot for the output stage: it rounds {most:.1} dB off the highest peak ({}), \
                 and more than {SHAVED_DB:.0} dB in {many} of {} stretches this long.",
                self.span(&at),
                places.len(),
            ),
            at: Some(at),
            advice: Some(advice.into()),
        });
    }

    /// When each track starts a note and nothing sounds.
    fn silent_notes(&self) -> Vec<Vec<f64>> {
        let of = |t: usize| -> Vec<f64> {
            let ear = &self.tracks[t].ear;
            let floor = ear.level(&self.bank, ear.whole()) * 10f32.powf(SILENT_DB / 10.0);
            if self.lufs(&self.tracks[t], ear.whole()).is_none() {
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
        // (one that another track listens to may be meant not to be heard)
        for (t, track) in self.tracks.iter().enumerate().filter(|(_, t)| !t.feeds) {
            let notes = self.starts(t).count();
            if notes == 0 || self.lufs(track, track.ear.whole()).is_some() {
                continue;
            }
            out.push(Finding {
                weight: 2.0 * BROKEN,
                kind: "silent track",
                tracks: vec![track.name.clone()],
                at: None,
                text: format!("{} plays {notes} notes and makes no sound.", track.name),
                advice: Some(Advice::Try(match (track.fader, track.rides) {
                    (g, false) if g < 0.01 => format!("{} gain=1 (now {})", track.name, fader(g)),
                    _ => format!("look at {}'s fader, gates and ducks, and at its range", track.name),
                })),
            });
        }
        for (t, silent) in silent.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let (name, all) = (&self.tracks[t].name, self.starts(t).count());
            let first = self.place(silent[0]);
            out.push(Finding {
                weight: BROKEN + silent.len() as f32 / all.max(1) as f32,
                kind: "silent notes",
                tracks: vec![name.clone()],
                at: Some(first..first + 1),
                text: match silent.len() {
                    1 => format!("A note of {name} makes no sound, at {}.", self.moment(silent[0])),
                    n => format!("{n} of {all} notes of {name} make no sound, the first at {}.", self.moment(silent[0])),
                },
                advice: Some(format!("look at {name}'s fader, gates and ducks there, and at its range").into()),
            });
        }
    }

    /// A track that sounds on, no softer, long after its last note.
    fn stuck_notes(&self, out: &mut Vec<Finding>) {
        let end = self.dry.power.len() as f64 * HOP as f64 / RATE as f64;
        for t in &self.tracks {
            // (a recording plays on by itself, a voice box breathes, and a body
            // that another track drives sounds for as long as that does)
            let by_itself = crate::sampler::slot_for_channel(t.channel).is_some() || t.channel == crate::vox::VOX_CHANNEL;
            if by_itself || t.fed || self.lufs(t, t.ear.whole()).is_none() {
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
                            weight: BROKEN,
                            kind: "stuck note",
                            tracks: vec![t.name.clone()],
                            at: Some(from..self.place(start - 0.1) + 1),
                            text: format!(
                                "{} sounds on for {:.0} s after its last note at {} without getting softer: a stuck note?",
                                t.name,
                                start - until,
                                self.moment(until),
                            ),
                            advice: Some(format!("a shorter release on {}, or a note-off that is missing", t.name).into()),
                        });
                        break;
                    }
                }
                until = until.max(ends);
            }
        }
    }

    /// Each track whose held notes sound off their written pitch, or beat
    /// against another track's: what is off is told once, with all it hits.
    fn tuning(&self, cents: &[Option<f32>], readings: &[(usize, f32)], left: &[Vec<Left>], out: &mut Vec<Finding>) {
        let clashes = self.clashes(readings);
        for (t, track) in self.tracks.iter().enumerate() {
            let off = cents[t].filter(|c| c.abs() > OFF_CENTS);
            let hit: Vec<&Clash> = clashes.iter().filter(|c| c.off == t).collect();
            let worst = hit.iter().max_by(|a, b| a.cents.abs().total_cmp(&b.cents.abs()));
            let Some(most) = off.or(worst.map(|c| c.cents)) else { continue };
            let mut text = match off {
                Some(c) => format!(
                    "{} sounds {:.0} cents {} than it is written.",
                    track.name,
                    c.abs(),
                    if c > 0.0 { "higher" } else { "lower" },
                ),
                None => format!("Some notes of {} sound up to {:.0} cents off their key.", track.name, most.abs()),
            };
            if let Some(c) = worst {
                text += &format!(
                    " It beats against {}: {} at {}, {:.1} times a second.",
                    and(hit.iter().map(|c| self.tracks[c.with].name.clone())),
                    c.notes,
                    self.moment(c.at),
                    c.beats,
                );
            }
            let loudest = left[t].iter().map(|l| l.alone).fold(0.0, f32::max);
            let plays = left[t].iter().filter(|l| l.alone > 0.1 * loudest).count() as f32;
            let share = plays / left[t].len().max(1) as f32 * if off.is_some() { 1.0 } else { 0.5 };
            out.push(Finding {
                weight: TUNING * share * (most.abs() / 30.0).min(1.0),
                kind: "tuning",
                tracks: std::iter::once(t).chain(hit.iter().map(|c| c.with)).map(|t| self.tracks[t].name.clone()).collect(),
                at: worst.map(|c| self.place(c.at)).map(|p| p..p + 1),
                text,
                advice: None,
            });
        }
    }

    /// Pairs of tracks whose notes are the same or octaves apart on paper and
    /// not in sound.
    fn clashes(&self, readings: &[(usize, f32)]) -> Vec<Clash> {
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
                let keys = (pa - pb).round();
                let together = a.end.min(b.end) - b.start;
                if a.channel == b.channel || keys % 12.0 != 0.0 || together < 0.3 {
                    continue;
                }
                let apart = (100.0 * (pa - pb - keys) + ca - cb).abs();
                let (x, y) = (index(a), index(b));
                let p = pairs.entry((x.min(y), x.max(y))).or_insert((0.0, 0.0, 0.0, i, j));
                p.0 += together;
                let real = |n: &Note| instrument_for_channel(n.channel).is_some();
                let limit = if real(a) && real(b) { CLASH_CENTS } else { SYNTH_CLASH_CENTS };
                if apart > limit {
                    p.1 += together;
                    if apart > p.2 {
                        (p.2, p.3, p.4) = (apart, i, j);
                    }
                }
            }
        }
        let bad = pairs.into_values().filter(|(together, apart, ..)| *apart >= 1.0 && *apart >= 0.2 * together);
        bad.map(|(_, _, apart, i, j)| {
            let (a, b) = if read[i].2.abs() > read[j].2.abs() { (read[i], read[j]) } else { (read[j], read[i]) };
            Clash {
                off: index(a.0),
                with: index(b.0),
                cents: a.2,
                notes: format!("{} and {}", name(a.1), name(b.1)),
                at: a.0.start.max(b.0.start),
                beats: pitch::hz(a.1.max(b.1)) * ((apart / 1200.0).exp2() - 1.0),
            }
        })
        .collect()
    }

    /// Two tracks a semitone apart (or a ninth of that kind) for a second or
    /// more: often meant, sometimes a wrong note. A question, so it weighs
    /// nothing and comes after what is worth changing.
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
            weight: 0.0,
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
                weight: BROKEN,
                kind: "ending",
                tracks: Vec::new(),
                at: None,
                text: format!("The song stops while it still sounds, only {:.0} dB under its loudness.", -under),
                advice: Some(Advice::Try("a longer `tail`".into())),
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
        // (the one that goes down always fits)
        let ways: Vec<(&Track, f32)> = [(a, need), (b, -need)].into_iter().filter(|w| has_room(w.0, w.1)).collect();
        let moved = |(t, by): &(&Track, f32)| (t.name.clone(), t.fader, t.fader * 10f32.powf(by / 20.0));
        Ok(Granted {
            text: format!(
                "{} is {:+.1} dB over {}{}. For {:+.1}: {}",
                a.name,
                tidy(now, 0.1),
                b.name,
                if together { " while both play" } else { " (they never play together)" },
                wish.db,
                ways.iter().map(|(t, by)| self.turn(t, *by)).collect::<Vec<_>>().join(", or "),
            ),
            now,
            either: ways.iter().map(moved).collect(),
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

    #[test]
    fn a_hot_mix_is_cooled_to_one_decibel() {
        for (db, gain) in [(1.0, 1.0), (1.5, 0.8), (3.0, 0.53), (6.0, 0.32)] {
            assert!((cooler(db) - gain).abs() < 0.015, "{db}: {}", cooler(db));
        }
        assert_eq!(and(["a", "b", "c"].iter().map(|s| s.to_string())), "a, b and c");
    }
}

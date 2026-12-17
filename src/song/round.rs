// `round 8 bars`: a song that goes round. While it is played live its first eight
// bars come again and again, until somebody stops it; a bounce has them once.
//
// Nothing jumps. The rounds are laid out one behind the other (`Song::go_round`),
// and the engine plays straight on: what rings at the end of a round rings into the
// next one, an echo stays in time, and a changed text comes in where the music is.
// The song's clock counts on through the rounds, and `Round::place` says where in the
// round that is.
//
// What a round holds is what starts in it: a note still held at its end is let go in
// the next round, or as soon as that strikes the same key. A word starts with its note:
// consonants before the first beat are sung in the round before. A knob that a lane moves
// later in the round begins every round where the first one began.

use super::{EventKind, Param, Song, SongEvent};
use crate::bars::Bars;
use crate::voice_manager::ParamValues;
use std::collections::HashSet;
use std::sync::Arc;

/// So close to the end of a round is on it, seconds.
const NEAR_S: f64 = 1e-6;

/// How long a round is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    pub beats: f64,
    pub secs: f64,
}

impl Round {
    /// What follows `round` on its line, in beats: `8 bars`.
    pub(super) fn beats(line: &str, bars: &Bars) -> Result<f64, String> {
        let words: Vec<&str> = line.split_whitespace().skip(1).collect();
        let count = match words[..] {
            [count, "bar" | "bars"] => count.parse::<u32>().ok().filter(|n| (1..=512).contains(n)),
            _ => None,
        };
        let beats = count.and_then(|n| bars.beat(&format!("m{}", n + 1)));
        beats.ok_or_else(|| "a round is written in bars: round 8 bars".into())
    }

    /// The second of the round that is this second of the song.
    pub fn place(&self, secs: f64) -> f64 {
        secs % self.secs
    }

    /// The clock of the first round, going on: every round takes as long.
    pub(super) fn clock<F>(self, time_of: F) -> Arc<dyn Fn(f64) -> f64 + Send + Sync>
    where
        F: Fn(f64) -> f64 + Send + Sync + 'static,
    {
        Arc::new(move |beat| {
            let round = (beat / self.beats).floor().max(0.0);
            round * self.secs + time_of(beat - round * self.beats)
        })
    }
}

impl Song {
    /// When it is over, played live; tail included, seconds.
    pub(crate) fn is_over_at(&self) -> f64 {
        self.clock.round.map_or_else(|| super::end_seconds(self), |_| f64::INFINITY)
    }

    /// Lay out the rounds of a song that goes round, to play it from second `from` on: from
    /// the round before that, which has set every knob and may still hold a note, to the
    /// end of the round that `until` is in. Seconds and beats count on through all of
    /// them. Any other song stays as it is.
    pub fn go_round(&mut self, from: f64, until: f64) {
        let Some(round) = self.clock.round else { return };
        let once = self.one_round(round);
        let first = ((from / round.secs).floor() - 1.0).max(0.0) as usize;
        let last = (until.max(from) / round.secs).floor() as usize;
        let mut events = Vec::with_capacity(once.len() * (last + 1 - first));
        for nth in first..=last {
            for (later, e) in &once {
                let start = (nth + later) as f64 * round.secs;
                let mut e = e.clone();
                e.time += start;
                match &mut e.kind {
                    EventKind::Clock { beat, .. } => *beat += nth as f64 * round.beats,
                    EventKind::Guitar { at, .. } | EventKind::Violin { at, .. } => *at += start,
                    EventKind::VoxLead { syl, at, .. } => {
                        *at += start;
                        // (the song's first word had no time before it, that of a later round has)
                        if nth > 0 && e.time == start {
                            let lead = crate::vox::onset_lead_ms(syl) as f64 * 0.001;
                            e.time = (*at - lead).max(0.0);
                        }
                    }
                    _ => {}
                }
                events.push(e);
            }
        }
        // (stable: what a round lets go at its end comes before what the next one strikes)
        events.sort_by(|a, b| a.time.total_cmp(&b.time));
        super::time_the_words(&mut events);
        self.events = events;
    }

    /// The events of a round, each with the number of rounds it comes later: 1 for a
    /// note that is let go in the next.
    fn one_round(&self, round: Round) -> Vec<(usize, SongEvent)> {
        let in_it = |e: &&SongEvent| {
            let starts = if let EventKind::VoxLead { at, .. } = e.kind { at } else { e.at() };
            starts < round.secs - NEAR_S
        };
        let mut once: Vec<(usize, SongEvent)> =
            self.starts().into_iter().chain(self.events.iter().filter(in_it).cloned()).map(|e| (0, e)).collect();
        let struck = |e: &SongEvent| match e.kind {
            EventKind::NoteOn { note, channel, .. } => Some((channel, note)),
            EventKind::SliceOn { channel, hit } => Some((channel, hit.note)),
            _ => None,
        };
        // Only notes that began in the round are let go after it
        let mut down: Vec<(u16, u8)> = Vec::new();
        let mut after = Vec::new();
        for e in &self.events {
            if let Some(key) = struck(e).filter(|_| in_it(&e)) {
                down.push(key);
            }
            let EventKind::NoteOff { note, channel } = e.kind else { continue };
            let Some(i) = down.iter().position(|key| *key == (channel, note)) else { continue };
            down.swap_remove(i);
            if in_it(&e) {
                continue;
            }
            let over = (e.time - round.secs).max(0.0);
            let again = self.events.iter().find(|e| struck(e) == Some((channel, note))).map_or(over, |e| e.time);
            let time = if over < NEAR_S { 0.0 } else { over.min(again) };
            after.push((1, SongEvent { time, kind: e.kind.clone() }));
        }
        once.extend(after);
        once
    }

    /// Where the knobs begin that a lane moves only later in the song.
    fn starts(&self) -> Vec<SongEvent> {
        let mut known: HashSet<(Param, u16)> = HashSet::new();
        let panel = ParamValues::default();
        let mut starts = Vec::new();
        for e in &self.events {
            let EventKind::Param { param, channel, .. } = e.kind else { continue };
            if !known.insert((param, channel)) || e.time <= 0.0 {
                continue;
            }
            let own = match channel {
                0 => Some(&panel),
                _ => self.channels.get(channel as usize - 1),
            };
            if let Some(value) = own.and_then(|own| param.read(own)) {
                starts.push(SongEvent { time: 0.0, kind: EventKind::Param { param, value, channel } });
            }
        }
        starts
    }
}

#[cfg(test)]
mod tests {
    use crate::song::{end_seconds, parse_song_text, render_offline, EventKind, Param, Player, Song};
    use crate::voice_manager::VoiceManager;

    const RATE: f32 = 48000.0;
    const HOUR: f64 = 3600.0;

    fn round(text: &str) -> Song {
        let mut song = parse_song_text(text).unwrap();
        song.go_round(0.0, HOUR);
        song
    }

    /// The first `seconds` of `song`, as the window plays it.
    fn play(song: Song, seconds: f64) -> Vec<f32> {
        let mut vm = VoiceManager::new(RATE, 16);
        let mut player = Player::cut_in(&mut vm, song, 0.0);
        let frames = (seconds * RATE as f64) as usize;
        let mut one = || {
            player.step(&mut vm);
            vm.render_next().0
        };
        (0..frames).map(|_| one()).collect()
    }

    /// Two bars that go round are the same bars written three times: the same samples,
    /// over both seams, with a note let go on the seam and one that rings over it.
    #[test]
    fn a_round_sounds_like_the_bars_written_out() {
        const HEAD: &str = "bpm 120\nset reverb_wet=0.2 echo_beats=0.75\n";
        let bars = |times: &str, round: &str| {
            format!(
                "{HEAD}{round}track bass patch=init len=1\n(A1:4 | A1:3 E2:1){times}\n\
                 track lead patch=init len=0.5 echo_send=0.5\n(R:2 C4:2 | R:3 E4:1){times}\n"
            )
        };
        let (rounds, written) = (round(&bars("x1", "round 2 bars\n")), parse_song_text(&bars("x3", "")).unwrap());
        let (rounds, written) = (play(rounds, 11.9), play(written, 11.9));
        let loud = written.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let off = rounds.iter().zip(&written).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(loud > 0.05 && off < 1e-4 * loud, "{off} apart at a peak of {loud}");
    }

    /// Every round starts on its beat, for as long as an hour, and the clock counts on.
    #[test]
    fn it_goes_on() {
        let song = round("bpm 120\nround 1 bar\ntrack a patch=init\nA3:1 R:3\n");
        let ons: Vec<f64> = song.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOn { .. })).map(|e| e.time).collect();
        assert!(ons.len() >= 1800 && ons.iter().enumerate().all(|(i, t)| (t - 2.0 * i as f64).abs() < 1e-6));
        let beats: Vec<f64> = song.events.iter().filter_map(|e| if let EventKind::Clock { beat, .. } = e.kind { Some(beat) } else { None }).collect();
        assert_eq!(beats[..3], [0.0, 4.0, 8.0]);
        let (clock, whole) = (song.clock.clone(), song.clock.round.unwrap());
        assert_eq!((clock.time_of.unwrap()(10.0), whole.place(5.0), song.is_over_at()), (5.0, 1.0, f64::INFINITY));
    }

    /// From a later second on it has the round before that and what follows up to the
    /// seam after the end that was asked for, at their own times.
    #[test]
    fn it_starts_where_the_music_is() {
        let mut song = parse_song_text("bpm 120\nround 1 bar\ntrack a patch=init\nA3:1 R:3\n").unwrap();
        song.go_round(101.0, 105.0);
        let ons = song.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOn { .. }));
        assert_eq!(ons.map(|e| e.time).collect::<Vec<_>>(), [98.0, 100.0, 102.0, 104.0]);
    }

    /// A knob that is moved halfway is back at its place when the next round starts, and
    /// what is written behind the round isn't heard.
    #[test]
    fn a_late_lane_begins_every_round_anew() {
        let song = round(
            "bpm 120\nround 2 bars\ntrack a patch=init\nA3:4 A3:4 C4:4\nautomate a.cutoff\n>4 3000\n",
        );
        let at = |secs: f64| {
            let on = song.events.iter().filter(|e| e.time <= secs + 1e-9);
            let of = |e: &crate::song::SongEvent| match e.kind {
                EventKind::Param { param: Param::Cutoff, value, channel: 1 } => Some(value),
                _ => None,
            };
            on.filter_map(of).last()
        };
        let own = Param::Cutoff.read(&song.channels[0]);
        assert!(own.is_some() && own != Some(3000.0));
        assert_eq!((at(0.0), at(3.0), at(4.0), at(7.0)), (own, Some(3000.0), own, Some(3000.0)));
        assert!(!song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { note: 60, .. })));
    }

    /// The last word of a round closes for the first one of the next.
    #[test]
    fn words_know_of_the_next_round() {
        let song = round("bpm 120\nround 1 bar\ntrack v vox\nA2:4=G-OW-N\n");
        let word = |e: &crate::song::SongEvent| match e.kind {
            EventKind::VoxLead { next, .. } => Some((e.time, next as f64)),
            _ => None,
        };
        let words: Vec<(f64, f64)> = song.events.iter().filter_map(word).collect();
        assert!(words.len() >= 1800);
        assert!(words.windows(2).all(|w| (w[0].0 + w[0].1 - w[1].0).abs() < 1e-3), "{:?}", &words[..3]);
    }

    /// The consonant before the first beat comes before the seam, as in the bars written
    /// out, and that of a word behind the round isn't heard.
    #[test]
    fn the_first_word_is_on_time_in_every_round() {
        let bars = |times: usize, round: &str| {
            format!("bpm 120\n{round}track v vox\n{}\n", "A2:2=S-AA A2:2=OW ".repeat(times))
        };
        let words = |song: &Song| -> Vec<(f64, f32)> {
            let word = |e: &crate::song::SongEvent| match e.kind {
                EventKind::VoxLead { next, .. } => Some((e.time, next)),
                _ => None,
            };
            song.events.iter().filter_map(word).collect()
        };
        let once = bars(1, "round 1 bar\n");
        let (rounds, written) = (words(&round(&once)), words(&parse_song_text(&bars(4, "")).unwrap()));
        assert_eq!(written.len(), 8);
        // (the last of those written out has none after it)
        for (a, b) in rounds.iter().zip(&written[..7]) {
            assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-5, "{:?} for {written:?}", &rounds[..7]);
        }
        let mut late = parse_song_text(&once).unwrap();
        late.go_round(101.0, 105.0);
        let lead = crate::vox::onset_lead_ms(&crate::vox::parse_lyric("S-AA").unwrap()) as f64 * 0.001;
        assert!(lead > 0.05 && (words(&late)[0].0 - (98.0 - lead)).abs() < 1e-6, "{:?}", words(&late)[0]);
        assert_eq!(words(&round(&format!("{once}A2:1=T-AA\n"))), rounds);
    }

    /// A bounce has it once, and a song without the line is left alone.
    #[test]
    fn a_bounce_has_it_once() {
        const ONE: &str = "bpm 120\ntail 1\ntrack a patch=init\nA3:4\n";
        let (plain, once) = (parse_song_text(ONE).unwrap(), parse_song_text(&format!("round 1 bar\n{ONE}")).unwrap());
        assert_eq!(end_seconds(&once), end_seconds(&plain));
        assert!(render_offline(&once, RATE).eq(render_offline(&plain, RATE)));
        let before = plain.events.len();
        let same = round(ONE);
        assert!(same.events.len() == before && same.is_over_at() == end_seconds(&plain));
    }

    #[test]
    fn it_says_how_a_round_is_written() {
        for wrong in ["round", "round 8", "round 0 bars", "round eight bars", "round 8 bars please"] {
            let e = parse_song_text(&format!("{wrong}\ntrack a\nA3:1\n")).err().unwrap();
            assert_eq!(e, "line 1: a round is written in bars: round 8 bars", "{wrong}");
        }
        let seven = parse_song_text("meter 7/8\nround 2 bars\ntrack a\nA3:1\n").unwrap();
        assert_eq!(seven.clock.round.unwrap().beats, 7.0);
    }
}

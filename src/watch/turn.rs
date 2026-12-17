// Another text for the engine that is playing.
//
// Most changes move a note or turn a knob. No new engine is needed for that: the
// one that plays goes on, and from one sample on it is sent what the new song has
// from there. What was sent before that sample stands in it already. So where the
// two songs differ there, and only there, it is told at once: a note that is gone
// is let go, one that should be sounding by now is struck, a knob goes where it
// would be. A note that nobody touched goes on as if nothing had happened, with
// its echoes and all that is free-running, and nothing crosses over.
//
// A track that is new, or has another sound, is set up beside the engine and joins it
// at that sample (numbers.rs, `VoiceManager::take_in`). The others don't notice.
//
// Some things are there only once: the voice box, the limiter, what one track sends
// into another. A song with others needs an engine of its own, and `between` says so.

use super::numbers::Numbers;
use super::{may_be_late, same_place};
use crate::audition::Chase;
use crate::song::{dispatch, end_seconds, sets_at_the_start, EventKind, Param, Player, Song, SongEvent};
use crate::voice_manager::VoiceManager;
use crate::vox::VOX_CHANNEL;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) struct Turn {
    /// The sample of the song now playing before which it comes in.
    pub at: u64,
    /// That sample in the new song.
    pub frame: u64,
    /// What is different by then, to be sent at once.
    now: Vec<EventKind>,
    later: Vec<SongEvent>,
    end: f64,
    /// `VoiceManager::song_sets`.
    sets: Option<Vec<(Param, f32)>>,
    /// The tracks that join.
    pub joining: Option<Box<VoiceManager>>,
}

impl Turn {
    /// From `old` to `new`, whose tracks have these numbers, ahead of sample `at` of
    /// `old`. `joining` is set up for the fresh ones, if there are any. None: `new` needs
    /// an engine of its own.
    pub fn between(
        old: &Song,
        new: &Song,
        numbers: &Numbers,
        mut joining: Option<Box<VoiceManager>>,
        at: u64,
        rate: f64,
    ) -> Option<Self> {
        if at == 0 || !same_setup(old, new) {
            return None;
        }
        let fresh = |channel: u16| numbers.fresh.contains(&channel);
        // The player has sent all that comes up to the sample before
        let sent = (at - 1) as f64 / rate;
        let there = same_place(&old.clock, &new.clock, sent);
        // (the way through the beats is not exact to the last bit)
        let same_tempo = (there - sent).abs() < 1e-9;
        let (there, frame) = if same_tempo {
            (sent, at)
        } else {
            (there, (same_place(&old.clock, &new.clock, at as f64 / rate) * rate).round() as u64)
        };
        let end = end_seconds(new);
        if there >= end {
            return None; // (`Watcher::start` says why)
        }
        let slack = if same_tempo { 0.0 } else { 1e-7 };
        let (was, _) = stand(old, sent, 0.0);
        let (is, later) = stand(new, there, slack);

        let mut now = Vec::new();
        let onset = |note: &[SongEvent]| note.iter().find(|e| matches!(e.kind, EventKind::NoteOn { .. })).map_or(0.0, |e| e.time);
        let is_up = |note: &[SongEvent]| note.last().is_some_and(|e| matches!(e.kind, EventKind::NoteOff { .. }));
        // (how long it lasts is no matter: its end comes later)
        let same = |a: &[SongEvent], b: &[SongEvent]| {
            let moved = same_place(&old.clock, &new.clock, onset(a)) - onset(b);
            moved.abs() < 1e-6 && is_up(a) == is_up(b) && sound(a) == sound(b)
        };
        let has = |all: &[((u16, u8), Vec<SongEvent>)], it: &((u16, u8), Vec<SongEvent>), old_first: bool| {
            all.iter().any(|h| h.0 == it.0 && if old_first { same(&h.1, &it.1) } else { same(&it.1, &h.1) })
        };
        for gone in was.held.iter().filter(|h| !is_up(&h.1) && !has(&is.held, h, false)) {
            let (channel, note) = gone.0;
            now.push(EventKind::NoteOff { note, channel });
        }
        let beats = |c: &Chase| c.clock().unwrap_or((0.0, 0.0));
        let ((a, was_bpm), (b, bpm)) = (beats(&was), beats(&is));
        if (a - b).abs() > 1e-6 || was_bpm != bpm {
            // (at the sample it is sent before, as an event would say it)
            now.push(EventKind::Clock { beat: b + bpm / 60.0 / rate, bpm });
        }
        now.extend(turned(&was.knobs, &is.knobs, numbers)?);
        if let Some(vm) = &mut joining {
            if let Some((beat, bpm)) = is.clock() {
                vm.set_song_clock(beat, bpm);
            }
            let theirs = |kind: &&EventKind| matches!(**kind, EventKind::Param { channel, .. } if channel == 0 || fresh(channel));
            is.knobs.iter().filter(theirs).for_each(|kind| dispatch(vm, kind));
            vm.make_room_for(&numbers.fresh, new.tracks.len() + 4);
        }
        // A hit that has been and gone is heard the next time it comes; what
        // sounds for as long as it is held can begin now
        for begun in is.held.iter().filter(|h| !is_up(&h.1) && !has(&was.held, h, true)) {
            let channel = begun.0 .0;
            if channel != VOX_CHANNEL && may_be_late(new, channel) == f64::INFINITY {
                now.extend(is.struck(&begun.1));
            }
        }
        // (a guitar's hands stay where they are, those of a new one go there)
        let stays = |channel: u16| !fresh(channel) && !numbers.gone.contains(&channel);
        let hands = |c: &Chase| -> Vec<String> {
            c.hands.iter().filter(|h| stays(h.0 .0)).map(|h| format!("{:?}", h.1)).collect()
        };
        if hands(&was) != hands(&is) {
            return None;
        }
        now.extend(is.hands_on(&numbers.fresh));
        let sets = Some(sets_at_the_start(new));
        Some(Turn { at, frame, now, later, end, sets, joining })
    }

    /// The audio callback calls this. It neither makes nor frees anything: the old
    /// events go back with this.
    pub fn take_over(&mut self, player: &mut Player, vm: &mut VoiceManager) {
        if let Some(tracks) = &mut self.joining {
            vm.take_in(tracks);
        }
        self.now.iter().for_each(|kind| dispatch(vm, kind));
        player.go_on(&mut self.later, self.frame, self.end);
        std::mem::swap(&mut vm.song_sets, &mut self.sets);
    }
}

/// What stands once all is sent that comes up to second `sent`, and what comes
/// after that.
fn stand(song: &Song, sent: f64, slack: f64) -> (Chase, Vec<SongEvent>) {
    let mut chase = Chase::new(song, sent);
    let is_past = |e: &&SongEvent| e.time <= sent + slack;
    song.events.iter().filter(is_past).for_each(|e| chase.tell(e.clone()));
    (chase, song.events.iter().filter(|e| !is_past(e)).cloned().collect())
}

/// What a held note sounds like: how hard it is struck, its tuning, and where it has
/// been bent to.
fn sound(note: &[SongEvent]) -> [Option<f32>; 3] {
    let mut sound = [None; 3];
    for e in note {
        match e.kind {
            EventKind::NoteOn { velocity, .. } => sound[0] = Some(velocity),
            EventKind::Tune { cents, .. } => sound[1] = Some(cents),
            EventKind::Bend { semitones, .. } => sound[2] = Some(semitones),
            _ => {}
        }
    }
    sound
}

/// The knobs that stand elsewhere now, each once, in the order in which the new song
/// turns them. None: one that the old song turned is nowhere in the new one, and
/// where it stood without a song only a new engine knows.
/// (Tracks that join have had theirs, and those that are gone stand as they stood.)
fn turned(was: &[EventKind], is: &[EventKind], numbers: &Numbers) -> Option<Vec<EventKind>> {
    let away: Vec<u16> = numbers.fresh.iter().chain(&numbers.gone).copied().collect();
    let knob = |kind: &EventKind| match *kind {
        EventKind::Param { param, value, channel } if !away.contains(&channel) => Some(((channel, param), value)),
        _ => None,
    };
    let stand = |knobs: &[EventKind]| -> HashMap<(u16, Param), f32> { knobs.iter().filter_map(knob).collect() };
    let (was, stands) = (stand(was), stand(is));
    if was.keys().any(|k| !stands.contains_key(k)) {
        return None;
    }
    let moved: HashSet<(u16, Param)> = stands.iter().filter(|(k, v)| was.get(k) != Some(v)).map(|(k, _)| *k).collect();
    // (these turn others, which the song may have turned back since)
    let gang = |p: Param| p.macro_slot().is_some() || p == Param::WaveformSel;
    let whole: HashSet<u16> = moved.iter().filter(|(_, p)| gang(*p)).map(|(channel, _)| *channel).collect();
    let mut told = HashSet::new();
    let mut now: Vec<EventKind> = is
        .iter()
        .rev()
        .filter(|kind| knob(kind).is_some_and(|(k, _)| (moved.contains(&k) || whole.contains(&k.0)) && told.insert(k)))
        .cloned()
        .collect();
    now.reverse();
    Some(now)
}

/// Is all that numbers.rs doesn't compare what it was?
fn same_setup(old: &Song, new: &Song) -> bool {
    let same = |a: &Option<Arc<_>>, b: &Option<Arc<_>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    // (a tuned take starts by itself: `Player::change_reel`)
    let takes = |song: &Song| song.samplers.iter().any(|slot| slot.cfg.placed.is_some());
    same(&old.vox_wav, &new.vox_wav)
        && same(&old.vox_pitch, &new.vox_pitch)
        && old.mix.limit_holds_samples == new.mix.limit_holds_samples
        && !takes(old)
        && !takes(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;
    /// A pad that is held throughout, with all that is free-running, and a line.
    const SONG: &str = "bpm 120\ntail 1\ntrack pad gain=0.5 reverb=0.4\nC3:16\ntrack line gain=0.5\n(A4:1)x16\n";

    fn song(text: &str) -> Song {
        crate::song::parse_song_text(text).unwrap()
    }

    fn between(old: &str, new: &str, second: f64) -> Option<Turn> {
        let (old, mut new) = (song(old), song(new));
        let numbers = super::super::numbers::settle(&old, &mut new)?;
        let joining = numbers.joining(&new, RATE as f32);
        Turn::between(&old, &new, &numbers, joining, (second * RATE) as u64, RATE)
    }

    /// `old` for `seconds`, which goes on as `new` from second 2.1 on.
    fn play(old: &str, new: Option<&str>, seconds: f64) -> (Vec<f32>, Player, VoiceManager) {
        let mut turn = new.map(|new| between(old, new, 2.1).expect("it goes on in the same engine"));
        let mut vm = VoiceManager::new(RATE as f32, 10);
        let mut player = Player::cut_in(&mut vm, song(old), 0.0);
        let mut out = Vec::new();
        for _ in 0..(seconds * RATE) as usize {
            if let Some(turn) = turn.as_mut().filter(|turn| turn.at == player.frame()) {
                turn.take_over(&mut player, &mut vm);
            }
            player.step(&mut vm);
            out.push(vm.render_next().0);
        }
        (out, player, vm)
    }

    fn level(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).log10()
    }

    /// Up to the note that is new nothing is different, not even in the last bit.
    #[test]
    fn what_nobody_touched_goes_on() {
        let new = SONG.replace("(A4:1)x16", "(A4:1)x8 (E5:1)x8");
        let (plain, turned) = (play(SONG, None, 5.0).0, play(SONG, Some(&new), 5.0).0);
        let changed = plain.iter().zip(&turned).position(|(a, b)| a != b).expect("the new notes are heard");
        assert!((4.0..4.01).contains(&(changed as f64 / RATE)), "at {} s", changed as f64 / RATE);
        assert!(play(SONG, Some(SONG), 5.0).0 == plain, "the same text");
    }

    /// A held note that is gone ends, a new one begins, and one that only lasts
    /// longer is not struck again.
    #[test]
    fn held_notes_come_and_go() {
        let alone = "bpm 120\ntail 1\ntrack pad\nC3:16\nautomate reverb_wet\n0\n";
        let end = |new: &str| level(&play(alone, Some(new), 5.0).0[(4.5 * RATE) as usize..]);
        let holds = end(alone);
        assert!(end(&alone.replace("C3:16", "C3:1 R:15")) < holds - 40.0, "it sounds on");
        assert!((end(&alone.replace("C3:16", "G3:16")) - holds).abs() < 6.0, "the new one is missing");
        let longer = play(alone, Some(&alone.replace("C3:16", "C3:20")), 5.0).0;
        assert!(longer == play(alone, None, 5.0).0, "it was struck again");
    }

    /// A knob goes where the new text has it, and one that no text has any more needs
    /// a new engine.
    #[test]
    fn knobs_go_where_the_new_text_has_them() {
        let new = SONG.replace("track line gain=0.5", "track line gain=0.1");
        let turn = between(SONG, &new, 2.1).unwrap();
        assert!(matches!(turn.now[..], [EventKind::Param { param: Param::TrackGain, .. }]), "{:?}", turn.now);
        assert!(between(&format!("{SONG}set reverb_wet=0.2\n"), SONG, 2.1).is_none());
    }

    /// At another tempo it goes on from the same beat.
    #[test]
    fn a_new_tempo_goes_on_from_the_same_beat() {
        let (_, player, _) = play(SONG, Some(&SONG.replace("bpm 120", "bpm 60")), 3.0);
        assert!((player.frame() as f64 / RATE - (4.2 + 0.9)).abs() < 1e-3, "{}", player.frame() as f64 / RATE);
    }

    /// A track that is new, or has another sound, joins, wherever it stands in the
    /// text; and up to its first note the others are what they were.
    #[test]
    fn new_tracks_join() {
        let alone = play(SONG, None, 5.0).0;
        for (old, new) in [
            ("track pad", "track bells modal=bar gain=0.5\nR:8 C6:1\ntrack pad"),
            ("track pad", "track drums kit=909\nR:8 BD:1\ntrack pad"),
            ("track pad", "track bass gain=0.8 duck=0.5 duck_from=pad\nR:8 C2:4\ntrack pad"),
        ] {
            let with = play(SONG, Some(&SONG.replace(old, new)), 5.0).0;
            let (at, end) = ((3.99 * RATE) as usize, (4.5 * RATE) as usize);
            let off = alone[..at].iter().zip(&with).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 1e-4, "{new}: the others have moved by {off}");
            let more: Vec<f32> = alone[at..end].iter().zip(&with[at..end]).map(|(a, b)| b - a).collect();
            assert!(level(&more) > -50.0, "{new}: it isn't heard: {} dB", level(&more));
        }
    }

    /// A bus is put over tracks that play already, and they go on.
    #[test]
    fn a_bus_comes_over_tracks_that_play() {
        let new = format!("{SONG}bus all tracks=pad,line gain=0.1\n");
        let (alone, with) = (play(SONG, None, 4.0).0, play(SONG, Some(&new), 4.0).0);
        let end = (3.0 * RATE) as usize;
        let down = level(&alone[end..]) - level(&with[end..]);
        assert!((10.0..21.0).contains(&down), "{down} dB");
    }

    /// Gone and back again it is the same track; and more than a few that are gone
    /// need a new engine to clear up.
    #[test]
    fn a_track_comes_back() {
        let (mut plays, mut without) = (song(SONG), song("bpm 120\ntail 1\ntrack pad gain=0.5 reverb=0.4\nC3:16\n"));
        let numbers = super::super::numbers::settle(&plays, &mut without).unwrap();
        assert_eq!((numbers.fresh.len(), &numbers.gone[..]), (0, &[2][..]));
        plays = without;
        let mut back = song(SONG);
        let numbers = super::super::numbers::settle(&plays, &mut back).unwrap();
        assert!(numbers.fresh.is_empty() && numbers.gone.is_empty());
        for i in 0..30 {
            let mut next = song(&SONG.replace("track line", &format!("track line{i}")));
            match super::super::numbers::settle(&plays, &mut next) {
                Some(numbers) => assert!(numbers.fresh.len() == 1 && next.channels.len() == plays.channels.len() + 1),
                None => return assert!(i > 9, "after {i}"),
            }
            plays = next;
        }
        panic!("it never clears up");
    }

    #[test]
    fn what_is_there_once_needs_another_engine() {
        for (old, new) in [
            ("tail 1\n", "tail 1\nbody hall\n"),
            ("track line", "track line fm_from=pad fm=0.2"),
            ("tail 1\n", "tail 1\nset limit=-6\n"),
            // (it is over by then)
            ("C3:16\ntrack line gain=0.5\n(A4:1)x16", "C3:1\ntrack line gain=0.5\nA4:1"),
        ] {
            assert!(between(SONG, &SONG.replace(old, new), 2.1).is_none(), "{new}");
        }
    }
}

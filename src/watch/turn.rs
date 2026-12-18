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

use super::numbers::{builds_on, goes_down, Numbers};
use super::{knobs_set, may_be_late, same_place};
use crate::audition::Chase;
use crate::drums::kit_for_channel;
use crate::physical::instrument_for_channel;
use crate::sampler::{slot_for_channel, PlayMode};
use crate::song::{dispatch, end_seconds, sets_at_the_start, EventKind, Param, Player, Song, SongEvent, PARAM_DEFS};
use crate::strings::violin::VlnEvent;
use crate::voice_manager::{ChannelMix, ParamValues, VoiceManager};
use crate::vox::VOX_CHANNEL;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// With more than this to come of a recording that should be sounding by now, seconds, a
/// new engine is worth it: only its pre-roll gets into the middle, and it takes as long.
const LONG_S: f64 = 1.0;

pub(super) struct Turn {
    /// The sample of the song now playing before which it comes in.
    pub at: u64,
    /// That sample in the new song.
    pub frame: u64,
    /// Hits of recordings that are gone: channel, key, and how many seconds ago they were.
    over: Vec<(u16, u8, f64)>,
    /// What is different by then, to be sent at once.
    now: Vec<EventKind>,
    /// How soon the next word begins, seconds, where it has moved.
    next_word: Option<f32>,
    later: Vec<SongEvent>,
    end: f64,
    /// `VoiceManager::song_sets`.
    sets: Option<Vec<(Param, f32)>>,
    /// The tracks that join.
    pub joining: Option<Box<VoiceManager>>,
    /// The kits among them, and the panel's knobs that no text turns: they are the player's.
    kits: Vec<u16>,
    by_hand: Vec<Param>,
    /// `Numbers::strips`.
    strips: Vec<(u16, Option<ChannelMix>)>,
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
        let (was, rest) = stand(old, sent, 0.0);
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
        let on_the_keyboard = |c: u16| slot_for_channel(c).is_none() && instrument_for_channel(c).is_none();
        for gone in was.held.iter().filter(|h| !has(&is.held, h, false)) {
            let (channel, note) = gone.0;
            if is.foot && on_the_keyboard(channel) && !numbers.gone.contains(&channel) {
                return None; // (the pedal would hold it, for as long as it is down)
            }
            if !is_up(&gone.1) {
                now.push(EventKind::NoteOff { note, channel });
            }
        }
        // (and a bow goes on until it is lifted)
        let bowed = |h: &&((u16, u8, _), SongEvent)| matches!(h.1.kind, EventKind::Violin { .. }) && numbers.gone.contains(&h.0 .0);
        let bows: BTreeSet<u16> = was.hands.iter().filter(bowed).map(|h| h.0 .0).collect();
        now.extend(bows.iter().map(|&channel| EventKind::Violin { channel, ev: VlnEvent::BowLift, ahead: 0.0, at: there }));
        let beats = |c: &Chase| c.clock().unwrap_or((0.0, 0.0));
        let ((a, was_bpm), (b, bpm)) = (beats(&was), beats(&is));
        if (a - b).abs() > 1e-6 || was_bpm != bpm {
            // (at the sample it is sent before, as an event would say it)
            now.push(EventKind::Clock { beat: b + bpm / 60.0 / rate, bpm });
        }
        now.extend(turned(&was.knobs, &is.knobs, numbers)?);
        let mut strips = Vec::new();
        if let Some(vm) = &mut joining {
            if let Some((beat, bpm)) = is.clock() {
                vm.set_song_clock(beat, bpm);
            }
            let theirs = |kind: &&EventKind| matches!(**kind, EventKind::Param { channel, .. } if channel == 0 || fresh(channel));
            is.knobs.iter().filter(theirs).for_each(|kind| dispatch(vm, kind));
            for &track in &numbers.strips {
                let its = is.knobs.iter().filter(|kind| builds_on(kind) == Some(track));
                strips.push((track, Some(vm.strip_with(track, its))));
            }
            vm.make_room_for(&numbers.fresh, new.tracks.len() + 4);
        }
        // A hit that has been and gone is heard the next time it comes; what
        // sounds for as long as it is held can begin now
        let ends = |key: (u16, u8)| {
            let its_end = |e: &&SongEvent| matches!(e.kind, EventKind::NoteOff { note, channel } if (channel, note) == key);
            later.iter().find(its_end).map_or(end, |e| e.time)
        };
        for begun in is.held.iter().filter(|h| !is_up(&h.1) && !has(&was.held, h, true)) {
            let channel = begun.0 .0;
            if channel != VOX_CHANNEL && may_be_late(new, channel) == f64::INFINITY {
                now.extend(is.struck(&begun.1));
            } else if slot_for_channel(channel).is_some() && ends(begun.0) - there > LONG_S {
                return None; // (only a pre-roll gets to the middle of a long recording)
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
        let still = hits(new, there + slack);
        let plays_on = |&(channel, note, at): &(u16, u8, f64)| {
            let at = same_place(&old.clock, &new.clock, at);
            still.iter().any(|h| (h.0, h.1) == (channel, note) && (h.2 - at).abs() < 1e-6)
        };
        let over = hits(old, sent).into_iter().filter(|hit| stays(hit.0) && !plays_on(hit));
        let over = over.map(|(channel, note, at)| (channel, note, sent - at)).collect();
        // (a word that is being sung closes in time for the next one)
        let word = |later: &[SongEvent], from: f64| {
            let next = later.iter().find(|e| matches!(e.kind, EventKind::VoxLead { .. }));
            next.map_or(f64::INFINITY, |e| e.time - from)
        };
        let (before, after) = (word(&rest, sent), word(&later, there));
        let next_word = (before != after && (before - after).abs() > 1e-6).then_some(after as f32);
        let sets = Some(sets_at_the_start(new));
        let kits: Vec<u16> = numbers.fresh.iter().copied().filter(|c| kit_for_channel(*c).is_some()).collect();
        let mut by_hand = Vec::new();
        if !kits.is_empty() {
            let (was, is, mut panel) = (knobs_set(old), knobs_set(new), ParamValues::default());
            let all = PARAM_DEFS.iter().map(|def| def.param).filter(|&p| panel.drum_knob_mut(p).is_some());
            by_hand.extend(all.filter(|p| !was.contains(p) && !is.contains(p)));
        }
        Some(Turn { at, frame, over, now, next_word, later, end, sets, joining, kits, by_hand, strips })
    }

    /// The audio callback calls this. It neither makes nor frees anything: the old
    /// events go back with this.
    pub fn take_over(&mut self, player: &mut Player, vm: &mut VoiceManager) {
        if let Some(tracks) = &mut self.joining {
            vm.take_in(tracks);
            vm.follow_panel(&self.kits, &self.by_hand);
        }
        vm.lend(&mut self.strips);
        self.over.iter().for_each(|&(channel, note, ago)| vm.stop_hit(channel, note, ago));
        self.now.iter().for_each(|kind| dispatch(vm, kind));
        if let Some(seconds) = self.next_word {
            vm.vox_next_in(seconds);
        }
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

/// What a recording does by itself once it was struck by second `sent`: hits that don't
/// wait for their key, and the picks of a slice track. Channel, key, and when.
fn hits(song: &Song, sent: f64) -> Vec<(u16, u8, f64)> {
    let by_itself = |channel: u16| {
        let slot = slot_for_channel(channel).and_then(|slot| song.samplers.get(slot));
        slot.is_some_and(|slot| slot.cfg.mode == PlayMode::OneShot)
    };
    let hit = |e: &SongEvent| match e.kind {
        EventKind::SliceOn { channel, hit } => Some((channel, hit.note, e.time)),
        EventKind::NoteOn { channel, note, .. } if by_itself(channel) => Some((channel, note, e.time)),
        _ => None,
    };
    song.events.iter().filter(|e| e.time <= sent).filter_map(hit).collect()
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
/// (Tracks that join have had theirs, and those that are gone only go down.)
fn turned(was: &[EventKind], is: &[EventKind], numbers: &Numbers) -> Option<Vec<EventKind>> {
    let counts = |channel: u16, param: Param| {
        !numbers.fresh.contains(&channel) && (goes_down(param) || !numbers.gone.contains(&channel))
    };
    let knob = |kind: &EventKind| match *kind {
        EventKind::Param { param, value, channel } if counts(channel, param) => Some(((channel, param), value)),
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
    // (without a track's name it turns every kit and every tape, those with their own too)
    let shared: HashSet<Param> = moved.iter().map(|k| k.1).filter(|p| stands.contains_key(&(0, *p))).collect();
    let mut told = HashSet::new();
    let mut tell = |kind: &EventKind| match *kind {
        EventKind::Param { param, channel, .. } => {
            let k = (channel, param);
            (moved.contains(&k) || whole.contains(&channel) && knob(kind).is_some() || shared.contains(&param)) && told.insert(k)
        }
        _ => false,
    };
    let mut now: Vec<EventKind> = is.iter().rev().filter(|kind| tell(kind)).cloned().collect();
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
        && old.mix.words_wait == new.mix.words_wait
        && !takes(old)
        && !takes(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;
    /// A pad that is held throughout, with all that is free-running, and a line.
    const SONG: &str = "bpm 120\ntail 1\ntrack pad gain=0.5 reverb_send=0.4\nC3:16\ntrack line gain=0.5\n(A4:1)x16\n";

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

    /// Two people may have called their tracks the same: neither is struck again when
    /// something else changes.
    #[test]
    fn two_tracks_of_one_name_go_on() {
        let old = SONG.replace("track line", "track pad gain=0.3\nG3:16\ntrack line");
        let new = old.replace("(A4:1)x16", "(A4:1)x8 (E5:1)x8");
        let (plain, turned) = (play(&old, None, 5.0).0, play(&old, Some(&new), 5.0).0);
        let changed = plain.iter().zip(&turned).position(|(a, b)| a != b).expect("the new notes are heard");
        assert!((4.0..4.01).contains(&(changed as f64 / RATE)), "at {} s", changed as f64 / RATE);
    }

    /// A held note that is gone ends, a new one begins, and one that only lasts
    /// longer is not struck again.
    #[test]
    fn held_notes_come_and_go() {
        let alone = "bpm 120\ntail 1\ntrack pad\nC3:16\nautomate reverb_wet\n0\n";
        let end = |new: &str| level(&play(alone, Some(new), 5.0).0[(4.5 * RATE) as usize..]);
        let holds = end(alone);
        assert!(end(&alone.replace("C3:16", "C3:1 R:14 C3:1")) < holds - 40.0, "it sounds on");
        assert!((end(&alone.replace("C3:16", "G3:16")) - holds).abs() < 6.0, "the new one is missing");
        let longer = play(alone, Some(&alone.replace("C3:16", "C3:20")), 5.0).0;
        assert!(longer == play(alone, None, 5.0).0, "it was struck again");
    }

    /// A word that is being sung goes on until the next one, wherever that is by now.
    #[test]
    fn a_held_word_waits_for_the_next() {
        let old = "bpm 120\ntail 1\ntrack v vox\nA2:8=OW A2:2=S-AA\n";
        let new = old.replace("A2:8", "A2:12");
        let written = play(&new, None, 5.0).0;
        assert!(play(old, None, 5.0).0 != written);
        assert!(play(old, Some(&new), 5.0).0 == written, "it closed for a word that has moved");
        // (and in time for one that comes sooner, all but a sample)
        let sooner = play(&new, Some(old), 5.0).0;
        let written = play(old, None, 5.0).0;
        let closing = (3.75 * RATE) as usize..(3.89 * RATE) as usize;
        let apart: Vec<f32> = closing.clone().map(|n| sooner[n] - written[n]).collect();
        let (apart, loud) = (level(&apart), level(&written[closing]));
        assert!(apart < loud - 20.0, "it closes otherwise: {apart} dB apart at {loud} dB");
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

    /// One without a track's name turns every kit, and a kit that has its own keeps it.
    #[test]
    fn a_kits_own_knob_stays_its_own() {
        let text = |all: f32, own: f32| {
            format!("{SONG}track beat kit=909\n(BD:1)x16\nautomate bd_decay\n{all}\nautomate beat.bd_decay\n{own}\n")
        };
        let told = |new: &str| -> Vec<(bool, f32)> {
            let decay = |e: &EventKind| match *e {
                EventKind::Param { param: Param::BdDecay, value, channel } => Some((channel == 0, value)),
                _ => None,
            };
            between(&text(0.5, 0.7), new, 2.1).unwrap().now.iter().filter_map(decay).collect()
        };
        assert_eq!(told(&text(0.6, 0.7)), [(true, 0.6), (false, 0.7)]);
        assert_eq!(told(&text(0.5, 0.8)), [(true, 0.5), (false, 0.8)]);
        assert!(told(&text(0.5, 0.7)).is_empty());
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
            ("(A4:1)x16", "(A4:1)x16\ntrack bells modal=bar\nR:8 C6:1\nbus high tracks=bells gain=0.5"),
        ] {
            let with = play(SONG, Some(&SONG.replace(old, new)), 5.0).0;
            let (at, end) = ((3.99 * RATE) as usize, (4.5 * RATE) as usize);
            let off = alone[..at].iter().zip(&with).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 1e-4, "{new}: the others have moved by {off}");
            let more: Vec<f32> = alone[at..end].iter().zip(&with[at..end]).map(|(a, b)| b - a).collect();
            assert!(level(&more) > -50.0, "{new}: it isn't heard: {} dB", level(&more));
        }
    }

    /// A track that is gone is silent, whatever holds its sound: a bow, a frame that has
    /// been caught. And so is a note that is gone.
    #[test]
    fn what_is_gone_is_silent() {
        const BARE: &str = "bpm 120\ntail 1\nautomate reverb_wet\n0\ntrack line gain=0.0\n(A4:1)x16\n";
        for track in [
            "track solo violin\nA4:16\n",
            "track pad\nC3:16\nautomate pad.spec_freeze\n0 >0.25 1\n",
            "track organ additive gain=0.5\nC3:16\n",
        ] {
            let after = |new: &str| level(&play(&format!("{BARE}{track}"), Some(new), 4.0).0[(3.5 * RATE) as usize..]);
            let (stays, gone) = (after(&format!("{BARE}{track}")), after(BARE));
            assert!(stays > -50.0 && gone < stays - 40.0, "{track}{stays} dB, then {gone}");
        }
        // ...and it fades: no step where the bow was
        let bow = format!("{BARE}track solo violin\nA4:16\n");
        let (on, off) = (play(&bow, None, 2.2).0, play(&bow, Some(BARE), 2.2).0);
        let at = (2.1 * RATE) as usize;
        let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step(&off[at - 5..at + 50]) < 1.5 * step(&on[at - 4800..at]), "it clicks");
    }

    /// The first kit is the one a player's pads play, whether the song has it or not.
    #[test]
    fn the_pads_stay_when_the_drums_go() {
        let drums = format!("{SONG}track drums kit=909 gain=0.5\n(BD:1)x16\n");
        let turn = between(&drums, SONG, 2.1).unwrap();
        assert!(!turn.now.iter().any(|e| matches!(e, EventKind::Param { .. })), "{:?}", turn.now);
        // ...nor when their bus goes too; but what held their sound lets go
        let more = format!("{drums}automate drums.stutter\n16\nbus low tracks=drums gain=0.5\n");
        let turn = between(&more, SONG, 2.1).unwrap();
        assert!(matches!(turn.now[..], [EventKind::Param { param: Param::Stutter, value, .. }] if value == 0.0), "{:?}", turn.now);
    }

    /// A kit that joins has the panel's knobs where a player has turned them, unless a
    /// text turns them.
    #[test]
    fn a_kit_that_joins_follows_the_panel() {
        let old = "bpm 120\ntail 1\ntrack drums kit=909\nR:16\n";
        let new = format!("{old}track more kit=909\n(BD:1)x16\n");
        let bass_drum = |new: &str| {
            let mut turn = between(old, new, 2.1).expect("a kit can join");
            let mut vm = VoiceManager::new(RATE as f32, 10);
            let mut player = Player::cut_in(&mut vm, song(old), 0.0);
            Param::BdLevel.apply(&mut vm, 0.0);
            let mut out = Vec::new();
            for _ in 0..(4.0 * RATE) as usize {
                if turn.at == player.frame() {
                    turn.take_over(&mut player, &mut vm);
                }
                player.step(&mut vm);
                out.push(vm.render_next().0);
            }
            level(&out[(2.4 * RATE) as usize..])
        };
        let (by_hand, by_text) = (bass_drum(&new), bass_drum(&format!("{new}automate bd_level\n1\n")));
        assert!(by_hand < by_text - 40.0, "{by_hand} dB with the knob down, {by_text} dB where the text turns it up");
    }

    /// An insert that a track never had comes in while its note is held.
    #[test]
    fn a_first_insert_comes_in_under_a_held_note() {
        let (plain, with) = (SONG, SONG.replace("track pad gain=0.5", "track pad gain=0.5 eq_low=-12 comp=-20 dist=0.2"));
        let turn = between(plain, &with, 2.1).unwrap();
        assert!(turn.strips.len() == 1 && !turn.now.iter().any(|e| matches!(e, EventKind::NoteOn { .. })), "{:?}", turn.now);
        let (a, b) = (play(plain, None, 3.0).0, play(plain, Some(&with), 3.0).0);
        assert!(a[(2.5 * RATE) as usize..] != b[(2.5 * RATE) as usize..], "it isn't heard");
    }

    /// What a lane asks for now is built beside the engine, whether it asked for it before
    /// or not; and what it asks for later isn't heard before.
    #[test]
    fn inserts_are_built_beside_it() {
        let lane = |knob: &str, steps: &str| format!("{SONG}bus mix gain=1\nautomate {knob}\n{steps}\n");
        for (knob, old, new) in [
            ("pad.comp", "0 >8 -20", "0 >3 -20"),
            ("pad.stutter", "0 >8 16", "0 >3 16"),
            ("pad.stereo", "1", "1 >3 0.5"),
            ("reverse", "0", "0 >3 4"),
            ("mix.tape_stop", "0", "0 >3 2"),
        ] {
            let turn = between(&lane(knob, old), &lane(knob, new), 2.1).unwrap_or_else(|| panic!("{knob}"));
            let [(channel, Some(strip))] = &turn.strips[..] else { panic!("{knob}: {} strips", turn.strips.len()) };
            assert_eq!(*channel == 0, !knob.starts_with("pad"), "{knob}");
            assert!(strip.has_built(), "{knob}: nothing is there");
        }
        let plain = play(SONG, None, 4.0).0;
        for knob in ["tape_stop", "pad.tape_stop", "pad.stutter"] {
            let later = format!("{SONG}automate {knob}\n>12 3\n");
            assert!(play(SONG, Some(&later), 4.0).0 == plain, "{knob} is heard before its time");
        }
    }

    /// A second glitch on a strip that has one already is built beside it, too.
    #[test]
    fn a_second_glitch_comes_along() {
        let one = format!("{SONG}automate pad.stutter\n16\n");
        let turn = between(&one, &format!("{one}automate pad.tape_stop\n2\n"), 2.1).unwrap();
        let (mut here, mut there) = (crate::glitch::Glitch::new(RATE as f32), crate::glitch::Glitch::new(RATE as f32));
        here.set_stutter(16.0);
        here.set_tape_stop(0.0);
        assert!(here.stages() == [true, false, false], "it is built for nothing");
        there.set_tape_stop(2.0);
        here.take_missing(&mut there);
        assert!(turn.strips.len() == 1 && here.stages() == [true, false, true]);
    }

    /// A bounce is another recording each time the text is read, and the same track all
    /// the same. Moved while it plays, it needs a pre-roll.
    #[test]
    fn a_recording_plays_on() {
        const TAPE: &str = "bpm 120\ntail 1\ntrack pad gain=0.5\nC3:8\nbounce b from 0..8 tracks=pad\ntrack tape sample=@b\nR:2 C4:6\n";
        let turn = between(TAPE, &TAPE.replace("gain=0.5", "gain=0.4"), 2.1);
        assert!(turn.is_none(), "it is another sound");
        let turn = between(TAPE, &format!("{TAPE}track more modal=bar\nR:8 A4:1\n"), 2.1).expect("the tape is the same");
        assert!(turn.now.iter().all(|e| matches!(e, EventKind::Param { .. } | EventKind::Clock { .. })), "{:?}", turn.now);
        assert!(between(TAPE, &TAPE.replace("R:2 C4:6", "R:1 C4:7"), 2.1).is_none());
        // (a short hit is heard the next time it comes)
        let hits = TAPE.replace("R:2 C4:6", "(C4:0.25)x32");
        assert!(between(&hits, &hits.replace("(C4:0.25)x32", "(D4:0.25)x32"), 2.1).is_some());
    }

    /// A hit that plays to its end by itself, and a slice, end when they are taken out;
    /// another one on the same key plays on.
    #[test]
    fn a_hit_that_is_taken_out_ends() {
        // (the pad itself is heard from second 4 on; and no room, which would ring on)
        const HEAD: &str = "bpm 120\ntail 1\ntrack pad gain=1\nR:8 C3:8\nbounce b from 8..16 tracks=pad\n";
        let end = |old: &str, new: &str| {
            let whole = |tape: &str| format!("{HEAD}{tape}\nautomate reverb_wet\n0\n");
            level(&play(&whole(old), Some(&whole(new)), 3.0).0[(2.5 * RATE) as usize..])
        };
        let ends = |with: &str, without: &str| {
            let (holds, gone, never) = (end(with, with), end(with, without), end(without, without));
            let all = format!("{holds} dB, {gone} dB once it is taken out, {never} dB if it was never there");
            assert!(holds > -60.0 && gone < holds - 40.0, "{with}: {all}");
            holds
        };
        let hit = "track tape sample=@b mode=oneshot\nR:2 C4:0.25 R:1";
        let one = ends(hit, &hit.replace("C4", "R"));
        let left = end(&hit.replace("R:1", "R:0.75 C4:0.25"), hit);
        assert!((left - one).abs() < 0.5, "the other one went too: {left} dB, alone it has {one} dB");
        ends("track tape sample=@b slice=2\nR:2 0:4", "track tape sample=@b slice=2\nR:6");
    }

    /// Gone and back again it is the same track; and more than a few that are gone
    /// need a new engine to clear up.
    #[test]
    fn a_track_comes_back() {
        let (mut plays, mut without) = (song(SONG), song("bpm 120\ntail 1\ntrack pad gain=0.5 reverb_send=0.4\nC3:16\n"));
        let numbers = super::super::numbers::settle(&plays, &mut without).unwrap();
        assert_eq!((numbers.fresh.len(), &numbers.gone[..]), (0, &[2][..]));
        plays = without;
        let mut back = song(SONG);
        let numbers = super::super::numbers::settle(&plays, &mut back).unwrap();
        assert!(numbers.fresh.is_empty() && numbers.gone.is_empty());
        // (so is one whose fader nobody mentions)
        let bare = SONG.replace("track line gain=0.5", "track line");
        let turn = between(SONG, &bare, 2.1).unwrap();
        assert!(matches!(turn.now[..], [EventKind::Param { param: Param::TrackGain, value, .. }] if value == 1.0), "{:?}", turn.now);
        for i in 0..60 {
            let mut next = song(&SONG.replace("track line", &format!("track line{i}")));
            match super::super::numbers::settle(&plays, &mut next) {
                Some(numbers) => assert!(numbers.fresh.len() == 1 && next.channels.len() == plays.channels.len() + 1),
                None => return assert!(i > 40, "after {i}"),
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
            // (it plays, and would jump to the level of the bus)
            ("(A4:1)x16\n", "(A4:1)x16\nbus all tracks=pad,line gain=0.1\n"),
            // (it is over by then)
            ("C3:16\ntrack line gain=0.5\n(A4:1)x16", "C3:1\ntrack line gain=0.5\nA4:1"),
        ] {
            assert!(between(SONG, &SONG.replace(old, new), 2.1).is_none(), "{new}");
        }
        // (only the pedal holds the note that is gone)
        let pedal = SONG.replace("C3:16", "C3:1 R:15") + "automate pedal\n1\n";
        assert!(between(&pedal, &pedal.replace("C3:1", "D3:1"), 2.1).is_none());
        // (or would, once it is let go)
        let down = SONG.to_string() + "automate pedal\n1\n";
        assert!(between(&down, &down.replace("C3:16", "D3:16"), 2.1).is_none());
        assert!(between(&pedal, &pedal, 2.1).is_some());
        // (the voice box is told once how its words end)
        let words = SONG.to_string() + "track v vox\nA2:16=OW\n";
        assert!(between(&words, &words.replace("v vox", "v vox words=wait"), 2.1).is_none());
        assert!(between(&words, &words, 2.1).is_some());
    }
}

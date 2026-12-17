// The tracks of a new text, by the numbers they have in the engine that plays.
//
// A track's number is its channel: its patch, its instrument and its strip are
// there. Reading a text gives them out from the top, so one more track in front
// gives all the others new ones. Here a track that is what it was keeps its number. One
// that is new, or has another sound, gets a number that nobody had. And one that is
// gone keeps its own and is silent: its last notes ring out, and if it comes back it
// is still there.

use crate::drums::{kit_channel, kit_for_channel, MAX_KITS};
use crate::granular::GRAN_SEND_CHANNEL;
use crate::keys::TWIN;
use crate::physical::{instrument_for_channel, INSTRUMENT_CHANNEL_BASE, MAX_INSTRUMENTS};
use crate::sampler::{slot_for_channel, MAX_SLOTS, SAMPLER_CHANNEL_BASE};
use crate::song::{EventKind, Need, Param, Song, SongEvent};
use crate::voice_manager::{bus_for_channel, VoiceManager, BUS_CHANNEL_BASE, MAX_BUSES, MIX_CHANNEL};
use crate::vox::VOX_CHANNEL;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// With more tracks than this that nobody plays any more, a new engine clears up.
const GONE: usize = 16;

#[derive(Default)]
pub(super) struct Numbers {
    /// From the channels of the text to those of the engine.
    pub of: HashMap<u16, u16>,
    /// Those that the engine doesn't have yet, and those that nothing plays now.
    pub fresh: Vec<u16>,
    pub gone: Vec<u16>,
    /// The buses have other tracks on them.
    rewired: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Card,
    Instrument,
    Slot,
    Kit,
    Bus,
}

/// None: this channel is always the same one.
fn kind(channel: u16) -> Option<Kind> {
    if matches!(channel, 0 | VOX_CHANNEL | MIX_CHANNEL | GRAN_SEND_CHANNEL) {
        None
    } else if instrument_for_channel(channel).is_some() {
        Some(Kind::Instrument)
    } else if slot_for_channel(channel).is_some() {
        Some(Kind::Slot)
    } else if kit_for_channel(channel).is_some() {
        Some(Kind::Kit)
    } else if bus_for_channel(channel).is_some() {
        Some(Kind::Bus)
    } else {
        Some(Kind::Card)
    }
}

/// Give the tracks of `new` the numbers they have in `old`, the song of the engine that
/// plays. None: `new` differs in what is there only once.
pub(super) fn settle(old: &Song, new: &mut Song) -> Option<Numbers> {
    let mut of = HashMap::new();
    for (name, channel) in &new.tracks {
        let was = old.tracks.iter().find(|t| t.0 == *name).map(|t| t.1);
        if let Some(was) = was.filter(|&was| kind(was) == kind(*channel) && !of.values().any(|c| *c == was)) {
            of.entry(*channel).or_insert(was);
        }
    }
    let (before, after) = (About::of(old), About::of(new));
    // (what listens to a track that is new is new too, and so on)
    loop {
        let same = |n: u16, o: u16| {
            let knobs = |about: &About, c| about.knobs.get(&c).cloned().unwrap_or_default();
            after.channel(n, |c| number(&of, c)) == before.channel(o, Some)
                && knobs(&before, o).is_subset(&knobs(&after, n))
        };
        let other: Vec<u16> = of.iter().filter(|(n, o)| !same(**n, **o)).map(|(n, _)| *n).collect();
        if other.is_empty() {
            break;
        }
        for n in &other {
            of.remove(n);
        }
    }
    let once = [0, VOX_CHANNEL, MIX_CHANNEL, GRAN_SEND_CHANNEL];
    let routes = |song: &Song, of: &dyn Fn(u16) -> Option<u16>| -> Vec<_> {
        song.mix.routes.iter().map(|r| (r.dest, of(r.src), of(r.dst))).collect()
    };
    if once.iter().any(|&c| after.channel(c, |c| number(&of, c)) != before.channel(c, Some))
        || routes(new, &|c| number(&of, c)) != routes(old, &Some)
    {
        return None;
    }

    let mut next: BTreeMap<Kind, usize> = BTreeMap::new();
    for &(_, channel) in &old.tracks {
        let i = kit_for_channel(channel).or(bus_for_channel(channel));
        if let (Some(kind), Some(i)) = (kind(channel), i) {
            let free = next.entry(kind).or_default();
            *free = (*free).max(i + 1);
        }
    }
    let mut fresh = Vec::new();
    for &(_, channel) in &new.tracks {
        let Some(kind) = kind(channel).filter(|_| !of.contains_key(&channel)) else { continue };
        let free = next.entry(kind).or_insert(match kind {
            Kind::Card => old.channels.len(),
            Kind::Instrument => old.instruments.len(),
            Kind::Slot => old.samplers.len(),
            // (the first board is the panel's)
            Kind::Kit => 1,
            Kind::Bus => 0,
        });
        let i = *free;
        *free += 1;
        let (at, all) = match kind {
            Kind::Card => (i as u16 + 1, usize::from(u8::MAX)),
            Kind::Instrument => (INSTRUMENT_CHANNEL_BASE + i as u16, MAX_INSTRUMENTS),
            Kind::Slot => (SAMPLER_CHANNEL_BASE + i as u16, MAX_SLOTS),
            Kind::Kit => (kit_channel(i.min(MAX_KITS - 1)), MAX_KITS),
            Kind::Bus => (BUS_CHANNEL_BASE + i as u16, MAX_BUSES),
        };
        if i >= all {
            return None;
        }
        of.insert(channel, at);
        fresh.push(at);
    }
    let stays: BTreeSet<u16> = of.values().copied().collect();
    let mut gone: Vec<u16> = old.tracks.iter().map(|t| t.1).filter(|&c| kind(c).is_some() && !stays.contains(&c)).collect();
    gone.sort_unstable();
    gone.dedup();
    // (a hand on the keyboard stays on the track it is on)
    let twin = |song: &Song, channels: &[u16]| song.tracks.iter().any(|t| channels.contains(&t.1) && t.0.ends_with(TWIN));
    let mut numbers = Numbers { of, fresh, gone, rewired: false };
    renumber(old, new, &numbers);
    let wires = |song: &Song| -> BTreeSet<(u16, u16)> {
        song.mix.buses.iter().flat_map(|(bus, on)| on.iter().map(|c| (*c, *bus))).collect()
    };
    numbers.rewired = wires(old) != wires(new);
    (numbers.gone.len() <= GONE && !twin(new, &numbers.fresh) && !twin(old, &numbers.gone)).then_some(numbers)
}

impl Numbers {
    /// An engine with the tracks of `new` that are fresh, and its buses, to join the one
    /// that plays.
    pub fn joining(&self, new: &Song, sample_rate: f32) -> Option<Box<VoiceManager>> {
        (self.rewired || !self.fresh.is_empty()).then(|| Box::new(VoiceManager::joining(new, &self.fresh, sample_rate)))
    }
}

/// `channel` in the engine. None: it has none there yet.
fn number(of: &HashMap<u16, u16>, channel: u16) -> Option<u16> {
    if kind(channel).is_none() { Some(channel) } else { of.get(&channel).copied() }
}

/// What a song says about each of its channels.
struct About<'a> {
    song: &'a Song,
    needs: BTreeSet<(Need, u16)>,
    /// The knobs it turns there, at any time.
    knobs: HashMap<u16, HashSet<Param>>,
}

impl<'a> About<'a> {
    fn of(song: &'a Song) -> Self {
        let mut knobs: HashMap<u16, HashSet<Param>> = HashMap::new();
        for e in &song.events {
            if let EventKind::Param { param, channel, .. } = e.kind {
                knobs.entry(channel).or_default().insert(param);
            }
        }
        About { song, needs: song.needs(), knobs }
    }

    /// All that an engine is given for `channel` before it plays, in words. The tracks
    /// it listens to go by `number`.
    fn channel(&self, channel: u16, number: impl Fn(u16) -> Option<u16>) -> String {
        let (song, mix) = (self.song, &self.song.mix);
        let mut all: Vec<String> = Vec::new();
        if kind(channel) == Some(Kind::Card) {
            all.push(format!("{:?}", song.channels.get(channel as usize - 1)));
        }
        if let Some(it) = instrument_for_channel(channel).and_then(|i| song.instruments.get(i)) {
            all.push(format!("{:?} {:?}", it.kind, it.excite.map(&number)));
        }
        if let Some(slot) = slot_for_channel(channel).and_then(|i| song.samplers.get(i)) {
            all.push(format!("{:?} {:?}", Arc::as_ptr(&slot.data), slot.cfg));
        }
        let own = |c: u16| c == channel;
        for (_, key) in mix.duck_keys.iter().filter(|k| own(k.0)) {
            all.push(format!("{:?} {:?} {:?} {:?}", number(key.channel), key.filter, key.depth, key.band));
        }
        all.extend(mix.shapers.iter().filter(|s| own(s.0)).map(|s| format!("{:?}", s.1)));
        all.extend(mix.spec_sources.iter().filter(|s| own(s.0)).map(|s| format!("{:?}", number(s.1))));
        all.extend(mix.gran_pitches.iter().filter(|g| own(g.0)).map(|g| format!("{:?}", g.1)));
        all.extend(mix.bodies.iter().filter(|b| own(b.0)).map(|b| format!("{:?} {:?}", b.1, b.2)));
        all.extend(mix.macros.iter().filter(|m| own(m.0)).map(|m| format!("{:?}", m.1)));
        all.extend(mix.worn.iter().filter(|w| own(w.0)).map(|w| format!("{:?}", w.1)));
        for r in mix.routes.iter().filter(|r| own(r.src) || own(r.dst)) {
            all.push(format!("{:?} {:?} {:?}", r.dest, number(r.src), number(r.dst)));
        }
        let lists = [&mix.duck_lists, &mix.first_kits, &mix.glide_from_any];
        all.push(format!("{:?}", lists.map(|list| list.contains(&channel))));
        all.extend(self.needs.iter().filter(|n| own(n.1)).map(|n| format!("{:?}", n.0)));
        if channel == MIX_CHANNEL {
            all.push(format!("{}", mix.buses.iter().any(|b| own(b.0))));
        }
        all.join("\n")
    }
}

/// Rewrite `new` by these numbers, and leave the tracks that are gone their places.
fn renumber(old: &Song, new: &mut Song, numbers: &Numbers) {
    let to = |c: &mut u16| *c = numbers.of.get(c).copied().unwrap_or(*c);
    let gone = |c: u16| numbers.gone.contains(&c);
    let mut places: Vec<(u16, u16)> = numbers.of.iter().map(|(n, o)| (*o, *n)).filter(|p| numbers.fresh.contains(&p.0)).collect();
    places.sort_unstable();
    let (mut channels, mut instruments, mut samplers) = (old.channels.clone(), old.instruments.clone(), old.samplers.clone());
    for (_, n) in places {
        match kind(n) {
            Some(Kind::Card) => channels.push(new.channels[n as usize - 1]),
            Some(Kind::Instrument) => {
                let mut it = new.instruments[instrument_for_channel(n).unwrap()].clone();
                it.excite.iter_mut().for_each(to);
                instruments.push(it);
            }
            Some(Kind::Slot) => samplers.push(new.samplers[slot_for_channel(n).unwrap()].clone()),
            _ => {}
        }
    }
    (new.channels, new.instruments, new.samplers) = (channels, instruments, samplers);
    new.tracks.iter_mut().for_each(|t| to(&mut t.1));
    new.tracks.extend(old.tracks.iter().filter(|t| gone(t.1)).cloned());
    new.events.iter_mut().filter_map(|e| e.kind.channel_mut()).for_each(to);
    // (its knobs go on, so that it is known where they stand if it comes back)
    let last = new.events.last().map_or(0.0, |e| e.time);
    let its_knob = |e: &&SongEvent| matches!(e.kind, EventKind::Param { channel, .. } if gone(channel)) && e.time <= last;
    new.events.extend(old.events.iter().filter(its_knob).cloned());
    new.events.sort_by(|a, b| a.time.total_cmp(&b.time));

    let (mix, was) = (&mut new.mix, &old.mix);
    mix.duck_keys.iter_mut().for_each(|k| {
        to(&mut k.0);
        to(&mut k.1.channel);
    });
    mix.duck_keys.extend(was.duck_keys.iter().filter(|k| gone(k.0)).cloned());
    mix.shapers.iter_mut().for_each(|s| to(&mut s.0));
    mix.shapers.extend(was.shapers.iter().filter(|s| gone(s.0)).cloned());
    mix.routes.iter_mut().for_each(|r| {
        to(&mut r.src);
        to(&mut r.dst);
    });
    mix.routes.extend(was.routes.iter().filter(|r| gone(r.src) || gone(r.dst)));
    mix.spec_sources.iter_mut().for_each(|s| {
        to(&mut s.0);
        to(&mut s.1);
    });
    mix.spec_sources.extend(was.spec_sources.iter().filter(|s| gone(s.0)));
    mix.gran_pitches.iter_mut().for_each(|g| to(&mut g.0));
    mix.gran_pitches.extend(was.gran_pitches.iter().filter(|g| gone(g.0)).cloned());
    mix.bodies.iter_mut().for_each(|b| to(&mut b.0));
    mix.bodies.extend(was.bodies.iter().filter(|b| gone(b.0)).cloned());
    mix.macros.iter_mut().for_each(|m| to(&mut m.0));
    mix.macros.extend(was.macros.iter().filter(|m| gone(m.0)).cloned());
    mix.worn.iter_mut().for_each(|w| to(&mut w.0));
    mix.worn.extend(was.worn.iter().filter(|w| gone(w.0)));
    for (list, was) in [
        (&mut mix.duck_lists, &was.duck_lists),
        (&mut mix.first_kits, &was.first_kits),
        (&mut mix.glide_from_any, &was.glide_from_any),
    ] {
        list.iter_mut().for_each(to);
        list.extend(was.iter().filter(|c| gone(**c)));
    }
    for (bus, members) in &mut mix.buses {
        to(bus);
        members.iter_mut().for_each(to);
        let had = was.buses.iter().filter(|b| b.0 == *bus).flat_map(|b| &b.1);
        members.extend(had.filter(|c| gone(**c)));
    }
    mix.buses.extend(was.buses.iter().filter(|b| gone(b.0)).map(|b| (b.0, b.1.iter().copied().filter(|&c| gone(c)).collect())));
}

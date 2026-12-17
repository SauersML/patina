// The keyboard plays a track's sound: `patina --play x.song --keys growl`, or
// one of several, to be chosen while playing: `--keys growl,piano`.
//
// On the track itself, the song and the hands would steal from each other: the
// song's note-off ends a held key of the same pitch, and a mono, guitar or
// violin track has one voice (or one pair of hands) for both. So the track gets
// a twin: the same sound on a channel of its own, through a strip with the same
// settings, bus, duck and lanes, and none of the song's notes. The twin is
// built with the song, before the audio starts. A bounce never has one.

use crate::drums::{kit_channel, kit_for_channel, MAX_KITS};
use crate::physical::{instrument_for_channel, InstrumentKind, INSTRUMENT_CHANNEL_BASE, MAX_INSTRUMENTS};
use crate::sampler::{slot_for_channel, MAX_SLOTS, SAMPLER_CHANNEL_BASE};
use crate::song::{dispatch, EventKind, Param, Song, SongEvent};
use crate::voice_manager::{bus_for_channel, VoiceManager, MIX_CHANNEL};
use crate::vox::VOX_CHANNEL;
use crate::xmod::Dest;

/// A sound within the keyboard's reach.
#[derive(Clone, PartialEq)]
pub struct Offer {
    /// The track's name.
    pub name: String,
    pub channel: u16,
    /// What a player should know about this sound.
    pub caution: Option<&'static str>,
}

/// What a twin's name has behind its track's.
pub(crate) const TWIN: &str = " (keys)";

/// A track's sound for the keyboard, waiting for its song to be set up on the
/// engine.
pub struct Sound {
    pub offer: Offer,
    /// What the song sets at its downbeat. A key may come sooner.
    downbeat: Vec<EventKind>,
}

/// The sound of track `name` itself, for a song that plays no notes on it (a
/// lone `track` line, say, without `tuning=`: the keys play equal
/// temperament). The hands have the track to themselves. Before
/// `Player::new`, which takes the song; `Sound::open` comes after it.
pub fn track(song: &Song, name: &str) -> Result<Sound, String> {
    Ok(sound(song, name, find(song, name)?))
}

/// Give track `name` of `song` a twin, and take the twin's sound: for a song
/// that plays the track as well. Before `Player::new`, like `track`.
pub fn twin(song: &mut Song, name: &str) -> Result<Sound, String> {
    let track = find(song, name)?;
    twin_of(song, name, track)
}

/// The twins of several tracks, `growl,piano`, in that order.
pub fn twins(song: &mut Song, names: &str) -> Result<Vec<Sound>, String> {
    let mut tracks: Vec<(&str, u16)> = Vec::new();
    for name in names.split(',').map(str::trim) {
        let track = find(song, name)?;
        if !tracks.contains(&(name, track)) {
            tracks.push((name, track));
        }
    }
    tracks.into_iter().map(|(name, track)| twin_of(song, name, track)).collect()
}

/// Put them all within the keyboard's reach, and the keyboard on the first.
/// After `Player::new`, before the audio starts.
pub fn open(sounds: Vec<Sound>, vm: &mut VoiceManager) {
    let first = sounds.first().map_or(0, |s| s.offer.channel);
    for sound in sounds {
        sound.open(vm);
    }
    vm.play_keys_on(first);
}

fn twin_of(song: &mut Song, name: &str, track: u16) -> Result<Sound, String> {
    let full = |what: &str, max: usize| Err(format!("{name}: the song has all {max} {what} there can be"));
    let channel = if let Some(i) = instrument_for_channel(track) {
        if song.instruments.len() >= MAX_INSTRUMENTS {
            return full("instrument tracks", MAX_INSTRUMENTS);
        }
        let mut spec = song.instruments[i].clone();
        if let InstrumentKind::Piano(piano) = &mut spec.kind {
            // The keys play equal temperament, so its strings stand in it too
            piano.temper = None;
        }
        song.instruments.push(spec);
        INSTRUMENT_CHANNEL_BASE + (song.instruments.len() - 1) as u16
    } else if let Some(i) = slot_for_channel(track) {
        if song.samplers.len() >= MAX_SLOTS {
            return full("sampler tracks", MAX_SLOTS);
        }
        song.samplers.push(song.samplers[i].clone());
        SAMPLER_CHANNEL_BASE + (song.samplers.len() - 1) as u16
    } else if kit_for_channel(track).is_some() {
        let last = song.tracks.iter().filter_map(|t| kit_for_channel(t.1)).max().unwrap_or(0);
        if last + 1 >= MAX_KITS {
            return full("drum kits", MAX_KITS);
        }
        kit_channel(last + 1)
    } else {
        song.channels.push(song.channels[track as usize - 1]);
        song.channels.len() as u16
    };
    song.tracks.push((format!("{name}{TWIN}"), channel));

    // Its lanes and its place on the desk. Not what another track feeds into
    // it, nor what it morphs into: that would be heard with no key down.
    let feeds_itself = song.mix.routes.iter().any(|r| (r.dest, r.src, r.dst) == (Dest::Feed, track, track));
    let left_out = |param: Param| {
        // (on the keys, the piano's pedal is the player's foot, and the wheels
        // are the player's too; and a tape that wanders plays late, which a
        // song makes up for and a hand can't)
        matches!(
            param,
            Param::PnoPedal
                | Param::PitchBendSemis
                | Param::ModWheel
                | Param::SpecMorph
                | Param::TrackWow
                | Param::TrackFlutter
        ) || Dest::of_param(param) == Some(Dest::Feed) && !feeds_itself
    };
    // (nor by a macro)
    if let Some(p) = song.channels.get_mut((channel as usize).wrapping_sub(1)) {
        p.wiring = p.wiring.only(|knob| !left_out(knob));
    }
    let mut events = Vec::with_capacity(song.events.len());
    for event in std::mem::take(&mut song.events) {
        let twins = match event.kind {
            EventKind::Param { param, value, channel: c } if c == track && !left_out(param) => {
                Some(EventKind::Param { param, value, channel })
            }
            EventKind::DuckHit { channel: c } if c == track => Some(EventKind::DuckHit { channel }),
            _ => None,
        };
        let time = event.time;
        events.push(event);
        events.extend(twins.map(|kind| SongEvent { time, kind }));
    }
    song.events = events;
    // (not `glide_from_any`: a player's keys glide from the player's last)
    let mix = &mut song.mix;
    also(&mut mix.duck_keys, track, channel, |k| &mut k.0);
    also(&mut mix.duck_lists, track, channel, |c| c);
    also(&mut mix.first_kits, track, channel, |c| c);
    also(&mut mix.first_kicks, track, channel, |c| c);
    also(&mut mix.macros, track, channel, |m| &mut m.0);
    for (_, wiring) in mix.macros.iter_mut().filter(|m| m.0 == channel) {
        *wiring = wiring.only(|knob| !left_out(knob));
    }
    also(&mut mix.shapers, track, channel, |s| &mut s.0);
    also(&mut mix.routes, track, channel, |r| &mut r.dst);
    also(&mut mix.gran_pitches, track, channel, |g| &mut g.0);
    also(&mut mix.bodies, track, channel, |b| &mut b.0);
    also(&mut mix.worn, track, channel, |w| &mut w.0);
    if let Some(worn) = mix.worn.iter_mut().find(|w| w.0 == channel) {
        worn.1 = 0;
    }
    // Where the track listens to itself, the twin listens to itself
    for (_, key) in mix.duck_keys.iter_mut().filter(|k| k.0 == channel && k.1.channel == track) {
        key.channel = channel;
    }
    for route in mix.routes.iter_mut().filter(|r| (r.src, r.dst) == (track, channel)) {
        route.src = channel;
    }
    mix.routes.retain(|r| r.dst != channel || r.dest != Dest::Feed || r.src == channel);
    for (_, members) in mix.buses.iter_mut().filter(|b| b.1.contains(&track)) {
        members.push(channel);
    }

    Ok(sound(song, name, channel))
}

/// The channel of track `name`, if the keyboard can play it.
fn find(song: &Song, name: &str) -> Result<u16, String> {
    let Some(&(_, track)) = song.tracks.iter().find(|t| t.0 == name) else {
        let names: Vec<&str> = song.tracks.iter().map(|t| t.0.as_str()).collect();
        return Err(format!("{name}: the song has no such track, only {}", names.join(", ")));
    };
    match refusal(song, track) {
        Some(why) => Err(format!("{name}: {why}")),
        None => Ok(track),
    }
}

/// Does what a song does at its downbeat belong to its sounds?
pub(crate) fn is_a_setting(kind: &EventKind) -> bool {
    match kind {
        // (a stutter or a tape stop is a move)
        EventKind::Param { param, .. } => !matches!(param, Param::Stutter | Param::Reverse | Param::TapeStop),
        EventKind::Clock { .. } => true,
        _ => false,
    }
}

fn sound(song: &Song, name: &str, channel: u16) -> Sound {
    let downbeat = song
        .events
        .iter()
        .take_while(|e| e.time <= 0.0)
        .filter(|e| is_a_setting(&e.kind))
        .map(|e| e.kind.clone())
        .collect();
    let piano = instrument_for_channel(channel)
        .is_some_and(|i| matches!(song.instruments[i].kind, InstrumentKind::Piano(_)));
    // On its preset a piano is strung before the audio starts. With one of these
    // knobs turned, each key is strung again at its first note.
    let restrung = song.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Param {
                param: Param::PnoDetune | Param::PnoCorda | Param::PnoDecay | Param::PnoStretch,
                channel: c,
                ..
            } if c == channel || c == 0
        )
    });
    let caution = (piano && restrung).then_some(
        "off its preset, this piano strings each key at its first note: a chord of new ones may crackle",
    );
    Sound { offer: Offer { name: name.to_string(), channel, caution }, downbeat }
}

impl Sound {
    /// Put the keyboard on it, sounding as the song sets it at its downbeat.
    /// After `Player::new`, before the audio starts.
    pub fn open(self, vm: &mut VoiceManager) {
        for kind in &self.downbeat {
            dispatch(vm, kind);
        }
        let channel = self.offer.channel;
        vm.offer_keys(self.offer);
        vm.play_keys_on(channel);
    }
}

/// Why the keyboard can't play a track.
fn refusal(song: &Song, track: u16) -> Option<&'static str> {
    if bus_for_channel(track).is_some() || track == MIX_CHANNEL {
        return Some("a bus has no sound of its own; name one of its tracks");
    }
    if track == VOX_CHANNEL {
        return Some("the voice box sings words, which keys don't have");
    }
    if song.vocals.iter().any(|v| v.channel == track) {
        return Some("a tuned recording runs along with the song; no notes play it");
    }
    if song.events.iter().any(|e| matches!(e.kind, EventKind::SliceOn { channel, .. } if channel == track)) {
        return Some("a slice track is played by slice numbers, not by notes");
    }
    let spec = &song.instruments[instrument_for_channel(track)?];
    if spec.excite.is_some() {
        return Some("another track's sound plays it, not notes");
    }
    match spec.kind {
        InstrumentKind::String => Some("a string can't be played live yet: a new pitch takes too much work at once"),
        InstrumentKind::Section(_) => Some("a string section can't be played live yet: one key let go stops every bow"),
        InstrumentKind::Plate(_) => Some("the metal plate can't be played live yet: each blow takes too much work at once"),
        _ => None,
    }
}

/// Whatever in `list` is said of `track` is said of its twin too.
fn also<T: Clone>(list: &mut Vec<T>, track: u16, twin: u16, channel: fn(&mut T) -> &mut u16) {
    for i in 0..list.len() {
        let mut copy = list[i].clone();
        if *channel(&mut copy) == track {
            *channel(&mut copy) = twin;
            list.push(copy);
        }
    }
}

/// Where one key of the keyboard is.
#[derive(Clone, Copy, Default, PartialEq)]
enum Key {
    #[default]
    Up,
    Down,
    /// Let go, and held by the pedal.
    OnPedal,
}

/// A key that sounds because a player holds it, for an engine that goes on
/// where this one stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldKey {
    pub note: u8,
    /// What it plays: 0, the panel's sound, or an offer's.
    pub channel: u16,
    pub velocity: f32,
    /// Samples since it was pressed.
    pub age: u64,
    /// The key is up, and only the pedal holds its note.
    pub on_pedal: bool,
}

/// Where the player's wheels and pedal stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheels {
    /// The pitch wheel, as a ratio.
    pub bend: f32,
    pub modulation: f32,
    pub pedal: bool,
}

impl Default for Wheels {
    fn default() -> Self {
        Self { bend: 1.0, modulation: 0.0, pedal: false }
    }
}

/// How a key was last pressed.
#[derive(Clone, Copy, Default)]
struct Strike {
    velocity: f32,
    /// The engine's sample.
    at: u64,
    /// Let go since, while the pedal was down, and that is down still. (Also
    /// where the sound has the pedal to itself, as a piano does.)
    on_pedal: bool,
}

/// The keyboard's hands: the channel they play (0, the panel's own sound),
/// the others they could, and for each key the channel it was last pressed on.
pub(crate) struct Hands {
    channel: u16,
    /// What sounds when they play the panel: a block's place (stand.rs), or 0
    /// for its own sound.
    pub panel: u16,
    offers: Vec<Offer>,
    keys: [(u16, Key); 256],
    strikes: [Strike; 256],
    /// The voice box sings the song's words, not the player's.
    pub song_sings: bool,
}

impl Default for Hands {
    fn default() -> Self {
        let (keys, strikes) = ([(0, Key::Up); 256], [Strike::default(); 256]);
        Self { channel: 0, panel: 0, offers: Vec::new(), keys, strikes, song_sings: false }
    }
}

impl Hands {
    pub fn channel(&self) -> u16 {
        self.channel
    }

    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    pub fn offer(&mut self, offer: Offer) {
        self.offers.retain(|o| o.channel != offer.channel);
        self.offers.push(offer);
    }

    /// Whether `channel` is the keyboard's: the panel's, or one on offer.
    pub fn own(&self, channel: u16) -> bool {
        channel == 0 || crate::stand::place(channel).is_some() || self.offers.iter().any(|o| o.channel == channel)
    }

    /// The next keys play `channel`, if it is the keyboard's. The keys that
    /// are down stay where they are.
    pub fn play_on(&mut self, channel: u16) {
        if self.own(channel) && crate::stand::place(channel).is_none() {
            self.channel = channel;
        }
    }

    /// `note` goes down at sample `now`: the channel it plays, and the one it
    /// played before.
    pub fn press(&mut self, note: u8, velocity: f32, now: u64) -> (u16, u16) {
        self.strikes[note as usize] = Strike { velocity, at: now, on_pedal: false };
        let channel = if self.channel == 0 { self.panel } else { self.channel };
        let key = &mut self.keys[note as usize];
        let before = key.0;
        *key = (channel, Key::Down);
        (channel, before)
    }

    /// `note` goes up, onto the pedal if that is `down` and `waits` says its
    /// channel needs it: the channel whose note ends now.
    pub fn lift(&mut self, note: u8, down: bool, waits: impl Fn(u16) -> bool) -> Option<u16> {
        let key = &mut self.keys[note as usize];
        self.strikes[note as usize].on_pedal |= down && key.1 == Key::Down;
        if down && waits(key.0) {
            if key.1 == Key::Down {
                key.1 = Key::OnPedal;
            }
            return None;
        }
        key.1 = Key::Up;
        Some(key.0)
    }

    /// The pedal goes up: the channel whose `note` it held until now.
    pub fn off_pedal(&mut self, note: u8) -> Option<u16> {
        self.strikes[note as usize].on_pedal = false;
        let key = &mut self.keys[note as usize];
        (key.1 == Key::OnPedal).then(|| {
            key.1 = Key::Up;
            key.0
        })
    }

    /// Whether `note` is down, or held by the pedal, on a track's sound. (The
    /// panel's own notes are the voice cards' to tell.)
    pub fn holds(&self, note: u8) -> bool {
        let (channel, key) = self.keys[note as usize];
        channel != 0 && key != Key::Up
    }

    /// `note`, if a finger or the pedal holds it at sample `now`.
    pub fn held(&self, note: u8, now: u64) -> Option<HeldKey> {
        let (channel, key) = self.keys[note as usize];
        let Strike { velocity, at, on_pedal } = self.strikes[note as usize];
        (key == Key::Down || on_pedal).then(|| HeldKey { note, channel, velocity, age: now - at, on_pedal })
    }

    /// Take over the keys that play a block from the hands on another engine, with
    /// the blocks (`Stand::take_over`). It is sample `now` here and `theirs` there.
    pub fn take_over(&mut self, other: &Hands, now: u64, theirs: u64) {
        self.panel = other.panel;
        for note in 0..self.keys.len() {
            if crate::stand::place(other.keys[note].0).is_some() {
                self.keys[note] = other.keys[note];
                let strike = other.strikes[note];
                self.strikes[note] = Strike { at: now.saturating_sub(theirs - strike.at), ..strike };
            }
        }
    }

    /// No key is down any more.
    pub fn let_go(&mut self) {
        self.keys.iter_mut().for_each(|key| key.1 = Key::Up);
        self.strikes = [Strike::default(); 256];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{parse_song_text, Player};

    /// One track of every kind the keys can play, dressed on the desk in
    /// different ways.
    const SONG: &str = "\
bpm 120
automate reverb_wet
  0
track beat kit=909
  BD:1
bounce boom from 0..1 tracks=beat
track growl additive add_tilt=1.2 release=0.05 dist=0.2 pan=-0.3 duck=0.6 duck_from=beat
  A2:1
automate growl.add_comb_depth
  0.8
track bells modal=bell shape=x.x. pan=0.4
  A4:1
track lead stereo=1.5
  A3:1
automate lead.mono
  1
automate lead.release
  0.05
track tape sample=@boom root=A3 release=0.05
  A3:1
track steel guitar
  E4:1
track fiddle violin=strad
  A4:1
track grand piano
  A3:1
bus band tracks=growl,lead gain=0.5
";
    /// One of every kind they can't.
    const CANT: &str = "\
bpm 120
track beat kit=909
  BD:1
bounce boom from 0..1 tracks=beat
track wire string
  A2:1
track celli cello players=2
  A2:1
track folk violin
  A4:1
track gong plate
  A2:1
track wet modal=plate excite=beat
  A2:1
track cuts sample=@boom slice=4
  >4 0
track robot vox
  A2:1=AA1
bus band tracks=wire
";
    const DUET: &str = "\
bpm 120
automate reverb_wet
  0
track growl additive release=0.05
  A2:1
track lead
  A3:1
automate lead.mono
  1
automate lead.release
  0.05
";
    const KINDS: [(&str, u8); 8] = [
        ("growl", 45),
        ("bells", 69),
        ("lead", 57),
        ("tape", 57),
        ("steel", 64),
        ("fiddle", 69),
        ("grand", 57),
        ("beat", 36),
    ];

    fn stage(song: &str, name: &str) -> (VoiceManager, Player, u16) {
        let mut song = parse_song_text(song).unwrap();
        let track = song.tracks.iter().find(|t| t.0 == name).unwrap().1;
        let twin = twin(&mut song, name).unwrap();
        let mut vm = VoiceManager::new(48_000.0, 10);
        let player = Player::new(&mut vm, song);
        twin.open(&mut vm);
        (vm, player, track)
    }

    fn hear(vm: &mut VoiceManager, seconds: f32) -> Vec<(f32, f32)> {
        (0..(seconds * 48_000.0) as usize).map(|_| vm.render_next()).collect()
    }

    fn peak(x: &[(f32, f32)]) -> f32 {
        x.iter().fold(0.0, |p, s| p.max(s.0.abs()).max(s.1.abs()))
    }

    /// `automate mod_wheel` at the downbeat comes before the copy is on offer.
    #[test]
    fn the_songs_wheel_leaves_a_copys_macro_alone() {
        let listen = |lane: &str| {
            let song = format!("bpm 120\ntrack lead\n  A3:1\nmacro lead.open wheel cutoff=300..4800\n{lane}");
            let (mut vm, ..) = stage(&song, "lead");
            vm.note_on(57, 0.8);
            hear(&mut vm, 0.2)
        };
        let still = listen("");
        assert!(peak(&still) > 1e-3, "silent");
        assert!(listen("automate mod_wheel\n  1\n") == still);
    }

    #[test]
    fn a_twin_sounds_like_its_track() {
        for (name, note) in KINDS {
            let (mut on_track, _, track) = stage(SONG, name);
            let (mut on_keys, ..) = stage(SONG, name);
            on_track.note_on_channel(note, 0.8, track);
            on_keys.note_on(note, 0.8);
            let mut heard = [hear(&mut on_track, 0.2), hear(&mut on_keys, 0.2)];
            for (vm, x) in [&mut on_track, &mut on_keys].into_iter().zip(&mut heard) {
                // (the kick ducks the growl)
                vm.note_on_channel(36, 1.0, crate::drums::DRUM_CHANNEL);
                x.extend(hear(vm, 0.3));
            }
            assert!(peak(&heard[0]) > 1e-3, "{name} is silent");
            if name == "beat" {
                // (every 909 board has parts of its own)
                let [a, b] = heard.each_ref().map(|x| peak(&x[..9_600]));
                assert!((a / b - 1.0).abs() < 0.1, "{name}: {a} and {b}");
            } else {
                assert!(heard[0] == heard[1], "{name}: the keys sound different");
            }
        }
    }

    /// Off a worn tape it has the hiss and the lost treble, but plays at once.
    #[test]
    fn a_twin_off_a_worn_tape_is_not_late() {
        let taped = DUET.replace("growl additive", "growl additive wow=0.8 flutter=0.3 age=0.4 hiss=0.3");
        let mut song = parse_song_text(&taped).unwrap();
        let channel = twin(&mut song, "growl").unwrap().offer.channel;
        assert!(song.mix.worn.iter().any(|w| w.0 != channel && w.1 > 0));
        assert!(song.mix.worn.contains(&(channel, 0)));
        let first = |song: &str| {
            let (mut vm, ..) = stage(song, "growl");
            vm.note_on(45, 0.8);
            hear(&mut vm, 0.1).iter().position(|x| x.0.abs() > 1e-3).unwrap()
        };
        assert!(first(&taped) < first(DUET) + 240, "{} against {} samples", first(&taped), first(DUET));
    }

    /// The wheels are the player's, `automate bend` and `automate mod_wheel`
    /// the song's: each turns its own notes, to the bit, and no others.
    #[test]
    fn the_song_and_the_player_have_their_own_wheels() {
        const WHEELS: &str = "\
bpm 120
automate reverb_wet
  0
track lead
  A3:1
bounce reel from 0..1 tracks=lead
track tape sample=@reel root=A3
  A3:1
";
        for name in ["lead", "tape"] {
            for param in [Param::PitchBendSemis, Param::ModWheel] {
                // Who turns the wheel, if anybody: the player, or the song?
                let listen = |on_keys: bool, by_player: Option<bool>| {
                    let (mut vm, _, track) = stage(WHEELS, name);
                    match by_player {
                        Some(true) => param.apply(&mut vm, 1.0),
                        Some(false) => dispatch(&mut vm, &EventKind::Param { param, value: 1.0, channel: 0 }),
                        None => {}
                    }
                    match on_keys {
                        true => vm.note_on(57, 0.8),
                        false => vm.note_on_channel(57, 0.8, track),
                    }
                    hear(&mut vm, 0.3)
                };
                for on_keys in [true, false] {
                    let still = listen(on_keys, None);
                    assert!(peak(&still) > 1e-3, "{name} is silent");
                    for by_player in [true, false] {
                        let turned = listen(on_keys, Some(by_player)) != still;
                        let what = param.name();
                        assert_eq!(turned, on_keys == by_player, "{name}, {what}: keys {on_keys}, player {by_player}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_wheel_bends_the_growl_on_the_keys_and_not_the_songs() {
        // The period of an A2, in samples, once the wheel has come to rest
        let period = |on_keys: bool, semitones: f32| {
            let (mut vm, _, track) = stage(SONG, "growl");
            match on_keys {
                true => vm.note_on(45, 0.8),
                false => vm.note_on_channel(45, 0.8, track),
            }
            vm.set_pitch_bend(semitones);
            hear(&mut vm, 0.3);
            let x = hear(&mut vm, 0.1);
            let alike = |lag: usize| x.iter().zip(&x[lag..]).map(|(a, b)| a.0 * b.0).sum::<f32>();
            (340..480usize).max_by(|a, b| alike(*a).total_cmp(&alike(*b))).unwrap()
        };
        for (on_keys, semitones, samples) in [(true, 0.0, 436), (true, 2.0, 389), (false, 2.0, 436)] {
            let heard = period(on_keys, semitones);
            assert!(
                heard.abs_diff(samples) <= 3,
                "keys {on_keys}, wheel at {semitones}: a period of {heard} samples, not {samples}"
            );
        }
    }

    /// A track of a .mid file has wheels of its own, and what the file does to
    /// them stays on the track. The twin's are the player's, to the bit.
    #[test]
    fn a_twin_leaves_the_files_wheels_to_its_track() {
        const WHEELS: [Param; 2] = [Param::PitchBendSemis, Param::ModWheel];
        let listen = |on_keys: bool, by_file: bool, by_player: bool| {
            let mut song = parse_song_text("bpm 120\nautomate reverb_wet\n  0\ntrack lead\n  A3:1\n").unwrap();
            let channel = find(&song, "lead").unwrap();
            if by_file {
                let turn = |param| SongEvent { time: 0.0, kind: EventKind::Param { param, value: 1.0, channel } };
                song.events.splice(0..0, WHEELS.map(turn));
            }
            let twin = twin(&mut song, "lead").unwrap();
            let mut vm = VoiceManager::new(48_000.0, 10);
            let _set_up = Player::new(&mut vm, song);
            twin.open(&mut vm);
            if by_player {
                for param in WHEELS {
                    param.apply(&mut vm, 1.0);
                }
            }
            match on_keys {
                true => vm.note_on(57, 0.8),
                false => vm.note_on_channel(57, 0.8, channel),
            }
            hear(&mut vm, 0.3)
        };
        let still = listen(true, false, false);
        assert!(peak(&still) > 1e-3, "the twin is silent");
        assert!(listen(true, true, false) == still, "the file turns the twin");
        let turned = listen(true, false, true);
        assert!(turned != still, "the player's wheels do nothing");
        assert!(listen(true, true, true) == turned, "the player's wheels are dead on the twin");
        assert!(listen(false, true, false) != listen(false, false, false), "the file doesn't turn its track");
    }

    /// What another engine has to know to go on where this one stops: the keys
    /// under a finger and those on the pedal, on the panel's sound and on any
    /// other, and none of the song's notes.
    #[test]
    fn the_engine_tells_what_the_hands_hold() {
        let key = |note, channel, velocity, age, on_pedal| HeldKey { note, channel, velocity, age, on_pedal };
        for name in ["growl", "lead", "tape", "grand"] {
            let (mut vm, _player, track) = stage(SONG, name);
            let twin = vm.keys_channel();
            let held = |vm: &VoiceManager| vm.keys_held().collect::<Vec<_>>();
            vm.note_on_channel(50, 0.9, track);
            vm.note_on(57, 0.3);
            hear(&mut vm, 0.1);
            vm.play_keys_on(0);
            vm.note_on(60, 0.7);
            vm.set_sustain_pedal(true);
            vm.note_off(57);
            vm.note_off(60);
            vm.note_on(64, 0.5);
            hear(&mut vm, 0.1);
            let finger = key(64, 0, 0.5, 4_800, false);
            assert_eq!(held(&vm), [key(57, twin, 0.3, 9_600, true), key(60, 0, 0.7, 4_800, true), finger], "{name}");
            vm.set_sustain_pedal(false);
            assert_eq!(held(&vm), [finger], "{name}");
            vm.all_notes_off();
            assert!(held(&vm).is_empty(), "{name}");
        }
    }

    /// The mod wheel opens a growl's mouth, and only the one on the keys; not
    /// when a macro has taken it.
    #[test]
    fn the_mod_wheel_opens_the_mouth_on_the_keys() {
        const BEAST: &str = "bpm 120\nautomate reverb_wet\n0\ntrack beast growl=a grl_open=0.1\nR:1 E1:64\n";
        // (what a step from sample to sample is worth against the sound: how bright it is)
        let bright = |song: &str, on_keys: bool, wheel: f32| {
            let (mut vm, _, track) = stage(song, "beast");
            match on_keys {
                true => vm.note_on(33, 0.8),
                false => vm.note_on_channel(33, 0.8, track),
            }
            vm.set_mod_wheel(wheel);
            hear(&mut vm, 0.3);
            let x = hear(&mut vm, 0.3);
            let steps: f32 = x.windows(2).map(|w| (w[1].0 - w[0].0).powi(2)).sum();
            (steps / x.iter().map(|x| x.0 * x.0).sum::<f32>()).sqrt()
        };
        let (shut, open) = (bright(BEAST, true, 0.0), bright(BEAST, true, 1.0));
        assert!(open > 3.0 * shut, "shut {shut}, open {open}");
        assert_eq!(bright(BEAST, false, 1.0), bright(BEAST, false, 0.0));
        let taken = bright(&format!("{BEAST}macro beast.size wheel grl_size=17.5..18\n"), true, 1.0);
        assert!(taken < 1.5 * shut, "shut {shut}, taken {taken}");
    }

    /// Tracks that listen to themselves, and to each other.
    const CROSS: &str = "\
bpm 120
automate reverb_wet
  0
track hum
  A2:4
track wire feed_from=wire feed=0.9 feed_time=0.005 dist=0.3
  A3:0.5
track fed feed_from=hum feed=0.8 feed_time=0.01
  E4:0.5
track pad spec_from=hum
  C4:1
automate pad.spec_morph
  1
track glass fm_from=hum fm=2
  E3:1
";

    #[test]
    fn a_twin_is_silent_until_a_key_goes_down() {
        let listen = |name: &str, twins: bool| {
            let mut song = parse_song_text(CROSS).unwrap();
            let sound = if twins { twin(&mut song, name) } else { track(&song, name) };
            let mut vm = VoiceManager::new(48_000.0, 10);
            let mut player = Player::new(&mut vm, song);
            // (the downbeat's settings come early in both)
            for kind in &sound.unwrap().downbeat {
                dispatch(&mut vm, kind);
            }
            player.cue().store(true, std::sync::atomic::Ordering::Relaxed);
            let mut next = || {
                player.step(&mut vm);
                vm.render_next()
            };
            (0..72_000).map(|_| next()).collect::<Vec<_>>()
        };
        for name in ["wire", "fed", "pad", "glass"] {
            let (without, with) = (listen(name, false), listen(name, true));
            assert!(peak(&without) > 1e-3, "the song is silent");
            let apart: Vec<_> = without.iter().zip(&with).map(|(a, b)| (a.0 - b.0, a.1 - b.1)).collect();
            let apart = peak(&apart);
            assert!(apart < 1e-5, "{name}: the twin is heard with no key down ({apart})");
        }
    }

    #[test]
    fn a_twin_feeds_itself_as_its_track_does() {
        let (mut on_track, _, track) = stage(CROSS, "wire");
        let (mut on_keys, ..) = stage(CROSS, "wire");
        on_track.note_on_channel(57, 0.8, track);
        on_keys.note_on(57, 0.8);
        let heard = [hear(&mut on_track, 0.5), hear(&mut on_keys, 0.5)];
        assert!(peak(&heard[0]) > 1e-3, "the wire is silent");
        assert!(heard[0] == heard[1], "the keys sound different");
    }

    /// The song plays the held key's pitch on the same track, ends its note,
    /// and ends itself; then a key goes up while the song's note sounds.
    #[test]
    fn the_song_and_the_hands_leave_each_other_alone() {
        for (name, note) in [("growl", 45), ("lead", 57)] {
            let (mut vm, mut player, _) = stage(DUET, name);
            let mut play = |vm: &mut VoiceManager, seconds: f32| -> Vec<(f32, f32)> {
                (0..(seconds * 48_000.0) as usize)
                    .map(|_| {
                        player.step(vm);
                        vm.render_next()
                    })
                    .collect()
            };
            vm.note_on(note, 0.8);
            // (at most 1.2 s of silence, then half a second of song)
            play(&mut vm, 8.0);
            assert!(vm.held_note_states()[note as usize]);
            let held = peak(&play(&mut vm, 0.2));
            assert!(held > 1e-3, "{name}: the song ended the held key ({held})");
            vm.note_off(note);
            play(&mut vm, 2.0);
            let after = peak(&play(&mut vm, 0.2));
            assert!(after < 1e-2 * held, "{name}: the key rings on ({after} after {held})");

            let (mut vm, _, track) = stage(DUET, name);
            vm.note_on_channel(note, 0.8, track);
            vm.note_on(note, 0.8);
            hear(&mut vm, 0.2);
            vm.note_off(note);
            hear(&mut vm, 1.0);
            let song = peak(&hear(&mut vm, 0.2));
            assert!(song > 1e-3, "{name}: the key ended the song's note ({song})");
        }
    }

    #[test]
    fn the_pedal_holds_what_the_keys_let_go() {
        for (name, note) in [("growl", 45), ("lead", 57), ("grand", 57)] {
            let (mut vm, ..) = stage(SONG, name);
            vm.set_sustain_pedal(true);
            vm.note_on(note, 0.8);
            hear(&mut vm, 0.1);
            vm.note_off(note);
            hear(&mut vm, 0.5);
            let held = peak(&hear(&mut vm, 0.2));
            assert!(held > 1e-3, "{name}: let go under the pedal, it stopped ({held})");
            vm.set_sustain_pedal(false);
            hear(&mut vm, 2.0);
            let after = peak(&hear(&mut vm, 0.2));
            assert!(after < 0.03 * held, "{name}: the pedal is up, it rings on ({after} after {held})");
        }
        // Pressed again under the pedal, a key is down when the pedal goes up
        let (mut vm, ..) = stage(SONG, "growl");
        vm.set_sustain_pedal(true);
        vm.note_on(45, 0.8);
        vm.note_off(45);
        vm.note_on(45, 0.8);
        vm.set_sustain_pedal(false);
        hear(&mut vm, 0.5);
        assert!(peak(&hear(&mut vm, 0.2)) > 1e-3);
        vm.all_notes_off();
        hear(&mut vm, 1.0);
        assert!(peak(&hear(&mut vm, 0.2)) < 1e-4);
        assert!(!vm.held_note_states()[45]);
    }

    /// Another sound for the next keys: the keys that are down keep theirs,
    /// and each still ends, by its key or by the pedal.
    #[test]
    fn a_held_key_keeps_its_sound_when_the_next_one_changes() {
        for (names, note) in [("growl,grand", 45), ("grand,growl", 57), ("lead,tape", 57)] {
            for pedal in [false, true] {
                let mut song = parse_song_text(SONG).unwrap();
                let sounds = twins(&mut song, names).unwrap();
                let mut vm = VoiceManager::new(48_000.0, 10);
                let _player = Player::new(&mut vm, song);
                open(sounds, &mut vm);
                let [first, second] = [0, 1].map(|i| vm.keys_offers()[i].channel);
                assert_eq!(vm.keys_channel(), first, "{names}: the first one named");

                vm.set_sustain_pedal(pedal);
                vm.note_on(note, 0.8);
                hear(&mut vm, 0.1);
                vm.play_keys_on(second);
                assert_eq!(vm.keys_channel(), second);
                if pedal {
                    vm.note_off(note);
                }
                hear(&mut vm, 0.5);
                let held = peak(&hear(&mut vm, 0.2));
                assert!(held > 1e-3, "{names}, pedal {pedal}: the change ended the held key ({held})");
                vm.note_off(note);
                vm.set_sustain_pedal(false);
                hear(&mut vm, 2.0);
                let after = peak(&hear(&mut vm, 0.2));
                assert!(after < 0.03 * held, "{names}, pedal {pedal}: it rings on ({after} after {held})");
            }
        }
        // A channel that was not offered is not the keyboard's to play
        let (mut vm, _, track) = stage(SONG, "growl");
        let twin = vm.keys_channel();
        vm.play_keys_on(track);
        assert_eq!(vm.keys_channel(), twin);
        vm.play_keys_on(0);
        assert_eq!(vm.keys_channel(), 0, "the panel always is");
    }

    /// A `track` line without a note, and without a twin, is enough. (It has
    /// to set something, or the parser finds the song empty.)
    #[test]
    fn a_lone_track_line_can_be_played() {
        for (line, note) in [
            ("additive release=0.05", 45),
            ("growl", 33),
            ("modal=bell", 69),
            ("kit=909", 36),
            ("guitar=steel", 57),
            ("piano=felt", 57),
            ("stereo=1.5", 57),
        ] {
            let song = parse_song_text(&format!("track keys {line} gain=1\n")).unwrap();
            let sound = track(&song, "keys").unwrap();
            let mut vm = VoiceManager::new(48_000.0, 10);
            let _player = Player::new(&mut vm, song);
            sound.open(&mut vm);
            vm.note_on(note, 0.8);
            let peak = peak(&hear(&mut vm, 0.3));
            assert!(peak > 1e-3, "{line}: {peak}");
        }
    }

    #[test]
    fn only_a_restrung_piano_comes_with_a_warning() {
        for (line, lane, warned) in [
            ("piano", "", false),
            ("piano=felt pno_tone=0.3", "", false),
            ("piano pno_detune=1.7", "", true),
            ("piano", "automate grand.pno_decay\n  0.5\n", true),
            // (without a track's name it moves every piano)
            ("piano", "automate pno_stretch\n  0.5\n", true),
            ("additive", "automate pno_stretch\n  0.5\n", false),
        ] {
            let song = format!("track grand {line}\n  A3:1\ntrack other piano pno_corda=1\n  A3:1\n{lane}");
            let mut song = parse_song_text(&song).unwrap();
            let caution = twin(&mut song, "grand").unwrap().offer.caution;
            assert_eq!(caution.is_some(), warned, "{line}, {lane:?}: {caution:?}");
        }
    }

    /// A plain `violin` is a section too, of one player; `violin=strad` isn't.
    #[test]
    fn a_plain_violin_is_refused() {
        let why = twin(&mut parse_song_text(CANT).unwrap(), "folk").err().unwrap();
        assert_eq!(why, "folk: a string section can't be played live yet: one key let go stops every bow");
    }

    #[test]
    fn what_cant_be_played_says_why() {
        let why = |name: &str| twin(&mut parse_song_text(CANT).unwrap(), name).err().unwrap();
        for (name, word) in [
            ("wire", "string"),
            ("celli", "bow"),
            ("gong", "plate"),
            ("wet", "another track"),
            ("cuts", "slice"),
            ("robot", "words"),
            ("band", "bus"),
        ] {
            assert!(why(name).contains(word), "{}", why(name));
        }
        let none = why("wier");
        assert!(none.contains("wire") && none.contains("gong"), "{none}");
        // Of several, one that can't be played is enough to say so
        let mut song = parse_song_text(CANT).unwrap();
        assert!(twins(&mut song, "beat, gong").err().unwrap().contains("plate"));
        assert_eq!(twins(&mut song, "beat, beat").unwrap().len(), 1);
    }
}

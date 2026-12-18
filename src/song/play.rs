// A finished song on the engine: what is built for it before its first sample
// (`register_part`), its events (`dispatch`), and the two that send them on time,
// a bounce (`OfflineRender`) and the live `Player`.

use super::{EventKind, Param, Song, SongEvent};
use crate::voice_manager::{ParamValues, VoiceManager};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) fn dispatch(vm: &mut VoiceManager, kind: &EventKind) {
    match kind {
        &EventKind::NoteOn {
            note,
            velocity,
            channel,
        } => vm.note_on_channel(note, velocity, channel),
        &EventKind::NoteOff { note, channel } => vm.note_off_channel(note, channel),
        // (the player's hands and foot have wheels and a pedal of their own)
        &EventKind::Param { param: Param::PitchBendSemis, value, channel: 0 } => vm.set_song_bend(value),
        &EventKind::Param { param: Param::ModWheel, value, channel: 0 } => vm.set_song_mod_wheel(value),
        // (a .mid file's instrument has its own; no track of a .song can)
        &EventKind::Param { param: Param::PitchBendSemis, value, channel } => vm.set_channel_bend(channel, value),
        &EventKind::Param { param: Param::ModWheel, value, channel } => vm.set_channel_mod_wheel(channel, value),
        &EventKind::Param { param: Param::SustainPedal, value, .. } => vm.set_song_pedal(value >= 0.5),
        &EventKind::Param {
            param,
            value,
            channel,
        } => vm.set_channel_param(channel, param, value),
        EventKind::VoxLead {
            syl,
            note,
            velocity,
            next,
            ..
        } => {
            vm.vox_speak(&syl.phones, syl.boundary, *note, *velocity);
            vm.vox_next_in(*next);
        }
        &EventKind::Bend {
            note,
            channel,
            semitones,
            seconds,
        } => vm.bend_note(channel, note, semitones, seconds as f32),
        &EventKind::Length { channel, seconds } => vm.set_note_length(channel, seconds),
        &EventKind::Clock { beat, bpm } => vm.set_song_clock(beat, bpm),
        &EventKind::DuckHit { channel } => vm.duck_hit(channel),
        EventKind::SliceOn { channel, hit } => vm.slice_on(*channel, hit),
        EventKind::Guitar { channel, ev, ahead, at } => vm.guitar_event(*channel, ev, *ahead, *at),
        EventKind::Violin { channel, ev, ahead, at } => vm.violin_event(*channel, ev, *ahead, *at),
        &EventKind::Tune {
            note,
            channel,
            cents,
        } => vm.set_note_tune(channel, note, cents),
    }
}

/// Which of the engine's stages a song is being set up on (pipeline.rs).
#[derive(Clone, Copy)]
pub(crate) enum Part<'a> {
    Whole,
    /// Every source but the instruments in `ahead`, and the strips.
    Desk { ahead: &'a [usize] },
    /// One instrument; `open`: its strip on the desk runs through silence.
    Ahead { index: usize, open: bool },
    /// The master chain; which halves of it this engine runs.
    Master { effects: bool, out: bool },
    /// These tracks, for an engine that plays already (`VoiceManager::take_in`), and
    /// the buses.
    Joining(&'a [u16]),
}

/// Does this put the master peak control in the song's path?
pub(super) fn limits(e: &SongEvent) -> bool {
    match e.kind {
        EventKind::Param { param: Param::Limit, value, .. } => value < 0.0,
        EventKind::Param { param: Param::Clip, value, .. } => value > 0.0,
        _ => false,
    }
}

/// What an engine has to build before a song begins because one of its events asks
/// for it, and on which channel (0: for the whole song).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Need {
    /// The voice box. (A song that never speaks goes without: in its default
    /// circuit its silence is zeros.)
    Voice,
    /// A granular strip, or the bus engine, records from the downbeat, so its buffer
    /// already holds the track when the first grain starts. And a track sending to
    /// the granular send builds the send engine.
    Grains,
    /// A spectral insert delays its track by a frame: built at the downbeat, the
    /// delay is there from the first sample, never mid-song.
    Spectrum,
    /// A song that limits or clips anywhere runs the master peak control from its
    /// downbeat (see VoiceManager::arm_master_peak).
    Limiter,
    /// A throat lane on the voice box or a slot needs its recording's glottal epochs,
    /// found once at the start rather than mid-song.
    Throat,
    /// A placed track is binaural from the downbeat: its pan never gives way to the
    /// head mid-song.
    Head,
}

impl Song {
    pub(crate) fn needs(&self) -> std::collections::BTreeSet<(Need, u16)> {
        use crate::granular::GRAN_SEND_CHANNEL;
        use crate::vox::VOX_CHANNEL;
        let speaks = |e: &SongEvent| match e.kind {
            EventKind::VoxLead { .. } => true,
            EventKind::NoteOn { channel, .. } => channel == VOX_CHANNEL,
            EventKind::Param { param, value, .. } => param == Param::VoxModeSel && value != 0.0,
            _ => false,
        };
        let mut needs = std::collections::BTreeSet::new();
        if self.lead.iter().chain(&self.events).any(speaks) {
            needs.insert((Need::Voice, 0));
        }
        for e in &self.events {
            let EventKind::Param { param, value, channel } = e.kind else { continue };
            let kinds = [
                (param.is_granular(), Need::Grains, channel),
                (param == Param::GranSend && value > 0.0, Need::Grains, GRAN_SEND_CHANNEL),
                (param.is_spectral(), Need::Spectrum, channel),
                (param.is_binaural(), Need::Head, channel),
                (limits(e), Need::Limiter, 0),
                (param == Param::VoxFormant, Need::Throat, VOX_CHANNEL),
                (matches!(param, Param::SmpFormant | Param::SmpFormantKeep), Need::Throat, channel),
            ];
            needs.extend(kinds.iter().filter(|k| k.0).map(|k| (k.1, k.2)));
        }
        needs
    }
}

/// Does the song move the throat of the sampler track on `channel`?
pub(crate) fn moves_throat(song: &Song, channel: u16) -> bool {
    song.events.iter().any(|e| match e.kind {
        EventKind::Param { param: Param::SmpFormant | Param::SmpFormantKeep, channel: c, .. } => c == channel || c == 0,
        _ => false,
    })
}

pub(super) fn register_channels(vm: &mut VoiceManager, song: &Song) {
    register_part(vm, song, Part::Whole)
}

pub(crate) fn register_part(vm: &mut VoiceManager, song: &Song, part: Part) {
    use crate::granular::GRAN_SEND_CHANNEL;
    let joins = |channel: u16| !matches!(part, Part::Joining(tracks) if !tracks.contains(&channel));
    // (ahead of the macros: one that turns a tape up would build a machine
    // that plays as late as any can)
    if !matches!(part, Part::Ahead { .. }) {
        for &(channel, steps) in song.mix.worn.iter().filter(|w| joins(w.0)) {
            vm.arm_worn(channel, steps);
        }
    }
    for (channel, p) in (1..).zip(&song.channels).filter(|p| joins(p.0)) {
        vm.set_channel_params(channel, *p);
    }
    vm.set_song_sings(song.tracks.iter().any(|t| t.1 == crate::vox::VOX_CHANNEL));
    for &(channel, wiring) in song.mix.macros.iter().filter(|m| joins(m.0)) {
        let wiring = match part {
            // (its strip is on the desk)
            Part::Ahead { .. } if channel != 0 => wiring.only(|p| {
                crate::physical::is_instrument_param(p) || matches!(p, Param::Attack | Param::Release)
            }),
            _ => wiring,
        };
        vm.set_macros(channel, wiring);
    }
    if let Part::Ahead { index, open } = part {
        vm.set_instrument(index, &song.instruments[index]);
        if open {
            vm.hold_strip_open(crate::physical::INSTRUMENT_CHANNEL_BASE + index as u16);
        }
        return;
    }
    // Which inserts are this part's: the master chain has the bus's (channel
    // 0) and the send engine, the desk has every strip's
    let ours = |channel: u16| match part {
        Part::Whole => true,
        Part::Master { .. } => matches!(channel, 0 | GRAN_SEND_CHANNEL),
        _ => !matches!(channel, 0 | GRAN_SEND_CHANNEL) && joins(channel),
    };
    let needs = song.needs();
    let on = |what: Need| needs.iter().filter(move |n| n.0 == what).map(|n| n.1);
    if !matches!(part, Part::Master { .. }) && on(Need::Voice).next().is_some() {
        vm.wake_vox();
    }
    // Every kit track's board exists from the first sample, as board 0
    // always has, so unscoped drum automation at beat 0 reaches them all
    if !matches!(part, Part::Master { .. }) {
        for &(_, channel) in song.tracks.iter().filter(|t| joins(t.1)) {
            vm.add_kit(channel);
        }
    }
    for channel in on(Need::Grains).filter(|&c| ours(c)) {
        vm.arm_granular(channel);
    }
    for (channel, set) in song.mix.gran_pitches.iter().filter(|g| ours(g.0)) {
        vm.set_gran_pitches(*channel, set);
    }
    for channel in on(Need::Spectrum).filter(|&c| ours(c)) {
        vm.arm_spectral(channel);
    }
    if !matches!(part, Part::Master { .. }) {
        for &(channel, source) in song.mix.spec_sources.iter().filter(|s| joins(s.0)) {
            vm.set_spec_source(channel, source);
        }
    }
    // Every body (and every body a morph passes through) is generated
    // here, before the first sample
    for &(channel, a, b) in song.mix.bodies.iter().filter(|b| ours(b.0)) {
        vm.arm_body(channel, a, b);
    }
    if on(Need::Limiter).next().is_some() {
        vm.arm_master_peak();
        if song.mix.limit_holds_samples {
            vm.limit_holds_samples();
        }
    }
    if matches!(part, Part::Master { .. }) {
        return;
    }
    let sings = joins(crate::vox::VOX_CHANNEL);
    if sings && needs.contains(&(Need::Throat, crate::vox::VOX_CHANNEL)) {
        vm.vox.prepare_formant();
    }
    for channel in on(Need::Head).filter(|&c| joins(c)) {
        vm.arm_binaural(channel);
    }
    if let Some((samples, rate)) = song.vox_wav.as_deref().filter(|_| sings) {
        vm.set_vox_wav(samples, *rate);
    }
    if let Some((samples, rate)) = song.vox_pitch.as_deref().filter(|_| sings) {
        vm.set_vox_pitch(samples, *rate);
    }
    for (i, slot) in song.samplers.iter().enumerate() {
        let mut slot = slot.clone();
        let ch = crate::sampler::SAMPLER_CHANNEL_BASE + i as u16;
        if !joins(ch) {
            continue;
        }
        slot.cfg.formant |= moves_throat(song, ch);
        vm.set_sampler_slot(i, slot);
    }
    for (i, spec) in song.instruments.iter().enumerate() {
        match part {
            Part::Desk { ahead } if ahead.contains(&i) => vm.set_ahead(i),
            Part::Joining(_) if !joins(crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16) => {}
            _ => vm.set_instrument(i, spec),
        }
    }
    for (bus, members) in &song.mix.buses {
        vm.set_bus(*bus, members);
    }
    vm.set_aside(&song.mix.aside);
    for &(channel, key) in song.mix.duck_keys.iter().filter(|k| joins(k.0)) {
        vm.add_duck_key(channel, key);
    }
    for &channel in song.mix.duck_lists.iter().filter(|&&c| joins(c)) {
        vm.set_duck_listed(channel);
    }
    for &channel in &song.mix.glide_from_any {
        vm.set_glide_from_any(channel);
    }
    vm.set_words_wait(song.mix.words_wait);
    for (channel, shaper) in song.mix.shapers.iter().filter(|s| joins(s.0)) {
        vm.set_shaper(*channel, shaper.clone());
    }
    for &route in song.mix.routes.iter().filter(|r| joins(r.dst)) {
        vm.add_route(route);
    }
}

/// Play a cut song's `lead` on `part`'s engine, unheard, before its first sample.
pub(crate) fn lead_in(vm: &mut VoiceManager, song: &Song, sample_rate: f64, part: Part) {
    let (master, effects, out) = match part {
        Part::Master { effects, out } => (true, effects, out),
        Part::Desk { .. } => (false, false, false),
        // (the engine it joins plays already)
        Part::Joining(_) => return,
        _ => (false, true, true),
    };
    if master && !song.runs_on {
        return;
    }
    let mut next = 0;
    for frame in 0..(song.lead_s * sample_rate).round() as usize {
        let t = frame as f64 / sample_rate;
        while next < song.lead.len() && song.lead[next].time <= t {
            match song.lead[next].kind {
                ref kind if master && !kind.is_for_master() => {}
                EventKind::NoteOn { note, velocity, channel } if song.runs_on => vm.hit_board(channel, note, velocity),
                ref kind => dispatch(vm, kind),
            }
            next += 1;
        }
        if !song.runs_on {
            vm.run_recordings();
            continue;
        }
        vm.turn_macros();
        if !master {
            vm.run_boards();
        }
        vm.run_master(effects, out);
    }
    for e in &song.lead[next..] {
        dispatch(vm, &e.kind);
    }
}

/// A sample-accurate offline bounce. Audio is generated on demand; keeping
/// a long song in memory is the caller's explicit choice via `collect()`.
pub struct OfflineRender<'a> {
    engine: OfflineEngine<'a>,
    tracks: &'a [(String, u16)],
    frame: usize,
    total: usize,
    /// the song's `recording_chain`, on the finished mix
    chain: Option<crate::recchain::ChainFilter>,
}

enum OfflineEngine<'a> {
    /// The engine as it is played live, one sample at a time.
    Serial(Box<Serial<'a>>),
    /// The same samples from several threads (pipeline.rs), a block at a
    /// time: the block being handed out, and how far into it we are.
    Threads(crate::pipeline::Pipeline, [Vec<(f32, f32)>; 1], usize),
}

struct Serial<'a> {
    vm: VoiceManager,
    events: &'a [SongEvent],
    next_event: usize,
    sample_rate: f64,
    peak_voices: usize,
}

/// Voice cards an offline bounce runs. Unison multiplies voice demand, and
/// 64 distinct boards keep busy arrangements from stealing held notes.
pub(crate) const OFFLINE_CARDS: usize = 64;

impl OfflineRender<'_> {
    pub fn peak_voices(&self) -> usize {
        match &self.engine {
            OfflineEngine::Serial(s) => s.peak_voices,
            OfflineEngine::Threads(p, ..) => p.stats().0,
        }
    }

    /// One warning per track that lost sound to the voice cap so far: a
    /// new note found all 64 voice cards (or the tape deck's heads)
    /// sounding and cut one of that track's, with when it first happened.
    pub fn steal_warnings(&self) -> Vec<String> {
        match &self.engine {
            OfflineEngine::Serial(s) => steal_warnings(s.vm.voice_steals(), self.tracks, OFFLINE_CARDS),
            OfflineEngine::Threads(p, ..) => steal_warnings(&p.stats().1, self.tracks, OFFLINE_CARDS),
        }
    }
}

/// The voice-cap warnings for `steals` (see `OfflineRender::steal_warnings`).
pub fn steal_warnings(
    steals: &[crate::voice_manager::VoiceSteal],
    tracks: &[(String, u16)],
    cards: usize,
) -> Vec<String> {
    let name = |ch: u16| -> String {
        let names: Vec<&str> = tracks
            .iter()
            .filter(|(_, c)| *c == ch)
            .map(|(n, _)| n.as_str())
            .collect();
        match names.len() {
            0 if ch == 0 => "the panel".to_string(),
            0 => format!("channel {}", ch),
            _ => format!("'{}'", names.join("'/'")),
        }
    };
    steals
        .iter()
        .map(|s| {
            let what = if s.head {
                format!(
                    "the tape deck's {} heads were all playing",
                    crate::sampler::NUM_HEADS
                )
            } else {
                format!("all {} voice cards were sounding", cards)
            };
            match (s.first_held, s.first_tail) {
                (Some((t, by)), _) => format!(
                    "voice cap: track {} lost a held note at {:.2} s to a note on {} ({}); \
                     {} held note{} and {} release tail{} cut in all",
                    name(s.victim),
                    t,
                    name(by),
                    what,
                    s.held,
                    if s.held == 1 { "" } else { "s" },
                    s.tails,
                    if s.tails == 1 { "" } else { "s" },
                ),
                (None, Some((t, by))) => format!(
                    "voice cap: track {} had a release tail cut at {:.2} s by a note on {} ({}); \
                     {} tail{} cut in all",
                    name(s.victim),
                    t,
                    name(by),
                    what,
                    s.tails,
                    if s.tails == 1 { "" } else { "s" },
                ),
                (None, None) => unreachable!("a steal records what it cut"),
            }
        })
        .collect()
}

impl Serial<'_> {
    #[inline]
    fn next(&mut self, frame: usize) -> (f32, f32) {
        let t = frame as f64 / self.sample_rate;
        let mut fired = false;
        while self.next_event < self.events.len() && self.events[self.next_event].time <= t {
            dispatch(&mut self.vm, &self.events[self.next_event].kind);
            self.next_event += 1;
            fired = true;
        }
        if fired {
            self.peak_voices = self
                .peak_voices
                .max(self.vm.voices.iter().filter(|v| v.is_active()).count());
        }
        self.vm.render_next()
    }
}

impl Iterator for OfflineRender<'_> {
    type Item = (f32, f32);

    fn next(&mut self) -> Option<Self::Item> {
        if self.frame == self.total {
            return None;
        }
        let out = match &mut self.engine {
            OfflineEngine::Serial(s) => s.next(self.frame),
            OfflineEngine::Threads(pipe, block, at) => {
                if *at == block[0].len() {
                    pipe.next_block(block);
                    *at = 0;
                }
                *at += 1;
                block[0][*at - 1]
            }
        };
        self.frame += 1;
        Some(match self.chain.as_mut() {
            Some(c) => c.process(out.0, out.1),
            None => out,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.total - self.frame;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for OfflineRender<'_> {}
impl std::iter::FusedIterator for OfflineRender<'_> {}

/// Stream a song through the full engine, including its configured tail.
pub fn render_offline(song: &Song, sample_rate: f32) -> OfflineRender<'_> {
    render_offline_solo(song, sample_rate, None)
}

/// Stream a stem: all events and circuits still run, but only the solo
/// channel's strip reaches the bus and effect sends.
pub fn render_offline_solo(song: &Song, sample_rate: f32, solo: Option<u16>) -> OfflineRender<'_> {
    render_offline_set(song, sample_rate, solo.map(|c| vec![c]))
}

/// The same with several channels heard (a `bounce` of some tracks).
pub fn render_offline_set(
    song: &Song,
    sample_rate: f32,
    solo: Option<Vec<u16>>,
) -> OfflineRender<'_> {
    render_offline_threads(song, sample_rate, solo, 1)
}

impl Song {
    /// A copy to play (`watch::Line::play`). It knows which tracks are tuned takes;
    /// what came of the tuning, which only the note page needs, stays here.
    pub fn copy_to_play(&mut self) -> Song {
        let results: Vec<_> = self.vocals.iter_mut().map(|v| v.result.take()).collect();
        let copy = self.clone();
        self.vocals.iter_mut().zip(results).for_each(|(v, result)| v.result = result);
        copy
    }

    /// Put an edited take in, where the song would have it if the edit had been in
    /// its text.
    pub fn change_reel(&mut self, reel: &crate::sampler::Reel) {
        let Some(on) = self.samplers.get_mut(reel.slot).filter(|on| on.cfg.placed.is_some()) else { return };
        (on.data, on.cfg.placed) = (Arc::clone(&reel.data), Some(reel.placed));
        let secs = reel.data.frames() as f64 / reel.data.rate.max(1) as f64;
        let its = crate::sampler::SAMPLER_CHANNEL_BASE + reel.slot as u16;
        let (notes, others): (Vec<SongEvent>, Vec<SongEvent>) =
            std::mem::take(&mut self.events).into_iter().partition(|e| match e.kind {
                EventKind::NoteOn { channel, .. } | EventKind::NoteOff { channel, .. } => channel == its,
                _ => false,
            });
        self.events = others;
        for mut e in notes {
            let starts = matches!(e.kind, EventKind::NoteOn { .. });
            let at = if starts { reel.placed.start } else { reel.placed.start + secs + 0.01 };
            e.time = (at - crate::worn::early(&self.mix, &e.kind)).max(0.0);
            let i = self.events.partition_point(|x| x.time <= e.time);
            self.events.insert(i, e);
        }
    }
}

/// When `song` is over, tail included.
pub(crate) fn end_seconds(song: &Song) -> f64 {
    song.events.iter().map(SongEvent::at).fold(0.0, f64::max) + song.tail_seconds
}

/// How many frames `song` plays, tail included.
pub(crate) fn offline_frames(song: &Song, sample_rate: f32) -> usize {
    (end_seconds(song) * sample_rate as f64) as usize
}

/// The same on `threads` threads (pipeline.rs): the same samples, sooner.
/// One thread is the plain serial loop.
pub fn render_offline_threads(
    song: &Song,
    sample_rate: f32,
    solo: Option<Vec<u16>>,
    threads: usize,
) -> OfflineRender<'_> {
    let total = offline_frames(song, sample_rate);
    let engine = if threads > 1 {
        let pipe = crate::pipeline::Pipeline::new(
            song,
            sample_rate,
            total,
            threads,
            solo,
            crate::pipeline::Outputs::Mix,
        );
        OfflineEngine::Threads(pipe, [Vec::new()], 0)
    } else {
        let mut vm = VoiceManager::new(sample_rate, OFFLINE_CARDS);
        match solo {
            Some(set) => vm.set_solo_set(set),
            None => vm.set_solo(None),
        }
        vm.warm_up();
        register_channels(&mut vm, song);
        lead_in(&mut vm, song, sample_rate as f64, Part::Whole);
        OfflineEngine::Serial(Box::new(Serial {
            vm,
            events: &song.events,
            next_event: 0,
            sample_rate: sample_rate as f64,
            peak_voices: 0,
        }))
    };
    OfflineRender {
        engine,
        tracks: &song.tracks,
        frame: 0,
        total,
        chain: song.recording_chain.as_ref().map(|c| crate::recchain::ChainFilter::new(c, sample_rate as f64)),
    }
}

/// The longest silence before a live song's downbeat, seconds. The window
/// opens in it and ends it with `Player::cue`; one that never draws cannot
/// keep the song back.
pub(super) const LEAD_IN_S: f64 = 1.2;

/// The shortest: headphones that have to wake up swallow what comes sooner.
pub(super) const WAKE_S: f64 = 0.4;

/// A song on the live engine. The audio callback steps it, so every event
/// lands on its own sample as in a bounce. (A thread sleeping from event to
/// event could only reach the engine between callbacks: the whole song came
/// out quantized to the device's buffer, plus the scheduler's lateness.)
pub struct Player {
    events: Vec<SongEvent>,
    next_event: usize,
    takes: Vec<TakeOn>,
    /// Samples of silence left, and how many when the cue begins to count.
    lead_in: u64,
    cue_from: u64,
    cue: Arc<AtomicBool>,
    frame: u64,
    sample_rate: f64,
    /// When the song and its tail are over, seconds; never, once they were.
    end: f64,
}

/// The one note that starts a tuned take.
struct TakeOn {
    slot: usize,
    channel: u16,
    /// When it is sent, seconds, and how much earlier than the take starts
    /// (worn.rs). In a song that was cut (audition.rs) that may have been before
    /// its first sample.
    at: f64,
    early: f64,
}

impl TakeOn {
    fn all(song: &Song) -> Vec<TakeOn> {
        let of = |(slot, reel): (usize, &crate::sampler::SamplerSlot)| {
            reel.cfg.placed?;
            let channel = crate::sampler::SAMPLER_CHANNEL_BASE + slot as u16;
            let starts = |e: &&SongEvent| matches!(e.kind, EventKind::NoteOn { channel: c, .. } if c == channel);
            let waits = song.events.iter().find(starts);
            // (a song that was cut may have it under way already, or be past it)
            let on = waits.or_else(|| song.lead.iter().find(starts));
            let early = on.map_or(0.0, |e| crate::worn::early(&song.mix, &e.kind));
            Some(TakeOn { slot, channel, at: waits.map_or(f64::NEG_INFINITY, |e| e.time), early })
        };
        song.samplers.iter().enumerate().filter_map(of).collect()
    }
}

/// What `song` sets on the panel with its first event: for the whole song, and
/// on the first kit, whose knobs are the panel's. (So are the voice box's, but no
/// window has a knob for it.)
pub(crate) fn sets_at_the_start(song: &Song) -> Vec<(Param, f32)> {
    // (a string is told of its note a little ahead)
    let first = song.events.first().map_or(0.0, |e| e.time.max(0.0));
    let set = |e: &SongEvent| {
        let EventKind::Param { param, value, channel } = e.kind else { return None };
        let drum = || ParamValues::default().drum_knob_mut(param).is_some();
        (channel == 0 || channel == crate::drums::DRUM_CHANNEL && drum()).then_some((param, value))
    };
    song.events.iter().take_while(|e| e.time <= first).filter_map(set).collect()
}

impl Player {
    /// Set `vm` up for `song`. The heavy work (instruments, reels, bodies)
    /// happens here, so call it before the audio stream starts.
    pub fn new(vm: &mut VoiceManager, song: Song) -> Self {
        register_channels(vm, &song);
        vm.song_sets = Some(sets_at_the_start(&song));
        let sample_rate = vm.sample_rate() as f64;
        self::lead_in(vm, &song, sample_rate, Part::Whole);
        let lead_in = (LEAD_IN_S * sample_rate) as u64;
        let end = end_seconds(&song);
        Player {
            takes: TakeOn::all(&song),
            events: song.events,
            next_event: 0,
            lead_in,
            cue_from: lead_in - (WAKE_S * sample_rate) as u64,
            cue: Arc::default(),
            frame: 0,
            sample_rate,
            end,
        }
    }

    /// One that plays at once, from `start` seconds on, a song that was cut to
    /// begin there (audition.rs).
    pub(crate) fn cut_in(vm: &mut VoiceManager, mut song: Song, start: f64) -> Self {
        song.events.iter_mut().for_each(|e| e.time += start);
        let frame = (start * vm.sample_rate() as f64).round() as u64;
        Player { lead_in: 0, frame, ..Player::new(vm, song) }
    }

    /// Go on at sample `frame` of another song with what comes there: `events`, which
    /// has the old ones then. The audio callback calls this, and it neither makes nor
    /// frees anything.
    pub(crate) fn go_on(&mut self, events: &mut Vec<SongEvent>, frame: u64, end: f64) {
        std::mem::swap(&mut self.events, events);
        (self.next_event, self.frame, self.end) = (0, frame, end);
    }

    /// When it is over, seconds.
    #[cfg(test)]
    pub(crate) fn ends_at(&self) -> f64 {
        self.end
    }

    /// How many samples of the song have been asked for.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Set it, from any thread, and the song starts: now, or once the sound
    /// has been on for `WAKE_S`.
    pub fn cue(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cue)
    }

    /// The song's second that comes next, below zero in the silence before it.
    pub fn place(&self) -> f64 {
        (self.frame as f64 - self.lead_in as f64) / self.sample_rate
    }

    /// Play an edited take from here on. One that hasn't begun starts when the
    /// song would start it if it were read again. The audio callback calls this,
    /// and it neither makes nor frees anything. The reel comes back when it isn't
    /// time yet: ask again at the next block.
    pub fn change_reel(&mut self, vm: &mut VoiceManager, reel: crate::sampler::Reel) -> Result<(), crate::sampler::Reel> {
        let Some(take) = self.takes.iter_mut().find(|t| t.slot == reel.slot) else {
            return Err(reel);
        };
        let at = (reel.placed.start - take.early).max(0.0);
        let first = self.events.partition_point(|e| e.time < take.at);
        let starts = |e: &SongEvent| matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == take.channel);
        let on = self.events[first..].iter().position(starts).map(|i| first + i);
        let on = on.filter(|&i| i >= self.next_event);
        if on.is_some() && at < self.frame as f64 / self.sample_rate {
            // It should be sounding already. Let the old one begin: the new
            // one then comes in at the right place.
            return Err(reel);
        }
        vm.sampler.change_reel(reel)?;
        if let Some(from) = on {
            // (after what is sent at the same time, where reading puts it)
            let to = self.events.partition_point(|e| e.time <= at);
            self.events[from].time = at;
            if to > from {
                self.events[from..to].rotate_left(1);
            } else {
                self.events[to..=from].rotate_right(1);
            }
        }
        take.at = at;
        Ok(())
    }

    /// Send `vm` what is due before its next sample.
    #[inline]
    pub fn step(&mut self, vm: &mut VoiceManager) {
        if self.lead_in > 0 {
            if self.lead_in > self.cue_from || !self.cue.load(Ordering::Relaxed) {
                self.lead_in -= 1;
                return;
            }
            self.lead_in = 0;
        }
        let t = self.frame as f64 / self.sample_rate;
        while let Some(event) = self.events.get(self.next_event).filter(|e| e.time <= t) {
            dispatch(vm, &event.kind);
            self.next_event += 1;
        }
        // A song may end with its pedal down. The instrument plays on, and
        // the last chord would keep its voice cards for good.
        if t >= self.end {
            self.end = f64::INFINITY;
            vm.set_song_pedal(false);
        }
        self.frame += 1;
    }
}

// An offline render on several threads, bit-identical to the serial loop.
//
// The engine is per-sample, and part of it listens to itself: the supply
// rail sags with the last sample's dry sum and every card reads it, cards
// bleed into their neighbours, cross-track routes and onset keys read last
// sample's taps. That part (the DESK: voice cards, voice box, drums, tape
// deck, strips, buses) is serial and stays serial. The rest is not in the
// loop:
//
//   - a physical instrument with no `excite=` hears nothing but its own
//     events, so it can be rendered AHEAD of the desk, each on its own;
//   - nothing after the summing amp feeds back into a source, so the master
//     chain can run BEHIND the desk, and in two halves (the effects, then
//     compressor, tape and output stage), each a pure function of the
//     stream before it.
//
// So a render is a small graph of stages, each a stream processor over
// blocks of frames, joined by bounded rings:
//
//     instrument 0 --+
//     instrument 1 --+--> desk --> effects --> tape and output
//     ...          --+        \--> (stems) one whole master chain per strip
//                              \--> (strips) the effects, and every strip beside them
//
// (listen.rs reads the desk's strips and the finished mix, both.)
//
// Each stage owns a VoiceManager of its own and is sent the song's events
// that concern it, at the sample they are due, through the engine's ordinary
// `dispatch`: there is one interpretation of an event, not two. A stage's
// arithmetic is the serial loop's own, on the same numbers in the same
// order, so where a block boundary falls and which thread runs it cannot
// change a bit (tests::threads_are_bit_identical).
//
// Any thread runs any stage that has input and room, the costliest work
// left first; threads with nothing to do sleep. (The card lanes,
// `PATINA_LANES`, split the desk itself with a spin barrier per sample, and
// need idle cores to pay; this needs none.)

use crate::physical::INSTRUMENT_CHANNEL_BASE;
use crate::shelf::{Kept, Shelf};
use crate::song::{dispatch, lead_in, register_part, Part, Song, SongEvent};
use crate::voice_manager::{BusFrame, MasterFrame, VoiceManager, VoiceSteal};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// Frames a stage renders at a time: a few milliseconds of work, so a
/// hand-over (microseconds) costs nothing.
const BLOCK: usize = 512;
/// Blocks a stage may run ahead of the next one.
const DEPTH: usize = 8;

/// The blocks between two stages.
struct Ring<T>(Vec<Mutex<Vec<T>>>);

impl<T> Ring<T> {
    fn new() -> Self {
        Ring((0..DEPTH).map(|_| Mutex::new(Vec::with_capacity(BLOCK))).collect())
    }

    /// Block `b`'s slot. Never contended: the scheduler lets nobody read a
    /// block before it is written nor write over one still to be read.
    fn at(&self, b: usize) -> MutexGuard<'_, Vec<T>> {
        self.0[b % DEPTH].lock().unwrap()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Song instrument `.0`, into ring `ahead[.1]`.
    Ahead(usize, usize),
    Desk,
    Effects,
    Output,
    /// Tapped strip k through a master chain of its own.
    Stem(usize),
    /// The effects, with the dry sum and the tapped strips beside them.
    Strips,
}

impl Kind {
    /// The part of the song an engine behind the desk is set up for.
    fn master(self) -> Part<'static> {
        Part::Master { effects: self != Kind::Output, out: matches!(self, Kind::Output | Kind::Stem(_)) }
    }
}

/// What a pipeline hands its caller.
#[derive(Clone, Copy)]
pub(crate) enum Outputs<'a> {
    /// The finished mix.
    Mix,
    /// Each of these channels' own output through a master chain of its own.
    Stems(&'a [u16]),
    /// What the bus compressor hears, the dry sum in it, and each of these
    /// channels' part of that sum, all at the mix's volume.
    Strips(&'a [u16]),
    /// The finished mix, and the desk's mix and these channels' strips beside
    /// it (`next_heard`).
    Heard(&'a [u16]),
}

struct Stage {
    kind: Kind,
    inputs: Vec<usize>,
    /// Stages that read this one's blocks; none: the caller does.
    readers: Vec<usize>,
    engine: Mutex<Engine>,
}

struct Engine {
    vm: VoiceManager,
    next_event: usize,
    /// What an instrument played before (shelf.rs).
    kept: Kept,
}

#[derive(Default)]
struct Progress {
    /// Blocks each stage has finished, and whether a thread is in it.
    done: Vec<usize>,
    busy: Vec<bool>,
    /// Seconds a block of each stage takes, a running mean.
    cost: Vec<f64>,
    /// Blocks the caller has read.
    taken: usize,
    quit: bool,
    failed: bool,
}

struct Graph {
    events: Vec<SongEvent>,
    sample_rate: f64,
    total: usize,
    blocks: usize,
    stages: Vec<Stage>,
    ahead: Vec<Ring<Option<(f32, f32)>>>,
    desk: Vec<Ring<BusFrame>>,
    effects: Ring<MasterFrame>,
    out: Vec<Ring<(f32, f32)>>,
    /// The caller reads the desk too: ring 0 is the mix, then its strips. And
    /// the gain the limiter holds each sample of `out` at.
    listening: bool,
    held: Ring<f32>,
    progress: Mutex<Progress>,
    moved: Condvar,
    stats: Mutex<(usize, Vec<VoiceSteal>)>,
}

/// A song being rendered by a graph of stages on several threads.
pub(crate) struct Pipeline {
    graph: Arc<Graph>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

/// Sets `failed` if its thread unwinds, so nobody waits for it.
struct Alarm<'a>(&'a Graph);

impl Drop for Alarm<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            if let Ok(mut p) = self.0.progress.lock() {
                p.failed = true;
            }
            self.0.moved.notify_all();
        }
    }
}

impl Graph {
    /// The caller reads this stage's blocks.
    fn is_read(&self, s: &Stage) -> bool {
        s.readers.is_empty() || (self.listening && s.kind == Kind::Desk)
    }

    /// The most urgent stage that can run now, marked busy.
    fn pick(&self, p: &mut Progress) -> Option<(usize, usize)> {
        let ready = |i: usize| {
            let (s, b) = (&self.stages[i], p.done[i]);
            !p.busy[i]
                && b < self.blocks
                && s.inputs.iter().all(|&j| p.done[j] > b)
                && s.readers.iter().all(|&j| b - p.done[j] < DEPTH)
                && (!self.is_read(s) || b - p.taken < DEPTH)
        };
        let left = |i: usize| p.cost[i] * (self.blocks - p.done[i]) as f64;
        let i = (0..self.stages.len()).filter(|&i| ready(i)).max_by(|&a, &b| left(a).total_cmp(&left(b)))?;
        p.busy[i] = true;
        Some((i, p.done[i]))
    }

    /// Run stage `i`'s block `b` and hand it on.
    fn run(&self, i: usize, b: usize) {
        let _alarm = Alarm(self);
        let start = Instant::now();
        self.render(&self.stages[i], b);
        let took = start.elapsed().as_secs_f64();
        let mut p = self.progress.lock().unwrap();
        p.cost[i] = if p.done[i] == 0 { took } else { 0.9 * p.cost[i] + 0.1 * took };
        p.done[i] += 1;
        p.busy[i] = false;
        drop(p);
        self.moved.notify_all();
    }

    fn render(&self, stage: &Stage, b: usize) {
        let mut engine = stage.engine.lock().unwrap();
        let Engine { vm, next_event, kept } = &mut *engine;
        let frames = b * BLOCK..((b + 1) * BLOCK).min(self.total);
        // the events due by a frame, those of this stage's
        let mut events = |vm: &mut VoiceManager, frame: usize| {
            let t = frame as f64 / self.sample_rate;
            let mut fired = false;
            while *next_event < self.events.len() && self.events[*next_event].time <= t {
                let kind = &self.events[*next_event].kind;
                let mine = match stage.kind {
                    Kind::Ahead(i, _) => kind.is_for_instrument(INSTRUMENT_CHANNEL_BASE + i as u16),
                    Kind::Desk => true,
                    Kind::Effects | Kind::Output | Kind::Stem(_) | Kind::Strips => kind.is_for_master(),
                };
                if mine {
                    dispatch(vm, kind);
                }
                *next_event += 1;
                fired = true;
            }
            vm.turn_macros();
            fired
        };
        match stage.kind {
            Kind::Ahead(i, ring) => {
                let mut out = self.ahead[ring].at(b);
                out.clear();
                if !kept.read(frames.len(), &mut out) {
                    for n in frames {
                        events(vm, n);
                        out.push(vm.instrument_next(i));
                    }
                    kept.write(&out);
                }
            }
            Kind::Desk => {
                let ahead: Vec<_> = self
                    .stages
                    .iter()
                    .filter_map(|s| match s.kind {
                        Kind::Ahead(i, ring) => Some((i, self.ahead[ring].at(b))),
                        _ => None,
                    })
                    .collect();
                let mut out: Vec<_> = self.desk.iter().map(|r| r.at(b)).collect();
                out.iter_mut().for_each(|o| o.clear());
                // the mix comes first, unless only stems are wanted
                let mixed = !matches!(self.stages[stage.readers[0]].kind, Kind::Stem(_)) as usize;
                let mut peak = 0;
                for (k, n) in frames.enumerate() {
                    if events(vm, n) {
                        peak = peak.max(vm.voices.iter().filter(|v| v.is_active()).count());
                    }
                    for (i, a) in &ahead {
                        vm.feed_ahead(*i, a[k]);
                    }
                    let mix = vm.desk_next();
                    if mixed == 1 {
                        out[0].push(mix);
                    }
                    for (o, f) in out[mixed..].iter_mut().zip(vm.stem_frames()) {
                        o.push(*f);
                    }
                }
                let mut stats = self.stats.lock().unwrap();
                stats.0 = stats.0.max(peak);
                stats.1.clear();
                stats.1.extend_from_slice(vm.voice_steals());
            }
            Kind::Effects => {
                let (input, mut out) = (self.desk[0].at(b), self.effects.at(b));
                out.clear();
                for (f, n) in input.iter().zip(frames) {
                    events(vm, n);
                    out.push(vm.master_effects(*f));
                }
            }
            Kind::Output => {
                let (input, mut out) = (self.effects.at(b), self.out[0].at(b));
                let mut held = self.held.at(b);
                held.clear();
                out.clear();
                for (f, n) in input.iter().zip(frames) {
                    events(vm, n);
                    out.push(vm.master_out(*f));
                    if self.listening {
                        held.push(vm.limiter_holds());
                    }
                }
            }
            Kind::Stem(s) => {
                let (input, mut out) = (self.desk[s].at(b), self.out[s].at(b));
                out.clear();
                for (f, n) in input.iter().zip(frames) {
                    events(vm, n);
                    let m = vm.master_effects(*f);
                    out.push(vm.master_out(m));
                }
            }
            Kind::Strips => {
                let input: Vec<_> = self.desk.iter().map(|r| r.at(b)).collect();
                let mut out: Vec<_> = self.out.iter().map(|r| r.at(b)).collect();
                out.iter_mut().for_each(|o| o.clear());
                for (k, n) in frames.enumerate() {
                    events(vm, n);
                    let heard = vm.master_effects(input[0][k]);
                    out[0].push((heard.left, heard.right));
                    let g = vm.bus_gain();
                    for (o, f) in out[1..].iter_mut().zip(&input) {
                        o.push((f[k].left * g, f[k].right * g));
                    }
                }
            }
        }
    }

    fn work(&self) {
        crate::voice_manager::prefer_performance_cores();
        let mut p = self.progress.lock().unwrap();
        loop {
            if p.quit || p.failed {
                return;
            }
            match self.pick(&mut p) {
                Some((i, b)) => {
                    drop(p);
                    self.run(i, b);
                    p = self.progress.lock().unwrap();
                }
                None => p = self.moved.wait(p).unwrap(),
            }
        }
    }
}

impl Pipeline {
    /// `total` frames of `song` on `threads` threads (the caller's is one).
    /// `solo`: the channels heard.
    pub(crate) fn new(
        song: &Song,
        sample_rate: f32,
        total: usize,
        threads: usize,
        solo: Option<Vec<u16>>,
        outputs: Outputs,
        card_lanes: usize,
    ) -> Self {
        Self::graph(song, sample_rate, total, threads, solo, outputs, None, card_lanes)
    }

    /// The whole mix, and these channels' strips beside it (`next_heard`).
    /// Instruments that have not changed come from the `shelf`.
    pub(crate) fn listening(
        song: &Song,
        sample_rate: f32,
        total: usize,
        threads: usize,
        solo: Option<Vec<u16>>,
        strips: &[u16],
        shelf: Option<&Shelf>,
    ) -> Self {
        Self::graph(song, sample_rate, total, threads, solo, Outputs::Heard(strips), shelf, 1)
    }

    #[allow(clippy::too_many_arguments)]
    fn graph(
        song: &Song,
        sample_rate: f32,
        total: usize,
        threads: usize,
        solo: Option<Vec<u16>>,
        outputs: Outputs,
        shelf: Option<&Shelf>,
        card_lanes: usize,
    ) -> Self {
        let ahead: Vec<usize> =
            (0..song.instruments.len()).filter(|&i| song.instruments[i].excite.is_none()).collect();
        let engine = |cards: usize, part: Part| {
            let mut vm = VoiceManager::new(sample_rate, cards);
            vm.warm_up();
            register_part(&mut vm, song, part);
            if matches!(part, Part::Master { .. }) {
                lead_in(&mut vm, song, sample_rate as f64, part);
            }
            Engine { vm, next_event: 0, kept: Kept::No }
        };
        let n = ahead.len();
        // the stages behind the desk, the rings out of it, and those out of them
        let (after, taps, outs): (Vec<Kind>, usize, usize) = match outputs {
            Outputs::Mix => (vec![Kind::Effects, Kind::Output], 1, 1),
            Outputs::Stems(c) => ((0..c.len()).map(Kind::Stem).collect(), c.len(), c.len()),
            Outputs::Strips(c) => (vec![Kind::Strips], 1 + c.len(), 2 + c.len()),
            Outputs::Heard(c) => (vec![Kind::Effects, Kind::Output], 1 + c.len(), 1),
        };
        // (side by side: before a late start each has a run of its own to make)
        let (mut desk, masters) = std::thread::scope(|s| {
            let engine = &engine;
            let masters: Vec<_> = after.iter().map(|k| s.spawn(move || engine(0, k.master()))).collect();
            let mut desk = VoiceManager::new(sample_rate, crate::song::OFFLINE_CARDS);
            match solo {
                Some(set) => desk.set_solo_set(set),
                None => desk.set_solo(None),
            }
            desk.warm_up();
            let part = Part::Desk { ahead: &ahead };
            register_part(&mut desk, song, part);
            lead_in(&mut desk, song, sample_rate as f64, part);
            let masters: Vec<Engine> = masters.into_iter().map(|m| m.join().expect("a master chain")).collect();
            (desk, masters)
        });
        if let Outputs::Stems(channels) | Outputs::Strips(channels) | Outputs::Heard(channels) = outputs {
            desk.tap_stems(channels);
        }
        desk.set_card_lanes(card_lanes);

        let mut stages: Vec<Stage> = ahead
            .iter()
            .enumerate()
            .map(|(ring, &i)| {
                let open = desk.strip_rings(INSTRUMENT_CHANNEL_BASE + i as u16);
                let kept = shelf.map_or(Kept::No, |s| s.find(song, i, open, sample_rate, total));
                let engine = match kept {
                    // (nothing to play: an engine without the instrument)
                    Kept::Here(_) => Engine { vm: VoiceManager::new(sample_rate, 0), next_event: 0, kept },
                    _ => Engine { kept, ..engine(0, Part::Ahead { index: i, open }) },
                };
                Stage {
                    kind: Kind::Ahead(i, ring),
                    inputs: Vec::new(),
                    readers: vec![n],
                    engine: Mutex::new(engine),
                }
            })
            .collect();
        stages.push(Stage {
            kind: Kind::Desk,
            inputs: (0..n).collect(),
            readers: match outputs {
                Outputs::Stems(_) => (n + 1..n + 1 + after.len()).collect(),
                _ => vec![n + 1],
            },
            engine: Mutex::new(Engine { vm: desk, next_event: 0, kept: Kept::No }),
        });
        for (kind, engine) in after.into_iter().zip(masters) {
            let last = kind != Kind::Effects;
            stages.push(Stage {
                kind,
                inputs: vec![if kind == Kind::Output { n + 1 } else { n }],
                readers: if last { Vec::new() } else { vec![n + 2] },
                engine: Mutex::new(engine),
            });
        }
        let count = stages.len();
        let graph = Arc::new(Graph {
            events: song.events.clone(),
            sample_rate: sample_rate as f64,
            total,
            blocks: total.div_ceil(BLOCK),
            stages,
            ahead: ahead.iter().map(|_| Ring::new()).collect(),
            desk: (0..taps).map(|_| Ring::new()).collect(),
            effects: Ring::new(),
            out: (0..outs).map(|_| Ring::new()).collect(),
            listening: matches!(outputs, Outputs::Heard(_)),
            held: Ring::new(),
            progress: Mutex::new(Progress {
                done: vec![0; count],
                busy: vec![false; count],
                cost: vec![1.0; count],
                ..Progress::default()
            }),
            moved: Condvar::new(),
            stats: Mutex::default(),
        });
        let workers = (1..threads.min(count))
            .map(|k| {
                let g = Arc::clone(&graph);
                std::thread::Builder::new()
                    .name(format!("patina-render-{k}"))
                    .spawn(move || g.work())
                    .expect("spawn render thread")
            })
            .collect();
        Self { graph, workers }
    }

    /// The next block of every output, in order, into `into` (cleared
    /// first). False at the end. The calling thread works while it waits.
    pub(crate) fn next_block(&mut self, into: &mut [Vec<(f32, f32)>]) -> bool {
        let Some(b) = self.wait() else { return false };
        for (o, r) in into.iter_mut().zip(&self.graph.out) {
            o.clear();
            o.extend_from_slice(&r.at(b));
        }
        self.taken();
        true
    }

    /// The next block of a `listening` render: the mix as it leaves the desk
    /// and then its strips, the finished mix, and the gain its limiter holds
    /// it at. False at the end.
    pub(crate) fn next_heard(&mut self, hear: impl FnOnce(&[MutexGuard<Vec<BusFrame>>], &[(f32, f32)], &[f32])) -> bool {
        let Some(b) = self.wait() else { return false };
        let g = &*self.graph;
        let desk: Vec<_> = g.desk.iter().map(|r| r.at(b)).collect();
        hear(&desk, &g.out[0].at(b), &g.held.at(b));
        drop(desk);
        self.taken();
        true
    }

    /// Work until the next block is there: which one (None: that was all).
    fn wait(&self) -> Option<usize> {
        let g = &*self.graph;
        let mut p = g.progress.lock().unwrap();
        let b = p.taken;
        if b == g.blocks {
            return None;
        }
        loop {
            assert!(!p.failed, "a render thread failed");
            let ready = g.stages.iter().zip(&p.done).all(|(s, &d)| !s.readers.is_empty() || d > b);
            if ready {
                break;
            }
            match g.pick(&mut p) {
                Some((i, b)) => {
                    drop(p);
                    g.run(i, b);
                    p = g.progress.lock().unwrap();
                }
                None => p = g.moved.wait(p).unwrap(),
            }
        }
        Some(b)
    }

    /// The caller is done with that block.
    fn taken(&self) {
        self.graph.progress.lock().unwrap().taken += 1;
        self.graph.moved.notify_all();
    }

    /// The most voice cards sounding at once, and the voice-cap losses.
    pub(crate) fn stats(&self) -> (usize, Vec<VoiceSteal>) {
        self.graph.stats.lock().unwrap().clone()
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        if let Ok(mut p) = self.graph.progress.lock() {
            p.quit = true;
        }
        self.graph.moved.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{offline_frames, parse_song_text, render_offline_solo, render_offline_threads};

    /// Something on every stage: instruments rendered ahead (one with an
    /// insert that rings, one that sleeps), one excited by another track and
    /// so on the desk, cards, two boards, strips with memory, a bus, sends,
    /// and lanes on the effects, the tape, the bus glitch, the limiter and
    /// the finished mix.
    const SONG: &str = "bpm 150\ntail 0.7\n\
        automate reverb_wet\n0.1 0.4:4\n\
        automate tape_drive\n0.2 0.6:4\n\
        automate comp_in\n1\n\
        automate limit\n-2\n\
        automate spring\n0.2\n\
        automate stutter\n0 >3 16 >3.5 0\n\
        track gtr guitar=steel vel=0.7 reverb_send=0.2\nC:2=d.du G:2=d.du\n\
        track wire string str_decay=2 eq_low=3 echo_send=0.2\nC3:0.5 R:0.5 G3:1\n\
        track bell modal=bell\nR:1.5 C5:0.5\n\
        track vln violin=strad\nD4:1d A4:1u\n\
        track pno piano vel=0.5\n[C4 E4]:1 G4:1\n\
        track body modal=plate excite=beat\nR:1\n\
        track pad gran_send=0.4 comp=-20 ott=0.4\n[C3 E3 G3]:2 [D3 F3 A3]:2\n\
        track lead chorus_send=0.4 duck=0.6 mono_below=600 stereo=1.4 stereo_from=3000\n(C5:0.5 G4:0.5)x4\n\
        track beat kit=909\n(BD CH SD CH)x1\n\
        track hats kit=909 deess=5\n(CH:0.5 CH:0.5)x4\n\
        bus keys tracks=pad,lead gain=0.8 eq_high=2\n\
        bus mix shape=xxx. eq_low=2\n\
        automate mix.eq_high\n0 3:4\n";

    #[test]
    fn threads_are_bit_identical() {
        let song = parse_song_text(SONG).unwrap();
        let serial: Vec<_> = render_offline_solo(&song, 48000.0, None).collect();
        assert!(serial.iter().any(|s| s.0.abs() > 0.01));
        for threads in [2, 4] {
            let r = render_offline_threads(&song, 48000.0, None, threads);
            assert_eq!(r.len(), serial.len());
            for (i, (a, b)) in serial.iter().zip(r).enumerate() {
                assert!(
                    a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits(),
                    "{threads} threads, sample {i}: {a:?} vs {b:?}"
                );
            }
        }
    }

    /// A render dropped half way stops its threads; its statistics are the
    /// serial render's.
    #[test]
    fn a_render_can_be_dropped_and_counts_voices() {
        let song = parse_song_text(SONG).unwrap();
        let mut a = render_offline_threads(&song, 48000.0, None, 3);
        assert_eq!(a.by_ref().take(3000).count(), 3000);
        drop(a);
        let mut a = render_offline_threads(&song, 48000.0, None, 3);
        let mut b = render_offline_solo(&song, 48000.0, None);
        assert_eq!(a.by_ref().count(), b.by_ref().count());
        assert_eq!(a.peak_voices(), b.peak_voices());
    }

    /// A stem from the one pass is the stem a solo renders, but for the
    /// rail: the one pass sags with the whole mix, as the mix does.
    #[test]
    fn one_pass_stems_are_the_solos() {
        let song = parse_song_text(SONG).unwrap();
        let names = ["gtr", "wire", "beat"];
        let ch: Vec<u16> =
            names.iter().map(|n| song.tracks.iter().find(|t| t.0 == *n).unwrap().1).collect();
        let total = offline_frames(&song, 48000.0);
        let mut p = Pipeline::new(&song, 48000.0, total, 3, None, Outputs::Stems(&ch), 1);
        let (mut blocks, mut stems) = (vec![Vec::new(); 3], vec![Vec::new(); 3]);
        while p.next_block(&mut blocks) {
            stems.iter_mut().zip(&blocks).for_each(|(s, b)| s.extend_from_slice(b));
        }
        for ((name, &c), stem) in names.iter().zip(&ch).zip(&stems) {
            assert_eq!(stem.len(), total);
            let (mut diff, mut power) = (0.0f64, 0.0f64);
            for (a, b) in stem.iter().zip(render_offline_solo(&song, 48000.0, Some(c))) {
                diff += ((a.0 - b.0) as f64).powi(2);
                power += (b.0 as f64).powi(2);
            }
            assert!(power > 1e-3, "{name} sounds");
            assert!(diff < 1e-6 * power, "{name}: {:.1} dB", 10.0 * (diff / power).log10());
        }
    }

    /// The strips and the rooms are what the bus compressor hears: the first
    /// output is the serial loop's to the bit, and the strips are its dry sum.
    #[test]
    fn the_strips_are_the_dry_sum() {
        let song = parse_song_text(SONG).unwrap();
        // (a bus stands for its tracks, and the mix is not a strip)
        let heard = |c: u16| {
            c != crate::voice_manager::MIX_CHANNEL && !song.mix.buses.iter().any(|(_, m)| m.contains(&c))
        };
        let mut channels: Vec<u16> = song.tracks.iter().map(|t| t.1).filter(|&c| heard(c)).collect();
        channels.dedup();
        let total = offline_frames(&song, 48000.0);
        let mut p = Pipeline::new(&song, 48000.0, total, 3, None, Outputs::Strips(&channels), 1);
        let mut blocks = vec![Vec::new(); channels.len() + 2];
        let mut vm = VoiceManager::new(48000.0, crate::song::OFFLINE_CARDS);
        vm.set_solo(None);
        vm.warm_up();
        register_part(&mut vm, &song, Part::Whole);
        lead_in(&mut vm, &song, 48000.0, Part::Whole);
        let (mut n, mut next, mut off, mut power) = (0, 0, 0.0f64, 0.0f64);
        while p.next_block(&mut blocks) {
            for k in 0..blocks[0].len() {
                while next < song.events.len() && song.events[next].time <= n as f64 / 48000.0 {
                    dispatch(&mut vm, &song.events[next].kind);
                    next += 1;
                }
                let desk = vm.desk_next();
                let m = vm.master_effects(desk);
                assert_eq!(blocks[0][k], (m.left, m.right), "sample {n}");
                vm.master_out(m);
                let dry = blocks[1][k].0 as f64;
                off += (dry - blocks[2..].iter().map(|b| b[k].0 as f64).sum::<f64>()).powi(2);
                power += dry * dry;
                n += 1;
            }
        }
        assert_eq!(n, total);
        assert!(power > 1.0, "it sounds");
        assert!(off < 1e-10 * power, "{:.1} dB", 10.0 * (off / power).log10());
    }
}

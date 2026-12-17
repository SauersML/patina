// src/tune/splice.rs
//
// An edited take goes into the song that is playing.
//
// `Splicer` is the note page's end of it: on a thread of its own the whole take
// is tuned again, by the function that reading the song uses, so what is heard
// is what the saved song will play. The finished reel lies in the `Tray` until
// the audio callback puts it on the deck; the reel it replaced comes back the
// same way, to be freed. The callback makes and frees nothing, and it only ever
// tries the lock. Nobody sleeps on that lock either, because waking a sleeper
// would be a system call: whoever finds it taken comes back a little later.
//
// A tray belongs to one engine. It stays when the sound output goes, so a reel
// that nobody has fetched yet is played on the next output.
//
// The page can send the song to another place (`Line::play`, watch.rs), and there
// a new engine begins. So the splicer keeps the song as well, and every reel goes
// in there first.

use super::{correct, reel_of, Analysis, Plan};
use crate::sampler::{Reel, SampleData, MAX_SLOTS};
use crate::song::{Player, Song};
use crate::voice_manager::VoiceManager;
use parking_lot::{Mutex, MutexGuard};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often somebody looks for replaced reels while there may be one.
const TIDY: Duration = Duration::from_millis(250);

/// A lock that the audio callback tries. It holds it for a few instructions.
pub(super) fn wait_for<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    loop {
        if let Some(guard) = lock.try_lock() {
            return guard;
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// A take as it is to be sung now, for the deck's `slot`.
pub struct Edit {
    pub slot: usize,
    pub take: Arc<SampleData>,
    pub an: Analysis,
    pub plans: Vec<Plan>,
    pub at_s: f64,
}

impl Edit {
    fn sing(&self) -> Reel {
        let sung = correct(&self.take.left, &self.take.right, &self.an, &self.plans);
        let (data, placed, _) = reel_of(&sung, self.take.rate, self.at_s);
        Reel { slot: self.slot, data: Arc::new(data), placed }
    }
}

/// Edited reels on their way to an engine, and replaced ones on their way back.
pub struct Tray {
    reels: Mutex<Reels>,
    /// The callback has something to do here.
    open: AtomicBool,
}

struct Reels {
    new: Vec<Reel>,
    old: Vec<Arc<SampleData>>,
}

impl Default for Tray {
    fn default() -> Tray {
        // (one of each for every slot, so that neither grows in the callback)
        let reels = Reels { new: Vec::with_capacity(MAX_SLOTS), old: Vec::with_capacity(MAX_SLOTS) };
        Tray { reels: Mutex::new(reels), open: AtomicBool::new(false) }
    }
}

impl Tray {
    /// In the audio callback, before its samples. A song that nobody edits
    /// costs one look at `open`.
    pub fn pass(&self, vm: &mut VoiceManager, song: &mut Player) {
        if !self.open.load(Ordering::Relaxed) {
            return;
        }
        let Some(mut reels) = self.reels.try_lock() else { return };
        let Reels { new, old } = &mut *reels;
        while old.len() < old.capacity() {
            let Some(reel) = vm.sampler.take_back() else { break };
            old.push(reel);
        }
        for _ in 0..new.len() {
            // (one that isn't due yet goes to the end of the line)
            if let Err(reel) = song.change_reel(vm, new.remove(0)) {
                new.push(reel);
            }
        }
        self.open.store(!new.is_empty() || vm.sampler.has_replaced(), Ordering::Relaxed);
    }

    /// The newest reel of a slot takes the place of one that nobody fetched.
    fn put(&self, reel: Reel) {
        let mut reels = wait_for(&self.reels);
        let unheard = reels.new.iter().position(|r| r.slot == reel.slot);
        let unheard = unheard.map(|i| reels.new.swap_remove(i));
        reels.new.push(reel);
        self.open.store(true, Ordering::Relaxed);
        drop(reels);
        drop(unheard);
    }

    /// Free what came back. True while more may come.
    fn tidy(&self) -> bool {
        loop {
            let mut reels = wait_for(&self.reels);
            let old = reels.old.pop();
            let open = self.open.load(Ordering::Relaxed);
            drop(reels);
            if old.is_none() {
                return open;
            }
        }
    }
}

/// How the thread is getting on: the last edit that is through, how many
/// milliseconds it took, and whether one could not be sung.
#[derive(Default)]
struct Progress {
    done: AtomicU64,
    took: AtomicU32,
    failed: AtomicBool,
}

/// Sings edited takes for the song: the one that plays, and the one to play next.
pub struct Splicer {
    /// None: the song that plays has its edits from its file (`--watch`).
    tray: Option<Arc<Tray>>,
    song: Arc<Mutex<Song>>,
    /// The reels that the last copy of the song has.
    copied: Vec<Arc<SampleData>>,
    /// The thread is there from the first edit on.
    edits: Option<Sender<(u64, Edit)>>,
    asked: u64,
    progress: Arc<Progress>,
}

impl Splicer {
    pub fn new(song: Song, tray: Option<Arc<Tray>>) -> Splicer {
        let song = Arc::new(Mutex::new(song));
        Splicer { tray, song, copied: Vec::new(), edits: None, asked: 0, progress: Arc::default() }
    }

    /// The song with every edit that is sung by now, for a new engine.
    pub fn song(&mut self) -> Song {
        let song = self.song.lock().clone();
        self.copied = song.samplers.iter().map(|on| Arc::clone(&on.data)).collect();
        song
    }

    /// When the song is over, played live, seconds.
    pub fn is_over_at(&self) -> f64 {
        self.song.lock().is_over_at()
    }

    /// That song is heard now. What was sung since it was copied may have gone to
    /// the engine before, so it is sent once more.
    pub fn catch_up(&self) {
        let Some(tray) = &self.tray else { return };
        let song = self.song.lock();
        for (slot, (on, copied)) in song.samplers.iter().zip(&self.copied).enumerate() {
            if let Some(placed) = on.cfg.placed.filter(|_| !Arc::ptr_eq(&on.data, copied)) {
                tray.put(Reel { slot, data: Arc::clone(&on.data), placed });
            }
        }
    }

    /// Sing this take when the one before it is done. If still another edit of
    /// it comes until then, this one is left out.
    pub fn ask(&mut self, edit: Edit) {
        self.asked += 1;
        let edits = self.edits.get_or_insert_with(|| {
            let (send, receive) = channel();
            let (tray, song) = (self.tray.clone(), Arc::clone(&self.song));
            let progress = Arc::clone(&self.progress);
            std::thread::spawn(move || work(&receive, tray.as_deref(), &song, &progress));
            send
        });
        // (the thread ends when this goes, and not before)
        let _ = edits.send((self.asked, edit));
    }

    /// Is an edit still being sung?
    pub fn busy(&self) -> bool {
        self.progress.done.load(Ordering::Acquire) < self.asked
    }

    /// How long the last one took, seconds; 0 before the first.
    pub fn took(&self) -> f64 {
        self.progress.took.load(Ordering::Relaxed) as f64 / 1000.0
    }

    #[cfg(test)]
    pub(super) fn takes(&self, secs: f64) {
        self.progress.took.store((1000.0 * secs) as u32, Ordering::Relaxed);
    }

    /// Has one failed since the last look?
    pub fn failed(&self) -> bool {
        self.progress.failed.swap(false, Ordering::Relaxed)
    }
}

fn work(edits: &Receiver<(u64, Edit)>, tray: Option<&Tray>, song: &Mutex<Song>, progress: &Progress) {
    let mut waiting: Vec<(u64, Edit)> = Vec::new();
    loop {
        let more = tray.is_some_and(Tray::tidy);
        if waiting.is_empty() {
            let next = if more {
                edits.recv_timeout(TIDY)
            } else {
                edits.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(edit) => waiting.push(edit),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        for edit in edits.try_iter() {
            waiting.retain(|w| w.1.slot != edit.1.slot);
            waiting.push(edit);
        }
        let (turn, edit) = waiting.remove(0);
        let begun = Instant::now();
        // One that can't be sung leaves the song as it was
        match catch_unwind(AssertUnwindSafe(|| edit.sing())) {
            Ok(reel) => {
                song.lock().change_reel(&reel);
                if let Some(tray) = tray {
                    tray.put(reel);
                }
                progress.took.store(begun.elapsed().as_millis() as u32, Ordering::Relaxed);
            }
            Err(_) => progress.failed.store(true, Ordering::Relaxed),
        }
        // (whoever sees this sees the rest of it too)
        progress.done.store(turn, Ordering::Release);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::roll::tests::Song;
    use super::super::tests::sing;
    use super::super::{analyze, plan, PitchSet, Request};
    use super::*;
    use crate::audition::Audition;
    use crate::song::load_song;

    const RATE: f32 = 24000.0;
    const OUT: f64 = 48000.0;

    /// A song on an engine, and what the audio callback does with it.
    pub(crate) struct Stage {
        vm: VoiceManager,
        song: Player,
        pub(crate) tray: Arc<Tray>,
    }

    impl Stage {
        /// As the window opens the song at `path`: it begins after 0.4 s.
        pub(crate) fn new(path: &str) -> Stage {
            Stage::on(path, Arc::default())
        }

        pub(crate) fn on(path: &str, tray: Arc<Tray>) -> Stage {
            let mut vm = VoiceManager::new(OUT as f32, 10);
            let song = Player::new(&mut vm, load_song(path).unwrap());
            song.cue().store(true, Ordering::Relaxed);
            Stage { vm, song, tray }
        }

        /// The song sent to this second, as `Line::play` does it (watch.rs), but
        /// with half a second before it.
        fn sent(path: &str, secs: f64) -> Stage {
            let mut song = load_song(path).unwrap();
            let there = Audition { range: Some(format!("{secs}s..")), preroll: 0.5, ..Audition::default() };
            let start = secs - there.cut(&mut song).unwrap().preroll_s;
            let mut vm = VoiceManager::new(OUT as f32, 10);
            let song = Player::cut_in(&mut vm, song, start);
            Stage { vm, song, tray: Arc::default() }
        }

        /// Play this long, in blocks of 64.
        pub(crate) fn play(&mut self, secs: f64) -> Vec<f32> {
            let mut out = Vec::new();
            for _ in 0..(secs * OUT / 64.0).round() as usize {
                self.tray.pass(&mut self.vm, &mut self.song);
                for _ in 0..64 {
                    self.song.step(&mut self.vm);
                    out.push(self.vm.render_next().0);
                }
            }
            out
        }

        pub(crate) fn waiting(&self) -> usize {
            wait_for(&self.tray.reels).new.len()
        }
    }

    /// What reading the song puts on the deck.
    fn read(path: &str) -> Reel {
        let song = load_song(path).unwrap();
        let slot = song.vocals[0].slot;
        let on = &song.samplers[slot];
        Reel { slot, data: Arc::clone(&on.data), placed: on.cfg.placed.unwrap() }
    }

    fn largest(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    /// How far `a` is from `b`, dB under `b`.
    fn apart(a: &[f32], b: &[f32]) -> f64 {
        let sum = |x: &mut dyn Iterator<Item = f32>| x.map(|x| (x as f64).powi(2)).sum::<f64>();
        assert!(a.len() == b.len() && largest(b) > 0.01, "silence");
        let off = sum(&mut a.iter().zip(b).map(|(a, b)| a - b));
        10.0 * (off / sum(&mut b.iter().copied()) + 1e-30).log10()
    }

    // The take has A3 into C4 from 0 to 1.2 s, G3 from 1.7 s to 2.5 s, and is
    // 2.8 s long.
    const UP: &str = "tune lead all pitch=+1\n";
    const EARLY: &str = "tune lead 1 shift=-0.2\n";
    const LONG: &str = "tune lead 3 len=4\n";

    #[test]
    fn a_take_that_has_not_begun_starts_where_the_saved_song_starts_it() {
        let song = Song::new("starts");
        for (options, at, before, after) in [
            ("", 4.0, "", UP),
            ("", 4.0, "", EARLY),
            ("", 4.0, EARLY, UP),
            // (what would come before the song is cut off)
            ("", 0.0, "", EARLY),
            ("", 0.0, EARLY, ""),
            // (a tape that wanders plays late, so its notes go out early)
            ("wow=0.5", 4.0, "", EARLY),
        ] {
            let case = format!("{options} at={at}: {before:?} to {after:?}");
            song.write(options, at, before);
            let old = Stage::new(&song.path()).play(5.0);
            let mut stage = Stage::new(&song.path());
            song.write(options, at, after);
            stage.tray.put(read(&song.path()));
            let heard = stage.play(5.0);
            assert!(heard == Stage::new(&song.path()).play(5.0), "{case}: not the saved song");
            assert!(heard != old && largest(&heard) > 0.01, "{case}: nothing is changed");
        }
    }

    #[test]
    fn the_song_to_play_has_an_edit_where_the_saved_song_has_it() {
        let song = Song::new("kept");
        for (options, at, before, after) in [
            ("", 4.0, "", UP),
            ("", 4.0, "", EARLY),
            ("", 4.0, EARLY, UP),
            ("", 4.0, "", LONG),
            ("", 0.0, "", EARLY),
            ("", 0.0, EARLY, ""),
            ("wow=0.5", 4.0, "", EARLY),
        ] {
            let case = format!("{options} at={at}: {before:?} to {after:?}");
            song.write(options, at, before);
            let mut kept = load_song(&song.path()).unwrap();
            song.write(options, at, after);
            let mut saved = load_song(&song.path()).unwrap();
            let reel = read(&song.path());
            kept.change_reel(&reel);
            let events = |song: &crate::song::Song| format!("{:?}", song.events);
            assert_eq!(events(&kept), events(&saved), "{case}");
            assert_eq!(kept.samplers[reel.slot].cfg.placed, saved.samplers[reel.slot].cfg.placed, "{case}");
            // (what comes of the tuning is large, and doesn't go along)
            assert!(saved.copy_to_play().vocals[0].result.is_none() && saved.vocals[0].result.is_some());
        }
    }

    #[test]
    fn a_take_that_plays_goes_on_at_the_same_place() {
        let song = Song::new("goes-on");
        let both = format!("{UP}{EARLY}");
        // In the middle of C4, 0.9 s into the take. When the edited take should
        // have begun already, but the old one begins only in 50 ms. And when the
        // old one has begun, and the edited one begins only in 70 ms.
        for (before, after, change, waits) in [
            ("", UP, 3.3, false),
            ("", both.as_str(), 3.3, false),
            ("", EARLY, 2.35, true),
            (EARLY, "", 2.33, true),
        ] {
            song.write("", 4.0, before);
            let mut stage = Stage::new(&song.path());
            let first = stage.play(change);
            song.write("", 4.0, after);
            stage.tray.put(read(&song.path()));
            let mut rest = stage.play(0.02);
            assert_eq!(stage.waiting(), waits as usize, "{after:?}");
            rest.extend(stage.play(1.5));
            assert_eq!(stage.waiting(), 0);
            // the old reel has come back, and nobody has freed it
            assert!(!stage.vm.sampler.has_replaced() && !stage.tray.open.load(Ordering::Relaxed));
            assert_eq!(wait_for(&stage.tray.reels).old.len(), 1);
            let again = Stage::new(&song.path()).play(5.0);
            let settled = first.len() + (0.15 * OUT) as usize;
            let end = first.len() + rest.len();
            let db = apart(&rest[settled - first.len()..], &again[settled..end]);
            assert!(db < -50.0, "{after:?}: {db:.1} dB from the saved song");
            // The next one can come, and its predecessor comes back too
            stage.tray.put(read(&song.path()));
            stage.play(0.1);
            assert_eq!(wait_for(&stage.tray.reels).old.len(), 2);
        }
    }

    #[test]
    fn an_edit_arrives_after_a_jump_too() {
        let song = Song::new("jump");
        // The take plays from 2.0 s to 4.8 s. The song is sent to a place before
        // it, and into the middle of C4
        for place in [2.0, 3.3] {
            song.write("", 4.0, "");
            let mut stage = Stage::sent(&song.path(), place);
            let old = Stage::sent(&song.path(), place).play(2.0);
            song.write("", 4.0, UP);
            stage.tray.put(read(&song.path()));
            let heard = stage.play(2.0);
            assert_eq!(stage.waiting(), 0, "sent to {place} s: nobody takes the edit");
            // (a song begins after 0.4 s, and this one half a second early)
            let from = ((place - 0.5 + 0.4) * OUT).round() as usize;
            let all = Stage::new(&song.path()).play(6.0);
            let settled = (0.7 * OUT) as usize;
            let saved = &all[from + settled..from + heard.len()];
            let db = apart(&heard[settled..], saved);
            assert!(db < -50.0, "sent to {place} s: {db:.1} dB from the saved song");
            assert!(apart(&old[settled..], saved) > -20.0, "sent to {place} s: nothing is changed");
        }
        // And past it, where nobody will hear it: it doesn't wait for ever
        let long = "track b modal=bar\n(A3:4)x16\n";
        song.write("", 4.0, long);
        let mut stage = Stage::sent(&song.path(), 20.0);
        song.write("", 4.0, &format!("{UP}{long}"));
        stage.tray.put(read(&song.path()));
        stage.play(0.1);
        assert_eq!(stage.waiting(), 0, "the edit of a take that is over waits for ever");
    }

    #[test]
    fn a_take_of_another_length_plays_to_its_own_end() {
        let song = Song::new("length");
        // G3 is held till 3.7 s of the take, and at 2.0 s it gets that long
        song.write("", 4.0, "");
        let mut stage = Stage::new(&song.path());
        stage.play(4.4);
        song.write("", 4.0, LONG);
        stage.tray.put(read(&song.path()));
        let rest = stage.play(2.5);
        let all = Stage::new(&song.path()).play(7.0);
        let end = (1.3 * OUT) as usize..(1.6 * OUT) as usize; // 3.3 s to 3.6 s
        let from = all.len() - (2.6 * OUT) as usize;
        let db = apart(&rest[end.clone()], &all[from + end.start..from + end.end]);
        assert!(db < -50.0, "its end is {db:.1} dB from the saved song");

        // And back, at a place where the short one is over
        let mut stage = Stage::new(&song.path());
        let first = stage.play(5.7);
        song.write("", 4.0, "");
        stage.tray.put(read(&song.path()));
        let rest = stage.play(1.0);
        assert!(largest(&first[first.len() - 4800..]) > 0.01, "the long note is over too");
        assert!(largest(&rest[4800..]) < 1e-3, "something is left: {}", largest(&rest[4800..]));
        assert!(!stage.vm.sampler.has_replaced() && !stage.vm.sampler.any_active());
    }

    /// One held note, `up` cents higher than it was sung.
    fn edit(up: f64) -> Edit {
        let x = sing(&|_| 5700.0, 0.6, RATE);
        let take = SampleData { left: x.clone(), right: x, rate: RATE as u32 };
        let an = analyze(&take.left, take.rate);
        let mut req = Request::default();
        req.defaults.pitch = Some(PitchSet::By(up));
        let (plans, _) = plan(&an, &req, &|_| 0.5);
        assert_eq!(plans.len(), 1);
        Edit { slot: 0, take: Arc::new(take), an, plans, at_s: 1.0 }
    }

    /// What lies in the tray, once the splicer is through.
    fn fetched(splicer: &Splicer) -> Vec<Reel> {
        for _ in 0..3000 {
            if !splicer.busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!splicer.busy(), "the splicer is stuck");
        std::mem::take(&mut wait_for(&splicer.tray.as_ref().unwrap().reels).new)
    }

    /// A song without a take, for edits that only go to the tray.
    fn no_take() -> crate::song::Song {
        crate::song::parse_song_text("track a\nC4\n").unwrap()
    }

    #[test]
    fn the_last_of_quick_edits_is_the_one_that_plays() {
        let mut splicer = Splicer::new(no_take(), Some(Arc::default()));
        assert!(!splicer.busy() && splicer.edits.is_none(), "a thread for nobody");
        splicer.ask(edit(100.0));
        let first = fetched(&splicer);
        assert!(first.len() == 1 && first[0].data.left == edit(100.0).sing().data.left);
        for up in [200.0, 300.0, 400.0] {
            splicer.ask(edit(up));
        }
        let last = fetched(&splicer);
        assert_eq!(last.len(), 1, "one slot, one reel");
        assert!(last[0].data.left == edit(400.0).sing().data.left);
        assert!(!splicer.failed());
    }

    #[test]
    fn edits_that_wait_are_left_out_but_for_the_last() {
        let (send, receive) = channel();
        let (tray, progress) = (Tray::default(), Progress::default());
        let mut other = edit(700.0);
        other.slot = 1;
        for (turn, edit) in [(1, edit(100.0)), (2, other), (3, edit(200.0))] {
            send.send((turn, edit)).unwrap();
        }
        // were it sung, this one would be a failure
        let mut broken = edit(300.0);
        broken.an.curves.pitch.clear();
        send.send((4, broken)).unwrap();
        send.send((5, edit(400.0))).unwrap();
        drop(send); // so that it ends with the last one
        work(&receive, Some(&tray), &Mutex::new(no_take()), &progress);
        let reels = wait_for(&tray.reels);
        let slots: Vec<usize> = reels.new.iter().map(|r| r.slot).collect();
        assert_eq!(slots, [1, 0]);
        assert!(reels.new[1].data.left == edit(400.0).sing().data.left);
        assert!(!progress.failed.load(Ordering::Relaxed));
        assert_eq!(progress.done.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn an_edit_that_cannot_be_sung_leaves_the_song_alone() {
        let mut splicer = Splicer::new(no_take(), Some(Arc::default()));
        let mut broken = edit(100.0);
        broken.an.curves.pitch.clear();
        splicer.ask(broken);
        assert!(fetched(&splicer).is_empty());
        assert!(splicer.failed() && !splicer.failed());
        // and the next one is sung
        splicer.ask(edit(200.0));
        assert_eq!(fetched(&splicer).len(), 1);
        assert!(!splicer.failed());
    }
}

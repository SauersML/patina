// What takes longer than a picture, beside the window.
//
// What the hand has done goes to the House, what others have done comes from there,
// and the song is read anew each time. The window sends an errand off and goes on
// drawing; one thread runs them all, one after the other, so that nothing comes back
// in another order than it was sent.

use super::band::Score;
use super::others::named;
use super::{notes_of, same_tracks, sentence, sign, Glow, Sign};
use crate::hand::{put, Also, Edit, Hand, Moved, Splice};
use crate::live::house::{House, Save};
use crate::live::{Aside, Change, Kept, Refused, Stays};
use crate::song::places::Step;
use eframe::egui;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// The window waits so long for an errand at most, when the hand needs what comes of it.
const PATIENCE: Duration = Duration::from_millis(500);

/// The song in one of its versions, read.
#[derive(Clone)]
pub(super) struct Version {
    pub number: usize,
    pub hand: Arc<Hand>,
    pub score: Arc<Score>,
}

pub(super) enum Errand {
    /// See what others have done.
    Look,
    /// The hand has let go of a note that it took in this version.
    Edit { of: Version, step: usize, edit: Edit },
    /// Other characters in this version.
    Splices { of: Version, splices: Vec<Splice> },
    /// Take my last change back, and make it again.
    Undo,
    Redo,
    /// Take back what somebody did, and once more what was set aside.
    TakeBack(usize),
    Again(usize),
    /// Bring back what was there before these, if nobody has changed it since.
    PutBack(Vec<usize>),
}

/// What came of an errand.
pub(super) struct Came {
    /// The version that was looked at, and the last one that can be read.
    pub looked: usize,
    pub now: Version,
    /// What plays otherwise than before, and whose doing that is.
    pub fresh: Vec<(Sign, Glow)>,
    /// What was done, and where that is in the text.
    pub changes: Vec<Change>,
    pub aside: Vec<Aside>,
    /// What stands though the last save in the file still had what was there before. None:
    /// that can't be said for this version. And whether that save is a new one.
    pub stays: Option<(bool, Vec<Stays>)>,
    pub here: Vec<String>,
    /// Why there is a later version that can't be read, or what else is wrong with the
    /// song; and if two changes don't go together, the last of them.
    pub broken: Option<String>,
    pub torn: Option<usize>,
    /// The hand's own errand: what is there to say about it, or why it was not done.
    pub said: Option<Result<Option<String>, String>>,
    /// It was to take my last change back, and that can't be: who has changed it since, and
    /// where it is.
    pub mine: Option<(String, Range<usize>)>,
    /// It was about the note that the hand let go of.
    pub landed: bool,
}

/// The window's side.
pub(super) struct Runner {
    /// (None: it is over)
    errands: Option<Sender<Errand>>,
    came: Receiver<Came>,
    thread: Option<JoinHandle<()>>,
    /// So many are not back yet.
    out: usize,
    /// Something has come from somebody else.
    rang: Arc<AtomicBool>,
    holds: Arc<Mutex<Option<String>>>,
    window: Arc<OnceLock<egui::Context>>,
}

impl Runner {
    pub fn new(house: House, now: Version) -> Runner {
        let (errands, todo) = channel();
        let (done, came) = channel();
        let holds: Arc<Mutex<Option<String>>> = Arc::default();
        let window: Arc<OnceLock<egui::Context>> = Arc::default();
        // (somebody may have come before the bell hung there)
        let rang = Arc::new(AtomicBool::new(true));
        let (bell, rings) = (Arc::clone(&window), Arc::clone(&rang));
        house.on_news(move || {
            rings.store(true, Ordering::Release);
            if let Some(window) = bell.get() {
                window.request_repaint();
            }
        });
        let (_, save, _) = house.stays();
        let mut legs = Legs { house, now, save, aside: Vec::new(), undone: Vec::new(), holds: Arc::clone(&holds) };
        let bell = Arc::clone(&window);
        let thread = std::thread::spawn(move || {
            // (until the page is gone)
            while let Ok(errand) = todo.recv() {
                if done.send(legs.run(errand)).is_err() {
                    return;
                }
                if let Some(window) = bell.get() {
                    window.request_repaint();
                }
            }
        });
        Runner { errands: Some(errands), came, thread: Some(thread), out: 0, rang, holds, window }
    }

    /// The window that has to be woken when something comes.
    pub fn wakes(&self, window: &egui::Context) {
        self.window.get_or_init(|| window.clone());
    }

    /// The hand holds something on this track, so its band stays where it lies.
    pub fn holds(&self, track: Option<&str>) {
        *self.holds.lock() = track.map(str::to_string);
    }

    pub fn send(&mut self, errand: Errand) {
        if self.errands.as_ref().is_some_and(|errands| errands.send(errand).is_ok()) {
            self.out += 1;
        }
    }

    /// Has anything come from somebody else since this was asked last?
    pub fn rang(&self) -> bool {
        self.rang.swap(false, Ordering::AcqRel)
    }

    pub fn is_out(&self) -> bool {
        self.out > 0
    }

    /// What came of the next errand, if it is back.
    pub fn came(&mut self) -> Option<Came> {
        let came = self.came.try_recv().ok()?;
        self.out -= 1;
        Some(came)
    }

    /// The same, but it is waited for. None: nothing is out, or it takes too long.
    pub fn comes(&mut self) -> Option<Came> {
        if self.out == 0 {
            return None;
        }
        let came = self.came.recv_timeout(PATIENCE).ok()?;
        self.out -= 1;
        Some(came)
    }
}

/// The errands that are out are run before the page goes, and the House is left with it.
impl Drop for Runner {
    fn drop(&mut self) {
        self.errands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread's side.
struct Legs {
    house: House,
    now: Version,
    /// The last save that was heard of.
    save: Save,
    /// What was set aside in that version.
    aside: Vec<Aside>,
    /// What `Undo` has done, to be taken back by `Redo`.
    undone: Vec<usize>,
    holds: Arc<Mutex<Option<String>>>,
}

impl Legs {
    fn run(&mut self, errand: Errand) -> Came {
        let why = |refused: Refused| refused.to_string();
        let landed = matches!(errand, Errand::Edit { .. });
        let (mut read, mut mine) = (None, None);
        let said = match errand {
            Errand::Look => None,
            Errand::Edit { of, step, edit } => Some(self.edit(&of, step, edit, &mut read)),
            Errand::Splices { of, splices } => Some(self.write(&of, &splices, &mut read)),
            Errand::Undo => Some(match self.house.undo() {
                Ok(undone) => {
                    self.undone.push(undone);
                    Ok(None)
                }
                Err(Refused::Nothing) => Ok(None),
                Err(Refused::Changed(by, at)) => {
                    mine = Some((by, at));
                    Ok(None)
                }
                Err(refused) => Err(why(refused)),
            }),
            Errand::Redo => Some(match self.undone.pop() {
                Some(undone) => self.house.take_back(undone).map(|_| None).map_err(why),
                None => Ok(None),
            }),
            Errand::TakeBack(edit) => Some(self.house.take_back(edit).map(|_| None).map_err(why)),
            Errand::Again(edit) => Some(self.house.again(edit).map(|_| None).map_err(why)),
            Errand::PutBack(edits) => Some(match self.house.put_back(&edits) {
                Ok(_) => {
                    self.undone.clear();
                    Ok(None)
                }
                // (somebody was faster, and what is newer stays)
                Err(Refused::Nothing) => Ok(None),
                Err(refused) => Err(why(refused)),
            }),
        };
        Came { said, landed, mine, ..self.look(read) }
    }

    /// Change a step as it was in this version. `read` gets the song with that change.
    fn edit(&mut self, of: &Version, step: usize, edit: Edit, read: &mut Option<Hand>) -> Result<Option<String>, String> {
        let moved = of.hand.edit(step, edit).map_err(|refused| refused.to_string())?;
        let Moved { hand, splices, also, .. } = moved;
        self.make(of, &splices)?;
        *read = Some(hand);
        // (what shares a level is one band here, and one sees that)
        let also = also.iter().filter(|also| **also != Also::SharedLevel);
        let also: Vec<String> = also.map(ToString::to_string).collect();
        Ok((!also.is_empty()).then(|| also.join(". ")))
    }

    /// The same with any characters. What nobody could read is not sent.
    fn write(&mut self, of: &Version, splices: &[Splice], read: &mut Option<Hand>) -> Result<Option<String>, String> {
        let text = put(&of.hand.text, splices).ok_or_else(|| Refused::NotThere.to_string())?;
        let hand = of.hand.again(&text)?;
        self.make(of, splices)?;
        *read = Some(hand);
        Ok(None)
    }

    fn make(&mut self, of: &Version, splices: &[Splice]) -> Result<(), String> {
        let made = self.house.edit(of.number, splices).map_err(|refused| refused.to_string())?;
        if made.is_some() {
            self.undone.clear();
        }
        Ok(())
    }

    /// What has happened since the last version that could be read. `read` is a text that
    /// has been read already.
    fn look(&mut self, read: Option<Hand>) -> Came {
        let news = self.house.news(self.now.number);
        let was = self.now.clone();
        let hand = if news.text == was.hand.text {
            Ok(Arc::clone(&was.hand))
        } else if let Some(hand) = read.filter(|hand| hand.text == news.text) {
            Ok(Arc::new(hand))
        } else {
            was.hand.again(&news.text).map(Arc::new)
        };
        let broken = news.broken.map(|why| format!("The file can't be read right now: {why}"));
        let mut came = Came {
            looked: news.version,
            now: was.clone(),
            fresh: Vec::new(),
            changes: Vec::new(),
            aside: Vec::new(),
            stays: None,
            here: news.here,
            broken: broken.or(news.trouble.or(news.left).map(|why| sentence(&why))),
            torn: None,
            said: None,
            mine: None,
            landed: false,
        };
        match hand {
            Ok(hand) => {
                self.now.number = news.version;
                if !Arc::ptr_eq(&hand, &was.hand) {
                    let holds = self.holds.lock().clone();
                    self.now.score = Arc::new(Score::of(&hand, Some(&was.score), holds.as_deref()));
                    came.fresh = fresh(&was.hand, &hand, &news.changes, &news.me);
                    self.now.hand = hand;
                }
                self.aside = news.aside;
                let (version, save, stays) = self.house.stays();
                // (if something has come in between, it is looked at again)
                if version == news.version {
                    came.stays = Some((save != self.save, stays));
                    self.save = save;
                }
                (came.now, came.changes) = (self.now.clone(), news.changes);
            }
            // Each of two changes fits, but nobody can read them together. What was there
            // before stays, and with the next change this is tried again
            Err(why) => {
                let who = news.changes.iter().rev().find(|change| !change.yours).or(news.changes.last());
                came.torn = who.map(|change| change.edit);
                let who = who.map_or("Somebody".to_string(), |change| named(&change.who));
                came.broken = Some(format!("{who} wrote something that can't be read with the rest. Enter takes it back. ({why})"));
            }
        }
        came.aside.clone_from(&self.aside);
        came
    }
}

/// The notes of `is` that didn't play so in `was`, each with whose it is: the change that
/// stands closest to it in the text did that, and the last of those. If that was a step
/// back, it's the one who wrote what came back. One that others have pushed along, and that
/// is still the same in the text, comes with the beat where it was.
fn fresh(was: &Hand, is: &Hand, changes: &[Change], me: &str) -> Vec<(Sign, Glow)> {
    let now = same_tracks(&was.song, &is.song);
    let before = was.steps.iter().filter_map(sign);
    let before: HashSet<Sign> = before.map(|sign| (now(sign.0), sign.1, sign.2, sign.3, sign.4)).collect();
    let far = |step: &Step, at: &Range<usize>| {
        at.start.saturating_sub(step.place.to).max(step.place.from.saturating_sub(at.end))
    };
    // (what is written once and played four times has four beats, one after the other)
    let kept = Kept::new(&was.text, &is.text);
    let mut stood: HashMap<(u16, usize), VecDeque<f64>> = HashMap::new();
    for step in &was.steps {
        if let Some(((on, ..), at)) = notes_of(step).zip(kept.to(step.place.from..step.place.to)) {
            stood.entry((now(step.channel), at.start)).or_default().push_back(on);
        }
    }
    let new = is.steps.iter().filter_map(|step| {
        let (on, ..) = notes_of(step)?;
        let from = stood.get_mut(&(step.channel, step.place.from)).and_then(VecDeque::pop_front);
        Some((step, sign(step)?, from.filter(|from| (from - on).abs() > 1e-3)))
    });
    let new = new.filter(|(_, sign, _)| !before.contains(sign));
    new.filter_map(|(step, sign, from)| {
        let to = |change: &Change| change.at.iter().map(|at| far(step, at)).min().unwrap_or(usize::MAX);
        let by = changes.iter().rev().min_by_key(|change| to(change))?;
        let wrote = by.wrote.iter().find(|(at, _)| at.start < step.place.to && step.place.from < at.end);
        let who = wrote.map_or(&by.who, |(_, who)| who);
        let from = from.filter(|_| !by.yours);
        Some((sign, Glow { age: 0.0, who: Arc::from(who.as_str()), yours: who == me, from }))
    })
    .collect()
}

// What the page and whoever saves for it have to say to each other.
//
// The page draws, and sends an errand for everything that is to change in the song. What
// came of it comes back, and so does what somebody else has done meanwhile. How the song
// is kept is known to surface/runner.rs alone.

use super::band::Score;
use super::{notes_of, same_tracks, sign, Glow, Sign};
use crate::hand::{Edit, Hand, Splice};
use crate::live::{Aside, Change, Kept, Stays};
use crate::song::places::Step;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;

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
    pub missed: Option<(bool, Vec<Stays>)>,
    pub here: Vec<String>,
    /// Why there is a later version that can't be read, or what else is wrong with the
    /// song; and if two changes don't go together, the last of them.
    pub broken: Option<String>,
    pub torn: Option<usize>,
    /// What has become of changes that the hand had made before.
    pub lost: Option<String>,
    /// The hand's own errand: what is there to say about it, or why it was not done.
    pub said: Option<Result<Option<String>, String>>,
    /// It was to take my last change back, and that can't be: who has changed it since, and
    /// where it is.
    pub stays: Option<(String, Range<usize>)>,
    /// It was about the note that the hand let go of.
    pub landed: bool,
}

impl Came {
    /// This is the song, and there is nothing else to say.
    pub fn just(now: Version) -> Came {
        Came {
            looked: now.number,
            now,
            fresh: Vec::new(),
            changes: Vec::new(),
            aside: Vec::new(),
            missed: None,
            here: Vec::new(),
            broken: None,
            torn: None,
            lost: None,
            said: None,
            stays: None,
            landed: false,
        }
    }
}

/// The notes of `is` that didn't play so in `was`, each with whose it is: the change that
/// stands closest to it in the text did that, and the last of those. If that was a step
/// back, it's the one who wrote what came back. One that others have pushed along, and that
/// is still the same in the text, comes with the beat where it was.
pub(super) fn fresh(was: &Hand, is: &Hand, changes: &[Change], me: &str) -> Vec<(Sign, Glow)> {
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

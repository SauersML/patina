// Choosing one of Patina's sounds in a plugin's window, and the way back to
// what the player had. The row that shows it is the panel's; this is what a
// click on it does, the same in every format.
//
// A sound is chosen by turning the knobs that stand elsewhere, one gesture
// each, as a hand would. (nice-plug could hand over a whole state instead, but
// then the window waits for the audio thread, and for ever if the host isn't
// playing.) The host saves its name with the project. Whether the knobs still
// stand where the sound has them is never saved but looked at, so it is always
// true.

use std::sync::Arc;

use crate::editor::ParamHost;
use crate::host_params::{self, ParamDef};
use crate::patch::FACTORY;

/// How far two values may be apart and still be one, as a share of the knob's
/// range: a host keeps them as 0..1 and gives them back a little off.
const SAME: f32 = 2e-6;

pub struct Sounds {
    host: Arc<dyn ParamHost>,
    defs: Vec<ParamDef>,
    /// A sound's place in the bank, and its knobs: the one asked for last.
    looked_up: Option<(usize, Vec<f32>)>,
    /// What the player left for another sound.
    kept: Option<Kept>,
}

/// Settings that are nobody's but the player's.
struct Kept {
    /// The sound they began as.
    began: Option<String>,
    knobs: Vec<f32>,
}

impl Sounds {
    pub fn new(host: Arc<dyn ParamHost>) -> Self {
        Self { host, defs: host_params::param_defs(), looked_up: None, kept: None }
    }

    /// What plays, or what it began as. None: a project from before sounds had
    /// names. It may be a sound that isn't in the bank, one of the host's own.
    pub fn name(&mut self) -> Option<String> {
        let init = FACTORY[0].0;
        self.host.sound().or_else(|| self.stands_on(0).then(|| init.to_string()))
    }

    /// The knobs no longer stand where the sound has them. Of a sound that
    /// isn't in the bank nobody can tell.
    pub fn changed(&mut self) -> bool {
        let place = self.host.sound().and_then(|name| place(&name));
        place.is_some_and(|place| !self.stands_on(place))
    }

    /// Settings of the player's own to go back to, by the sound they began as
    /// (empty: none).
    pub fn yours(&self) -> Option<&str> {
        self.kept.as_ref().map(|kept| kept.began.as_deref().unwrap_or(""))
    }

    /// Turn the knobs to the sound in this place of the bank. Settings of the
    /// player's own are kept; stepping on from sound to sound leaves them kept.
    pub fn choose(&mut self, place: usize) {
        let Some((name, _)) = FACTORY.get(place) else {
            return;
        };
        if let Some(own) = self.own() {
            self.kept = Some(own);
        }
        if !self.host.pick(place) {
            let knobs = self.look_up(place).to_vec();
            self.turn(&knobs);
            self.host.set_sound(Some(name));
        }
    }

    /// Back to the settings that were kept. If the player changed something
    /// again in the meantime, that is what is kept now.
    pub fn back(&mut self) {
        let Some(kept) = self.kept.take() else {
            return;
        };
        self.kept = self.own();
        self.turn(&kept.knobs);
        self.host.set_sound(kept.began.as_deref());
    }

    /// Where the knobs stand, if that is no sound of the bank's.
    fn own(&mut self) -> Option<Kept> {
        let began = self.host.sound();
        let at = began.as_ref().map_or(Some(0), |name| place(name));
        if at.is_some_and(|place| self.stands_on(place)) {
            return None;
        }
        Some(Kept { began, knobs: (0..self.defs.len()).map(|i| self.host.get(i)).collect() })
    }

    fn turn(&self, knobs: &[f32]) {
        for (i, value) in knobs.iter().enumerate() {
            if !self.same(i, *value) {
                self.host.begin_gesture(i);
                self.host.set(i, *value);
                self.host.end_gesture(i);
            }
        }
    }

    fn stands_on(&mut self, place: usize) -> bool {
        self.look_up(place);
        let (_, knobs) = self.looked_up.as_ref().unwrap();
        knobs.iter().enumerate().all(|(i, value)| self.same(i, *value))
    }

    /// The knobs of the sound in this place, kept for the next frame.
    fn look_up(&mut self, place: usize) -> &[f32] {
        if self.looked_up.as_ref().is_none_or(|(at, _)| *at != place) {
            let knobs = host_params::patch_values(&self.defs, FACTORY[place].1);
            self.looked_up = Some((place, knobs.expect("the bank's own sounds load")));
        }
        &self.looked_up.as_ref().unwrap().1
    }

    /// Whether knob `i` stands on `value`.
    fn same(&self, i: usize, value: f32) -> bool {
        let range = match &self.defs[i] {
            ParamDef::Float(f) => f.max - f.min,
            ParamDef::Choice(_) => 1.0,
        };
        (self.host.get(i) - value).abs() <= SAME * range
    }
}

/// A sound's place in the bank.
pub fn place(name: &str) -> Option<usize> {
    FACTORY.iter().position(|(known, _)| *known == name)
}

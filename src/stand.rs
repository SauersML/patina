// A synth block (src/synth) under the keyboard, in the place of the panel's
// own sound: the window's shelf puts one here.
//
// There are two places. The keys play the block in one of them; the other has
// the one before it, whose notes ring on until their keys go up. A third block
// takes the place of the older one, and what that was at dies away in 3 ms.
//
// Whoever puts a block here has compiled it first (`Block::read`, a second or
// so for a rich one) and gets back what had to make room, to free it. The audio
// thread does neither.

use crate::physical::note_hz;
use crate::smoothing::flush;
use crate::synth::{Blocks, Knob, Synth, SynthInstrument};
use crate::voice_manager::OSC_CHANNEL_BASE;

const PLACES: usize = 2;
/// The two places are channels of their own, below the voices played by id: so
/// a key that goes up finds the block it went down on.
const CHANNEL: u16 = OSC_CHANNEL_BASE - PLACES as u16;
/// How fast a block that had to go dies away, and one that comes from another
/// engine is back, s.
const LEAVE_S: f32 = 0.001;
const BACK_S: f32 = 0.005;

/// The place that `channel` is, if it is one.
pub(crate) fn place(channel: u16) -> Option<usize> {
    (CHANNEL..CHANNEL + PLACES as u16).contains(&channel).then(|| (channel - CHANNEL) as usize)
}

/// A block that is ready to be played.
pub struct Block {
    sound: SynthInstrument,
    /// Where the hand has put its knobs.
    set: Vec<f32>,
    /// The mod wheel, and where it was when the hand last turned the first knob.
    wheel: f32,
    from: f32,
    /// The last sample it made.
    last: (f32, f32),
}

impl Block {
    /// Compile the `synth` block in `text` for an engine that runs at `rate`, and
    /// what there is to say about it. Not for the audio thread.
    pub fn read(text: &str, rate: f32) -> Result<(Box<Block>, Vec<String>), String> {
        let found = Blocks::read(text, &[])?;
        let synth = found.first().ok_or("there is no `synth` block in it")?.clone();
        let set = synth.knobs.iter().map(|k| k.value).collect();
        let sound = SynthInstrument::new(synth, rate);
        let block = Block { sound, set, wheel: 0.0, from: 0.0, last: (0.0, 0.0) };
        Ok((Box::new(block), found.warnings))
    }

    pub fn synth(&self) -> &Synth {
        self.sound.synth()
    }

    /// Where knob `i` is: the first one where the wheel has it.
    pub fn knob(&self, i: usize) -> Option<f32> {
        let set = *self.set.get(i)?;
        Some(if i == 0 { self.wheeled(&self.synth().knobs[0], set) } else { set })
    }

    /// Where the hand has put knob `i`, whatever the wheel does.
    pub fn knob_set(&self, i: usize) -> Option<f32> {
        self.set.get(i).copied()
    }

    /// The hand puts knob `i` to `v`. The wheel goes on from there: the knob stays
    /// under the hand until the wheel moves again.
    pub fn turn(&mut self, i: usize, v: f32) {
        let Some(k) = self.sound.synth().knobs.get(i) else { return };
        if v.is_nan() {
            return;
        }
        self.set[i] = v.clamp(k.lo, k.hi);
        if i == 0 {
            self.from = self.wheel;
        }
        self.sound.set_knob(i, self.set[i]);
    }

    /// The wheel takes the first knob from where the hand has it to the far end of
    /// its way: the upper one, or the lower one if it is at the upper one already.
    fn wheeled(&self, k: &Knob, set: f32) -> f32 {
        if self.wheel <= self.from {
            return set;
        }
        let (lo, hi) = k.way();
        let far = if set < hi { hi } else { lo };
        set + (far - set) * (self.wheel - self.from) / (1.0 - self.from)
    }

    fn set_wheels(&mut self, pitch: f64, modulation: f32) {
        self.sound.set_wheel(pitch);
        if modulation == self.wheel {
            return;
        }
        self.wheel = modulation;
        self.from = self.from.min(modulation);
        if let Some(v) = self.knob(0) {
            self.sound.set_knob(0, v);
        }
    }

    fn sounds(&self) -> bool {
        self.sound.active_voices() > 0
    }

    #[inline]
    fn render(&mut self) -> (f32, f32) {
        self.last = self.sound.render();
        self.last
    }
}

pub(crate) struct Stand {
    places: [Option<Box<Block>>; PLACES],
    /// The place that was filled last, and whether the keys play it.
    newest: usize,
    played: bool,
    /// What a block was at when it had to go, dying away.
    tail: (f32, f32),
    fall: f32,
    /// How far they are back after the way from another engine.
    back: f32,
    step: f32,
    /// A key has gone down here.
    pub sounded: bool,
}

impl Stand {
    pub fn new(rate: f32) -> Self {
        Stand {
            places: [None, None],
            newest: PLACES - 1,
            played: false,
            tail: (0.0, 0.0),
            fall: (-1.0 / (LEAVE_S * rate)).exp(),
            back: 1.0,
            step: 1.0 / (BACK_S * rate),
            sounded: false,
        }
    }

    /// The channel the panel's keys play: a block's, or 0 for the panel's own
    /// sound.
    pub fn channel(&self) -> u16 {
        if self.played { CHANNEL + self.newest as u16 } else { 0 }
    }

    /// The keys play `block` from now on. What had to make room comes back.
    pub fn put(&mut self, block: Box<Block>) -> Option<Box<Block>> {
        self.newest = (self.newest + 1) % PLACES;
        self.played = true;
        let old = self.places[self.newest].replace(block)?;
        self.tail = (self.tail.0 + old.last.0, self.tail.1 + old.last.1);
        Some(old)
    }

    /// The keys play the panel's own sound again. The block's notes ring on.
    pub fn leave(&mut self) {
        self.played = false;
    }

    /// The block the keys play.
    pub fn block(&self) -> Option<&Block> {
        self.places[self.newest].as_deref().filter(|_| self.played)
    }

    pub fn block_mut(&mut self) -> Option<&mut Block> {
        self.places[self.newest].as_deref_mut().filter(|_| self.played)
    }

    /// A block that no key plays and that has died away, for its owner to free.
    pub fn spare(&mut self) -> Option<Box<Block>> {
        let (newest, played) = (self.newest, self.played);
        let done = |(i, p): &(usize, &mut Option<Box<Block>>)| {
            !(played && *i == newest) && p.as_ref().is_some_and(|b| !b.sounds())
        };
        self.places.iter_mut().enumerate().find(done)?.1.take()
    }

    pub fn note_on(&mut self, place: usize, key: u8, cents: f32, velocity: f32, beat: f64, step: f64) {
        if let Some(b) = &mut self.places[place] {
            b.sound.set_clock(beat, step);
            b.sound.note_on(key, note_hz(key, cents), velocity);
            self.sounded = true;
        }
    }

    pub fn note_off(&mut self, place: usize, key: u8) {
        if let Some(b) = &mut self.places[place] {
            b.sound.note_off(key);
        }
    }

    pub fn set_clock(&mut self, beat: f64, step: f64) {
        self.places.iter_mut().flatten().for_each(|b| b.sound.set_clock(beat, step));
    }

    pub fn set_wheels(&mut self, pitch: f64, modulation: f32) {
        self.places.iter_mut().flatten().for_each(|b| b.set_wheels(pitch, modulation));
    }

    /// A panic.
    pub fn stop(&mut self) {
        self.places.iter_mut().flatten().for_each(|b| b.sound.stop());
    }

    /// Take over the blocks of an engine that this one follows, as they sound. What
    /// was here (nothing, on a new engine) goes back with the other one.
    pub fn take_over(&mut self, other: &mut Stand) {
        std::mem::swap(&mut self.places, &mut other.places);
        (self.newest, self.played, self.sounded) = (other.newest, other.played, other.sounded);
        self.back = 0.0;
    }

    pub fn is_empty(&self) -> bool {
        self.places.iter().all(|p| p.is_none())
    }

    pub fn sounds(&self) -> bool {
        self.tail != (0.0, 0.0) || self.places.iter().flatten().any(|b| b.sounds())
    }

    /// One stereo sample of all that is here, volts.
    #[inline]
    pub fn render(&mut self) -> (f32, f32) {
        let mut sum = self.tail;
        self.tail = (flush(self.tail.0 * self.fall), flush(self.tail.1 * self.fall));
        for b in self.places.iter_mut().flatten() {
            let (l, r) = b.render();
            sum = (sum.0 + l, sum.1 + r);
        }
        if self.back < 1.0 {
            self.back = (self.back + self.step).min(1.0);
            sum = (sum.0 * self.back, sum.1 * self.back);
        }
        sum
    }
}

#[cfg(test)]
mod tests;

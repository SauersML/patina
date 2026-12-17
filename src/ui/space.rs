// Space on the panel, over a song or a MIDI file: it plays, it stops, and it goes on
// from there. (Over a song with a vocal the Tuner's page does it, whichever tab is
// open; a song that is a picture has its own Space. Both know where the hand is.)

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::song::Song;
use crate::tune::booth::Booth;
use crate::watch::Line;

/// Until so long after Space the place may still be that of the song before.
const SETTLES: Duration = Duration::from_millis(300);

pub struct Space {
    line: Line,
    booth: Arc<Booth>,
    /// As it was read; under `--watch`, as it was read last.
    song: Song,
    /// It plays, or is on its way to.
    plays: bool,
    /// The song's second where it goes on.
    from: f64,
    /// Space was struck, and nothing has become of it yet.
    asked: bool,
    since: Instant,
    /// It has stood still since it was opened.
    new_here: bool,
}

impl Space {
    /// For `song` as it was read, on the other end of `line`, heard in `booth`. It plays by
    /// itself, or it `waits` for Space.
    pub fn new(line: Line, booth: Arc<Booth>, song: Song, waits: bool) -> Self {
        let since = Instant::now();
        Self { line, booth, song, plays: !waits, from: 0.0, asked: false, since, new_here: waits }
    }

    /// The sound comes from another device now.
    pub fn move_to(&mut self, booth: Arc<Booth>) {
        self.booth = booth;
    }

    /// Has nobody played it yet?
    pub fn waits(&self) -> bool {
        self.new_here
    }

    /// Will there be something to hear about soon?
    pub fn is_asked(&self) -> bool {
        self.asked
    }

    /// Where the song is, unless that may still be the place of the one before.
    fn now(&self) -> Option<f64> {
        self.booth.song().filter(|_| self.plays && !self.asked && self.since.elapsed() > SETTLES)
    }

    /// With each picture: the file's new text, what became of Space, and the end of the
    /// song. After its end it begins again.
    pub fn hear(&mut self) -> Result<(), String> {
        if let Some((_, song)) = self.line.song() {
            self.song = song;
        }
        if self.now().is_some_and(|now| now >= self.song.is_over_at()) {
            (self.plays, self.from) = (false, 0.0);
        }
        let Some(answer) = self.asked.then(|| self.line.answer()).flatten() else { return Ok(()) };
        (self.asked, self.since) = (false, Instant::now());
        if answer.is_err() {
            self.plays = !self.plays; // it is as it was
        }
        answer
    }

    pub fn strike(&mut self) {
        if let Some(now) = self.now() {
            let round = self.song.clock.round;
            self.from = round.map_or(now, |round| round.place(now)).max(0.0);
        }
        self.plays = !self.plays;
        self.line.play(self.song.copy_to_play(), self.plays.then_some(self.from));
        (self.asked, self.new_here) = (true, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::parse_song_text;
    use crate::tune::booth;

    /// Struck once a second for as long as the song is at these places: where it is sent.
    fn sent(text: &str, places: &[f64]) -> Vec<Option<f64>> {
        let (booth, _speaker) = booth::open(48_000.0, Arc::default());
        let song = parse_song_text(text).unwrap();
        let mut space = Space::new(Line::idle(false), Arc::clone(&booth), song, false);
        let strike = |&place: &f64| {
            space.since = Instant::now().checked_sub(2 * SETTLES).unwrap();
            booth.song_is_at(place);
            space.hear().unwrap();
            space.strike();
            let wish = space.line.wished().unwrap().1;
            space.line.say_became(Ok(()));
            space.hear().unwrap();
            wish
        };
        places.iter().map(strike).collect()
    }

    #[test]
    fn a_song_goes_on_where_it_was_stopped() {
        let song = "bpm 120\ntail 0.1\ntrack a\n(C4:4)x4\n"; // eight seconds
        // (while it stands still, the silence in its place counts on by itself)
        assert_eq!(sent(song, &[3.0, 40.0, 5.0, 0.0]), [None, Some(3.0), None, Some(5.0)]);
        // In the silence before it, and after its end
        assert_eq!(sent(song, &[-0.2, 1.0]), [None, Some(0.0)]);
        assert_eq!(sent(song, &[8.5]), [Some(0.0)]);
        // Round and round: four seconds each
        let round = "bpm 120\nround 2 bars\ntrack a\n(C4:4)x2\n";
        assert_eq!(sent(round, &[7.5, 0.0]), [None, Some(3.5)]);
    }

    #[test]
    fn what_did_not_work_changes_nothing() {
        let (booth, _speaker) = booth::open(48_000.0, Arc::default());
        let song = parse_song_text("bpm 120\ntrack a\nC4:4\n").unwrap();
        let mut space = Space::new(Line::idle(false), booth, song, true);
        assert!(space.waits());
        space.strike();
        assert!(space.is_asked() && !space.waits());
        space.line.say_became(Err("there is no sound output yet".into()));
        assert!(space.hear().is_err());
        assert!(!space.is_asked() && space.hear().is_ok());
        space.strike();
        assert_eq!(space.line.wished().unwrap().1, Some(0.0), "Space has to play it still");
    }
}

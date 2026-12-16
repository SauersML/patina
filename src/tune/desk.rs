// src/tune/desk.rs
//
// The note editor's hand on the song file: every edit becomes a word on a
// `tune` line or on the vocal's `track` line, so a mouse can do nothing
// that the text can't say. Every other byte of the song stays: comments,
// order, spacing, line ends. (A line whose last word goes, goes whole,
// with its comment.)
//
// `rewrite` is the edit, text in and text out. `Desk` is the file around
// it: undo, redo, and saving in one step, so a crash leaves the old song
// or the new one and never half of one.

use super::notes::{self, Cuts, Note};
use super::{Analysis, NoteSettings, Pick, Request, Scale, Select};
use crate::song::strip_comment;
use std::io::Write;
use std::path::{Path, PathBuf};

/// One thing done by hand. Notes count from 0 here, as in `Analysis`.
#[derive(Clone, Debug)]
pub enum Change<'a> {
    /// Set these options (`pitch=E4`) on one note.
    Set(usize, &'a [&'a str]),
    /// Take away what was done to this note alone or with others, and the
    /// join that made it. `tune TRACK all` lines stay.
    PutBack(usize),
    /// A border at this second of the take.
    Cut(f64),
    /// Take away the border before this note: one set by hand goes back to
    /// what the tuner heard, one the tuner heard becomes a join.
    Uncut(usize),
    /// `scale=` or `correct=` for the whole take; None takes the word off.
    Track(&'a str, Option<&'a str>),
}

/// A `tune` line of the track.
struct TuneLine {
    /// Which line of the song, from 0.
    at: usize,
    what: What,
}

enum What {
    Cuts(Cuts),
    /// The notes named, and the names of the options set on them.
    Notes(Select, Vec<String>),
}

/// The words of a line and the byte each starts at, without the comment.
fn words(line: &str) -> Vec<(usize, &str)> {
    let body = strip_comment(line);
    let start = body.as_ptr() as usize;
    body.split_whitespace().map(|w| (w.as_ptr() as usize - start, w)).collect()
}

fn put_word(line: &mut String, n: usize, new: &str) {
    let (at, len) = {
        let (at, word) = words(line)[n];
        (at, word.len())
    };
    line.replace_range(at..at + len, new);
}

/// Set `key=value` in its place among the words from `first` on, or after
/// the last word. Without a value the word goes, and the space before it.
fn put_option(line: &mut String, first: usize, key: &str, value: Option<&str>) {
    loop {
        let all: Vec<(usize, usize, bool)> = words(line)
            .iter()
            .enumerate()
            .map(|(n, &(at, w))| {
                let named = n >= first && w.split_once('=').map_or(false, |(k, _)| k == key);
                (at, at + w.len(), named)
            })
            .collect();
        // the last one counts when a line has two
        let found = all.iter().rposition(|w| w.2);
        match (found, value) {
            (Some(n), Some(v)) => return put_word(line, n, &format!("{}={}", key, v)),
            (Some(n), None) => line.replace_range(all[n - 1].1..all[n].1, ""),
            (None, Some(v)) => {
                let end = all.last().map_or(0, |w| w.1);
                return line.insert_str(end, &format!(" {}={}", key, v));
            }
            (None, None) => return,
        }
    }
}

/// Take the times that `gone` picks off a `cut` or `join` line.
fn drop_times(line: &mut String, gone: &dyn Fn(&Pick) -> bool) {
    let list = words(line)[3].1.to_string();
    let left: Vec<&str> = list
        .split(',')
        .filter(|p| !Pick::parse(p).map_or(false, |p| gone(&p)))
        .collect();
    if left.is_empty() {
        line.clear();
    } else {
        put_word(line, 3, &left.join(","));
    }
}

/// The word that names exactly these notes (indices, ascending) by when
/// they are sung, so it still finds them when the take is cut differently.
fn name_of_notes(all: &[Note], wanted: &[usize]) -> String {
    let round = |t: f64| (t * 100.0).round() / 100.0;
    let named = |from: f64, to: f64| -> Vec<usize> {
        (0..all.len()).filter(|&k| notes::names(from, to, all[k].start, all[k].end)).collect()
    };
    let mut picks = Vec::new();
    let mut i = 0;
    while i < wanted.len() {
        let from = round(all[wanted[i]].start);
        // as many of them as one range names without naming another
        let whole = |j: &usize| named(from, round(all[wanted[*j]].end)) == wanted[i..=*j];
        let found = (i..wanted.len()).rev().find(whole);
        let j = found.unwrap_or(i);
        let mut pick = format!("@{:.2}s..{:.2}s", from, all[wanted[j]].end);
        if found.is_none() {
            // sung together with others: a note of a chord
            pick.push_str(&format!(":{}", notes::name_of(all[wanted[i]].center)));
        }
        picks.push(pick);
        i = j + 1;
    }
    picks.join(",")
}

/// The vocal's `track` line.
fn track_line(lines: &[String], track: &str) -> Result<usize, String> {
    let mut found = (0..lines.len()).filter(|&i| {
        let w = words(&lines[i]);
        w.len() > 2
            && w[0].1 == "track"
            && w[1].1 == track
            && w[2..].iter().any(|w| w.1.starts_with("vocal="))
    });
    match (found.next(), found.next()) {
        (Some(i), None) => Ok(i),
        (None, _) => Err(format!("no `track {} vocal=take.wav` line", track)),
        _ => Err(format!("more than one `track {} vocal=` line", track)),
    }
}

fn tune_lines(lines: &[String], track: &str) -> Result<Vec<TuneLine>, String> {
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let words: Vec<&str> = words(line).into_iter().map(|w| w.1).collect();
        if words.len() < 3 || words[0] != "tune" || words[1] != track {
            continue;
        }
        let mut one = Request::default();
        one.read_line(&words[2..].join(" "))
            .map_err(|e| format!("line {}: {}", at + 1, e))?;
        let what = match one.edits.pop() {
            None => What::Cuts(one.cuts),
            Some((select, _)) => What::Notes(
                select,
                words[3..].iter().filter_map(|w| Some(w.split_once('=')?.0.to_string())).collect(),
            ),
        };
        found.push(TuneLine { at, what });
    }
    Ok(found)
}

/// A new line after the track's last `tune` line, or after its own.
fn add_line(lines: &mut Vec<String>, tunes: &[TuneLine], home: usize, mut new: String) {
    let after = tunes.last().map_or(home, |t| t.at);
    let end = if lines[0].ends_with("\r\n") { "\r\n" } else { "\n" };
    if lines[after].ends_with('\n') {
        new.push_str(end);
    } else {
        lines[after].push_str(end);
    }
    lines.insert(after + 1, new);
}

/// Note numbers become times: a cut or a join counts the notes anew, and
/// `tune lead 7` would be an edit of another note.
fn numbers_to_times(lines: &mut [String], tunes: &[TuneLine], all: &[Note]) {
    for t in tunes {
        let What::Notes(Select::Some(picks), _) = &t.what else { continue };
        let old = words(&lines[t.at])[2].1.to_string();
        let new: Vec<String> = old
            .split(',')
            .zip(picks)
            .map(|(text, pick)| match *pick {
                Pick::Numbers(a, b) if b <= all.len() => {
                    name_of_notes(all, &(a - 1..b).collect::<Vec<usize>>())
                }
                // (a number the take doesn't have stays, and is warned of)
                _ => text.to_string(),
            })
            .collect();
        put_word(&mut lines[t.at], 2, &new.join(","));
    }
}

/// The song with one change made on `track`. `an` is the take as this text
/// cuts it. What comes back always loads: a value the song would refuse is
/// an error here.
pub fn rewrite(text: &str, track: &str, an: &Analysis, change: &Change) -> Result<String, String> {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(String::from).collect();
    let home = track_line(&lines, track)?;
    let tunes = tune_lines(&lines, track)?;
    let all = &an.notes;
    let note = |k: usize| {
        all.get(k).ok_or_else(|| format!("note {}: the take has {}", k + 1, all.len()))
    };
    let mut by_hand = Cuts::default();
    for t in &tunes {
        if let What::Cuts(c) = &t.what {
            by_hand.cut.extend(&c.cut);
            by_hand.join.extend(&c.join);
        }
    }
    match *change {
        Change::Set(k, options) => {
            let n = note(k)?;
            let mut set = NoteSettings::default();
            let mut pairs = Vec::new();
            for o in options {
                if !set.parse_option(o)? {
                    return Err(format!("'{}' is not a note's option", o));
                }
                pairs.extend(o.split_once('='));
            }
            // the last line that names this note alone, unless a later one
            // has the last word on one of these options
            let own = tunes.iter().rposition(|t| {
                matches!(&t.what, What::Notes(s @ Select::Some(_), _)
                    if s.has(k + 1, n) && (0..all.len()).all(|i| i == k || !s.has(i + 1, &all[i])))
            });
            let same = |keys: &[String]| pairs.iter().any(|(key, _)| keys.iter().any(|o| o == key));
            let overruled = |t: &TuneLine| {
                matches!(&t.what, What::Notes(s, keys) if s.has(k + 1, n) && same(keys))
            };
            match own.filter(|&o| !tunes[o + 1..].iter().any(overruled)) {
                Some(o) => {
                    for &(key, value) in &pairs {
                        put_option(&mut lines[tunes[o].at], 3, key, Some(value));
                    }
                }
                None => {
                    let name = name_of_notes(all, &[k]);
                    let new = format!("tune {} {} {}", track, name, options.join(" "));
                    add_line(&mut lines, &tunes, home, new);
                }
            }
        }
        Change::PutBack(k) => {
            let n = note(k)?;
            // the join that made this note, if no cut parts it again
            let whole = |p: &Pick| match *p {
                Pick::Time(a, b) => {
                    a < b
                        && (a..b).contains(&(0.5 * (n.start + n.end)))
                        && (n.start..n.end).contains(&(0.5 * (a + b)))
                        && !by_hand.cut.iter().any(|&t| a < t && t < b)
                }
                _ => false,
            };
            if by_hand.join.iter().any(|&(a, b)| whole(&Pick::Time(a, b))) {
                numbers_to_times(&mut lines, &tunes, all);
            }
            for t in &tunes {
                let line = &mut lines[t.at];
                match &t.what {
                    What::Notes(s @ Select::Some(_), _) if s.has(k + 1, n) => {
                        let others: Vec<usize> =
                            (0..all.len()).filter(|&i| i != k && s.has(i + 1, &all[i])).collect();
                        if others.is_empty() {
                            line.clear();
                        } else {
                            put_word(line, 2, &name_of_notes(all, &others));
                        }
                    }
                    What::Cuts(c) if !c.join.is_empty() => drop_times(line, &whole),
                    _ => {}
                }
            }
        }
        Change::Cut(t) => {
            if !all.iter().any(|n| n.start < t && t < n.end) {
                return Err(format!("cut @{:.2}s: no note sounds there", t));
            }
            numbers_to_times(&mut lines, &tunes, all);
            let ms = (t * 1000.0).round() / 1000.0;
            add_line(&mut lines, &tunes, home, format!("tune {} cut @{}s", track, ms));
        }
        Change::Uncut(k) => {
            let border = note(k)?.start;
            let here = |t: f64| (t - border).abs() <= 0.6 * an.track.hop;
            numbers_to_times(&mut lines, &tunes, all);
            if by_hand.cut.iter().any(|&t| here(t)) {
                for t in &tunes {
                    if matches!(&t.what, What::Cuts(c) if !c.cut.is_empty()) {
                        drop_times(&mut lines[t.at], &|p| {
                            matches!(*p, Pick::Time(a, b) if a == b && here(a))
                        });
                    }
                }
            } else {
                // joins are made before cuts, so this one has to name the
                // two notes as they are without the cuts
                let mut heard = an.clone();
                heard.cut(&Cuts { cut: Vec::new(), join: by_hand.join.clone() });
                let j = heard
                    .notes
                    .iter()
                    .position(|n| here(n.start))
                    .filter(|&j| j > 0)
                    .ok_or_else(|| format!("no two notes meet at @{:.2}s", border))?;
                let (from, to) = (heard.notes[j - 1].start, heard.notes[j].end);
                let new = format!("tune {} join @{:.2}s..{:.2}s", track, from, to);
                add_line(&mut lines, &tunes, home, new);
            }
        }
        Change::Track(key, value) => {
            match (key, value) {
                ("scale", Some(v)) => drop(Scale::parse(v)?),
                ("correct", Some(v)) => {
                    NoteSettings::default().parse_option(&format!("correct={}", v))?;
                }
                ("scale" | "correct", None) => {}
                _ => return Err(format!("{}= is not set for a whole take here", key)),
            }
            put_option(&mut lines[home], 2, key, value);
        }
    }
    Ok(lines.concat())
}

/// A song file open in the note editor.
pub struct Desk {
    path: PathBuf,
    text: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

impl Desk {
    pub fn open(path: &Path) -> Result<Desk, String> {
        Ok(Desk {
            path: path.to_path_buf(),
            text: read(path)?,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    /// The song as it is on disk since the last call.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Make a change and save it. False when it changes nothing.
    pub fn change(&mut self, track: &str, an: &Analysis, change: &Change) -> Result<bool, String> {
        self.look()?;
        let new = rewrite(&self.text, track, an, change)?;
        if new == self.text {
            return Ok(false);
        }
        save(&self.path, &new)?;
        self.undo.push(std::mem::replace(&mut self.text, new));
        self.redo.clear();
        Ok(true)
    }

    /// One change back. False when there is none.
    pub fn undo(&mut self) -> Result<bool, String> {
        self.look()?;
        step(&self.path, &mut self.text, &mut self.undo, &mut self.redo)
    }

    /// One undone change forward again. False when there is none.
    pub fn redo(&mut self) -> Result<bool, String> {
        self.look()?;
        step(&self.path, &mut self.text, &mut self.redo, &mut self.undo)
    }

    /// Somebody else saved the song: theirs counts. Nothing is written over
    /// it, and steps back to before it are gone. The notes on screen may be
    /// cut differently now, so the change at hand is refused.
    fn look(&mut self) -> Result<(), String> {
        let disk = read(&self.path)?;
        if disk == self.text {
            return Ok(());
        }
        self.text = disk;
        self.undo.clear();
        self.redo.clear();
        Err("the song was changed outside the editor and is read again".into())
    }
}

fn step(
    path: &Path,
    text: &mut String,
    from: &mut Vec<String>,
    to: &mut Vec<String>,
) -> Result<bool, String> {
    let Some(new) = from.last() else { return Ok(false) };
    save(path, new)?;
    to.push(std::mem::replace(text, from.pop().unwrap_or_default()));
    Ok(true)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))
}

/// Write beside the song, then put it in the song's place.
fn save(path: &Path, text: &str) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        // (a link stays a link: what it points to is replaced)
        let path = std::fs::canonicalize(path)?;
        let mut name = std::ffi::OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(".{}.tmp", std::process::id()));
        let new = path.with_file_name(name);
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&new)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::set_permissions(&new, std::fs::metadata(&path)?.permissions())?;
            std::fs::rename(&new, &path)
        };
        let done = write();
        if done.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        done
    };
    write().map_err(|e| format!("{}: {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::super::{pyin, PitchSet};
    use super::*;

    /// Three notes: A4 and B4 slurred, a rest, C5. A second each.
    fn take() -> Analysis {
        let mut cents = vec![6900.0; 200];
        cents.extend(vec![7100.0; 200]);
        cents.extend(vec![f64::NAN; 40]);
        cents.extend(vec![7200.0; 200]);
        let track = pyin::PitchTrack {
            hop: 0.005,
            f0: cents.iter().map(|&c| if c.is_nan() { 0.0 } else { pyin::hz_of(c) }).collect(),
            voiced_prob: vec![0.9; cents.len()],
            aperiodicity: vec![0.05; cents.len()],
            level_db: vec![-20.0; cents.len()],
        };
        let runs = notes::voiced_runs(&track);
        let (notes, curves, warnings) = notes::detect(&track, &Cuts::default());
        assert_eq!(notes.len(), 3);
        Analysis { rate: 44100, track, notes, curves, runs, warnings }
    }

    /// Cut the take as the song says, and list what it asks of each note.
    fn asks(text: &str, an: &mut Analysis) -> Vec<NoteSettings> {
        let mut req = Request::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("tune lead ") {
                req.read_line(strip_comment(rest)).unwrap();
            }
        }
        an.cut(&req.cuts);
        assert!(an.warnings.is_empty(), "{:?}\n{}", an.warnings, text);
        let ask = |(k, n): (usize, &Note)| {
            let named = req.edits.iter().filter(|e| e.0.has(k + 1, n));
            named.fold(NoteSettings::default(), |sum, e| e.1.over(&sum))
        };
        an.notes.iter().enumerate().map(ask).collect()
    }

    fn pitches(text: &str, an: &mut Analysis) -> Vec<Option<f64>> {
        let to = |s: NoteSettings| match s.pitch {
            Some(PitchSet::To(c)) => Some(c),
            _ => None,
        };
        asks(text, an).into_iter().map(to).collect()
    }

    const SONG: &str = "bpm 120\n\
        \n\
        track   lead vocal=take.wav  at=8   # C#4 is mine\n\
        A4:2 B4:2\n\
        track bass\n\
        A2:4\n";

    #[test]
    fn an_edit_is_one_line_and_every_other_byte_stays() {
        for song in [SONG.to_string(), SONG.replace('\n', "\r\n")] {
            let mut an = take();
            let end = if song.contains('\r') { "\r\n" } else { "\n" };
            let new = rewrite(&song, "lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap();
            let lines = new.split_inclusive('\n');
            let added: Vec<&str> = lines.filter(|l| l.starts_with("tune")).collect();
            assert_eq!(added.len(), 1, "{}", new);
            assert!(added[0].ends_with(&format!(" pitch=C5{}", end)), "{:?}", added);
            assert_eq!(new.replace(added[0], ""), song);
            assert_eq!(pitches(&new, &mut an), [None, Some(7200.0), None]);
            // the same note again: the same line
            let again = Change::Set(1, &["pitch=D5", "drift=0.5"]);
            let new = rewrite(&new, "lead", &an, &again).unwrap();
            assert_eq!(new.lines().filter(|l| l.starts_with("tune")).count(), 1, "{}", new);
            assert_eq!(pitches(&new, &mut an), [None, Some(7400.0), None]);
            assert_eq!(rewrite(&new, "lead", &an, &Change::PutBack(1)).unwrap(), song);
        }
    }

    #[test]
    fn a_song_that_ends_without_a_line_end_can_be_edited() {
        let an = take();
        let new = rewrite("track lead vocal=a.wav", "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(new, "track lead vocal=a.wav\ntune lead cut @0.5s");
    }

    #[test]
    fn the_hand_has_the_last_word() {
        let mut an = take();
        let song = format!("{}tune lead 2 pitch=B4 # flat\ntune lead all pitch=keep\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::Set(1, &["pitch=C5"])).unwrap();
        assert!(new.starts_with(&song), "{}", new);
        assert_eq!(pitches(&new, &mut an), [None, Some(7200.0), None]);
        // nothing later speaks of drift: it goes on the note's last line
        let new = rewrite(&new, "lead", &an, &Change::Set(1, &["drift=0"])).unwrap();
        assert!(new.ends_with(" pitch=C5 drift=0\n"), "{}", new);
    }

    #[test]
    fn a_cut_leaves_every_edit_on_its_note() {
        let mut an = take();
        let song = format!("{}tune lead 2..3 vibrato=0\ntune lead 3 pitch=D5\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(pitches(&new, &mut an), [None, None, None, Some(7400.0)]);
        let still: Vec<bool> =
            asks(&new, &mut an).iter().map(|s| s.vibrato == Some(0.0)).collect();
        assert_eq!(still, [false, false, true, true]);
        assert!(rewrite(&new, "lead", &an, &Change::Cut(2.1)).is_err(), "a cut in the rest");
    }

    #[test]
    fn a_border_goes_and_comes_back() {
        let mut an = take();
        // one the tuner heard, and back by putting the whole note back
        let joined = rewrite(SONG, "lead", &an, &Change::Uncut(1)).unwrap();
        assert_eq!(asks(&joined, &mut an).len(), 2, "{}", joined);
        assert_eq!(rewrite(&joined, "lead", &an, &Change::PutBack(0)).unwrap(), SONG);
        // one set by hand
        let mut an = take();
        let cut = rewrite(SONG, "lead", &an, &Change::Cut(0.5)).unwrap();
        assert_eq!(asks(&cut, &mut an).len(), 4, "{}", cut);
        assert_eq!(rewrite(&cut, "lead", &an, &Change::Uncut(1)).unwrap(), SONG);
        // one the tuner heard, next to a note cut by hand: the cut stays
        let both = rewrite(&cut, "lead", &an, &Change::Uncut(2)).unwrap();
        assert_eq!(asks(&both, &mut an).len(), 3, "{}", both);
        assert!((an.notes[1].start - 0.5).abs() < 1e-9 && an.notes[1].end > 1.9, "{}", both);
    }

    #[test]
    fn one_note_goes_back_and_the_others_keep_their_edit() {
        let mut an = take();
        let song = format!("{}tune lead all drift=0.5\ntune lead 1..3 vibrato=0.5\n", SONG);
        let new = rewrite(&song, "lead", &an, &Change::PutBack(1)).unwrap();
        let left: Vec<_> = asks(&new, &mut an).iter().map(|s| (s.drift, s.vibrato)).collect();
        assert_eq!(left, [(Some(0.5), Some(0.5)), (Some(0.5), None), (Some(0.5), Some(0.5))]);
    }

    #[test]
    fn key_and_correct_stand_on_the_track_line() {
        let an = take();
        let set = |song: &str, key, value| rewrite(song, "lead", &an, &Change::Track(key, value));
        let new = set(SONG, "scale", Some("C#:minor")).unwrap();
        assert_eq!(new, SONG.replace("at=8", "at=8 scale=C#:minor"));
        let new = set(&new, "correct", Some("0.7")).unwrap();
        assert_eq!(new, SONG.replace("at=8", "at=8 scale=C#:minor correct=0.7"));
        let new = set(&set(&new, "scale", None).unwrap(), "correct", None).unwrap();
        assert_eq!(new, SONG);
        for (key, value) in [("scale", "H:minor"), ("correct", "7"), ("vocal", "b.wav")] {
            assert!(set(SONG, key, Some(value)).is_err(), "{}={}", key, value);
        }
        assert!(rewrite(SONG, "bass", &an, &Change::Cut(0.5)).is_err(), "bass is no vocal");
    }

    #[test]
    fn undo_steps_back_and_never_over_somebody_elses_save() {
        let dir = std::env::temp_dir().join(format!("patina-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("desk.song");
        std::fs::write(&path, SONG).unwrap();
        let disk = || std::fs::read_to_string(&path).unwrap();
        let an = take();
        let mut desk = Desk::open(&path).unwrap();
        assert!(desk.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
        let edited = disk();
        assert!(edited != SONG && edited == desk.text());
        assert!(!desk.change("lead", &an, &Change::Set(0, &["pitch=G4"])).unwrap());
        assert!(desk.undo().unwrap());
        assert_eq!(disk(), SONG);
        assert!(!desk.undo().unwrap());
        assert!(desk.redo().unwrap());
        assert_eq!(disk(), edited);
        // somebody saves the song: theirs stays, and is read
        let theirs = SONG.replace("120", "90");
        std::fs::write(&path, &theirs).unwrap();
        assert!(desk.undo().is_err());
        assert_eq!((disk().as_str(), desk.text()), (theirs.as_str(), theirs.as_str()));
        assert!(!desk.undo().unwrap());
        assert!(desk.change("lead", &an, &Change::Cut(0.5)).unwrap());
        assert!(disk().starts_with("bpm 90\n"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "a file was left behind");
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}

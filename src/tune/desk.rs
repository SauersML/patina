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
    /// joins that made it. `tune TRACK all` lines stay.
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
        let mut pick = format!("@{:.2}s..{:.2}s", from, round(all[wanted[j]].end));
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

/// The borders set by hand in these lines.
fn cuts_of(tunes: &[TuneLine]) -> Cuts {
    let mut cuts = Cuts::default();
    for t in tunes {
        if let What::Cuts(c) = &t.what {
            cuts.cut.extend(&c.cut);
            cuts.join.extend(&c.join);
        }
    }
    cuts
}

fn cut_anew(an: &Analysis, cuts: &Cuts) -> Analysis {
    let mut an = an.clone();
    an.cut(cuts);
    an
}

/// Is the middle of `from..to` sung in this note?
fn holds(n: &Note, from: f64, to: f64) -> bool {
    (n.start..n.end).contains(&(0.5 * (from + to)))
}

/// Which of the old notes each new one was, after the take is cut anew.
fn origins(old: &[Note], new: &[Note]) -> Vec<Vec<usize>> {
    if old.len() == new.len() {
        // a border moved, and maybe past the middle of a note
        return (0..new.len()).map(|k| vec![k]).collect();
    }
    let shared = |a: &Note, b: &Note| a.end.min(b.end) - a.start.max(b.start);
    let nearest = |n: &Note, all: &[Note]| {
        (0..all.len()).max_by(|&i, &j| shared(n, &all[i]).total_cmp(&shared(n, &all[j])))
    };
    let mut from: Vec<Vec<usize>> =
        new.iter().map(|n| nearest(n, old).into_iter().collect()).collect();
    for (k, n) in old.iter().enumerate() {
        if let Some(j) = nearest(n, new) {
            if !from[j].contains(&k) {
                from[j].push(k);
            }
        }
    }
    from
}

/// Every edit stays on its note: a line that would find other notes in the
/// new cut than it found in the old one names them anew. `gone` is a note
/// (of the old) to leave out.
fn keep_names(
    lines: &mut [String],
    tunes: &[TuneLine],
    old: &[Note],
    new: &[Note],
    gone: Option<usize>,
) -> Result<(), String> {
    let from = origins(old, new);
    for t in tunes {
        let What::Notes(select @ Select::Some(_), _) = &t.what else { continue };
        let had: Vec<bool> = (0..old.len()).map(|k| select.has(k + 1, &old[k])).collect();
        let meant = |j: usize| from[j].iter().any(|&k| had[k] && Some(k) != gone);
        if (0..new.len()).all(|j| select.has(j + 1, &new[j]) == meant(j)) {
            continue;
        }
        let wanted: Vec<usize> = (0..new.len()).filter(|&j| meant(j)).collect();
        let line = &mut lines[t.at];
        if !wanted.is_empty() {
            put_word(line, 2, &name_of_notes(new, &wanted));
        } else if gone.map_or(false, |k| had[k]) {
            line.clear();
        } else {
            return Err(format!(
                "line {}: it names a note the take doesn't have, and would now change another one",
                t.at + 1
            ));
        }
    }
    Ok(())
}

/// The song with one change made on `track`. `an` is the take as this text
/// cuts it. What comes back always loads: what the song would refuse or
/// warn of is an error here.
pub fn rewrite(text: &str, track: &str, an: &Analysis, change: &Change) -> Result<String, String> {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(String::from).collect();
    let home = track_line(&lines, track)?;
    let tunes = tune_lines(&lines, track)?;
    let all = &an.notes;
    let note = |k: usize| {
        all.get(k).ok_or_else(|| format!("note {}: the take has {}", k + 1, all.len()))
    };
    let by_hand = cuts_of(&tunes);
    // joins are made before cuts: the take with the joins alone
    let joined = || cut_anew(an, &Cuts { cut: Vec::new(), join: by_hand.join.clone() });
    let mut gone = None;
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
            gone = Some(k);
            // the joins that made this note go too, unless it is only a
            // piece cut out of what they made
            let joined = joined();
            let made = joined.notes.iter().find(|h| holds(h, n.start, n.end));
            let pieces = |h: &Note| all.iter().filter(|m| holds(h, m.start, m.end)).count();
            if let Some(h) = made.filter(|h| pieces(h) == 1) {
                for t in &tunes {
                    if matches!(&t.what, What::Cuts(c) if !c.join.is_empty()) {
                        drop_times(&mut lines[t.at], &|p| {
                            matches!(*p, Pick::Time(a, b) if a < b && holds(h, a, b))
                        });
                    }
                }
            }
        }
        Change::Cut(t) => {
            let ms = (t * 1000.0).round() / 1000.0;
            add_line(&mut lines, &tunes, home, format!("tune {} cut @{}s", track, ms));
        }
        Change::Uncut(k) => {
            let border = note(k)?.start;
            let here = |t: f64| (t - border).abs() <= 0.6 * an.track.hop;
            if by_hand.cut.iter().any(|&t| here(t)) {
                for t in &tunes {
                    if matches!(&t.what, What::Cuts(c) if !c.cut.is_empty()) {
                        drop_times(&mut lines[t.at], &|p| {
                            matches!(*p, Pick::Time(a, b) if a == b && here(a))
                        });
                    }
                }
            } else {
                let joined = joined();
                let two = joined.notes.windows(2).find(|w| here(w[1].start));
                // (over a rest it would make one note of two phrases)
                let two = two.filter(|w| w[1].start - w[0].end < notes::CONSONANT_S);
                let two = two.ok_or_else(|| format!("no two notes meet at @{:.2}s", border))?;
                let new = format!("tune {} join @{:.2}s..{:.2}s", track, two[0].start, two[1].end);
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
    // (a new line comes after the old ones, so they are where they were)
    let cuts = cuts_of(&tune_lines(&lines, track)?);
    if cuts == by_hand {
        keep_names(&mut lines, &tunes, all, all, gone)?;
    } else {
        let now = cut_anew(an, &cuts);
        if let Some(w) = now.warnings.iter().find(|w| !an.warnings.contains(w)) {
            return Err(w.clone());
        }
        if matches!(change, Change::Cut(_)) && now.notes == an.notes {
            return Ok(text.to_string()); // there is a border already
        }
        keep_names(&mut lines, &tunes, all, &now.notes, gone)?;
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

    const REST: f64 = f64::NAN;

    /// Three notes: A4 and B4 slurred, a rest, C5. A second each.
    fn take() -> Analysis {
        let an = heard(&[(6900.0, 200), (7100.0, 200), (REST, 40), (7200.0, 200)]);
        assert_eq!(an.notes.len(), 3);
        an
    }

    /// A take on these pitches (cents), each for so many frames of 5 ms.
    fn heard(line: &[(f64, usize)]) -> Analysis {
        let cents: Vec<f64> = line.iter().flat_map(|&(c, n)| vec![c; n]).collect();
        let track = pyin::PitchTrack {
            hop: 0.005,
            f0: cents.iter().map(|&c| if c.is_nan() { 0.0 } else { pyin::hz_of(c) }).collect(),
            voiced_prob: vec![0.9; cents.len()],
            aperiodicity: vec![0.05; cents.len()],
            level_db: vec![-20.0; cents.len()],
        };
        let runs = notes::voiced_runs(&track);
        let (notes, curves, warnings) = notes::detect(&track, &Cuts::default());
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
        // a line that still finds its note stays as it was written
        let song = format!("{}tune lead 2 pitch=C5\n", SONG);
        let new = rewrite(&song, "lead", &take(), &Change::Cut(2.7)).unwrap();
        assert_eq!(new, format!("{}tune lead cut @2.7s\n", song));
        // and one that found none doesn't get one
        let song = format!("{}tune lead 4 pitch=C5\n", SONG);
        assert!(rewrite(&song, "lead", &take(), &Change::Cut(2.7)).is_err());
    }

    #[test]
    fn a_moved_border_leaves_every_edit_on_its_note() {
        // a short note slurred into a long one, and the border between them
        // moved to before the short one's middle
        let mut an = heard(&[(7200.0, 30), (7700.0, 100)]);
        let border = an.notes[1].start;
        assert!(an.notes.len() == 2 && border < 0.19, "{:?}", an.notes);
        let song = rewrite(SONG, "lead", &an, &Change::Set(0, &["pitch=D5"])).unwrap();
        let new = rewrite(&song, "lead", &an, &Change::Cut(border - 0.095)).unwrap();
        assert_eq!(pitches(&new, &mut an), [Some(7400.0), None], "{}", new);
        assert!((an.notes[1].start - (border - 0.095)).abs() < 1e-9, "{:?}", an.notes);
        // and back
        let back = rewrite(&new, "lead", &an, &Change::Uncut(1)).unwrap();
        assert_eq!(pitches(&back, &mut an), [Some(7400.0), None], "{}", back);
        assert_eq!(an.notes[1].start, border);
    }

    #[test]
    fn a_cut_that_cannot_be_made_is_not_written() {
        let an = take();
        for t in [2.1, 3.19] {
            assert!(rewrite(SONG, "lead", &an, &Change::Cut(t)).is_err(), "a cut at {} s", t);
        }
        let border = an.notes[1].start;
        assert_eq!(rewrite(SONG, "lead", &an, &Change::Cut(border)).unwrap(), SONG);
        assert!(rewrite(SONG, "lead", &an, &Change::Uncut(2)).is_err(), "joined over a rest");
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
        // two joins, one over the other, both go
        let song = format!("{}tune lead join @0s..2s\ntune lead join @0s..3.2s\n", SONG);
        let mut whole = take();
        assert_eq!(asks(&song, &mut whole).len(), 1);
        assert_eq!(rewrite(&song, "lead", &whole, &Change::PutBack(0)).unwrap(), SONG);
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

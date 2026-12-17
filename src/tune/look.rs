// src/tune/look.rs
//
// The notes to look at first: those furthest from the scale. Which note was
// meant only the singer knows, so this moves nothing. It says where to look,
// and how to move a note if you choose to.

use super::notes::{name_of, Cuts, Note};
use super::{NoteSettings, Request};

/// Seconds. On vocadito (people singing alone) notes shorter than about this
/// scatter around the note they mean by half a semitone or more, so the centre
/// doesn't say which one that is.
const SHORT_S: f64 = 0.13;

/// The list, a line for each note, by time: where a key is given that moves
/// nothing by itself (`scale=A:minor correct=0`), and no melody is written.
/// `track`: the name its `tune` line needs; a take outside a song has none
/// and is edited with `--edit`.
pub fn report(notes: &[Note], req: &Request, track: Option<&str>) -> String {
    if notes.is_empty() || !req.melody.is_empty() {
        return String::new();
    }
    let Some(key) = req.scale.as_ref().filter(|s| s.classes.len() < 12) else {
        let nothing_asked = req.scale.is_none()
            && req.edits.is_empty()
            && req.cuts == Cuts::default()
            && req.defaults == NoteSettings::default();
        return if nothing_asked {
            "no list of notes to look at first: without the key it finds wrong notes hardly more often \
             than chance. With it: scale=A:minor correct=0\n"
                .into()
        } else {
            String::new()
        };
    };
    if req.defaults.correct != Some(0.0) {
        return String::new();
    }
    let mut far: Vec<(&Note, f64)> = notes
        .iter()
        .filter(|n| n.len() >= SHORT_S)
        .map(|n| (n, n.center - key.snap(n.center)))
        .collect();
    let short = notes.len() - far.len();
    far.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    far.truncate(far.len().div_ceil(10));
    far.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
    let mut said = String::new();
    if !far.is_empty() {
        said += "look at these first, furthest from the scale (the list moves nothing):\n";
    }
    for (n, off) in far {
        let (at, to) = (0.5 * (n.start + n.end), name_of(n.center - off));
        let edit = format!("@{:.2}s pitch={}", at, to);
        said += &format!(
            "? @{:.2}s  {}  {:.0} cents {} {}  {}\n",
            at,
            name_of(n.center),
            off.abs(),
            if off < 0.0 { "under" } else { "over" },
            to,
            track.map_or(format!("--edit \"{}\"", edit), |t| format!("tune {} {}", t, edit)),
        );
    }
    if short > 0 {
        said += &format!("{} not judged: shorter than {} s\n", short, SHORT_S);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::notes::Curves;
    use crate::tune::pyin::PitchTrack;
    use crate::tune::{plan, Analysis, Scale, Written};

    /// Notes one after the other: cents, and seconds held.
    fn take(sung: &[(f64, f64)]) -> Vec<Note> {
        let mut t = 0.0;
        let mut note = |&(center, secs): &(f64, f64)| {
            let start = t;
            t += secs + 0.1;
            Note {
                a: 0,
                b: 0,
                start,
                end: start + secs,
                center,
                drift: 0.0,
                vibrato: None,
                level_db: -20.0,
                joined: false,
            }
        };
        sung.iter().map(&mut note).collect()
    }

    fn asked(scale: &str, options: &[&str]) -> Request {
        let mut req = Request { scale: Some(Scale::parse(scale).unwrap()), ..Default::default() };
        for o in options {
            assert!(req.defaults.parse_option(o).unwrap());
        }
        req
    }

    #[test]
    fn the_list_names_what_is_furthest_from_the_scale() {
        // ten notes long enough to judge, so one line; the last is too short
        let mut sung = vec![(6000.0, 0.5); 8];
        sung.extend([(6930.0, 2.0), (6440.0, 0.2), (6445.0, 0.1)]);
        let notes = take(&sung);
        let mut req = asked("C:major", &["correct=0"]);
        let said = report(&notes, &req, Some("lead"));
        assert_eq!(
            said,
            "look at these first, furthest from the scale (the list moves nothing):\n\
             ? @7.00s  E4+40c  40 cents over E4  tune lead @7.00s pitch=E4\n\
             1 not judged: shorter than 0.13 s\n"
        );
        assert!(report(&notes, &req, None).contains("  --edit \"@7.00s pitch=E4\"\n"));
        // the line it prints moves that note, and no other
        let an = Analysis {
            rate: 24000,
            track: PitchTrack::default(),
            notes: notes.clone(),
            curves: Curves::default(),
            runs: Vec::new(),
            warnings: Vec::new(),
        };
        let line = said.lines().nth(1).unwrap().split_once("tune lead ").unwrap().1;
        req.read_line(line).unwrap();
        for (k, (p, n)) in plan(&an, &req, &|_| 0.5).0.iter().zip(&notes).enumerate() {
            assert_eq!(p.to, if k == 9 { 6400.0 } else { n.center }, "note {}", k + 1);
        }
        // C#5 in tune is far from C major
        let notes = take(&[(7210.0, 1.0), (7300.0, 1.0)]);
        let said = report(&notes, &asked("C:major", &["correct=0"]), None);
        assert!(said.contains("C#5  100 cents over C5"), "{}", said);
    }

    #[test]
    fn no_list_without_a_key_or_where_the_scale_moves_the_notes() {
        let notes = take(&[(6930.0, 1.0), (6000.0, 1.0)]);
        // nothing asked: it says what is missing
        let said = report(&notes, &Request::default(), None);
        assert!(said.starts_with("no list") && said.ends_with("scale=A:minor correct=0\n"), "{}", said);
        assert_eq!(report(&[], &Request::default(), None), "");
        // an edit alone, a scale that moves every note, no key in the scale
        let mut edit = Request::default();
        edit.read_line("1 pitch=A4").unwrap();
        for req in [edit, asked("C:major", &[]), asked("chromatic", &["correct=0"])] {
            assert_eq!(report(&notes, &req, None), "", "{:?}", req);
        }
        // a written melody says itself which notes are meant
        let mut written = asked("C:major", &["correct=0"]);
        written.melody = vec![Written { start: 0.0, end: 1.0, cents: 6900.0 }];
        assert_eq!(report(&notes, &written, None), "");
    }
}

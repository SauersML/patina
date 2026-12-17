// src/tune/chords/take.rs
//
// A song's `chords=` track: the chords its `tune` lines write down, their
// notes planned like sung ones (scale=, pitch=, correct=, note_gain=) and
// changed. Only written chords are touched.

use super::hear::{hear, Chord};
use super::{change, Change, Voice};
use crate::sampler::SampleData;
use crate::tune::notes::{name_of, Curves, Note};
use crate::tune::pyin::PitchTrack;
use crate::tune::resynth::TimeMap;
use crate::tune::{
    mono_of, parse_pitch_set, plan, sung_classes, Analysis, Corrected, NoteSettings, Pick, PitchSet,
    Plan, Request, Select,
};

/// `chord @1.42s E2,B2,E3`: what sounds after the strum at 1.42 s.
pub fn parse(line: &str) -> Result<Chord, String> {
    let wrong = || format!("tune: '{line}': write chord @1.42s E2,B2,E3");
    let [_, at, names] = line.split_whitespace().collect::<Vec<_>>()[..] else {
        return Err(wrong());
    };
    let at = match Select::parse(at) {
        Ok(Select::Some(picks)) => match picks[..] {
            [Pick::Time(at, until)] if at == until => at,
            _ => return Err(wrong()),
        },
        _ => return Err(wrong()),
    };
    let key = |name| match parse_pitch_set(name) {
        Ok(PitchSet::To(cents)) if cents % 100.0 == 0.0 => Ok((cents / 100.0) as i32),
        _ => Err(wrong()),
    };
    let mut keys: Vec<i32> = names.split(',').map(key).collect::<Result<_, _>>()?;
    keys.sort();
    keys.dedup();
    if !(2..=4).contains(&keys.len()) {
        return Err(format!(
            "tune: '{line}': write two to four different notes (of more, one can't be told from the rest well enough)"
        ));
    }
    Ok(Chord { at, keys })
}

/// Tune a `chords=` take as its track line and its `tune` lines ask.
pub fn tune(take: &SampleData, req: &Request) -> Result<(Analysis, Corrected), String> {
    let one_voice = |s: &NoteSettings| {
        let given = [s.leave, s.drift, s.vibrato, s.formant, s.shift, s.len];
        s.transition.is_some() || given.iter().any(|v| v.is_some())
    };
    if one_voice(&req.defaults) || req.edits.iter().any(|e| one_voice(&e.1)) {
        return Err(
            "a chords= track knows scale=, pitch=, correct= and note_gain= (leave=, drift=, vibrato=, transition=, \
             formant=, shift= and len= are for a vocal= track)"
                .into(),
        );
    }
    if req.timing.is_some() || req.grid.is_some() || !req.melody.is_empty() {
        return Err(
            "a chords= track follows no written notes, no timing= and no grid=: change its notes with \
             `tune` lines"
                .into(),
        );
    }
    let rate = take.rate as f64;
    let heard = hear(&mono_of(&take.left, &take.right), rate, &req.written);
    let voices = &heard.notes;
    let note = |v: &Voice| Note {
        a: 0,
        b: 0,
        start: v.on as f64 / rate,
        end: v.off as f64 / rate,
        center: 6900.0 + 1200.0 * (v.f0 / 440.0).log2(),
        drift: 0.0,
        vibrato: None,
        level_db: v.level_db,
        joined: false,
    };
    let notes: Vec<Note> = voices.iter().map(note).collect();
    let an = Analysis {
        rate: take.rate,
        track: PitchTrack::default(),
        sung: sung_classes(&notes),
        notes,
        curves: Curves::default(),
        runs: Vec::new(),
        warnings: Vec::new(),
    };
    let (plans, mut warnings) = plan(&an, req, &|_| 1.0);
    warnings.extend(doubts(&an, &plans, &heard.unwritten));
    warnings.extend(heard.twice.iter().map(|(a, b)| {
        format!(
            "tune: chord @{a}s and chord @{b}s write down the same strum; the second one counts"
        )
    }));
    let changes: Vec<Change> = plans
        .iter()
        .map(|p| Change {
            cents: p.to - p.from,
            gain: 10f64.powf(p.gain_db / 20.0),
        })
        .collect();
    let mut out = change(
        &[take.left.clone(), take.right.clone()],
        rate,
        voices,
        &changes,
    );
    let (right, left) = (out.pop().unwrap(), out.pop().unwrap());
    let cor = Corrected {
        left,
        right,
        lead: 0,
        plans,
        map: TimeMap::identity(),
        target: Vec::new(),
        warnings,
    };
    Ok((an, cor))
}

fn changed(p: &Plan) -> bool {
    p.to != p.from || p.gain_db != 0.0
}

/// What the author should know before trusting the result.
fn doubts(an: &Analysis, plans: &[Plan], unwritten: &[f64]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, n) in an.notes.iter().enumerate() {
        let name = name_of((n.center / 100.0).round() * 100.0);
        let with: Vec<&Note> = an
            .notes
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != k && o.start < n.end - 0.05 && n.start < o.end - 0.05)
            .map(|(_, o)| o)
            .collect();
        let at = format!("@{:.2}s", n.start);
        let loudest = with.iter().map(|o| o.level_db).fold(f64::MIN, f64::max);
        if n.level_db < loudest - 45.0 {
            out.push(format!(
                "tune: hardly any {name} is heard in the chord at {at}"
            ));
        }
        if !changed(&plans[k]) {
            continue;
        }
        for o in with {
            let apart = (n.center - o.center).abs() / 1200.0;
            if apart > 0.5 && (apart - apart.round()).abs() < 0.04 {
                let other = name_of((o.center / 100.0).round() * 100.0);
                out.push(format!(
                    "tune: {name} at {at} is changed while {other} sounds, octaves apart: \
                     every partial of the higher one lies on the lower one's, so listen for \
                     what stays behind"
                ));
            }
        }
        if let Some(t) = unwritten
            .iter()
            .find(|t| (n.start + 0.05..n.end - 0.05).contains(*t))
        {
            out.push(format!(
                "tune: the changed {name} at {at} rings on through a strum at @{t:.2}s that no \
                 chord line writes down: if notes begin there, write them down too"
            ));
        }
    }
    out
}

/// Every note of the written chords, by the name `tune` lines call it, and
/// what was done to it.
pub fn report(an: &Analysis, cor: &Corrected) -> String {
    let mut s = format!(
        "{:>3}  {:<22} {:>6} {:>6}  change\n",
        "#", "name", "cents", "dB"
    );
    for (k, (n, p)) in an.notes.iter().zip(&cor.plans).enumerate() {
        let key = (n.center / 100.0).round() * 100.0;
        let name = format!("@{:.2}s..{:.2}s:{}", n.start, n.end, name_of(key));
        let mut change = Vec::new();
        if p.to != p.from {
            change.push(format!("to {}", name_of(p.to)));
        }
        if p.gain_db == f64::NEG_INFINITY {
            change.push("off".into());
        } else if p.gain_db != 0.0 {
            change.push(format!("{:+.1} dB", p.gain_db));
        }
        let (k, off, change) = (k + 1, n.center - key, change.join(", "));
        s += &format!(
            "{k:>3}  {name:<22} {off:>+6.1} {:>6.1}  {change}\n",
            n.level_db
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::super::fit::C;
    use super::super::tests::{string, sum, voice, RATE};
    use super::*;

    /// How loud `x` is at `f` Hz between 1 s and 2 s, dB.
    fn level(x: &[f32], f: f64) -> f64 {
        let turn = std::f64::consts::TAU / RATE;
        let mut s = C::default();
        for (t, x) in x[RATE as usize..2 * RATE as usize].iter().enumerate() {
            let hann = 1.0 - (turn * t as f64).cos();
            s += C::cis(-turn * f * t as f64) * (hann * *x as f64);
        }
        10.0 * (s.power() + 1e-30).log10()
    }

    #[test]
    fn a_song_changes_one_note_of_a_strum() {
        let len = (3.0 * RATE) as usize;
        let keys = [50.0, 57.0, 66.0];
        let part = |k: usize, key: f64| {
            string(&voice(key, 0.1 + 0.012 * k as f64), 0.1, k as u64 + 1, len)
        };
        let x = sum(&[part(0, keys[0]), part(1, keys[1]), part(2, keys[2])]);
        let want = sum(&[part(0, keys[0]), part(1, keys[1]), part(2, 65.0)]);
        let take = SampleData {
            left: x.clone(),
            right: x.clone(),
            rate: RATE as u32,
        };
        let ask = |lines: &[&str]| {
            let mut req = Request {
                chords: true,
                ..Default::default()
            };
            lines.iter().for_each(|l| req.read_line(l).unwrap());
            tune(&take, &req)
        };
        let chord = "chord @1s D3,A3,F#4";
        let (an, cor) = ask(&[chord, "@1s:F#4 pitch=F4"]).unwrap();
        let said = report(&an, &cor);
        let heard: Vec<f64> = an
            .notes
            .iter()
            .map(|n| (n.center / 100.0).round())
            .collect();
        assert_eq!(heard, keys, "{said}");
        assert_eq!(cor.left, cor.right);
        assert!(cor.warnings.is_empty(), "{:?}", cor.warnings);
        assert!(said.contains(":F#4 ") && said.contains("to F4"), "{said}");
        // The ear dates the notes of a strum by its first, so the moved one is
        // not in phase with the played one: compare levels, not waveforms.
        let off = |a: &[f32], b: &[f32], key: f64, h: usize| {
            let f = voice(key, 0.0).partial(h);
            level(a, f) - level(b, f)
        };
        for h in 1..=3 {
            let there = off(&cor.left, &want, 65.0, h);
            assert!(there.abs() < 2.0, "F4's partial {h}: {there:+.1} dB");
            let gone = off(&cor.left, &x, 66.0, h);
            assert!(gone < -25.0, "F#4's partial {h}: {gone:+.1} dB");
            for key in [50.0, 57.0] {
                let still = off(&cor.left, &x, key, h);
                assert!(still.abs() < 0.1, "{key}'s partial {h}: {still:+.2} dB");
            }
        }
        // nothing asked, nothing touched
        assert_eq!(ask(&[chord]).unwrap().1.left, x);
        assert!(ask(&[chord, "all vibrato=0"]).is_err());
        // of two lines for one strum the second counts, and that is said
        let (an, cor) = ask(&["chord @0.5s D3,A3", chord]).unwrap();
        assert_eq!(an.notes.len(), 3);
        let both = |w: &String| w.contains("@0.5s") && w.contains("@1s");
        assert!(cor.warnings.iter().any(both), "{:?}", cor.warnings);
        // an octave is changed with a warning that names both notes
        let (_, cor) = ask(&["chord @1s D3,A3,D4", "@1s:D3 note_gain=-6"]).unwrap();
        let octave = |w: &String| w.contains("D3") && w.contains("D4");
        assert!(cor.warnings.iter().any(octave), "{:?}", cor.warnings);
    }

    #[test]
    fn a_chord_line_is_two_to_four_notes_at_a_moment() {
        let chord = parse("chord @1.42s E2,B2,G#3,E2").unwrap();
        assert_eq!((chord.at, chord.keys), (1.42, vec![40, 47, 56]));
        for bad in [
            "chord @1.42s E2",
            "chord @1.42s E2,B2,E3,G#3,B3",
            "chord @1.42s",
            "chord 3 E2,B2",
            "chord @1s..2s E2,B2",
            "chord @1.42s E2,H2",
            "chord @1.42s E2,B2+20c",
            "chord @1.42s E2, B2",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        // one voice at a time has no chords, and chords no borders between notes
        assert!(Request::default().read_line("chord @1.42s E2,B2").is_err());
        let mut chords = Request {
            chords: true,
            ..Default::default()
        };
        assert!(chords.read_line("cut @1.42s").is_err());
    }
}

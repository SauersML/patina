// A song that was listened to, as one screen of text and as JSON.

use super::findings::{fader, Account, Finding, Granted};
use super::*;
use std::fmt::Write as _;

/// How many findings come with advice, and how many more get a line.
const FIRST: usize = 3;
const ALSO: usize = 6;
/// Sections side by side in one table.
const COLUMNS: usize = 10;
/// A track this far under the mix does not play.
const PLAYS_DB: f32 = -50.0;

/// One row of numbers: a track in every section, LUFS (None: it is silent).
type Row = Vec<Option<f32>>;

impl Heard {
    /// The song's sections, or eight parts of it when it names none.
    fn parts(&self) -> Vec<(String, Range<f64>)> {
        if !self.sections.is_empty() {
            return self.sections.clone();
        }
        let first = self.places.iter().take_while(|p| p.0 < 0.0).count().max(1) - 1;
        let n = self.places.len() - first;
        let step = n.div_ceil(8).max(1);
        (first..self.places.len())
            .step_by(step)
            .map(|k| {
                let name = match (self.beats, self.bars) {
                    (true, true) => format!("m{}", k + 1),
                    (true, false) => format!("{}..", k * PLACE_BEATS),
                    _ => format!("{}s..", k * PLACE_S),
                };
                let to = self.places.get(k + step).map_or(f64::INFINITY, |p| p.0);
                (name, self.places[k].0.max(0.0)..to)
            })
            .collect()
    }

    /// What brings a track's level to its LUFS in the finished mix, dB.
    fn to_the_mix(&self) -> f32 {
        self.mix.meter.levels(1.0).2 - self.loudness()
    }

    pub(super) fn lufs(&self, t: &Track, frames: Range<usize>) -> Option<f32> {
        let level = t.ear.level(&self.bank, frames);
        let lufs = db(level) + self.to_the_mix();
        (level > 0.0 && lufs > self.mix.meter.levels(1.0).2 + PLAYS_DB).then_some(lufs)
    }

    /// The whole mix and every track in every part.
    fn by_part(&self, parts: &[(String, Range<f64>)]) -> (Row, Vec<Row>) {
        let frames: Vec<Range<usize>> = parts.iter().map(|p| self.between(&p.1)).collect();
        let whole = |f: &Range<usize>| {
            let lufs = db(self.mix.ear.level(&self.bank, f.clone())) - 0.691;
            (lufs > -70.0).then_some(lufs)
        };
        let track = |t: &Track| frames.iter().map(|f| self.lufs(t, f.clone())).collect();
        (frames.iter().map(whole).collect(), self.tracks.iter().map(track).collect())
    }

    /// The frequency where most of a track is.
    fn most_at(&self, t: &Track) -> f32 {
        let in_band = |b: usize| self.bank.weight[b] * t.ear.power.iter().map(|p| p[b]).sum::<f32>();
        self.bank.centre[(0..BANDS).max_by(|&a, &b| in_band(a).total_cmp(&in_band(b))).unwrap_or(0)]
    }

    fn stage(&self) -> (&'static str, f32) {
        let most = self.mix.taken.iter().fold(0.0f32, |m, t| m.max(*t));
        match self.mix.stage {
            Stage::Tanh => ("the output stage rounds", most),
            Stage::Limiter => ("the limiter takes", most),
            Stage::Other => ("a clipper or filter ends the chain", 0.0),
        }
    }

    pub(super) fn report(&self, all: bool, wishes: &[Granted]) -> String {
        let (_, _, lufs) = self.mix.meter.levels(1.0);
        if lufs <= -70.0 {
            return "silent: no track makes a sound\n".into();
        }
        // (a tape hisses all the same)
        if self.notes.is_empty() && lufs < -50.0 {
            return "silent: no track plays a note\n".into();
        }
        let account = self.account();
        let seconds = self.mix.samples as f32 / RATE;
        let mut s = format!("{}:{:02}, {lufs:.1} LUFS", seconds as usize / 60, seconds as usize % 60);
        if let Some(range) = self.range() {
            let _ = write!(s, ", range {range:.0} LU");
        }
        let _ = write!(s, ", true peak {:.1} dBTP", 2.0 * db(self.mix.peak.peak));
        let (what, most) = self.stage();
        let _ = match self.mix.stage {
            Stage::Other => write!(s, ", {what}"),
            _ => write!(s, ", {what} {most:.1} dB off at most"),
        };
        let _ = writeln!(s, ", low end in mono {:+.1} dB", self.low_mono_loss());

        let wide = self.tracks.iter().map(|t| t.name.chars().count()).max().unwrap_or(0).max(5);
        self.tracks_table(&mut s, wide, &account);
        self.parts_table(&mut s, wide);

        for w in wishes {
            let _ = write!(s, "\n{}.\n", w.text);
        }
        self.findings(&mut s, &account.findings, all);
        s
    }

    fn tracks_table(&self, s: &mut String, wide: usize, account: &Account) {
        let _ = writeln!(
            s,
            "\n{:<wide$}  {:>6}  {:>6}  {:>9}  {:>8}  {:>8}  {:>7}",
            "track", "LUFS", "heard", "attacks", "mono", "most at", "in tune"
        );
        for (t, track) in self.tracks.iter().enumerate() {
            let _ = write!(s, "{:<wide$}  ", track.name);
            let Some(lufs) = self.lufs(track, track.ear.whole()) else {
                let _ = writeln!(s, "silent");
                continue;
            };
            let attacks = &account.attacks[t];
            let heard = attacks.iter().filter(|a| a.1.heard).count();
            let _ = writeln!(
                s,
                "{lufs:>6.1}  {:>4.0} %  {:>9}  {:>5.1} dB  {:>8}  {:>7}",
                100.0 * share(&account.left[t]),
                if attacks.is_empty() { "-".into() } else { format!("{heard}/{}", attacks.len()) },
                self.mono_loss(&track.ear, track.ear.whole()),
                hz(self.most_at(track)),
                account.cents[t].map_or("-".into(), |c| format!("{c:+.0} c")),
            );
        }
    }

    fn parts_table(&self, s: &mut String, wide: usize) {
        let parts = self.parts();
        let (whole, tracks) = self.by_part(&parts);
        let columns = parts.iter().map(|p| p.0.chars().count().clamp(5, 8)).collect::<Vec<_>>();
        for from in (0..parts.len()).step_by(COLUMNS) {
            let to = (from + COLUMNS).min(parts.len());
            let _ = write!(s, "\n{:<wide$}", "LUFS");
            for (part, &w) in parts[from..to].iter().zip(&columns[from..to]) {
                let _ = write!(s, "  {:>w$}", part.0.chars().take(8).collect::<String>());
            }
            s.push('\n');
            let names = self.tracks.iter().map(|t| t.name.as_str());
            for (name, row) in [("whole", &whole)].into_iter().chain(names.zip(&tracks)) {
                let _ = write!(s, "{name:<wide$}");
                for (cell, &w) in row[from..to].iter().zip(&columns[from..to]) {
                    let _ = match cell {
                        Some(lufs) => write!(s, "  {lufs:>w$.1}"),
                        None => write!(s, "  {:>w$}", "."),
                    };
                }
                s.push('\n');
            }
        }
    }

    fn findings(&self, s: &mut String, found: &[Finding], all: bool) {
        s.push('\n');
        if found.is_empty() {
            s.push_str("Nothing stands out.\n");
            return;
        }
        let first = if all { found.len() } else { FIRST.min(found.len()) };
        s.push_str("Most worth changing:\n");
        for (i, f) in found[..first].iter().enumerate() {
            let _ = writeln!(s, "{}. {}", i + 1, f.text);
            // (a MIDI file has no line to change)
            if let (Some(advice), true) = (&f.advice, self.beats) {
                let _ = writeln!(s, "   Try: {advice}");
            }
        }
        let rest = &found[first..];
        if !rest.is_empty() {
            s.push_str("Also:\n");
        }
        for f in rest.iter().take(ALSO) {
            let _ = writeln!(s, " - {}", f.text);
        }
        if rest.len() > ALSO {
            let _ = writeln!(s, " - and {} more: --all", rest.len() - ALSO);
        }
    }

    pub(super) fn json(&self, path: &str, wishes: &[Granted]) -> String {
        let account = self.account();
        let parts = self.parts();
        let (whole, tracks) = self.by_part(&parts);
        let number = |v: Option<f32>| v.filter(|v| v.is_finite()).map_or("null".into(), |v| format!("{v:.2}"));
        let row = |r: &Row| r.iter().map(|v| number(*v)).collect::<Vec<_>>().join(", ");
        let strings = |v: &[String]| v.iter().map(|t| quote(t)).collect::<Vec<_>>().join(", ");
        let list = |items: Vec<String>| match items.is_empty() {
            true => "[]".to_string(),
            false => format!("[\n    {}\n  ]", items.join(",\n    ")),
        };
        let (_, _, lufs) = self.mix.meter.levels(1.0);
        let (_, most) = self.stage();
        let mut s = format!(
            "{{\n  \"song\": {},\n  \"seconds\": {:.2},\n  \"notes\": {},\n  \"lufs\": {lufs:.2},\n  \"range\": {},\n  \
             \"true_peak\": {:.2},\n  \"stage\": \"{}\",\n  \"taken_db\": {most:.2},\n  \"low_end_mono_db\": {:.2},\n",
            quote(path),
            self.mix.samples as f32 / RATE,
            self.notes.len(),
            number(self.range()),
            2.0 * db(self.mix.peak.peak),
            match self.mix.stage {
                Stage::Tanh => "tanh",
                Stage::Limiter => "limiter",
                Stage::Other => "other",
            },
            self.low_mono_loss(),
        );
        let sections = parts.iter().zip(&whole).map(|((name, at), lufs)| {
            format!(
                "{{\"name\": {}, \"from_s\": {:.3}, \"to_s\": {:.3}, \"lufs\": {}}}",
                quote(name),
                at.start,
                at.end.min((self.mix.samples as f32 / RATE) as f64),
                number(*lufs)
            )
        });
        let _ = writeln!(s, "  \"sections\": {},", list(sections.collect()));
        let rows = self.tracks.iter().enumerate().map(|(t, track)| {
            let attacks = &account.attacks[t];
            let lost: Vec<String> =
                attacks.iter().filter(|a| !a.1.heard).map(|a| quote(&self.moment(a.0))).collect();
            format!(
                "{{\"name\": {}, \"gain\": {}, \"gain_moves\": {}, \"lufs\": {}, \"heard\": {:.3}, \"mono_db\": {:.2}, \
                 \"most_at_hz\": {:.0}, \"cents\": {}, \"attacks\": {}, \"lost_attacks\": [{}], \"silent_notes\": [{}], \
                 \"by_section\": [{}]}}",
                quote(&track.name),
                fader(track.fader),
                track.rides,
                number(self.lufs(track, track.ear.whole())),
                share(&account.left[t]),
                self.mono_loss(&track.ear, track.ear.whole()),
                self.most_at(track),
                number(account.cents[t]),
                attacks.len(),
                lost.join(", "),
                account.silent[t].iter().map(|t| quote(&self.moment(*t))).collect::<Vec<_>>().join(", "),
                row(&tracks[t]),
            )
        });
        let _ = writeln!(s, "  \"tracks\": {},", list(rows.collect()));
        let found = account.findings.iter().map(|f| {
            format!(
                "{{\"kind\": {}, \"weight\": {:.4}, \"tracks\": [{}], \"at\": {}, \"text\": {}, \"try\": {}}}",
                quote(f.kind),
                f.weight,
                strings(&f.tracks),
                f.at.as_ref().map_or("null".into(), |at| quote(self.span(at).trim_start_matches("beats "))),
                quote(&f.text),
                f.advice.as_ref().filter(|_| self.beats).map_or("null".into(), |a| quote(a)),
            )
        });
        let _ = writeln!(s, "  \"findings\": {},", list(found.collect()));
        let granted = wishes.iter().map(|w| {
            let either = w.either.iter().map(|(track, now, then)| {
                format!("{{\"track\": {}, \"gain_now\": {}, \"gain\": {}}}", quote(track), fader(*now), fader(*then))
            });
            format!(
                "{{\"now_db\": {:.2}, \"text\": {}, \"either\": [{}]}}",
                w.now,
                quote(&w.text),
                either.collect::<Vec<_>>().join(", ")
            )
        });
        let _ = writeln!(s, "  \"balance\": {}\n}}", list(granted.collect()));
        s
    }
}

/// How much of a track is heard over the whole song.
fn share(left: &[Left]) -> f32 {
    let (alone, rest) = left.iter().fold((0.0f32, 0.0f32), |(a, b), l| (a + l.alone, b + l.left));
    rest / alone.max(1e-20)
}

/// A JSON string.
fn quote(text: &str) -> String {
    let mut s = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => s.extend(['\\', c]),
            c if (c as u32) < 32 => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(quote("a \"b\"\\\n"), "\"a \\\"b\\\"\\\\\\u000a\"");
    }
}

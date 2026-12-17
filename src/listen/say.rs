// A song that was listened to, as one screen of text and as JSON.

use super::findings::{fader, Account, Advice, Finding, Granted};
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
/// What a column of the first table says about a track.
type Cell<'a> = &'a dyn Fn(usize) -> Option<String>;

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
    pub(super) fn most_at(&self, t: &Track) -> f32 {
        let in_band = |b: usize| self.bank.weight[b] * t.ear.power.iter().map(|p| p[b]).sum::<f32>();
        self.bank.centre[(0..BANDS).max_by(|&a, &b| in_band(a).total_cmp(&in_band(b))).unwrap_or(0)]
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
        let _ = write!(s, ", true peak {:.1} dBTP", tidy(2.0 * db(self.mix.peak.peak), 0.1));
        // (what the output's own tanh takes is a finding, or fine)
        if self.mix.stage == Stage::Limiter {
            let _ = write!(s, ", the limiter takes up to {:.1} dB off", self.mix.most_taken());
        }
        s.push('\n');
        // (a soloed track, or one quiet section, says nothing about the mix)
        if self.whole && lufs < VERY_QUIET {
            s.push_str("This is very quiet. If the mix happens outside this file, ");
            s.push_str("the balance below doesn't describe the finished song.\n");
        }

        let wide = self.tracks.iter().map(|t| t.name.chars().count()).max().unwrap_or(0).max(5);
        self.tracks_table(&mut s, wide, &account);
        self.parts_table(&mut s, wide);
        if self.tracks.len() > 1 {
            let _ = writeln!(s, "\n{}", self.beside().join("\n"));
        }

        for w in wishes {
            let _ = write!(s, "\n{}.\n", w.text);
        }
        self.findings(&mut s, &account.findings, all);
        s
    }

    fn tracks_table(&self, s: &mut String, wide: usize, account: &Account) {
        let lufs: Vec<Option<f32>> = self.tracks.iter().map(|t| self.lufs(t, t.ear.whole())).collect();
        let attacks = |t: usize| {
            let all = &account.attacks[t];
            let heard = all.iter().filter(|a| a.1.heard).count();
            (!all.is_empty()).then(|| format!("{heard} of {}", all.len()))
        };
        let columns: [(&str, Cell); 4] = [
            ("heard", &|t| Some(format!("{:.0} %", 100.0 * share(&account.left[t])))),
            ("attacks heard", &attacks),
            ("most at", &|t| Some(band(self.most_at(&self.tracks[t]), 1.0))),
            ("in tune", &|t| account.cents[t].map(|c| format!("{:+.0} c", tidy(c, 1.0)))),
        ];
        let level = |lufs: &Option<f32>| lufs.map_or("silent".into(), |l| format!("{l:.1}"));
        let mut lines = vec![format!("{:<wide$}  {:>6}", "track", "LUFS")];
        lines.extend(self.tracks.iter().zip(&lufs).map(|(t, l)| format!("{:<wide$}  {:>6}", t.name, level(l))));
        for (head, cell) in columns {
            let cells: Vec<Option<String>> = (0..lufs.len()).map(|t| lufs[t].and_then(|_| cell(t))).collect();
            // (a column in which no track has anything to tell is not printed)
            let Some(most) = cells.iter().flatten().map(|c| c.chars().count()).max() else { continue };
            let w = most.max(head.len());
            let _ = write!(lines[0], "  {head:>w$}");
            for (line, cell) in lines[1..].iter_mut().zip(&cells) {
                let _ = write!(line, "  {:>w$}", cell.as_deref().unwrap_or("-"));
            }
        }
        let _ = writeln!(s, "\n{}", lines.join("\n"));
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
        // (what weighs nothing is a question)
        let weighs = found.iter().filter(|f| f.weight > 0.0).count();
        let first = if all { weighs } else { FIRST.min(weighs) };
        s.push_str(if first == 0 { "\nNothing stands out.\n" } else { "\nMost worth changing:\n" });
        for (i, f) in found[..first].iter().enumerate() {
            let _ = writeln!(s, "{}. {}", i + 1, f.text);
            // (a MIDI file has no line to change)
            let _ = match f.advice.as_ref().filter(|_| self.beats) {
                Some(Advice::Try(line)) => writeln!(s, "   Try: {line}"),
                Some(Advice::Tried(what)) => writeln!(s, "   {what}"),
                None => Ok(()),
            };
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
        let most = self.mix.most_taken();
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
            let (line, tried) = match f.advice.as_ref().filter(|_| self.beats) {
                Some(Advice::Try(line)) => (quote(line), "null".into()),
                Some(Advice::Tried(what)) => ("null".into(), quote(what)),
                None => ("null".into(), "null".into()),
            };
            format!(
                "{{\"kind\": {}, \"weight\": {:.4}, \"tracks\": [{}], \"at\": {}, \"text\": {}, \"try\": {line}, \
                 \"tried\": {tried}}}",
                quote(f.kind),
                f.weight,
                strings(&f.tracks),
                f.at.as_ref().map_or("null".into(), |at| quote(self.span(at).trim_start_matches("beats "))),
                quote(&f.text),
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

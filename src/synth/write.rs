// A synth block's text with its knobs where a hand has put them. Only the
// numbers of knobs that were turned change, in the unit they are written in:
// comments, spaces and the order of the lines stay as somebody wrote them.

use crate::gen::number;

/// `text` with the knobs of its first block at `values`, which are in the order
/// of `Synth::knobs`.
pub(crate) fn turned(text: &str, knobs: &[super::Knob], values: &[f32]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut blocks, mut written) = (0, vec![false; knobs.len()]);
    for line in text.split_inclusive('\n') {
        blocks += super::is_block(line) as usize;
        let place = if blocks == 1 { number_in(line) } else { None };
        let knob = place.as_ref().and_then(|(name, _)| knobs.iter().position(|k| k.name == *name));
        match (place, knob) {
            (Some((_, at)), Some(i)) if !written[i] => {
                written[i] = true;
                out.push_str(&line[..at.start]);
                out.push_str(&like(&line[at.clone()], values[i]));
                out.push_str(&line[at.end..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The name in front of `=`, and where the number behind it is.
fn number_in(line: &str) -> Option<(&str, std::ops::Range<usize>)> {
    let said = crate::song::strip_comment(line);
    let equals = said.find('=')?;
    let after = &said[equals + 1..];
    let start = equals + 1 + (after.len() - after.trim_start().len());
    let mut what = after.trim();
    if let Some((value, range)) = what.rsplit_once(char::is_whitespace) {
        if range.contains("..") {
            what = value.trim_end();
        }
    }
    number(what)?;
    Some((said[..equals].trim(), start..start + what.len()))
}

/// `value` in the way `old` is written: `800hz` becomes `950hz`, `20ms` `35ms`.
fn like(old: &str, value: f32) -> String {
    let reads = |text: &str| number(text).map(|(v, power)| (v as f32, power));
    let Some((was, power)) = reads(old) else { return old.to_string() };
    if was == value {
        return old.to_string();
    }
    let unit = &old[old.rfind(|c: char| c.is_ascii_digit() || c == '.').map_or(0, |i| i + 1)..];
    let one = number(&format!("1{unit}")).map_or(1.0, |(v, _)| v);
    let plain = ["", "s", "hz"][match power {
        0 => 0,
        1 => 1,
        _ => 2,
    }];
    let ways = [
        digits(value as f64 / one) + unit,
        digits(20.0 * (value as f64).abs().max(1e-12).log10()) + unit,
        digits(value as f64) + plain,
    ];
    let close = |text: &&String| {
        reads(text).is_some_and(|(v, p)| p == power && (v - value).abs() <= 2e-4 * value.abs() + 1e-9)
    };
    ways.iter().find(close).unwrap_or(&ways[2]).clone()
}

/// Five digits that count, and no more of them than it takes.
fn digits(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let whole = x.abs().log10().floor() as i32 + 1;
    let text = format!("{x:.*}", (5 - whole).clamp(0, 12) as usize);
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{is_block, Blocks};

    fn knobs(text: &str) -> Vec<crate::synth::Knob> {
        Blocks::read(text, &[]).unwrap().first().unwrap().knobs.clone()
    }

    #[test]
    fn only_the_numbers_that_were_turned_change() {
        let text = "# A sound.\nsynth it   # its name\n  cut  = 800hz 100..5000   # how bright\n\n  wait = 20ms\n  \
                    loud = -6db\n  low = -3 -8..8\n  n = 4\n  body(x) = x*cut/cut\n  out = body(saw(pitch*n/n)) | \
                    lowpass(cut + 1hz/wait*0.001s + low*1hz) | drive(1 + loud)\n";
        let k = knobs(text);
        let mut at: Vec<f32> = k.iter().map(|k| k.value).collect();
        assert_eq!(turned(text, &k, &at), text, "letter for letter");
        for (name, v) in [("cut", 950.0), ("wait", 0.0355), ("loud", 0.25), ("low", 2.5)] {
            at[k.iter().position(|k| k.name == name).unwrap()] = v;
        }
        let to = turned(text, &k, &at);
        let wanted = text.replace("800hz", "950hz").replace("20ms", "35.5ms").replace("-3 -8..8", "2.5 -8..8");
        assert_eq!(to.replace("-12.041db", "-6db"), wanted);
        for (k, v) in knobs(&to).iter().zip(&at) {
            assert!((k.value - v).abs() <= 2e-4 * v.abs(), "{}: {} for {v}", k.name, k.value);
        }
    }

    /// Whatever block there is: written as it is, it stays the same text, and
    /// turned to either end it reads as that.
    #[test]
    fn every_built_in_block_can_be_written() {
        for (name, text) in crate::patch::BUILT_IN.iter().filter(|(_, text)| is_block(text)) {
            let k = knobs(text);
            assert_eq!(turned(text, &k, &k.iter().map(|k| k.value).collect::<Vec<_>>()), **text, "{name}");
            for upper in [false, true] {
                let to: Vec<f32> = k.iter().map(|k| if upper { k.way().1 } else { k.way().0 }).collect();
                for (is, v) in knobs(&turned(text, &k, &to)).iter().zip(&to) {
                    assert!((is.value - v).abs() <= 2e-4 * v.abs() + 1e-9, "{name}: {} {} for {v}", is.name, is.value);
                }
            }
        }
    }
}

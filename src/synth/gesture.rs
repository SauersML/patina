//! A hit's local knob movement. Resolve names, units and bounds at score load;
//! the player only looks up numeric curves, in the clock of the individual voice.
use super::Synth;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug)]
struct Shape {
    // Cumulative times in seconds or fractions of the held length.
    points: Vec<(f64, f32)>,
    relative_time: bool,
    additive: bool,
    power: i8,
}

impl Shape {
    fn read(values: &str, additive: bool) -> Result<Self, String> {
        let mut points = Vec::new();
        let mut relative_time = false;
        let mut power = 0;
        let mut at = 0.0;
        for token in values.split_whitespace() {
            let value = if points.is_empty() {
                token
            } else {
                let (value, duration) = token.split_once(':').ok_or_else(|| {
                    format!("'{token}' needs a duration, e.g. .8:35ms or .8:50%")
                })?;
                let frac = duration.ends_with('%');
                if points.len() > 1 && frac != relative_time {
                    return Err("use seconds or percentages throughout one knob's curve".into());
                }
                relative_time = frac;
                let (digits, scale) = if let Some(num) = duration.strip_suffix('%') {
                    (num, 0.01)
                } else if let Some(num) = duration.strip_suffix("ms") {
                    (num, 0.001)
                } else if let Some(num) = duration.strip_suffix('s') {
                    (num, 1.0)
                } else {
                    return Err(format!("gesture duration '{duration}' needs ms, s or %"));
                };
                let dt = digits.parse::<f64>().unwrap_or(0.0) * scale;
                if !(dt > 0.0 && at + dt > at && at + dt <= 3600.0) {
                    return Err(format!("bad gesture duration '{duration}'"));
                }
                at += dt;
                value
            };
            let Some((v, unit)) = crate::gen::number(value) else {
                return Err(format!("'{value}' is not a knob value"));
            };
            if !(v as f32).is_finite() || (power != 0 && unit != 0 && power != unit) {
                return Err(format!("invalid or inconsistent gesture value '{value}'"));
            }
            if unit != 0 {
                power = unit;
            }
            points.push((at, v as f32));
            if points.len() > 64 {
                return Err("at most 64 points per gesture knob".into());
            }
        }
        if points.is_empty() {
            return Err("a gesture knob needs a starting value".into());
        }
        Ok(Self { points, relative_time, additive, power })
    }

    fn value(&self, t: f64) -> f32 {
        let i = self.points.partition_point(|&(at, _)| at <= t);
        if i == 0 || i == self.points.len() {
            return self.points[i.saturating_sub(1)].1;
        }
        let (from, a) = self.points[i - 1];
        let (to, b) = self.points[i];
        a + (b - a) * ((t - from) / (to - from)) as f32
    }
}

#[derive(Debug)]
struct Motion {
    index: u8,
    shape: Arc<Shape>,
    lo: f32,
    hi: f32,
    speed: f64,
    strength: f32,
}

/// Compiled per-hit settings. Shared by the chord, evaluated separately by
/// each voice. Never writes to the track's lane or another voice's knobs.
#[derive(Debug, Default)]
pub struct Gesture(Vec<Motion>);

impl Gesture {
    pub(super) fn apply(&self, t: f64, length: f64, knobs: &mut [f32]) {
        for m in &self.0 {
            let Some(base) = knobs.get_mut(m.index as usize) else { continue };
            let clock = if m.shape.relative_time { t / length.max(1e-9) } else { t };
            let value = m.shape.value(clock * m.speed);
            let from = if m.shape.additive { 0.0 } else { *base };
            *base = (*base + (value - from) * m.strength).clamp(m.lo, m.hi);
        }
    }

    fn bind(&mut self, synth: &Synth, name: &str, shape: Arc<Shape>, speed: f64, strength: f32) -> Result<(), String> {
        let index = synth.knob(name).ok_or_else(|| format!("unknown gesture knob '{name}': {}", synth.knob_names()))?;
        if self.0.iter().any(|m| m.index == index) {
            return Err(format!("gesture sets '{name}' twice on one note"));
        }
        let knob = &synth.knobs[index as usize];
        if shape.power != 0 && shape.power != knob.power {
            return Err(format!("wrong units for gesture knob '{name}'"));
        }
        if !shape.additive && shape.points.iter().any(|&(_, v)| v < knob.lo || v > knob.hi) {
            return Err(format!("gesture knob '{name}' needs {}..{}", knob.lo, knob.hi));
        }
        self.0.push(Motion { index, shape, lo: knob.lo, hi: knob.hi, speed, strength });
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn fixed(index: u8, value: f32) -> Self {
        let shape = Arc::new(Shape::read(&value.to_string(), false).unwrap());
        Self(vec![Motion { index, shape, lo: -1e6, hi: 1e6, speed: 1.0, strength: 1.0 }])
    }
}

/// Names are bound on use: the same gesture may play different synths.
#[derive(Default)]
pub(crate) struct Gestures(HashMap<String, Vec<(String, Arc<Shape>)>>);

fn identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Gestures {
    pub(crate) fn define(&mut self, name: &str) -> Result<(), String> {
        if !identifier(name) {
            return Err("expected `gesture NAME` with a single identifier".into());
        }
        if self.0.insert(name.to_owned(), Vec::new()).is_some() {
            return Err(format!("gesture '{name}' defined twice"));
        }
        Ok(())
    }

    pub(crate) fn row(&mut self, name: &str, line: &str) -> Result<(), String> {
        let (knob, values) = line.split_once(char::is_whitespace).ok_or("expected `knob .9 .1:35ms` in gesture")?;
        let additive = knob.ends_with('+');
        let knob = knob.strip_suffix('+').unwrap_or(knob);
        let rows = self.0.get_mut(name).unwrap();
        if !identifier(knob) || rows.iter().any(|(k, _)| k == knob) {
            return Err(format!("gesture '{name}': invalid or repeated knob '{knob}'"));
        }
        if rows.len() >= super::MOST_KNOBS {
            return Err(format!("too many knobs in gesture '{name}'"));
        }
        rows.push((knob.to_owned(), Arc::new(Shape::read(values, additive)?)));
        Ok(())
    }

    pub(crate) fn compile(&self, synth: &Synth, spec: &str) -> Result<Arc<Gesture>, String> {
        let mut g = Gesture::default();
        for item in spec.split(',').map(str::trim) {
            if let Some((knob, value)) = item.split_once('=') {
                let knob = knob.trim();
                let shape = Shape::read(value, knob.ends_with('+'))?;
                g.bind(synth, knob.strip_suffix('+').unwrap_or(knob), Arc::new(shape), 1.0, 1.0)?;
            } else {
                let (item, strength) = item.split_once('@').unwrap_or((item, "1"));
                let (name, duration) = item.split_once('*').unwrap_or((item, "1"));
                let duration = duration.parse::<f64>().unwrap_or(0.0);
                let strength = strength.parse::<f32>().unwrap_or(-1.0);
                if !(0.001..=1000.0).contains(&duration) || !(0.0..=1.0).contains(&strength) {
                    return Err("expected gesture NAME[*duration][@strength], e.g. crack*2@.7".into());
                }
                let Some(rows) = self.0.get(name) else { return Err(format!("unknown gesture '{name}'")) };
                if rows.is_empty() {
                    return Err(format!("gesture '{name}' has no knobs"));
                }
                for (knob, shape) in rows {
                    g.bind(synth, knob, shape.clone(), 1.0 / duration, strength)?;
                }
            }
        }
        Ok(Arc::new(g))
    }
}

#[cfg(test)]
mod tests {
    use crate::song::{parse_song_text, EventKind};

    const START: &str = "bpm 120\ngate 1\nsynth toy\npalm = 0.2 0..1\nbuzz = 0.5 0..1\nout = sine(pitch)*palm + sine(2*pitch)*buzz\n";

    #[test]
    fn gesture_timing_and_addition_follow_the_voice() {
        let song = parse_song_text(&format!("{START}\
            gesture crack\npalm .9 .1:40ms\nbuzz+ 0 .6:50% -.3:50%\n\
            phrase pair\nD3:.25@.96{{crack*2@.5}} D3:.25{{palm=.1,buzz=.8}}\n\
            track hand synth=toy swing=.6\npair*2 C3\n")).unwrap();
        let lengths: Vec<_> = song.events.iter().filter_map(|event| match &event.kind {
            EventKind::Length { seconds, gesture, .. } => Some((*seconds, gesture)),
            _ => None,
        }).collect();
        assert_eq!(lengths.len(), 3);
        let (length, g) = lengths[0];
        assert!((length - 0.25).abs() < 1e-8);
        let mut knobs = [0.3, 0.5];
        g.as_ref().unwrap().apply(0.04, length, &mut knobs);
        assert!((knobs[0] - 0.4).abs() < 1e-5);
        assert!((knobs[1] - 0.548).abs() < 1e-5);
        let mut knobs = [0.7, 0.94];
        g.as_ref().unwrap().apply(length, length, &mut knobs);
        assert!((knobs[0] - 0.4).abs() < 1e-5);
        assert_eq!(knobs[1], 1.0);
        lengths[1].1.as_ref().unwrap().apply(10.0, length, &mut knobs);
        assert!((knobs[0] - 0.1).abs() < 1e-5 && (knobs[1] - 0.8).abs() < 1e-5);
        assert!(lengths[2].1.is_none());
    }

    #[test]
    fn gesture_errors_are_not_silent() {
        for body in [
            "track h synth=toy\nC4{missing}", "track h synth=toy\nC4{gain=.1}",
            "track h synth=toy\nC4{palm=.2,palm=.1}", "track h synth=toy\nC4{palm=2}",
            "track h synth=toy\nC4{palm=20ms}", "track h synth=toy\nR{palm=.2}",
            "gesture a\npalm 0 1:0ms", "gesture a\npalm 0 1:50% 0:2s",
            "gesture a\npalm 0\ngesture a\npalm 1", "track h\nC4{palm=.1}",
        ] {
            assert!(parse_song_text(&format!("{START}{body}\n")).is_err(), "{body}");
        }
    }
}

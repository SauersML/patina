// src/guitar/check.rs
//
// Objective checks an agent can run on the guitar (`patina guitar-check`,
// or headless `cargo run --release --no-default-features --example
// guitar_check -- ...`):
//
//   body [steel|nylon]          the body model's bridge admittance peaks and
//                               level against published measurements
//   note S F [steel|nylon] [vel] one pluck, rendered dry: partial frequencies,
//                               the fitted inharmonicity B against the
//                               string's own and the measured B, each
//                               partial's T60, the pitch glide of a hard pluck
//   wav FILE NOTE [t0]          the same analysis on any recording (a render
//                               or a real guitar), for an A/B
//   song FILE                   render a song and check every guitar note
//                               it plays: pitch (cents), B, T60 of partial 1
//
// Everything is measured from the audio, the way it would be measured on a
// real instrument: heterodyned Hann-windowed DFTs refined by phase advance.

use super::presets::Preset;
use super::{GtrEvent, GuitarInstrument, GuitarSpec, STRINGS};
use std::f64::consts::PI;
use std::fmt::Write as _;

const SR: f64 = 48000.0;

/// Published low body modes (Hz) the model is held to.
/// Steel: Martin D-28 freely supported (Fletcher & Rossing 1998, sec. 9.7):
/// A0 102, T(1,1)2 193, T(1,1)3 204. Nylon: a classical guitar's
/// (Woodhouse 2004b, Acta Acustica 90: 91, 205, 225 Hz; Christensen &
/// Vistisen 1980 measured 100 and 214 on theirs).
pub fn published_modes(p: Preset) -> &'static [(&'static str, f64)] {
    match p {
        Preset::Steel => &[("A0 / T(1,1)1", 102.0), ("T(1,1)2", 193.0), ("T(1,1)3", 204.0)],
        Preset::Nylon => &[("A0 / T(1,1)1", 91.0), ("T(1,1)2", 205.0), ("T(1,1)3", 225.0)],
    }
}

/// Measured inharmonicity of the strings (Woodhouse et al. 2012, Acta
/// Acustica 98, Table I; strings 1..6): new Martin 80/20 bronze and
/// D'Addario Pro Arte hard-tension nylon.
pub fn published_b(p: Preset) -> [f64; STRINGS] {
    match p {
        Preset::Steel => [21e-6, 58e-6, 30e-6, 32e-6, 45e-6, 106e-6],
        Preset::Nylon => [43e-6, 70e-6, 124e-6, 17e-6, 13e-6, 19e-6],
    }
}

/// (phase, magnitude) of the component at `hz` in a Hann window of `win`
/// samples starting at `start`.
fn heterodyne(x: &[f32], sr: f64, hz: f64, start: usize, win: usize) -> (f64, f64) {
    let (mut re, mut im) = (0.0, 0.0);
    let w0 = 2.0 * PI * hz / sr;
    for i in 0..win {
        let n = start + i;
        if n >= x.len() {
            break;
        }
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / win as f64).cos();
        let ph = -w0 * n as f64;
        re += x[n] as f64 * w * ph.cos();
        im += x[n] as f64 * w * ph.sin();
    }
    (im.atan2(re), (re * re + im * im).sqrt() * 2.0 / (0.5 * win as f64))
}

/// The partial near `guess` (within `tol` of it) between t0 and t1 s:
/// (frequency, amplitude at t0), or None if it is lost in the floor.
pub fn partial(x: &[f32], sr: f64, guess: f64, tol: f64, t0: f64, t1: f64) -> Option<(f64, f64)> {
    let span = (10.0 / guess).max(0.08);
    let win = (sr * span) as usize;
    let s0 = (t0 * sr) as usize;
    if s0 + win >= x.len() {
        return None;
    }
    let mut best = (guess, 0.0);
    let steps = 160;
    for k in 0..=steps {
        let hz = guess * (1.0 - tol + 2.0 * tol * k as f64 / steps as f64);
        let m = heterodyne(x, sr, hz, s0, win).1;
        if m > best.1 {
            best = (hz, m);
        }
    }
    let refine = |hz: f64, ta: f64, tb: f64| -> f64 {
        let a = heterodyne(x, sr, hz, (ta * sr) as usize, win).0;
        let b = heterodyne(x, sr, hz, (tb * sr) as usize, win).0;
        let mut d = b - a;
        d -= (d / (2.0 * PI)).round() * 2.0 * PI;
        hz + d / (2.0 * PI * (tb - ta))
    };
    // the phase advance over h seconds reads the frequency modulo 1/h Hz:
    // lengthen h step by step, each estimate well inside the next one's
    // ambiguity (one jump from half a window to t1 wrapped by whole
    // multiples of 1/(t1 - t0) and read a coupled doublet many cents off)
    let t1 = t1.min((x.len() - win) as f64 / sr);
    let mut h = span * 0.5;
    let mut f = refine(best.0, t0, t0 + h);
    while t0 + h < t1 {
        h = (2.0 * h).min(t1 - t0);
        f = refine(f, t0, t0 + h);
    }
    Some((f, best.1))
}

/// Least squares on (f_k/k)^2 = f0^2 (1 + B k^2): (f0, B).
pub fn fit_b(parts: &[(f64, f64)]) -> (f64, f64) {
    let pts: Vec<(f64, f64)> = parts.iter().map(|&(k, f)| (k * k, (f / k) * (f / k))).collect();
    let n = pts.len() as f64;
    let (sx, sy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let (mx, my) = (sx / n, sy / n);
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for p in &pts {
        sxy += (p.0 - mx) * (p.1 - my);
        sxx += (p.0 - mx) * (p.0 - mx);
    }
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    let f0sq = my - slope * mx;
    (f0sq.max(0.0).sqrt(), slope / f0sq)
}

/// T60 of the component at `hz`: a line through its level (dB) in 50 ms
/// steps from t0 while it stays 10 dB over the floor, up to t1.
pub fn t60(x: &[f32], sr: f64, hz: f64, t0: f64, t1: f64) -> Option<f64> {
    let win = ((sr * (6.0 / hz).max(0.05)) as usize).max(256);
    let mut pts = Vec::new();
    let mut t = t0;
    let first = heterodyne(x, sr, hz, (t0 * sr) as usize, win).1;
    if first <= 0.0 {
        return None;
    }
    while t < t1 && ((t * sr) as usize + win) < x.len() {
        let m = heterodyne(x, sr, hz, (t * sr) as usize, win).1;
        let db = 20.0 * (m / first).max(1e-12).log10();
        if db < -45.0 {
            break;
        }
        pts.push((t, db));
        t += 0.05;
    }
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for p in &pts {
        sxy += (p.0 - mx) * (p.1 - my);
        sxx += (p.0 - mx) * (p.0 - mx);
    }
    let slope = sxy / sxx;
    (slope < 0.0).then(|| -60.0 / slope)
}

/// `E2`, `F#3`, `Bb1`: the MIDI note number (C4 = 60).
pub fn note_number(s: &str) -> Option<f64> {
    let mut c = s.chars();
    let base = match c.next()?.to_ascii_uppercase() {
        'C' => 0, 'D' => 2, 'E' => 4, 'F' => 5, 'G' => 7, 'A' => 9, 'B' => 11,
        _ => return None,
    };
    let rest: String = c.collect();
    let (acc, oct) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let o: i32 = oct.parse().ok()?;
    Some((12 * (o + 1) + base + acc) as f64)
}

fn midi_hz(m: f64) -> f64 {
    440.0 * ((m - 69.0) / 12.0).exp2()
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// The note analysis shared by `note` and `wav`: up to 16 partials of a
/// note whose first partial is near `f1`, starting `t0` s in.
pub fn analyse(x: &[f32], sr: f64, f1: f64, t0: f64, b_ref: Option<(f64, f64)>) -> String {
    let mut out = String::new();
    let dur = x.len() as f64 / sr;
    let Some((f_ph, a1)) = partial(x, sr, f1, 0.03, t0, (t0 + 0.6).min(dur - 0.1)) else {
        return "no partial found near the note\n".into();
    };
    // the pitch that rings: the strongest spectral peak from 0.5 s on (a
    // string near a strong body mode starts as two coupled modes that
    // beat, which no single phase track reads; they are listed below)
    let xd: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    let late = (dur - t0 - 0.6).min(3.0);
    let f = if late > 0.5 {
        match strongest(&xd, sr, f1, 0.03, t0 + 0.5, t0 + 0.5 + late) {
            Some(f) => f,
            None => return "no ringing peak near the note from 0.5 s on\n".into(),
        }
    } else {
        f_ph
    };
    let _ = writeln!(out, "first partial {:.3} Hz ({:+.2} cents from {:.3})", f, cents(f, f1), f1);
    let mut parts = vec![(1.0, f)];
    let _ = writeln!(out, "  k     Hz        k*f1 cents  level dB   T60 s");
    for k in 1..=16 {
        let kf = k as f64;
        // a stiff string's partial sits above k f1: follow the fitted B so far
        let (f0, b) = if parts.len() >= 3 { fit_b(&parts) } else { (f, 0.0) };
        let guess = f0 * kf * (1.0 + b.max(0.0) * kf * kf).sqrt();
        if guess > 0.45 * sr || guess > 12000.0 {
            break;
        }
        let Some((fk, ak)) = (if k == 1 {
            Some((f, a1))
        } else {
            partial(x, sr, guess, 0.012, t0, (t0 + 0.5).min(dur - 0.1))
        }) else {
            break;
        };
        let level = 20.0 * (ak / a1).max(1e-9).log10();
        if level < -70.0 {
            continue;
        }
        if k > 1 {
            parts.push((kf, fk));
        }
        let tt = t60(x, sr, fk, t0 + 0.05, dur - 0.1);
        let _ = writeln!(
            out,
            "{:>3} {:>9.2} {:>+12.1} {:>9.1} {:>8}",
            k,
            fk,
            cents(fk, kf * f),
            level,
            tt.map_or("-".into(), |v| format!("{v:.2}"))
        );
    }
    if parts.len() >= 4 {
        let (f0, b) = fit_b(&parts);
        let _ = writeln!(out, "fitted inharmonicity B = {:.2e} (f0 {:.3} Hz, {} partials)", b, f0, parts.len());
        if let Some((model, measured)) = b_ref {
            let _ = writeln!(
                out,
                "  string's own B {:.2e}; measured on a real string (Woodhouse 2012) {:.2e}",
                model, measured
            );
        }
    }
    // the first partial's spectrum: a string tuned near a strong body mode
    // splits into two coupled modes (decaying fast), its in-plane
    // polarisation rings on at the string's own pitch
    for (ta, span) in [(t0, 0.5), (t0 + 0.5, 3.0)] {
        if ta + span > dur {
            break;
        }
        let row: Vec<String> = peaks(&xd, sr, ta, span, 0.88 * f1, 1.12 * f1, 0.05)
            .iter()
            .filter(|p| p.1 > -25.0)
            .map(|(h, d)| format!("{h:.2} Hz {:+.1} c {d:.0} dB", cents(*h, f1)))
            .collect();
        let _ = writeln!(out, "first partial's peaks {ta:.2}-{:.2} s: {}", ta + span, row.join(" | "));
    }
    // the other open strings ringing in sympathy (their fundamentals not
    // on one of this note's partials), against this note's partials 1, 5,
    // 6 and 7, all over the same 0.15-0.9 s
    if t0 + 0.9 <= dur {
        let lv = |hz: f64| level_db(&xd, sr, hz, t0 + 0.15, 0.75);
        let l1 = lv(f);
        let own: Vec<String> = [5.0, 6.0, 7.0].iter().map(|k| format!("{k}: {:+.1}", lv(k * f) - l1)).collect();
        let open = [82.41, 110.0, 146.83, 196.0, 246.94];
        let sym: Vec<String> = open
            .iter()
            .filter(|&&o| (1..=16).all(|k| (cents(o, k as f64 * f)).abs() > 40.0))
            .map(|&o| format!("{o:.0} Hz {:+.1}", lv(o) - l1))
            .collect();
        let _ = writeln!(
            out,
            "0.15-0.9 s, dB re partial 1: partials {} | open strings' fundamentals {}",
            own.join(" "),
            sym.join(" ")
        );
    }
    // pitch glide: tension modulation makes a hard pluck start sharp
    if let (Some((fa, _)), Some((fb, _))) = (
        partial(x, sr, f, 0.01, t0 + 0.01, t0 + 0.06),
        partial(x, sr, f, 0.01, (t0 + 1.5).min(dur - 0.3), (t0 + 1.7).min(dur - 0.2)),
    ) {
        let _ = writeln!(out, "pitch glide (first 50 ms vs 1.5 s later): {:+.2} cents", cents(fa, fb));
    }
    out
}

/// One string plucked on a dry instrument (the body's sound, no room).
/// `others_open`: the other strings open and free to ring in sympathy;
/// else they lie damped under the hand, as in a measurement.
pub fn render_note(preset: Preset, string: usize, fret: f32, vel: f32, seconds: f64, others_open: bool) -> Vec<f32> {
    let spec = GuitarSpec { preset, tuning: standard(), capo: 0 };
    let mut g = GuitarInstrument::new(&spec, SR as f32);
    assert!((1..=STRINGS).contains(&string), "render_note: string {string}, not 1-{STRINGS}");
    let s = (string - 1) as u8;
    g.event(&GtrEvent::Fret { s, fret, how: super::FretMove::Place });
    for o in 0..STRINGS as u8 {
        if o != s {
            let f = if others_open { 0.0 } else { -1.0 };
            g.event(&GtrEvent::Fret { s: o, fret: f, how: super::FretMove::Place });
        }
    }
    g.event(&GtrEvent::Pluck { s, vel, up: false, dead: false, harm: None, palm: false });
    (0..(seconds * SR) as usize).map(|_| g.render().0).collect()
}

/// Standard tuning, MIDI, string 1 first.
pub fn standard() -> [f32; STRINGS] {
    [64.0, 59.0, 55.0, 50.0, 45.0, 40.0]
}

/// Read a WAV (16/24-bit PCM or 32-bit float), mixed to mono: (samples, rate).
pub fn read_wav(path: &str) -> Result<(Vec<f32>, f64), String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!("{path}: not a WAV file"));
    }
    let (mut fmt, mut ch, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut i = 12;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " {
            fmt = u16::from_le_bytes([body[0], body[1]]);
            ch = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits = u16::from_le_bytes([body[14], body[15]]);
            if fmt == 0xFFFE && body.len() >= 26 {
                fmt = u16::from_le_bytes([body[24], body[25]]);
            }
        } else if id == b"data" {
            let ch = ch.max(1) as usize;
            let bps = (bits / 8) as usize;
            let frames = body.len() / (bps * ch);
            let mut x = Vec::with_capacity(frames);
            for f in 0..frames {
                let mut acc = 0.0f32;
                for c in 0..ch {
                    let o = (f * ch + c) * bps;
                    let v = match (fmt, bits) {
                        (3, 32) => f32::from_le_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]),
                        (1, 16) => i16::from_le_bytes([body[o], body[o + 1]]) as f32 / 32768.0,
                        (1, 24) => {
                            (i32::from_le_bytes([0, body[o], body[o + 1], body[o + 2]]) >> 8) as f32
                                / 8388608.0
                        }
                        _ => return Err(format!("{path}: unsupported WAV format {fmt}/{bits} bit")),
                    };
                    acc += v;
                }
                x.push(acc / ch as f32);
            }
            return Ok((x, rate as f64));
        }
        i += 8 + len + (len & 1);
    }
    Err(format!("{path}: no data chunk"))
}

fn parse_preset(a: Option<&String>) -> Result<Preset, String> {
    match a {
        None => Ok(Preset::Steel),
        Some(s) => Preset::from_name(s).ok_or_else(|| format!("unknown guitar '{s}' ({})", Preset::NAMES)),
    }
}

/// The body check: admittance peaks and level against the published ones.
pub fn check_body(preset: Preset) -> String {
    let body = super::body::GuitarBody::new(preset, SR);
    let mut out = String::new();
    let _ = writeln!(out, "bridge admittance (vertical, driving point, middle strings), {:?}", preset);
    let mag = |hz: f64| {
        let (a, b) = body.admittance(hz, 2);
        let (c, d) = body.admittance(hz, 3);
        (0.5 * ((a + c) * (a + c) + (b + d) * (b + d)).sqrt()).max(1e-12)
    };
    // peaks between 60 and 300 Hz on a 0.25 Hz grid
    let grid: Vec<f64> = (0..960).map(|i| 60.0 + 0.25 * i as f64).collect();
    let ys: Vec<f64> = grid.iter().map(|&f| mag(f)).collect();
    let mut peaks = Vec::new();
    for i in 1..ys.len() - 1 {
        if ys[i] > ys[i - 1] && ys[i] >= ys[i + 1] {
            peaks.push((grid[i], ys[i]));
        }
    }
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let _ = writeln!(out, "  published mode        published Hz   model Hz   error");
    for &(name, hz) in published_modes(preset) {
        let near = peaks
            .iter()
            .filter(|p| (p.0 / hz - 1.0).abs() < 0.12)
            .min_by(|a, b| (a.0 - hz).abs().partial_cmp(&(b.0 - hz).abs()).unwrap());
        match near {
            Some(p) => {
                let _ = writeln!(out, "  {:<20} {:>10.0} {:>10.1} {:>+7.1}%", name, hz, p.0, 100.0 * (p.0 / hz - 1.0));
            }
            None => {
                let _ = writeln!(out, "  {:<20} {:>10.0}   no peak within 12%", name, hz);
            }
        }
    }
    if let Some(top) = peaks.first() {
        let _ = writeln!(
            out,
            "  strongest low peak {:.1} dB re 1 m/s/N at {:.0} Hz (measured: steel-string -19.3 at 219 Hz, Hess 2013; classical about -17 at 205 Hz, Woodhouse 2004b Fig. 8)",
            20.0 * top.1.log10(),
            top.0
        );
    }
    let band = |a: f64, b: f64| {
        let n = 400;
        let s: f64 = (0..n).map(|i| mag(a * (b / a).powf(i as f64 / n as f64))).map(|y| y * y).sum();
        10.0 * (s / n as f64).log10()
    };
    let _ = writeln!(
        out,
        "  mean level 1-4 kHz {:.1} dB re 1 m/s/N (published, Woodhouse et al. 2012 Fig. 2: about -40 to -50)",
        band(1000.0, 4000.0)
    );
    let _ = writeln!(out, "  mean level 400-500 Hz {:.1} dB (the published dip)", band(400.0, 500.0));
    // the low range point by point against the measured curves: Hess
    // 2013's steel-string model (Table 1) and Woodhouse 2004b Fig. 8
    let pts: Vec<String> = [100.0, 116.0, 130.0, 147.0, 165.0, 196.0, 220.0, 247.0]
        .iter()
        .map(|&f| format!("{f:.0} {:.1}", 20.0 * mag(f).log10()))
        .collect();
    let _ = writeln!(out, "  |Y| dB re 1 m/s/N: {}", pts.join(" | "));
    let _ = writeln!(
        out,
        "  (Hess 2013 steel-string model: 100 -38.1 | 116 -29.0 | 147 -42.3 | 196 -28.1 | 219 -19.3; classical, Woodhouse 2004b Fig. 8, read off: about -50 near 110 Hz, -35 at 150 Hz, peak about -17 at 205 Hz)"
    );
    // the in-plane (horizontal) driving point beside the vertical
    let horiz = |hz: f64| {
        let w = 2.0 * PI * hz;
        let (mut re, mut im) = (0.0, 0.0);
        for m in body.modes() {
            let wj = 2.0 * PI * m.hz;
            let (dr, di) = (wj * wj - w * w, w * wj / m.q);
            let d = m.mass * (dr * dr + di * di);
            let k = 0.5 * (m.psi[2] * m.psi[2] + m.psi[3] * m.psi[3]);
            re += w * di / d * k;
            im += w * dr / d * k;
        }
        (re * re + im * im).sqrt().max(1e-12)
    };
    for (a, b) in [(80.0f64, 300.0f64), (300.0, 1000.0), (1000.0, 4000.0)] {
        let n = 400;
        let (mut sh, mut sv) = (0.0, 0.0);
        for i in 0..n {
            let f = a * (b / a).powf(i as f64 / n as f64);
            sh += horiz(f).powi(2);
            sv += mag(f).powi(2);
        }
        let _ = writeln!(out, "  in-plane / vertical admittance {a:.0}-{b:.0} Hz: {:+.1} dB", 10.0 * (sh / sv).log10());
    }
    out
}

/// `patina guitar-check ...`: the report, or a usage error.
pub fn run(args: &[String]) -> Result<String, String> {
    let usage = "usage: guitar-check body [steel|nylon] | note STRING FRET [steel|nylon] [vel] [open] | \
                 wav FILE NOTE [t0] | song FILE.song | couple STRING FRET [steel|nylon] | harmonics";
    match args.first().map(String::as_str) {
        Some("body") => Ok(check_body(parse_preset(args.get(1))?)),
        Some("note") => {
            let s: usize = args.get(1).and_then(|v| v.parse().ok()).ok_or(usage)?;
            let fret: f32 = args.get(2).and_then(|v| v.parse().ok()).ok_or(usage)?;
            let preset = parse_preset(args.get(3))?;
            let vel: f32 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(0.8);
            let open = match args.get(5).map(String::as_str) {
                None => false,
                Some("open") => true,
                Some(o) => return Err(format!("note: '{o}' is not 'open'")),
            };
            if !(1..=6).contains(&s) {
                return Err("string is 1 (high e) to 6 (low E)".into());
            }
            let x = render_note(preset, s, fret, vel, 4.0, open);
            let f1 = midi_hz(standard()[s - 1] as f64 + fret as f64);
            let phys = preset.strings()[s - 1];
            let b_model = super::string::inharmonicity(&phys, preset.neck().scale * 2f64.powf(-fret as f64 / 12.0), f1);
            let mut out = format!(
                "string {s} fret {fret} ({preset:?}, vel {vel}), dry body sound, other strings {}\n",
                if open { "open" } else { "damped" }
            );
            out += &analyse(&x, SR, f1, 0.05, Some((b_model, published_b(preset)[s - 1])));
            if preset == Preset::Nylon && s == 2 && fret == 0.0 {
                // measured on a classical guitar, strings and body together
                // (Woodhouse 2004b, Acta Acustica 90, Fig. 5: Q of partials
                // 1-9 of the open B3), as T60 = 3 ln 10 Q / (pi f)
                let q = [631.0, 939.0, 1073.0, 1487.0, 1396.0, 1382.0, 1361.0, 1531.0, 1730.0];
                let row: Vec<String> = q
                    .iter()
                    .enumerate()
                    .map(|(i, q)| format!("{:.2}", 3.0 * 10f64.ln() * q / (PI * f1 * (i + 1) as f64)))
                    .collect();
                out += &format!("  published on a guitar (Woodhouse 2004b), T60 of partials 1-9: {}\n", row.join(" "));
            }
            Ok(out)
        }
        Some("wav") => {
            let path = args.get(1).ok_or(usage)?;
            let note = args.get(2).ok_or(usage)?;
            let midi = note_number(note).ok_or_else(|| format!("{note}: not a note name like E2 or F#3"))?;
            let t0: f64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(0.05);
            let (x, sr) = read_wav(path)?;
            Ok(format!("{path}, note {note}\n{}", analyse(&x, sr, midi_hz(midi), t0, None)))
        }
        Some("song") => check_song(args.get(1).ok_or(usage)?),
        Some("harmonics") => check_harmonics(),
        Some("couple") => {
            let s: usize = args.get(1).and_then(|v| v.parse().ok()).ok_or(usage)?;
            let fret: f32 = args.get(2).and_then(|v| v.parse().ok()).ok_or(usage)?;
            if !(1..=6).contains(&s) {
                return Err("string is 1 (high e) to 6 (low E)".into());
            }
            Ok(check_couple(parse_preset(args.get(3))?, s, fret))
        }
        _ => Err(usage.into()),
    }
}

/// Render a song and check each guitar note that sounds alone long enough
/// to measure: its pitch against the fret, B, and partial 1's T60.
fn check_song(path: &str) -> Result<String, String> {
    let song = crate::song::load_song(path)?;
    let mut out = String::new();
    let guitars: Vec<(String, u16)> = song
        .tracks
        .iter()
        .filter(|(_, ch)| {
            crate::physical::instrument_for_channel(*ch)
                .and_then(|i| song.instruments.get(i))
                .map_or(false, |s| matches!(s.kind, crate::physical::InstrumentKind::Guitar(_)))
        })
        .cloned()
        .collect();
    if guitars.is_empty() {
        return Err(format!("{path}: no guitar tracks"));
    }
    for (name, ch) in guitars {
        let spec = match &song.instruments[crate::physical::instrument_for_channel(ch).unwrap()].kind {
            crate::physical::InstrumentKind::Guitar(g) => g.clone(),
            _ => unreachable!(),
        };
        let frames: Vec<(f32, f32)> = crate::song::render_offline_solo(&song, SR as f32, Some(ch)).collect();
        let x: Vec<f32> = frames.iter().map(|f| 0.5 * (f.0 + f.1)).collect();
        let xd: Vec<f64> = x.iter().map(|&v| v as f64).collect();
        let _ = writeln!(out, "track {name}: {:.1} s", x.len() as f64 / SR);
        // the plucks and their frets, in order
        let mut fret = [0.0f32; STRINGS];
        let mut plucks: Vec<(f64, usize, f32)> = Vec::new();
        // strummed chords: (first stroke, frets, end of the chord's ring)
        let mut chords: Vec<(f64, [Option<f32>; STRINGS], f64)> = Vec::new();
        let mut open_chord = false;
        for e in &song.events {
            if let crate::song::EventKind::Guitar { channel, ev } = &e.kind {
                if *channel != ch {
                    continue;
                }
                // whatever comes next ends a chord's span (a repeat stroke of
                // the same shape extends it)
                let same = |c: &(f64, [Option<f32>; STRINGS], f64)| {
                    matches!(*ev, GtrEvent::Strum { frets, chuck: false, .. } if frets == c.1)
                };
                if open_chord && !matches!(*ev, GtrEvent::Nop) {
                    let c = chords.last_mut().unwrap();
                    if same(c) {
                        c.2 = f64::INFINITY;
                        continue;
                    }
                    c.2 = e.time;
                    open_chord = false;
                }
                match *ev {
                    GtrEvent::Fret { s, fret: f, .. } => fret[s as usize % STRINGS] = f,
                    GtrEvent::Pluck { s, dead: false, harm: None, .. } => {
                        plucks.push((e.time, s as usize % STRINGS, fret[s as usize % STRINGS]))
                    }
                    GtrEvent::Strum { frets, chuck: false, .. } => {
                        chords.push((e.time, frets, f64::INFINITY));
                        open_chord = true;
                    }
                    _ => {}
                }
            }
        }
        let _ = writeln!(out, "  time s  string fret   want Hz    got Hz   cents        B     T60");
        for (i, &(t, s, f)) in plucks.iter().enumerate() {
            if f < 0.0 {
                continue;
            }
            let next = plucks.get(i + 1).map_or(x.len() as f64 / SR, |p| p.0);
            if next - t < 0.25 {
                continue;
            }
            let want = midi_hz(spec.tuning[s] as f64 + spec.capo as f64 + f as f64);
            let t0 = t + 0.04;
            let Some(got) = strongest(&xd, SR, want, 0.03, t0, (next - 0.05).max(t0 + 0.2)) else { continue };
            let mut parts = vec![(1.0, got)];
            for k in 2..=10 {
                if let Some((fk, _)) = partial(&x, SR, got * k as f64, 0.01, t0, (next - 0.1).max(t0 + 0.1)) {
                    parts.push((k as f64, fk));
                }
            }
            let b = if parts.len() >= 4 { fit_b(&parts).1 } else { f64::NAN };
            let tt = t60(&x, SR, got, t0, next - 0.05);
            let _ = writeln!(
                out,
                "  {:>6.2} {:>7} {:>4} {:>9.2} {:>9.2} {:>+7.1} {:>9.2e} {:>7}",
                t,
                s + 1,
                f,
                want,
                got,
                cents(got, want),
                b,
                tt.map_or("-".into(), |v| format!("{v:.2}"))
            );
        }
        // strummed chords: each sounding string's pitch over the chord's
        // span (B and T60 are not read: the strings ring together and are
        // struck again)
        if !chords.is_empty() {
            let _ = writeln!(out, "  strummed chords: time s  string fret   want Hz    got Hz   cents");
        }
        let end = x.len() as f64 / SR;
        for &(t, frets, until) in &chords {
            let until = until.min(end);
            if until - t < 0.3 {
                continue;
            }
            let t0 = t + 0.06;
            for s in (0..STRINGS).rev() {
                let Some(f) = frets[s] else { continue };
                if f < 0.0 {
                    continue;
                }
                let want = midi_hz(spec.tuning[s] as f64 + spec.capo as f64 + f as f64);
                let row = match strongest(&xd, SR, want, 0.015, t0, (until - 0.05).max(t0 + 0.2)) {
                    Some(got) => format!("{:>9.2} {:>+7.1}", got, cents(got, want)),
                    None => format!("{:>9} {:>7}", "-", "-"),
                };
                let _ = writeln!(out, "  {:>22.2} {:>7} {:>4} {:>9.2} {row}", t, s + 1, f, want);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{cents, harmonic_table, Preset};

    /// Modes 2-7 on all six strings, steel and nylon, plectrum and finger:
    /// each harmonic's strongest sound is its partial, within 20 c.
    #[test]
    fn harmonics_sound_at_their_nodes() {
        let mut bad = Vec::new();
        for (preset, finger) in [(Preset::Steel, false), (Preset::Steel, true), (Preset::Nylon, false), (Preset::Nylon, true)] {
            for (s, n, want, got) in harmonic_table(preset, finger, false).unwrap() {
                let c = cents(got, want);
                println!("{preset:?} finger {finger} {s}*{n}: want {want:.1} Hz, got {got:.1} Hz ({c:+.1} c)");
                if c.abs() >= 20.0 {
                    bad.push(format!("{preset:?} finger {finger} {s}*{n}: {got:.1} Hz, want {want:.1}"));
                }
            }
        }
        assert!(bad.is_empty(), "harmonics off their partial:\n{}", bad.join("\n"));
    }

    /// The demo song parses, and its guitars sound: finite, audible, under
    /// the bus ceiling.
    #[test]
    fn the_guitar_demo_plays() {
        let song = crate::song::load_song("songs/guitar.song").expect("songs/guitar.song parses");
        let mut peak = 0.0f32;
        for (i, (l, r)) in crate::song::render_offline(&song, 48000.0).enumerate() {
            assert!(l.is_finite() && r.is_finite(), "non-finite sample at {i}");
            peak = peak.max(l.abs()).max(r.abs());
            if i > 48000 * 12 {
                break;
            }
        }
        assert!(peak > 1e-3, "the guitars are silent (peak {peak})");
    }
}

// --- natural harmonics touched at any node ---

/// The strongest component of x[t0 s ..] over 60 Hz-5 kHz: a 32768-point
/// Hann FFT for the bin, then a fine scan about it.
fn strongest_overall(x: &[f64], sr: f64, t0: f64) -> Result<f64, String> {
    let n = crate::spectral::FFT_MAX;
    let s0 = (t0 * sr) as usize;
    if s0 + n > x.len() {
        return Err(format!("strongest_overall: {} samples from {t0} s needed, {} there", n, x.len()));
    }
    let mut re: Vec<f32> = (0..n)
        .map(|i| (x[s0 + i] * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())) as f32)
        .collect();
    let mut im = vec![0.0f32; n];
    crate::spectral::fft(&mut re, &mut im, false);
    let bin = sr / n as f64;
    let (lo, hi) = ((60.0 / bin) as usize, (5000.0 / bin) as usize);
    let k = (lo..hi)
        .max_by(|&a, &b| (re[a].hypot(im[a])).partial_cmp(&re[b].hypot(im[b])).unwrap())
        .ok_or("strongest_overall: empty band")?;
    strongest(x, sr, k as f64 * bin, 1.5 * bin / (k as f64 * bin), t0, t0 + n as f64 / sr)
        .ok_or_else(|| format!("strongest_overall: no peak near {:.1} Hz", k as f64 * bin))
}

/// Every natural harmonic, modes 2 to 7 on all six strings, on `preset`
/// with a plectrum or a `finger`, each on a fresh guitar: (string, mode,
/// want Hz, got Hz), want = N f1 sqrt((1 + B N^2) / (1 + B)), got = the
/// strongest sound 0.15-0.83 s after the pluck. `others_free`: the other
/// strings open and ringing in sympathy; else they lie damped under the
/// hand, as in a measurement of one string.
pub fn harmonic_table(preset: Preset, finger: bool, others_free: bool) -> Result<Vec<(usize, usize, f64, f64)>, String> {
    use crate::song::Param;
    let spec = GuitarSpec { preset, tuning: standard(), capo: 0 };
    let len = 0.15 + crate::spectral::FFT_MAX as f64 / SR + 0.01;
    let mut out = Vec::new();
    for s in 1..=STRINGS {
        let f1 = midi_hz(standard()[s - 1] as f64);
        let b = super::string::inharmonicity(&preset.strings()[s - 1], preset.neck().scale, f1);
        for n in 2..=7 {
            let mut g = GuitarInstrument::new(&spec, SR as f32);
            g.set_param(Param::GtrFinger, if finger { 1.0 } else { 0.0 });
            for o in 0..STRINGS {
                let fret = if o == s - 1 || others_free { 0.0 } else { -1.0 };
                g.event(&GtrEvent::Fret { s: o as u8, fret, how: super::FretMove::Place });
            }
            let h = (-12.0 * (1.0 - 1.0 / n as f64).log2()) as f32;
            g.event(&GtrEvent::Pluck { s: (s - 1) as u8, vel: 0.6, up: false, dead: false, harm: Some(h), palm: false });
            let x: Vec<f64> = (0..(len * SR) as usize).map(|_| g.render().0 as f64).collect();
            let k = n as f64;
            let want = k * f1 * ((1.0 + b * k * k) / (1.0 + b)).sqrt();
            out.push((s, n, want, strongest_overall(&x, SR, 0.15)?));
        }
    }
    Ok(out)
}

fn harmonic_sweep() -> String {
    use crate::song::Param;
    let mut out = String::from("harmonic sweep: strongest Hz (partial N's level, fundamental's level, 196 Hz level, dB re partial N) others damped / open\n");
    let len = 0.15 + crate::spectral::FFT_MAX as f64 / SR + 0.01;
    for (preset, finger, s, n) in [(Preset::Steel, true, 3usize, 7usize), (Preset::Steel, false, 1, 7), (Preset::Nylon, true, 2, 7), (Preset::Nylon, true, 3, 5), (Preset::Steel, true, 5, 6)] {
        for (r, hold) in [(0.5, 0.072), (1.0, 0.072), (2.0, 0.072), (3.0, 0.072), (1.0, 0.15), (2.0, 0.15), (1.0, 0.3)] {
            let mut row = format!("  {preset:?} {} {s}*{n} R {r} hold {hold}:", if finger { "finger" } else { "pick" });
            for free in [false, true] {
                let spec = GuitarSpec { preset, tuning: standard(), capo: 0 };
                let mut g = GuitarInstrument::new(&spec, SR as f32);
                g.set_param(Param::GtrFinger, if finger { 1.0 } else { 0.0 });
                g.set_harmonic_touch(r, hold);
                for o in 0..STRINGS {
                    let fret = if o == s - 1 || free { 0.0 } else { -1.0 };
                    g.event(&GtrEvent::Fret { s: o as u8, fret, how: super::FretMove::Place });
                }
                let h = (-12.0 * (1.0 - 1.0 / n as f64).log2()) as f32;
                g.event(&GtrEvent::Pluck { s: (s - 1) as u8, vel: 0.6, up: false, dead: false, harm: Some(h), palm: false });
                let x: Vec<f64> = (0..(len * SR) as usize).map(|_| g.render().0 as f64).collect();
                let f1 = midi_hz(standard()[s - 1] as f64);
                let ln = level_db(&x, SR, n as f64 * f1, 0.15, 0.6);
                let top = strongest_overall(&x, SR, 0.15).map(|f| format!("{f:.0}")).unwrap_or_else(|e| e);
                row += &format!(" {top} ({ln:.0}, {:+.0}, {:+.0}) /", level_db(&x, SR, f1, 0.15, 0.6) - ln, level_db(&x, SR, 196.0, 0.15, 0.6) - ln);
            }
            out += &row;
            out.push('\n');
        }
    }
    out
}

fn body_sweep() -> String {
    use crate::song::Param;
    let mut out = String::from("body sweep (steel): open-string levels dB re partial 1, 0.15-0.9 s, other strings open\n");
    for (inplane, mass, vel) in [(1.0, 1.0, 0.8f32), (1.0, 1.0, 0.4), (1.0, 1.0, 0.2), (1.0, 1.0, 0.05)] {
        for (s, finger) in [(6usize, false), (1, false), (6, true)] {
            let spec = GuitarSpec { preset: Preset::Steel, tuning: standard(), capo: 0 };
            let mut g = GuitarInstrument::new(&spec, SR as f32);
            g.set_param(Param::GtrFinger, if finger { 1.0 } else { 0.0 });
            g.diag_body(inplane, 300.0, mass);
            for o in 0..STRINGS {
                g.event(&GtrEvent::Fret { s: o as u8, fret: 0.0, how: super::FretMove::Place });
            }
            g.event(&GtrEvent::Pluck { s: (s - 1) as u8, vel, up: false, dead: false, harm: None, palm: false });
            let x: Vec<f64> = (0..(1.0 * SR) as usize).map(|_| g.render().0 as f64).collect();
            let f1 = midi_hz(standard()[s - 1] as f64);
            let l1 = level_db(&x, SR, f1, 0.15, 0.75);
            let row: Vec<String> = [110.0, 146.83, 196.0]
                .iter()
                .map(|&o| format!("{o:.0} {:+.0}", level_db(&x, SR, o, 0.15, 0.75) - l1))
                .collect();
            out += &format!("  vel {vel} in-plane x{inplane} low-mode mass x{mass} string {s} {}: {}\n", if finger { "finger" } else { "pick" }, row.join(" "));
        }
    }
    out
}

fn check_harmonics() -> Result<String, String> {
    let mut out = body_sweep();
    for others_free in [false, true] {
        for (preset, finger) in [(Preset::Steel, false), (Preset::Steel, true), (Preset::Nylon, false), (Preset::Nylon, true)] {
            out += &format!(
                "natural harmonics, {preset:?}, {}, other strings {}: the strongest sound\n",
                if finger { "finger" } else { "plectrum" },
                if others_free { "open (ringing in sympathy)" } else { "damped" }
            );
            out += "  string mode   want Hz    got Hz   cents\n";
            for (s, n, want, got) in harmonic_table(preset, finger, others_free)? {
                out += &format!("  {s:>6} {n:>4} {want:>9.1} {got:>9.1} {:>+7.1}\n", cents(got, want));
            }
        }
    }
    // Hypha's songs (mails 6e7qov75, pdxtkuwo), as written
    for (line, toks) in [
        ("3/12*:3 3/7*:3 3/5*:3 3/2.67*:4 6/2.67*:4", vec![("3/12*", 0.0), ("3/7*", 3.0), ("3/5*", 6.0), ("3/2.67*", 9.0), ("6/2.67*", 13.0)]),
        ("3*7:4 3*5:4 2*7:4", vec![("3*7", 0.0), ("3*5", 4.0), ("2*7", 8.0)]),
    ] {
        let text = format!("bpm 60\ntrack t guitar=nylon vel=0.6 gtr_finger=1 reverb_send=0.2\n{line}\n");
        let song = crate::song::parse_song_text(&text)?;
        let x: Vec<f64> = crate::song::render_offline(&song, SR as f32).map(|f| 0.5 * (f.0 + f.1) as f64).collect();
        out += &format!("Hypha's song (nylon, finger, reverb): {line}\n");
        for (tok, t) in toks {
            out += &format!("  {tok:<9} {:.1} Hz\n", strongest_overall(&x, SR, t + 0.15)?);
        }
    }
    Ok(out)
}

// --- string-body coupling: the linear prediction against the simulation ---

type C = (f64, f64);
fn cmul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn cdiv(a: C, b: C) -> C {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}

/// The characteristic function of 1 = H(s) G(s) for one string on the body's vertical modes: H the
/// bridge receptance at the string, G the string's end force per unit end
/// displacement, -(2T/L) sum_k s^2/D_k(s) - T/L (the model's own modes).
fn coupling_residual(
    s: C,
    body: &[super::body::BodyMode],
    si: usize,
    t: f64,
    l: f64,
    sm: &[(f64, f64)],
    near_string: bool,
) -> C {
    let s2 = cmul(s, s);
    let mut h = (0.0, 0.0);
    for m in body {
        let w = 2.0 * PI * m.hz;
        let d = (s2.0 + s.0 * w / m.q + w * w, s2.1 + s.1 * w / m.q);
        let p = m.phi[si] * m.phi[si] / m.mass;
        let r = cdiv((p, 0.0), d);
        h = (h.0 + r.0, h.1 + r.1);
    }
    let mut g = (-t / l, 0.0);
    for &(w, sig) in sm {
        let d = (s2.0 + 2.0 * sig * s.0 + w * w, s2.1 + 2.0 * sig * s.1);
        let r = cdiv(s2, d);
        g = (g.0 - 2.0 * t / l * r.0, g.1 - 2.0 * t / l * r.1);
    }
    // 1/G - H near a string mode (G's pole), 1/H - G near a body mode
    let (a, b) = if near_string { (g, h) } else { (h, g) };
    let r = cdiv((1.0, 0.0), a);
    (r.0 - b.0, r.1 - b.1)
}

/// Newton (secant) on the coupled system's characteristic equation from a
/// start s0: the root, if it converges.
fn coupled_root(s0: C, f: &dyn Fn(C) -> C) -> Option<C> {
    let mut a = s0;
    let mut b = (s0.0 - 0.3, s0.1 * 1.0005);
    let (mut fa, mut fb) = (f(a), f(b));
    for _ in 0..200 {
        let den = (fb.0 - fa.0, fb.1 - fa.1);
        if den.0 == 0.0 && den.1 == 0.0 {
            break;
        }
        let step = cmul(fb, cdiv((b.0 - a.0, b.1 - a.1), den));
        let c = (b.0 - step.0, b.1 - step.1);
        a = b;
        fa = fb;
        b = c;
        fb = f(b);
        if (step.0 * step.0 + step.1 * step.1).sqrt() < 1e-7 * b.1.abs().max(1.0) {
            return Some(b);
        }
        if !(b.0.is_finite() && b.1.is_finite()) {
            return None;
        }
    }
    let r = f(b);
    ((r.0 * r.0 + r.1 * r.1).sqrt() < 1e-6).then_some(b)
}

/// The spectrum's local peaks within `lo..hi` Hz of x[t0..t0+span] (Hann,
/// scanned every `df` Hz): (Hz, dB), strongest first.
fn peaks(x: &[f64], sr: f64, t0: f64, span: f64, lo: f64, hi: f64, df: f64) -> Vec<(f64, f64)> {
    let s0 = (t0 * sr) as usize;
    let n = ((span * sr) as usize).min(x.len().saturating_sub(s0));
    let win: Vec<f64> = (0..n).map(|i| x[s0 + i] * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())).collect();
    let mut spec = Vec::new();
    let mut hz = lo;
    while hz <= hi {
        let w = 2.0 * PI * hz / sr;
        let (c, s) = (w.cos(), w.sin());
        // a rotating phasor, renormalised now and then
        let (mut pr, mut pi_) = (1.0f64, 0.0f64);
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in win.iter().enumerate() {
            re += v * pr;
            im -= v * pi_;
            let nr = pr * c - pi_ * s;
            pi_ = pr * s + pi_ * c;
            pr = nr;
            if i % 4096 == 0 {
                let m = (pr * pr + pi_ * pi_).sqrt();
                pr /= m;
                pi_ /= m;
            }
        }
        spec.push((hz, (re * re + im * im).sqrt()));
        hz += df;
    }
    let top = spec.iter().map(|p| p.1).fold(1e-30, f64::max);
    let mut out: Vec<(f64, f64)> = (1..spec.len().saturating_sub(1))
        .filter(|&i| spec[i].1 > spec[i - 1].1 && spec[i].1 >= spec[i + 1].1)
        .map(|i| (spec[i].0, 20.0 * (spec[i].1 / top).log10()))
        .filter(|p| p.1 > -40.0)
        .collect();
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    out.truncate(4);
    out
}

/// The strongest spectral peak within `tol` of `want` between t0 and t1 s.
/// The level (dB re 1, a Hann window's amplitude) of the strongest
/// component within 0.6% of `hz` over [t0, t0 + span).
fn level_db(x: &[f64], sr: f64, hz: f64, t0: f64, span: f64) -> f64 {
    let s0 = (t0 * sr) as usize;
    let n = (span * sr) as usize;
    assert!(s0 + n <= x.len(), "level_db: {t0}+{span} s past the end");
    let win: Vec<f64> = (0..n).map(|i| x[s0 + i] * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())).collect();
    let mut best = 0.0f64;
    let mut f = 0.994 * hz;
    while f <= 1.006 * hz {
        let w = 2.0 * PI * f / sr;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in win.iter().enumerate() {
            let (sn, cs) = (w * i as f64).sin_cos();
            re += v * cs;
            im += v * sn;
        }
        best = best.max((re * re + im * im).sqrt() * 4.0 / n as f64);
        f += 0.25;
    }
    20.0 * best.max(1e-30).log10()
}

fn strongest(x: &[f64], sr: f64, want: f64, tol: f64, t0: f64, t1: f64) -> Option<f64> {
    peaks(x, sr, t0, t1 - t0, want * (1.0 - tol), want * (1.0 + tol), 0.05).first().map(|p| p.0)
}

/// One string alone on the body (or on a rigid bridge), plucked, its
/// vertical bridge force recorded: what the coupling does, without the
/// instrument's glue, the other strings or the radiation in between.
fn couple_sim(preset: Preset, si: usize, fret: f32, rigid: bool, angle: f64, action: f64, secs: f64) -> Vec<f64> {
    use super::string::{GString, PluckSpec};
    let phys = preset.strings()[si];
    let mut st = GString::new(phys, preset.neck(), standard()[si], SR, si);
    st.set_fret(fret, super::FretMove::Place);
    st.set_action(action);
    st.pluck(PluckSpec {
        x: 0.18 * st.scale(),
        force: 2.0,
        angle,
        width: 0.002,
        t_stick: 0.0015,
        t_release: 0.0001,
        r_contact: 0.3,
    });
    let mut body = super::body::GuitarBody::new(preset, SR);
    let mut out = Vec::with_capacity((secs * SR) as usize);
    for _ in 0..(secs * SR) as usize {
        if rigid {
            let f = st.bridge_force(0.0, 0.0);
            out.push(f.0);
            st.step(0.0, 0.0, 0.0, 0.0);
        } else {
            let w = body.bridge(si);
            let f = st.bridge_force(w.0, w.1);
            out.push(f.0);
            let mut fs = [(0.0, 0.0); STRINGS];
            fs[si] = f;
            body.step(&fs);
            let (az, ay) = body.accel(si);
            st.step(w.0, w.1, az, ay);
        }
    }
    out
}

/// `couple S F [preset]`: the coupled string's fundamental as the linear
/// theory predicts it (roots of 1 = H G with every body mode), beside the
/// simulation's spectrum (string alone on the body; on a rigid bridge;
/// vertical-only pluck; action raised so no fret is touched) and the
/// instrument's own dry render.
pub fn check_couple(preset: Preset, s: usize, fret: f32) -> String {
    use super::string::GString;
    let si = s - 1;
    let mut out = String::new();
    let f1 = midi_hz(standard()[si] as f64 + fret as f64);
    let mut st = GString::new(preset.strings()[si], preset.neck(), standard()[si], SR, si);
    st.set_fret(fret, super::FretMove::Place);
    let t = st.tension();
    let l = st.length();
    // the modes the string runs (past them partial_hz reads 0 and the
    // decay rate is infinite)
    let sm: Vec<(f64, f64)> = (1..=200)
        .map(|k| (2.0 * PI * st.partial_hz(k), st.decay_rate(k)))
        .take_while(|&(w, sig)| w > 0.0 && w < PI * SR * 0.9 && sig.is_finite())
        .collect();
    let body = super::body::GuitarBody::new(preset, SR);
    let modes = body.modes().to_vec();
    let _ = writeln!(
        out,
        "string {s} fret {fret} ({preset:?}): want {f1:.2} Hz; uncoupled model {:.2} Hz, T {t:.1} N, L {l:.4} m",
        st.partial_hz(1)
    );
    let _ = writeln!(
        out,
        "  the string alone (its loss law, a rigid bridge): partial 1 T60 {:.2} s, partial 2 {:.2} s",
        6.91 / st.decay_rate(1),
        6.91 / st.decay_rate(2)
    );
    let _ = writeln!(out, "  linear theory (every body mode, vertical), roots near the fundamental:");
    let mut starts = vec![((-sm[0].1, sm[0].0), true)];
    for m in &modes {
        if m.hz > 0.6 * f1 && m.hz < 1.5 * f1 {
            let w = 2.0 * PI * m.hz;
            starts.push(((-w / (2.0 * m.q), w), false));
        }
    }
    let mut roots: Vec<C> = Vec::new();
    for (s0, near_string) in starts {
        let res = |x: C| coupling_residual(x, &modes, si, t, l, &sm, near_string);
        if let Some(r) = coupled_root(s0, &res) {
            if r.1 > 0.0 && !roots.iter().any(|q| (q.1 - r.1).abs() < 1e-3 * r.1) {
                roots.push(r);
            }
        }
    }
    roots.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    for r in &roots {
        let hz = r.1 / (2.0 * PI);
        let _ = writeln!(
            out,
            "    {hz:8.2} Hz {:+7.1} c  T60 {:6.2} s",
            1200.0 * (hz / f1).log2(),
            6.91 / (-r.0).max(1e-9)
        );
    }
    let variants: [(&str, bool, f64, f64); 4] = [
        ("rigid bridge, vertical pluck", true, PI / 2.0, 10.0),
        ("on the body, vertical pluck, no frets touched", false, PI / 2.0, 10.0),
        ("on the body, pick angle -0.3", false, -0.3, 10.0),
        ("on the body, vertical pluck, normal action", false, PI / 2.0, 1.0),
    ];
    for (name, rigid, angle, action) in variants {
        let x = couple_sim(preset, si, fret, rigid, angle, action, 4.0);
        let _ = writeln!(out, "  sim, {name}: bridge force spectrum peaks (Hz c dB)");
        for (t0, span) in [(0.02, 0.5), (0.5, 3.0)] {
            let p = peaks(&x, SR, t0, span, 0.8 * f1, 1.2 * f1, 0.05);
            let row: Vec<String> =
                p.iter().map(|(h, d)| format!("{h:.2} {:+.1}c {d:.0}", 1200.0 * (h / f1).log2())).collect();
            let _ = writeln!(out, "    {t0:.2}-{:.2} s: {}", t0 + span, row.join(" | "));
        }
    }
    let x: Vec<f64> = render_note(preset, s, fret, 0.8, 4.0, false).iter().map(|&v| v as f64).collect();
    let _ = writeln!(out, "  instrument render (dry pressure) peaks:");
    for (t0, span) in [(0.02, 0.5), (0.5, 3.0)] {
        let p = peaks(&x, SR, t0, span, 0.8 * f1, 1.2 * f1, 0.05);
        let row: Vec<String> =
            p.iter().map(|(h, d)| format!("{h:.2} {:+.1}c {d:.0}", 1200.0 * (h / f1).log2())).collect();
        let _ = writeln!(out, "    {t0:.2}-{:.2} s: {}", t0 + span, row.join(" | "));
    }
    out
}

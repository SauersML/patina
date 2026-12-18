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
    let spec = GuitarSpec { preset, tuning: standard(), capo: 0, gauge6: Default::default(), mics: None, human: Default::default(), body_size: 1.0 };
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
    pluck_on_time(&mut g, &GtrEvent::pluck(s, vel));
    (0..(seconds * SR) as usize).map(|_| g.render().0).collect()
}

/// A pluck as a song plays it: told `LEAD_S` ahead, the push starts early
/// and the string lets go at the end of the lead, which is where the
/// returned render starts (the lead's samples are played and dropped).
fn pluck_on_time(g: &mut GuitarInstrument, ev: &GtrEvent) {
    g.event_ahead(ev, super::LEAD_S);
    for _ in 0..(super::LEAD_S * SR).round() as usize {
        g.render();
    }
}

/// Standard tuning, MIDI, string 1 first.
pub fn standard() -> [f32; STRINGS] {
    [64.0, 59.0, 55.0, 50.0, 45.0, 40.0]
}

/// Read a WAV, mixed to mono: (samples, rate).
pub fn read_wav(path: &str) -> Result<(Vec<f32>, f64), String> {
    let wav = crate::wav::Wav::read(path)?;
    Ok((wav.mono(), wav.rate as f64))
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
                 wav FILE NOTE [t0] | song FILE.song";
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
            if let crate::song::EventKind::Guitar { channel, ev, .. } = &e.kind {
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
                    c.2 = e.at();
                    open_chord = false;
                }
                match *ev {
                    GtrEvent::Fret { s, fret: f, .. } => fret[s as usize % STRINGS] = f,
                    GtrEvent::Pluck { s, dead: false, harm: None, .. } => {
                        plucks.push((e.at(), s as usize % STRINGS, fret[s as usize % STRINGS]))
                    }
                    GtrEvent::Strum { frets, chuck: false, .. } => {
                        chords.push((e.at(), frets, f64::INFINITY));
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

/// The strongest spectral peak within `tol` of `want` between t0 and t1 s.
fn strongest(x: &[f64], sr: f64, want: f64, tol: f64, t0: f64, t1: f64) -> Option<f64> {
    peaks(x, sr, t0, t1 - t0, want * (1.0 - tol), want * (1.0 + tol), 0.05).first().map(|p| p.0)
}

#[cfg(test)]
mod tests {
    use super::{cents, midi_hz, pluck_on_time, standard, strongest, Preset, PI, SR, STRINGS};
    use super::{GtrEvent, GuitarInstrument, GuitarSpec};

    /// Open B tuning as the freestyle songs play it (string 1 first): D#4 +35 c,
    /// B3 +38.5, F#3 +41, B2 +38, F#2 +37, B1 +36, the low string a .070.
    fn open_b_spec(preset: Preset) -> GuitarSpec {
        GuitarSpec {
            preset,
            tuning: [63.35, 59.385, 54.41, 47.38, 42.37, 35.36],
            capo: 0,
            gauge6: crate::guitar::presets::Gauge6::Pb070,
            mics: None,
            human: Default::default(),
            body_size: 1.0,
        }
    }

    /// Partials 1-4 of the open string `s` (1-6), dB re 1, over 250 ms from
    /// `from` s, by a DFT at each stretched partial (searched +-10 c).
    fn partials_db(x: &[f64], from: f64, f1: f64, b: f64) -> [f64; 4] {
        let (i0, n) = ((from * SR) as usize, (0.25 * SR) as usize);
        let seg = &x[i0..(i0 + n).min(x.len())];
        let mut out = [0.0; 4];
        for (k, o) in out.iter_mut().enumerate() {
            let kk = (k + 1) as f64;
            let fk = kk * f1 * ((1.0 + b * kk * kk) / (1.0 + b)).sqrt();
            let mut best: f64 = 0.0;
            for c in -4..=4 {
                let f = fk * 2f64.powf(2.5 * c as f64 / 1200.0);
                let w = 2.0 * PI * f / SR;
                let (mut re, mut im) = (0.0, 0.0);
                for (i, v) in seg.iter().enumerate() {
                    let h = 0.5 - 0.5 * (2.0 * PI * i as f64 / seg.len() as f64).cos();
                    re += v * h * (w * i as f64).cos();
                    im -= v * h * (w * i as f64).sin();
                }
                best = best.max((re * re + im * im).sqrt());
            }
            *o = 20.0 * (best + 1e-30).log10();
        }
        out
    }

    /// One open string `s` (1-6), open B tuning, the others damped, picked at
    /// `v1` and again `gap` s later at `v2` (`v1` = 0: only the second pluck,
    /// from rest). The dry left-microphone render from the first release.
    fn repluck_render(preset: Preset, finger: bool, s: usize, v1: f32, v2: f32, gap: f64) -> Vec<f64> {
        use crate::song::Param;
        let spec = open_b_spec(preset);
        let mut g = GuitarInstrument::new(&spec, SR as f32);
        g.set_param(Param::GtrFinger, if finger { 1.0 } else { 0.0 });
        g.set_param(Param::GtrHuman, 0.0);
        for o in 0..STRINGS {
            let fret = if o == s - 1 { 0.0 } else { -1.0 };
            g.event(&GtrEvent::Fret { s: o as u8, fret, how: crate::guitar::FretMove::Place });
        }
        let ev = |v: f32| GtrEvent::pluck((s - 1) as u8, v);
        let mut x = Vec::new();
        if v1 > 0.0 {
            pluck_on_time(&mut g, &ev(v1));
        } else {
            for _ in 0..(crate::guitar::LEAD_S * SR).round() as usize {
                g.render();
            }
        }
        // the second pick is told LEAD_S ahead of its release at `gap`
        let tell = ((gap - crate::guitar::LEAD_S) * SR).round() as usize;
        for _ in 0..tell {
            x.push(g.render().0 as f64);
        }
        if v2 > 0.0 {
            g.event_ahead(&ev(v2), crate::guitar::LEAD_S);
        }
        for _ in 0..((crate::guitar::LEAD_S + 0.3) * SR).round() as usize {
            x.push(g.render().0 as f64);
        }
        x
    }

    /// Through the song syntax, open B tuning (room off): on string `s`, a
    /// damped note at fret `first` from 1 s to 1.5 s (None: none), then a let-ring
    /// pick at fret `second` at `t2` s, velocity 0.6. The left channel.
    fn damped_then_pick(finger: bool, s: usize, first: Option<f32>, second: f32, t2: f64) -> Vec<f64> {
        let mut text = format!(
            "bpm 60\nautomate reverb_wet\n0\ntrack g guitar=steel tune=B1+36c,F#2+37c,B2+38c,F#3+41c,B3+38.5c,D#4+35c \
             gauge6=pb070 gtr_human=0 gtr_finger={}\n",
            if finger { 1 } else { 0 }
        );
        if let Some(f) = first {
            text += &format!(">1 {s}/{f}:0.5@0.6 ");
        }
        text += &format!(">{t2} {s}/{second}:1L@0.6\n");
        let song = crate::song::parse_song_text(&text).expect("damped_then_pick song");
        crate::song::render_offline(&song, SR as f32).map(|f| f.0 as f64).take(((t2 + 0.4) * SR) as usize).collect()
    }

    /// ISO 226:2003 equal-loudness contours (Table 1): frequency, alpha_f,
    /// L_U, T_f.
    const ISO226: [(f64, f64, f64, f64); 29] = [
        (20.0, 0.532, -31.6, 78.5),
        (25.0, 0.506, -27.2, 68.7),
        (31.5, 0.480, -23.0, 59.5),
        (40.0, 0.455, -19.1, 51.1),
        (50.0, 0.432, -15.9, 44.0),
        (63.0, 0.409, -13.0, 37.5),
        (80.0, 0.387, -10.3, 31.5),
        (100.0, 0.367, -8.1, 26.5),
        (125.0, 0.349, -6.2, 22.1),
        (160.0, 0.330, -4.5, 17.9),
        (200.0, 0.315, -3.1, 14.4),
        (250.0, 0.301, -2.0, 11.4),
        (315.0, 0.288, -1.1, 8.6),
        (400.0, 0.276, -0.4, 6.2),
        (500.0, 0.267, 0.0, 4.4),
        (630.0, 0.259, 0.3, 3.0),
        (800.0, 0.253, 0.5, 2.2),
        (1000.0, 0.250, 0.0, 2.4),
        (1250.0, 0.246, -2.7, 3.5),
        (1600.0, 0.244, -4.1, 1.7),
        (2000.0, 0.243, -1.0, -1.3),
        (2500.0, 0.243, 1.7, -4.2),
        (3150.0, 0.243, 2.5, -6.0),
        (4000.0, 0.242, 1.2, -5.4),
        (5000.0, 0.242, -2.1, -1.5),
        (6300.0, 0.245, -7.1, 6.0),
        (8000.0, 0.254, -11.2, 12.6),
        (10000.0, 0.271, -10.7, 13.9),
        (12500.0, 0.301, -3.1, 12.3),
    ];

    /// The sound pressure level (dB) at which a tone at `hz` sounds as loud as
    /// `phon` phon (ISO 226:2003 eq. 1, interpolated in log frequency between
    /// the table's frequencies).
    fn iso226_spl(hz: f64, phon: f64) -> f64 {
        assert!((ISO226[0].0..=ISO226[28].0).contains(&hz), "ISO 226 covers 20 Hz-12.5 kHz, not {hz} Hz");
        let lp = |i: usize| {
            let (_, af, lu, tf) = ISO226[i];
            let a = 4.47e-3 * (10f64.powf(0.025 * phon) - 1.15) + (0.4 * 10f64.powf((tf + lu) / 10.0 - 9.0)).powf(af);
            10.0 / af * a.log10() - lu + 94.0
        };
        let i = ISO226.windows(2).position(|w| hz <= w[1].0).unwrap();
        let u = (hz / ISO226[i].0).ln() / (ISO226[i + 1].0 / ISO226[i].0).ln();
        lp(i) * (1.0 - u) + lp(i + 1) * u
    }

    /// What is heard of x over [t0, t0 + 32768 samples), against the partial
    /// `want` Hz: every component's energy within +-1.5% of its frequency
    /// (Hann-windowed power summed over the band), and that energy weighted by
    /// how loud it sounds at 60 phon (ISO 226:2003). Returns (got Hz, raw
    /// margin dB, weighted margin dB): got is the loudest band's peak (fine
    /// scan), the margins are the band at `want` over the strongest band
    /// clear of it (centres more than 3% away), unweighted and weighted. The
    /// partial's own overtones (2, 3, ... times `want`: a harmonic at the 12th
    /// fret sounds modes 2, 4, 6 ... as one note) are the same note heard, not
    /// a rival, and are left out of both.
    fn heard(x: &[f64], sr: f64, t0: f64, want: f64) -> Result<(f64, f64, f64), String> {
        const HALF: f64 = 0.015;
        let n = crate::spectral::FFT_MAX;
        let s0 = (t0 * sr) as usize;
        if s0 + n > x.len() {
            return Err(format!("heard: {} samples from {t0} s needed, {} there", n, x.len()));
        }
        let mut re: Vec<f32> = (0..n)
            .map(|i| (x[s0 + i] * (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())) as f32)
            .collect();
        let mut im = vec![0.0f32; n];
        crate::spectral::fft(&mut re, &mut im, false);
        let bin = sr / n as f64;
        // prefix sums of the power over bins
        let mut cum = vec![0.0f64; n / 2 + 1];
        for k in 0..n / 2 {
            cum[k + 1] = cum[k] + (re[k] as f64).powi(2) + (im[k] as f64).powi(2);
        }
        let band = |hz: f64| {
            let lo = ((hz * (1.0 - HALF) / bin).round() as usize).max(1);
            let hi = ((hz * (1.0 + HALF) / bin).round() as usize).min(n / 2);
            10.0 * (cum[hi + 1] - cum[lo]).max(1e-300).log10()
        };
        let weight = |hz: f64| 60.0 - iso226_spl(hz, 60.0);
        let (lo, hi) = ((60.0 / bin).ceil() as usize, (5000.0 / bin) as usize);
        let (mut top, mut top_w) = (0usize, f64::MIN);
        let (mut other, mut other_w) = (f64::MIN, f64::MIN);
        for k in lo..=hi {
            let hz = k as f64 * bin;
            let r = hz / want;
            if r > 1.5 && (r / r.round() - 1.0).abs() <= 2.0 * HALF {
                continue;
            }
            let e = band(hz);
            let w = e + weight(hz);
            if w > top_w {
                top_w = w;
                top = k;
            }
            if (hz / want - 1.0).abs() > 2.0 * HALF {
                other = other.max(e);
                other_w = other_w.max(w);
            }
        }
        let f = top as f64 * bin;
        let got = strongest(x, sr, f, HALF, t0, t0 + n as f64 / sr)
            .ok_or_else(|| format!("heard: no peak within 1.5% of {f:.1} Hz"))?;
        let e = band(want);
        Ok((got, e - other, e + weight(want) - other_w))
    }

    /// The harmonics that, with every other string open, lose to an open
    /// string ringing in sympathy: (preset, finger, string, mode, the rival
    /// string and any next one that wins once it is damped, the margin at 60
    /// phon against the first, dB, as verified). The nylon G sits 2%
    /// under the body's 205 Hz mode (Woodhouse's measured classical guitar).
    /// A player damps the rival (`!G`, `damp=G`); left ringing, it wins by
    /// about this margin. (Since the fingertip's push takes 100 ms the push
    /// no longer knocks the body, and the steel 1*6, 1*7, 2*7 and the nylon
    /// 1*5 played with the finger beat the open strings: they are in the
    /// main suite.) The margins are read on the left microphone of the
    /// default pair; since the body's parts are heard from their own places
    /// (body.rs, positional microphones) the nylon 2*7 (plectrum) and 1*7
    /// (finger) partials reach that microphone 3.4 and 3.9 dB nearer to
    /// the 195 Hz rival than with the old single far-field pressure (-4.2 and
    /// -9.7 then). With the double-c0 burial fixed and finite-baffle 2D plate
    /// radiation restored, Nylon pick 2*7 (+12.7 dB) and Nylon finger 1*6
    /// (+4.8 dB), and Nylon finger 2*7 (+0.9 dB with per-sample pick contact
    /// release) now beat the open G string and join the main suite, while
    /// Steel finger 2*7 (vs open A2/E2 partials) enters the sympathetic
    /// rival set. Nylon finger 2*4 (vs open G3 at 195.4 Hz) entered it at a
    /// 0.0 dB tie; with the force-dependent slip (#14) and the set-back
    /// saddle (#19) together it sounds at its partial (987.8 Hz for 988.3)
    /// and is checked with the main suite.
    const SYMPATHETIC: [(Preset, bool, usize, usize, &[usize], f64); 3] = [
        (Preset::Steel, true, 2, 7, &[5, 6], -6.8),
        (Preset::Nylon, true, 1, 7, &[3, 2, 6, 5, 4], -12.7),
        (Preset::Nylon, true, 2, 6, &[3], -3.7),
    ];

    /// One natural harmonic, string `s` (1-6) mode `n`, on `preset` with a
    /// plectrum or a `finger`, on a fresh guitar, picked where a song picks
    /// it: (want Hz, got Hz, raw margin dB, weighted margin dB), want = N f1
    /// sqrt((1 + B N^2) / (1 + B)), got and the margins as `heard` finds them
    /// 0.15-0.83 s after the pluck. `others_free`: the other strings open and
    /// ringing in sympathy, except `muted` (1-6, as a `!` mark mutes them);
    /// else they all lie damped under the hand, as in a measurement of one
    /// string.
    fn harmonic_case(
        preset: Preset,
        finger: bool,
        s: usize,
        n: usize,
        others_free: bool,
        muted: &[usize],
    ) -> Result<(f64, f64, f64, f64), String> {
        use crate::song::Param;
        let spec = GuitarSpec { preset, tuning: standard(), capo: 0, gauge6: Default::default(), mics: None, human: Default::default(), body_size: 1.0 };
        let len = 0.15 + crate::spectral::FFT_MAX as f64 / SR + 0.01;
        let f1 = midi_hz(standard()[s - 1] as f64);
        let b = crate::guitar::string::inharmonicity(&preset.strings()[s - 1], preset.neck().scale, f1);
        let mut g = GuitarInstrument::new(&spec, SR as f32);
        g.set_param(Param::GtrFinger, if finger { 1.0 } else { 0.0 });
        for o in 0..STRINGS {
            let open = o == s - 1 || (others_free && !muted.contains(&(o + 1)));
            let fret = if open { 0.0 } else { -1.0 };
            g.event(&GtrEvent::Fret { s: o as u8, fret, how: crate::guitar::FretMove::Place });
        }
        let h = (-12.0 * (1.0 - 1.0 / n as f64).log2()) as f32;
        pluck_on_time(&mut g, &GtrEvent::Pluck { s: (s - 1) as u8, vel: 0.6, up: false, dead: false, harm: Some(h), palm: 0.0, stroke: Default::default() });
        let x: Vec<f64> = (0..(len * SR) as usize).map(|_| g.render().0 as f64).collect();
        let k = n as f64;
        let want = k * f1 * ((1.0 + b * k * k) / (1.0 + b)).sqrt();
        let (got, raw, weighted) = heard(&x, SR, 0.15, want)?;
        Ok((want, got, raw, weighted))
    }

    /// Every natural harmonic, modes 2 to 7 on all six strings: (string, mode,
    /// want, got, raw margin, weighted margin), as `harmonic_case`. With the
    /// others open, the `SYMPATHETIC` cases are played as a player plays
    /// them, their rival string damped.
    fn harmonic_table(preset: Preset, finger: bool, others_free: bool) -> Result<Vec<(usize, usize, f64, f64, f64, f64)>, String> {
        let mut out = Vec::new();
        for s in 1..=STRINGS {
            for n in 2..=7 {
                let muted: Vec<usize> = SYMPATHETIC
                    .iter()
                    .filter(|c| others_free && c.0 == preset && c.1 == finger && c.2 == s && c.3 == n)
                    .flat_map(|c| c.4.iter().copied())
                    .collect();
                let (want, got, raw, weighted) = harmonic_case(preset, finger, s, n, others_free, &muted)?;
                out.push((s, n, want, got, raw, weighted));
            }
        }
        Ok(out)
    }

    /// Two harmonic lines, as written plus
    /// the damping a player gives them (the strings the line does not play
    /// held muted, `damp=`; the G muted as the B's harmonic sounds), on a
    /// nylon guitar played with the fingers: per line, each note's (token,
    /// want Hz, got Hz, raw margin, weighted margin), heard 0.15-0.83 s after
    /// it starts. want: the partial of the mode the touch sounds.
    ///
    /// Measured with the room off (bus reverb_wet 0, no reverb_send), as the
    /// 288 single-note cases are: the test is about the instrument. The
    /// songs send 0.2 to the reverb, and the bus reverb is on by default; the
    /// room sustains the body's knock (its ~205 Hz mode, gone from the dry
    /// guitar within ~0.1 s) for its 1.5 s T60, and in a full-mix FFT that
    /// tail can stand beside, or over, a soft high harmonic.
    fn harmonic_songs() -> Result<Vec<(String, Vec<(String, f64, f64, f64, f64)>)>, String> {
        let preset = Preset::Nylon;
        let scale = preset.neck().scale;
        let mut out = Vec::new();
        for (line, toks) in [
            ("damp=e,B,D,A 3/12*:3 3/7*:3 3/5*:3 3/2.67*:4 6/2.67*:4", vec![("3/12*", 0.0), ("3/7*", 3.0), ("3/5*", 6.0), ("3/2.67*", 9.0), ("6/2.67*", 13.0)]),
            ("damp=e,D,A,E 3*7:4 3*5:4 2*7!G:4", vec![("3*7", 0.0), ("3*5", 4.0), ("2*7", 8.0)]),
        ] {
            let text = format!("bpm 60\nautomate reverb_wet\n0\ntrack t guitar=nylon vel=0.6 gtr_finger=1\n{line}\n");
            let song = crate::song::parse_song_text(&text)?;
            let x: Vec<f64> = crate::song::render_offline(&song, SR as f32).map(|f| 0.5 * (f.0 + f.1) as f64).collect();
            let mut rows = Vec::new();
            for (tok, t) in toks {
                let s: usize = tok[..1].parse().unwrap();
                // the touch, m from the saddle: over the fret, or at 1/N from the nut
                let xt = match tok.split_once('/') {
                    Some((_, f)) => scale * 2f64.powf(-f.trim_end_matches('*').parse::<f64>().unwrap() / 12.0),
                    None => scale * (1.0 - 1.0 / tok[2..].parse::<f64>().unwrap()),
                };
                let n = crate::guitar::instrument::sounded_mode(xt, scale) as f64;
                let f1 = midi_hz(standard()[s - 1] as f64);
                let b = crate::guitar::string::inharmonicity(&preset.strings()[s - 1], scale, f1);
                let want = n * f1 * ((1.0 + b * n * n) / (1.0 + b)).sqrt();
                let (got, raw, weighted) = heard(&x, SR, t + 0.15, want)?;
                rows.push((tok.to_string(), want, got, raw, weighted));
            }
            out.push((line.to_string(), rows));
        }
        Ok(out)
    }

    /// A fret change on one string under the plectrum: the fretting hand
    /// leaves the old note ahead of the pick (LH_LEAD_S, as the recording's
    /// fingerpicker does), so 15-35 ms before the pick the old note has
    /// stopped where a re-pick at the same fret lets it ring, and the new
    /// note then sounds as it does from rest.
    #[test]
    fn a_fret_change_leaves_the_old_note_first() {
        let sr = super::SR;
        let render = |first: Option<f32>, second: f32| -> Vec<f64> {
            let mut text = String::from(
                "bpm 60\nautomate reverb_wet\n0\ntrack g guitar=steel tune=B1+36c,F#2+37c,B2+38c,F#3+41c,B3+38.5c,D#4+35c \
                 gauge6=pb070 gtr_human=0 gtr_finger=0\n",
            );
            if let Some(f) = first {
                text += &format!(">1 1/{f}:1L@0.6 ");
            }
            text += &format!(">1.5 1/{second}:1L@0.6\n");
            let song = crate::song::parse_song_text(&text).expect("fret change song");
            crate::song::render_offline(&song, sr as f32).map(|f| f.0 as f64).take((1.7 * sr) as usize).collect()
        };
        // the level at one frequency over [a, b) s, dB
        let at = |x: &[f64], hz: f64, a: f64, b: f64| -> f64 {
            let (i0, i1) = ((a * sr) as usize, (b * sr) as usize);
            let n = (i1 - i0) as f64;
            let w = 2.0 * std::f64::consts::PI * hz / sr;
            let (mut re, mut im) = (0.0, 0.0);
            for (k, v) in x[i0..i1].iter().enumerate() {
                let h = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / n).cos();
                re += v * h * (w * k as f64).cos();
                im -= v * h * (w * k as f64).sin();
            }
            20.0 * ((re * re + im * im).sqrt() + 1e-30).log10()
        };
        let (f5, f3) = (super::midi_hz(63.35 + 5.0), super::midi_hz(63.35 + 3.0));
        let change = render(Some(5.0), 3.0);
        let same = render(Some(5.0), 5.0);
        let fresh = render(None, 3.0);
        let (old_c, old_s) = (at(&change[..], f5, 1.465, 1.485), at(&same[..], f5, 1.465, 1.485));
        let (new_c, new_f) = (at(&change[..], f3, 1.52, 1.62), at(&fresh[..], f3, 1.52, 1.62));
        println!("old note 15-35 ms before the pick: {:+.1} dB against a same-fret re-pick; new note {:+.1} dB against a pick from rest", old_c - old_s, new_c - new_f);
        assert!(old_s - old_c > 10.0, "the old note still rings: {old_c:.1} vs {old_s:.1} dB");
        assert!((new_c - new_f).abs() < 1.5, "the new note is not whole: {new_c:.1} vs {new_f:.1} dB");
    }

    /// A damped note (no L) and then a new pick on the same string: the new
    /// pick sounds as it does from rest, 20 ms to 0.5 s after the note ends,
    /// plectrum and fingertip, a fretted note to a lower fret on string 1
    /// and to the open string on string 6. (The resting finger used to fade
    /// off over 3 ms from the push's start, so a plectrum's 1.5 ms push left
    /// it on the string: -3.7 dB on the fundamental, -9.5 on h2.)
    #[test]
    fn a_damped_note_leaves_the_next_pick_whole() {
        let (preset, tuning) = (Preset::Steel, [63.35f64, 59.385, 54.41, 47.38, 42.37, 35.36]);
        let strings = preset.strings_with(super::super::presets::Gauge6::Pb070);
        let mut bad = Vec::new();
        for finger in [false, true] {
            for (s, fa, fb) in [(1usize, 5.0f32, 3.0f32), (6, 5.0, 0.0)] {
                let f1 = super::midi_hz(tuning[s - 1] + fb as f64);
                let b = super::super::string::inharmonicity(&strings[s - 1], preset.neck().scale * 2f64.powf(-fb as f64 / 12.0), f1);
                for gap in [0.02, 0.05, 0.115, 0.25, 0.5] {
                    let t2 = 1.5 + gap;
                    let both = damped_then_pick(finger, s, Some(fa), fb, t2);
                    let once = damped_then_pick(finger, s, None, fb, t2);
                    let (a, c) = (partials_db(&both, t2 + 0.01, f1, b), partials_db(&once, t2 + 0.01, f1, b));
                    println!("finger {finger} s{s} f{fa}->f{fb} gap {gap}: h1 {:+.2} h2 {:+.2} dB", a[0] - c[0], a[1] - c[1]);
                    if (a[0] - c[0]).abs() > 1.5 || a[1] - c[1] < -2.0 {
                        bad.push(format!("finger {finger} s{s} f{fa}->f{fb} gap {gap}: h1 {:+.1} h2 {:+.1} dB", a[0] - c[0], a[1] - c[1]));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "the pick after a damped note is not whole:\n{}", bad.join("\n"));
    }

    /// Re-picking a ringing open string. With the fingertip the push (100 ms,
    /// the pad on the string) stops the old motion: the new note is the same
    /// pick from rest. With a plectrum (1.5 ms) the old motion runs on and
    /// the new pick adds to it, nothing subtracted or reset: at one moment the
    /// two may cancel or add (the old wave's phase), and over picks landing at
    /// six moments the fundamental's mean energy is the two picks' energies
    /// summed (rendered apart), within 3 dB.
    #[test]
    fn a_repick_adds_to_the_ringing_string() {
        let (preset, tuning) = (Preset::Steel, [63.35f64, 59.385, 54.41, 47.38, 42.37, 35.36]);
        let strings = preset.strings_with(super::super::presets::Gauge6::Pb070);
        let p = |db: f64| 10f64.powf(db / 10.0);
        let mut bad = Vec::new();
        for s in [6usize, 5, 4, 2] {
            let f1 = super::midi_hz(tuning[s - 1]);
            let b = super::super::string::inharmonicity(&strings[s - 1], preset.neck().scale, f1);
            for gap in [0.5, 0.75, 1.0] {
                let twice = repluck_render(preset, true, s, 0.7, 0.6, gap);
                let once = repluck_render(preset, true, s, 0.0, 0.6, gap);
                let (a, c) = (partials_db(&twice, gap + 0.01, f1, b), partials_db(&once, gap + 0.01, f1, b));
                if (a[0] - c[0]).abs() > 0.5 {
                    bad.push(format!("finger s{s} gap {gap}: h1 {:+.2} dB re from rest", a[0] - c[0]));
                }
            }
            let (mut e_twice, mut e_sum) = (0.0, 0.0);
            for gap in [0.5, 0.6, 0.7, 0.8, 0.9, 1.0] {
                let at = |v1: f32, v2: f32| partials_db(&repluck_render(preset, false, s, v1, v2, gap), gap + 0.01, f1, b)[0];
                e_twice += p(at(0.7, 0.6));
                e_sum += p(at(0.7, 0.0)) + p(at(0.0, 0.6));
            }
            let r = 10.0 * (e_twice / e_sum).log10();
            println!("pick s{s}: re-picked fundamental's mean energy {r:+.2} dB re the two picks' summed");
            if r.abs() > 3.0 {
                bad.push(format!("pick s{s}: re-picked fundamental's mean energy {r:+.1} dB re the two picks' summed"));
            }
        }
        assert!(bad.is_empty(), "re-pick:\n{}", bad.join("\n"));
    }

    /// A nail lets the string go like a plectrum's edge: with the finger's
    /// push, angle and force unchanged, a hard edge's quick, narrow release
    /// (`gtr_edge=0`) keeps the upper partials that the flesh's slower,
    /// wider one (the finger's own edge, unset) rounds off, and leaves the
    /// fundamental as it was.
    #[test]
    fn a_nail_lets_go_like_a_pick() {
        let preset = Preset::Steel;
        let f1 = super::midi_hz(64.0);
        let b = super::super::string::inharmonicity(&preset.strings()[0], preset.neck().scale, f1);
        let render = |opts: &str| -> Vec<f64> {
            // the string set high over the frets (gtr_action=3): a hard pull
            // away from the top swings back onto the top frets, and their
            // buzz fills the upper partials whatever the edge
            let text = format!("bpm 60\nautomate reverb_wet\n0\ntrack g guitar=steel gtr_finger=1 gtr_human=0 gtr_action=3 {opts}\n>1.0 1/0:2L@0.5\n");
            let song = crate::song::parse_song_text(&text).unwrap();
            crate::song::render_offline(&song, super::SR as f32).map(|f| 0.5 * (f.0 + f.1) as f64).collect()
        };
        // partial k over 100 ms from 10 ms after the release, dB
        let level = |x: &[f64], k: f64| -> f64 {
            let (i0, n) = ((1.01 * super::SR) as usize, (0.1 * super::SR) as usize);
            let seg = &x[i0..i0 + n];
            let fk = k * f1 * ((1.0 + b * k * k) / (1.0 + b)).sqrt();
            let w = 2.0 * std::f64::consts::PI * fk / super::SR;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, v) in seg.iter().enumerate() {
                let h = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
                re += v * h * (w * i as f64).cos();
                im -= v * h * (w * i as f64).sin();
            }
            10.0 * (re * re + im * im + 1e-30).log10()
        };
        let (flesh, nail) = (render(""), render("gtr_edge=0"));
        let low = level(&nail, 1.0) - level(&flesh, 1.0);
        let high = (12..=18).map(|k| level(&nail, k as f64) - level(&flesh, k as f64)).sum::<f64>() / 7.0;
        println!("nail re flesh: partial 1 {low:+.1} dB, partials 12-18 {high:+.1} dB");
        assert!(low.abs() < 1.5, "a nail moved the fundamental {low:+.1} dB");
        assert!(high > 6.0, "a nail kept the upper partials only {high:+.1} dB over flesh");
    }

    /// Modes 2-7 on all six strings: each harmonic's strongest sound is its
    /// partial, within 20 c.
    fn harmonics_sound(preset: Preset, finger: bool, open: bool) {
        let mut bad = Vec::new();
        for (s, n, want, got, raw, weighted) in harmonic_table(preset, finger, open).unwrap() {
            let c = cents(got, want);
            println!("{s}*{n}: want {want:.1} Hz, got {got:.1} Hz ({c:+.1} c)");
            if c.abs() >= 20.0 {
                bad.push(format!("{s}*{n}: {got:.1} Hz, want {want:.1} ({raw:+.1} dB raw, {weighted:+.1} at 60 phon)"));
            }
        }
        assert!(bad.is_empty(), "harmonics off their partial:\n{}", bad.join("\n"));
    }

    /// Steel and nylon, plectrum and finger, the other strings damped and
    /// open. (Eight tests, so that they run side by side: 36 plucks each.)
    mod harmonics_sound_at_their_nodes {
        use super::{harmonics_sound, Preset::*};

        #[test]
        fn steel_pick() {
            harmonics_sound(Steel, false, false);
        }
        #[test]
        fn steel_pick_others_open() {
            harmonics_sound(Steel, false, true);
        }
        #[test]
        fn steel_finger() {
            harmonics_sound(Steel, true, false);
        }
        #[test]
        fn steel_finger_others_open() {
            harmonics_sound(Steel, true, true);
        }
        #[test]
        fn nylon_pick() {
            harmonics_sound(Nylon, false, false);
        }
        #[test]
        fn nylon_pick_others_open() {
            harmonics_sound(Nylon, false, true);
        }
        #[test]
        fn nylon_finger() {
            harmonics_sound(Nylon, true, false);
        }
        #[test]
        fn nylon_finger_others_open() {
            harmonics_sound(Nylon, true, true);
        }
    }

    /// The harmonics that lose to an open string left ringing still do,
    /// by the verified margin within 3 dB: the realistic behaviour pinned,
    /// so any change to it is seen.
    #[test]
    fn sympathetic_rivals_win_by_their_margin() {
        let mut bad = Vec::new();
        for &(preset, finger, s, n, rival, verified) in &SYMPATHETIC {
            let (want, got, _raw, weighted) = harmonic_case(preset, finger, s, n, true, &[]).unwrap();
            println!("{preset:?} finger {finger} {s}*{n}: got {got:.1} Hz, {weighted:+.1} dB at 60 phon (verified {verified:+.1})");
            if cents(got, want).abs() < 20.0 || (weighted - verified).abs() > 3.0 {
                bad.push(format!(
                    "{preset:?} finger {finger} {s}*{n} against string {}: got {got:.1} Hz (want {want:.1}), {weighted:+.1} dB, verified {verified:+.1}",
                    rival[0]
                ));
            }
        }
        assert!(bad.is_empty(), "sympathetic cases changed:\n{}", bad.join("\n"));
    }

    /// Two harmonic lines, with a player's damping (nylon, fingers, room off):
    /// every note is heard at the partial its touch sounds, within 20 c.
    #[test]
    fn the_harmonic_lines_sound_their_partials() {
        let mut bad = Vec::new();
        for (line, rows) in harmonic_songs().unwrap() {
            for (tok, want, got, raw, weighted) in rows {
                let c = cents(got, want);
                println!("{line}: {tok}: want {want:.1} Hz, got {got:.1} Hz ({c:+.1} c)");
                if c.abs() >= 20.0 {
                    bad.push(format!("{tok} in '{line}': {got:.1} Hz, want {want:.1} ({raw:+.1} dB raw, {weighted:+.1} at 60 phon)"));
                }
            }
        }
        assert!(bad.is_empty(), "harmonics off their partial:\n{}", bad.join("\n"));
    }

    /// A string tuned in cents (`tune=...+40c`) sounds that many cents
    /// off the tempered note, played from a song.
    #[test]
    fn cents_in_tune_move_the_pitch() {
        let song = crate::song::parse_song_text(
            "bpm 60\ntrack g guitar tune=standard+40c gtr_human=0\n1/0:2\n",
        )
        .unwrap();
        let x: Vec<f64> = crate::song::render_offline(&song, SR as f32).map(|f| 0.5 * (f.0 + f.1) as f64).collect();
        let want = super::midi_hz(64.4);
        let got = super::strongest(&x, SR, want, 0.02, 0.5, 1.9).expect("a peak near E4+40c");
        let c = super::cents(got, want);
        assert!(c.abs() < 8.0, "open e tuned +40c: {got:.2} Hz, {c:+.1} c from {want:.2}");
    }

    /// gauge6=pb070 (D'Addario's .070 baritone low B, built from chart data,
    /// nothing fitted) strung to B1+33c: its partials 1-13, read off a
    /// render, give the stiffness the string's own numbers predict, inside
    /// the range measured on clean open-B1 plucks of a real guitar in open B
    /// (B ~1.9e-4 from partials 1/7/11/13; 1.5-2.3e-4 allows that reading's
    /// scatter). The set's own low E tuned down to B1 reads well below it.
    #[test]
    fn gauge6_pb070_is_the_stiff_low_b() {
        let mut got = Vec::new();
        for g6 in ["set", "pb070"] {
            let song = crate::song::parse_song_text(&format!(
                "bpm 60\nautomate reverb_wet\n0\ntrack g guitar=steel gauge6={g6} \
                 tune=B1+33c,F#2+37c,B2+38c,F#3+41c,B3+38c,D#4+35c gtr_finger=1 gtr_human=0\n6/0:4@0.7\n"
            ))
            .unwrap();
            let x: Vec<f32> = crate::song::render_offline(&song, SR as f32).map(|f| 0.5 * (f.0 + f.1)).collect();
            let f1 = super::midi_hz(35.33);
            let mut parts = Vec::new();
            for k in 1..=13 {
                let k = k as f64;
                if let Some((f, _)) = super::partial(&x, SR, k * f1 * (1.0 + 0.5 * 1.5e-4 * k * k), 0.01, 0.6, 2.6) {
                    parts.push((k, f));
                }
            }
            assert!(parts.len() >= 10, "gauge6={g6}: only {} partials found", parts.len());
            let (f0, b) = super::fit_b(&parts);
            let spec = crate::guitar::presets::Gauge6::from_name(g6).unwrap();
            let phys = Preset::Steel.strings_with(spec)[5];
            // the string sounds nut to saddle, and the saddle sits behind the scale length (intonation)
            let neck = Preset::Steel.neck();
            let open_len = neck.scale + crate::guitar::string::saddle_setback(&phys, &neck, 5);
            let want = crate::guitar::string::inharmonicity(&phys, open_len, f0);
            println!("gauge6={g6}: f0 {f0:.2} Hz, B {b:.3e} (string's own {want:.3e}), mu {:.2} g/m", phys.mu * 1e3);
            assert!((b / want - 1.0).abs() < 0.15, "gauge6={g6}: B {b:.3e} read, {want:.3e} predicted");
            assert!(super::cents(f0, f1).abs() < 5.0, "gauge6={g6}: f0 {f0:.2} Hz, want {f1:.2}");
            got.push(b);
        }
        assert!(got[0] < 1.3e-4, "the set's low E at B1: B {:.3e}", got[0]);
        assert!((1.5e-4..2.3e-4).contains(&got[1]), "pb070 at B1: B {:.3e}, measured 1.9e-4", got[1]);
    }

    /// gauge6= is parsed on guitar tracks only, by name, steel only.
    #[test]
    fn gauge6_names_and_errors() {
        let ok = crate::song::parse_song_text("track g guitar=steel gauge6=pb070\n6/0:1\n");
        assert!(ok.is_ok(), "{:?}", ok.err());
        for (text, msg) in [
            ("track g guitar=steel gauge6=pb999\n6/0:1\n", "the low strings are"),
            ("track g guitar=nylon gauge6=pb070\n6/0:1\n", "steel string"),
            ("track g gauge6=pb070\nC4\n", "belong to a guitar"),
        ] {
            let e = crate::song::parse_song_text(text).err().unwrap_or_default();
            assert!(e.contains(msg), "{text:?}: error {e:?}, want {msg:?}");
        }
    }

    /// Every pluck a song sends ahead lets go on its beat (to the sample),
    /// strums' first strings included, the push before it as long as the
    /// picking hand takes (finger or pick) unless the string's last pluck
    /// leaves less room; and the song's notes, strums and length are
    /// where they were.
    /// `gtr_push` sets how long the hand holds the string before it lets
    /// go, whatever gtr_finger is; 0 leaves it to gtr_finger; it still lets
    /// go on the beat.
    #[test]
    fn gtr_push_sets_the_stroke_length() {
        use super::super::instrument::FINGER_ONSET_S;
        use crate::guitar::GtrEvent;
        use crate::song::Param;
        for (push, want) in [(0.02f32, 0.02f64), (0.0, 0.6 * FINGER_ONSET_S + 0.4 * 0.0015)] {
            let spec = crate::guitar::GuitarSpec { preset: Preset::Steel, tuning: super::standard(), capo: 0, gauge6: Default::default(), mics: None, human: Default::default(), body_size: 1.0 };
            let mut g = crate::guitar::GuitarInstrument::new(&spec, SR as f32);
            g.set_param(Param::GtrFinger, 0.6);
            g.set_param(Param::GtrPush, push);
            g.event_ahead(&GtrEvent::pluck(3, 0.7), super::super::LEAD_S);
            for _ in 0..(0.2 * SR) as usize {
                g.render();
            }
            let (_, start, release) = g.log[0];
            let held = (release - start) as f64 / SR;
            assert!((held - want).abs() < 1.5 / SR, "push {push}: held {held} s, want {want}");
            assert_eq!(release, (super::super::LEAD_S * SR).round() as u64, "lets go on the beat");
        }
    }

    #[test]
    fn plucks_let_go_on_the_beat() {
        use super::super::instrument::{FINGER_ONSET_S, PICK_ONSET_S};
        use crate::guitar::GtrEvent;
        for (finger, onset) in [(1.0, FINGER_ONSET_S), (0.0, PICK_ONSET_S)] {
            let text = format!(
                "bpm 90\ntrack g guitar=nylon gtr_finger={finger}\nR:1 2/0:1 2/3:0.5 3/2:0.5 1/0 4/2:0.25 4/4:0.25 Am:2 2*7:1\n"
            );
            let song = crate::song::parse_song_text(&text).unwrap();
            let spec = crate::guitar::GuitarSpec { preset: Preset::Nylon, tuning: super::standard(), capo: 0, gauge6: Default::default(), mics: None, human: Default::default(), body_size: 1.0 };
            let mut g = crate::guitar::GuitarInstrument::new(&spec, SR as f32);
            // the song's beats for each pluck, and each strum's first string
            let mut beats: Vec<u64> = Vec::new();
            let mut next = 0;
            let end = song.events.iter().map(|e| e.at()).fold(0.0, f64::max) + 0.5;
            for i in 0..(end * SR) as usize {
                let t = i as f64 / SR;
                while next < song.events.len() && song.events[next].time <= t {
                    let e = &song.events[next];
                    match &e.kind {
                        crate::song::EventKind::Guitar { ev, ahead, .. } => {
                            if matches!(ev, GtrEvent::Pluck { .. } | GtrEvent::Strum { .. }) {
                                assert!((ahead - super::super::LEAD_S).abs() < 1e-9, "sent {ahead} s ahead");
                                beats.push((e.at() * SR).ceil() as u64);
                            }
                            g.event_ahead(ev, *ahead);
                        }
                        crate::song::EventKind::Param { param, value, .. } => {
                            g.set_param(*param, *value);
                        }
                        _ => {}
                    }
                    next += 1;
                }
                g.render();
            }
            let log = g.log.clone();
            // a strum's first string lets go on its beat, the rest after it
            let mut firsts = Vec::new();
            for &b in &beats {
                let first = log.iter().filter(|p| p.2 + 1 >= b).map(|p| p.2).min().unwrap_or_else(|| {
                    panic!("finger {finger}: nothing lets go at or after sample {b}; beats {beats:?}, plucks (string, push, release) {log:?}")
                });
                firsts.push(first);
            }
            for (&b, &r) in beats.iter().zip(&firsts) {
                assert!(r.abs_diff(b) <= 1, "finger {finger}: a pluck due at sample {b} let go at {r}");
            }
            // the push: the hand's whole onset unless the string's last
            // pluck left less room
            let n = (onset * SR).round() as u64;
            let mut full = 0;
            for (i, &(s, start, release)) in log.iter().enumerate() {
                let prev = log[..i].iter().filter(|p| p.0 == s).map(|p| p.2).max();
                let room = prev.map_or(u64::MAX, |r| start.saturating_sub(r));
                if release - start == n {
                    full += 1;
                } else {
                    assert!(room <= 2, "finger {finger}: string {s} pushed {} samples, not {n}, with room", release - start);
                }
            }
            assert!(full >= beats.len(), "finger {finger}: {full} full pushes of {} plucks", log.len());
        }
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

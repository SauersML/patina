// src/tune/cli.rs
//
// `patina tune`: the vocal tuner's readback, so an agent can see what it
// is working with and check what it did.
//
//   patina tune take.wav                       the notes the tuner hears
//   patina tune take.wav scale=A:minor --out fixed.wav
//                                              tune it, print before/after
//   patina tune song.song [--track lead]       every vocal track: its notes
//                                              (numbered for `tune` lines),
//                                              before/after and the checks

use super::follow::Take;
use super::{
    analyze, check, chords, correct, mono_of, note_table, parse_grid, plan, Corrected, NoteSettings,
    Request, Scale,
};

pub const USAGE: &str = "\
patina tune: read back and check vocal pitch and timing correction

USAGE:
    patina tune <take.wav> [options...]      list the notes the tuner hears; with
                                             any correction option, tune the take
                                             and print before/after and checks
    patina tune <song.song> [--track NAME]   every vocal= or chords= track of
                                             a song: its notes, before/after,
                                             checks

TAKE OPTIONS (the track line's, applied to every note):
    scale=A:minor  correct=0..1  pitch=E4|+1|-30c|keep  drift=0..1
    vibrato=0..1  transition=MS  formant=SEMIS  note_gain=DB|off
    --edit \"LINE\"       a song's `tune` line without the track (repeatable):
                        --edit \"cut @1.42s\" --edit \"@1.6s pitch=E4\"
    --chords            several notes at once (a song's `chords=` track):
                        --edit \"chord @1.42s E2,B2,E3,G#3\" --edit \"@1.42s:G#3 pitch=G3\"
    --bpm N --at BEAT   print note starts as beats of a song at N bpm
    grid=BEATS timing=0..1   move onsets to the grid (needs --bpm)
    follow=LEAD.wav     lay the words onto another take's; both start together

OUTPUT:
    --out PATH     write the tuned take (a song: PATH-<track>.wav per track)
    --curve        print the pitch curve every 20 ms: sung, target, result
    --render PATH  (a song) the tuned vocal tracks alone on the song's clock,
                   dry and at the take's own level: no master reverb, tape,
                   normalization or tail, so the tuning is judged alone
                   (`patina --play x.song --render` is the full mix)
    --no-check     skip re-tracking the result (faster)
";

/// Write stereo float32 WAV.
pub fn write_wav(path: &str, left: &[f32], right: &[f32], rate: u32) -> Result<(), String> {
    use std::io::Write;
    let n = left.len().min(right.len());
    let data = (n * 8) as u32;
    let mut b: Vec<u8> = Vec::with_capacity(44 + n * 8);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 8).to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        b.extend_from_slice(&left[i].to_le_bytes());
        b.extend_from_slice(&right[i].to_le_bytes());
    }
    let mut f = std::fs::File::create(path).map_err(|e| format!("{}: {}", path, e))?;
    f.write_all(&b).map_err(|e| format!("{}: {}", path, e))
}

/// Say what was written, and where it starts if that is not where the take
/// does.
fn wrote(path: &str, cor: &Corrected, rate: u32) {
    if cor.lead > 0 {
        let lead = cor.lead as f64 / rate.max(1) as f64;
        println!("wrote {} (it starts {:.3} s before the take)", path, lead);
    } else {
        println!("wrote {}", path);
    }
}

pub fn cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return if args.is_empty() {
            Err("tune needs a take (.wav) or a song".into())
        } else {
            Ok(())
        };
    }
    let input = &args[0];
    let mut out: Option<String> = None;
    let mut track: Option<String> = None;
    let mut curve = false;
    let mut dry: Option<String> = None;
    let mut checks = true;
    let mut bpm: Option<f64> = None;
    let mut at = 0.0f64;
    let mut req = Request {
        chords: args.iter().any(|a| a == "--chords"),
        ..Default::default()
    };
    let mut asked = false;
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        let value = |i: usize| {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{a} needs a value"))
        };
        match a {
            "--out" => {
                out = Some(value(i)?);
                i += 1;
            }
            "--track" => {
                track = Some(value(i)?);
                i += 1;
            }
            "--bpm" => {
                bpm = Some(
                    value(i)?
                        .parse()
                        .map_err(|_| "--bpm needs a number".to_string())?,
                );
                i += 1;
            }
            "--at" => {
                at = value(i)?
                    .parse()
                    .map_err(|_| "--at needs a beat".to_string())?;
                i += 1;
            }
            "--render" => {
                dry = Some(value(i)?);
                i += 1;
            }
            "--edit" => {
                req.read_line(&value(i)?)?;
                asked = true;
                i += 1;
            }
            "--chords" => {}
            "--curve" => curve = true,
            "--no-check" => checks = false,
            _ => {
                if let Some(v) = a.strip_prefix("scale=") {
                    req.scale = Some(Scale::parse(v)?);
                    asked = true;
                } else if let Some(v) = a.strip_prefix("grid=") {
                    req.grid = Some(parse_grid(v)?);
                    asked = true;
                } else if let Some(v) = a.strip_prefix("follow=") {
                    req.follow = Some(v.to_string());
                    asked = true;
                } else if let Some(v) = a.strip_prefix("timing=") {
                    let t = v.parse::<f64>().ok().filter(|t| (0.0..=1.0).contains(t));
                    req.timing = Some(t.ok_or("timing= is 0..1")?);
                } else if NoteSettings::parse_option(&mut req.defaults, a)? {
                    asked = true;
                } else {
                    return Err(format!("tune: unknown option '{}' (patina tune --help)", a));
                }
            }
        }
        i += 1;
    }
    if input.ends_with(".wav") {
        let take = crate::sampler::load_wav_stereo(input)?;
        if req.chords {
            let (an, cor) = chords::take::tune(&take, &req)?;
            for w in &cor.warnings {
                eprintln!("warning: {}", w);
            }
            print!("{}", chords::take::report(&an, &cor));
            if let Some(path) = out {
                write_wav(&path, &cor.left, &cor.right, take.rate)?;
                wrote(&path, &cor, take.rate);
            }
            return Ok(());
        }
        let mono = mono_of(&take.left, &take.right);
        let mut an = analyze(&mono, take.rate);
        an.cut(&req.cuts);
        println!(
            "{}: {} Hz, {:.2} s, {} notes",
            input,
            take.rate,
            take.frames() as f64 / take.rate as f64,
            an.notes.len()
        );
        let beat = bpm.map(|b| move |t: f64| at + t * b / 60.0);
        let beat_ref: Option<&dyn Fn(f64) -> f64> = beat.as_ref().map(|f| f as &dyn Fn(f64) -> f64);
        print!("{}", note_table(&an, beat_ref));
        if let Some(path) = &req.follow {
            let lead = crate::sampler::load_wav_stereo(path)?;
            let (rate, lead) = (lead.rate, mono_of(&lead.left, &lead.right));
            an.follow(&mono, Take { mono: &lead, an: &analyze(&lead, rate), from: 0.0 }, req.timing.unwrap_or(1.0));
            print!("\n{}", an.follow.table());
        }
        if !asked && out.is_none() {
            return Ok(());
        }
        let spb = bpm.map_or(0.5, |b| 60.0 / b);
        if req.grid.is_some() && !bpm.map_or(false, |b| b > 0.0) {
            return Err("grid= needs the song's tempo: --bpm N (and --at BEAT)".into());
        }
        let secs = take.frames() as f64 / take.rate as f64;
        req.set_grid(at, secs, &|beat| (beat - at) * spb);
        let (plans, warnings) = plan(&an, &req, &|_| spb);
        for w in warnings {
            eprintln!("warning: {}", w);
        }
        let cor = correct(&take.left, &take.right, &an, &plans);
        if checks {
            let c = check::run(&an, &cor, &take.left, &take.right);
            println!();
            let beat = bpm.map(|b| move |t: f64| at + t * b / 60.0);
            let beat_ref: Option<&dyn Fn(f64) -> f64> =
                beat.as_ref().map(|f| f as &dyn Fn(f64) -> f64);
            print!("{}", check::report(&c, beat_ref));
            if curve {
                print!("{}", check::curve(&an, &cor, &c, 4));
            }
        }
        if let Some(path) = out {
            write_wav(&path, &cor.left, &cor.right, take.rate)?;
            wrote(&path, &cor, take.rate);
        }
        return Ok(());
    }
    let song = crate::song::load_song(input)?;
    if song.vocals.is_empty() {
        return Err(format!("{}: no `track NAME vocal=take.wav` (or chords=) lines", input));
    }
    if let Some(path) = &dry {
        // every tuned take laid on the song's clock at its own rate and level
        let rate = song
            .vocals
            .iter()
            .find_map(|v| v.result.as_ref().map(|r| r.take.rate))
            .unwrap_or(48000);
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
        for v in &song.vocals {
            if track.as_ref().map_or(false, |t| t != &v.track) {
                continue;
            }
            let Some(res) = &v.result else { continue };
            if res.take.rate != rate {
                return Err(format!(
                    "--render: {} {} is at {} Hz, another at {} Hz",
                    v.kind(), v.track, res.take.rate, rate
                ));
            }
            let at = (v.at_s * rate as f64).round() as usize;
            // the part before the song is not heard there either
            let cut = res.corrected.lead.saturating_sub(at).min(res.corrected.left.len());
            let at = at.saturating_sub(res.corrected.lead);
            let need = at + res.corrected.left.len() - cut;
            if l.len() < need {
                l.resize(need, 0.0);
                r.resize(need, 0.0);
            }
            for (i, (a, b)) in res.corrected.left[cut..]
                .iter()
                .zip(&res.corrected.right[cut..])
                .enumerate()
            {
                l[at + i] += a;
                r[at + i] += b;
            }
        }
        write_wav(path, &l, &r, rate)?;
        println!("wrote {} (the tuned takes alone, dry)", path);
    }
    for v in &song.vocals {
        if track.as_ref().map_or(false, |t| t != &v.track) {
            continue;
        }
        let Some(r) = &v.result else { continue };
        let an = &r.analysis;
        println!(
            "{} {}: {} at beat {} ({:.3} s), {} notes{}",
            v.kind(),
            v.track,
            v.path,
            v.at_beat,
            v.at_s,
            an.notes.len(),
            if v.request.melody.is_empty() {
                String::new()
            } else {
                format!(", {} written notes", v.request.melody.len())
            }
        );
        let beat = |t: f64| v.beat_of(v.at_s + t);
        if v.request.chords {
            print!("{}", chords::take::report(an, &r.corrected));
        } else {
            print!("{}", note_table(an, Some(&beat)));
        }
        if let Some(lead) = &v.request.follow {
            print!("\nfollows {}\n{}", lead, an.follow.table());
        }
        if checks && !v.request.chords {
            let c = check::run(an, &r.corrected, &r.take.left, &r.take.right);
            println!();
            print!("{}", check::report(&c, Some(&beat)));
            if curve {
                print!("{}", check::curve(an, &r.corrected, &c, 4));
            }
        }
        if let Some(prefix) = &out {
            let path = format!("{}-{}.wav", prefix.trim_end_matches(".wav"), v.track);
            write_wav(&path, &r.corrected.left, &r.corrected.right, r.take.rate)?;
            wrote(&path, &r.corrected, r.take.rate);
        }
        println!();
    }
    Ok(())
}

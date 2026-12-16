//! Stands in for the host: plays a MIDI file through the code the plug-ins
//! run, one instrument per track, and writes a WAV per track.
//! cargo run --release --features editor --example understudy -- \
//!     SONG.mid OUTDIR "Felt piano:Felt Piano pno_noise=1.2" "Steel guitar:Steel-String Guitar"
//! (track name, colon, a preset of one of the plug-ins, then knobs by their
//! ids; tracks not named are left out)
use std::io::Write;

use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use patina::host_params::{self, Knobs, Wheels};
use patina::stage::{self, PLUGS};

/// As songs are rendered.
const SR: f32 = 48_000.0;
const BLOCK: usize = 512;

type Error = Box<dyn std::error::Error>;

/// Seconds at a tick, for a file's tempo changes (tick, microseconds a beat).
fn seconds(tempos: &[(u64, f64)], ppq: f64, tick: u64) -> f64 {
    let (mut time, mut last, mut tempo) = (0.0, 0, 500_000.0);
    for &(at, next) in tempos.iter().take_while(|(at, _)| *at < tick) {
        time += (at - last) as f64 * tempo;
        (last, tempo) = (at, next);
    }
    (time + (tick - last) as f64 * tempo) / ppq / 1e6
}

fn play(events: &[(f64, MidiMessage)], sound: &str) -> Result<Vec<f32>, Error> {
    let mut words: Vec<&str> = sound.split_whitespace().collect();
    let knobs: Vec<&str> = words.iter().copied().filter(|w| w.contains('=')).collect();
    words.retain(|w| !w.contains('='));
    let name = words.join(" ");
    let at = |p: &&stage::Plug| p.sounds.iter().position(|s| s.preset == name);
    let plug = PLUGS.iter().find(|p| at(p).is_some()).ok_or(format!("no instrument `{name}`"))?;

    let defs = plug.param_defs();
    let start = std::time::Instant::now();
    let mut vm = plug.engine(SR);
    println!("{}: its engine took {:.2} s to build", plug.name, start.elapsed().as_secs_f32());
    let mut values = at(plug).and_then(|n| plug.preset(&defs, n)).ok_or("no such preset")?;
    for knob in knobs {
        let (id, value) = knob.split_once('=').unwrap();
        let i = defs.iter().position(|d| d.id() == id).ok_or(format!("{name} has no `{id}`"))?;
        values[i] = value.parse()?;
    }
    let mut wheels = Wheels::default();
    let mut turned = Knobs::new(&defs);
    turned.turn(&defs, &mut vm, 0, |i| values[i]);

    let end = events.last().map_or(0.0, |e| e.0) + plug.tail_seconds(|_| 0.0) as f64;
    let mut out = Vec::with_capacity((end * SR as f64) as usize * 2);
    let mut next = events.iter().peekable();
    for frame in 0..(end * SR as f64) as usize {
        if frame % BLOCK == 0 {
            turned.turn(&defs, &mut vm, BLOCK, |i| values[i]);
        }
        while let Some((_, message)) = next.next_if(|e| e.0 * SR as f64 <= frame as f64) {
            match *message {
                MidiMessage::NoteOn { key, vel } if vel > 0 => {
                    host_params::note_on(&mut vm, 0, key.as_int(), vel.as_int() as f32 / 127.0)
                }
                MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                    host_params::note_off(&mut vm, 0, key.as_int())
                }
                MidiMessage::Controller { controller, value } => {
                    wheels.control(&mut vm, controller.as_int(), value.as_int() as f32 / 127.0)
                }
                MidiMessage::PitchBend { bend } => wheels.bend(&mut vm, bend.as_f32()),
                _ => {}
            }
        }
        turned.glide(&defs, &mut vm);
        let (l, r) = vm.render_next();
        out.extend([l, r]);
    }
    Ok(out)
}

fn write_wav(path: &str, samples: &[f32]) -> Result<(), Error> {
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let bytes = samples.len() as u32 * 4;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + bytes).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&3u16.to_le_bytes())?; // float
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&(SR as u32).to_le_bytes())?;
    file.write_all(&(SR as u32 * 8).to_le_bytes())?;
    file.write_all(&8u16.to_le_bytes())?;
    file.write_all(&32u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&bytes.to_le_bytes())?;
    for s in samples {
        file.write_all(&s.to_le_bytes())?;
    }
    Ok(file.flush()?)
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [song, dir, parts @ ..] = args.as_slice() else {
        return Err("usage: understudy SONG.mid OUTDIR \"TRACK:INSTRUMENT [knob=value ...]\" ...".into());
    };
    let bytes = std::fs::read(song)?;
    let smf = Smf::parse(&bytes)?;
    let Timing::Metrical(ppq) = smf.header.timing else { return Err("no beats in this file".into()) };
    let ppq = ppq.as_int() as f64;
    let mut tempos = Vec::new();
    for track in &smf.tracks {
        let mut tick = 0;
        for event in track {
            tick += event.delta.as_int() as u64;
            if let TrackEventKind::Meta(MetaMessage::Tempo(us)) = event.kind {
                tempos.push((tick, us.as_int() as f64));
            }
        }
    }
    tempos.sort_by_key(|t| t.0);

    std::fs::create_dir_all(dir)?;
    for part in parts {
        let (name, sound) = part.split_once(':').ok_or(format!("`{part}` has no instrument"))?;
        let (mut events, mut found) = (Vec::new(), false);
        for track in &smf.tracks {
            let named = |e: &midly::TrackEvent| matches!(e.kind, TrackEventKind::Meta(MetaMessage::TrackName(n)) if n == name.as_bytes());
            if !track.iter().any(named) {
                continue;
            }
            found = true;
            let mut tick = 0;
            for event in track {
                tick += event.delta.as_int() as u64;
                if let TrackEventKind::Midi { message, .. } = event.kind {
                    events.push((seconds(&tempos, ppq, tick), message));
                }
            }
        }
        if !found {
            return Err(format!("no track `{name}` in {song}").into());
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let out = play(&events, sound)?;
        let peak = out.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        let path = format!("{dir}/{name}.wav");
        write_wav(&path, &out)?;
        println!("{path}: {} messages, {:.1} s, peak {peak:.3}", events.len(), out.len() as f32 / 2.0 / SR);
    }
    Ok(())
}

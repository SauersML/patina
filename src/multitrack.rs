// `--multitrack <dir>`: a song as files that add up, for mixing it somewhere
// else. One file per track (a group bus stands for its tracks), taken after
// its strip and its fader, and `rooms.wav` with what the effects made of all
// of them. Laid side by side at unity they are what the mix's bus compressor
// hears; that compressor, the tape and whatever follows are left to whoever
// mixes.
//
// (`--render-stems` is the other thing: each track through a whole master
// chain of its own, to hear what it contributes. Those do not add up.)

use crate::pipeline::{Outputs, Pipeline};
use crate::render::{cpu_seconds, print_speed, RenderOptions, SampleFormat, WavFile};
use crate::song::{EventKind, Param, Song};
use crate::voice_manager::MIX_CHANNEL;
use std::io::{Error, ErrorKind, Result};

/// Louder than this, against the mix, and something sounds that no file has.
const MISSING_DB: f64 = -80.0;

/// The files of `song`, or of the part of it `options` keep, into `dir`.
pub fn render_multitrack(mut song: Song, dir: &str, options: &RenderOptions) -> Result<()> {
    let refuse = |why: String| Error::new(ErrorKind::InvalidInput, why);
    if options.lufs.is_some() {
        return Err(refuse("--lufs masters a whole mix (--render); a multitrack is mixed first".into()));
    }
    let cut = options.audition.cut(&mut song).map_err(refuse)?;
    let (start, cpu) = (std::time::Instant::now(), cpu_seconds());
    std::fs::create_dir_all(dir)?;
    let mut parts = parts(&song, cut.heard.as_deref());
    let channels: Vec<u16> = parts.iter().map(|p| p.1).collect();
    let rooms = if parts.iter().any(|p| p.0 == "rooms") { "rooms-and-effects" } else { "rooms" };
    parts.push((rooms.into(), 0));

    let total = crate::song::offline_frames(&song, 48000.0);
    let (skip, n) = cut.frames(total);
    let mut pass = Pipeline::new(
        &song,
        48000.0,
        total,
        options.threads,
        cut.heard.clone(),
        Outputs::Strips(&channels),
        crate::song::card_lanes(),
    );
    let path = |name: &str| format!("{}/{name}.wav", dir.trim_end_matches('/'));
    let mut files = parts.iter().map(|p| WavFile::create(&path(&p.0), n)).collect::<Result<Vec<_>>>()?;
    let mut blocks = vec![Vec::new(); channels.len() + 2];
    let (mut at, mut missing, mut power) = (0, 0.0f64, 0.0f64);
    while at < skip + n && pass.next_block(&mut blocks) {
        let len = blocks[0].len();
        for i in skip.saturating_sub(at).min(len)..(skip + n - at).min(len) {
            let (heard, dry) = (blocks[0][i], blocks[1][i]);
            // The rooms are what the effects changed, not what is left when
            // the tracks are taken out of the mix: a sound without a file
            // would hide in there, and the sum would always look right
            let last = files.len() - 1;
            files[last].push((heard.0 - dry.0, heard.1 - dry.1))?;
            let mut left = (dry.0 as f64, dry.1 as f64);
            for (file, block) in files.iter_mut().zip(&blocks[2..]) {
                file.push(block[i])?;
                left.0 -= block[i].0 as f64;
                left.1 -= block[i].1 as f64;
            }
            missing += left.0 * left.0 + left.1 * left.1;
            power += (heard.0 as f64).powi(2) + (heard.1 as f64).powi(2);
        }
        at += len;
    }
    let (_, steals) = pass.stats();
    for w in crate::song::steal_warnings(&steals, &song.tracks, crate::song::OFFLINE_CARDS) {
        eprintln!("warning: {w}");
    }

    // Integers end at full scale: all files go down together, or they would
    // not add up any more
    let peak = files.iter().fold(0.0f32, |m, f| m.max(f.meter.peak));
    let gain = if options.format != SampleFormat::Float32 && peak > 1.0 { 0.999 / peak } else { 1.0 };
    println!("{:<16} {:>10} {:>10} {:>10}", "file", "peak dBFS", "rms dBFS", "LUFS");
    for (i, (file, part)) in files.into_iter().zip(&parts).enumerate() {
        // (a dither of its own for each, or it would add up in step)
        let (peak, rms, lufs) = file.finish_at(gain, options.format, 0x3171_7AC5 + i as u32)?;
        println!("{:<16} {peak:>10.1} {rms:>10.1} {lufs:>10.1}", part.0);
    }
    if gain < 1.0 {
        println!("Every file is {:.1} dB down, so that the loudest fits", -20.0 * gain.log10());
    }
    let off = 10.0 * (missing / power.max(1e-30)).max(1e-30).log10();
    if off > MISSING_DB {
        eprintln!(
            "warning: something sounds that no file has: their sum is off by {off:.0} dB against the mix"
        );
    } else if peak < 1e-5 {
        println!("This song is silent");
    } else {
        println!("Together they are what the mix's compressor hears, to {off:.0} dB");
    }
    println!("Not in them, because it works on the whole mix: {}", on_the_mix(&song).join(", "));
    if set(&song, |p, v| p == Param::FuzzAmount && v > 0.0) {
        println!("The fuzz hears all tracks at once, so what it adds is in {rooms}.wav");
    }
    print_speed(&format!("{} files of ", parts.len()), n, start, cpu);
    Ok(())
}

/// The files to write: every strip that ends on the mix and is heard. A
/// track on a group bus ends there instead, and the bus on the mix.
fn parts(song: &Song, heard: Option<&[u16]>) -> Vec<(String, u16)> {
    let plays = |c: &u16| heard.map_or(true, |h| h.contains(c));
    let buses = &song.mix.buses;
    // (notes on no track, in a MIDI file, play on the panel)
    let panel = song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { channel: 0, .. }));
    let named = song.tracks.iter().cloned().chain(panel.then(|| ("panel".to_string(), 0)));
    let mut out: Vec<(String, u16)> = Vec::new();
    for (name, c) in named {
        let sounds = match buses.iter().find(|(bus, _)| *bus == c) {
            Some((_, members)) => members.iter().any(plays),
            None => plays(&c),
        };
        let bussed = buses.iter().any(|(_, members)| members.contains(&c));
        if sounds && !bussed && c != MIX_CHANNEL && !out.iter().any(|(_, o)| *o == c) {
            out.push((name, c));
        }
    }
    out
}

/// Does the song turn a knob of the whole mix this way?
fn set(song: &Song, wanted: impl Fn(Param, f32) -> bool) -> bool {
    song.events.iter().any(|e| match e.kind {
        EventKind::Param { param, value, channel: 0 } => wanted(param, value),
        _ => false,
    })
}

/// What this song does to its finished mix, in the engine's order.
fn on_the_mix(song: &Song) -> Vec<&'static str> {
    use Param as P;
    let on = |wanted: fn(P, f32) -> bool| set(song, wanted);
    let all = [
        ("the bus compressor", on(|p, v| p == P::CompIn && v > 0.0)),
        ("the tape", true),
        ("the glitch", on(|p, v| matches!(p, P::Stutter | P::Reverse | P::TapeStop) && v > 0.0)),
        ("the grain cloud", on(|p, v| p == P::Gran && v > 0.0)),
        ("the spectral effects", on(|p, _| p.is_spectral())),
        ("the body", on(|p, _| p.is_body())),
        ("`bus mix`", song.tracks.iter().any(|t| t.1 == MIX_CHANNEL)),
        ("width", on(|p, v| p == P::Width && v != 1.0)),
        ("the output fader", on(|p, v| p == P::Output && v != 1.0)),
        ("the clipper", on(|p, v| p == P::Clip && v > 0.0)),
        ("the limiter", on(|p, v| p == P::Limit && v < 0.0)),
        ("the recording chain", song.recording_chain.is_some()),
    ];
    all.into_iter().filter(|a| a.1).map(|a| a.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(more: &str) -> Song {
        crate::song::parse_song_text(&format!(
            "bpm 150\ntail 0.5\nautomate reverb_wet\n0.3\nautomate comp_in\n1\n\
             track beat kit=909 gain=0.4\nBD CH SD CH\n\
             track low gain=0.5\nA2:2 C3:2\n\
             track high gain=0.5 reverb_send=0.4\nA4:2 C5:2\n\
             bus soft tracks=high gain=0.5\n{more}"
        ))
        .unwrap()
    }

    /// The data of a stereo WAV this module wrote, as numbers.
    fn read(path: &std::path::Path, bytes: usize) -> Vec<f64> {
        let data = std::fs::read(path).unwrap();
        let number = |b: &[u8]| match bytes {
            4 => f32::from_le_bytes(b.try_into().unwrap()) as f64,
            _ => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f64 / 8_388_607.0,
        };
        data[44..].chunks_exact(bytes).map(number).collect()
    }

    /// What the bus compressor hears of a song, from the serial engine.
    fn before_the_compressor(song: &Song) -> Vec<f64> {
        let mut vm = crate::voice_manager::VoiceManager::new(48000.0, crate::song::OFFLINE_CARDS);
        vm.set_solo(None);
        vm.warm_up();
        crate::song::register_part(&mut vm, song, crate::song::Part::Whole);
        crate::song::lead_in(&mut vm, song, 48000.0, crate::song::Part::Whole);
        let mut next = 0;
        let mut out = Vec::new();
        for n in 0..crate::song::offline_frames(song, 48000.0) {
            while next < song.events.len() && song.events[next].time <= n as f64 / 48000.0 {
                crate::song::dispatch(&mut vm, &song.events[next].kind);
                next += 1;
            }
            let desk = vm.desk_next();
            let m = vm.master_effects(desk);
            out.extend([m.left as f64, m.right as f64]);
            vm.master_out(m);
        }
        out
    }

    /// The files on disk, added up, are what the compressor hears: in float,
    /// and at 24 bits to a few of its steps.
    #[test]
    fn the_files_add_up() {
        let want = before_the_compressor(&song(""));
        for (format, bytes, off) in [(SampleFormat::Float32, 4, 1e-5), (SampleFormat::Pcm24, 3, 1e-5)] {
            let dir = std::env::temp_dir().join(format!("patina-multitrack-{}-{bytes}", std::process::id()));
            let options = RenderOptions { format, threads: 3, ..Default::default() };
            render_multitrack(song(""), dir.to_str().unwrap(), &options).unwrap();
            let mut names: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            assert_eq!(names, ["beat.wav", "low.wav", "rooms.wav", "soft.wav"], "the bus stands for `high`");
            let files: Vec<_> = names.iter().map(|n| read(&dir.join(n), bytes)).collect();
            std::fs::remove_dir_all(&dir).unwrap();
            assert!(files.iter().all(|f| f.len() == want.len() && f.iter().any(|x| x.abs() > 1e-3)));
            for (i, w) in want.iter().enumerate() {
                let sum: f64 = files.iter().map(|f| f[i]).sum();
                assert!((sum - w).abs() < off, "{bytes} bytes, sample {i}: {sum} for {w}");
            }
        }
    }

    #[test]
    fn it_says_what_is_left_out() {
        assert_eq!(on_the_mix(&song("")), ["the bus compressor", "the tape"]);
        let more = song("automate limit\n-3\nautomate output\n1 0:4\nbus mix gain=0.8\n");
        let all = ["the bus compressor", "the tape", "`bus mix`", "the output fader", "the limiter"];
        assert_eq!(on_the_mix(&more), all);
    }

    #[test]
    fn a_master_is_not_a_multitrack() {
        let options = RenderOptions { lufs: Some(-14.0), ..Default::default() };
        assert!(render_multitrack(song(""), "/nowhere", &options).is_err());
    }
}

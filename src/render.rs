// Offline song rendering: `patina --play song --render out.wav` bounces a
// song through the full engine faster than realtime and writes a stereo
// 32-bit float WAV — analysis-grade, so even the tape noise floor (well
// below the 16-bit LSB) survives the file format. `--bits 16` writes
// dithered 16-bit PCM instead, for delivery, and `--bits 24` the same at 24.

use std::fs::OpenOptions;
use std::io::{BufWriter, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};

/// Streaming BS.1770 meter at the WAV render rate (48 kHz). Keep four
/// 100 ms energy sums, then one number per overlapping 400 ms block.
/// A one-hour bounce needs ~288 KB of block history instead of 1.38 GB
/// of weighted samples. Block energies retain exact two-stage gating.
#[derive(Default)]
pub(crate) struct Meter {
    filters: [[f64; 8]; 2],
    hop_energy: f64,
    hops: [f64; 4],
    completed_hops: usize,
    frames: usize,
    pub(crate) peak: f32,
    square_sum: f64,
    blocks: Vec<f64>,
}

impl Meter {
    pub(crate) fn push(&mut self, (l, r): (f32, f32)) {
        const B1: [f64; 3] = [1.53512485958697, -2.69169618940638, 1.19839281085285];
        const A1: [f64; 2] = [-1.69065929318241, 0.73248077421585];
        const A2: [f64; 2] = [-1.99004745483398, 0.99007225036621];
        self.peak = self.peak.max(l.abs()).max(r.abs());
        self.square_sum += (l as f64 * l as f64 + r as f64 * r as f64) * 0.5;
        let mut energy = 0.0;
        for (input, state) in [l, r].into_iter().zip(&mut self.filters) {
            let [x1, x2, y1, y2, u1, u2, v1, v2] = *state;
            let x = input as f64;
            let y = B1[0] * x + B1[1] * x1 + B1[2] * x2 - A1[0] * y1 - A1[1] * y2;
            let z = y - 2.0 * u1 + u2 - A2[0] * v1 - A2[1] * v2;
            *state = [x, x1, y, y1, y, u1, z, v1];
            energy += z * z;
        }
        self.hop_energy += energy;
        self.frames += 1;
        if self.frames % 4800 == 0 {
            self.hops[self.completed_hops % 4] = self.hop_energy;
            self.hop_energy = 0.0;
            self.completed_hops += 1;
            if self.completed_hops >= 4 {
                self.blocks.push(self.hops.iter().sum::<f64>() / 19200.0);
            }
        }
    }

    /// (peak dBFS, rms dBFS, LUFS) at `gain`.
    pub(crate) fn levels(&self, gain: f32) -> (f32, f32, f32) {
        let gain_sq = gain as f64 * gain as f64;
        let peak = 20.0 * (self.peak * gain).max(1e-9).log10();
        let rms = 10.0
            * (self.square_sum * gain_sq / self.frames.max(1) as f64)
                .max(1e-18)
                .log10() as f32;
        let loudness = |energy: f64| -0.691 + 10.0 * energy.max(1e-18).log10();
        let (sum, count) = self.blocks.iter().fold((0.0, 0usize), |(sum, n), &m| {
            let m = m * gain_sq;
            if loudness(m) > -70.0 {
                (sum + m, n + 1)
            } else {
                (sum, n)
            }
        });
        if count == 0 {
            return (peak, rms, -70.0);
        }
        let threshold = (loudness(sum / count as f64) - 10.0).max(-70.0);
        let (sum, count) = self.blocks.iter().fold((0.0, 0usize), |(sum, n), &m| {
            let m = m * gain_sq;
            if loudness(m) > threshold {
                (sum + m, n + 1)
            } else {
                (sum, n)
            }
        });
        let lufs = if count == 0 {
            -70.0
        } else {
            loudness(sum / count as f64) as f32
        };
        (peak, rms, lufs)
    }
}

/// What `--render`, `--render-stems` and `--say` write. Float32 is the
/// default: analysis-grade, the tape noise floor survives. Pcm16 is the
/// delivery format, half the size and readable by every tool, and Pcm24
/// what other studios ask for: TPDF dither, applied once after
/// normalization, so the bounce is quantized exactly once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleFormat {
    Float32,
    Pcm24,
    Pcm16,
}

/// One wav per track channel, soloed through the same engine: what each
/// instrument contributed, with its own sends ringing in the shared tanks.
/// Tracks that share a channel (vox tracks, a `kit=<track>` playing an
/// earlier kit track's board) bounce once under the first track's name.
///
/// Stems are NOT normalized — they are measurement files, written at the
/// exact gain the mix hears, and each is reported as a level-table row
/// (peak / RMS / LUFS) so measured mixing needs no hand math.
pub fn render_stems(song: &crate::song::Song, dir: &str, format: SampleFormat) -> Result<()> {
    render_stems_cut(song, dir, format, &Default::default(), default_threads())
}

/// The same for part of a song (`--range`, `--solo`, `--mute`).
pub fn render_stems_with(mut song: crate::song::Song, dir: &str, options: &RenderOptions) -> Result<()> {
    if options.lufs.is_some() {
        let why = "--lufs masters a whole mix (--render); stems keep the level the mix hears";
        return Err(Error::new(ErrorKind::InvalidInput, why));
    }
    say_room(&song);
    let cut = options.audition.cut(&mut song).map_err(|e| Error::new(ErrorKind::InvalidInput, e))?;
    render_stems_cut(&song, dir, options.format, &cut, options.threads)
}

fn render_stems_cut(
    song: &crate::song::Song,
    dir: &str,
    format: SampleFormat,
    cut: &crate::audition::Cut,
    threads: usize,
) -> Result<()> {
    let start = std::time::Instant::now();
    let cpu = cpu_seconds();
    std::fs::create_dir_all(dir)?;
    // One job per strip: every track is its own strip, sample tracks and
    // kit tracks included (each tape slot and each 909 board mixes on its
    // own channel). Sample tracks used to be folded onto the deck's base
    // channel, which a solo matches for slot 0 alone: the first sample
    // track's stem was written and every other sample track silently got
    // none; every kit track used to share one board and one stem.
    let mut jobs: Vec<(String, u16)> = Vec::new();
    for (name, channel) in &song.tracks {
        // (`bus mix` is the whole mix, not a stem; a group bus's stem is
        // its tracks through it)
        if jobs.iter().any(|(_, k)| k == channel)
            || *channel == crate::voice_manager::MIX_CHANNEL
            || cut.heard.as_ref().is_some_and(|h| !h.contains(channel))
        {
            continue;
        }
        jobs.push((name.clone(), *channel));
    }
    // One pass: every track plays once, on one desk, and each strip's output
    // (with its own share of the sends) goes through a master chain of its
    // own (pipeline.rs). A track on a group bus is the exception: its stem
    // goes through the bus's strip alone, a compressor hearing that member
    // and no other, so it is a whole soloed bounce, side by side with the
    // rest.
    let bussed = |c: u16| song.mix.buses.iter().any(|(_, m)| m.contains(&c));
    let tapped: Vec<usize> = (0..jobs.len()).filter(|&i| !bussed(jobs[i].1)).collect();
    let alone: Vec<usize> = (0..jobs.len()).filter(|&i| bussed(jobs[i].1)).collect();
    let path = |name: &str| format!("{}/{}.wav", dir.trim_end_matches('/'), name);
    let mut levels: Vec<(f32, f32, f32)> = vec![Default::default(); jobs.len()];
    let mut song_voices = 0;
    if !tapped.is_empty() {
        let channels: Vec<u16> = tapped.iter().map(|&i| jobs[i].1).collect();
        let total = crate::song::offline_frames(song, 48000.0);
        let (skip, n) = cut.frames(total);
        let mut pass = crate::pipeline::Pipeline::new(
            song,
            48000.0,
            total,
            threads,
            None,
            crate::pipeline::Outputs::Stems(&channels),
            crate::song::card_lanes(),
        );
        let mut files = tapped
            .iter()
            .map(|&i| WavFile::create(&path(&jobs[i].0), n))
            .collect::<Result<Vec<_>>>()?;
        let mut blocks = vec![Vec::new(); channels.len()];
        let mut at = 0;
        while at < skip + n && pass.next_block(&mut blocks) {
            for (file, block) in files.iter_mut().zip(&blocks) {
                let from = skip.saturating_sub(at).min(block.len());
                let to = (skip + n - at).min(block.len());
                for &frame in &block[from..to] {
                    file.push(frame)?;
                }
            }
            at += blocks[0].len();
        }
        for (&i, file) in tapped.iter().zip(files) {
            levels[i] = file.finish(false, format)?;
        }
        let (voices, steals) = pass.stats();
        song_voices = voices;
        for w in crate::song::steal_warnings(&steals, &song.tracks, crate::song::OFFLINE_CARDS) {
            eprintln!("warning: {}", w);
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<Result<(f32, f32, f32, usize)>>>> =
        alone.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads.min(alone.len()) {
            scope.spawn(|| {
                crate::voice_manager::prefer_performance_cores();
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&i) = alone.get(k) else {
                        break;
                    };
                    let one = crate::audition::Cut { heard: Some(vec![jobs[i].1]), ..cut.clone() };
                    let (mut frames, n) = frames_of(song, &one, 1);
                    let out = write_wav(&path(&jobs[i].0), frames.by_ref().take(n), false, format)
                        .map(|(peak, rms, lufs)| (peak, rms, lufs, frames.peak_voices()));
                    // (every pass plays every note and loses the same
                    // voices: one of them says so for the song)
                    if k == 0 && tapped.is_empty() {
                        for w in frames.steal_warnings() {
                            eprintln!("warning: {}", w);
                        }
                    }
                    *results[k].lock().unwrap() = Some(out);
                }
            });
        }
    });
    for (&i, result) in alone.iter().zip(results) {
        let (peak, rms, lufs, voices) = result.into_inner().unwrap().expect("every stem ran")?;
        levels[i] = (peak, rms, lufs);
        song_voices = song_voices.max(voices);
    }
    let mut table: Vec<(String, f32, f32, f32)> = Vec::new();
    for ((name, key), (peak, rms, lufs)) in jobs.iter().zip(levels) {
        println!("stem: {} (channel {})", path(name), key);
        table.push((name.clone(), peak, rms, lufs));
    }
    // (every stem's voices are the whole song's: all of them play)
    println!("peak concurrent voices (whole song): {}/64", song_voices);
    println!(
        "\n{:<16} {:>10} {:>10} {:>10}",
        "stem", "peak dBFS", "rms dBFS", "LUFS"
    );
    for (name, peak, rms, lufs) in &table {
        println!("{:<16} {:>10.1} {:>10.1} {:>10.1}", name, peak, rms, lufs);
    }
    let (_, n) = cut.frames(crate::song::offline_frames(song, 48000.0));
    print_speed(&format!("{} stems of ", table.len()), n, start, cpu);
    Ok(())
}

/// The parsed song as JSON: exact event times in seconds (post tempo
/// map), note/param/channel payloads, and the track name map — so a
/// visualization never needs its own .song parser to stay honest.
pub fn export_events(song: &crate::song::Song, path: &str) -> Result<()> {
    use std::io::Write;
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(w, "{{")?;
    writeln!(w, "  \"tracks\": {{")?;
    for (i, (name, ch)) in song.tracks.iter().enumerate() {
        let comma = if i + 1 < song.tracks.len() { "," } else { "" };
        writeln!(w, "    {}: {}{}", crate::json::text(name), ch, comma)?;
    }
    writeln!(w, "  }},")?;
    writeln!(w, "  \"events\": [")?;
    let n = song.events.len();
    for (i, (at, e)) in crate::worn::as_written(song).into_iter().enumerate() {
        let body = match &e.kind {
            crate::song::EventKind::NoteOn {
                note,
                velocity,
                channel,
            } => format!(
                "\"type\":\"on\",\"note\":{},\"vel\":{:.4},\"ch\":{}",
                note, velocity, channel
            ),
            crate::song::EventKind::NoteOff { note, channel } => {
                format!("\"type\":\"off\",\"note\":{},\"ch\":{}", note, channel)
            }
            crate::song::EventKind::Param {
                param,
                value,
                channel,
            } => format!(
                "\"type\":\"param\",\"param\":\"{:?}\",\"value\":{:.6},\"ch\":{}",
                param, value, channel
            ),
            crate::song::EventKind::VoxLead { note, .. } => {
                format!("\"type\":\"lyric\",\"note\":{}", note)
            }
            crate::song::EventKind::Bend {
                note,
                channel,
                semitones,
                seconds,
            } => format!(
                "\"type\":\"bend\",\"note\":{},\"semitones\":{:.4},\"secs\":{:.6},\"ch\":{}",
                note, semitones, seconds, channel
            ),
            crate::song::EventKind::Clock { beat, bpm } => {
                format!("\"type\":\"clock\",\"beat\":{:.6},\"bpm\":{:.6}", beat, bpm)
            }
            crate::song::EventKind::DuckHit { channel } => {
                format!("\"type\":\"duck\",\"ch\":{}", channel)
            }
            crate::song::EventKind::SliceOn { channel, hit } => format!(
                "\"type\":\"slice\",\"slice\":{},\"note\":{},\"vel\":{:.4},\"reverse\":{},\
                 \"semis\":{:.4},\"gain\":{:.4},\"pan\":{:.4},\"ch\":{}",
                hit.slice, hit.note, hit.velocity, hit.reverse, hit.semis, hit.gain, hit.pan, channel
            ),
            crate::song::EventKind::Guitar { channel, ev, ahead, .. } => {
                format!("\"type\":\"guitar\",\"ev\":\"{:?}\",\"ch\":{},\"ahead\":{:.6}", ev, channel, ahead)
            }
            crate::song::EventKind::Violin { channel, ev, ahead, .. } => {
                format!("\"type\":\"violin\",\"ev\":\"{:?}\",\"ch\":{},\"ahead\":{:.6}", ev, channel, ahead)
            }
            crate::song::EventKind::Length { channel, seconds } => {
                format!("\"type\":\"length\",\"secs\":{:.6},\"ch\":{}", seconds, channel)
            }
            crate::song::EventKind::Tune {
                note,
                channel,
                cents,
            } => format!(
                "\"type\":\"tune\",\"note\":{},\"cents\":{:.6},\"ch\":{}",
                note, cents, channel
            ),
        };
        let comma = if i + 1 < n { "," } else { "" };
        writeln!(w, "    {{\"t\":{:.6},{}}}{}", at, body, comma)?;
    }
    writeln!(w, "  ]")?;
    writeln!(w, "}}")?;
    println!("Wrote {} ({} events)", path, n);
    Ok(())
}

/// How a song is bounced: what `patina --render` and the `bounce` example
/// read off their command lines.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    pub normalize: bool,
    /// Master the bounce to this loudness instead (mastering.rs).
    pub lufs: Option<f32>,
    pub format: SampleFormat,
    /// Which part of the song and which tracks (audition.rs).
    pub audition: crate::audition::Audition,
    /// Threads one render runs on (pipeline.rs).
    pub threads: usize,
}

/// Every core, unless `--threads` says otherwise: the threads sleep when
/// there is nothing for them to do, and the samples are the same.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            normalize: true,
            lufs: None,
            format: SampleFormat::Float32,
            audition: Default::default(),
            threads: default_threads(),
        }
    }
}

impl RenderOptions {
    pub const USAGE: &'static str = "\
    --no-normalize   keep the engine's exact gain (--render; stems never normalize)
    --lufs <N>       a finished master: turn the mix up into a limiter until it
                     reads N LUFS (-14 suits streaming), true peak -1 dBTP
                     (--render, --say)
    --bits <N>       sample format of --render, --render-stems, --multitrack
                     and --say:
                     32 = float (default, analysis-grade), 24 and 16 = PCM
                     with TPDF dither (16: half the size, plays anywhere)
    --threads <N>    threads one render runs on (default: every core; the
                     samples are the same on any number)";

    /// Take the render flags out of `args`, leaving the rest.
    pub fn from_args(args: &mut Vec<String>) -> std::result::Result<Self, String> {
        let mut o = Self { audition: crate::audition::Audition::from_args(args)?, ..Self::default() };
        if let Some(i) = args.iter().position(|a| a == "--no-normalize") {
            args.remove(i);
            o.normalize = false;
        }
        if let Some(i) = args.iter().position(|a| a == "--lufs") {
            args.remove(i);
            let v = (i < args.len()).then(|| args.remove(i));
            o.lufs = Some(
                v.as_deref()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (-40.0..=-5.0).contains(n))
                    .ok_or("--lufs takes a loudness from -40 to -5, e.g. --lufs -14")?,
            );
            if !o.normalize {
                return Err("--lufs sets the level and --no-normalize keeps it: use one".into());
            }
        }
        if let Some(i) = args.iter().position(|a| a == "--bits") {
            args.remove(i);
            o.format = match (i < args.len()).then(|| args.remove(i)).as_deref() {
                Some("32") => SampleFormat::Float32,
                Some("24") => SampleFormat::Pcm24,
                Some("16") => SampleFormat::Pcm16,
                other => {
                    return Err(format!("--bits takes 16, 24 or 32, got {}", other.unwrap_or("nothing")))
                }
            };
        }
        if let Some(i) = args.iter().position(|a| a == "--threads") {
            args.remove(i);
            let v = (i < args.len()).then(|| args.remove(i));
            o.threads = v
                .as_deref()
                .and_then(|v| v.parse().ok())
                .filter(|&n| n >= 1)
                .ok_or("--threads takes a number of threads, 1 or more")?;
        }
        Ok(o)
    }
}

/// How fast `n` frames were rendered. On a shared machine the wall clock
/// measures the neighbours, so the CPU time, this render's own, is beside it.
pub(crate) fn print_speed(what: &str, n: usize, start: std::time::Instant, cpu: Option<f64>) {
    let seconds = n as f64 / 48000.0;
    let elapsed = start.elapsed().as_secs_f64();
    let cpu = cpu_seconds().zip(cpu).map_or(String::new(), |(b, a)| format!(", {:.2}s of CPU", b - a));
    println!(
        "Rendered {what}{seconds:.1}s of audio in {elapsed:.2}s ({:.1}x realtime{cpu})",
        seconds / elapsed.max(1e-6)
    );
}

/// CPU seconds this process has used, on every thread.
pub(crate) fn cpu_seconds() -> Option<f64> {
    #[cfg(unix)]
    {
        extern "C" {
            fn clock() -> std::os::raw::c_long;
        }
        // SAFETY: plain libc call; POSIX fixes CLOCKS_PER_SEC at a million
        let ticks = unsafe { clock() };
        (ticks >= 0).then_some(ticks as f64 / 1e6)
    }
    #[cfg(not(unix))]
    None
}

/// `song`, or the part of it `cut` keeps, from its first written sample.
fn frames_of<'a>(
    song: &'a crate::song::Song,
    cut: &crate::audition::Cut,
    threads: usize,
) -> (crate::song::OfflineRender<'a>, usize) {
    let mut frames = crate::song::render_offline_threads(song, 48000.0, cut.heard.clone(), threads);
    let (skip, n) = cut.frames(frames.len());
    for _ in 0..skip {
        frames.next();
    }
    (frames, n)
}

pub fn render_to_wav(
    song: &crate::song::Song,
    path: &str,
    normalize: bool,
    format: SampleFormat,
) -> Result<()> {
    render_cut(song, path, &RenderOptions { normalize, format, ..Default::default() }, &Default::default())
}

/// What a render says about a song that never names `reverb_wet`: the room
/// behind the whole mix is on by default, and nothing in the song shows it.
/// Nor that a recorded voice gets less of it.
/// None for a song with the line, and for a MIDI file, which cannot have one.
fn room_note(song: &crate::song::Song) -> Option<String> {
    use crate::song::{EventKind, Param};
    let named = |e: &crate::song::SongEvent| matches!(e.kind, EventKind::Param { param: Param::ReverbWet, .. });
    if song.clock.time_of.is_none() || song.events.iter().any(named) {
        return None;
    }
    let wet = crate::reverb::WET;
    let voices: Vec<&str> =
        song.tracks.iter().filter(|t| song.mix.aside.contains(&t.1)).map(|t| t.0.as_str()).collect();
    let less = match voices.is_empty() {
        true => String::new(),
        false => {
            let less = (1000.0 * wet * crate::voice_manager::VOICE_ROOM).round() / 1000.0;
            format!(" ({less} for {})", voices.join(", "))
        }
    };
    Some(format!("room: on at reverb_wet={wet}{less}, the song doesn't set it (set reverb_wet=0 turns it off)"))
}

/// The same on the terminal. Before a cut, which may drop a later line.
fn say_room(song: &crate::song::Song) {
    if let Some(note) = room_note(song) {
        eprintln!("{note}");
    }
}

/// Bounce `song` as `options` ask: the whole of it, or a range, or some of
/// its tracks.
pub fn render_with(mut song: crate::song::Song, path: &str, options: &RenderOptions) -> Result<()> {
    say_room(&song);
    let cut = options.audition.cut(&mut song).map_err(|e| Error::new(ErrorKind::InvalidInput, e))?;
    render_cut(&song, path, options, &cut)
}

fn render_cut(
    song: &crate::song::Song,
    path: &str,
    options: &RenderOptions,
    cut: &crate::audition::Cut,
) -> Result<()> {
    crate::voice_manager::prefer_performance_cores();
    println!("Rendering {} events...", song.events.len());
    let start = std::time::Instant::now();
    let cpu = cpu_seconds();
    let (frames, n) = frames_of(song, cut, options.threads);
    let mut frames = frames.with_card_lanes(crate::song::card_lanes());
    let mut mastering = std::time::Duration::ZERO;
    let (peak, rms, lufs) = match options.lufs {
        None => write_wav(path, frames.by_ref().take(n), options.normalize, options.format)?,
        Some(target) => {
            // (the file first: a path that cannot be written fails now, not
            // after the whole song)
            let mut file = WavFile::create(path, n)?;
            let mut mix: Vec<(f32, f32)> = frames.by_ref().take(n).collect();
            let clock = std::time::Instant::now();
            let done = crate::mastering::master(&mut mix, target);
            mastering = clock.elapsed();
            match done {
                Ok(done) => {
                    println!(
                        "Mastered in {:.2}s: {:+.1} dB, the limiter taking at most {:.1} dB off a peak -> {:.1} LUFS, {:.1} dBTP",
                        mastering.as_secs_f64(), done.gain, done.limited, done.lufs, done.true_peak
                    );
                    let most = crate::mastering::MOST_LIMITED;
                    let missed = (done.lufs - target).abs() > 0.2;
                    if missed && done.limited > most - 0.1 {
                        eprintln!(
                            "warning: {target} LUFS is out of reach for this mix: --lufs lets the limiter \
                             take at most {most} dB off a peak. This is as near as it gets"
                        );
                    } else if missed {
                        eprintln!("warning: no gain tried lands on {target} LUFS. This is the nearest");
                    }
                }
                Err(why) => eprintln!("warning: --lufs {target}: {why}. Written as it is"),
            }
            for frame in mix {
                file.push(frame)?;
            }
            file.finish(false, options.format)?
        }
    };
    for w in frames.steal_warnings() {
        eprintln!("warning: {}", w);
    }
    println!("peak concurrent voices: {}/64", frames.peak_voices());
    println!("Levels: peak {peak:.1} dBFS, rms {rms:.1} dBFS, {lufs:.1} LUFS");
    // (the song's speed, without the mastering, which runs on one thread)
    print_speed("", n, start + mastering, cpu.map(|c| c + mastering.as_secs_f64()));
    println!("Wrote {}", path);
    Ok(())
}

/// Write the raw bounce once, as float (`WavFile`).
fn write_wav(
    path: &str,
    frames: impl ExactSizeIterator<Item = (f32, f32)>,
    normalize: bool,
    format: SampleFormat,
) -> Result<(f32, f32, f32)> {
    let mut file = WavFile::create(path, frames.len())?;
    for frame in frames {
        file.push(frame)?;
    }
    file.finish(normalize, format)
}

/// A bounce on its way to disk: written once, as float, and metered as it
/// goes. Peak normalization then scales the file in bounded chunks,
/// preserving the single stochastic engine performance; a 16- or 24-bit file is
/// converted from it in place, the gain folded into that one pass.
pub(crate) struct WavFile {
    file: BufWriter<std::fs::File>,
    data_len: u32,
    pub(crate) meter: Meter,
}

/// The seed of a bounce's dither.
const DITHER: u32 = 0x16B1_D17E;

impl WavFile {
    pub(crate) fn create(path: &str, frames: usize) -> Result<Self> {
        let data_len = frames
            .checked_mul(8)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n <= u32::MAX - 36)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::InvalidInput,
                    "bounce exceeds the RIFF WAV size limit",
                )
            })?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        let mut file = BufWriter::with_capacity(64 * 1024, file);
        write_header(&mut file, data_len, SampleFormat::Float32)?;
        Ok(Self { file, data_len, meter: Meter::default() })
    }

    #[inline]
    pub(crate) fn push(&mut self, frame: (f32, f32)) -> Result<()> {
        self.meter.push(frame);
        self.file.write_all(&frame.0.to_le_bytes())?;
        self.file.write_all(&frame.1.to_le_bytes())
    }

    fn finish(self, normalize: bool, format: SampleFormat) -> Result<(f32, f32, f32)> {
        let mut gain = 1.0;
        if normalize && self.meter.peak > 1e-6 {
            gain = 0.891 / self.meter.peak;
            println!(
                "Normalized: peak {:.3} -> -1 dBFS ({:+.1} dB)",
                self.meter.peak,
                20.0 * gain.log10()
            );
        }
        self.finish_at(gain, format, DITHER)
    }

    /// The same at a gain of the caller's, and with a dither of its own.
    pub(crate) fn finish_at(self, gain: f32, format: SampleFormat, dither: u32) -> Result<(f32, f32, f32)> {
        let Self { file, data_len, meter } = self;
        let file = file.into_inner().map_err(|e| e.into_error())?;
        finish_wav(file, data_len, meter, gain, format, dither)
    }
}

fn finish_wav(
    mut file: std::fs::File,
    data_len: u32,
    meter: Meter,
    gain: f32,
    format: SampleFormat,
    dither: u32,
) -> Result<(f32, f32, f32)> {
    if format == SampleFormat::Float32 && gain != 1.0 {
        let mut chunk = [0u8; 64 * 1024];
        let mut offset = 44u64;
        let end = offset + data_len as u64;
        while offset < end {
            let n = ((end - offset) as usize).min(chunk.len());
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut chunk[..n])?;
            for bytes in chunk[..n].chunks_exact_mut(4) {
                let sample = f32::from_le_bytes(bytes.try_into().unwrap()) * gain;
                bytes.copy_from_slice(&sample.to_le_bytes());
            }
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(&chunk[..n])?;
            offset += n as u64;
        }
        file.flush()?;
    }
    if format != SampleFormat::Float32 {
        float_to_pcm_in_place(&mut file, data_len, gain, format, dither)?;
    }
    Ok(meter.levels(gain))
}

/// The 44-byte header of a stereo 48 kHz WAV holding `data_len` bytes.
fn write_header(w: &mut impl Write, data_len: u32, format: SampleFormat) -> Result<()> {
    // (format tag, bytes per sample): 3 = IEEE float, 1 = integer PCM
    let (tag, bytes) = match format {
        SampleFormat::Float32 => (3u16, 4u16),
        SampleFormat::Pcm24 => (1u16, 3u16),
        SampleFormat::Pcm16 => (1u16, 2u16),
    };
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&tag.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&48000u32.to_le_bytes())?;
    w.write_all(&(48000u32 * 2 * bytes as u32).to_le_bytes())?;
    w.write_all(&(2 * bytes).to_le_bytes())?;
    w.write_all(&(8 * bytes).to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())
}

/// Turn a float WAV of `data_len` data bytes into 16- or 24-bit PCM in the
/// same file, scaling by `gain` on the way. Each 4-byte float becomes a
/// shorter sample, so the write position always trails the read position and
/// no second file is needed. The dither is TPDF (two independent uniforms,
/// a triangle one LSB either side) from the seed given, so a bounce is
/// reproducible to the bit.
fn float_to_pcm_in_place(
    file: &mut std::fs::File,
    data_len: u32,
    gain: f32,
    format: SampleFormat,
    dither: u32,
) -> Result<()> {
    let bytes = if format == SampleFormat::Pcm24 { 3 } else { 2 };
    let mut rng = crate::rng::Rng::new(crate::rng::seed(dither));
    let mut chunk = [0u8; 64 * 1024];
    let mut out = [0u8; 48 * 1024];
    let end = 44 + data_len as u64;
    let (mut read, mut write) = (44u64, 44u64);
    while read < end {
        let n = ((end - read) as usize).min(chunk.len());
        file.seek(SeekFrom::Start(read))?;
        file.read_exact(&mut chunk[..n])?;
        for (src, dst) in chunk[..n].chunks_exact(4).zip(out.chunks_exact_mut(bytes)) {
            let x = f32::from_le_bytes(src.try_into().unwrap());
            let tpdf = rng.unipolar() - rng.unipolar();
            let q = if format == SampleFormat::Pcm24 {
                // (in f64: an f32 near full scale has no digits left for it)
                let x = x as f64 * gain as f64 * 8_388_607.0;
                (x + tpdf as f64).round().clamp(-8_388_608.0, 8_388_607.0) as i32
            } else {
                (x * gain * 32767.0 + tpdf).round().clamp(-32768.0, 32767.0) as i32
            };
            dst.copy_from_slice(&q.to_le_bytes()[..bytes]);
        }
        let short = n / 4 * bytes;
        file.seek(SeekFrom::Start(write))?;
        file.write_all(&out[..short])?;
        read += n as u64;
        write += short as u64;
    }
    file.set_len(write)?;
    file.seek(SeekFrom::Start(0))?;
    write_header(file, (write - 44) as u32, format)?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(frames: &[(f32, f32)]) -> Meter {
        let mut meter = Meter::default();
        for &frame in frames {
            meter.push(frame);
        }
        meter
    }

    #[test]
    fn a_track_may_have_any_name_in_the_events() {
        let song = crate::song::parse_song_text("track a\\b\nC4:1\n").unwrap();
        let path = std::env::temp_dir().join(format!("patina-events-{}.json", std::process::id()));
        export_events(&song, path.to_str().unwrap()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(text.contains(r#""a\\b": "#), "{}", &text[..80]);
    }

    /// A song that never names the room hears about it; one that does, at
    /// any value and anywhere in the song, does not.
    #[test]
    fn a_song_that_leaves_the_room_on_is_told_so() {
        let note = |text: &str| room_note(&crate::song::parse_song_text(text).unwrap());
        let bare = "bpm 120\ntrack a reverb_send=0.2\nC4:4 D4:4\n";
        assert_eq!(
            note(bare).as_deref(),
            Some("room: on at reverb_wet=0.3, the song doesn't set it (set reverb_wet=0 turns it off)")
        );
        // (that is the room it plays in)
        let play = |line: &str| -> Vec<(f32, f32)> {
            let song = crate::song::parse_song_text(&format!("{bare}{line}\n")).unwrap();
            crate::song::render_offline_solo(&song, 48000.0, None).collect()
        };
        assert!(play("") == play("set reverb_wet=0.3") && play("") != play("set reverb_wet=0.5"));
        for line in [
            "set reverb_wet=0",
            "set reverb_wet=0.5",
            "automate reverb_wet\n0",
            "automate reverb_wet\nR:4 0.1 0.4:2",
        ] {
            assert_eq!(note(&format!("{bare}{line}\n")), None, "'{line}'");
        }
        // (a recorded voice gets less of it, and the line says so)
        let mut song = crate::song::parse_song_text(bare).unwrap();
        song.mix.aside = vec![song.tracks[0].1];
        assert!(room_note(&song).unwrap().starts_with("room: on at reverb_wet=0.3 (0.06 for a), the song"));
    }

    /// Every sample track is its own strip, so `render_stems` must write a
    /// stem for each — the second tape slot's stem holding the second slot.
    #[test]
    fn each_sample_track_solos_to_its_own_audio() {
        let dir = std::env::temp_dir().join(format!("patina-stems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = |name: &str, hz: f32| {
            let n = 24000usize;
            let mut d = Vec::new();
            d.extend_from_slice(b"RIFF");
            d.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
            d.extend_from_slice(b"WAVEfmt ");
            d.extend_from_slice(&16u32.to_le_bytes());
            d.extend_from_slice(&1u16.to_le_bytes());
            d.extend_from_slice(&1u16.to_le_bytes());
            d.extend_from_slice(&48000u32.to_le_bytes());
            d.extend_from_slice(&96000u32.to_le_bytes());
            d.extend_from_slice(&2u16.to_le_bytes());
            d.extend_from_slice(&16u16.to_le_bytes());
            d.extend_from_slice(b"data");
            d.extend_from_slice(&(n as u32 * 2).to_le_bytes());
            for i in 0..n {
                let x = (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin() * 12000.0;
                d.extend_from_slice(&(x as i16).to_le_bytes());
            }
            let path = dir.join(name);
            std::fs::write(&path, d).unwrap();
            path.to_str().unwrap().to_string()
        };
        let (a, b) = (wav("a.wav", 220.0), wav("b.wav", 330.0));
        let song = crate::song::parse_song_text(&format!(
            "bpm 120\ntrack one sample={a} root=C3\nC3:1\ntrack two sample={b} root=C3\n>2\nC3:1\n"
        ))
        .unwrap();
        let stems = dir.join("stems");
        render_stems(&song, stems.to_str().unwrap(), SampleFormat::Float32).unwrap();
        let energy = |name: &str| {
            let path = stems.join(format!("{name}.wav"));
            let data = crate::sampler::load_wav_stereo(path.to_str().unwrap())
                .unwrap_or_else(|e| panic!("no stem for sample track '{name}': {e}"));
            data.left.iter().map(|x| (*x as f64).powi(2)).sum::<f64>()
        };
        assert!(energy("one") > 1.0, "the first sample track's stem must hold its audio");
        assert!(energy("two") > 1.0, "the second sample track's stem must hold its audio");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every `kit=909` track is its own board and strip, so each writes
    /// its own stem holding its own hits; a `kit=<track>` that plays an
    /// earlier kit's board rides that track's stem.
    #[test]
    fn each_kit_track_gets_its_own_stem() {
        let dir = std::env::temp_dir().join(format!("patina-kit-stems-{}", std::process::id()));
        // One voice per track, each struck at its own beat: kick on 0,
        // snare on 1, rim on 2 (and the shared track's open hat on 3)
        let song = crate::song::parse_song_text(
            "bpm 120\ntail 0.5\n\
             track one kit=909\nBD R:3\n\
             track two kit=909\nR SD R:2\n\
             track three kit=909\nR:2 RS R\n\
             track shared kit=one\nR:3 OH\n",
        )
        .unwrap();
        render_stems(&song, dir.to_str().unwrap(), SampleFormat::Float32).unwrap();
        // Energy per half-second window (one beat at 120 bpm)
        let beats = |name: &str| -> Vec<f64> {
            let path = dir.join(format!("{name}.wav"));
            let data = crate::sampler::load_wav_stereo(path.to_str().unwrap())
                .unwrap_or_else(|e| panic!("no stem for kit track '{name}': {e}"));
            data.left
                .chunks(24000)
                .zip(data.right.chunks(24000))
                .map(|(l, r)| l.iter().chain(r).map(|x| (*x as f64).powi(2)).sum())
                .collect()
        };
        for (name, beat) in [("one", 0), ("two", 1), ("three", 2)] {
            let e = beats(name);
            assert!(e[beat] > 1.0, "{name}'s stem must hold its hit: {e:?}");
            // nothing before its own hit: the other boards are not in it
            for (b, &x) in e.iter().enumerate().take(beat) {
                assert!(x < e[beat] * 1e-6, "{name}'s stem heard beat {b}: {e:?}");
            }
        }
        // the shared track's open hat lands in track one's stem
        let one = beats("one");
        assert!(
            one[3] > one[2] * 10.0,
            "kit=one should ride one's stem: {one:?}"
        );
        assert!(
            !dir.join("shared.wav").exists(),
            "a shared board bounces once"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_loudness_target_is_read_and_checked() {
        let options = |line: &str| {
            RenderOptions::from_args(&mut line.split_whitespace().map(str::to_string).collect())
        };
        assert_eq!(options("--lufs -14").unwrap().lufs, Some(-14.0));
        assert_eq!(options("--bits 16").unwrap().lufs, None);
        for bad in ["--lufs", "--lufs loud", "--lufs 3", "--lufs -14 --no-normalize"] {
            assert!(options(bad).unwrap_err().contains("--lufs"), "{bad}");
        }
    }

    #[test]
    fn lufs_reads_the_reference_tone() {
        let amp = 10f32.powf(-18.0 / 20.0);
        let frames: Vec<_> = (0..480000)
            .map(|i| {
                let s = (std::f32::consts::TAU * 997.0 * i as f32 / 48000.0).sin() * amp;
                (s, s)
            })
            .collect();
        let (peak, rms, lufs) = meter(&frames).levels(1.0);
        assert!((lufs + 18.0).abs() < 0.1, "reference tone read {lufs} LUFS");
        assert!((peak + 18.0).abs() < 0.1);
        assert!((rms + 21.0).abs() < 0.1);
        assert_eq!(meter(&vec![(0.0, 0.0); 96000]).levels(1.0).2, -70.0);
    }

    #[test]
    fn streaming_loudness_matches_full_buffer_gating() {
        // Loud passages, quiet passages, silence, asymmetric stereo, and
        // a partial last hop exercise both gates and window boundaries.
        let frames: Vec<_> = (0..480000 + 173)
            .map(|i| {
                let amp = [0.0, 0.25, 0.00005, 0.01, 0.8][i / 96000 % 5];
                let x = (i as f32 * 0.12).sin() * amp;
                (x, x * 0.3)
            })
            .collect();
        let meter = meter(&frames);
        assert_eq!(meter.blocks.len(), (frames.len() - 19200) / 4800 + 1);
        for gain in [0.01, 1.0, 10.0] {
            let scaled: Vec<_> = frames.iter().map(|&(l, r)| (l * gain, r * gain)).collect();
            let expected = reference_lufs(&scaled);
            assert!((meter.levels(gain).2 - expected).abs() < 0.0001);
        }
        assert!(Meter::default().blocks.is_empty());
    }

    #[test]
    fn wav_stream_preserves_samples_and_normalizes_across_chunks() {
        let frames: Vec<_> = (0..17003)
            .map(|i| ((i as f32 * 0.07).sin() * 0.4, (i as f32 * 0.11).cos() * 0.2))
            .collect();
        let peak = meter(&frames).peak;
        for normalize in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "patina-stream-{}-{normalize}.wav",
                std::process::id()
            ));
            write_wav(
                path.to_str().unwrap(),
                frames.iter().copied(),
                normalize,
                SampleFormat::Float32,
            )
            .unwrap();
            let bytes = std::fs::read(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(bytes.len(), 44 + frames.len() * 8);
            assert_eq!(&bytes[..4], b"RIFF");
            assert_eq!(
                u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize,
                frames.len() * 8
            );
            let gain = if normalize { 0.891 / peak } else { 1.0 };
            for (data, &(l, r)) in bytes[44..].chunks_exact(8).zip(&frames) {
                assert_eq!(f32::from_le_bytes(data[..4].try_into().unwrap()), l * gain);
                assert_eq!(f32::from_le_bytes(data[4..].try_into().unwrap()), r * gain);
            }
        }
    }

    #[test]
    fn oversized_wav_is_rejected_before_opening_output() {
        let frames = (0..u32::MAX as usize).map(|_| (0.0, 0.0));
        let error = write_wav(
            "/no-such-directory/oversized.wav",
            frames,
            false,
            SampleFormat::Float32,
        )
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }

    /// `--bits 16`: a PCM header, the file half the float's size, every
    /// sample within one LSB of dither of the (normalized) float it came
    /// from, and the same bytes on a second bounce.
    #[test]
    fn pcm16_output_is_the_dithered_float() {
        // longer than one conversion chunk, and an odd frame count
        let frames: Vec<_> = (0..20001)
            .map(|i| ((i as f32 * 0.03).sin() * 0.5, (i as f32 * 0.05).cos() * 0.25))
            .collect();
        let peak = meter(&frames).peak;
        for normalize in [false, true] {
            let path = std::env::temp_dir().join(format!(
                "patina-pcm16-{}-{normalize}.wav",
                std::process::id()
            ));
            let p = path.to_str().unwrap();
            write_wav(p, frames.iter().copied(), normalize, SampleFormat::Pcm16).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            write_wav(p, frames.iter().copied(), normalize, SampleFormat::Pcm16).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "dither is seeded");
            std::fs::remove_file(&path).unwrap();
            assert_eq!(bytes.len(), 44 + frames.len() * 4);
            assert_eq!(&bytes[..4], b"RIFF");
            let le32 = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
            let le16 = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
            assert_eq!(le32(4) as usize, 36 + frames.len() * 4, "RIFF size");
            assert_eq!(le16(20), 1, "PCM tag");
            assert_eq!(le32(28), 48000 * 4, "byte rate");
            assert_eq!(le16(32), 4, "block align");
            assert_eq!(le16(34), 16, "bits");
            assert_eq!(le32(40) as usize, frames.len() * 4, "data size");
            let gain = if normalize { 0.891 / peak } else { 1.0 };
            let mut dithered = 0;
            for (data, &(l, r)) in bytes[44..].chunks_exact(4).zip(&frames) {
                for (q, x) in [(&data[..2], l), (&data[2..], r)] {
                    let q = i16::from_le_bytes([q[0], q[1]]) as f32;
                    let want = x * gain * 32767.0;
                    assert!((q - want).abs() <= 1.5, "{q} vs {want}");
                    dithered += (q != want.round()) as usize;
                }
            }
            assert!(dithered > frames.len() / 4, "no dither: {dithered}");
        }
    }

    /// `--bits 24`: three bytes a sample, each within one LSB of dither of
    /// the float it came from, up to full scale.
    #[test]
    fn pcm24_output_is_the_dithered_float() {
        let frames: Vec<_> =
            (0..20001).map(|i| ((i as f32 * 0.03).sin(), (i as f32 * 0.05).cos() * 0.25)).collect();
        let path = std::env::temp_dir().join(format!("patina-pcm24-{}.wav", std::process::id()));
        write_wav(path.to_str().unwrap(), frames.iter().copied(), false, SampleFormat::Pcm24).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let le32 = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        assert_eq!(bytes.len(), 44 + frames.len() * 6);
        assert_eq!(le32(4) as usize, 36 + frames.len() * 6, "RIFF size");
        assert_eq!(le32(20), 1 | 2 << 16, "PCM tag, two channels");
        assert_eq!(le32(28), 48000 * 6, "byte rate");
        assert_eq!(le32(32), 6 | 24 << 16, "block align, bits");
        assert_eq!(le32(40) as usize, frames.len() * 6, "data size");
        let mut dithered = 0;
        let floats = frames.iter().flat_map(|&(l, r)| [l, r]);
        for (q, x) in bytes[44..].chunks_exact(3).zip(floats) {
            // (the sign sits in the top byte)
            let q = (i32::from_le_bytes([0, q[0], q[1], q[2]]) >> 8) as f64;
            let want = x as f64 * 8_388_607.0;
            assert!((q - want).abs() <= 1.5, "{q} vs {want}");
            dithered += (q != want.round()) as usize;
        }
        assert!(dithered > frames.len() / 4, "no dither: {dithered}");
    }

    fn reference_lufs(frames: &[(f32, f32)]) -> f32 {
        const B1: [f64; 3] = [1.53512485958697, -2.69169618940638, 1.19839281085285];
        const A1: [f64; 2] = [-1.69065929318241, 0.73248077421585];
        const B2: [f64; 3] = [1.0, -2.0, 1.0];
        const A2: [f64; 2] = [-1.99004745483398, 0.99007225036621];
        // K-weight both channels, accumulate per-sample weighted square sum
        let mut sq = vec![0.0f64; frames.len()];
        for ch in 0..2 {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
            let (mut u1, mut u2, mut v1, mut v2) = (0.0f64, 0.0, 0.0, 0.0);
            for (i, &(l, r)) in frames.iter().enumerate() {
                let x = if ch == 0 { l } else { r } as f64;
                let y = B1[0] * x + B1[1] * x1 + B1[2] * x2 - A1[0] * y1 - A1[1] * y2;
                x2 = x1;
                x1 = x;
                y2 = y1;
                y1 = y;
                let z = B2[0] * y + B2[1] * u1 + B2[2] * u2 - A2[0] * v1 - A2[1] * v2;
                u2 = u1;
                u1 = y;
                v2 = v1;
                v1 = z;
                sq[i] += z * z;
            }
        }
        let block = 19200; // 400 ms at 48 kHz
        let hop = block / 4;
        if sq.len() < block {
            return -70.0;
        }
        let loudness = |ms: f64| -0.691 + 10.0 * ms.max(1e-18).log10();
        let blocks: Vec<f64> = (0..=(sq.len() - block) / hop)
            .map(|k| sq[k * hop..k * hop + block].iter().sum::<f64>() / block as f64)
            .collect();
        let gated: Vec<f64> = blocks
            .iter()
            .copied()
            .filter(|&m| loudness(m) > -70.0)
            .collect();
        if gated.is_empty() {
            return -70.0;
        }
        let thresh = loudness(gated.iter().sum::<f64>() / gated.len() as f64) - 10.0;
        let final_set: Vec<f64> = gated
            .into_iter()
            .filter(|&m| loudness(m) > thresh)
            .collect();
        if final_set.is_empty() {
            return -70.0;
        }
        loudness(final_set.iter().sum::<f64>() / final_set.len() as f64) as f32
    }
}

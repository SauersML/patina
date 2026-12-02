use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, SizedSample};
use dasp_sample::FromSample;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina::midi_handler::MidiHandler;
use patina::song;
use patina::ui::SynthUI;
use patina::voice_manager::VoiceManager;

/// How often the MIDI ports are re-scanned for a keyboard plugged in or
/// pulled out after launch.
const MIDI_RESCAN_EVERY: Duration = Duration::from_secs(1);

impl eframe::App for SynthApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.midi_scanned_at.elapsed() >= MIDI_RESCAN_EVERY {
            self.midi.refresh();
            self.midi_scanned_at = Instant::now();
        }
        // Keep ticking even when the panel is idle so a hot-plugged keyboard
        // is noticed without waiting for a mouse move.
        ctx.request_repaint_after(MIDI_RESCAN_EVERY);
        self.ui.update(ctx);
    }
}

struct SynthApp {
    ui: SynthUI,
    _stream: cpal::Stream,
    /// Owns every open MIDI input; dropping the app closes the ports.
    midi: MidiHandler,
    midi_scanned_at: Instant,
}

fn run<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    song_path: Option<&str>,
    patch: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>>
where
    T: Sample + SizedSample + FromSample<f32>,
{
    let sample_rate = config.sample_rate.0 as f32;
    let channels = config.channels as usize;

    let voice_manager = Arc::new(Mutex::new(VoiceManager::new(sample_rate, 10))); // 10 voices
    let midi = MidiHandler::new(Arc::clone(&voice_manager))?;
    let vm_clone = Arc::clone(&voice_manager);

    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| write_data(data, channels, &vm_clone),
        |err| eprintln!("an error occurred on stream: {}", err),
        None,
    )?;

    stream.play()?;

    let ui = SynthUI::new(Arc::clone(&voice_manager));

    if let Some(path) = song_path {
        let events = song::load_song_with_patch(path, patch)?;
        song::spawn_player(events, Arc::clone(&voice_manager));
    }

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1380.0, 980.0])
            .with_min_inner_size([1180.0, 840.0])
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_fullsize_content_view(true),
        ..Default::default()
    };

    eframe::run_native(
        "Patina",
        options,
        Box::new(|cc| {
            // The WGSL sky/glass pipeline lives in egui's callback resources
            let mut ui = ui;
            if let Some(rs) = cc.wgpu_render_state.as_ref() {
                patina::aurora_gpu::init(rs);
                ui.set_gpu_available(true);
            }
            Ok(Box::new(SynthApp {
                ui,
                _stream: stream,
                midi,
                midi_scanned_at: Instant::now(),
            }))
        }),
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn write_data<T>(output: &mut [T], channels: usize, voice_manager: &Arc<Mutex<VoiceManager>>)
where
    T: Sample + FromSample<f32>,
{
    // Lock once per callback, not once per frame
    let mut vm = voice_manager.lock();
    for frame in output.chunks_mut(channels) {
        let (left, right) = vm.render_next();
        let left_sample = T::from_sample(left);
        let right_sample = T::from_sample(right);

        for (i, sample) in frame.iter_mut().enumerate() {
            *sample = if i % 2 == 0 {
                left_sample
            } else {
                right_sample
            };
        }
    }
}

/// Build a one-track song that just says the phrase: each word is a
/// dash-joined ARPAbet syllable spoken on A2 with full intonation —
/// stress digits (`P-AH-T-IY1-N-AH`) place the pitch accents, `.` and
/// `?` end phrases with falls and rises, and the last word falls by
/// default. Mostly dry voice, a whisper of talk-boxed carrier under it.
fn say_song(text: &str) -> String {
    let mut s = String::from(
        "bpm 60\ngate 0.97\n\
         automate vox_dry\n0.9\n\
         automate vox_level\n0.3\n\
         automate vox_vibrato\n0.12\n\
         automate vox_intonation\n0.85\n\
         automate reverb_wet\n0.2\n\
         track say vox vel=0.85\n",
    );
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let mut word = (*word).to_string();
        let phrase_end = word.ends_with('.') || word.ends_with('?');
        if i + 1 == words.len() && !phrase_end {
            word.push('.'); // a statement ends with a fall
        }
        let n = word.split('-').count();
        // A breath between words, a longer one between phrases
        let pause = if phrase_end { 0.45 } else { 0.15 };
        s.push_str(&format!(
            "A2:{:.2}={} R:{} ",
            0.25 + 0.15 * n as f64,
            word,
            pause
        ));
    }
    s.push('\n');
    s
}

const USAGE: &str = "\
Patina: analog synth simulator

USAGE:
    patina                                   open the synth (silent until played)
    patina --play <song>                     open the synth and play a song file
    patina --play <tune.mid> --patch <NAME>  play a MIDI file on patches/NAME.patch
    patina --play <song> --render <out.wav>  bounce a song offline, no audio device
    patina --play <song> --render-stems <dir>
                                             one wav per track, soloed through the
                                             full engine, with a level table
    patina --play <song> --export-events <out.json>
                                             the parsed score as timed events
    patina --say \"HH-AH-L-OW\" [--out <out.wav>]
                                             speak a phrase through the voice box
    patina --params                          print every automatable parameter
    patina feel <song | file.wav> [options]  what a body under the subwoofer would
                                             feel (patina feel --help)
    patina tune <take.wav | song> [options]  the notes a vocal take sings, and a
                                             tuned take before/after with checks
                                             (patina tune --help)
    patina --help                            show this message

RENDER OPTIONS:
    --no-normalize   keep the engine's exact gain (--render; stems never normalize)
    --bits <16|32>   sample format of --render, --render-stems and --say:
                     32 = float (default, analysis-grade), 16 = PCM with
                     TPDF dither (half the size, plays anywhere)

ENVIRONMENT:
    PATINA_LANES=N   --render runs its voice cards on N threads (bit-identical)

Song format reference: the header of src/song.rs, and the README.";

/// `--bits 16|32` -> the offline renderers' sample format.
fn sample_format(args: &[String]) -> Result<patina::render::SampleFormat, String> {
    match args.iter().position(|a| a == "--bits") {
        None => Ok(patina::render::SampleFormat::Float32),
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some("32") => Ok(patina::render::SampleFormat::Float32),
            Some("16") => Ok(patina::render::SampleFormat::Pcm16),
            other => Err(format!(
                "--bits takes 16 or 32, got {}",
                other.unwrap_or("nothing")
            )),
        },
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    // `patina feel <song.song | file.wav> [options]`: what a body in the
    // floor or soil under the subwoofer would feel (src/feel.rs)
    if args.get(1).map(String::as_str) == Some("feel") {
        return patina::feel::cli(&args[2..]).map_err(Into::into);
    }
    // `patina tune <take.wav | song.song> [options]`: the vocal tuner's
    // note table, before/after and checks (src/tune)
    if args.get(1).map(String::as_str) == Some("tune") {
        return patina::tune::cli::cli(&args[2..]).map_err(Into::into);
    }
    // `patina guitar-check ...`: objective checks of the modelled guitar
    // against published measurements (src/guitar/check.rs)
    if args.get(1).map(String::as_str) == Some("guitar-check") {
        let report = patina::guitar::check::run(&args[2..])?;
        print!("{report}");
        return Ok(());
    }
    // Help never touches the audio device: it must work on a headless box
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let format = sample_format(&args)?;

    // `patina --params`: the automatable parameter chart, straight from
    // the single source of truth (song::PARAM_DEFS + Param::range) — the
    // same rows the parser, the CC map, and the sweep test read
    if args.iter().any(|a| a == "--params") {
        println!(
            "{:<16} {:>10} {:>10}  {:<5} {}",
            "name", "min", "max", "curve", "cc"
        );
        for def in song::PARAM_DEFS {
            let (lo, hi, curve) = def.param.range();
            let curve = match curve {
                song::Curve::Lin => "lin",
                song::Curve::Log => "log",
                song::Curve::Step => "step",
            };
            let cc = def.cc.map(|c| c.to_string()).unwrap_or_default();
            println!(
                "{:<16} {:>10} {:>10}  {:<5} {}",
                def.name, lo, hi, curve, cc
            );
        }
        return Ok(());
    }

    // `patina --say "HH-AH-L-OW W-ER-L-D" [--out say.wav]`: render the
    // voice box speaking a phrase, no window, no audio device
    if let Some(text) = args
        .iter()
        .position(|a| a == "--say")
        .and_then(|i| args.get(i + 1))
    {
        let out = args
            .iter()
            .position(|a| a == "--out")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
            .unwrap_or("renders/say.wav");
        let song = song::parse_song_text(&say_song(text))?;
        patina::render::render_to_wav(&song, out, true, format)?;
        return Ok(());
    }

    let song_path = args
        .iter()
        .position(|a| a == "--play")
        .and_then(|i| args.get(i + 1))
        .cloned();
    // No --play given: open silent. Songs only play when asked for.
    let song_path = song_path.as_deref();
    // `--play tune.mid --patch NAME`: the voice (patches/NAME.patch) every
    // melodic channel of a MIDI file plays; Init when absent
    let patch = args
        .iter()
        .position(|a| a == "--patch")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let patch = patch.as_deref();
    if patch.is_some() && song_path.is_none() {
        return Err("--patch voices a MIDI file: --play <file.mid> --patch NAME".into());
    }

    // Offline bounce: no window, no audio device, exits when the file is
    // done. `--no-normalize` keeps the engine's exact gain for
    // measurement renders.
    let render_path = args
        .iter()
        .position(|a| a == "--render")
        .and_then(|i| args.get(i + 1))
        .cloned();
    if let Some(out) = render_path.as_deref() {
        let song = song_path.ok_or("--render requires --play <song.song>")?;
        let events = song::load_song_with_patch(song, patch)?;
        let normalize = !args.iter().any(|a| a == "--no-normalize");
        patina::render::render_to_wav(&events, out, normalize, format)?;
        return Ok(());
    }

    // The parsed score as JSON: `--play x.song --export-events out.json`
    let export_path = args
        .iter()
        .position(|a| a == "--export-events")
        .and_then(|i| args.get(i + 1))
        .cloned();
    if let Some(out) = export_path.as_deref() {
        let song = song_path.ok_or("--export-events requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::export_events(&song, out)?;
        return Ok(());
    }

    // One wav per track: `--play x.song --render-stems <dir>`
    let stems_path = args
        .iter()
        .position(|a| a == "--render-stems")
        .and_then(|i| args.get(i + 1))
        .cloned();
    if let Some(dir) = stems_path.as_deref() {
        let song = song_path.ok_or("--render-stems requires --play <song.song>")?;
        let song = song::load_song_with_patch(song, patch)?;
        patina::render::render_stems(&song, dir, format)?;
        return Ok(());
    }

    let host = cpal::default_host();
    let no_device =
        "no usable audio output device (offline: --render / --render-stems; see --help)";
    let device = host.default_output_device().ok_or(no_device)?;

    println!("Output device: {}", device.name()?);

    // Get all supported configs and find the best one to use

    // Preferred formats in order (most preferred first)
    let preferred_formats = [
        (SampleFormat::F32, 48000),
        (SampleFormat::I16, 48000),
        (SampleFormat::F32, 44100),
        (SampleFormat::I16, 44100),
    ];

    // Walk the preference list in order (outer loop) so the MOST preferred
    // format wins, not just the first device config that matches any of them
    let mut selected_config = None;
    'search: for &(preferred_format, preferred_rate) in &preferred_formats {
        for supported_config in device.supported_output_configs().map_err(|_| no_device)? {
            if supported_config.sample_format() == preferred_format
                && supported_config.min_sample_rate().0 <= preferred_rate
                && supported_config.max_sample_rate().0 >= preferred_rate
            {
                selected_config =
                    Some(supported_config.with_sample_rate(cpal::SampleRate(preferred_rate)));
                break 'search;
            }
        }
    }

    // Use the device's first config if no preferred one is available
    let supported_config = match selected_config {
        Some(config) => config,
        None => device
            .supported_output_configs()
            .map_err(|_| no_device)?
            .next()
            .ok_or(no_device)?
            .with_max_sample_rate(),
    };

    println!("Selected output config: {:?}", supported_config);

    let sample_format = supported_config.sample_format();
    let config: cpal::StreamConfig = supported_config.into();

    match sample_format {
        SampleFormat::F32 => run::<f32>(&device, &config, song_path, patch)?,
        SampleFormat::I16 => run::<i16>(&device, &config, song_path, patch)?,
        SampleFormat::U16 => run::<u16>(&device, &config, song_path, patch)?,
        SampleFormat::U8 => run::<u8>(&device, &config, song_path, patch)?,
        SampleFormat::I8 => run::<i8>(&device, &config, song_path, patch)?,
        _ => {
            println!(
                "Unsupported sample format: {:?}, trying to use a different format...",
                sample_format
            );

            // Try to find a supported format
            let mut configs = device.supported_output_configs().map_err(|_| no_device)?;

            while let Some(config) = configs.next() {
                let format = config.sample_format();
                if format == SampleFormat::F32
                    || format == SampleFormat::I16
                    || format == SampleFormat::U16
                    || format == SampleFormat::U8
                    || format == SampleFormat::I8
                {
                    let stream_config = config.with_max_sample_rate().into();
                    println!("Trying alternative config: {:?}", config);

                    match format {
                        SampleFormat::F32 => {
                            return run::<f32>(&device, &stream_config, song_path, patch)
                        }
                        SampleFormat::I16 => {
                            return run::<i16>(&device, &stream_config, song_path, patch)
                        }
                        SampleFormat::U16 => {
                            return run::<u16>(&device, &stream_config, song_path, patch)
                        }
                        SampleFormat::U8 => {
                            return run::<u8>(&device, &stream_config, song_path, patch)
                        }
                        SampleFormat::I8 => {
                            return run::<i8>(&device, &stream_config, song_path, patch)
                        }
                        _ => continue,
                    }
                }
            }

            return Err(no_device.into());
        }
    }

    Ok(())
}

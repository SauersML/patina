//! Fast offline guitar / song iteration without the desktop app dependencies.
//! cargo run --no-default-features --example bounce -- IN.song OUT.wav
//! Uses the same loader, sample rate and float WAV writer as --play --render,
//! and takes the same render flags (--range, --solo, --mute, --threads ...).
//! docs/performance.md has the build line that renders fastest.
use patina::{audition, multitrack, render, song};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("usage: bounce IN.song OUT.wav [options]\n       bounce IN.song --render-stems DIR [options]\n       bounce IN.song --multitrack DIR [options]\n       bounce IN.song --export-events OUT.json\n\n{}\n{}", render::RenderOptions::USAGE, audition::USAGE);
        return Ok(());
    }
    // The score as timed events, for whatever draws to the music: no audio is rendered.
    if let [input, flag, output] = args.as_slice() {
        if flag == "--export-events" {
            render::export_events(&song::load_song(input)?, output)?;
            return Ok(());
        }
    }
    let options = render::RenderOptions::from_args(&mut args)?;
    if let [input, flag, dir] = args.as_slice() {
        if flag == "--render-stems" {
            render::render_stems_with(song::load_song(input)?, dir, &options)?;
            return Ok(());
        }
        if flag == "--multitrack" {
            multitrack::render_multitrack(song::load_song(input)?, dir, &options)?;
            return Ok(());
        }
    }
    let (input, output) = match args.as_slice() {
        [input, output] => (input, output),
        [play, input, write, output] if play == "--play" && write == "--render" => (input, output),
        _ => return Err("usage: bounce IN.song OUT.wav [--range A..B] [--solo a,b] [--mute a,b] (--help for all)".into()),
    };
    if !output.to_ascii_lowercase().ends_with(".wav") {
        return Err("output must be a .wav file".into());
    }
    render::render_with(song::load_song(input)?, output, &options)?;
    Ok(())
}

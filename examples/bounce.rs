//! Fast offline guitar / song iteration without the desktop app dependencies.
//! cargo run --no-default-features --example bounce -- IN.song OUT.wav
//! Uses the same loader, sample rate and float WAV writer as --play --render.
use patina::{render, song};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (input, output) = match args.as_slice() {
        [input, output] => (input, output),
        [play, input, write, output] if play == "--play" && write == "--render" => (input, output),
        _ => return Err("usage: bounce IN.song OUT.wav".into()),
    };
    if !output.to_ascii_lowercase().ends_with(".wav") {
        return Err("output must be a .wav file".into());
    }
    let score = song::load_song(input)?;
    render::render_to_wav(&score, output, true, render::SampleFormat::Float32)?;
    Ok(())
}

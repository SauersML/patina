//! The guitar's objective checks without the app build (no audio device):
//!
//!   cargo run --release --no-default-features --example guitar_check -- body steel
//!   cargo run --release --no-default-features --example guitar_check -- note 6 0 steel 0.9
//!   cargo run --release --no-default-features --example guitar_check -- song songs/guitar.song
//!   cargo run --release --no-default-features --example guitar_check -- render songs/guitar.song out.wav
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("render") {
        let (Some(song), Some(out)) = (args.get(1), args.get(2)) else {
            eprintln!("usage: render SONG OUT.wav");
            std::process::exit(2);
        };
        let song = patina::song::load_song(song).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
        patina::render::render_to_wav(&song, out, true, patina::render::SampleFormat::Float32)
            .unwrap();
        return;
    }
    match patina::guitar::check::run(&args) {
        Ok(r) => print!("{r}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}

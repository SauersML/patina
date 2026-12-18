//! `patina listen` without the desktop app's features, for CI and headless
//! machines:
//!
//!   cargo run --release --no-default-features --example listen -- x.song
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = patina::listen::cli(&args) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

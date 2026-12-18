//! The plate's film tools without the desktop app (src/plate/export.rs):
//! cargo run --no-default-features --example plate -- plate-modes --out modes.bin --sheet figures.png
//! cargo run --no-default-features --example plate -- --plate-energy IN.song OUT.bin
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    patina::plate::export::cli(&args).map_err(Into::into)
}

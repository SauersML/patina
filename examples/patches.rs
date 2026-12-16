fn main() {
    if let Err(e) = patina::patches::cli(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

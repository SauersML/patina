//! The lab's one binary: `patina-lab bounce ...` and `patina-lab tune ...`
//! are the examples of those names, linked once (whole-program LTO is slow).
mod bounce;
mod tune;

fn main() {
    let done = match std::env::var("LAB").as_deref() {
        Ok("tune") => Ok(tune::main()),
        _ => bounce::main(),
    };
    if let Err(e) = done {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

// An .aupreset file, without Apple's libraries, so that `--export-logic` can
// write one on any machine. The Audio Unit's own reader and writer of the same
// thing are `save_state` and `restore_state` in mod.rs; the test there loads
// what this writes and saves it again.

use std::fmt::Write;

/// The Audio Unit that plays the voices: its subtype and its name. With
/// PATINA_TEST set it is the test build's, as in build.rs.
pub fn plug_in() -> (&'static str, &'static str) {
    match std::env::var("PATINA_TEST").is_ok_and(|v| !v.is_empty()) {
        true => ("Ptst", "Patina Test"),
        false => ("Ptna", "Patina"),
    }
}

/// An .aupreset: the property list `kAudioUnitProperty_ClassInfo` carries
/// (`save_state` in mod.rs), with every knob in `data`.
pub fn preset(subtype: &str, name: &str, knobs: &str) -> String {
    let code = |c: &str| c.bytes().fold(0u32, |n, b| n << 8 | b as u32);
    let escaped = name.replace('&', "&amp;").replace('<', "&lt;");
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    let _ = writeln!(out, "\t<key>data</key>\n\t<data>{}</data>", base64(knobs.as_bytes()));
    let whose = [("manufacturer", code("Saur")), ("subtype", code(subtype)), ("type", code("aumu"))];
    let numbers = whose.map(|(key, code)| (key, code as i64)).into_iter();
    // (-1: none of the factory's)
    for (key, number) in numbers.chain([("preset-number", -1), ("version", 0)]) {
        let _ = writeln!(out, "\t<key>{key}</key>\n\t<integer>{number}</integer>");
    }
    let _ = writeln!(out, "\t<key>name</key>\n\t<string>{escaped}</string>\n</dict>\n</plist>");
    out
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | three.get(i).copied().unwrap_or(0) as u32);
        for i in 0..4 {
            let digit = DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char;
            out.push(if i <= three.len() { digit } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_everybody_writes_it() {
        assert_eq!([&b"Patina"[..], b"Pa", b"P"].map(base64), ["UGF0aW5h", "UGE=", "UA=="]);
    }
}

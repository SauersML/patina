//! The songs in the README and in docs/ play: every block that starts with
//! ```song is a whole song, and here each is read, rendered and measured. A
//! block without the word is an excerpt and is not looked at. Links from one
//! page to another are checked too.

use std::path::Path;

/// The README and the pages in docs/: name and text.
fn pages() -> Vec<(String, String)> {
    let mut names = vec!["README.md".to_string()];
    let docs = std::fs::read_dir("docs").unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
    names.extend(docs.filter(|n| n.ends_with(".md")).map(|n| format!("docs/{n}")));
    names.sort();
    names.into_iter().map(|n| (n.clone(), std::fs::read_to_string(&n).unwrap())).collect()
}

/// Every whole song, with the page and the line it starts on.
fn songs() -> Vec<(String, String)> {
    let mut songs = Vec::new();
    for (page, text) in pages() {
        let mut open: Option<(String, String)> = None;
        for (i, line) in text.lines().enumerate() {
            match &mut open {
                None if line == "```song" => open = Some((format!("{page}:{}", i + 1), String::new())),
                None => {}
                Some(_) if line == "```" => songs.extend(open.take()),
                Some((_, song)) => {
                    song.push_str(line);
                    song.push('\n');
                }
            }
        }
        assert!(open.is_none(), "{page}: a song's block is never closed");
    }
    songs
}

#[test]
fn every_song_in_the_docs_plays() {
    let songs = songs();
    let new = ["ott=", "mono_below=", "stereo_from=", "deess=", "vel_env", "lfo_per_beat", "phrase breathe", "duck_from="];
    for knob in new.into_iter().chain(["kit=break", "CX", "stroke", "wow=", "synth="]) {
        assert!(songs.iter().any(|(_, s)| s.contains(knob)), "no example for {knob}");
    }
    std::thread::scope(|s| {
        for (place, text) in &songs {
            s.spawn(move || {
                let song = patina::song::parse_song_text(text).unwrap_or_else(|e| panic!("{place}: {e}"));
                assert_eq!(song.warnings, Vec::<String>::new(), "{place}");
                let (mut peak, mut frames) = (0.0f32, 0);
                for (l, r) in patina::song::render_offline(&song, 48_000.0) {
                    assert!(l.is_finite() && r.is_finite(), "{place}: not a number at frame {frames}");
                    peak = peak.max(l.abs()).max(r.abs());
                    frames += 1;
                }
                println!("{place}: {:.1} s, peak {:.1} dBFS", frames as f32 / 48_000.0, 20.0 * peak.log10());
                assert!(peak > 0.03 && peak <= 1.0, "{place}: its peak is {peak}");
            });
        }
    });
}

#[test]
fn every_link_between_the_pages_leads_somewhere() {
    for (page, text) in pages() {
        for link in text.split("](").skip(1).filter_map(|rest| rest.split(')').next()) {
            let file = link.split('#').next().unwrap();
            if file.is_empty() || file.contains("://") || file.contains(char::is_whitespace) {
                continue;
            }
            let to = Path::new(&page).parent().unwrap().join(file);
            assert!(to.exists(), "{page}: {link} is not there");
        }
    }
}

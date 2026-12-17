use patina::hand::Splice;
use patina::live::Song;
use std::time::Instant;

fn number(song: &mut Song, made: usize) {
    let text = song.text();
    let from = made * 7919 % (text.len() * 9 / 10);
    let at = (from..).find(|i| text.is_char_boundary(*i)).unwrap();
    let start = at + text[at..].find(|c: char| c.is_ascii_digit()).unwrap();
    let (old, new) = (text[start..start + 1].to_string(), ((made * 7 + 3) % 1000).to_string());
    song.edit(song.version(), &[Splice { at: start, old, new }]).unwrap();
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

const SONGS: [&str; 2] = ["songs/milkteeth.song", "films/thread/thread.song"];

const CASES: [&str; 5] = [
    "the last text and a new line",
    "a text from the middle and a new line",
    "a script that never reads the file, second time",
    "a text from the middle of a long drag, that line changed",
    "another song",
];

#[test]
fn how_long_a_file_takes() {
    let other = std::fs::read_to_string("songs/drums-for-laurie.song").unwrap();
    let mut wrong = Vec::new();
    for name in SONGS {
        let text = std::fs::read_to_string(name).unwrap() + "\n# at 0099\n";
        for (edits, every) in [(900, 1), (900, 10), (9000, 10)] {
            for case in CASES {
                let mut song = Song::open("a.1", &text).unwrap();
                let mut half = String::new();
                for made in 0..edits {
                    if case.contains("drag") {
                        let at = song.text().rfind("# at ").unwrap() + 5;
                        let old = song.text()[at..at + 4].to_string();
                        song.edit(song.version(), &[Splice { at, old, new: format!("{:04}", made + 100) }]).unwrap();
                    } else {
                        number(&mut song, made);
                    }
                    if made % every == 0 || made == edits / 2 {
                        song.save();
                    }
                    if made == edits / 2 {
                        half = song.text().to_string();
                    }
                }
                song.save();
                let mut before = song.text().to_string();
                let file = match case {
                    "another song" => other.clone(),
                    "the last text and a new line" => format!("# x\n{before}"),
                    "a text from the middle of a long drag, that line changed" => half.replace("# at ", "# up at "),
                    _ => format!("# x\n{half}"),
                };
                let file = if case.contains("script") {
                    song.outside(&file).unwrap().unwrap();
                    song.save();
                    for made in edits..edits + 5 {
                        number(&mut song, made);
                        song.save();
                    }
                    before = song.text().to_string();
                    format!("# y\n{file}")
                } else {
                    file
                };
                let t = Instant::now();
                song.outside(&file).unwrap().unwrap();
                let took = ms(t);
                let want = match case {
                    "another song" => other.clone(),
                    "a text from the middle of a long drag, that line changed" => before.replace("# at ", "# up at "),
                    c if c.contains("script") => format!("# y\n{before}"),
                    _ => format!("# x\n{before}"),
                };
                let what = format!("{name}, {edits} edits, saved after every {every}: {case}");
                let right = song.text() == want;
                println!("{what}: {}, {took:.1} ms", if right { "right" } else { "WRONG" });
                if !right {
                    wrong.push(what);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "wrong: {wrong:#?}");
}

#[test]
fn how_long_many_lines_take() {
    for name in SONGS {
        let text = std::fs::read_to_string(name).unwrap();
        for edits in [1000, 10_000] {
            let mut song = Song::open("a.1", &text).unwrap();
            let mut first = Song::open("b.1", &text).unwrap();
            let (x, y) = (song.connect(), first.connect());
            for _ in 0..2 {
                let (to, from) = (song.lines(x).join("\n"), first.lines(y).join("\n"));
                first.hear(y, &to).unwrap();
                song.hear(x, &from).unwrap();
            }
            (0..edits).for_each(|made| number(&mut song, made));
            for portion in [1, 10, 100, usize::MAX] {
                let mut away = Song::open("c.1", &text).unwrap();
                number(&mut away, 3);
                let (p, q) = (song.connect(), away.connect());
                away.hear(q, &song.lines(p).join("\n")).unwrap();
                song.hear(p, &away.lines(q).join("\n")).unwrap();
                let lines = song.lines(p);
                assert!(lines.len() > edits * 9 / 10, "{} lines", lines.len());
                let (mut worst, mut last, mut sum) = (0.0f64, 0.0, 0.0);
                for part in lines.chunks(portion) {
                    let part = part.join("\n");
                    let t = Instant::now();
                    away.hear(q, &part).unwrap();
                    last = ms(t);
                    worst = worst.max(last);
                    sum += last;
                }
                song.leave(p);
                let many = if portion == usize::MAX { "all".to_string() } else { portion.to_string() };
                println!("{name}, {} edits heard, {many} lines at a time: worst {worst:.1} ms, last {last:.1}, together {sum:.0} ms", lines.len() - 1);
            }
        }
    }
}

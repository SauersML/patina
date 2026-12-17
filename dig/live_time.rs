use patina::hand::Splice;
use patina::live::Song;
use std::time::Instant;

fn word(text: &str, from: usize) -> (usize, String) {
    let at = (from..).find(|i| text.is_char_boundary(*i)).unwrap();
    let start = at + text[at..].find(|c: char| c.is_ascii_digit()).unwrap();
    (start, text[start..start + 1].to_string())
}

fn talk(a: &mut Song, x: usize, b: &mut Song, y: usize) {
    loop {
        let (to_b, to_a) = (a.lines(x), b.lines(y));
        if to_b.is_empty() && to_a.is_empty() {
            return;
        }
        b.hear(y, &to_b.join("\n")).unwrap();
        a.hear(x, &to_a.join("\n")).unwrap();
    }
}

#[test]
fn how_long() {
    for name in ["songs/milkteeth.song", "films/thread/thread.song"] {
        let text = std::fs::read_to_string(name).unwrap();
        let (mut a, mut b) = (Song::open("a.1", &text).unwrap(), Song::open("b.1", &text).unwrap());
        let mut away = Song::open("c.1", &text).unwrap();
        let (x, y) = (a.connect(), b.connect());
        talk(&mut a, x, &mut b, y);
        let mut made = 0;
        for goal in [100, 1000, 10_000] {
            let (mut own, mut heard, mut worst) = (0.0, 0.0, 0.0f64);
            let first = made;
            while made < goal {
                let from = made * 7919 % (a.text().len() * 9 / 10);
                let (at, old) = word(a.text(), from);
                let new = ((made * 7 + 3) % 1000).to_string();
                let t = Instant::now();
                a.edit(a.version(), &[Splice { at, old, new }]).unwrap();
                let took = t.elapsed().as_secs_f64();
                own += took;
                worst = worst.max(took);
                let lines = a.lines(x).join("\n");
                let t = Instant::now();
                b.hear(y, &lines).unwrap();
                heard += t.elapsed().as_secs_f64();
                made += 1;
            }
            assert_eq!(a.text(), b.text());
            let n = (made - first) as f64;
            println!("{name}, {} kB, {goal} edits: own {:.2} ms, worst {:.2}, heard {:.2} ms", text.len() / 1000, own / n * 1e3, worst * 1e3, heard / n * 1e3);
            let t = Instant::now();
            let mut new = Song::join("d.1");
            let (p, q) = (a.connect(), new.connect());
            talk(&mut a, p, &mut new, q);
            println!("    someone new hears it all: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            a.leave(p);
            let file = a.text().replacen("bpm", "# x\nbpm", 1);
            let t = Instant::now();
            b.outside(&file).unwrap();
            println!("    a file from outside: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            talk(&mut a, x, &mut b, y);
        }
        let (at, old) = word(away.text(), 200);
        away.edit(1, &[Splice { at, old, new: "77".to_string() }]).unwrap();
        let mut other = Song::open("e.1", &text).unwrap();
        let (p, q) = (away.connect(), other.connect());
        talk(&mut away, p, &mut other, q);
        let (p, q) = (a.connect(), away.connect());
        let t = Instant::now();
        talk(&mut a, p, &mut away, q);
        println!("    two groups meet again: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        assert_eq!(a.text(), away.text());
    }
}

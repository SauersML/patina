// One change in a song that is open together, written to its file by the House, and then
// this waits until it is killed. For power-cut.sh.
//
//   one_save x.song            changes the first D4 into an E4
//   one_save x.song speed 300  how long it takes from a change until the file has it: one
//                              after the other, and then twenty changes in one second

use patina::hand::Splice;
use patina::live::house::House;
use std::path::Path;
use std::time::{Duration, Instant};

fn turn(house: &House, i: usize) {
    let (old, new) = if i % 2 == 0 { ("D4", "E4") } else { ("E4", "D4") };
    let news = house.news(0);
    let at = news.text.find(old).expect("the note");
    house.edit(news.version, &[Splice { at, old: old.into(), new: new.into() }]).unwrap();
}

/// Until the file says what the song says.
fn arrives(house: &House, song: &Path) -> f64 {
    let since = Instant::now();
    let now = house.news(0).text;
    while std::fs::read_to_string(song).ok().as_ref() != Some(&now) {
        assert!(since.elapsed() < Duration::from_secs(60), "it never came: {:?}", house.trouble());
        std::thread::sleep(Duration::from_micros(300));
    }
    since.elapsed().as_secs_f64() * 1000.0
}

fn say(what: &str, mut all: Vec<f64>) {
    all.sort_by(f64::total_cmp);
    let at = |part: f64| all[((all.len() - 1) as f64 * part) as usize];
    println!("{what}: {} times, middle {:.1} ms, 95 of 100 below {:.1}, worst {:.1}", all.len(), at(0.5), at(0.95), at(1.0));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let song = Path::new(&args[1]);
    let house = House::open(song, Some("ada")).unwrap();
    if args.get(2).is_some_and(|word| word == "speed") {
        let n: usize = args[3].parse().unwrap();
        let one = (0..n).map(|i| {
            turn(&house, i);
            arrives(&house, song)
        });
        say("one change, until it's in the file", one.collect());
        let mut i = n;
        let many = (0..n / 20).map(|_| {
            for _ in 0..20 {
                turn(&house, i);
                i += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            arrives(&house, song)
        });
        say("after twenty changes in a second, until the last is in the file", many.collect());
        return;
    }
    turn(&house, 0);
    arrives(&house, song);
    println!("written");
    std::thread::sleep(Duration::from_secs(3600));
}

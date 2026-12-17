use patina::hand::{Hand, Splice};
use patina::live::{Refused, Song};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const HEAD: &str = "bpm 120\ntrack lead\nC5\ntrack bass\n";

type Way = [(usize, usize); 2];

fn join(songs: &mut [Song], a: usize, b: usize) -> Way {
    [(a, songs[a].connect()), (b, songs[b].connect())]
}

fn talk(songs: &mut [Song], ways: &[Way]) {
    loop {
        let mut quiet = true;
        for [a, b] in ways {
            for ((from, link), (to, ear)) in [(*a, *b), (*b, *a)] {
                let lines = songs[from].lines(link);
                if !lines.is_empty() {
                    quiet = false;
                    songs[to].hear(ear, &lines.join("\n")).unwrap();
                }
            }
        }
        if quiet {
            return;
        }
    }
}

fn write(song: &mut Song, text: &str, new: &str) {
    let all = Splice { at: 0, old: text.to_string(), new: new.to_string() };
    song.edit(1, &[all]).unwrap().unwrap();
    assert_eq!(song.text(), new);
}

fn reads(text: &str) -> bool {
    Hand::read(text, None).is_ok()
}

#[derive(Default)]
struct Count {
    pairs: usize,
    fit: usize,
    again: usize,
    nowhere: usize,
    broken: Vec<String>,
    apart: Vec<String>,
}

fn run(path: &Path) -> Count {
    let mut count = Count::default();
    let mut out = String::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let [text, a, b] = <[&str; 3]>::try_from(line.split('\t').collect::<Vec<_>>()).unwrap();
        let [text, a, b] = [text, a, b].map(|line| format!("{HEAD}{line}\n"));
        count.pairs += 1;
        let open = |name: &str| Song::open(name, &text).unwrap();
        let mut two = [open("a.1"), open("b.1")];
        let ways = [join(&mut two, 0, 1)];
        talk(&mut two, &ways);
        write(&mut two[0], &text, &a);
        write(&mut two[1], &text, &b);
        talk(&mut two, &ways);
        let mut three = [open("a.1"), open("b.1"), Song::join("c.1")];
        let others = [join(&mut three, 1, 2), join(&mut three, 0, 2)];
        talk(&mut three, &others);
        write(&mut three[0], &text, &a);
        write(&mut three[1], &text, &b);
        talk(&mut three, &others[..1]);
        talk(&mut three, &others);
        assert!(two[0].aside().iter().chain(&three[0].aside()).all(|aside| aside.who == "b.1"));
        let same = |two: &[Song], three: &[Song]| {
            let all: Vec<&Song> = two.iter().chain(three).collect();
            all.iter().all(|song| song.text() == all[0].text() && song.aside().len() == all[0].aside().len())
        };
        if !same(&two, &three) {
            count.apart.push(format!("{text}{a}{b}"));
        }
        let now = two[1].text().to_string();
        let aside = two[1].aside();
        count.fit += aside.is_empty() as usize;
        if !reads(&now) {
            count.broken.push(format!("{text}{a}{b}{now}"));
        }
        let mut then = String::new();
        if let Some(aside) = aside.first() {
            let done = two[1].again(aside.edit);
            let edit = three[1].aside()[0].edit;
            assert_eq!(three[1].again(edit).is_ok(), done.is_ok());
            talk(&mut two, &ways);
            talk(&mut three, &others);
            if !same(&two, &three) {
                count.apart.push(format!("again\n{text}{a}{b}"));
            }
            then = match &done {
                Ok(_) => two[1].text()[HEAD.len()..].trim_end_matches('\n').to_string(),
                Err(Refused::NotThere) => "NOWHERE".to_string(),
                Err(why) => format!("REFUSED {why}"),
            };
            count.again += done.is_ok() as usize;
            count.nowhere += (done == Err(Refused::NotThere)) as usize;
            if !reads(two[1].text()) {
                count.broken.push(format!("again\n{text}{a}{b}{}", two[1].text()));
            }
        }
        let now = now[HEAD.len()..].trim_end_matches('\n');
        writeln!(out, "{}\t{now}\t{then}", aside.is_empty() as u8).unwrap();
    }
    std::fs::write(path.with_extension("made"), out).unwrap();
    count
}

#[test]
fn all_pairs() {
    let folder = PathBuf::from(std::env::var("PAIRS").unwrap());
    let all: Vec<PathBuf> = (1..5).map(|k| folder.join(format!("{k}.pairs"))).collect();
    let counts: Vec<Count> = std::thread::scope(|scope| {
        let runs: Vec<_> = all.iter().map(|path| scope.spawn(move || run(path))).collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let mut says = String::new();
    for (path, count) in all.iter().zip(&counts) {
        let name = path.file_name().unwrap().to_string_lossy();
        let Count { pairs, fit, again, nowhere, broken, apart } = count;
        let (broken, apart) = (broken.len(), apart.len());
        writeln!(says, "{name}: {pairs} pairs, {fit} fit, {again} go in again, {nowhere} have no place, {broken} unreadable, {apart} apart")
            .unwrap();
    }
    for (what, list) in [("UNREADABLE", counts.iter().flat_map(|c| &c.broken).collect::<Vec<_>>()), ("APART", counts.iter().flat_map(|c| &c.apart).collect())] {
        list.iter().take(12).for_each(|text| writeln!(says, "{what}\n{}", text.replace(HEAD, "")).unwrap());
    }
    std::fs::write(folder.join("made.txt"), &says).unwrap();
    assert!(counts.iter().all(|count| count.pairs > 10_000 && count.broken.is_empty() && count.apart.is_empty()), "see made.txt");
}

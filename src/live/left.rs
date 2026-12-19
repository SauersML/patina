// What somebody saved too late, or just before Patina was ended, can't always go into the song by
// itself: nobody can tell any more what it was made from. Then it lies beside the song in a file
// that everybody sees, x.before.song, and at every start that is said, until the file is gone.
//
// `patina join x.song --take x.before.song` puts into the song what the song doesn't have of it.
// Nothing goes for that: what stood in such a line's place stays under it as a comment, and all of
// it is said. Only when the song's file has everything is the other one deleted.

use super::house::House;
use super::words::lacking;
use crate::aside::end_of;
use crate::hand::{Hand, Splice};
use crate::sing::cli::put_in;
use std::path::{Path, PathBuf};

/// What is said of these files, which lie beside this song.
pub(super) fn said(song: &Path, files: &[String]) -> String {
    let song = song.file_name().unwrap_or_default().to_string_lossy();
    let how = format!("patina join {} --take {}", quoted(&song), quoted(files.first().map_or("FILE", String::as_str)));
    let why = "what somebody saved too late, or just before Patina was ended, isn't in the song";
    format!("{why}. `{how}` puts it in and shows it. It's in {}", files.join(" and "))
}

/// As a shell has to be told it.
fn quoted(name: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "._-".contains(c);
    if name.chars().all(is_plain) { name.to_string() } else { format!("'{}'", name.replace('\'', r"'\''")) }
}

/// Put into the song what it doesn't have of this file, and say what that was.
pub(super) fn take(song: &Path, file: &Path) -> Result<Vec<String>, String> {
    let file = beside(song, file)?;
    let [name, song_name] = [file.as_path(), song].map(|path| path.file_name().unwrap_or_default().to_string_lossy());
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()));
    let left = read(&file)?;
    let house = House::open(song, None)?;
    let news = house.news(0);
    let apart = || format!("{name} and {song_name} have too little in common. Open both, and take over what you want");
    let lines = lacking(&news.text, &left).ok_or_else(apart)?;
    let (splices, mut said) = (splices(&news.text, &lines), Vec::new());
    for (_, line, stood) in &lines {
        let stood = stood.map_or(String::new(), |stood| format!(", and `{}` under it is a comment now", stood.trim()));
        said.push(format!("`{}` is in {song_name}{stood}", line.trim()));
    }
    if !splices.is_empty() {
        let mut text = news.text.clone();
        splices.iter().rev().for_each(|splice| text.insert_str(splice.at, &splice.new));
        let torn = |why: String| format!("with what {name} says {song_name} can't be read, so nothing was put in: {why}");
        let is_read = |text: &str| Hand::read(text, song.parent()).map(|_| ());
        if is_read(&news.text).is_ok() {
            is_read(&text).map_err(torn)?;
        }
        put_in(house, news.version, &splices, song)?;
    }
    // (somebody may have changed the same place just then)
    if lacking(&read(song)?, &left).is_none_or(|lines| !lines.is_empty()) {
        return Err(format!("{song_name} hasn't got all of {name} yet, so that stays. Try it once more"));
    }
    std::fs::remove_file(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    said.push(format!("{song_name} has all that {name} said, and {name} is deleted"));
    Ok(said)
}

/// These lines, each before the one that stands there. If that is another state of the same line,
/// it's a comment from then on.
fn splices(text: &str, lines: &[(usize, &str, Option<&str>)]) -> Vec<Splice> {
    let mut all: Vec<Splice> = Vec::new();
    for &(at, line, stood) in lines {
        let new = match stood {
            Some(_) => format!("{line}\n# "),
            None if text[..at].is_empty() || text[..at].ends_with('\n') => format!("{line}\n"),
            None => format!("\n{line}"),
        };
        match all.last_mut().filter(|last| last.at == at) {
            Some(last) => last.new += &new,
            None => all.push(Splice { at, old: String::new(), new }),
        }
    }
    all
}

/// The file of this name that Patina has put beside this song, and no other: it is deleted.
fn beside(song: &Path, file: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let is_one = |song: &&PathBuf| {
        let stem = song.file_stem().unwrap_or_default().to_string_lossy();
        let rest = name.strip_prefix(&*stem).and_then(|rest| rest.strip_suffix(".song"));
        let number = rest.filter(|rest| rest.starts_with('.')).and_then(|rest| rest.rsplit_once(".before"));
        number.is_some_and(|(_, n)| n.is_empty() || n.strip_prefix('-').is_some_and(|n| n.parse::<u32>().is_ok()))
    };
    let is_same = |there: &PathBuf| {
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        there.is_file() && (file.components().count() < 2 || real(there) == real(file))
    };
    let songs = [song.to_path_buf(), end_of(song)];
    let found = songs.iter().filter(is_one).map(|song| song.with_file_name(&*name)).find(is_same);
    found.ok_or_else(|| format!("{name} is no file that Patina has put beside {}", song.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "bpm 120\ntrack bass\nC4:1 D4\nG4:4\n";

    fn with(song: &str, file: &str) -> String {
        let mut text = song.to_string();
        let all = splices(song, &lacking(song, file).unwrap());
        all.iter().rev().for_each(|splice| text.insert_str(splice.at, &splice.new));
        assert_eq!(lacking(&text, file), Some(Vec::new()), "{text:?}");
        text
    }

    /// What the song has on top stays, what stood in the place of a line stays as a comment, and
    /// of two that have nothing to do with each other both are there.
    #[test]
    fn a_line_comes_in_and_none_goes() {
        let more = SONG.to_string() + "# more\n";
        assert_eq!(with(&more, &(SONG.to_string() + "A4:2\n")), SONG.to_string() + "A4:2\n# more\n");
        assert_eq!(with(&more, &SONG.replace("D4", "E4")), more.replace("C4:1 D4", "C4:1 E4\n# C4:1 D4"));
        assert_eq!(with(&more, &SONG.replace("120", "97")), more.replace("bpm 120", "bpm 97\n# bpm 120"));
        assert_eq!(with(&more, SONG), more);
        assert_eq!(with(SONG.trim_end(), &(SONG.to_string() + "A4:2\nB4:2\n")), SONG.to_string() + "A4:2\nB4:2");
        // (a line that has only gone somewhere else is no new one)
        assert_eq!(with("bpm 120\ntrack bass\nG4:4\nC4:1 D4\n", SONG), "bpm 120\ntrack bass\nG4:4\nC4:1 D4\n");
    }

    /// A new track comes with all its lines, and takes none from another one.
    #[test]
    fn a_track_stays_in_one_piece() {
        let [pad, bell] = ["\ntrack pad\nF4:4\n", "\ntrack bell\nE5:4\nA4:4\n"];
        let both = with(&(SONG.to_string() + pad), &(SONG.to_string() + bell));
        assert_eq!(both, SONG.to_string() + pad + &bell[1..]);
        let louder = with(&SONG.replace("bass", "bass vol=0.5"), &SONG.replace("bass", "bass vol=0.8"));
        assert_eq!(louder, SONG.replace("bass", "bass vol=0.8\n# track bass vol=0.5"));
    }

    /// Only what Patina has put there is taken: it's deleted after that.
    #[test]
    fn no_other_file_is_taken() {
        let dir = std::env::temp_dir().join(format!("patina-take-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("x.song");
        let names = ["x.song", "y.before.song", "x.lark.song", "x.before-that.song", "x.before.song", "x.lark.before-2.song"];
        names.iter().for_each(|name| std::fs::write(dir.join(name), SONG.to_string() + "A4:2\n").unwrap());
        std::fs::write(&song, SONG.to_string() + "# more\n").unwrap();
        for name in &names[..4] {
            assert!(take(&song, Path::new(name)).is_err_and(|why| why.contains("is no file that")), "{name}");
        }
        assert!(take(&song, &dir.join("elsewhere/x.before.song")).is_err());
        assert_eq!(said(&song, &["x.before.song".into()]).rsplit_once(" It's in "), Some((
            "what somebody saved too late, or just before Patina was ended, isn't in the song. \
             `patina join x.song --take x.before.song` puts it in and shows it.",
            "x.before.song",
        )));
        // (somebody has the song open, and hears it)
        let ada = House::open(&song, Some("ada")).unwrap();
        let has = "`A4:2` is in x.song";
        let gone = "x.song has all that x.before.song said, and x.before.song is deleted";
        assert_eq!(take(&song, Path::new("x.before.song")).unwrap(), [has, gone]);
        let whole = SONG.to_string() + "A4:2\n# more\n";
        assert_eq!(std::fs::read_to_string(&song).unwrap(), whole);
        let since = std::time::Instant::now();
        while ada.news(0).text != whole {
            assert!(since.elapsed().as_secs() < 15, "ada never heard of it: {}", ada.news(0).text);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(ada);
        // (nobody has, and there is nothing new in it)
        assert_eq!(take(&song, &dir.join("x.lark.before-2.song")).unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(&song).unwrap(), whole);
        assert!(names[..4].iter().all(|name| dir.join(name).exists()));
        assert!(names[4..].iter().all(|name| !dir.join(name).exists()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_with_a_space_can_be_told_to_a_shell() {
        assert_eq!([quoted("x.song"), quoted("my x's.song")], ["x.song", r"'my x'\''s.song'"]);
    }
}

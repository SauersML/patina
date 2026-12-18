// `patina patches`: the library, listed, searched and played.
//
// A patch file introduces itself in its opening comment, so the sound and
// what is said about it can't drift apart:
//
//   # Dew: a small round pluck with air around it.
//   # for: high patterns behind a voice
//   # tags: pluck soft clean high        (the first one is its family)
//   # keys: C4..C7                       (where it was voiced and measured)
//   # wheel: vibrato
//   # play: 96 | G5:0.5 D5:0.5 B5:1      (tempo, `gate=` if it isn't 0.92, notes)
//
// The engine reads none of this. `play` is written in the song language and
// is all it takes to make a song: `patina patches tin-bell --song` prints it.

use crate::patch::{before_the_block, blocks, BUILT_IN, FACTORY};
use crate::render::{render_with, RenderOptions};
use crate::song::{note_from_text, params_from_patch, parse_song_text, patch_lines, Param, PARAM_DEFS};
use std::sync::OnceLock;

pub const USAGE: &str = "\
patina patches                          the library by family, and every other name
patina patches bass mono                those that match all the words
patina patches tin-bell                 one patch: what it's for and its phrase
patina patches tin-bell --render b.wav  hear the phrase (options as for --render)
patina patches tin-bell --song          the phrase as a song, to go on from
patina patches --page                   docs/patches.md";

/// What a patch says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card<'a> {
    /// The name songs use: `patch=tin-bell`. (Two old ones have a longer file
    /// name than menu name: Choir and Thunder.)
    pub id: String,
    pub name: &'a str,
    pub about: String,
    pub purpose: &'a str,
    pub tags: Vec<&'a str>,
    pub keys: &'a str,
    /// `keys` as MIDI notes, both included.
    pub range: Option<(u8, u8)>,
    pub wheel: &'a str,
    /// Tempo and options, then the notes.
    pub play: Option<(&'a str, &'a str)>,
    /// Voice cards one note takes, of the plugin's eight.
    pub cards: usize,
}

/// A line of the opening comment that is for the list and not for a reader,
/// `tags: pluck soft`: its word and what follows.
pub fn label(line: &str) -> Option<(&str, &str)> {
    let (word, rest) = line.split_once(": ")?;
    ["for", "tags", "keys", "wheel", "play"].contains(&word).then(|| (word, rest.trim()))
}

/// A patch's card, or None for a patch without tags. One without a phrase
/// has a card (a menu wants its family) but isn't in the library.
pub fn card<'a>(name: &'a str, text: &'a str) -> Option<Card<'a>> {
    let mut card = Card { name, ..Card::default() };
    let mut about = Vec::new();
    let mut introducing = true;
    for line in text.lines().map_while(|l| l.strip_prefix('#')).map(str::trim) {
        match label(line) {
            Some(("for", v)) => card.purpose = v,
            Some(("tags", v)) => card.tags = v.split_whitespace().collect(),
            Some(("keys", v)) => {
                card.keys = v;
                let key = |s: &str| note_from_text(s).ok().map(|n| n.round() as u8);
                card.range = v.split_once("..").and_then(|(lo, hi)| key(lo).zip(key(hi)));
            }
            Some(("wheel", v)) => card.wheel = v,
            Some(("play", v)) => card.play = v.split_once(" | "),
            // The first paragraph is the description
            _ if line.is_empty() => introducing = false,
            _ if introducing => about.push(line),
            _ => {}
        }
    }
    card.tags.first()?;
    let about = about.join(" ");
    let about = about.strip_prefix(name).map_or(about.as_str(), |l| l.trim_start_matches([':', '\u{2014}', ' ']));
    card.about = about.to_string();
    card.id = name.to_lowercase().replace(' ', "-");
    card.cards = params_from_patch(before_the_block(text)).ok()?.unison.round() as usize;
    Some(card)
}

/// The families, in the order the list, the page and the shelf show them.
/// A "morph" is one sound that turns into another: the synth blocks.
pub const FAMILIES: [&str; 12] =
    ["bass", "lead", "pluck", "bell", "pad", "strings", "keys", "brass", "drum", "riser", "texture", "morph"];

/// The library: every patch with a phrase, by family. Within one it keeps the
/// order of the bank, whose places are fixed (patch.rs), so a patch added at
/// the bank's end still stands with its family here.
pub fn library() -> impl Iterator<Item = (Card<'static>, &'static str)> {
    let mut all: Vec<_> = FACTORY.iter().filter_map(|(name, text)| Some((card(name, text)?, *text))).collect();
    all.retain(|(c, _)| c.play.is_some());
    all.sort_by_key(|(c, _)| FAMILIES.iter().position(|f| *f == c.tags[0]));
    all.into_iter()
}

/// The other names a track can have after `patch=`: sounds without a phrase.
/// (A synth block goes after `synth=`, and the drums on the keys after `kit=`.)
fn others() -> Vec<&'static str> {
    let shown: Vec<String> = library().map(|(c, _)| c.id).collect();
    let drums = |text: &str| patch_lines(text).is_ok_and(|l| l.iter().any(|&(p, v)| p == Param::DrumKeys && v >= 0.5));
    let sounds = BUILT_IN.iter().filter(|(_, text)| !crate::synth::is_block(text) && !drums(text));
    sounds.map(|(name, _)| *name).filter(|name| !shown.iter().any(|id| id == name)).collect()
}

/// A built-in sound as the shelf shows it.
pub struct Entry {
    /// With a capital. (A song writes a synth block small: `synth=hull`.)
    pub name: String,
    /// Init has none and stands alone.
    pub family: &'static str,
    /// A sentence.
    pub says: String,
    pub text: &'static str,
}

/// The built-in sounds for the shelf: the bank, place by place, and the synth
/// blocks. Read once.
pub fn menu() -> &'static [Entry] {
    static MENU: OnceLock<Vec<Entry>> = OnceLock::new();
    MENU.get_or_init(|| {
        let entry = |&(name, text): &(&'static str, &'static str)| {
            let card = card(name, text).unwrap_or_default();
            let family = card.tags.first().copied().filter(|&family| family != "start");
            let says = capital(opening(&card.about)) + ".";
            Entry { name: capital(name), family: family.unwrap_or(""), says, text }
        };
        FACTORY.iter().chain(blocks()).map(entry).collect()
    })
}

fn capital(words: &str) -> String {
    let mut words = words.chars();
    let first = words.next().into_iter().flat_map(char::to_uppercase);
    first.chain(words).collect()
}

/// A patch's text by the name songs use.
fn built_in(id: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(name, _)| *name == id).map(|(_, text)| *text)
}

/// Every word is in the name, the description, the purpose or the tags.
fn matches(card: &Card, words: &[String]) -> bool {
    let all = format!("{} {} {} {}", card.id, card.about, card.purpose, card.tags.join(" ")).to_lowercase();
    words.iter().all(|w| all.contains(&w.to_lowercase()))
}

/// What a patch's lines say about `param`: the last one counts.
fn last(lines: &[(Param, f32)], param: Param) -> Option<f32> {
    lines.iter().rev().find(|(p, _)| *p == param).map(|(_, value)| *value)
}

/// The phrase as a song. A track's patch leaves the shared half (level,
/// echo, chorus, reverb, tape) to the song, so that half goes on a `set` line:
/// what the panel has, the patch over Init, wherever a song starts otherwise
/// (its room is open, for one).
fn phrase_song(card: &Card, text: &str) -> Result<String, String> {
    let (head, notes) = card.play.ok_or("no phrase")?;
    let mut head = head.split_whitespace();
    let bpm = head.next().ok_or("no tempo")?;
    let gate = head.find_map(|o| o.strip_prefix("gate=")).unwrap_or("0.92");
    let init = built_in("init").ok_or("no Init in the bank")?;
    let (start, panel) = (params_from_patch("")?, patch_lines(&format!("{init}\n{text}"))?);
    let shared = PARAM_DEFS.iter().filter(|d| !d.param.reaches_track(1));
    let set: Vec<String> = shared
        .filter_map(|d| Some((d, last(&panel, d.param)?)))
        .filter(|(d, value)| d.param.read(&start) != Some(*value))
        .map(|(d, value)| format!("{}={value}", d.name))
        .collect();
    Ok(format!(
        "# {}: {}\nbpm {bpm}\ngate {gate}\ntail 3\nset {}\ntrack it patch={} vel=0.8\n{notes}\n",
        card.name,
        card.about,
        set.join(" "),
        card.id,
    ))
}

/// The first sentence, and the next if that was only a word or two
/// ("acid. One saw, ...").
fn opening(about: &str) -> &str {
    let end = about.match_indices(". ").map(|(i, _)| i).find(|&i| i >= 16).unwrap_or(about.len());
    about[..end].trim_end_matches('.')
}

fn list(cards: &[(Card, &str)]) -> String {
    let mut out = String::new();
    let mut family = "";
    for (c, _) in cards {
        let tag = c.tags.first().copied().unwrap_or("");
        if tag != family {
            family = tag;
            out += &format!("\n{}\n", family.to_uppercase());
        }
        out += &format!("  {:<18}{:<9}{}\n", c.id, c.keys, opening(&c.about));
    }
    out
}

/// Names side by side, in lines of at most 78 letters.
fn rows(names: &[&str]) -> String {
    let (mut out, mut wide) = (String::new(), 78);
    for name in names {
        if wide + 1 + name.len() > 78 {
            out += "\n ";
            wide = 1;
        }
        out += &format!(" {name}");
        wide += 1 + name.len();
    }
    out
}

fn whole(c: &Card) -> String {
    let (head, notes) = c.play.unwrap_or_default();
    let cards = if c.cards == 1 { "1 voice a note".into() } else { format!("{} voices a note", c.cards) };
    format!(
        "{}: {}\n\n  for    {}\n  keys   {}\n  wheel  {}\n  tags   {}\n  cost   {cards}\n  play   {head} | {notes}\n",
        c.name,
        c.about,
        c.purpose,
        c.keys,
        c.wheel,
        c.tags.join(" "),
    )
}

/// docs/patches.md.
fn page() -> String {
    let mut out = String::from(
        "# The patches\n\nWritten by `patina patches --page` from the patch files themselves. \
         Each picture is its phrase: time from left to right, low notes at the bottom.\n\n\
         `patina patches tin-bell --render bell.wav` plays one.\n",
    );
    let mut family = "";
    for (c, _) in library() {
        if c.tags[0] != family {
            family = c.tags[0];
            out += &format!("\n## {}{}\n", family[..1].to_uppercase(), &family[1..]);
        }
        let (head, notes) = c.play.unwrap_or_default();
        let about = c.about[..1].to_uppercase() + &c.about[1..];
        out += &format!(
            "\n### {}\n{about} For {}.\n\n![{} played](patches/{}.png)\n\n`patch={}` · {} · wheel: {} · {}\n\n```\n{head} | {notes}\n```\n",
            c.name,
            c.purpose,
            c.name,
            c.id,
            c.id,
            c.keys,
            c.wheel,
            c.tags.join(", "),
        );
    }
    out += "\n## More names\n\nThese go after `patch=` as well. They have no phrase and no picture yet.\n\n";
    out += &others().iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(" \u{b7} ");
    out + "\n"
}

pub fn cli(args: &[String]) -> Result<(), String> {
    let mut words = args.to_vec();
    if words.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let mut flag = |name: &str| words.iter().position(|a| a == name).map(|i| words.remove(i)).is_some();
    let (page_wanted, song_wanted) = (flag("--page"), flag("--song"));
    if page_wanted {
        print!("{}", page());
        return Ok(());
    }
    let out = match words.iter().position(|a| a == "--render") {
        Some(i) if i + 1 < words.len() => {
            words.remove(i);
            Some(words.remove(i))
        }
        Some(_) => return Err("--render needs a file to write".into()),
        None => None,
    };
    let options = RenderOptions::from_args(&mut words)?;
    let mut found: Vec<_> = library().filter(|(c, _)| matches(c, &words)).collect();
    // A patch's own name means that patch, whoever else mentions it
    let id = words.join("-").to_lowercase();
    if let Some(i) = found.iter().position(|(c, _)| c.id == id) {
        found = vec![found.swap_remove(i)];
    }
    match (found.as_slice(), out) {
        ([], _) => Err(format!("no patch matches '{}' (patina patches lists them all)", words.join(" "))),
        ([(card, text)], out) if song_wanted || out.is_some() => {
            let song = phrase_song(card, text)?;
            match out {
                Some(path) => render_with(parse_song_text(&song)?, &path, &options).map_err(|e| e.to_string()),
                None => Ok(print!("{song}")),
            }
        }
        (many, out) if song_wanted || out.is_some() => {
            Err(format!("{} patches match '{}': name one", many.len(), words.join(" ")))
        }
        ([(card, _)], _) => Ok(print!("{}", whole(card))),
        (many, _) => {
            print!("{}", list(many));
            if words.is_empty() {
                println!("\nMORE NAMES FOR patch={}", rows(&others()));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every card is complete, its name is its file's, and its phrase is a
    /// song that stays inside the keys it names.
    #[test]
    fn every_patch_introduces_itself() {
        let mut seen = 0;
        for (c, text) in library() {
            seen += 1;
            assert_eq!(built_in(&c.id), Some(text), "{}", c.id);
            assert!(!c.about.is_empty() && !c.purpose.is_empty() && !c.wheel.is_empty(), "{}", c.id);
            assert!(c.tags.len() >= 2, "{}", c.id);
            let song = phrase_song(&c, text).unwrap();
            let song = parse_song_text(&song).unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(song.warnings.is_empty(), "{}: {:?}", c.id, song.warnings);
            let (lo, hi) = c.range.unwrap_or_else(|| panic!("{}: keys {}", c.id, c.keys));
            for n in song.events.iter().filter_map(note) {
                assert!((lo..=hi).contains(&n), "{}: note {n} is outside {}", c.id, c.keys);
            }
        }
        assert!(seen >= 11, "{seen} patches in the library");
    }

    /// Whoever writes one of the other names gets a sound, and no name that works is left out.
    #[test]
    fn every_name_that_a_track_can_have_is_listed() {
        let others = others();
        for (name, _) in BUILT_IN {
            let listed = others.contains(name) || library().any(|(c, _)| c.id == *name);
            let song = parse_song_text(&format!("track a patch={name}\nC3\n"));
            assert_eq!(listed, song.is_ok(), "{name}: {:?}", song.err());
        }
        assert!(rows(&others).lines().all(|line| line.len() <= 78));
    }

    fn note(e: &crate::song::SongEvent) -> Option<u8> {
        match e.kind {
            crate::song::EventKind::NoteOn { note, .. } => Some(note),
            _ => None,
        }
    }

    #[test]
    fn a_card_without_a_phrase_still_has_a_family() {
        let text = "# Init \u{2014} a plain start: one saw,\n# dry.\n#\n# More for the curious.\n# tags: keys plain\n\n# Oscillators\nwaveform 2\n";
        let c = card("Init", text).unwrap();
        assert_eq!((c.about.as_str(), c.tags, c.range, c.play), ("a plain start: one saw, dry.", vec!["keys", "plain"], None, None));
        let c = card("Dew", "# Dew: round.\n# tags: pluck soft\n# keys: C4..F#7\n").unwrap();
        assert_eq!(c.range, Some((60, 102)));
        assert!(card("Bare", "# Bare: no tags\nwaveform 2\n").is_none());
    }

    #[test]
    fn every_patch_in_the_bank_has_a_family() {
        for (name, text) in FACTORY {
            assert!(card(name, text).is_some(), "{name} has no `# tags:` line");
        }
    }

    /// The shelf wants a family and a sentence of a synth block too, and the
    /// mod wheel turns its first knob.
    #[test]
    fn every_synth_block_introduces_itself() {
        assert!(crate::patch::blocks().count() >= 7);
        for (name, text) in crate::patch::blocks() {
            let c = card(name, text).unwrap_or_else(|| panic!("{name} has no `# tags:` line"));
            assert_eq!(c.tags[0], "morph", "{name}");
            assert!(FAMILIES.contains(&c.tags[0]) && c.about.contains(' '), "{name}: {}", c.about);
            let blocks = crate::synth::Blocks::read(text, &[]).unwrap();
            assert_eq!(c.wheel, blocks.first().unwrap().knobs[0].name, "{name}");
        }
    }

    /// The phrase plays a patch as the panel does: the track has the voice
    /// half, the `set` line the shared one.
    #[test]
    fn a_patch_is_the_same_in_a_song_as_on_the_panel() {
        let init = built_in("init").unwrap();
        for (c, text) in library() {
            let song = phrase_song(&c, text).unwrap();
            let set = song.lines().find_map(|l| l.strip_prefix("set ")).unwrap();
            let set = patch_lines(&set.replace(' ', "\n").replace('=', " ")).unwrap();
            let (start, track) = (params_from_patch("").unwrap(), params_from_patch(text).unwrap());
            let all = format!("{init}\n{text}");
            let (lines, panel) = (patch_lines(&all).unwrap(), params_from_patch(&all).unwrap());
            // What can't be read back would pass unseen, and miss the `set` line
            for (param, _) in patch_lines(text).unwrap() {
                assert!(param.read(&panel).is_some(), "{} names {}", c.id, param.name());
            }
            for def in PARAM_DEFS {
                let (song, panel) = if def.param.reaches_track(1) {
                    (def.param.read(&track), def.param.read(&panel))
                } else {
                    let start = def.param.read(&start);
                    (last(&set, def.param).or(start), last(&lines, def.param).or(start))
                };
                assert_eq!(song, panel, "{}: {}", c.id, def.name);
            }
        }
    }

    #[test]
    fn a_patch_that_names_no_room_is_played_dry() {
        let text = "# Bare: one saw.\n# tags: lead plain\n# play: 100 | C4:1\nwaveform 2\n";
        let song = phrase_song(&card("Bare", text).unwrap(), text).unwrap();
        assert!(song.contains("reverb_wet=0") && song.contains("volume=0.751"), "{song}");
    }

    #[test]
    fn every_family_is_one_of_ours() {
        for (c, _) in library() {
            assert!(FAMILIES.contains(&c.tags[0]), "{}: {}", c.id, c.tags[0]);
        }
    }

    #[test]
    fn the_page_is_the_library() {
        let docs = include_str!("../docs/patches.md");
        assert_eq!(docs, page(), "run `patina patches --page > docs/patches.md`");
    }

    #[test]
    fn words_narrow_the_list() {
        let find = |w: &[&str]| {
            let words: Vec<String> = w.iter().map(|w| w.to_string()).collect();
            library().filter(|(c, _)| matches(c, &words)).count()
        };
        assert!(find(&["bass"]) >= 3);
        assert!(find(&["bass", "acid"]) < find(&["bass"]));
        assert_eq!(find(&["bass", "xylophone"]), 0);
        assert_eq!(opening("acid. One saw, slides. Claws."), "acid. One saw, slides");
        assert_eq!(opening("a small round pluck."), "a small round pluck");
    }
}

//! Every song there is can be read. And, by hand, everything sounds as it did:
//!
//!     python3 scripts/same_sound.py COMMIT
//!
//! plays it all here and in COMMIT, and says what isn't the same to the last bit, and from which second on. "All" is every
//! song in songs/, films/, bench/ and the pages; every patch, on a track and under the hands; and every setting, one at a
//! time, where it can be heard. It is for a change that nobody should hear. How far one goes that is meant to be heard:
//! scripts/compare_songs.py.
//!
//! HASH_ONLY=anneal,patch plays only what has one of these words in its name.

use patina::drums::DRUM_CHANNEL;
use patina::patch::{self, BUILT_IN};
use patina::song::{parse_song_text, read_song, render_offline, Curve, EventKind, Param, Song, PARAM_DEFS};
use patina::voice_manager::VoiceManager;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const RATE: usize = 48_000;

/// The song files, by name.
fn files() -> Vec<String> {
    let inside = |dir: &str| {
        let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path().to_str().unwrap().replace('\\', "/"));
        all.collect::<BTreeSet<_>>()
    };
    let films = inside("films").into_iter().filter(|film| Path::new(film).is_dir());
    let folders = ["songs".to_string(), "bench".to_string()].into_iter().chain(films);
    folders.flat_map(|folder| inside(&folder)).filter(|file| file.ends_with(".song")).collect()
}

/// `what` of every number below `n`, on all processors.
fn each<T: Send>(n: usize, what: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let it = what(i);
                done.lock().unwrap().insert(i, it);
            });
        }
    });
    done.into_inner().unwrap().into_values().collect()
}

/// The recordings that songs name aren't in the repo. A made-up voice stands in for them.
struct StandIns(PathBuf);

impl StandIns {
    fn new(what_for: &str) -> Self {
        let here = StandIns(std::env::temp_dir().join(format!("patina-{what_for}-{}", std::process::id())));
        std::fs::create_dir_all(&here.0).unwrap();
        for (name, seconds) in [("note", 3), ("take", 60), ("voice", 330), ("pitch", 330)] {
            let sound = if name == "pitch" { vec![57.0; seconds * 24_000] } else { voice(seconds) };
            patina::tune::cli::write_wav(&here.named(name), &sound, &sound, 24_000).unwrap();
        }
        here
    }

    fn named(&self, name: &str) -> String {
        self.0.join(name).with_extension("wav").to_str().unwrap().to_string()
    }

    fn read(&self, path: &str) -> Result<Song, String> {
        let written = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut text = written.clone();
        for word in written.split_whitespace().filter(|word| word.ends_with(".wav")) {
            let Some((key, _)) = word.split_once('=') else { continue };
            let name = match key {
                "wav" => "voice",
                "pitch" => "pitch",
                _ => "take",
            };
            text = text.replace(word, &format!("{key}=\"{}\"", self.named(name)));
        }
        read_song(path, &text)
    }
}

impl Drop for StandIns {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two notes a second, each a buzz that begins with an s.
fn voice(seconds: usize) -> Vec<f32> {
    let (mut phase, mut noise) = (0.0f32, 1u32);
    let sample = |i: usize| {
        let (note, at) = (i / 12_000, (i % 12_000) as f32 / 12_000.0);
        let hz = [220.0, 261.6, 329.6, 293.7, 196.0, 246.9, 164.8, 349.2][note % 8];
        phase = (phase + hz / 24_000.0).fract();
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (noise as f32 / u32::MAX as f32 - 0.5) * if at < 0.1 { 0.4 } else { 0.01 };
        let loud = (at * 40.0).min(1.0) * ((1.0 - at) * 6.0).min(1.0);
        loud * (hiss + 0.5 * (1.0 - phase).powi(6) - 0.07)
    };
    (0..seconds * 24_000).map(sample).collect()
}

/// Also those whose recordings nobody else has: a setting or a word that goes takes no song with it.
#[test]
fn every_song_can_be_read() {
    let (songs, stand_ins) = (files(), StandIns::new("read"));
    assert!(songs.len() > 100, "only {} songs", songs.len());
    let wrong = each(songs.len(), |i| {
        let song = match stand_ins.read(&songs[i]) {
            Ok(song) => song,
            Err(e) => return Some(format!("{}: {e}", songs[i])),
        };
        let plays = |kind: &EventKind| {
            use EventKind::*;
            matches!(kind, NoteOn { .. } | SliceOn { .. } | Guitar { .. } | Violin { .. })
        };
        let in_order = song.events.windows(2).all(|two| two[0].time <= two[1].time);
        (!in_order || !song.events.iter().any(|e| plays(&e.kind))).then(|| format!("{}: no notes in order", songs[i]))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {} songs:\n{}", wrong.len(), songs.len(), wrong.join("\n"));
}

/// A number for every second of a sound.
fn prints(sound: impl Iterator<Item = (f32, f32)>) -> String {
    let mut all: Vec<u64> = Vec::new();
    for (i, (l, r)) in sound.enumerate() {
        if i % RATE == 0 {
            all.push(0xcbf29ce484222325);
        }
        let last = all.last_mut().unwrap();
        for byte in [l, r].iter().flat_map(|x| x.to_bits().to_le_bytes()) {
            *last = (*last ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }
    all.iter().map(|print| format!("{print:016x}")).collect::<Vec<_>>().join(" ")
}

fn played(song: &Song) -> String {
    prints(render_offline(song, RATE as f32))
}

/// The song, if the reader has nothing to say about it.
fn taken(text: &str) -> Option<Song> {
    parse_song_text(text).ok().filter(|song| song.warnings.is_empty())
}

/// A chord, a line under it and drums, with a sound from the shelf; after 0.75 s `turned` is set.
fn under_the_hands(sound: &str, turned: &str) -> String {
    let mut vm = VoiceManager::new(RATE as f32, 8);
    patch::load(&mut vm, sound).unwrap();
    [48, 60, 67].iter().for_each(|&key| vm.note_on(key, 0.8));
    prints((0..RATE * 5 / 2).map(|i| {
        let (step, begins) = (i / (RATE / 4), i % (RATE / 4) == 0);
        if begins && step < 8 {
            let low = [24, 26, 30, 34, 37, 39, 25, 31];
            if step > 0 {
                vm.note_off(low[step - 1]);
            }
            vm.note_on(low[step], 0.3 + 0.1 * step as f32);
            vm.note_on_channel([36, 38, 42, 46, 49, 51, 39, 45][step], 0.8, DRUM_CHANNEL);
        }
        if begins && step == 3 {
            patch::apply(&mut vm, turned).unwrap();
        }
        if begins && step == 8 {
            [48, 60, 67, 31].iter().for_each(|&key| vm.note_off(key));
        }
        vm.render_next()
    }))
}

/// Where a setting stands `x` of the way up.
fn at(param: Param, x: f32) -> f32 {
    match param.range() {
        (lo, hi, Curve::Lin) => lo + x * (hi - lo),
        (lo, hi, Curve::Log) => lo * (hi / lo).powf(x),
        (lo, hi, Curve::Step) => (lo + x * (hi - lo)).round(),
    }
}

/// What has to be on for a setting to be heard: the others of its family, `flt_mode` and `flt_cutoff` for `flt_q`.
fn beside(name: &str) -> Vec<(&'static str, f32)> {
    let family = |name: &str| name.split('_').next().unwrap().to_string();
    let others = PARAM_DEFS.iter().filter(|d| d.name != name && family(d.name) == family(name));
    let set = |d: &'static patina::song::ParamDef| match d.name {
        // (the others can't be heard on a tape that stands still)
        "tape_stop" if !name.starts_with("tape_stop") => None,
        "comp_in" => Some((d.name, 1.0)),
        _ => Some((d.name, at(d.param, 0.35))),
    };
    others.filter_map(set).collect()
}

/// One track `a` of each kind there is, with all that a setting may need to be heard.
fn tracks(stand_ins: &StandIns) -> Vec<(String, String)> {
    let drums = "track b kit=909 gain=0.3\nBD:0.5 [SD CH]:0.5 [RS OH]:0.5 [CP LT]:0.5 [MT CR]:0.5 [HT RD]:0.5 BD:1\n";
    let keys = "C3:0.5@0.5 [E3 G3]:0.5 C4>G3:1 C2:1@0.3 [C4 E4]:1";
    let bow = "A4:1@0.4 B4:1L C5>D5:1 [D4 A4]:0.5 E5:0.5v0.3";
    let pick = "E3:0.5 3/5:0.5h7:0.5 [E2 B2 E3]:1 5/3:1s7:0.5 R:0.5";
    let sung = "G3:1=HH-OW1-L-D [C4 E4]:2=AA-N G3:1=HH-OW1-M.";
    let macros = "macro a.m1 cutoff=300..3000\nmacro a.m2 resonance=0..2\nmacro a.m3 drive=0.5..3\nmacro a.m4 sub=0..1\n\
                  macro a.m5 noise_osc=0..1\nmacro a.m6 detune=0..20\nmacro a.m7 osc2_level=0..1\nmacro a.m8 filter_env=-2..2";
    let routes = "fm_from=b filter_fm_from=b ringmod_from=b feed_from=b spec_from=b duck=0.5 duck_from=b.level";
    let note = stand_ins.named("note");
    let kinds = [
        ("keys", format!("patch=init {routes} shape=x.xx body=glass..cathedral"), keys),
        ("macros", format!("patch=init\n{macros}"), keys),
        ("one 909", "kit=909".into(), "BD:0.5 [SD CH]:0.5 [RS OH]:0.5 [CP LT]:0.5 [MT CR]:0.5 [HT RD]:0.5 BD:1"),
        ("one break", "kit=break".into(), "BD:0.5 [SD CH]:0.5 BD:0.5 [SD OH]:0.5 [BD CR]:0.5 [SD RD]:0.5 BD:1"),
        ("vox", "vox".into(), sung),
        ("sample", format!("sample=\"{note}\" root=A3"), keys),
        ("throat", format!("sample=\"{note}\" root=A3 formant"), keys),
        ("pluck", "string excite=b".into(), keys),
        ("strike", "string=strike".into(), keys),
        ("bow", "string=bow".into(), keys),
        ("modal", "modal=bell excite=b".into(), keys),
        ("plate", "plate".into(), keys),
        ("bowed plate", "plate=steel plt_excite=1".into(), keys),
        ("additive", "additive".into(), keys),
        ("growl", "growl=roar,wow".into(), keys),
        ("piano", "piano".into(), keys),
        ("guitar", "guitar=steel".into(), pick),
        ("nylon", "guitar=nylon".into(), pick),
        ("violins", "violin players=4".into(), bow),
        ("violin", "violin=strad".into(), bow),
    ];
    let head = "bpm 120\ntail 0.5\ngrains gran_size=60 gran_density=30\n";
    let track = |(name, line, notes): (&str, String, &str)| {
        // (the macros' lines come after the track's)
        let (line, more) = line.split_once('\n').unwrap_or((&line, ""));
        (name.to_string(), format!("{head}{drums}track a {line}\n{notes}\n{more}\n"))
    };
    let mut all: Vec<_> = kinds.into_iter().map(track).collect();
    let mix = format!("{head}{drums}track c\n{keys}\ntrack v vox\n{sung}\ntrack s sample=\"{note}\" root=A3\n{keys}\n");
    all.push(("the mix".into(), mix));
    all
}

/// A setting turned in a song, on every kind of track where that is heard; one that the keys have in common with the
/// others only there. Without a track's name it turns the mix.
fn turned_in_a_song(name: &'static str, param: Param, tracks: &[(String, String)]) -> Vec<(String, String)> {
    let mut heard = Vec::new();
    for (kind, song) in tracks {
        let own = if kind == "the mix" { "" } else { "a." };
        let lane = |name: &str, value: String| format!("automate {own}{name}\n{value}\n");
        let (rest, up) = (at(param, 0.35), at(param, 0.7));
        if taken(&format!("{song}{}", lane(name, rest.to_string()))).is_none() {
            continue;
        }
        let mut song = song.clone();
        for (other, value) in beside(name) {
            let more = format!("{song}{}", lane(other, value.to_string()));
            song = if taken(&more).is_some() { more } else { song };
        }
        let sound = |value: String| taken(&format!("{song}{}", lane(name, value))).map(|song| played(&song));
        let (still, moved) = (sound(rest.to_string()), sound(format!("{rest} R:1.5 {up}:0.5")));
        if let Some(moved) = moved.filter(|_| still.is_some()).filter(|moved| Some(moved) != still.as_ref()) {
            heard.push((format!("setting {name}, {kind}"), moved));
            if kind == "keys" {
                return heard;
            }
        }
    }
    heard
}

/// The same setting turned while somebody plays.
fn turned_by_hand(name: &'static str, param: Param) -> Vec<(String, String)> {
    let init = BUILT_IN.iter().find(|(name, _)| *name == "init").unwrap().1;
    let others: String = beside(name).iter().map(|(other, value)| format!("{other} {value}\n")).collect();
    let set = |x: f32| format!("{name} {}\n", at(param, x));
    let sound = format!("{init}\n{others}{}", set(0.35));
    let (still, moved) = (under_the_hands(&sound, ""), under_the_hands(&sound, &set(0.7)));
    if still == moved {
        return Vec::new();
    }
    vec![(format!("setting {name}, under the hands"), moved)]
}

fn a_patch(name: &str, text: &str) -> Vec<(String, String)> {
    let notes = "C2:0.5@0.5 [C3 G3 E4]:1 C4>G4:1 C5:0.5@1 [C4 E4]:1";
    let song = |word: &str, more: &str| taken(&format!("bpm 120\ntail 1\ntrack a {word}={name}\n{notes}\n{more}"));
    let wheel = "automate a.mod_wheel\n0 R:1.5 1:1\n";
    let song = song("patch", wheel).or_else(|| song("patch", "")).or_else(|| song("synth", ""));
    let mut all: Vec<_> = song.iter().map(|song| (format!("patch {name}, on a track"), played(song))).collect();
    if !text.lines().any(|line| line.starts_with("synth ")) {
        all.push((format!("patch {name}, under the hands"), under_the_hands(text, "mod_wheel 1")));
    }
    all
}

/// What isn't the same in two lists of names and prints.
fn differences(before: &str, now: &str) -> Vec<String> {
    let read = |list: &'static str, text: &str| -> BTreeMap<String, (&'static str, Vec<String>)> {
        let line = |line: &str| {
            let (name, prints) = line.split_once('\t')?;
            Some((name.to_string(), (list, prints.split(' ').map(String::from).collect())))
        };
        text.lines().filter_map(line).collect()
    };
    let (before, now) = (read("only before", before), read("only now", now));
    let names: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
    let told = |name: &String| match (before.get(name), now.get(name)) {
        (Some((_, a)), Some((_, b))) => {
            let apart: Vec<usize> = (0..a.len().max(b.len())).filter(|&i| a.get(i) != b.get(i)).collect();
            let first = apart.first()?;
            Some(format!("{name}: from second {first} on, {} of {} seconds", apart.len(), b.len()))
        }
        (one, other) => one.or(other).map(|(list, _)| format!("{name}: {list}")),
    };
    names.into_iter().filter_map(told).collect()
}

#[test]
#[ignore = "python3 scripts/same_sound.py COMMIT runs it, here and there"]
fn everything_sounds_as_before() {
    let stand_ins = StandIns::new("same");
    let tracks = tracks(&stand_ins);
    let refused = tracks.iter().filter_map(|(kind, song)| {
        let said = parse_song_text(song).map_or_else(|e| e, |song| song.warnings.join("\n"));
        (!said.is_empty()).then(|| format!("{kind}: {said}\n{song}"))
    });
    let refused: Vec<String> = refused.collect();
    assert!(refused.is_empty(), "{}", refused.join("\n"));
    type Piece<'a> = (String, Box<dyn Fn() -> Vec<(String, String)> + Sync + 'a>);
    let mut pieces: Vec<Piece> = Vec::new();
    for file in files() {
        let (name, stand_ins) = (file.clone(), &stand_ins);
        let play = move || {
            let song = stand_ins.read(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
            vec![(file.clone(), played(&song))]
        };
        pieces.push((name, Box::new(play)));
    }
    let pages = std::fs::read_dir("docs").unwrap().map(|e| e.unwrap().path().to_str().unwrap().replace('\\', "/"));
    for page in pages.chain(["README.md".into()]).filter(|page| page.ends_with(".md")) {
        let text = std::fs::read_to_string(&page).unwrap();
        for (i, song) in text.split("\n```song\n").skip(1).enumerate() {
            let song = song.split("\n```").next().unwrap().to_string();
            let name = format!("{page}, song {}", i + 1);
            let play = {
                let name = name.clone();
                move || vec![(name.clone(), played(&parse_song_text(&song).unwrap()))]
            };
            pieces.push((name, Box::new(play)));
        }
    }
    for (name, text) in BUILT_IN {
        pieces.push((format!("patch {name}"), Box::new(move || a_patch(name, text))));
    }
    for d in PARAM_DEFS {
        let tracks = &tracks;
        let play = move || [turned_in_a_song(d.name, d.param, tracks), turned_by_hand(d.name, d.param)].concat();
        pieces.push((format!("setting {}", d.name), Box::new(play)));
    }
    if let Ok(only) = std::env::var("HASH_ONLY") {
        pieces.retain(|(name, _)| only.split(',').any(|word| name.contains(word)));
    }

    let heard = each(pieces.len(), |i| {
        let start = std::time::Instant::now();
        let heard = (pieces[i].1)();
        println!("{:6.1} s  {}: {}", start.elapsed().as_secs_f32(), pieces[i].0, heard.len());
        heard
    });
    let silent = pieces.iter().zip(&heard).filter(|(_, heard)| heard.is_empty()).map(|(piece, _)| piece.0.as_str());
    let silent: Vec<&str> = silent.collect();
    println!("\nnobody hears {} of {}: {}", silent.len(), pieces.len(), silent.join(", "));
    let now: String = heard.concat().iter().map(|(name, prints)| format!("{name}\t{prints}\n")).collect();
    println!("{} sounds", now.lines().count());
    if let Ok(path) = std::env::var("HASH_OUT") {
        std::fs::write(path, &now).unwrap();
    }
    if let Ok(path) = std::env::var("HASH_BEFORE") {
        let changed = differences(&std::fs::read_to_string(path).unwrap(), &now);
        assert!(changed.is_empty(), "{} don't sound as before:\n{}", changed.len(), changed.join("\n"));
        println!("all of them as before, to the last bit");
    }
}

// Patch (preset) system, in the spirit of US 3,981,218 ("Preset System for
// Electronic Musical Instrument"): one selection switches every functional
// block of the synthesizer at once. A patch is a plain-text list of
// `param value` lines using the SAME parameter names as song automation, so
// patches, songs, and knobs all speak one language. Applying a patch just
// calls the live setters — the UI follows automatically, and you can click
// through presets while holding a chord to morph the sound underneath it.

use crate::macros::{self, Wiring};
use crate::song::{Param, ParseFinite, PARAM_DEFS};
use crate::voice_manager::{ParamValues, VoiceManager};
use std::path::{Path, PathBuf};

/// The factory bank, embedded so the binary is self-contained.
pub const FACTORY: &[(&str, &str)] = &[
    ("Init", include_str!("../patches/init.patch")),
    ("Ember", include_str!("../patches/ember.patch")),
    ("Tidewater", include_str!("../patches/tidewater.patch")),
    ("Glasswing", include_str!("../patches/glasswing.patch")),
    ("Sea of Dials", include_str!("../patches/sea-of-dials.patch")),
    ("Aurora", include_str!("../patches/aurora.patch")),
    ("Vellum", include_str!("../patches/vellum.patch")),
    ("Choir", include_str!("../patches/cassette-choir.patch")),
    ("Thunder", include_str!("../patches/thunder-organ.patch")),
    ("Lantern", include_str!("../patches/lantern.patch")),
    ("Tears", include_str!("../patches/tears.patch")),
    ("Fathom", include_str!("../patches/fathom.patch")),
    ("Warehouse", include_str!("../patches/warehouse.patch")),
    ("Bocuma", include_str!("../patches/bocuma.patch")),
    ("Kaini", include_str!("../patches/kaini.patch")),
    // The drums on the usual drum keys (`dr_keys 1`)
    ("909 Kit", include_str!("../patches/909-kit.patch")),
    ("Hard 909 Kit", include_str!("../patches/hard-909-kit.patch")),
    ("Break Kit", include_str!("../patches/break-kit.patch")),
    ("Dusty Break Kit", include_str!("../patches/dusty-break-kit.patch")),
    ("Growler", include_str!("../patches/growler.patch")),
    // The library (patches.rs). A host's preset list and a MIDI program
    // change pick a patch by its place here: nothing ever moves, and new
    // patches go at the end, whatever their family.
    ("Tar Pit", include_str!("../patches/tar-pit.patch")),
    ("Wet Cat", include_str!("../patches/wet-cat.patch")),
    ("Rubber Boots", include_str!("../patches/rubber-boots.patch")),
    ("Kite String", include_str!("../patches/kite-string.patch")),
    ("Rain Check", include_str!("../patches/rain-check.patch")),
    ("Tin Bell", include_str!("../patches/tin-bell.patch")),
    ("Cathedral Glass", include_str!("../patches/cathedral-glass.patch")),
    ("String Theory", include_str!("../patches/string-theory.patch")),
    ("Kitchen Light", include_str!("../patches/kitchen-light.patch")),
    ("Big Band of One", include_str!("../patches/big-band-of-one.patch")),
    ("Rubber Bucket", include_str!("../patches/rubber-bucket.patch")),
    ("Basement", include_str!("../patches/basement.patch")),
    ("Velvet Rope", include_str!("../patches/velvet-rope.patch")),
    ("Chainsaw Lullaby", include_str!("../patches/chainsaw-lullaby.patch")),
    ("Late Bus", include_str!("../patches/late-bus.patch")),
    ("Corduroy", include_str!("../patches/corduroy.patch")),
    ("Fog Lamp", include_str!("../patches/fog-lamp.patch")),
    ("Knuckles", include_str!("../patches/knuckles.patch")),
    ("Long Boom", include_str!("../patches/long-boom.patch")),
    ("Hollow Log", include_str!("../patches/hollow-log.patch")),
    ("Sunday Driver", include_str!("../patches/sunday-driver.patch")),
    ("Good Posture", include_str!("../patches/good-posture.patch")),
    ("Neon Sign", include_str!("../patches/neon-sign.patch")),
    ("Paper Plane", include_str!("../patches/paper-plane.patch")),
    ("Ghost Nephew", include_str!("../patches/ghost-nephew.patch")),
    ("Bee Line", include_str!("../patches/bee-line.patch")),
    ("Steel Wool", include_str!("../patches/steel-wool.patch")),
    ("Arcade Heart", include_str!("../patches/arcade-heart.patch")),
    ("Slow Whine", include_str!("../patches/slow-whine.patch")),
    ("Dew", include_str!("../patches/dew.patch")),
    ("Thumb Piano", include_str!("../patches/thumb-piano.patch")),
    ("Cat Gut", include_str!("../patches/cat-gut.patch")),
    ("Harp Seal", include_str!("../patches/harp-seal.patch")),
    ("Hiccup", include_str!("../patches/hiccup.patch")),
    ("Harbour Lights", include_str!("../patches/harbour-lights.patch")),
    ("Glass Marbles", include_str!("../patches/glass-marbles.patch")),
    ("Town Hall", include_str!("../patches/town-hall.patch")),
    ("Church Mouse", include_str!("../patches/church-mouse.patch")),
    ("Warm Bath", include_str!("../patches/warm-bath.patch")),
    ("Slow Dawn", include_str!("../patches/slow-dawn.patch")),
    ("Breath on Glass", include_str!("../patches/breath-on-glass.patch")),
    ("Wool Blanket", include_str!("../patches/wool-blanket.patch")),
    ("Wide Awake", include_str!("../patches/wide-awake.patch")),
    ("Night Shift", include_str!("../patches/night-shift.patch")),
    ("Moth Wings", include_str!("../patches/moth-wings.patch")),
    ("Tape Ghost", include_str!("../patches/tape-ghost.patch")),
    ("Reed Room", include_str!("../patches/reed-room.patch")),
    ("Digital Tuesday", include_str!("../patches/digital-tuesday.patch")),
    ("Funky Elbow", include_str!("../patches/funky-elbow.patch")),
    ("Organ Donor", include_str!("../patches/organ-donor.patch")),
    ("Saturday Organ", include_str!("../patches/saturday-organ.patch")),
    ("Foghorn Choir", include_str!("../patches/foghorn-choir.patch")),
    ("Brass Tacks", include_str!("../patches/brass-tacks.patch")),
    ("High Jump", include_str!("../patches/high-jump.patch")),
    ("Boot Room", include_str!("../patches/boot-room.patch")),
    ("Wet Newspaper", include_str!("../patches/wet-newspaper.patch")),
    ("Bessie", include_str!("../patches/bessie.patch")),
    ("Zip Tie", include_str!("../patches/zip-tie.patch")),
    ("Kettle", include_str!("../patches/kettle.patch")),
    ("Fall Guy", include_str!("../patches/fall-guy.patch")),
    ("Seashell", include_str!("../patches/seashell.patch")),
    ("Engine Room", include_str!("../patches/engine-room.patch")),
    ("Sonar", include_str!("../patches/sonar.patch")),
];

macro_rules! built_in {
    ($($name:literal)*) => { &[$(($name, include_str!(concat!("../patches/", $name, ".patch")))),*] };
}

/// Every patch in patches/, by the name a song calls it (`patch=sunbass`), so
/// that a song plays wherever Patina is started. The list in the window and in
/// a host is FACTORY, not this.
pub const BUILT_IN: &[(&str, &str)] = built_in![
    "909-kit" "acidline" "aerial-bass" "aerial-pad" "anneal" "arpeggio" "arpwash" "aurora" "beacon"
    "big-band-of-one" "bocuma" "break-kit" "cassette-choir" "cathedral-glass" "claude-drive" "clavier"
    "cloud" "cloudburst" "commonrail" "deepsine" "depthcharge" "doorchime" "dreampad" "drone" "dusty-break-kit"
    "ember" "farvoice" "fathom" "feltkeys" "floor" "ghostpads" "glass-anemone" "glassdyad" "glasshigh"
    "glasslead" "glasswing" "glintbell" "gritlow" "growler" "hard-909-kit" "hardkick" "heartbass"
    "heliograph" "hollowpad" "hull" "hush" "init" "kaini" "kaini-b" "kick808" "kitchen-light" "kite-string" "lantern"
    "livewire" "lockstep" "loopvoice" "lowglow" "mallet" "midair" "moths" "musicbox" "mutter" "nc-bass"
    "nc-bed" "nc-glass" "nc-keys" "nc-lead" "nc-pluck" "nostalgia-lead" "peppermint" "pingkit"
    "pulsechord" "quartz" "rain-check" "rawbass" "rawkick" "ringbell" "riser" "rubber-boots"
    "rubber-bucket" "rust-engine" "sea-of-dials" "skynote" "slapbass" "slowkit" "softpad" "stormglass"
    "storylead" "string-theory" "sunbass" "sunbell" "sunlead" "sunpads" "superwall" "syncscream"
    "tar-pit" "tears" "tessera-bass" "tessera-bell" "tessera-breath" "tessera-marimba" "tessera-organ"
    "tessera-reed" "thunder-organ" "tidal" "tidewater" "tin-bell" "tungsten" "undertow" "vellum"
    "velvet-fracture-voice" "warehouse" "warmcore" "warmvoice" "wet-cat" "whistle" "wurly"
    "909-kit" "acidline" "aerial-bass" "aerial-pad" "arcade-heart" "arpeggio" "arpwash" "aurora"
    "basement" "beacon" "bee-line" "bessie" "big-band-of-one" "bocuma" "boot-room" "brass-tacks"
    "break-kit" "breath-on-glass" "cassette-choir" "cat-gut" "cathedral-glass" "chainsaw-lullaby"
    "church-mouse" "claude-drive" "clavier" "cloud" "commonrail" "corduroy" "deepsine" "depthcharge"
    "dew" "digital-tuesday" "doorchime" "dreampad" "drone" "dusty-break-kit" "ember" "engine-room"
    "fall-guy" "farvoice" "fathom" "feltkeys" "floor" "fog-lamp" "foghorn-choir" "funky-elbow"
    "ghost-nephew" "ghostpads" "glass-anemone" "glass-marbles" "glassdyad" "glasshigh" "glasslead"
    "glasswing" "glintbell" "good-posture" "gritlow" "growler" "harbour-lights" "hard-909-kit"
    "hardkick" "harp-seal" "heartbass" "heliograph" "hiccup" "high-jump" "hollow-log" "hollowpad" "init"
    "kaini" "kaini-b" "kettle" "kick808" "kitchen-light" "kite-string" "knuckles" "lantern" "late-bus"
    "livewire" "long-boom" "loopvoice" "lowglow" "mallet" "moth-wings" "moths" "musicbox" "mutter"
    "nc-bass" "nc-bed" "nc-glass" "nc-keys" "nc-lead" "nc-pluck" "neon-sign" "night-shift"
    "nostalgia-lead" "organ-donor" "paper-plane" "peppermint" "pingkit" "pulsechord" "quartz"
    "rain-check" "rawbass" "rawkick" "reed-room" "ringbell" "riser" "rubber-boots" "rubber-bucket"
    "rust-engine" "saturday-organ" "sea-of-dials" "seashell" "skynote" "slapbass" "slow-dawn"
    "slow-whine" "slowkit" "softpad" "sonar" "steel-wool" "storylead" "string-theory" "sunbass"
    "sunbell" "sunday-driver" "sunlead" "sunpads" "superwall" "syncscream" "tape-ghost" "tar-pit"
    "tears" "tessera-bass" "tessera-bell" "tessera-breath" "tessera-marimba" "tessera-organ"
    "tessera-reed" "thumb-piano" "thunder-organ" "tidal" "tidewater" "tin-bell" "town-hall" "tungsten"
    "vellum" "velvet-fracture-voice" "velvet-rope" "warehouse" "warm-bath" "warmcore" "warmvoice"
    "wet-cat" "wet-newspaper" "whistle" "wide-awake" "wool-blanket" "wurly" "zip-tie"
];

/// A `#` starts a comment at line start or after whitespace (same rule as
/// the song DSL, so F#4-style tokens would survive if ever used here).
fn strip_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &raw[..i];
        }
    }
    raw
}

/// Init's setting for `param`, if Init names it. Init is the power-on
/// state and the reset position of every control, in the app panel (without
/// a song) and in every plugin host alike, so each of them reads its default
/// here rather than keeping a list of its own.
pub fn init_value(param: Param) -> Option<f32> {
    if param.macro_slot().is_some() {
        return Some(0.0); // Init has no macros
    }
    let name = param.name();
    FACTORY[0]
        .1
        .lines()
        .filter_map(|raw| {
            let mut it = strip_comment(raw).split_whitespace();
            (it.next()? == name).then(|| it.next()?.parse::<f32>().ok())?
        })
        .last()
}

/// Select a patch: every block of the panel moves at once (US 3,981,218),
/// so the patch is laid over Init rather than over whatever the last patch
/// left behind. A patch that does not mention a control gets Init's
/// setting for it. Before this, a patch's sound depended on the previous
/// selection: a 49-line patch clicked after Warehouse kept Warehouse's
/// unison, reverb tone and mixer levels.
///
/// A patch that Patina saved names every control there was. If it doesn't say
/// which 909, there was only the first.
pub fn load(vm: &mut VoiceManager, text: &str) -> Result<(), String> {
    vm.play_panel();
    vm.set_macros(0, Wiring::default());
    apply(vm, FACTORY[0].1)?;
    let which = Param::Drum909;
    if text.starts_with(SAVED) && !text.lines().any(|line| line.split_whitespace().next() == Some(which.name())) {
        vm.set(which, crate::drums::SAVED_909);
    }
    apply(vm, text)
}

/// Lay `text`'s lines over the current state (song automation and
/// incremental edits); selecting a whole patch, from the panel or by a MIDI
/// program change, goes through [`load`]. A text with a mistake sets nothing.
pub fn apply(vm: &mut VoiceManager, text: &str) -> Result<(), String> {
    let wiring = check(text)?;
    if !wiring.is_empty() {
        vm.set_macros(0, wiring);
    }
    each(text, &wiring, &mut |param, value| vm.set(param, value))
}

/// Whether every line of a patch can be read; its macros.
pub(crate) fn check(text: &str) -> Result<Wiring, String> {
    let wiring = Wiring::of_patch(text)?;
    each(text, &wiring, &mut |_, _| ())?;
    Ok(wiring)
}

/// What the lines of a patch set, one after the other.
fn each(text: &str, wiring: &Wiring, set: &mut dyn FnMut(Param, f32)) -> Result<(), String> {
    for (no, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if macros::is_line(line) {
            for (param, value) in wiring.settings(line) {
                set(param, value);
            }
            continue;
        }
        let mut it = line.split_whitespace();
        let name = it.next().unwrap();
        let value: f32 = it
            .next()
            .ok_or_else(|| format!("line {}: '{}' has no value", no + 1, name))?
            .parse_finite()
            .map_err(|_| format!("line {}: bad value for '{}'", no + 1, name))?;
        let param = Param::from_name(name)
            .ok_or_else(|| format!("line {}: unknown parameter '{}'", no + 1, name))?;
        set(param, value);
    }
    Ok(())
}

/// The synth blocks among the built-in patches, for the shelf in the window.
pub fn blocks() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    BUILT_IN.iter().filter(|(_, text)| crate::synth::is_block(text))
}

/// What stands in front of the `synth` block in a file: lines for the panel, as
/// in any patch, when its effects belong to the sound. (A song takes the block
/// alone.)
pub(crate) fn before_the_block(text: &str) -> &str {
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        if crate::synth::is_block(line) {
            return &text[..end];
        }
        end += line.len();
    }
    text
}

/// `text`, a file with a synth block, as it is now: that block's knobs at
/// `values`, and the panel's as in `now`, where they were as in `set` when the
/// file was opened. Nothing but what has moved is written anew.
pub(crate) fn with_block(
    text: &str,
    knobs: &[crate::synth::Knob],
    values: &[f32],
    set: &ParamValues,
    now: &ParamValues,
) -> String {
    let front = before_the_block(text);
    let mut lines: Vec<String> = front.lines().map(str::to_string).collect();
    // (the octave is where the hands are, not part of the sound)
    let params = PARAM_DEFS.iter().filter(|def| def.param.macro_slot().is_none() && def.param != Param::UiOctave);
    for def in params {
        let (was, is) = (macros::heard(set, def.param), macros::heard(now, def.param));
        let Some(v) = is.filter(|_| was != is) else { continue };
        let line = format!("{} {v}", def.name);
        let here = |l: &String| strip_comment(l).split_whitespace().next() == Some(def.name);
        match lines.iter().rposition(here) {
            Some(i) => lines[i] = line,
            None => lines.push(line),
        }
    }
    let moved = lines.iter().map(String::as_str).ne(front.lines());
    let mut out: String = if moved { lines.iter().map(|l| format!("{l}\n")).collect() } else { front.to_string() };
    out.push_str(&crate::synth::turned(&text[front.len()..], knobs, values));
    out
}

/// The first line of every patch that Patina saves.
const SAVED: &str = "# Patina patch";

/// Snapshot the current parameters as patch text (the inverse of `apply`):
/// one line for every parameter the snapshot holds, in table order (so the
/// `waveform` macro line comes before the per-oscillator overrides). The
/// list is the parameter table itself, so a control added to the engine is
/// saved without anyone remembering to add it here. It used to be a
/// hand-kept list that had already lost unison, reverb tone and predelay,
/// and the drum bus tone.
pub fn serialize(p: &ParamValues) -> String {
    let mut out = format!("{SAVED}\n");
    // (the macros start where they are now, so the knobs are written where
    // the macros have them)
    out.push_str(&p.wiring.text(&p.macros));
    for def in PARAM_DEFS.iter().filter(|def| def.param.macro_slot().is_none()) {
        if let Some(v) = macros::heard(p, def.param) {
            out.push_str(&format!("{} {}\n", def.name, v));
        }
    }
    out
}

/// Where patches are saved, and where songs look for them.
pub const DIR: &str = "patches";

/// `DIR` in the folder Patina was started from. A Mac app opened from the
/// Finder is started from `/`, where nothing can be saved: its patches are in
/// the player's Music folder, which gets its Patina folder with the first one.
pub fn dir() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    dir_from(&here, in_music())
}

/// Where a Mac app opened from the Finder keeps its patches.
fn in_music() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|_| cfg!(target_os = "macos"))?;
    Some(Path::new(&home).join("Music/Patina").join(DIR))
}

fn dir_from(here: &Path, in_music: Option<PathBuf>) -> PathBuf {
    in_music.filter(|_| here == Path::new("/")).unwrap_or_else(|| PathBuf::from(DIR))
}

/// The text of the patch or synth a song calls `name`: in `patches` next to the
/// song (`beside` is the song's folder), right next to it, in `dir()`, or else
/// the one built in. A name that is nowhere there may be a sound that somebody
/// saved in the Mac app, and the song is played from a terminal. (That comes
/// last, so that every song keeps the sounds it has.)
pub(crate) fn find(name: &str, beside: Option<&Path>) -> Result<String, String> {
    crate::live::fence::lets(name)?;
    find_from(name, beside, &dir(), in_music().as_deref())
}

fn find_from(name: &str, beside: Option<&Path>, dir: &Path, in_music: Option<&Path>) -> Result<String, String> {
    let beside = beside.into_iter().flat_map(|song| [song.join(DIR), song.to_path_buf()]);
    let file = format!("{name}.patch");
    let read = |path: PathBuf| std::fs::read_to_string(&path).map_err(|e| format!("patch '{}': {e}", path.display()));
    if let Some(path) = beside.chain([dir.to_path_buf()]).map(|d| d.join(&file)).find(|p| p.exists()) {
        return read(path);
    }
    if let Some((_, text)) = BUILT_IN.iter().find(|(n, _)| *n == name) {
        return Ok(text.to_string());
    }
    if let Some(path) = in_music.map(|d| d.join(&file)).filter(|p| p.exists()) {
        return read(path);
    }
    let mut places = dir.display().to_string();
    if let Some(more) = in_music.filter(|more| *more != dir) {
        places += &format!(" or {}", more.display());
    }
    let hint = match nearest(name) {
        Some(known) => format!("did you mean {known}?"),
        None => "`patina patches` lists those that are".into(),
    };
    Err(format!("patch '{name}': there is no {file} next to the song or in {places}, and none built in; {hint}"))
}

/// The built-in name somebody meant who got a letter or two of it wrong.
fn nearest(name: &str) -> Option<&'static str> {
    // How many letters have to be changed, put in or taken out
    let apart = |known: &str| {
        let known: Vec<char> = known.chars().collect();
        let mut row: Vec<usize> = (0..=known.len()).collect();
        for (i, a) in name.to_lowercase().chars().enumerate() {
            let mut corner = std::mem::replace(&mut row[0], i + 1);
            for (j, b) in known.iter().enumerate() {
                let here = (corner + usize::from(a != *b)).min(row[j] + 1).min(row[j + 1] + 1);
                corner = std::mem::replace(&mut row[j + 1], here);
            }
        }
        row[known.len()]
    };
    let (letters, known) = BUILT_IN.iter().map(|(known, _)| (apart(known), *known)).min()?;
    (letters <= 2 && 2 * letters < known.len()).then_some(known)
}

/// Save the current sound to `dir`/user-N.patch, N = first free slot.
/// Returns its name, user-N.
pub fn save_user_patch(dir: &Path, p: &ParamValues) -> std::io::Result<String> {
    save_user_text(dir, &serialize(p))
}

/// The same for a sound that is written down already.
pub fn save_user_text(dir: &Path, text: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut n = 1;
    // (another window may be saving at this moment, so the name is only ours once the file is)
    while let Err(e) = crate::tune::desk::fill(&dir.join(format!("user-{n}.patch")), text.as_bytes()) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(e);
        }
        n += 1;
    }
    Ok(format!("user-{n}"))
}

/// The patches in `dir` that are not built in, as (name, text): the player's
/// own user-N first, then the others by name, those with a `synth` block too.
pub fn saved_patches(dir: &Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path
                .file_name()?
                .to_str()?
                .strip_suffix(".patch")?
                .to_string();
            let text = std::fs::read_to_string(&path).ok()?;
            (!FACTORY.iter().chain(blocks()).any(|(_, t)| *t == text)).then_some((name, text))
        })
        .collect();
    found.sort_by_key(|(name, _)| {
        let n = name
            .strip_prefix("user-")
            .and_then(|n| n.parse::<u32>().ok());
        (n.is_none(), n, name.clone())
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_from_the_finder_keeps_its_patches_in_the_music_folder() {
        let music = || Some(PathBuf::from("/Users/me/Music/Patina/patches"));
        let root = Path::new("/");
        assert_eq!(dir_from(root, music()), music().unwrap());
        // From a terminal, on another system or without a home: where it was
        assert_eq!(dir_from(Path::new("/Users/me/patina"), music()), Path::new(DIR));
        assert_eq!(dir_from(root, None), Path::new(DIR));
        let there = in_music().is_some_and(|dir| dir.ends_with("Music/Patina/patches"));
        assert_eq!(there, cfg!(target_os = "macos") && std::env::var_os("HOME").is_some());
    }

    /// A host's preset list and a MIDI program change pick a patch by its
    /// place, and a saved project holds its number and its name. So a patch
    /// that has shipped keeps both, and a new one adds its name at the end.
    #[test]
    fn shipped_patches_keep_their_places() {
        let shipped = [
            "Init", "Ember", "Tidewater", "Glasswing", "Sea of Dials", "Aurora", "Vellum", "Choir",
            "Thunder", "Lantern", "Tears", "Fathom", "Warehouse", "Bocuma", "Kaini", "909 Kit",
            "Hard 909 Kit", "Break Kit", "Dusty Break Kit", "Growler", "Tar Pit", "Wet Cat",
            "Rubber Boots", "Kite String", "Rain Check", "Tin Bell", "Cathedral Glass",
            "String Theory", "Kitchen Light", "Big Band of One", "Rubber Bucket", "Basement",
            "Velvet Rope", "Chainsaw Lullaby", "Late Bus", "Corduroy", "Fog Lamp", "Knuckles",
            "Long Boom", "Hollow Log", "Sunday Driver", "Good Posture", "Neon Sign", "Paper Plane",
            "Ghost Nephew", "Bee Line", "Steel Wool", "Arcade Heart", "Slow Whine", "Dew",
            "Thumb Piano", "Cat Gut", "Harp Seal", "Hiccup", "Harbour Lights", "Glass Marbles",
            "Town Hall", "Church Mouse", "Warm Bath", "Slow Dawn", "Breath on Glass",
            "Wool Blanket", "Wide Awake", "Night Shift", "Moth Wings", "Tape Ghost", "Reed Room",
            "Digital Tuesday", "Funky Elbow", "Organ Donor", "Saturday Organ", "Foghorn Choir",
            "Brass Tacks", "High Jump", "Boot Room", "Wet Newspaper", "Bessie", "Zip Tie",
            "Kettle", "Fall Guy", "Seashell", "Engine Room", "Sonar",
        ];
        let bank: Vec<&str> = FACTORY.iter().map(|(name, _)| *name).collect();
        assert_eq!(bank, shipped);
        assert!(bank.len() <= 128, "a program change reaches 128 places, the bank has {}", bank.len());
    }

    #[test]
    fn every_patch_of_the_repo_is_built_in() {
        assert!(BUILT_IN.windows(2).all(|w| w[0].0 < w[1].0), "in order, none twice");
        for entry in std::fs::read_dir(DIR).unwrap() {
            let file = entry.unwrap().file_name().into_string().unwrap();
            let Some(name) = file.strip_suffix(".patch").filter(|n| !n.starts_with("user-")) else { continue };
            assert!(BUILT_IN.iter().any(|(n, _)| *n == name), "{file} is missing in BUILT_IN (src/patch.rs)");
        }
    }

    #[test]
    fn a_song_finds_its_own_patch_then_yours_then_the_one_built_in() {
        let root = std::env::temp_dir().join(format!("patina-find-patch-{}", std::process::id()));
        let (song, start) = (root.join("song"), root.join("start"));
        std::fs::create_dir_all(song.join(DIR)).unwrap();
        std::fs::create_dir_all(&start).unwrap();
        let sunbass = || find_from("sunbass", Some(&song), &start, None).unwrap();
        let built_in = BUILT_IN.iter().find(|(n, _)| *n == "sunbass").unwrap().1;
        assert_eq!(sunbass(), built_in, "a folder without patches");
        for (dir, text) in [(start.clone(), "cutoff 1\n"), (song.clone(), "cutoff 2\n"), (song.join(DIR), "cutoff 3\n")] {
            std::fs::write(dir.join("sunbass.patch"), text).unwrap();
            assert_eq!(sunbass(), text);
        }
        assert_eq!(find_from("sunbass", None, &start, None).unwrap(), "cutoff 1\n", "a song without a file");
        let e = find_from("sunbas", Some(&song), &start, None).unwrap_err();
        assert!(e.contains("sunbas.patch") && e.ends_with("did you mean sunbass?"), "{e}");
        for (wrong, right) in [("KitchenLight", "kitchen-light"), ("wetcat", "wet-cat"), ("aurroa", "aurora")] {
            let e = find_from(wrong, None, &start, None).unwrap_err();
            assert!(e.ends_with(&format!("did you mean {right}?")), "{e}");
        }
        let e = find_from("my-own-thing", None, &start, None).unwrap_err();
        assert!(e.ends_with("`patina patches` lists those that are"), "{e}");
        // One that is there and can't be read is said, not passed over
        std::fs::write(song.join(DIR).join("aurora.patch"), [0xff, 0xfe]).unwrap();
        assert!(find_from("aurora", Some(&song), &start, None).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The window of the Mac app saves in the Music folder. A song that names such a sound
    /// finds it from everywhere, and no song that has its sounds gets others.
    #[test]
    fn a_song_finds_what_the_mac_app_saved() {
        let root = std::env::temp_dir().join(format!("patina-find-saved-{}", std::process::id()));
        let (start, music) = (root.join("start"), root.join("music"));
        std::fs::create_dir_all(&start).unwrap();
        let look = |name: &str| find_from(name, None, &start, Some(&music));
        let e = look("user-1").unwrap_err();
        assert!(e.contains("start or ") && e.contains("music, and none"), "{e}");

        let name = save_user_text(&music, "cutoff 4\n").unwrap();
        assert_eq!(look(&name).unwrap(), "cutoff 4\n");
        std::fs::write(music.join("sunbass.patch"), "cutoff 5\n").unwrap();
        let built_in = BUILT_IN.iter().find(|(n, _)| *n == "sunbass").unwrap().1;
        assert_eq!(look("sunbass").unwrap(), built_in, "a song gets another sound than before");
        std::fs::write(start.join("user-1.patch"), "cutoff 6\n").unwrap();
        assert_eq!(look("user-1").unwrap(), "cutoff 6\n");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A file with a synth block keeps what goes with it in front of the block.
    #[test]
    fn a_block_is_saved_as_it_was_written() {
        let text = "# Two reeds.\nreverb_wet 0.4   # a hall\n\nsynth it   # so\n  push = 2 0..5   # harder\n  out = \
                    sine(pitch, sine(pitch)*push)\n";
        let knobs = crate::synth::Blocks::read(text, &[]).unwrap().first().unwrap().knobs.clone();
        assert_eq!(before_the_block(text), &text[..text.find("synth").unwrap()]);
        let mut vm = VoiceManager::new(48_000.0, 4);
        load(&mut vm, before_the_block(text)).unwrap();
        let set = vm.as_played();
        assert_eq!(set.reverb_wet, 0.4);
        assert_eq!(with_block(text, &knobs, &[2.0], &set, &set), text, "letter for letter");
        vm.set(Param::UiOctave, 5.0);
        assert_eq!(with_block(text, &knobs, &[2.0], &set, &vm.as_played()), text, "another octave is no change");
        vm.set(Param::ReverbWet, 0.25);
        vm.set(Param::EchoWet, 0.5);
        let is = with_block(text, &knobs, &[3.5], &set, &vm.as_played());
        let to = text.replace("reverb_wet 0.4   # a hall\n\n", "reverb_wet 0.25\n\necho 0.5\n").replace("= 2 0", "= 3.5 0");
        assert_eq!(is, to);
        let mut again = VoiceManager::new(48_000.0, 4);
        load(&mut again, before_the_block(&is)).unwrap();
        assert_eq!((again.params.reverb_wet, again.params.echo), (0.25, 0.5));
        assert_eq!(crate::synth::Blocks::read(&is, &[]).unwrap().first().unwrap().knobs[0].value, 3.5);
    }

    /// Every factory patch must apply with zero unknown parameters, and
    /// leave the engine in a sane audible state.
    #[test]
    fn factory_bank_applies_cleanly() {
        for (name, text) in FACTORY {
            let mut vm = VoiceManager::new(44100.0, 8);
            apply(&mut vm, text).unwrap_or_else(|e| panic!("patch '{name}': {e}"));
            assert!(
                vm.params.volume > 0.0,
                "patch '{name}' should set an audible volume"
            );
            assert!(vm.params.cutoff >= 16.0);
        }
    }

    /// Selecting a patch lands on the same panel whatever was selected
    /// before it: nothing a patch leaves unmentioned leaks through from the
    /// previous one.
    #[test]
    fn a_patch_sounds_the_same_whatever_came_before() {
        for (name, text) in FACTORY {
            let mut fresh = VoiceManager::new(44100.0, 8);
            load(&mut fresh, text).unwrap();
            for (prev, prev_text) in FACTORY {
                let mut vm = VoiceManager::new(44100.0, 8);
                load(&mut vm, prev_text).unwrap();
                load(&mut vm, text).unwrap();
                assert_eq!(
                    serialize(&vm.params),
                    serialize(&fresh.params),
                    "'{name}' after '{prev}' differs from '{name}' alone"
                );
                assert_eq!(
                    vm.params.unison, fresh.params.unison,
                    "'{name}' after '{prev}'"
                );
                assert_eq!(
                    vm.params.ui_octave, fresh.params.ui_octave,
                    "'{name}' after '{prev}'"
                );
                assert_eq!(
                    vm.params.reverb_tone, fresh.params.reverb_tone,
                    "'{name}' after '{prev}'"
                );
            }
        }
    }

    /// Init names the bus compressor at exactly the engine's power-on
    /// state, so selecting Init and powering on are the same thing.
    #[test]
    fn init_names_the_compressor_at_power_on() {
        let power_on = ParamValues::default();
        let comp: Vec<_> = FACTORY[0]
            .1
            .lines()
            .filter(|l| l.starts_with("comp_"))
            .collect();
        assert_eq!(comp.len(), 8, "Init must name every compressor control");
        for line in comp {
            let mut it = line.split_whitespace();
            let name = it.next().unwrap();
            let value: f32 = it.next().unwrap().parse().unwrap();
            let param = Param::from_name(name).unwrap();
            assert_eq!(param.read(&power_on), Some(value), "`{name}`");
        }
    }

    /// Several windows save a sound at the same moment. Each gets a name of its own, and
    /// none takes another one's place.
    #[test]
    fn sounds_that_are_saved_at_once_all_stay() {
        let dir = std::env::temp_dir().join(format!("patina-at-once-{}", std::process::id()));
        let window = |i: usize| {
            let save = |k: usize| {
                let text = format!("cutoff {}\n", 100 + 25 * i + k);
                (save_user_text(&dir, &text).unwrap(), text)
            };
            (0..25).map(save).collect::<Vec<_>>()
        };
        let all: Vec<_> = std::thread::scope(|scope| {
            let window = &window;
            let windows: Vec<_> = (0..8).map(|i| scope.spawn(move || window(i))).collect();
            windows.into_iter().flat_map(|window| window.join().unwrap()).collect()
        });
        let says = |name: &str| std::fs::read_to_string(dir.join(format!("{name}.patch"))).unwrap();
        let gone = all.iter().filter(|(name, text)| says(name) != *text).count();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(gone, 0, "of {} sounds that were saved, so many are gone", all.len());
    }

    #[test]
    fn a_saved_patch_is_found_again() {
        let dir = std::env::temp_dir().join(format!("patina-patches-{}", std::process::id()));
        let mut vm = VoiceManager::new(44100.0, 8);
        assert!(saved_patches(&dir).is_empty(), "no folder is no patches");
        for _ in 0..11 {
            save_user_patch(&dir, &vm.params).unwrap();
        }
        std::fs::write(dir.join("ember.patch"), FACTORY[1].1).unwrap();
        std::fs::write(dir.join("aardvark.patch"), "cutoff 432\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a patch").unwrap();
        std::fs::write(dir.join("hum.patch"), "synth hum\n  out = sine(pitch)\n").unwrap();

        let found = saved_patches(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[..2], ["user-1", "user-2"]);
        assert_eq!(names[9..], ["user-10", "user-11", "aardvark", "hum"]);
        load(&mut vm, &found[11].1).unwrap();
        assert_eq!(vm.params.cutoff, 432.0);
        assert!(crate::synth::is_block(&found[12].1));
    }

    /// A patch that was saved when there was one 909 keeps it; one that is saved
    /// now says which; and what nobody saved has today's.
    #[test]
    fn a_saved_patch_keeps_its_909() {
        let mut vm = VoiceManager::new(44100.0, 1);
        let mut which = |text: &str| {
            load(&mut vm, text).unwrap();
            vm.params.dr_909
        };
        assert_eq!(which("dr_keys 1\n"), 0.0);
        let now = serialize(&crate::song::params_from_patch(FACTORY[0].1).unwrap());
        assert_eq!(which(&now), 0.0);
        let before = now.replace("dr_909 0\n", "");
        assert_eq!((which(&before), before.len()), (crate::drums::SAVED_909, now.len() - "dr_909 0\n".len()));
        assert_eq!(which(&now.replace("dr_909 0\n", "dr_909 1\n")), 1.0);
        for &(name, text) in FACTORY {
            assert_eq!(which(text), 0.0, "{name}");
        }
    }

    /// serialize -> apply must round-trip the parameter block.
    #[test]
    fn snapshot_round_trips() {
        let mut vm = VoiceManager::new(44100.0, 8);
        apply(&mut vm, FACTORY[2].1).unwrap();
        let snap = serialize(&vm.params);

        let mut vm2 = VoiceManager::new(44100.0, 8);
        apply(&mut vm2, &snap).unwrap();
        assert_eq!(vm.params.cutoff, vm2.params.cutoff);
        assert_eq!(vm.params.resonance, vm2.params.resonance);
        assert_eq!(vm.params.glide, vm2.params.glide);
        assert_eq!(vm.params.fuzz, vm2.params.fuzz);
        assert_eq!(vm.params.filter_env_amount, vm2.params.filter_env_amount);
    }
}

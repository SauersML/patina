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
    ("Basement", include_str!("../patches/basement.patch")),
    ("Velvet Rope", include_str!("../patches/velvet-rope.patch")),
    ("Tar Pit", include_str!("../patches/tar-pit.patch")),
    ("Chainsaw Lullaby", include_str!("../patches/chainsaw-lullaby.patch")),
    ("Wet Cat", include_str!("../patches/wet-cat.patch")),
    ("Late Bus", include_str!("../patches/late-bus.patch")),
    ("Rubber Boots", include_str!("../patches/rubber-boots.patch")),
    ("Corduroy", include_str!("../patches/corduroy.patch")),
    ("Fog Lamp", include_str!("../patches/fog-lamp.patch")),
    ("Knuckles", include_str!("../patches/knuckles.patch")),
    ("Long Boom", include_str!("../patches/long-boom.patch")),
    ("Hollow Log", include_str!("../patches/hollow-log.patch")),
    ("Kite String", include_str!("../patches/kite-string.patch")),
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
    ("Rain Check", include_str!("../patches/rain-check.patch")),
    ("Thumb Piano", include_str!("../patches/thumb-piano.patch")),
    ("Cat Gut", include_str!("../patches/cat-gut.patch")),
    ("Harp Seal", include_str!("../patches/harp-seal.patch")),
    ("Hiccup", include_str!("../patches/hiccup.patch")),
    ("Harbour Lights", include_str!("../patches/harbour-lights.patch")),
    ("Glass Marbles", include_str!("../patches/glass-marbles.patch")),
    ("Tin Bell", include_str!("../patches/tin-bell.patch")),
    ("Town Hall", include_str!("../patches/town-hall.patch")),
    ("Church Mouse", include_str!("../patches/church-mouse.patch")),
    ("Warm Bath", include_str!("../patches/warm-bath.patch")),
    ("Slow Dawn", include_str!("../patches/slow-dawn.patch")),
    ("Breath on Glass", include_str!("../patches/breath-on-glass.patch")),
    ("Cathedral Glass", include_str!("../patches/cathedral-glass.patch")),
    ("Wool Blanket", include_str!("../patches/wool-blanket.patch")),
    ("Wide Awake", include_str!("../patches/wide-awake.patch")),
    ("Night Shift", include_str!("../patches/night-shift.patch")),
    ("String Theory", include_str!("../patches/string-theory.patch")),
    ("Moth Wings", include_str!("../patches/moth-wings.patch")),
    ("Tape Ghost", include_str!("../patches/tape-ghost.patch")),
    ("Kitchen Light", include_str!("../patches/kitchen-light.patch")),
    ("Reed Room", include_str!("../patches/reed-room.patch")),
    ("Digital Tuesday", include_str!("../patches/digital-tuesday.patch")),
    ("Funky Elbow", include_str!("../patches/funky-elbow.patch")),
    ("Organ Donor", include_str!("../patches/organ-donor.patch")),
    ("Saturday Organ", include_str!("../patches/saturday-organ.patch")),
    ("Big Band of One", include_str!("../patches/big-band-of-one.patch")),
    ("Foghorn Choir", include_str!("../patches/foghorn-choir.patch")),
    ("Brass Tacks", include_str!("../patches/brass-tacks.patch")),
    ("High Jump", include_str!("../patches/high-jump.patch")),
    ("Boot Room", include_str!("../patches/boot-room.patch")),
    ("Wet Newspaper", include_str!("../patches/wet-newspaper.patch")),
    ("Rubber Bucket", include_str!("../patches/rubber-bucket.patch")),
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
pub fn load(vm: &mut VoiceManager, text: &str) -> Result<(), String> {
    vm.set_macros(0, Wiring::default());
    apply(vm, FACTORY[0].1)?;
    apply(vm, text)
}

/// Lay `text`'s lines over the current state (song automation and
/// incremental edits); selecting a whole patch, from the panel or by a MIDI
/// program change, goes through [`load`].
pub fn apply(vm: &mut VoiceManager, text: &str) -> Result<(), String> {
    let wiring = Wiring::of_patch(text)?;
    if !wiring.is_empty() {
        vm.set_macros(0, wiring);
    }
    for (no, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if macros::is_line(line) {
            for (param, value) in wiring.settings(line) {
                param.apply(vm, value);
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
        param.apply(vm, value);
    }
    Ok(())
}

/// Snapshot the current parameters as patch text (the inverse of `apply`):
/// one line for every parameter the snapshot holds, in table order (so the
/// `waveform` macro line comes before the per-oscillator overrides). The
/// list is the parameter table itself, so a control added to the engine is
/// saved without anyone remembering to add it here. It used to be a
/// hand-kept list that had already lost unison, reverb tone and predelay,
/// and the drum bus tone.
pub fn serialize(p: &ParamValues) -> String {
    let mut out = String::from("# Patina patch\n");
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
    let home = std::env::var_os("HOME").map(PathBuf::from);
    dir_from(cfg!(target_os = "macos"), &here, home)
}

fn dir_from(mac: bool, here: &Path, home: Option<PathBuf>) -> PathBuf {
    match home {
        Some(home) if mac && here == Path::new("/") => home.join("Music/Patina").join(DIR),
        _ => PathBuf::from(DIR),
    }
}

/// The text of the patch or synth a song calls `name`: in `patches` next to the
/// song (`beside` is the song's folder), right next to it, in `dir()`, or else
/// the one built in.
pub(crate) fn find(name: &str, beside: Option<&Path>) -> Result<String, String> {
    find_from(name, beside, &dir())
}

fn find_from(name: &str, beside: Option<&Path>, dir: &Path) -> Result<String, String> {
    let beside = beside.into_iter().flat_map(|song| [song.join(DIR), song.to_path_buf()]);
    let file = format!("{name}.patch");
    if let Some(path) = beside.chain([dir.to_path_buf()]).map(|d| d.join(&file)).find(|p| p.exists()) {
        return std::fs::read_to_string(&path).map_err(|e| format!("patch '{}': {e}", path.display()));
    }
    BUILT_IN.iter().find(|(n, _)| *n == name).map(|(_, text)| text.to_string()).ok_or_else(|| {
        format!("patch '{name}': there is no {file} next to the song or in {}, and none built in", dir.display())
    })
}

/// Save the current sound to `dir`/user-N.patch, N = first free slot.
/// Returns its name, user-N.
pub fn save_user_patch(dir: &Path, p: &ParamValues) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let file = |n: &u32| dir.join(format!("user-{n}.patch"));
    let n = (1..).find(|n| !file(n).exists()).unwrap();
    std::fs::write(file(&n), serialize(p))?;
    Ok(format!("user-{n}"))
}

/// The patches in `dir` that the factory bank does not hold, as (name,
/// text): the player's own user-N first, then the others by name.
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
            (!FACTORY.iter().any(|(_, t)| *t == text)).then_some((name, text))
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
        let home = || Some(PathBuf::from("/Users/me"));
        let root = Path::new("/");
        assert_eq!(dir_from(true, root, home()), Path::new("/Users/me/Music/Patina/patches"));
        // From a terminal, on another system or without a home: where it was
        assert_eq!(dir_from(true, Path::new("/Users/me/patina"), home()), Path::new(DIR));
        assert_eq!(dir_from(false, root, home()), Path::new(DIR));
        assert_eq!(dir_from(true, root, None), Path::new(DIR));
    }

    /// A host's preset list and a MIDI program change pick a patch by its
    /// place, and a saved project holds its number and its name. So a patch
    /// that has shipped keeps both, and a new one adds its name at the end.
    #[test]
    fn shipped_patches_keep_their_places() {
        let shipped = [
            "Init", "Ember", "Tidewater", "Glasswing", "Sea of Dials", "Aurora", "Vellum", "Choir",
            "Thunder", "Lantern", "Tears", "Fathom", "Warehouse", "Bocuma", "Kaini", "909 Kit",
            "Hard 909 Kit", "Break Kit", "Dusty Break Kit", "Growler", "Basement", "Velvet Rope", "Tar Pit",
            "Chainsaw Lullaby", "Wet Cat", "Late Bus", "Rubber Boots", "Corduroy", "Fog Lamp", "Knuckles",
            "Long Boom", "Hollow Log", "Kite String", "Sunday Driver", "Good Posture", "Neon Sign",
            "Paper Plane", "Ghost Nephew", "Bee Line", "Steel Wool", "Arcade Heart", "Slow Whine", "Dew",
            "Rain Check", "Thumb Piano", "Cat Gut", "Harp Seal", "Hiccup", "Harbour Lights", "Glass Marbles",
            "Tin Bell", "Town Hall", "Church Mouse", "Warm Bath", "Slow Dawn", "Breath on Glass",
            "Cathedral Glass", "Wool Blanket", "Wide Awake", "Night Shift", "String Theory", "Moth Wings",
            "Tape Ghost", "Kitchen Light", "Reed Room", "Digital Tuesday", "Funky Elbow", "Organ Donor",
            "Saturday Organ", "Big Band of One", "Foghorn Choir", "Brass Tacks", "High Jump", "Boot Room",
            "Wet Newspaper", "Rubber Bucket", "Bessie", "Zip Tie", "Kettle", "Fall Guy", "Seashell",
            "Engine Room", "Sonar",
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
        let sunbass = || find_from("sunbass", Some(&song), &start).unwrap();
        let built_in = BUILT_IN.iter().find(|(n, _)| *n == "sunbass").unwrap().1;
        assert_eq!(sunbass(), built_in, "a folder without patches");
        for (dir, text) in [(start.clone(), "cutoff 1\n"), (song.clone(), "cutoff 2\n"), (song.join(DIR), "cutoff 3\n")] {
            std::fs::write(dir.join("sunbass.patch"), text).unwrap();
            assert_eq!(sunbass(), text);
        }
        assert_eq!(find_from("sunbass", None, &start).unwrap(), "cutoff 1\n", "a song without a file");
        let e = find_from("sunbas", Some(&song), &start).unwrap_err();
        assert!(e.contains("sunbas.patch"), "{e}");
        // One that is there and can't be read is said, not passed over
        std::fs::write(song.join(DIR).join("aurora.patch"), [0xff, 0xfe]).unwrap();
        assert!(find_from("aurora", Some(&song), &start).is_err());
        std::fs::remove_dir_all(&root).unwrap();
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

        let found = saved_patches(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[..2], ["user-1", "user-2"]);
        assert_eq!(names[9..], ["user-10", "user-11", "aardvark"]);
        load(&mut vm, &found[11].1).unwrap();
        assert_eq!(vm.params.cutoff, 432.0);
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

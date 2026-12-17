// `patina --sounds DIR`: the bank's sounds and the plug-in's knobs, for a
// program that sets them without the plug-in's window, in a project's file:
//
//   patina.json      every knob, and every sound as `lines`
//   NAME.aupreset    a sound as the Audio Unit saves it
//
// The Audio Unit has its own patina.json in Contents/Resources, with the commit
// it was built from as `build`, if git knew it (scripts/knobs_and_sounds.py).
//
// A sound's `lines` are what the plug-in reads (`host_params::state_values`),
// without those that would say what a missing line means anyway: the default, and
// for `bd_model` 0, because sounds from before it have the first kick. They are in
// the engine's units: Hz, seconds, 0 to 1 for a percentage, a switch by its
// position from 0 on.
//
// A knob's `number` is the Audio Unit's for it, which a host's automation goes
// by, and never changes. A host has a knob from `min` to `max` in the same
// units, but one with `log` as its place from 0 to 1, and there the value is
// min * (max / min)^place.

use crate::aupreset::{plug_in, preset};
use crate::host_params::{self, Display, ParamDef};
use crate::json::{list, text};
use crate::macros::Wiring;
use crate::patch::FACTORY;

struct Sound {
    name: &'static str,
    /// Where the knobs stand, in the table's order.
    knobs: Vec<f32>,
    wiring: Wiring,
}

impl Sound {
    fn new(defs: &[ParamDef], name: &'static str, patch: &str) -> Result<Self, String> {
        Ok(Self { name, knobs: host_params::patch_values(defs, patch)?, wiring: Wiring::of_patch(patch)? })
    }

    /// Every line that the Audio Unit saves.
    fn state(&self, defs: &[ParamDef]) -> String {
        host_params::state_text(defs, |i| self.knobs[i], &self.wiring)
    }

    /// Those that say more than a missing one.
    fn lines(&self, defs: &[ParamDef]) -> String {
        // (a line for each knob, in the table's order, then the macros')
        let at_rest = |i: usize| defs.get(i).is_some_and(|def| self.knobs[i] == def.unsaid());
        let state = self.state(defs);
        state.lines().enumerate().filter(|&(i, _)| !at_rest(i)).map(|(_, line)| format!("{line}\n")).collect()
    }
}

fn bank(defs: &[ParamDef]) -> Result<Vec<Sound>, String> {
    FACTORY.iter().map(|&(name, patch)| Sound::new(defs, name, patch)).collect()
}

fn knob(number: usize, def: &ParamDef) -> String {
    let (name, rest) = match def {
        ParamDef::Float(f) => {
            let log = matches!(f.display, Display::Seconds | Display::Hertz);
            let (unit, min, max, default) = (text(f.display.unit()), f.min, f.max, f.default);
            (f.name, format!("\"unit\": {unit}, \"min\": {min}, \"max\": {max}, \"log\": {log}, \"default\": {default}"))
        }
        ParamDef::Choice(c) => {
            let positions = list(c.variants.iter().map(|v| text(v)));
            (c.name, format!("\"positions\": {positions}, \"default\": {}", c.default))
        }
    };
    format!("{{\"number\": {number}, \"id\": {}, \"name\": {}, {rest}}}", text(def.id()), text(name))
}

/// patina.json, for the commit `build` if that is known.
pub fn json(build: Option<&str>) -> Result<String, String> {
    let defs = host_params::param_defs();
    Ok(all(&defs, &bank(&defs)?, build))
}

fn all(defs: &[ParamDef], bank: &[Sound], build: Option<&str>) -> String {
    let build = build.map_or(String::new(), |b| format!("\"build\": {},\n", text(b)));
    let knobs: Vec<String> = defs.iter().enumerate().map(|(i, def)| knob(i, def)).collect();
    let sound = |s: &Sound| format!("{{\"name\": {}, \"lines\": {}}}", text(s.name), text(&s.lines(defs)));
    let sounds: Vec<String> = bank.iter().map(sound).collect();
    format!(
        "{{\n\"version\": {},\n{build}\"knobs\": [\n{}\n],\n\"sounds\": [\n{}\n]\n}}\n",
        text(env!("CARGO_PKG_VERSION")),
        knobs.join(",\n"),
        sounds.join(",\n")
    )
}

/// Write all of it into `dir`, which is new or empty.
pub fn write(dir: &str) -> Result<(), String> {
    let failed = |what: &str, e: std::io::Error| format!("{dir}{what}: {e}");
    std::fs::create_dir_all(dir).map_err(|e| failed("", e))?;
    if std::fs::read_dir(dir).map_err(|e| failed("", e))?.next().is_some() {
        return Err(format!("{dir} isn't empty: --sounds writes into a new or an empty folder"));
    }
    let defs = host_params::param_defs();
    let bank = bank(&defs)?;
    let (subtype, _) = plug_in();
    for sound in &bank {
        let file = format!("/{}.aupreset", sound.name);
        std::fs::write(format!("{dir}{file}"), preset(subtype, sound.name, &sound.state(&defs))).map_err(|e| failed(&file, e))?;
    }
    std::fs::write(format!("{dir}/patina.json"), all(&defs, &bank, None)).map_err(|e| failed("/patina.json", e))?;
    println!("{dir}: {} sounds and {} knobs", bank.len(), defs.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines alone are the whole sound, macros and all, to the bit.
    #[test]
    fn the_lines_are_the_whole_sound() {
        let defs = host_params::param_defs();
        let mut bank = bank(&defs).unwrap();
        bank.push(Sound::new(&defs, "wired", "cutoff 300\nmacro growl=0.4 cutoff=200..6000 resonance=0..1\n").unwrap());
        for sound in &bank {
            let lines = sound.lines(&defs);
            let bits = |knobs: &[f32]| knobs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&host_params::state_values(&defs, &lines)), bits(&sound.knobs), "{}", sound.name);
            assert_eq!(Wiring::of_state(&lines).unwrap(), sound.wiring, "{}", sound.name);
            assert_eq!(host_params::unread_lines(&defs, &lines), "", "{}", sound.name);
        }
        assert_eq!(bank[0].lines(&defs), "bd_model 1.0\n", "Init is every default");
    }

    #[test]
    fn a_knob_says_what_a_host_has() {
        let defs = host_params::param_defs();
        let said = |id: &str| {
            let i = defs.iter().position(|d| d.id() == id).unwrap();
            knob(i, &defs[i])
        };
        assert_eq!(
            said("cutoff"),
            r#"{"number": 14, "id": "cutoff", "name": "Filter Cutoff", "unit": "Hz", "min": 20, "max": 20000, "log": true, "default": 9000}"#
        );
        assert_eq!(
            said("comp_ratio"),
            r#"{"number": 87, "id": "comp_ratio", "name": "Bus Compressor Ratio", "positions": ["2:1", "4:1", "10:1"], "default": 1}"#
        );
    }

    /// A folder with something in it stays as it is.
    #[test]
    fn nothing_is_written_over() {
        let dir = std::env::temp_dir().join(format!("patina-sounds-{}", std::process::id()));
        let path = dir.to_str().unwrap();
        write(path).unwrap();
        let json = dir.join("patina.json");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), FACTORY.len() + 1);
        std::fs::write(&json, "mine").unwrap();
        assert!(write(path).unwrap_err().contains("isn't empty"));
        assert_eq!(std::fs::read_to_string(&json).unwrap(), "mine");
        std::fs::remove_dir_all(&dir).ok();
    }
}

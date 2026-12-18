// `cargo xtask bundle patina`: the plugins, as bundles in target/bundled.
//
// On the Mac the bundler calls every plugin 1.0.0, and that is what Finder shows.
// Here both get the version they have, and are signed again.

use std::process::Command;

fn main() -> nice_plug_xtask::Result<()> {
    // (it leaves us at the root of the repository)
    nice_plug_xtask::main()?;
    let bundled = std::env::args().nth(1).is_some_and(|command| command.starts_with("bundle"));
    if !(bundled && cfg!(target_os = "macos")) {
        return Ok(());
    }

    let manifest = std::fs::read_to_string("Cargo.toml")?;
    let version = manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("Cargo.toml says no version");
    let set = |key: &str| format!("Set :{key} {version}");
    // This program is target/release/xtask, wherever target lies
    let program = std::env::current_exe()?;
    let target = program.ancestors().nth(2).expect("a folder two above this program");
    for name in ["Patina.clap", "Patina.vst3"] {
        let plugin = target.join("bundled").join(name);
        run(Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", &set("CFBundleShortVersionString"), "-c", &set("CFBundleVersion")])
            .arg(plugin.join("Contents/Info.plist")))?;
        // The signature covers Info.plist
        run(Command::new("codesign").args(["--force", "--sign", "-"]).arg(&plugin))?;
    }
    Ok(())
}

fn run(command: &mut Command) -> nice_plug_xtask::Result<()> {
    let status = command.status()?;
    assert!(status.success(), "{command:?}: {status}");
    Ok(())
}

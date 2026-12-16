// Compiles the Objective-C AU view factory into the library.
//
// It cannot be a runtime-registered class: the AU view bridge looks the
// factory up by name through the plugin bundle, and a class created with
// objc_allocateClassPair isn't attributed to the bundle's image, so that
// lookup fails and the custom panel never gets built. See src/au/factory.m.
//
// And it gives patina.exe its icon.

/// `picture`, a PNG of 256 x 256, as the icon of a Windows program, in the form
/// that Microsoft's linker takes (.res): an empty entry, the picture (kind 3),
/// and the group that names it (kind 14).
fn icon_resource(picture: &[u8]) -> Vec<u8> {
    let size = |data: &[u8]| (data.len() as u32).to_le_bytes();
    // One picture; 256 is written as 0; 32 bits a pixel; its name is 1
    let mut group = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    group.extend(size(picture));
    group.extend([1, 0]);

    let entries: [(u8, &[u8]); 3] = [(0, &[]), (3, picture), (14, &group)];
    let mut res = Vec::new();
    for (kind, data) in entries {
        let name = u8::from(kind != 0);
        res.extend(size(data));
        res.extend([32, 0, 0, 0, 255, 255, kind, 0, 255, 255, name, 0]);
        // Its flags, and the language: American English
        res.extend([0, 0, 0, 0, 16 * name, 16 * name, 9 * name, 4 * name]);
        res.extend([0; 8]);
        res.extend(data);
        res.resize(res.len().next_multiple_of(4), 0);
    }
    res
}

fn main() {
    println!("cargo:rerun-if-changed=src/au/factory.m");
    println!("cargo:rerun-if-changed=assets/icon.png");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PATINA_TEST");

    let microsoft = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if microsoft && std::env::var("CARGO_FEATURE_APP").is_ok() {
        let res = std::env::var("OUT_DIR").unwrap() + "/patina.res";
        let picture = std::fs::read("assets/icon.png").unwrap();
        std::fs::write(&res, icon_resource(&picture)).unwrap();
        println!("cargo:rustc-link-arg-bin=patina={res}");
    }

    let macos = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");
    if !(macos && std::env::var("CARGO_FEATURE_EDITOR").is_ok()) {
        return;
    }
    // The plugin windows (src/mac_view.rs)
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=Foundation");

    if std::env::var("CARGO_FEATURE_AU").is_err() {
        return;
    }

    let mut factory = cc::Build::new();
    factory.file("src/au/factory.m").flag("-fno-objc-arc");
    // Class names are shared by the whole process: a test build needs its own
    // next to an installed Patina (src/au/mod.rs, TEST_BUILD)
    if std::env::var("PATINA_TEST").is_ok_and(|v| !v.is_empty()) {
        factory.define("PatinaAUViewFactory", "PatinaTestAUViewFactory");
    }
    factory.compile("patina_au_factory");
}

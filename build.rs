// Compiles the Objective-C AU view factory into the library.
//
// It cannot be a runtime-registered class: the AU view bridge looks the
// factory up by name through the plugin bundle, and a class created with
// objc_allocateClassPair isn't attributed to the bundle's image, so that
// lookup fails and the custom panel never gets built. See src/au/factory.m.

fn main() {
    println!("cargo:rerun-if-changed=src/au/factory.m");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PATINA_TEST");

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

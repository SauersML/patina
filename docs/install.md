# Installing

The same engine ships as a plugin for every major host, all three front ends
driven by one shared parameter table (`src/host_params.rs`):

- **CLAP / VST3** — `cargo xtask bundle patina --release --no-default-features --features plugin`
- **Audio Unit (Logic Pro, GarageBand)** — a native AUv2 MusicDevice written
  directly against the AudioComponent ABI, no wrapper frameworks:
  `scripts/bundle-au.sh --validate` builds `Patina.component`, installs it to
  `~/Library/Audio/Plug-Ins/Components`, and runs Apple's `auval` suite
  against it. In Logic, it appears as an instrument under
  **Sauers → Patina**; keyboard voices on any MIDI channel, the 909 board on
  channel 10, and every knob automatable with Logic's parameter curves. It
  carries the **same panel as the standalone app** — the exact knobs, glass,
  and glyphs — software-rendered (`src/editor.rs`, `src/raster.rs`) and
  vended as a CocoaUI view (`src/au/cocoa.rs`) that survives Logic's
  out-of-process view host by drawing through AppKit's `drawRect:` cycle.
  Build with `--no-default-features --features au`. To try a change next to an
  installed Patina, put `PATINA_TEST=1` in front of the script: that builds
  **Patina Test**, which Logic treats as a plug-in of its own.

On macOS the git hooks install all three automatically after every commit
(`scripts/install-plugins.sh`).

## Installing the Audio Unit from a release

1. Download `Patina-AudioUnit-macos.zip` and unzip it.
2. In the Finder, choose Go > Go to Folder, enter
   `~/Library/Audio/Plug-Ins/Components`, and move `Patina.component` there.
3. Open Logic. Patina is under **Sauers → Patina** in the list of instruments.

**macOS will probably refuse it at first.** Patina is not signed with an Apple
developer certificate and Apple has not checked it (notarization), and macOS
expects both of a downloaded plug-in. If you trust this repository, Apple's way
to allow it is:

1. Let Logic try to load it, and close the warning without moving Patina to the
   Trash.
2. Within about an hour, open System Settings > Privacy & Security, scroll down
   to Security and click **Open Anyway** (Apple's
   [instructions](https://support.apple.com/guide/mac-help/mh40616/mac) and
   [what the warnings mean](https://support.apple.com/en-us/102445)).
3. In Logic, open Settings > Plug-in Manager, select Patina and click **Reset &
   Rescan Selection**.

Apple describes that button for apps, and people report that it does not always
appear for plug-ins. We have not tried it. The way without a warning is to build
the plugin on your own Mac with `scripts/bundle-au.sh`: macOS makes these checks
on downloads. The CLAP and VST3 from a release are not signed by a known
developer either.

# Installing

## The app from a release

Without Rust and without a DAW: download the app for your system from the
[releases](https://github.com/SauersML/patina/releases), unpack it and open it.
It is silent until you play, on the keys in its window or on a MIDI keyboard.

What is newer than the last release, and less tried, is in the newest green
[build of main](https://github.com/SauersML/patina/actions/workflows/build.yml?query=branch%3Amain+is%3Asuccess+event%3Aworkflow_dispatch):
the same files under "Artifacts", for anybody signed in to GitHub.

- **macOS** (11 or newer, Apple Silicon and Intel), `Patina-app-macos.zip`. **The first start
  is refused:** "Apple could not verify “Patina” is free of malware that may
  harm your Mac or compromise your privacy." macOS says this about every
  download that Apple has not checked, and Patina has no Apple developer
  account to have it checked with. If you trust this repository, click
  **Done**, not "Move to Trash", then open System Settings > Privacy &
  Security, scroll down to Security and click **Open Anyway**. macOS asks once
  more, and from then on Patina opens like any other app (Apple's
  [explanation](https://support.apple.com/en-us/102445)).
- **Windows** (10 or newer), `Patina-app-windows.zip`. Windows may warn that it
  doesn't know the app: **More info**, then **Run anyway**. Its window opens on a
  test machine without a graphics card; nobody has told us yet how it does on a
  computer of their own.
- **Linux**, `Patina-app-linux.tar.gz`: Ubuntu 24.04 or as new (glibc 2.39).
  Without a desktop, install ALSA's library first, even for rendering into a
  file: `sudo apt install libasound2t64`.

The folder `licenses` in every download has the terms of everything built into
it (in the Mac app: Show Package Contents, then Contents/Resources), and a
`README.txt` that says which Patina it is and where it comes from. The Mac zip has
the same beside the app, as `Start here.txt`.

`Patina-songs-and-sounds.zip`, on the page of every release from 0.3.0 on, has the
example songs, the file of every sound that comes with Patina and this manual, for
whoever has only the app. `patina --version` says which Patina it is.

### A song with the app

Double-click a song on a Mac, or drop it on Patina's window; the README has
[a first one](../README.md#-a-song-is-a-text-file). The sounds that come with Patina
are in the app, and a song looks for its recordings next to itself first. From a
terminal, in any folder, with the app in Applications on a Mac:

```
/Applications/Patina.app/Contents/MacOS/Patina first.song
```

Where the manual says `patina` or `cargo run --release --`, write that path, or the
one to `patina.exe` (Windows) or `patina` (Linux) in the folder you unpacked. The
songs of this repository are in `Patina-songs-and-sounds.zip` next to the app on the
releases page (from 0.3.0 on; before that in "Source code"). Some need a recording
that isn't there; Patina says which file it misses.

## Plug-ins, built here

The same engine, with the same knobs (`src/host_params.rs`), in a host:

- **CLAP / VST3** — `cargo xtask bundle patina --release --no-default-features --features plugin,editor`.
  On macOS they open the same panel as the Audio Unit. On Windows and Linux they
  have no window yet, and the host shows its own list of knobs.
- **Audio Unit (Logic Pro, GarageBand)** — `scripts/bundle-au.sh --validate` builds `Patina.component`, installs it to
  `~/Library/Audio/Plug-Ins/Components`, and runs Apple's `auval` suite
  against it. In Logic, it appears as an instrument under
  **Sauers → Patina**; keyboard voices on any MIDI channel, the drums on the
  presets called Kit ([more](playing.md#drums-on-the-keys)), and every knob
  automatable with Logic's parameter curves. It
  has the panel of the app. To try a change next to an
  installed Patina, put `PATINA_TEST=1` in front of the script: that builds
  **Patina Test**, which Logic treats as a plug-in of its own.

On macOS the git hooks install all three automatically after every commit
(`scripts/install-plugins.sh`).

## The Audio Unit from a release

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
on downloads.

## The CLAP and VST3 from a release

Download `Patina-plugins-macos-universal.zip`, `-windows.zip` or `-linux.zip`, unzip
it, move `Patina.clap` or `Patina.vst3` to its folder, and let your host look for new
plug-ins:

| | CLAP | VST3 |
|---|---|---|
| macOS | `~/Library/Audio/Plug-Ins/CLAP` | `~/Library/Audio/Plug-Ins/VST3` |
| Windows | `C:\Program Files\Common Files\CLAP` | `C:\Program Files\Common Files\VST3` |
| Linux | `~/.clap` | `~/.vst3` |

They have no list of sounds yet. They are not signed by a known developer either, so
a Mac may refuse them like the Audio Unit. On Linux they need Ubuntu 24.04 or as new,
like the app.

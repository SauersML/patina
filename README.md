# 🎹 Patina: An Analog Synth Simulator 🎛️

Patina is a synthesizer in Rust, modelled on analog circuits: a Moog-style ladder
filter, a Juno-style chorus, a TR-909, tape. Play it on the keys, open it as a
plug-in in Logic or another host, or write a song in a text file and render it.

## 🚀 Start

You need [Rust](https://rustup.rs). (Without it: [the app](#without-rust-the-app-from-a-release).)

```
git clone https://github.com/SauersML/patina.git
cd patina
cargo run --release                                      # the synth: click a sound at the top, play on Z to M and Q to ]
cargo run --release -- --play songs/generative.song      # a song, with the window open
```

## 📜 A song is a text file

Save this as `first.song`:

```song
bpm 122
set reverb_wet=0.15      # the room; a song that doesn't say has 0.3

phrase riff len=0.5
A1 A1 A2 A1 | R A1 G1 E1

track drums kit=909 vel=0.8
(BD=x... SD=....x... HH=..x.)x8

track bass patch=sunbass duck=0.5
riff riff riff+3 riff-2

track pad patch=aurora gain=0.5 reverb_send=0.4
[A3 C4 E4]:8 [C4 E4 G4]:4 [G3 B3 D4]:4

automate bass.cutoff
400 2400:16@exp
```

A drum row has a letter for each sixteenth. The bass plays its riff four times, in the
end moved to the pad's new chords, and dips under every kick (`duck=`). The number
after a chord is its length in beats. The last two lines open the bass's filter over
16 beats.

```
cargo run --release -- --play first.song                       # hear it
cargo run --release -- --play first.song --keys bass           # ... and play along on its bass
cargo run --release -- --play first.song --watch               # ... and hear every change you save
cargo run --release -- --play first.song --render first.wav    # into a file
cargo run --release -- listen first.song                       # what a mixing engineer would notice
cargo run --release -- --params                                # every knob a song can turn
cargo run --release -- --help                                  # every command
```

More songs are in [`songs/`](songs), each with notes at the top.

## 📚 The manual

| page | |
|---|---|
| [Song files](docs/songs.md) | notes, phrases, drum grids, bars, automation, lanes that follow a formula, tunings |
| [The mixer](docs/mixer.md) | a worn tape, EQ, drive, `ott=`, ducking, stereo, compressor, buses, one track driving another, the master |
| [The synth voice](docs/synth.md) | patches, macros, oscillators, accents, an LFO in beats, kick-bass, supersaw |
| [Instruments](docs/instruments.md) | piano, guitar, bowed strings, bells, metal plate, additive voice, a growling throat: all modelled, no samples |
| [Make your own synth](docs/own-synth.md) | an instrument in a few lines of the song: oscillators, FM, noise, strings, filters, your own formulas |
| [Effects](docs/effects.md) | beat repeat and tape stop, grains, spectral freeze and morph, 3D for headphones, rooms and bodies |
| [Recordings and voices](docs/recordings.md) | a tape-deck sampler, a voice box that sings, vocal tuning, chord tuning |
| [Rendering and checking](docs/rendering.md) | WAVs, stems, loudness, part of a song, `patina listen`, `patina feel` |
| [Playing live](docs/playing.md) | the window, a song's sound on your keys, MIDI, OSC |
| [Installing](docs/install.md) | the app, and the plug-ins: Audio Unit, CLAP, VST3 |
| [How it works inside](docs/inside.md) | the circuits and what they are modelled on |

For builders: [performance](docs/performance.md), the [909's circuits](docs/tr909-circuit-reference.md),
the [guitar's model](docs/guitar-model.md), the [vocal tuner](docs/vocal-tuning.md),
the [chord tuner](docs/chord-tuning.md).
And [None of Them Knows](films): five films whose music is patina and whose pictures
are x86-64 assembly.

## Without Rust: the app from a release

**There is no release yet.** Until there is, the newest green
[build of main](https://github.com/SauersML/patina/actions/workflows/build.yml?query=branch%3Amain+is%3Asuccess)
has the app for macOS, Windows and Linux under "Artifacts", for anybody signed in to
GitHub. On a Mac the first start is refused; [Installing](docs/install.md) says what
to click, and how to put the plug-in into Logic.

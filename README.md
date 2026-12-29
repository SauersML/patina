# 🎹 Patina: An Analog Synth Simulator 🎛️

[![A song in Patina as one picture: six tracks as leather bands under each other, eight parts from Intro to Out, the lead's tune as ivory notes at the top](docs/song.webp)](docs/playing.md#the-whole-song-as-one-picture)

This is a song, and it is a text file. Pull a note here and the file changes; save the
file and the picture does.

Patina is a synthesizer in Rust, modelled on analog circuits: a Moog-style ladder
filter, a Juno-style chorus, a TR-909, tape. Play it on the keys, open it as a
plug-in in Logic or another host, or write a song in a text file and render it.

## 🚀 Start

[Download](https://github.com/SauersML/patina/releases/latest) `Patina-app-macos.zip`,
`Patina-app-windows.zip` or `Patina-app-linux.tar.gz`, unpack it and open Patina. Click a
sound at the top and play on Z to M and Q to ]. A Mac refuses the first start:
[what to click](docs/install.md). For Logic or another DAW there are
[plug-ins](docs/install.md#the-audio-unit-from-a-release). `Patina-songs-and-sounds.zip`, on
the same page, has the example songs, the file of every sound and the manual.

![Patina's window while a chord sounds: a big brass knob for the cutoff with the filter's curve inside it, three oscillators on the left, two envelopes on the right, a keyboard and drum pads below](docs/window.webp)

## 📜 A song is a text file

Save this as `first.song` (plain text, without `.txt` at the end):

```song
bpm 122
round 4 bars             # they come again and again, until you stop them
set reverb_wet=0.15      # the room; a song that doesn't say has 0.3

phrase riff len=0.5
A1 A1 A2 A1 | R A1 G1 E1

track drums kit=909 vel=0.8
(BD=x... SD=....x... HH=..x.)x8

track bass patch=sunbass gain=3 duck=0.5
riff riff riff+3 riff-2

track pad patch=aurora gain=0.25 reverb_send=0.4
[A3 C4 E4]:8 [C4 E4 G4]:4 [G3 B3 D4]:4

automate bass.cutoff
400 2400:16@exp
```

A drum row has a letter for each sixteenth. The bass plays its riff four times, in the
end moved to the pad's new chords, and dips under every kick (`duck=`). The number
after a chord is its length in beats. The last two lines open the bass's filter over
16 beats.

Drop it on Patina's window. On a Mac a double-click opens it too. (On Linux that takes an
X11 desktop. Under Wayland, open it in a terminal, as below.)

The song lies there as one picture. **Space** plays it and stops it, the mouse pulls its
notes, and the wheel goes closer. The file is the song: what you pull is in it at once,
and what you save in it with an editor lights up and is heard while the song plays on.
Hold **Tab** and sing, and what you sang stands there as notes. That goes on Windows and
Linux; the Mac app can't listen yet.

There is more, in a terminal: open one in the folder that has the app and the song. Here
and in the manual, `patina` stands for

| | |
|---|---|
| Mac | `Patina.app/Contents/MacOS/Patina` |
| Windows | `.\patina` |
| Linux | `./patina` |

```
patina first.song                       # open it
patina first.song --keys bass           # play along on its bass
patina first.song --render first.wav    # into a file
patina listen first.song                # what a mixing engineer would notice
patina patches                          # every sound for patch=, and what it is for
patina patches kitchen-light --song     # one of them as a song, to go on from
patina --params                         # every knob a song can turn
patina --help                           # every command
```

More songs are in [`songs/`](songs), each with notes at the top; the one in the picture is
[`the-long-way-home.song`](songs/the-long-way-home.song). Their sounds are in the app; some
need a recording that isn't here, and Patina says which.

## 📚 The manual

| page | |
|---|---|
| [Song files](docs/songs.md) | notes, phrases, drum grids, bars, automation, lanes that follow a formula, tunings |
| [The mixer](docs/mixer.md) | a worn tape, EQ, drive, `ott=`, ducking, stereo, compressor, buses, one track driving another, the master |
| [The synth voice](docs/synth.md) | patches, macros, oscillators, accents, an LFO in beats, kick-bass, supersaw |
| [The patches](docs/patches.md) | the library: what each one is for, its keys, a phrase and its picture |
| [Instruments](docs/instruments.md) | piano, guitar, bowed strings, bells, metal plate, additive voice, a growling throat: all modelled, no samples |
| [Make your own synth](docs/own-synth.md) | an instrument in a few lines of the song: oscillators, FM, noise, strings, filters, your own formulas |
| [Effects](docs/effects.md) | beat repeat and tape stop, grains, spectral freeze and morph, 3D for headphones, rooms and bodies |
| [Recordings and voices](docs/recordings.md) | a tape-deck sampler, a voice box that sings, vocal tuning, chord tuning |
| [Rendering and checking](docs/rendering.md) | WAVs, stems, loudness, part of a song, `patina listen`, `patina feel` |
| [Playing live](docs/playing.md) | the window, a song's sound on your keys, MIDI, OSC |
| [One song, several hands](docs/live.md) | people and agents in one song at once |
| [Installing](docs/install.md) | the app, and the plug-ins: Audio Unit, CLAP, VST3 |
| [How it works inside](docs/inside.md) | the circuits and what they are modelled on |

For builders: [performance](docs/performance.md), the [909's circuits](docs/tr909-circuit-reference.md),
the [guitar's model](docs/guitar-model.md), the [vocal tuner](docs/vocal-tuning.md),
the [chord tuner](docs/chord-tuning.md).
And [None of Them Knows](films): five films whose music is patina and whose pictures
are x86-64 assembly.

## With Rust

The newest Patina, built on your own computer with [Rust](https://rustup.rs). It gets no
warning on a Mac:

```
git clone https://github.com/SauersML/patina.git
cd patina
cargo run --release                             # the synth
cargo run --release -- songs/generative.song    # a song: `cargo run --release --` stands for `patina`
```

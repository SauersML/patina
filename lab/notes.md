The first release of Patina: a synthesizer in Rust, modelled on analog circuits, with a drum machine, modelled instruments, a vocal tuner and songs you write in a text file. It costs nothing, and the source is all here.

**With only the download you can play at once:** open the app, pick one of its 15 sounds or four drum kits, and play on Z to M. A song works too if it names no sound from the source's `patches` folder. This one does. Save it next to the unpacked app as `first.song` (plain text, without `.txt` at the end):

```
bpm 122
track drums kit=909
(BD=x... SD=....x... HH=..x.)x8
track bass duck=0.5
(A1:0.5 A1:0.5 A2:0.5 A1:0.5 R:0.5 A1:0.5 G1:0.5 E1:0.5)x4
automate bass.cutoff
400 2400:16@exp
```

Then open a terminal in that folder and type the line for your system:

| | |
|---|---|
| Mac (open the app once before, see below) | `Patina.app/Contents/MacOS/Patina --play first.song` |
| Windows | `.\patina --play first.song` |
| Linux | `./patina --play first.song` |

**The first song in the README, and most songs in the source, need the [project folder](https://github.com/SauersML/patina/archive/refs/tags/v0.1.0.zip) too:** unpack it, put the app into it, and type the line there. The next version will have those sounds inside.


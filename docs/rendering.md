# Rendering and checking

## Bounces

```
patina --play x.song --render out.wav               # the song as a WAV, its peak at -1 dBFS
patina --play x.song --render out.wav --lufs -14    # ... at a loudness instead
patina --play x.song --render-stems stems/          # one WAV for each track
```

- **Loudness**: peak, RMS and LUFS are printed either way, and `--no-normalize` keeps the engine's own gain. `--lufs` (−40 to −5) turns the mix up into a look-ahead limiter with its true peak at −1 dBTP and prints how much that took off. −14 is what Spotify plays at; for louder masters they advise a true peak under −2 dBTP, which patina does not do for you. At most 12 dB come off a peak, then it warns. That is where patina stops, not a recommendation.
- **Stems** go through the whole engine, each with its share of the sends and a master chain of its own, not normalized, with a table of their levels.
- `--bits 16` writes dithered 16-bit PCM instead of 32-bit float. `--threads N` (default: every core) changes the time it takes, never a sample.
- **Too many notes**: a render has 64 voices (and 24 tape heads). When a note finds them all sounding it cuts another, and patina says which track lost one, and when.

These work with `--say` too, except stems.

## Part of a song

`--range VERSE`, `VERSE..CHORUS`, `16..32` (beats, or bars: `m5..m9`), `16..` or
`12.5s..20s` renders that span; `--solo bass,pad` and `--mute drums` choose tracks or
buses. They combine.

- A range is played from 3 s before it (`--preroll S`) and that is thrown away: knobs, held notes and recordings stand where they would. The phases of free oscillators and LFOs, noise, and tails older than that are not the full render's.
- A track that keys a duck or drives a heard one still plays, unheard.

Without a window or a sound card:
`cargo run --release --no-default-features --example bounce -- x.song out.wav --range CHORUS --solo pad`
([more](performance.md)).

## Events

`patina --play x.song --export-events out.json` writes every note and knob change
with its time in seconds, the tempo (`clock`: a beat and its BPM, at the start and
wherever it moves) and the names of the tracks, for pictures that move with the
music.

## MIDI, for a sequencer

```
patina --play x.song --export-midi x.mid       # the notes, for Logic or another sequencer
patina --play x.song --export-logic x/         # a folder to build the song from in Logic
```

The file has the tempo with its glides, the meters, a marker for each section and a
track for each of the song's that has notes, where Patina plays them and as long.
This one gives two tracks, two markers and a slowing tempo:

```song
bpm 120
section VERSE m1..m3
section END m3..m5
track keys patch=feltkeys
[A3 C4 E4]:4 [F3 A3 C4]:4 [C4 E4 G4]:4 [G3 B3 D4]:4
track lead patch=whistle gain=0.5
E5:2 D5:2>E5 C5:4 G4:2 A4:2 B4:4
automate bpm
120 R:8 90:8
```

- A track's `pitch_shift` lane and its glides (`D5:2>E5`) turn the pitch wheel, over 2 semitones, or further where the file says so. Whatever plays the notes keeps its own `pitch_shift` at 0. The pedal is controller 64.
- `--range ..m9` ends the file there; `--solo` and `--mute` choose its tracks.
- What one MIDI channel can't say, such as notes tuned in cents or a glide inside a chord, is printed, and so are the tracks that aren't in the file: recordings, guitars and bowed strings, and silent ones.

`--export-logic` writes what a song in Logic can be built from. Nothing opens the
folder by itself yet:

- `song.mid`: the notes of the tracks with a `patch=`, which Patina's Audio Unit plays.
- `sounds/`: a preset of the Audio Unit for each of them.
- `audio/`: every other track as a recording, without the song's reverb, echo, tape and master.
- `song.json`: the tracks with their faders, pan and automation, in the names and units that the plug-in shows. Whatever Logic won't do by itself is in `leftOut`, in words: sends, buses, equalizers, silent tracks, and all that lies over the whole mix.

## Listen

`patina listen x.song` plays a song once, silently, and says what a mixing engineer
would notice, with the tracks, the beats and a line to try:

- a track that is **hidden**: under 15 % of its loudness is left among the others, with who covers it and at which frequencies (partial loudness after Moore, Glasberg and Baer 1997, simplified). Two equally loud tracks in the same range leave each other about 25 %
- two tracks about equally strong (within 6 dB) in the same **low** band, for a quarter of the time or more
- a track that loses more than 6 dB on **one loudspeaker**, because its two sides cancel
- a mix so hot that the **output stage** rounds more than 1 dB off its peaks

Above that is a line for each track: its level, how much of it is heard, its mono
loss, and where most of it is. Not counted: reverb and echo, panning, and what is
done to the whole mix. These are measurements: nobody has listened, and a mix may
break every rule on purpose.

## Feel

`patina feel <x.song | x.wav | x.mid>` tells what a body right by the subwoofer
would feel: it runs the song through a model of a sub, the floor and you, and holds
the vertical acceleration (weighted as in ISO 2631-1, Wk) against the threshold of
perception, 0.015 m/s².

```
patina feel songs/under-the-sub.song                    # buried 30 cm under a festival sub
patina feel mix.wav --venue house                       # a boomy timber floor, at home volume
patina feel songs/kick-bass.song --venue club --distance 2 --out /tmp/kb
```

It prints each section's hits (peak in g, frequency, ring-down, tempo) and the still
stretches, and writes `PREFIX.feel.json` and a seismograph, `PREFIX.feel.png`.

- `--venue field|club|house`: soft soil with you buried in it (`--depth`, 0.3 m), a concrete slab (`--distance`, 1 m), a timber floor that booms at 28 Hz.
- `--level festival|club|home|<dB>`: the sub's peak at 1 m, 143, 135 or 112 dB. Songs and WAVs are normalized to −1 dBFS first; `--no-normalize` keeps a song's own gain.
- `--wav PATH` writes the motion of the ground, for a bass shaker on a chair or floor.
- `patina feel --help` lists the rest. The model and its sources: [design.md, part 2](../design.md#2-feel-what-the-floor-does-patina-feel).

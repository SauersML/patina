# Rendering and checking

## Bounces

`--play x.song --render out.wav` (add `--no-normalize` to keep the engine's exact gain; peak/RMS/LUFS are reported either way). `--lufs -14` writes a finished master instead of a peak-normalized mix: turned up into the look-ahead limiter until it reads -14 LUFS (any loudness from -40 to -5), its true peak held at -1 dBTP, with a line saying how much the limiter had to take off. -14 is the level Spotify plays at; for louder masters they advise a true peak under -2 dBTP, which patina does not do for you. The limiter takes at most 12 dB off a peak, and a mix that would need more gets as near as that allows, and a warning. 12 is where patina stops, not a recommendation: how much limiting a song can take is for your ears, and the printed figure is the one to watch. It works with `--say` too. `--render-stems <dir>` writes each track through the full engine, un-normalized, and prints a per-stem level table — measured mixing without text-splitting song files. The song plays once, whatever the number of tracks: each strip's output, with its share of the sends, goes through a master chain of its own (a track on a group bus is still a solo bounce of its own, through the bus alone). `--threads N` spreads one render over N threads (default: every core); the samples are the same on any number. `--bits 16` writes TPDF-dithered 16-bit PCM instead of the default 32-bit float (half the size, plays anywhere), for `--render`, `--render-stems` and `--say`. Every offline render also reports its peak concurrent voice count, and warns once per track when a note found all 64 voice cards (or the tape deck's 24 heads) sounding and had to cut one of that track's, with when it first happened and how many it cut in all: `warning: voice cap: track 'pad' lost a held note at 12.40 s to a note on 'lead' (all 64 voice cards were sounding); 3 held notes and 11 release tails cut in all`. `patina --help` lists every command.

## Auditioning

`--range VERSE`, `--range VERSE..CHORUS`, `--range 16..32` (beats, B exclusive; `16..` to the end; `12.5s..20s` in seconds) renders only that span, `--solo bass,pad` / `--mute drums` only those tracks (or buses), and they combine. A range starts from a 3 s pre-roll (`--preroll S`) that is played and thrown away: every parameter stands where its automation left it, notes and strings still sounding are struck again there, recordings (`sample=`, `vocal=`, `wav=`) are at the place they would have reached; the phases of free-running oscillators and LFOs, the noise, and tails older than the pre-roll are not the full render's. It costs the span plus the pre-roll. A solo drops the notes of tracks nobody hears, so it costs what those tracks cost; a track that keys a duck or drives a heard one still plays, unheard. The headless build has the same flags: `cargo run --release --no-default-features --example bounce -- x.song out.wav --range CHORUS --solo pad` ([build recipe](performance.md)).

## Events

`--play x.song --export-events out.json` writes the song as data instead of sound: every note and every knob change with its time in seconds, the tempo (`clock`: a beat and its BPM, at the start and wherever it moves), and the names of the tracks, for pictures that move with the music.

## MIDI, for a sequencer

`--play x.song --export-midi out.mid` writes a type 1 file, 960 ticks to a beat: the tempo (glides included), the meters, a marker for each section, and a track for each of the song's that has notes, with the notes where Patina plays them and as long. A track's `pitch_shift` lane and its note bends turn the pitch wheel, over the usual 2 semitones, or further where the file says so (whatever plays the notes keeps its own `pitch_shift` at 0), and the pedal is controller 64. `--range ..64` ends the file on beat 64, and `--solo` and `--mute` choose its tracks. What a single MIDI channel can't say, such as notes tuned in cents or a bend inside a chord, is printed, and so are the tracks that aren't in the file: recordings, guitars and bowed strings, and silent ones. `--export-logic DIR` writes the same file as `DIR/song.mid`.

## Listen

`patina listen <song.song>` plays a song once, offline, and says in words what a mixing engineer would notice, with the tracks, the beats and a line to try:

- a track that is **hidden**: under 15 % of its loudness is left among the others (two equally loud tracks in the same range leave each other about 25 %; in exactly the same range one 3 dB softer is already gone), with who covers it and at which frequencies. This is the partial loudness of Moore, Glasberg and Baer (1997), simplified
- two tracks that are about equally strong (within 6 dB) in the same **low** band, for a quarter of the time or more
- a track that loses more than 6 dB on **one loudspeaker**, because its two sides cancel
- a mix so hot that the **output stage** rounds more than 1 dB off its peaks

Above that is a line for each track: its level in the mix, how much of it is heard, its mono loss, and where most of it is. Places are written as `--range` takes them, so you can go and hear one. Not counted: reverb and echo, panning (two tracks apart count as on top of each other), and what is done to the whole mix (compressor, tape, `bus mix`). These are measurements: nobody has listened, and a mix may break every rule on purpose.

## Feel

`patina feel <song.song | file.wav | file.mid>` plays a song (rendered in memory) or a bounce through a modelled festival rig and reports what a body in the ground right under the subwoofer would feel: the sub feed (mono, 90 Hz Linkwitz-Riley crossover, the cabinet's roll-off), its force on the floor at a calibrated level, the floor's vertical acceleration where you are, and that acceleration weighted the way a body feels it (ISO 2631-1 Wk), against the perception threshold (0.015 m/s²) and the standard's comfort bands.

```
patina feel songs/under-the-sub.song                    # buried 30 cm under a festival sub
patina feel mix.wav --venue house                       # in a boomy timber floor, at home volume
patina feel songs/kick-bass.song --venue club --distance 2 --out /tmp/kb
```

It prints a time-ordered report (still stretches, each section's hits with their peak in g, frequency, ring-down and tempo, and what hums between them) and writes `PREFIX.feel.json` (the 50 fps Wk envelope, every hit, the sections and the settings) and `PREFIX.feel.png`, a seismograph: the Wk peak, 125 ms and 1 s r.m.s. on a log scale against the perception threshold and the comfort bands, every hit ticked above it, still stretches shaded.

- `--venue field|club|house`: soft soil over firmer ground (you buried, `--depth` 0.3 m), a 150 mm concrete slab on grade (`--distance` 1 m), a suspended timber floor that booms at 28 Hz.
- `--level festival|club|home|<dB>`: the sub's peak SPL at 1 m for a full-scale signal: festival 143 dB (the field's default), club 135 (the slab's), home 112 (the house's). Songs and WAVs are normalized to −1 dBFS first, like a mastered track; `--no-normalize` keeps a song's engine gain.
- `--wav PATH` writes the ground motion itself (the vertical acceleration at you, not weighted) as mono 32-bit float audio at 8 kHz, its peak at −1 dBFS, with the scale (what 1.0 is in m/s²) in the report and the JSON: play it through a tactile transducer (a bass shaker on a chair or floor) and feel what the report describes.
- `--crossover HZ`, `--sub-hz HZ`, `--sealed`/`--vented`, `--out PREFIX`, `--json PATH`, `--png PATH`, `--patch NAME` (the voice a MIDI file plays). `patina feel --help` lists them.
- The model, every parameter and its sources: design.md §2. `cargo run --release --example feel_venues` prints each venue's transfer function. `songs/under-the-sub.song` is the demo.

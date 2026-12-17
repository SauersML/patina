# Recordings and voices

## The tape deck

A `sample=` track puts a recording on the keys. Everything is optional but
the file, a WAV (8 to 32 bit or float); times are seconds on the source recording.
The file is looked for next to the song, then where you started Patina, and a
name with spaces goes in quotes: `sample="my break.wav"`. The same goes for every
file a song names (`vocal=`, `chords=`, `wav=`, `scl=`).

```
track keys sample=renders/hold-on.wav root=A3 loop=46.5:52.5 xfade=1.5 attack=0.9
A3:8 F3:8 G3:8 A3:8              # varispeed repitch around root=

track pads sample=break.wav chop=8 root=C4 mono
(C4 . D#4 . F4 C4 . G4)x4        # 8 slice pads up from C4, each choking the last

automate keys.smp_pitch          # a varispeed knob, in semitones:
0 R:24 -24:6@smooth              # ...a two-octave tape-stop to end the song
```

- **Options**: `root=` (key of natural speed), `start=`/`end=` (trim), `loop` or `loop=a:b` + `xfade=` (sustain loop, equal-power crossfade), `chop=N` (slice pads, natural speed, one-shot), `beats=N` (varispeed the region/loop to span exactly N beats at the song tempo — drop a breakbeat in and it locks), `bits=`/`rate=` (vintage converters + un-reconstructed ZOH playback; `bits=12 rate=26040` is the SP-1200, `bits=8` the early Fairlight school), `cutoff=`/`res=` (the slot's resonant lowpass), `mode=gate|oneshot`, `reverse`, `fixed` (no keytracking), `mono`/`choke`, `gain=`, `pan=`, `pitch=`, `attack=`, `release=`, `vel_amt=`, and the throat options below.
- **The throat (formants)**: varispeed moves a voice's formants with its pitch, so an octave down sounds like a monster and an octave up like a chipmunk. Three ways out, all on pitch-synchronous grains cut at the recording's glottal pulses:
  - `formant` keeps the recording's own formants at every key while the tape keeps its varispeed time (an octave down is half speed with the same mouth). `formant_keep=K` keeps that fraction of them (0..1).
  - `psola` keeps the formants AND the time: notes change only the pitch (loop and reverse do not apply).
  - `formant=S` (−24..24 semitones) moves the formants on top of either, or alone: `formant=-5` is a bigger throat on the same notes.
  - Automate them as `smp_formant` and `smp_formant_keep` (`automate vox.smp_formant`). Formant heads loop and reverse like tape heads.

```
track vox sample=renders/throat.wav root=C4 formant      # a melody across the keys, one throat
C4:2 G3:2 D#3:4 C3:8                                     # C3 is half speed, not a monster
automate vox.smp_formant                                 # then shrink the throat over 8 beats
0 R:8 7:8@smooth
```
- `songs/magnetic-memory.song` is the demo: the instrument sampling its own bounce of *Hold On* — looped tape choir, vocal chops, reverse swells, and a tape-stop ending.

### Resampling and slices

A song can sample itself. `bounce NAME from A..B` renders beats A to B
(B exclusive; beats or sections, or one section alone, `from VERSE`) of
the song at load, through the master chain, and `sample=@NAME` puts that
render on a tape track. `tracks=x,y` bounces only those tracks (a bus
brings its members); without it the bounce is the whole mix. The reel
replays at the level it printed: a pick at `vel=1` is the bounce again.

`slice=N` (1-128, on a bounce or a WAV) cuts the region into N slices,
and the track's tokens pick them instead of playing notes:

```
bounce knot from 0..4 tracks=drums,bass
track mem sample=@knot slice=16 cutoff=6000
>16 3 3 7 0r | 5+12 [2 9]:0.5 7g-6p-0.5 R      # picks, a sixteenth each
track mem2 sample=@knot slice=16 stretch
>24 3+7 3-5 3:0.5                              # pitched, length kept
```

- A pick is the slice index, then any of `r` (reversed), `+S`/`-S` (semitones), `gD` (gain in dB), `pP` (pan, added to `pan=`), then the note tokens' `:beats`, `@vel` and `~shift`. `[2 9r]` picks two at once and `R` rests.
- A pick lasts one slice (the span's beats over N, or `beats=`'s) unless `:beats` says otherwise; the track gates like a keyboard track (`mode=oneshot` plays the slice out).
- Transposition is by resample, so `+12` is an octave up in half the time. `stretch` pitches by WSOLA grains instead and keeps the slice's length.
- A bounce may hear a track that plays another bounce (they render in order), but not one that plays itself; `slice=` with `chop=`, `psola` or `formant` is an error, and so is `stretch` without `slice=`.
- A song waits for its bounces when it is loaded. A bounce plays its tracks from the first beat on, but if they are silent for half a minute it starts after that: material for a reel loads quickest far behind the song's end.
- `songs/resample.song` is the demo.

## The voice box

A vox track's notes are the vocoder's **carrier**; its `=lyrics` drive the
**modulator**, the built-in formant voice (ARPAbet phonemes) or any recording. `vox_mode` picks
the circuit: 0 a TalkBox, 1 a full-range vocoder, 2 a Talker, 3 spectral.

```
track choir vox
[A2 E3 A3]:2=HH-OW1-L-D [G2 D3 G3]:2=AA-N | [A2 E3 A3 C4]:6=HH-OW1-M.

track voice vox wav=renders/borrowed.wav wav_at=0   # a recording played on the keys
[D3 A3 D4 F4]:2 [C3 G3 C4 E4]:2
```

The recording starts at the **first vox note-on**. `wav_at=<beat>` pins that
anchor: if editing ever moves the first vox note, the song errors instead of
silently shifting the vocal against every other clock. A `pitch=curve.wav`
performance line (float32-only, MIDI note numbers on the modulator's clock)
rides the same anchor.

Lyrics are dash-joined ARPAbet phonemes riding their note. Onsets speak at
note-on, the vowel sustains while held (pitch = lowest held key), codas
land on the release. A word starts on time and cuts what is left of the last
one; in a song the glide of "go" or "my" begins early enough to be sung by
then. `words=wait` on the track holds a word back until the last one is over,
as Patina used to. Per phoneme: `:ms` fixed length, `@amp` loudness,
stress digits on vowels (`OW1` primary, `AH0` reduced) shaping loudness,
length, and pitch accents. A trailing `.` or `?` ends the phrase with a
fall or rise. `vox_intonation` scales the voice's own prosody (accents,
declination, final falls): keep it low when singing, high when speaking.
`vox_formant` (−24..24 semitones) moves the voice's throat without moving
its pitch: the formant voice scales every resonance, and a `wav=`
recording plays through throat-only PSOLA (its pitch and clock untouched).
Negative is a bigger mouth, positive a smaller one; automate it like any
vox knob (`automate choir.vox_formant`).

- `patina --say "HH-AH-L-OW1. AY1 K-AE-N S-P-IY1-K." [--out say.wav]` speaks from the command line.
- `scripts/borrow-voice.sh "text" out.wav [voice]` renders a recording for `wav=` with **Kokoro-82M** on MLX (Apache 2.0, about 300 MB), or the macOS system voice without it. `[voice]` is any of Kokoro's: `af_heart` (the default, warm) for songs, `am_michael` (low, steady) for the Talker, `bf_emma` and `bm_george` British, and others in seven more languages. Set up once: `uv venv --python 3.12 .venv-voice && uv pip install --python .venv-voice/bin/python mlx-audio "misaki[en]" torch`.

## Vocal tuning

A sung take on a track of its own, tuned note by note at load (`src/tune`, design and measurements in [vocal-tuning.md](vocal-tuning.md)):

```
track lead vocal=take.wav at=8 scale=A:minor   # the take starts on beat 8, centers snap to A minor
tune lead 3 pitch=E4 drift=0.3                 # note 3 to E4, most of its wander flattened
tune lead 5..7 vibrato=0.5 transition=80       # half the vibrato, 80 ms glides into them
tune lead 9 shift=0.25 len=2                   # a quarter beat later, held two beats
tune lead @1.42s pitch=E4                      # the note sounding 1.42 s into the take
tune lead cut @1.42s                           # a border there: one note becomes two
tune lead join @1.02s..2.1s                    # what is sung from 1.02 s to 2.1 s is one note
```

- `patina tune take.wav` lists the notes the tuner hears (with the number and the `@from..to` time that `tune` lines name them by): pitch center (`A3-22c`), drift, vibrato rate and extent, level, and `~` for a note sung legato from the one before. With `scale=A:minor correct=0` it also names the notes to look at first, those furthest from the scale, each with the line that would move it. `patina tune take.wav scale=D:major --out fixed.wav` tunes a take outside a song. `patina tune song.song` does every vocal track of a song: the note table with beats, then before/after per note (sung, target, result, error in cents, drift and vibrato kept) and the checks: pitch error, transition times (with any new hard step under 15 ms, the auto-tune artifact), formants, jitter, shimmer and HNR before and after, how untouched the breaths and consonants are, and the timing of each note that moved. `--curve` prints the pitch line every 20 ms. `patina tune song.song --render tuned.wav` writes the tuned vocals alone on the song's clock, dry and at the take's own level, so a tuning is judged by itself.
- Targets: notes written on the track's lane are the melody to sing (each sung note goes to the written note it overlaps; those notes play nothing), otherwise `scale=` (`A:minor`, `C#:major`, `dorian`, `mixolydian`, `pentatonic`, `minor_pentatonic`, `blues`, `harmonic_minor`, `chromatic`, ... or a list `C,D,E,G,A`), otherwise the note stays where it was sung. `timing=` (0..1) moves onsets toward the written notes. At 1 that helps a singer who is clearly off the beat, by about 80 ms, but it can put single notes of one who is nearly in time, off by about 40 ms, further from it than they were sung; `patina tune song.song` lists each note that moved. `grid=0.5` moves the notes with nothing written for them to the song's grid, here every half beat (`0.333333` for triplets), and the written ones all the way to where they are written; with `timing=0.7` both go only 70% of the way. Each grid line takes the note that starts nearest to it and the notes between move along, so a fast run keeps its order. Rests take up the difference. Where that would make a legato note more than half as long again or a third shorter, its onset or the next one stays where it was sung, and the tuner says how many did. Written notes and the notes right before them have no such limit.
- Per note, on the track line (every note) or a `tune TRACK NOTES` line (`3`, `3..5`, `2,4,9`, `@1.42s` the note sounding at that second of the take, `@1.2s..3.4s` what is sung between those, `@1.42s:E3` only the E3 there, `all`; later lines win): `pitch=` (`E4`, `E4+12c`, `220hz`, `+1` semitones, `-30c`, `keep`), `correct=` (0..1, how far a snap moves the center), `drift=` (−1..2: 1 keeps the slow wander, 0 flattens it, −1 mirrors it), `vibrato=` (0..3: 1 as sung, 0 none), `transition=` (ms of the glide into the note; default: the slide as sung, its ends moved; `0` is a hard step), `formant=` (semitones, 0 = the singer's throat), `note_gain=` (dB, or `off`: the note is silent, the consonants around it stay; a note tied to it fades over the 20 ms on either side of their border), `shift=` (beats), `len=` (beats). Prefer the `@from..to` that `patina tune` prints: it still finds its note when a later version of the tuner cuts the take differently, and both halves if it hears two notes there; a number may then mean another note.
- Where the tuner hears one note and you hear two, `cut` it; where it hears two and you hear one, `join` them. All cuts and joins are made before any note is named, joins first, so a join and a cut together move a border; numbers count the notes that result. A cut within 100 ms of a legato border the tuner heard moves that border; for a shorter note, cut at both its ends. Cuts are made in the order they are written, and none moves a border that one before it set. Outside a song: `patina tune take.wav --edit "cut @1.42s" --edit "@1.6s pitch=E4" --out fixed.wav`.
- **The room**: `reverb_wet`, the share of the whole mix that goes into the reverb, starts at 0.3, and a voice in it loses words. So in a song that doesn't mention `reverb_wet`, a `vocal=` track gets only a fifth of it, and the other tracks get all of it. The same goes for a bus with nothing but `vocal=` tracks on it. It doesn't for a voice that has a `reverb_send` (on its own line or its bus's), is placed around the head, or shares a bus with other tracks. To choose the room yourself, turn that one off, and give the voice a send of its own:

```
set reverb_wet=0 reverb_decay=0.6
track lead vocal=take.wav at=8 scale=A:minor reverb_send=0.12
```
- Natural by default: drift and vibrato are kept, slides are kept and re-aimed, a short slurred note rides its neighbours, consonants, attacks and breaths keep their own time and samples, and a note nobody asked to change comes out as it went in. A first note moved back starts the take that much before its `at=`, so the consonant before it is kept. A pause that gets shorter loses its quietest part, in one piece, and nothing of the last 120 ms before the next note; when less than that is left, it is the end of the pause that stays, as it was sung, and its start that goes. A pause of 140 ms or less that gets longer waits in its quietest 20 ms, a "t" before its burst.
- The track is a tape-deck track: it takes the mixer strip (`gain=`, `pan=`, sends, inserts) and renders as its own stem.

### By hand

`patina --play song.song` shows a **Tuner** tab at the top when the song has a vocal. It opens the take's notes: each a body on the row of its semitone, as thick as it is loud, brass where a `tune` line names it. The bright line is the pitch you hear, the faint one what was sung.

- Drag a note to another semitone; with Shift, by cents. When you let go, the song that is playing gets the edited take. If it comes to that note within three seconds, you hear the edit there. Otherwise the phrase, from rest to rest, is sung again and played alone and dry. A click plays a phrase as it is.
- Space plays the whole song with every edit, saved or not, from the bar before the phrase you last touched (before that, the first one in view). Space again stops it, and once more plays from the same place. In a busy song, or late in a long take, it takes a moment: the strip under the notes says at once where it is going. Not together with `--osc`.
- Double-click a note to put it back. `tune TRACK all` lines stay.
- Hold Alt (Option on a Mac) to see where a click would cut, and which border would move there. Two clicks on a cut take it away.
- Cmd-Z and Shift-Cmd-Z undo and redo (Ctrl on Linux and Windows). The wheel moves along the take, pinching or Cmd with the wheel zooms, Escape lets go of a note without moving it.
- Every edit is a word on a `tune` line, so the text can do all the window does. The file is written when you save (Cmd-S), and only this track's `tune` lines change in it. If somebody else has changed the file, the window asks. Edits you had not saved when you closed the window wait in `song.song.unsaved` and are there again the next time; if the song has been changed since, the window asks first. Once they are saved or taken back, that file is gone.
- Two things wait until the song is opened again: what a `bounce` has of the vocal, and a vocal whose throat is automated (`smp_formant`). The window says so when you save. It also says so when somebody else has moved the take or changed the tempo in the file: the song that is playing then stays as it was.
- With `--watch` the song has an edit once you save it, and then nothing waits, those two neither. Until then a note you let go plays its phrase alone, and Space plays the song with it. When somebody else saves the file, the window goes on with it as the song does. It asks only if you have edits that are not saved, and says so when keeping them would drop the file's own edits of that vocal.

## Chord tuning

One note inside a strummed guitar's or a piano's chord, on a track of its own (`src/tune/chords`, design and measurements in [chord-tuning.md](chord-tuning.md)):

```
track gtr chords=strum.wav at=4
tune gtr chord @1.42s E2,B2,E3,G#3             # what sounds after the strum at 1.42 s
tune gtr @1.42s:G#3 pitch=G3                   # E major turns into E minor
tune gtr @1.42s:E2 note_gain=-6                # its bass note, softer
tune gtr @1.42s:B2 note_gain=off               # its fifth, muted
```

- Only chords you write down are touched, two to four notes each, on guitar and piano. `patina tune strum.wav --chords --edit "chord @1.42s E2,B2,E3,G#3"` lists their notes with their pitch and level.
- A `chords=` track takes `scale=`, `pitch=`, `correct=` and `note_gain=`. The notes must hold their pitch: no bends, no vibrato.
- A note with its octave in the same chord is changed with a warning: it is the weak spot.
- The Tuner window doesn't show these tracks: edit their notes in the text.

# Chord tuning: design note

`track gtr chords=take.wav` takes a recording of several notes at once, a
strummed guitar or a piano, and `tune` lines change single notes in it:

```
track gtr chords=strum.wav at=4
tune gtr chord @1.42s E2,B2,E3,G#3      # what sounds after the strum at 1.42 s
tune gtr @1.42s:G#3 pitch=G3            # E major turns into E minor
tune gtr @1.42s:E2 note_gain=-6         # its bass note, softer
tune gtr @1.42s:B2 note_gain=off        # its fifth, muted
```

Only chords that are written down are touched. The code is
`src/tune/chords/`.

## How it works

1. **Hear** (`hear.rs`). Strums are where the spectrum jumps up. After a
   written one, a window of up to 0.8 s gives the peaks, and each named note
   takes those on its partials. A stiff string's partials are at
   `h f0 sqrt(1 + b h^2)`; `f0` and `b` are measured for every note, on the
   partials no other note claims. A note rings on through later strums until
   its partials drop by 14 dB or it is struck again.
2. **Fit** (`fit.rs`). A partial is a carrier of fixed frequency under an
   envelope that may change every 10 ms. All partials of all notes are fitted
   to the recording together, by least squares, so two that lie 6 Hz apart are
   told apart by their beating and not by a filter. Each envelope is held
   smooth by a critically damped prior with a memory of 0.12 s. A plain
   random-walk prior is not enough: solved to the end, it let neighbours 40 Hz
   apart trade energy. A note that a strum ends is fitted up to that strum and
   carried on as it was for its last 20 ms, so a string struck again is never
   two lines on one place at once.
3. **Share** (`share.rs`). Partials less than 5 Hz apart are one line. It is
   split by how it beats, and by how loud each note's clear partials say its
   share should be.
4. **Change** (`mod.rs`). A changed note's partials are taken out of the
   recording and put back at their new pitch and level, with the envelopes
   they had. Pick noise, hammers and every line that no changed note stands on
   stay in the recording, sample for sample. An edit lasts as long as its note:
   through later strums, until the note is damped, struck again, or the take
   ends.

## Measured

The test adds up single notes of patina's own guitars and pianos, so the chord
with one note really played differently is known. Real recordings can't be
checked that way, and none is measured with these settings yet. Distance: the mean difference in level over all
time-frequency cells that can be heard, in dB. "Best" is the same edit made on
the lone note before the notes were added up: what separation without a fault
would give. "One note muted" is the distance to the chord really played
without it. 16 chords each: thirds, fifths, octaves, triads, four notes, one
note 10 dB softer or 6 dB louder, strummed and at once, with some room. Notes
are moved by a semitone.

| 16 chords of the | untouched | edited | best | one note muted |
|---|---|---|---|---|
| steel guitar | 5.4 | 2.4 | 1.9 | 1.1 |
| nylon guitar | 4.5 | 2.1 | 1.8 | 1.1 |
| grand piano | 4.8 | 2.8 | 2.5 | 1.1 |
| felt piano | 4.7 | 2.6 | 2.2 | 0.8 |
| all four: octaves only | 6.9 | 4.1 | 2.7 | 3.3 |

- The partials of the notes nobody asked to change, where no changed one lies
  within 12 Hz, moved by 0.02 dB or less (r.m.s., mean of 16 chords) and by
  0.7 dB at worst, in one piano chord with a lot of room. A chord with no edit comes out sample for
  sample as it went in.
- What stays behind: four of these chords were looked at partial by partial,
  three seconds each, before the last change to the prior. In every one, a partial of the old note stays at 10 to
  25 dB under the chord where the chord really played has it 25 to 51 dB lower.
  In three of the four, another note has a partial within a few Hz of it.
- Octaves are the weak spot. Every partial of the upper note lies on one of
  the lower, and only its loudness can be guessed. Moving the upper note
  leaves some of it behind.
- Time, on GitHub's four-thread machine, stereo at 44.1 kHz, for made-up
  strums of four notes: ten seconds with five strums, one note of each moved,
  take 2.7 s, and 0.1 s before that to hear the notes; thirty seconds with
  fifteen strums take 6.2 s and 0.3 s. It happens once, when the song is
  loaded.
- No one has listened to the results yet; all of this is measured.
- Hearing the notes without being told them is not good enough yet: F1 0.93 on
  chords added up from single notes, but 0.75 on the first 9 seconds of four
  GuitarSet takes (onset within 60 ms, pitch within 60 cents). So the chord is
  written down.

### Several strums

Seven takes for each instrument, added up from single notes as above. The high
or the lowest note of a chord rings on under a new note (2 takes); a second
chord ends the first after 2.2 or 1.1 s (2); a chord is struck three times and
one or all of them are changed (2); six strums come half a second apart (1).

| 7 takes of the | untouched | edited | best | one note muted |
|---|---|---|---|---|
| steel guitar | 3.4 | 1.9 | 1.7 | 0.6 |
| nylon guitar | 2.9 | 0.9 | 0.7 | 0.5 |
| grand piano | 2.8 | 1.2 | 1.0 | 0.6 |
| felt piano | 2.6 | 1.3 | 1.1 | 0.5 |

- A muted note that the next strum ends leaves nothing behind after it. Where the
  note would ring on, or is struck again, the error in the 0.3 s after a strum
  is 12 to 41 dB under what sounds there, worst with a steel guitar's lowest note.
- The last 60 ms before the next strum are less clean than the rest: in the worst
  20 ms of them the error is 3 to 27 dB under all that sounds, against 13 to 45 dB
  0.4 s earlier. With the lowest note it is 2 to 7 dB under, and on the grand
  piano 2 dB louder than all that sounds. Why is not known.
- Hardest with one note muted: the lowest note ringing on, 1.3 to 1.7 dB, and
  strumming twice a second, 0.8 to 1.0. The other five takes: 0.1 to 0.6.

## Limits

- The Tuner window doesn't show `chords=` tracks: their notes are edited in the
  song's text.
- Two to four notes a chord.
- Notes must hold their pitch: no bends, no vibrato, no slides. `drift=`,
  `vibrato=`, `transition=`, `formant=`, `shift=` and `len=` are for `vocal=`.
- A note's body resonances move with it, as in resampling. For a semitone or
  two that is small.
- Partials above 10 kHz are left as they are.
- Not tested: distorted guitar, voices together, a full mix.

## Sources

- H. Vold and J. Leuridan, "High resolution order tracking at extreme slew
  rates, using Kalman tracking filters", SAE 931288, 1993.
- C. Feldbauer and R. Hoeldrich, "Realization of a Vold-Kalman tracking
  filter: a least squares problem", DAFx 2000.
- R. Badeau, "Gaussian modeling of mixtures of non-stationary signals in the
  time-frequency domain (HR-NMF)", WASPAA 2011.
- Y. Li, J. Woodruff and D. Wang, "Monaural musical sound separation based on
  pitch and common amplitude modulation", IEEE TASLP 17(7), 2009.
- T. Virtanen and A. Klapuri, "Separation of harmonic sounds using linear
  models for the overtone series", ICASSP 2002.
- Measured on, never in the repo: GuitarSet, Q. Xi et al., ISMIR 2018,
  CC BY 4.0.

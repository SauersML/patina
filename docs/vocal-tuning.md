# Vocal tuning: design note

`track lead vocal=take.wav` tunes a recorded voice note by note, in the
manner of Melodyne and Logic's Flex Pitch, and every choice is written in
the song text. The code is `src/tune/`. This note records what was chosen
and why.

## What it has to do

- Work on real sung takes, not only on synth voices.
- Give note-level control. Detect the notes and the pitch line, then per
  note: set the pitch (to a scale, to a written melody or by hand), keep
  or reduce drift and vibrato, set the transition speed, and move or
  stretch the timing.
- Sound natural:
  - the throat (formants) stays where it was;
  - vibrato and slides stay unless asked;
  - no hard steps unless asked;
  - breaths and consonants are untouched;
  - time changes without phasiness.
- Let an agent check its own result in text.

## Choices

### Pitch tracking: pYIN

The tracker is pYIN (Mauch and Dixon 2014), with librosa's defaults, which
follow the reference implementation:

- 100 thresholds with a Beta(2, 18) prior;
- a Boltzmann(2) prior over the rank of each dip;
- 0.01 of a threshold's weight to the deepest dip when no dip gets under it;
- an HMM over 0.1-semitone bins, each with a voiced and an unvoiced copy;
- a triangular transition of at most 35.92 octaves a second;
- a voicing switch probability of 0.01;
- Viterbi decoding.

Frames are 5 ms apart, so vibrato is followed. The chosen bin is sharpened
to its parabolic YIN dip.

That path calls almost anything with a trace of pitch voiced, and then
breaths and consonants turn into notes. So a frame is compared with the
loudest one within half a second. If it is perfectly periodic, it counts as
sung down to 40 dB under that: soft endings are. The rougher it is, the
louder it has to be: 10 dB under at an aperiodicity of 0.6 (the median of
seven frames), and nothing rougher than that is sung. The limits are loose
on purpose: a breath that became a note can be ignored, but a note that
isn't shown can't be edited. A clean end on the same pitch (under 0.15, less
than half a semitone a frame) stays with its note however faint it gets:
passed through at the old pitch, it would sound beside a note that was
moved. The rest is passed through as it was.

One change from textbook YIN: the difference function is taken
symmetrically about the frame's centre. A one-sided window dates each
estimate half a lag late, which lagged a 5.5 Hz vibrato by about 12 cents
in our test. Tests hold a steady tone within 2 cents from 82 to 880 Hz,
and a ±50-cent vibrato within 8 cents.

A raspy voice has a weaker pulse every second time. Then two periods fit
better than one, and pYIN hears it an octave too low. So wherever a dip has
another one at half its lag, we compare the odd harmonics of the longer
period with the even ones (the subharmonic-to-harmonic ratio, Sun 2002).
Under 0.28 the odd ones are no harmonics, and the chance goes to the shorter
period. 0.28 is our choice: made-up sopranos with a weak fundamental are
heard an octave too high from about 0.3 on.

This only holds while the longer period is below 196 Hz. On higher notes the
harmonics lie so far apart that an open vowel can lift every second one, and
a clean note looks raspy. In 40 marked takes nearly all the right moves
(10,717 of 10,912 frames) lie below 196 Hz, but only 39 of the 411 wrong
ones. The limit was chosen on half of the singers and counted on the other
half, both ways: 196 and 220 Hz, and we took the lower. The finished rule
was then checked on the same 40 takes, so no fresh voice has tested it.

There it moves ten stretches up an octave, 1.6 s in two takes, and both
annotators agree with all ten. The price is in the raspiest take, number 34.
Two short marked notes, at 1.99 s (35 ms) and 6.68 s (111 ms), are no longer
listed. Each was marked by only one annotator, and both had been heard an
octave low. The note at 2.11 s now has the right pitch but starts 0.1 s late.

### Notes: the Melodyne decomposition

Melodyne's manual defines three parts of a note's pitch:

- the **pitch center**, the note's "center of gravity";
- **pitch drift**, slow and usually unintended;
- **pitch modulation**, fast: vibrato and trills.

For drift and modulation, 100% is the line as sung, 0% is flat and −100%
is mirrored. Its Correct Pitch macro moves centers toward the semitone and
reduces drift, and leaves modulation alone.

We split the line the same way:

- **slow** is a moving average run twice over 160 ms (a 320 ms triangle)
  inside each note;
- **drift** is slow minus the center;
- **vibrato** is pitch minus slow.

Notes come from an optimal piecewise-constant fit of the slow line:

- A split must save as much as a 60-cent step held 100 ms either side.
- Short pieces with no plateau, lying between their neighbours, are glides
  and are dissolved into them.
- A note sung again on the same pitch splits where the level dips by 5 dB
  and comes back. Strong vibrato makes the level dip once a cycle too, so
  under 10 dB a dip has to be twice as deep as its neighbours 90 to 300 ms
  away. The border is halfway up from the bottom, where vocadito's
  annotators put it.

Tony's note HMM (Mauch et al. 2015) was the alternative. The DP is simpler,
deterministic, and splits sung steps but not drift or vibrato in the tests.

### The new pitch line

The new pitch line is the old one, moved and reshaped:

    target(t) = C + drift × (slow(t) − c) + vibrato × (pitch(t) − slow(t))

Here c is the sung center and C the new one.

- **Defaults.** Drift and vibrato default to 1. A tuned note keeps every
  scoop and wobble and is only re-centered. This is what keeps it from
  sounding like auto-tune.
- **Legato steps.** Between legato notes the sung slide is kept and its
  ends move to the new centers. Inside the slide each note's own line is
  blended (its center, drift and vibrato settings), so a note asked to
  hold flatter is as flat at its edge as in its core; with both at 1 this
  is the sung slide moved. `transition=MS` replaces it with a smooth
  glide of that length.
- **Hard steps.** `transition=0` gives the hard step of the auto-tune
  effect: zero retune speed, flat vibrato. It is never a default.
- **Short slurred notes.** A note under 100 ms slurred between neighbours
  rides their moves instead of snapping. It is part of the glide.

### Resynthesis: TD-PSOLA on the take's own periods

The options we weighed:

- **WORLD** (DIO/Harvest + CheapTrick + D4C) re-synthesizes the voice from
  a model. In copy-synthesis it scores below PSOLA: MOS 3.61 against 4.10,
  with the original at 4.30 (Morrison et al., Interspeech 2020, Table 3).
  It tends to voice breaths and consonants, which makes them buzzy.
- **Phase vocoder with phase locking** (Laroche and Dolson 1999) plus a
  true-envelope formant correction (Röbel and Rodet 2005) handles
  polyphony and large shifts. But it smears transients, which needs
  Röbel's 2003 transient handling. It risks phasiness, and it changes
  every sample, including what nobody asked to change.
- **TD-PSOLA** (Moulines and Charpentier 1990) moves whole glottal periods:
  - the formants stay put by construction;
  - it has no phase to lose, so no phasiness;
  - time stretching repeats or drops periods, the way a singer holds a
    vowel;
  - its known limits (rough beyond about an octave, buzz from bad marks)
    lie outside pitch correction's range, which is mostly under a few
    semitones.

  Melodyne's patent (US 8,022,286) covers its analysis and names no
  resynthesis method.

We chose TD-PSOLA, built as follows:

- **Analysis marks.** Each mark is one waveform period from the last,
  placed by cross-correlation with the period before. Marks are therefore
  consistent cycle to cycle, which matters more than hitting the exact
  glottal-closure instant.
- **Unvoiced stretches** (breaths, s, t, k) are read where the clock is,
  never repeated period by period, so a stretched breath does not buzz.
- **Grains.** Half-windows are raised cosines whose neighbours sum to
  exactly 1. A grain is never longer than its own period, which would
  carry its neighbour's pulse as an echo.
- **No change is no change.** With nothing asked, the output is the take
  to rounding (`no_change_gives_back_the_take`). Breaths between notes
  correlate 1.000 with the take.
- **Timing.** A piecewise-linear time map. Each note's first 40 ms (the
  consonant and attack) and the last 120 ms before an onset keep their own
  speed. Only the sustained vowel stretches.
- **Formant shift** (`formant=`) reads each grain faster or slower.
- **Transitions stay at the edges.** Between legato notes, the blend from
  one note's correction to the next is confined to the edges that the
  measurement trims (15% of each note, at most 60 ms; 40% for an asked
  `transition=`). A neighbour that is not being changed takes no part of
  it. A first version let the blend reach 150 ms into a note: on a take
  where two close notes were snapped in opposite directions, it added
  drift (14 → 81 cents) and missed the target by 26 cents, and it moved
  an unedited neighbour by 8 cents (`correcting_never_adds_drift_to_a_note`,
  `an_edit_leaves_its_unedited_neighbour_alone`).

### Checks

`patina tune` re-tracks the output with the same pYIN and measures it
against the plan. These measures are standard practice; they do not come
from a perceptual study:

- **Pitch:** each note's error against its target.
- **Drift and vibrato:** what was kept, against what was asked.
- **Transitions:** 20–80% times. A new step under 15 ms is the auto-tune
  artifact and is flagged.
- **Formants:** the log-spectral distance of the cepstral envelope from
  the take's, beside what plain resampling would give.
- **Voice quality:** jitter, shimmer and HNR before and after. Grain
  artifacts raise the first two and lower the third.
- **Breaths and consonants:** correlation of the unvoiced stretches with
  the take.

## Measured

The take is VocalSet `m2_caro_straight` (CC BY 4.0, 44.1 kHz, 33 s,
56 notes). It is not in the repo.

| request | held-note error, mean / worst | envelope distance (PSOLA / resampling) | jitter | shimmer | HNR |
|---|---|---|---|---|---|
| `scale=D:major` | 1.8 / 28 cents | 2.2 / 2.0 dB (shifts small) | 0.56 → 0.54% | 0.45 → 0.44 dB | 16.2 → 16.5 dB |
| `pitch=+3` | 1.0 / 4.2 cents | 3.1 / 10.6 dB | 0.56 → 0.51% | 0.45 → 0.41 dB | 16.2 → 17.2 dB |
| `pitch=-4` | 1.6 / 15.6 cents | 3.0 / 13.1 dB | 0.56 → 0.54% | 0.45 → 0.49 dB | 16.2 → 14.6 dB |

- **Breaths and consonants:** in every run, 13 stretches correlate 1.000
  with the take.
- **Vibrato:** `vibrato=0.5` halves the measured extent (±37 → ±19 cents,
  ±75 → ±38).
- **Downward shifts:** the lower HNR at −4 is PSOLA's known weakness
  going down, where grains no longer overlap.

The same fixes, on a 10 s test take with 22 notes, tuned with `scale=D:major`:

- held-note error: mean 0.7 cents, worst 2.7;
- the two notes that had grown drift are now 14 → 14 and 28 → 34 cents,
  and they land within 3 cents of their targets.

An edit of notes 7 and 15 leaves note 16's core, frame by frame, within
about 1 cent of the take. Its table center moves 2 to 4 cents because of
the note's −46 dB tail, which the slow line averages in.

### How well it hears

`examples/hearing.rs` scores the analysis on takes whose pitch and note
starts are known. The `vocal` workflow runs it on made-up singers and on
vocadito: 40 solo takes marked by hand (Bittner et al. 2021, CC BY 4.0).

| takes | frames within 50 cents | octave errors | note starts, F1 at 50 ms | with pitch |
|---|---|---|---|---|
| vocadito | 98.8% | 0.1% | 79.8 | 70.2 |
| made-up singers and the voice box | 94.2% | 0.5% | 93.2 | 91.4 |

vocadito's two annotators agree with each other to 80.5 and 72.8. That is
the ceiling there, not 100. Its pitch and its notes were first estimated by
Tony, which uses pYIN as we do, and then corrected by hand, so both scores
may be a little kind to us. The weak spots:

- **Fry bass:** 40% of its frames go unheard. It sings below the 60 Hz floor.
- **A raspy voice above 196 Hz:** can still be heard an octave low.
- **Top soprano:** 5% octave errors, on notes above the 1100 Hz ceiling.
- **A room or headphone bleed:** heard as voice between the notes. 127 of the
  2,236 notes listed in vocadito have no voice in them (113 of 2,207 before
  second syllables were heard).
- **Long held notes:** still cut. 40 recordings of them (VocalSet, Wilkins et
  al. 2018, CC BY 4.0), about three notes in each, are listed as 282 notes.
  Before the rule for vibrato above it was 358; 14 recordings are in fewer
  pieces now and three in one more.

### Lowering: residual grains tried and dropped

TD-PSOLA lowering leaves the grain windows short of each other, so the
waveform dips once a period. We tried LP-PSOLA: grains cut from the
linear-prediction residual (order 2 + kHz, 30 ms frames every 10 ms), with
the take's envelope put back afterwards. It won on a synthetic pulse-train
vowel, but it lost on real takes in CI (`vocal` workflow, A/B against the
plain path):

| take, shift | HNR after, plain / LP | jitter after, plain / LP | envelope distance, plain / LP |
|---|---|---|---|
| Twinkle, −4 | 20.2 / 19.5 dB | 0.42 / 0.45% | 3.05 / 3.12 dB |
| Twinkle, −7 | 19.5 / 18.9 dB | 0.46 / 0.48% | 3.24 / 3.30 dB |
| citation (soprano), −4 | 16.6 / 13.2 dB | 1.37 / 0.40% | 3.36 / 3.86 dB |
| citation (soprano), −7 | 16.8 / 12.8 dB | 0.44 / 1.17% | 3.62 / 3.96 dB |

The likely cause is that a high-order LPC on high voices models the
harmonics rather than the envelope. The residual is then not pulse-like,
and frame switching adds roughness. Lowering stays on plain TD-PSOLA.

### Lowering: marks on glottal closures (kept), gap filling (dropped)

Two more attempts at lowering, each judged by an A/B in the `vocal` CI
workflow against plain TD-PSOLA:

- **Marks on glottal closures (kept).** Each run's marks are moved
  together, all by the same share of a period, onto the sharpest change in
  each cycle: the largest smoothed squared derivative, which is where a
  cycle's energy starts. A grain's window then peaks on the pulse, and the
  dip that lowering leaves between windows falls on the quiet end of the
  period.
  - Envelope distance: Twinkle 3.05 → 2.84 dB at −4 and 3.24 → 3.13 dB at
    −7; at +3, 3.02 → 2.81 dB.
  - Worst held-note error on Twinkle at −4: 22.7 → 17.3 cents.
  - The soprano take and the long a cappella stay within 0.02 dB. HNR is
    within 0.1 dB, except the soprano take, which loses 0.1 to 0.4 dB.
- **Gap filled by each grain's own decay (dropped).** Each grain held full
  weight until a half-period crossfade, and its last stretch was carried on
  by linear prediction from its own cycle. This made envelope distance
  0.5 to 1.5 dB worse on every take, and HNR slightly worse.

The long a cappella (`imy1`, 209 s) with plain TD-PSOLA at −4: held notes
0.5 cents mean error (worst 2.0), envelope distance 2.81 dB (6.33 for
resampling), HNR 13.9 → 12.7 dB. Its 42 notes are right: the file is
silence apart from three 15 s sung stretches, at about 45, 90 and 160 s,
with 14 notes each (`--voicing` in `examples/tune.rs` shows this).

### Breath left where it was sung: tried and dropped

Above 4 kHz, what doesn't repeat from cycle to cycle was left where it was
sung (synthetic voices, −50 cents). An uneven voice's tone passes for breath
and keeps the old pitch: 9.8 dB from the ideal on a raspy voice, 2.0 as it is.
Shifting there and back can't judge this: what is left alone scores best.
Open: a high voice, 520 Hz, is 4.5 dB off there (0.7 is chance), in its vowel.

### Reading a melody in order: tried and left out

With a melody written on the track, a sung note goes to the written note it
overlaps most. A singer who is 80 ms off the beat gets a wrong pitch
that way in one note of nine. We tried reading the whole take in order, as
one follows a score: the cheapest path through all notes, where being late, a
wrong pitch, a note left out, sung in pieces or written nowhere, and two
written notes heard as one each have a price (dynamic programming, as in
R. Dannenberg, "An On-Line Algorithm for Real-Time Accompaniment", ICMC 1984).
Notes that went to a wrong pitch, of about 3,000 in each row, before and after
(20 vocadito takes, three melodies each, made from the marked notes):

| the singer is | all marked notes | without those under 80 ms |
|---|---|---|
| in time | 24, 24 | 0, 15 |
| about 40 ms off | 119, 57 | 61, 25 |
| about 80 ms off | 350, 84 | 266, 43 |
| about 40 ms off, and one note in five is written otherwise | 96, 48 | 50, 20 |

It helps a singer who is off the beat and harms one who is in time: one take
went from no wrong note to 6, and the limit set beforehand was 3. So the
simple rule stays. The prices were chosen on these same takes; the other 20
were not tried with them. To go on from here: `src/tune/follow.rs` at 5b6e8fd1
(branch `tune/follow-the-singer-6`), the search at a6e6cb55
(`lab/who-wrote-that-7`). It chose LATE_S 0.12, PROMPT_S 0.03, OFF_CENTS 45,
WRONG_PITCH 4.5, UNWRITTEN 3, UNSUNG 2.25, TWO_IN_ONE 1.5, PIECE 1, APART 1.6
and CLEAR 0.3, an unclear note always goes to the written note it is sung over,
and a piece no longer pays for what it reaches into the next note.

### `correct=` as a threshold: tried and left out

`correct=` moves every note by the same share. We tried a limit instead: a note
that is far off lands, one that is close stays exactly as sung. On the held
notes of one phrase, by an independent pitch tracker, the middle note was 14 to
17 cents off as sung, 7 to 8 with the limit at 0.7 and 5 with the share of 0.7.
So the share stays (branch `tune/good-enough-for-jazz`, pull request 84).

### A trained vocoder: tried and left out

Moved notes were sung again by BigVGAN v2 (S. Lee et al., ICLR 2023;
`nvidia/bigvgan_v2_44khz_128band_512x`, code and weights MIT), everything else
stayed the take itself. Each frame was read faster or slower, so that its
harmonics land on our pitch line, the untouched frame's envelope was put back,
and the model turned the mel spectrum into sound. 76 long notes from 39
vocadito takes, moved up and down in turn, `patina tune` as of a7a85b77 /
vocoder, lower is better:

| moved by | off the asked line | envelope distance | HNR lost |
|---|---|---|---|
| 50 cents | 2.7 / 15.7 cents | 1.68 / 1.32 dB | -0.5 / 2.6 dB |
| 100 cents | 2.8 / 13.4 cents | 1.74 / 1.53 dB | -0.6 / 3.1 dB |
| 200 cents | 2.7 / 14.4 cents | 1.79 / 1.76 dB | -0.6 / 4.3 dB |

All differences but the envelope at 200 cents are over two standard errors,
paired between takes. A move of 20 cents came out the same way in pitch and
HNR, without a clear gain in the envelope. The rule set beforehand was: better
in two of envelope, HNR and moving there and back, worse in nothing. It is
worse in pitch and HNR at every size. Copying a take without moving it already
costs 9.4 cents and 1.5 dB, so most of the pitch error is the model's own, and
taking only the part below 7 kHz from it changes neither.
It also needs 2 GB of memory and 5 to 6 s on four cores for 2 s of sound.
What it does better, the envelope at 50 and 100 cents, is room left in our own
grains or a flaw of the measure; that is open. The measures were written for
this test and can't be compared with the tables above, no second ruler checked
them, and nobody has listened. Programs: 697d76e5 (`refs/keep/lab/a-net-sings-it`).

### Which notes to move

Which note was meant only the singer knows. On 40 public takes (vocadito), with
wrong notes put in by us, moving every note to the scale was worse than moving
none. The key was only guessed there, and everything the singers sang counted as
meant, except the wrong notes we had put in. With the right key it was not
tested.

So name the notes that are wrong, and move those. Without `scale=` all others
stay as sung. With `correct=0` beside it they do too, except a note under 100 ms
slurred to a neighbour: it goes along when that one moves.

    tune lead @5.80s pitch=A4

With a key that moves nothing by itself (`scale=A:minor correct=0`) `patina tune`
names some to look at first: the tenth of the notes that lie furthest from the
scale, each with the line that would move it.

    ? @5.80s  A4+30c  30 cents over A4  tune lead @5.80s pitch=A4

The list is a place to start, not a check. In a test with planted mistakes on 40
public solo takes, with the key guessed, its first tenth held about 23 of 100
mistakes on notes long enough to judge, against about 12 by chance. Most wrong
notes are not in it. Without a key it did hardly better than chance, so there is
none then. Notes under 0.13 s are only counted: from the centre alone nobody can
tell which note they are. Singing with a band was not tested.

### An edit in the song that plays

While a song plays, an edited take comes in over 10 ms, on a straight line
from the old take to the new one. Measured in the middle of sung notes, about
2500 changes in each row (vocadito's takes 1 to 10), against the two takes
played alone. The levels are against the quieter of the two in the same
moment: the middle case, one in ten, the worst.

| Every note up by | Largest step | Level over the 10 ms | Its quietest 5 ms |
|---|---|---|---|
| 1 semitone | 1.02 times | −1.5, −3.1, −9.5 dB | −3.3, −6.5, −14.6 dB |
| 12 semitones | 1.00 times | −0.2, −1.1, −4.6 dB | −1.1, −3.0, −13.2 dB |

The step is the worst case, against the largest one that either take makes by
itself within 10 ms around. So nothing jumps, but the level dips for a moment.
On a straight line two equally loud sounds with nothing in common lose 1.8 dB
on average. It was chosen because it changes no bit where the two takes are
the same. Nobody has listened to it yet.

In a song that nobody edits, the question whether a new take is there costs
0.20 % more instructions with one vocal and nothing else, 0.06 % with 8 synth
voices beside it, and at most 0.02 % with no recording playing (x86). It is
most with 4 or 8 sampler notes and nothing else: 0.33 to 0.61 %.

## Not done yet

- Several voices at once: PSOLA needs one. Struck strings have
  [chord tuning](chord-tuning.md).
- Shifts beyond about an octave, and a better lowering than plain TD-PSOLA
  (HNR still drops about 1 to 2 dB at −4 to −7).
- A true-envelope formant correction for very large shifts.
- Tony's note HMM as an alternative segmenter.
- A per-note `time=` warp inside a note.

## Sources

- M. Mauch and S. Dixon, "pYIN: a fundamental frequency estimator using
  probabilistic threshold distributions", ICASSP 2014.
- Reference code:
  https://github.com/c4dm/pyin.
- librosa's `pyin`.
- M. Mauch et al., "Computer-aided melody note transcription using the
  Tony software", 2015.
- E. Moulines and F. Charpentier, "Pitch-synchronous waveform processing
  techniques for text-to-speech synthesis using diphones", Speech
  Communication 9, 1990.
- T. Drugman et al., "Detection of glottal closure instants from speech
  signals: a quantitative review", IEEE TASLP 20(3), 2012.
- J. Laroche and M. Dolson, "Improved phase vocoder time-scale
  modification of audio", IEEE TSAP 7(3), 1999.
- A. Röbel and X. Rodet, "Efficient spectral envelope estimation and its
  application to pitch shifting and envelope preservation", DAFx 2005.
- A. Röbel, "A new approach to transient processing in the phase
  vocoder", DAFx 2003.
- M. Morise, F. Yokomori and K. Ozawa, "WORLD: a vocoder-based
  high-quality speech synthesis system", IEICE E99-D(7), 2016.
- M. Morrison et al., "Controllable neural prosody synthesis",
  Interspeech 2020: copy-synthesis MOS for PSOLA and WORLD.
- X. Sun, "Pitch determination and voice quality analysis using
  subharmonic-to-harmonic ratio", ICASSP 2002.
- Celemony, Melodyne 5 manual: pitch center, modulation, drift,
  Correct Pitch.
- US patent 8,022,286.
- Apple, Logic Pro Flex Pitch help: per-note drift, fine pitch, vibrato,
  gain and formant; sibilants and plosives are retained.
- T. Saitou, M. Unoki and M. Akagi, "Development of an F0 control model
  based on F0 dynamic characteristics for singing-voice synthesis",
  Speech Communication 46, 2005: overshoot, preparation, vibrato and fine
  fluctuation all add to naturalness.

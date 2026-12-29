# Song files

A song is plain text, and `patina x.song` opens it. All tracks start at beat
0 and run side by side. `#` starts a comment. The full reference is at the top of
[`src/song.rs`](../src/song.rs), every knob in `patina --params`.

```song
bpm 100
gate 0.85                      # how much of its length a note is held; the gap is 80 ms at most
section CH1 8..16              # a name for beats 8 to 16

track lead vel=0.9 len=0.5     # this track's own velocity and length, in beats
E5:1 D5 C5 | [C4 E4 G4]:2@0.6 R:2
>CH1 (C5 E5)x4 G5:4

automate lead.cutoff           # a knob of the lead, moving
500 7000:8@exp R:4 600:4@smooth
automate reverb_wet: 0.5 during CH1 base 0.15
```

## Notes

| | |
|---|---|
| `C4` `F#3` `Eb5` `60` | a note; C4 is MIDI 60 |
| `[C4 E4 G4]` | a chord |
| `R` or `.` | a rest, as long as a note would be there; `R:2` is two beats |
| `C4:2` | its length in beats; without one it's the track's `len=`, or else 1 |
| `C4@0.6` | its velocity |
| `C4>G3` | a glide from its own pitch to another over the note; `A1:4>-12` in semitones, `[C4>D4 G4]:2` for one note of a chord |
| `C4:2>G3@0.6` | length, glide and velocity on one note |
| `(C4 E4)x4` | four times; the bracket closes on the line it opens on |
| `>16` | go to beat 16, forwards or back, on any track or lane |
| `\|` | a bar line, for the reader |

`automate TRACK.bend_curve` (−1 to 1) shapes glides: 0 is straight, positive moves
early and settles, negative falls late. Synth tracks glide, also those that play a
`synth` block of your own, and so do vox, sampler and instrument tracks.

`automate TRACK.glide` (seconds per octave, 0 is off) slides each note of a synth
track in from the track's last one, and the notes of a chord start in tune. With
`glide_from=any` on the track line the slide starts from the last note of any synth
track, and the first note of a chord slides too: `songs/last-warm-room.song`.
A `synth` block has a setting of its own for that, `glide = 60ms`.

## Phrases

`phrase NAME` names the tokens on the lines under it. Any track, and any lane, plays
them by that name among its own.

```song
bpm 110
phrase riff len=0.5
C3 C3 D#3 G3 | R C4 A#3 G3

phrase breathe                 # a phrase for a lane: up and down in four beats
400 3000:2@smooth 400:2@smooth

track lead patch=velvet-fracture-voice
riff riff+5 (riff-12@0.6)x2

automate lead.cutoff
(breathe)x2 breathe*2
```

- For notes: `+5` and `-5` move it by semitones, `*2` makes it twice as long, `@0.6` scales its velocities. A kit takes `*` and `@`; guitar, violin and slice tracks play it as written.
- For lanes: only `*`. It slows breakpoints down; a `{formula}` keeps its speed and runs longer.
- `vel=` and `len=` on its line are its own, else the track's. It may play phrases defined above it, and holds no `>16`.

## Sounds

`patch=NAME` is a finished sound. One of your own is a `synth` block in the song, played with
`synth=NAME`: [own-synth.md](own-synth.md). It has the knobs it names itself, `attack`,
`release` and the track's strip (`gain`, `pan`, the sends), and none of the finished
sounds' own, such as `cutoff`.

### Per-note controls and gestures

On a `synth=` track, put a knob setting in braces **at the end** of a note or
chord. `D3:.25@.95{palm=.9,buzz=.1}` hits hard with the palm down;
`D3:.25@.4{palm=.1,buzz=.8}` is soft but rings. These are the synth block's
own named knobs, **not** shared strip controls like gain or reverb send.

To move several knobs together, define a `gesture` before using it:

```song
bpm 124
synth skin
  palm = .32 0..1
  buzz = .44 0..1
  out = sine(pitch)*exp(-t/(92ms-79ms*palm)) + hiss()*buzz*exp(-t/58ms)

gesture crack
  palm .9 .15:35ms
  buzz+ -.1 .46:45ms 0:60ms

phrase pair
  D3:.25@.95{crack} F3:.25@.4{crack*2@.6}
track hands synth=skin
  (pair)x8
automate hands.buzz
  .2 .5:4@smooth
```

- A row starts with a value. Each `value:duration` reaches the next value
  linearly over that interval and the last value holds through release.
  Use `ms` or `s`, or use percentages of the **held** note after timing and
  gate: `palm .9 .1:20% .5:80%`. Use one clock per row. Each row has at most
  64 points. The player interpolates between control-block endpoints.
- `palm` replaces the track's value; `buzz+` adds to the moving lane. A
  single offset is `D3{buzz+=.1}`. The result stays within knob limits.
- `crack*2@.6` takes twice as long and applies 60% of the change from the
  underlying lane. Both factors are optional (duration .001–1000, strength
  0–1). The note's own `@` still sets its velocity. Combine names and settings
  with commas, at most one setting per knob.
- The gesture follows the hit through swing, repeats, phrase changes and
  overlapping releases. `[D3 A3]{crack}` gives each voice its own movement.
  A monophonic slur changes gesture without restarting the oscillator;
  returning to a still-held key resumes its original clock.

Try [Fingerprints](../songs/fingerprints.song). Keep the shape of an
individual strike in a gesture, the changing pressure across bars in a lane.

## Drums

`track NAME kit=909` is a drum machine of its own: `BD` `SD` `RS` `CP` `CH` `OH`, the
toms `LT` `MT` `HT`, the ride `RD` and its bell `RB`, the crash `CR`, `CX`, a hand
that grabs the crash, and `PH`, the hats' pedal without a stick. Write hits as notes
(`BD SD:0.5`), or as a grid with a row for each drum and a character for each
sixteenth:

```song
bpm 126
track beat kit=909 vel=0.8
BD=x...
SD=....6..2....6...
HH@0.6=x5x5'x5o.'x5x5'x5x5
|
(BD=x... SD=....X... HH=..x.)x2
automate beat.hh_level
1.5
```

- `x` is a hit at the track's `vel=`, `X` an accent at full velocity, `1`–`9` ninths of full, `.` a gap. In an `HH=` row, `o` and `O` are open hats, and the next hit closes them. `'` only groups a long row. `HH@0.6=` scales the row, and `SD@0.2>0.7=xxxx'xxxx'xxxx'xxxx` swells from its first step to its last: a roll. The other way round it fades.
- `|` starts the next bar. A shorter row repeats if it fits a whole number of times, so `BD=x...` is four on the floor. A group or phrase is a bar of its own each time.
- `grid=0.5` on the track (or phrase) makes a step an eighth. `SD:4=x..x..x..x..` spreads a row over 4 beats, for triplets. `RS=5/16+2` is five hits as evenly as they go over 16 steps, two steps later.
- A grid mixes with notes and swings with `swing=`. What would play wrong is an error: a row twice in a bar, 15 steps against 16, a drum hit twice at once.
- A drum you build yourself (`track thud synth=thud`, [how](own-synth.md)) is played with notes, not with a grid. `A1@0.5` is quieter than `A1` there too, unless a line of the synth says `vel` and does something else with it.
- Every `kit=909` track has its own knobs (`automate beat.sd_tune`), strip and stem; without a track's name a drum knob turns them all. `kit=beat` plays the drums of the track `beat` instead. `lt_tune` `mt_tune` `ht_tune` tune the toms in semitones, `cr_tune` and `rd_tune` the crash and the ride (they have a level and a decay too). The levels (`bd_level`, ...) are gains up to 4, `hh_level` up to 16, because a closed hat is short and high: at its default of 0.7 it is about 14 dB softer to the ear than a kick, at 4 about as loud.

`kit=break` is another kit: small, acoustic, dry and close, for breaks. It has `BD`
`SD` `CH` `OH` `PH` `RD` `CR`. A quiet hit is a ghost note, with more wires and less stick,
and no two hits are alike. `br_room` is the air its drums share, `br_dust` the dirt of
an old tape and sampler, and `dr_kit` 0 or 1 switches a kit between the 909 and this
one while it plays.

`kit=909-first` is Patina's first 909, for songs that were mixed on it: its kick, snare, clap and hats stay as they were, and the hats have no pedal. `kit=909-first-kick` is today's 909 with only the kick from there. `dr_909` 0, 1 or 2 switches between `909`, `909-first-kick` and `909-first` while the kit plays.

```song
bpm 165
tail 6
track break kit=break vel=0.9
(BD=X.X.......XX.... SD=....X..2.2..X..2 RD=x.x.x.x.x.x.x.x.)x2
track top kit=909 gain=0.6
>4 RB:0.5 RB:0.5 >8 CR:3 CX        # the bell, a crash, and the hand that stops it
automate break.br_room
0.2 0.8:8
```

`swing=0.6` on any note track plays every second sixteenth late: the first of each
pair gets 60 % of the eighth they share. 0.5 is straight, 0.667 a triplet shuffle,
0.4 to 0.5 early. Notes that start anywhere else stay.

## Sections and bars

`section NAME A..B` names a range of beats. `>NAME` and `>NAME.end` go there, and
`automate KNOB: VALUE during NAME,NAME2 base B` sets a knob for those sections only.

`m17` is the start of bar 17 wherever a beat goes: `>m17`, `section CH1 m17..m33`,
`--range m17..m25`. Any place takes beats on top: `>m17+2`, `>CH1-1` for a pickup.
`meter 7/8` sets the meter, `meter 4/4 from m9` changes it, and it is 4/4 without. A
beat stays a quarter note. In a song with a `meter` line, a `|` off its bar line is
reported.

`round 8 bars` makes a song go round: played live, its first eight bars come again and
again until you stop it, for an hour after the last change, and what rings at the end
rings into the next round. A bounce has them once. Notes behind the round aren't heard
live, and the window shows them pale.

## Lanes

`automate TRACK.KNOB` turns a knob over time. Knobs of the whole song (`reverb_wet`,
`tape_age`, `limit`) go without a track. A synth's knob without one (`automate
cutoff`) plays every synth track that has no `patch=` and no lane of its own for that
knob; `automate lead.cutoff` is one track's. The first token is where the lane starts. `V:D@shape` goes to V over D beats, `R:D` holds, `>16 V` jumps at
beat 16. Shapes: `lin`, `exp` (for frequencies), `log`, `smooth`, `step`.

`set reverb_wet=0.2 lead.cutoff=900` sets knobs that stay put, any number on a line,
under the `track` line they belong to. A lane written after it takes over, also from what
stands on the track line itself (`reverb_send=`).

**The room is on unless the song turns it off.** `reverb_wet` starts at 0.3 and sends
the whole mix into the reverb, dry recordings too. Only a `vocal=` track gets a fifth
of that, because the room swallows words: about one in eight, counted by a speech
recogniser. A `reverb_send=` on the voice, or `reverb_wet` anywhere in the song, and it
is in the room like everything else. A render of a song that never mentions
`reverb_wet` says `room: on`, and what the voice gets. For a dry song write
`set reverb_wet=0`; for reverb on one track only, write that and then `reverb_send=` on
the track ([more](mixer.md#sends-and-the-room)).

A value outside a knob's range is clamped and reported when the song loads:
`warning: line 12: gain 6 clamped to 4`.

### Lanes that follow a formula

`{formula}:D` follows a formula for D beats, `{formula}` alone to the end of the
song. It is read 128 times a beat (`{formula}:D@N`: N times in all), and the next
token starts from its last value.

```song
bpm 120
track pad patch=aurora gain=0.6
[A2 E3 C4]:16
track bass patch=sunbass
(A1:0.5)x32
automate pad.cutoff
800 {2000 + 1500 * lorenz(t / 2)}:8 R:4 600:4@exp
automate bass.filter_env
{2 * logistic(b * 4, seq(b / 4, 2.8, 3.2, 3.5, 3.9))}:16   # 1, 2, 4 values, then chaos
automate bass.pan
{0.7 * kuramoto(t, 2 + 6 * p, 3)}        # one of a swarm, falling into step
```

- **It reads** `t` (seconds), `b` (beats), `s` (beats into it), `p` (0 to 1 through it), `v` (the value it began with).
- **Math**: `+ - * / % ^`, comparisons, `&& || !`, `c ? a : b`, `sin cos exp log sqrt abs floor round min max clamp mix pow smoothstep snap mtof db` and more; `sine tri saw square` with a period of 1.
- **Steps and chance**: `step(x)`, `seq(i, a, b, …)`, `noise(x[,seed])` (smooth), `rand(x[,seed])` (a new 0 to 1 at each whole number).
- **Chaos**: `lorenz(time[,axis,rho,sigma,beta])`, `rossler(time[,axis,a,b,c])`, `logistic(n, r[,x0])` (period doubling from r = 3, chaos past 3.57; step `r`, since a slow sweep lingers on the old cycle), `henon(n[,axis,a,b])`, `kuramoto(time, k[,which,n,spread])` (n coupled oscillators: their mean, how far they agree with `which=-1`, or one of them), `pendulum(time[,axis,damping])` (a double one).
- `automate x: {formula} during CH1` runs it through each section. The tempo and phase lanes take formulas of `b` with a length, not `t`.

Jumps glide through the knob's smoothing and don't click. A send that jumps together
with a note is there at once, so that the effect hears the whole note
([more](mixer.md#sends-and-the-room)). Demo: `songs/generative.song`.

### Phase

`automate TRACK.phase` moves a track's notes off where they are written, in beats: a
note at beat b plays at b + phase(b), negative is ahead. A ramp drifts, a hold locks,
so `0 R:96 -0.5:36 R:96` is one step of a Reich phase piece. The track's lanes stay
where they are. A ramp that falls a beat per beat or faster is refused. Demo:
`songs/tessera.song`.

## Tunings

`A4+13.7c` moves a note by cents, `220hz` is a frequency, and `tuning=` retunes a
track.

```song
bpm 90
tuning dj just root=D4                      # five-limit just intonation on D
tuning slendro cents=240,480,720,960,1200   # or ratios=9/8,5/4,3/2,2, or scl=file.scl
track lute string tuning=dj
D4 F#4 A4 [D4 F#4 A4]:2
track bells modal=bell tuning=slendro gain=0.5
C5 D5 C#5
track drone gain=0.4
110hz:2 [110hz 165hz 220hz]:3
```

- **Built in**: `12tet`, `just`, `harmonic` (partials of the root over 16: the fourth is 21/16, the minor seventh 7/4), `pythagorean`, `meantone`, `werckmeister3`, `edoN` for any N, `bp` (Bohlen-Pierce). `tuning NAME BASE` names one with its own `root=` (the key that keeps its pitch, C4) and `a4=` (440).
- **`root=bass`** roots the scale anew on each chord's lowest note, so every chord is pure in any key, and a held note moves by a comma when the chord under it changes.
- Keys take the scale's steps one by one from the root, so a scale of 12 lands where its note names say, and one of 31 climbs a step a key.
- Pitches are exact to the cent on synth, vox, sampler and instrument tracks. Demo: `songs/just-and-otherwise.song`.

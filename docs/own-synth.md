# Make your own synth

A `synth` block is an instrument you write down in the song: a few lines of `name = sound`, and `out` is what you hear.

```song
synth twang                   # a plucked string
  soft = 3khz                 # a number alone is a knob
  pick = hiss()*exp(-t/2ms) | lowpass(soft)
  out  = delay(pick, 1/pitch, 0.99)
  release = 200ms

track harp synth=twang soft=6khz
  C3 G3:0.5 Eb4:0.5 [C4 G4]:2
automate harp.soft
  800 6000:4
```

A short burst of noise goes round and round in a delay as long as one period of the note: that is a string. **Knobs.** `soft = 3khz` can be set on the track line, moved by a lane (there in plain numbers, hertz and seconds) and by `set harp.soft=900`; `soft = 3khz 200hz..12khz` also says how far it turns. **Settings** of the whole synth: `attack` and `release` (2 ms and 15 ms unless you say, also options of the track), `glide = 60ms` from note to note, `voices = 1` for one note at a time that slurs (8 at once unless you say).

**What a line can read.**

| word | is |
|---|---|
| `pitch`, `note`, `vel` | the note's frequency (with bends, tuning and glide), its key number, its velocity 0..1. If no line says `vel`, soft notes are simply quieter |
| `t`, `s`, `p` | since the note began: seconds, beats, and 0..1 through its written length (played live: one beat) |
| `b`, `beat` | the song's beat, and how long a beat is |
| `idle` | the seconds since the track's last key, whichever note that was, so a new key reaches the notes that still sound: `out = saw(pitch)*(idle < 1s)` falls silent after a second until the next key |
| `gate`, `side` | 1 while the key is down; -1 in the left ear and 1 in the right, so whatever uses it is stereo |

Numbers take units: `9ms 2s 800hz 2khz -6db 7st 10ct`. All the arithmetic and functions of the lanes' [`{expressions}`](songs.md#lanes-that-follow-a-formula) work here (`sin exp min clamp mix smoothstep seq ? :` …; the chaotic systems, `tan`, `atan` and `sinh` only in lanes). `noise(t*5)` wanders smoothly and `rand(1)` is a number a note draws once; each note draws its own.

**Sources.** `sine tri saw square` of a frequency are oscillators: `saw(pitch)`, `square(pitch, 0.2)` with a pulse width. A second word pushes the phase, which is FM: `sine(pitch, 3*sine(pitch*2))`. Of a plain number they are slow shapes, one turn a unit: `sine(b*3)` wobbles three times a beat. `hiss()` is noise, `hiss(side)` another one in each ear. `sum(7, saw(pitch*(1 + 0.004*(i - 4))))` adds copies with `i` = 1 to 7.

`harmonics(pitch, how loud)` stacks sines and asks your formula how loud each one is: `k` is its number, `f` its frequency. `1/k` is a saw, `k % 2 / k` a square, `exp(-((f - 700hz)/200hz)^2)` a bump at 700 Hz, and since the formula can move, so can any filter you can think of. The whole keeps the strength of one sine. A third word scatters where the sines start (0..1).

A fourth word sets **each harmonic’s phase** in radians, in addition to the scatter. For example, `harmonics(pitch, 1/k, 0, k % 2 * tau/4)` starts odd harmonics a quarter turn ahead of even ones. Try `side * f * 0.1ms * tau` for opposite time offsets in the two ears, or move the phase with a knob to change the shape that hits a distortion stage without changing the written partial levels. As with loudness, Patina updates the curve once a block; it crossfades the sine and cosine weights, so a sudden half-turn passes through silence rather than jumping.

**A beat that is in tune.** `strokes(4hz, pitch)` strikes four times a second and tells you how often `pitch` has swung since the last stroke. A stroke only falls where a swing begins, so `sine` of it is a drum in tune, and however close the strokes come they add up instead of cutting each other off. Under 16 a second they keep time; faster ones each wait the same whole number of swings, which makes them an undertone of the key (its octave below, then the fifth under that, ...); as many a second as the pitch has swings, they are the note.

```song
bpm 110
synth roll                    # a drum roll that ends as its own bass note
  n   = strokes(path(p, 3hz, 60hz), pitch)
  out = sine(n + 2*(1 - exp(-n/0.6)))*exp(-n/pitch/150ms) | drive(2)

track low synth=roll
A1:8
```

`synth=undertow` is such a drum, ready to play: hold a key, and its strokes get faster until they are the note. `speed` is how many a second (a lane from 3 to 60 goes all the way), `rush` how long a held key takes to get there by itself (0: it stays at `speed`), `bite` how hard the beater is, `ring` how long a stroke sounds. Demo: `songs/undertow.song`.

`metal(pitch, lock)` is a blow on a big cymbal, some 230 tones that are no key's overtones. `lock` pulls each of them toward the overtone of `pitch` nearest to it. At 0 it is only metal. As it rises, the tones rub against the key slower and slower and fall into step one by one, the bass last, and at 1 they stand: out of the crash comes the note, or the chord if you hold one, for as long as you hold it. Nothing slides on the way. Metal far below the key, at less than about half its pitch, has no overtone to go to: it dies away as `lock` rises, and if `lock` falls again within a note, that part doesn't come back until the next blow. A third word is how hard it is hit (0..1, softer is darker). `synth=anneal` is this and little else: a held key locks by itself within `after=3s`, `lock` starts it further along or does it from a lane (`after=0`), `bright` and `heat` are its treble and its drive. Demo: `songs/anneal.song`.

```song
track crash synth=anneal after=4s reverb_send=0.3
[Bb1 F2 D3 A3]:12
```

`drops(pitch, burst, 2.5s, 2khz)` is what stands above a drum's low tone. With `burst` at 0 its overtones land in one instant, each falling onto its note, and that is a drum. At 1 they are drops of water, each rising onto its note, and it goes on raining for about as long as the third word says: on the note's root, fifth and ninth, in ever smaller and higher drops, up to the fourth word. Turned up later, `burst` brings down strokes that were struck dry and are long over, as far back as the synth's `release` reaches. In a synth with `drops`, a key struck again leaves its last stroke's rain in the air. The built-in `synth=cloudburst` is made with it: `burst=0` is a tuned drum, `burst=1` rain. In a song it is `track drum synth=cloudburst burst=0`. Demo: `songs/cloudburst.song`.

**What sound goes through.** `x | f(a)` is `f(x, a)`, so a chain reads from left to right:

| | |
|---|---|
| `lowpass(x, 800hz, 0.3)` `highpass` `bandpass(x, 800hz, 5)` | 12 dB an octave; resonance 0..1, for the band its narrowness |
| `ladder(x, 800hz, 0.8)` | 24 dB an octave, sings by itself near 1 |
| `drive(x, 3)` `fold(x, 2)` `clip(x, 4)` | distortion, soft, folded and hard |
| `delay(x, 9ms, 0.7)` | up to 250 ms, 60 if it moves; the last word feeds it back, so `1/pitch` is a string |
| `creak(pitch, 0)` | two heavy plates that rub: at 0 they stick and crack, as unevenly as earthquakes, at 1 they slip once a period, all alike, a note; `creak(pitch, 0, 2)` is another place that rubs. As many slips a second at both ends |
| `pan(x, -0.3)` `wide(x, 0.5, 300hz)` `mono(x)` `swap(x)` | the two ears; `wide` leaves what is under 300 Hz in the middle |

**Things that move.** `exp(-t/60ms)` falls away. `env(5ms, 200ms, 0.5, 300ms)` is attack, decay, sustain, release. `path(p, 300hz, 1800hz, 500hz)` goes from point to point by equal ratios, `line(p, 0, 1, 0)` in straight lines. `smooth(x, 5ms)` rounds off jumps.

**Your own functions.** `bump(at) = exp(-((f - at)/200hz)^2)`, and then `harmonics(pitch, bump(700hz) + bump(2khz))`. A line can use what stands above it. It goes on in the next one while a bracket is open or if that one starts with a sign such as `|` or `+`.

Two more to start from:

```
synth tin_moon                # a bell whose overtones don't fit
  out = sum(7, sine(pitch*i^1.3)*exp(-t*i/1.2s)/i) | pan(rand(1) - 0.5)
  release = 2s

synth knock                   # a wood block, higher on higher keys
  ring(at, long) = sine(pitch*at)*exp(-t/long)
  out = ring(1, 70ms) + 0.6*ring(2.7, 30ms) + 0.2*hiss()*exp(-t/2ms)
  release = 150ms
```

**One that is built in: `hush`.** Wind turns into a choir. Nothing is faded in and no filter opens to let the note through: every singer is a row of puffs of air, and only their timing changes, from random to in step. In a song: `track wind synth=hush` and the notes under it.

```song
track wind synth=hush wake=20ms reverb_send=0.3
[D2 A2 F3 D4]:8
automate wind.together
0 R:2 1:4
```

`together` is 0 for wind and 1 for a choir; between them the six singers of a note fall into step one after the other. Without a lane a held key gets there by itself in the time `wake` says (3 s), and when you let go it falls apart into wind again. `mouth` goes from oo to ah. Below about 120 Hz one singer stands alone: six voices that are slightly apart get louder and softer against each other down there, and one stays even. It is made for G1 to C5: higher up it comes close to a plain tone. And it is heavy, about a twelfth of a server's processor core for each note. The block is `patches/hush.patch`, a piece with it `songs/hush.song`.

**One that comes with Patina: `synth=hull`,** a ship's hull that creaks until it sings. Nothing speeds up: the plates slip as many times a second at both ends, as often as the key says. Uneven, nearly all of those slips are too small to hear and a few carry everything; leaned on, they grow alike, and equal slips one after the other are the note. The iron changes with them: loose, every crack makes ten high plates clang, short and in tune with nothing, and the hold thumps; pressed together it rings in five broad, lower places.

```song
track ship synth=hull alone=0s reverb_send=0.2
[A1 E2 A2 C3 E3]:8
automate ship.lean
0 0:4 1:0.01
```

`lean` is 0 for creaking and 1 for singing. Moved in one step, as here, everything the plates have stored lets go at once, and the crack is the beginning of the chord. Without a lane a held key leans in by itself in the time `alone` says. `iron` is how much of the hull rings along; plates and places stand still while the notes move, so every key gets a colour of its own. `light` is how bright it is. It is made for A0 to C5, and heavy at the bottom. A note takes about 5.5 % of a server's processor core. The block is `patches/hull.patch`, a piece with it `songs/hull.song`.

**In the window.** A block saved as `NAME.patch` in `patches` is on the shelf with the other sounds. Choose it, and the keyboard plays it: the page Synth has its knobs, with your names and ranges, and the mod wheel turns the first one, from where you put it to the far end of its range. So put the knob that is the way of the sound first. `Save` writes your block again with only the numbers you turned changed; effects you turned go in front of the block as lines like `reverb_wet 0.3`, and a song that plays `synth=NAME` leaves those out. If a line has a mistake, the window says which, and the sound before it plays on.

Every synth starts equally loud: a few notes of it are measured when the song loads, so how loud it is in the mix belongs to the track (`gain=`). A formula that runs away ends its note or stops at a ceiling, and the song says so when it loads. It also says when a synth is too heavy to be played live.

**How many notes fit.** While a note sounds it takes between 0.3 % (`twang`) and 2.3 % (`kettle`, noise in a delay and a filter, different in each ear) of one processor core. All five synths of `songs/clay.song` with eight notes each, forty at once, take about half of one. For the same chord a plain saw through a filter takes about a fifth of what the panel's synth does, a rich sound about as much as the panel's, and `kettle` half as much again. That was measured on a busy server, so take it as a rough guide.

A block alone in `NAME.patch`, next to the song or in `patches/`, can be played by any song with `synth=NAME`. Oscillators, FM and distortion run at four times the song's rate, so that very little folds back into the sound, and nothing is allocated while it plays. Reverb, echo, ducking and the rest are [the track's](mixer.md), as for every instrument. Demo: `songs/clay.song`.

**One that comes with Patina: `synth=midair`,** a dry pluck that turns into a pad because time stops inside it. Tap a key and it falls like any pluck. Hold the key and it stops in mid-air, about halfway down. Let go, and it falls the rest of its way as if nothing had happened. Inside it a wheel lights up one overtone after another, 25 rounds a second, which is a rough rattle; as time brakes, the rattle becomes single plinks, then slow waves, then an almost still chord, and only octaves and fifths stay. `stop` is the brake: 0 a plain pluck, 0.9 a long ring, 1 endless. A held note whose `stop` has gone down to 0 only comes back with a new key; a dip to about 0.9 just makes the pad quieter. `long` is how long the pluck is, `shine` how bright, and `colour` lets the other overtones stay. It is made for keys up to about C5; above that it gets bright. A held note takes about 4 % of a core. In a song: `track pad synth=midair`. It is [`patches/midair.patch`](../patches/midair.patch), 23 lines to copy and change; demo: `songs/midair.song`.

**And `synth=stormglass`,** a riff that turns into a storm of its own notes, and one key turns the storm back into the riff.

```song
bpm 96
track glass synth=stormglass reverb_send=0.12
>0 E1:31 >0.5 G3:30.5 >1.5 B2:29.5 >2.25 F#3:28.75 >24 C2:7
```

Hold what you play. Each note strikes again every `lap` beats [4], so the riff goes round by itself. With every lap in which no key is struck, the strokes ring longer and tear apart, and after `laps` of them [4] it is a storm. You can still tell the notes in it: only what lies above their lowest overtones has turned to wind. The notes stay and time comes apart: of the rhythm only the lowest strokes are left, about 3 dB of them, so a riff without low notes keeps even less of it. Any new key ends the storm at once, and the riff comes back as its second round: what strikes together with the key is dry and in the middle, and every stroke after it has the first step of the next storm in it, a quarter with `laps` at 4. `storm` [0] up to 1 brings the weather by hand, `tone` [700 Hz] is how bright all of it is. A note takes about 3.5 % of a core. It is [`patches/stormglass.patch`](../patches/stormglass.patch), 40 lines to copy and change; demo: `songs/stormglass.song`.

To get the riff back nearly as it was, let `laps` jump to 32 at that key, not before it; the strokes then have only 0.03 of the storm in them. Or play the whole riff again.

```song
bpm 96
track glass synth=stormglass
>0 E1:31 >0.5 G3:30.5 >1.5 B2:29.5 >24 C2:7
automate glass.laps
4 >24 32
```

A track can hold a pitch only once, so each pitch strikes once a round. A riff that repeats a note needs a second track, and that one needs a key of its own to come back: every track counts from its own last key.

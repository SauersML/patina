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

**What sound goes through.** `x | f(a)` is `f(x, a)`, so a chain reads from left to right:

| | |
|---|---|
| `lowpass(x, 800hz, 0.3)` `highpass` `bandpass(x, 800hz, 5)` | 12 dB an octave; resonance 0..1, for the band its narrowness |
| `ladder(x, 800hz, 0.8)` | 24 dB an octave, sings by itself near 1 |
| `drive(x, 3)` `fold(x, 2)` `clip(x, 4)` | distortion, soft, folded and hard |
| `delay(x, 9ms, 0.7)` | up to 250 ms, 60 if it moves; the last word feeds it back, so `1/pitch` is a string |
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

Every synth starts equally loud: a few notes of it are measured when the song loads, so how loud it is in the mix belongs to the track (`gain=`). A formula that runs away ends its note or stops at a ceiling, and the song says so when it loads. It also says when a synth is too heavy to be played live.

**How many notes fit.** While a note sounds it takes between 0.3 % (`twang`) and 2.3 % (`kettle`, noise in a delay and a filter, different in each ear) of one processor core. All five synths of `songs/clay.song` with eight notes each, forty at once, take about half of one. For the same chord a plain saw through a filter takes about a fifth of what the panel's synth does, a rich sound about as much as the panel's, and `kettle` half as much again. That was measured on a busy server, so take it as a rough guide.

A block alone in `NAME.patch`, next to the song or in `patches/`, can be played by any song with `synth=NAME`. Oscillators, FM and distortion run at four times the song's rate, so that very little folds back into the sound, and nothing is allocated while it plays. Reverb, echo, ducking and the rest are [the track's](mixer.md), as for every instrument. Demo: `songs/clay.song`.

**One that is built in: `synth=stormglass`.** A riff turns into a storm of its own notes, and one key turns the storm back into the riff.

```song
bpm 96
track glass synth=stormglass reverb_send=0.12
>0 E1:31 >0.5 G3:30.5 >1.5 B2:29.5 >2.25 F#3:28.75 >24 C2:7
```

Hold what you play. Each note strikes again every `lap` beats [4], so the riff goes round by itself. With every lap in which no key is struck, the strokes ring longer and tear apart, and after `laps` of them [4] only weather is left: low notes roll, the others blow, and the wind whistles the notes you hold. Any new key brings the riff back at once, dry and in the middle. `storm` [0] up to 1 brings the weather by hand, `tone` [700 Hz] is how bright all of it is. A note takes about 3 % of a processor core. Demo: `songs/stormglass.song`.

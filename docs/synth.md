# The synth voice

Three oscillators, sub and noise go through a ladder filter with its own envelope
into an amplifier with another, as on a Minimoog. What the circuits are modelled
on is in [How it works inside](inside.md).

## Patches

The strip at the top of the window holds the factory sounds: **Init · Ember ·
Tidewater · Glasswing · Sea of Dials · Aurora · Vellum · Choir · Thunder · Lantern ·
Tears · Fathom · Warehouse**. A click turns every knob at once, under held notes
too, and nothing is left of the sound before it. All are level-matched to
−20 LUFS, and each has its own range of the keyboard. Init is one dry sawtooth
with every effect out; it is also what each knob resets to.

`SAVE` writes every knob to `patches/user-N.patch` (a Mac app opened from the
Finder: to `patches` in a `Patina` folder in your Music folder). A patch is plain
text, a knob and its value on each line, with the names that songs use. In a song,
`track bass patch=sunbass` plays `patches/sunbass.patch`.

Every knob below can stand in a patch, be set for a track (`set bass.cutoff=900`)
or move in a lane (`automate bass.cutoff`).

## Accents

`vel_env` (0–4, 0 is out) lets velocity shape the filter envelope, as the accent of
an acid line does. At 2, a note at full velocity decays twice as long as one at 0.5
and opens 1.26 times as far. `vel_filter` only shifts the cutoff.

```song
bpm 132
track acid patch=acidline len=0.25 vel=0.5
(A1@1 A1 A2 A1 C2@1 A1 G1 A2@1)x8
set acid.vel_env=2
```

## An LFO in beats

`lfo_per_beat` (cycles a beat, 0–16, 0 is out) takes the LFO's speed from the tempo
instead of `lfo_rate`. With `lfo_filter` or `lfo_pwm` that is a wobble you can play
on the keys.

```song
bpm 140
track wub patch=init
F1:4 G#1:2 C2:2
set wub.cutoff=250 wub.resonance=1.5 wub.lfo_filter=2
automate wub.lfo_per_beat
2 >4 3 >6 4
```

- It starts at its low end with every note struck while no other key is down (a chord still fading jumps there too). A slurred note leaves it running.
- So with `lfo_pitch` such a note starts that many cents flat, and with the mod wheel up, whose vibrato rides on the same LFO, up to 75 more.
- The tempo is the song's or the host's; with neither, 120.

## A wavetable

`wt yawn` puts a row of 33 single cycles in the place of oscillator 1's own wave,
and `wt_pos` (0–1) is the place in that row, which a lane moves without steps.
Detune, glide, sync, FM and the sub work on it as on a saw.

```song
bpm 112
track bass
E1:1.5 E1:0.5 G1:0.5 E1:0.5 B1:1 | C2:1.5 C2:0.5 B1:0.5 G1:0.5 A1:1
set bass.wt=yawn bass.mono=1 bass.cutoff=6000
automate bass.wt_pos
0.05 (0.85:0.5@smooth 0.05:1@smooth 0.6:0.25 0.05:0.25 0.9:1@smooth 0.05:1@smooth)x2
```

- `yawn`, the only table so far, is hollow and shut at 0 and wide open at 1. It is made from a formula, in `src/wavetable.rs`.
- A table goes by its name: in a patch, with `set`, or over OSC (`/patina/param/wt yawn`). `wt none` takes it out.
- Above C5 an open place gets quieter, because part of its sound lies too high to be played. What doesn't fit is left out, so the table itself makes no false tones.
- A table takes about 5 MB once for the whole program, not for each note or track.

## Kick-bass, walls and risers

```
track kick patch=hardkick          # dives 4 octaves onto each note, driven, filtered
(F1 F1 G#1 F1 | C2 C2 G#1 D#1)     # ... and the tail is the bassline

automate wall.supersaw_detune      # open a supersaw wall
0.2 0.55:32@smooth
automate riser.noise_cutoff        # sweep a track's own noise
300 9000:16@exp
```

- **Pitch envelope**: `pitch_env` (semitones above the note where it starts, −48 to 96, 0 is off), `pitch_env_time` (seconds to land, 0.001–4), `pitch_env_curve` (−1 to 1: 0 is straight in octaves, positive drops fast and settles long). A slurred note glides without diving again. `key_sync 1` starts the oscillators at one phase on every note, so every hit clicks the same.
- **Drive**: `shaper` (0–48 dB, 0 is out) into `shaper_mode` 0 tanh, 1 hard clip, 2 sine wavefolder, all antialiased, ahead of the filter.
- **Supersaw**: `supersaw` (0–1) crossfades oscillator 1 into seven saws on its pitch, `supersaw_detune` spreads them, `supersaw_mix` brings up the six at the sides at constant loudness. `osc1_level` is oscillator 1's level.
- **Noise of its own**: `noise_osc` (0–1) is white noise for each voice through its own filter: `noise_cutoff` (Hz), `noise_res`, `noise_mode` (0 low-pass, 1 band-pass, 2 high-pass). `noise` is one source that all voices share.
- **Patches**: `hardkick`, `rawkick` (a wavefolded screech), `kick808`, `superwall`, `riser`. Demo: `songs/kick-bass.song`.

## Width

`spread` fans successive notes across the field, as an Oberheim does, so chords
spread and a held note never moves. `spread_mode 1` sets the places from the middle
out: a chord struck low to high spreads from its bass, its upper notes widest, the
same way every time. `spread_card` starts a part further out.

## The compressor of the whole mix

Modelled on the SSL 4000 G's, ahead of the tape: `comp_in 1` puts it in, then
`comp_threshold`, and the same knobs as [on a track](mixer.md#compressor).

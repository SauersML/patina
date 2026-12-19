# The synth voice

Three oscillators, sub and noise go through a ladder filter with its own envelope
into an amplifier with another, as on a Minimoog. What the circuits are modelled
on is in [How it works inside](inside.md).

## Patches

A click on the patch's name at the top opens the factory sounds: **Init · Ember ·
Tidewater · Glasswing · Sea of Dials · Aurora · Vellum · Choir · Thunder · Lantern ·
Tears · Fathom · Warehouse · Bocuma · Kaini**, four drum kits, **909 Kit · Hard 909
Kit · Break Kit · Dusty Break Kit** ([their keys](playing.md#drums-on-the-keys)), and
**Growler**, which has [a macro](#macros). A click turns every knob at once, under held
notes too, and nothing is left of the sound before it. Init to Warehouse were set to the
same loudness, −20 LUFS, each in its own range of the keyboard. Patina comes on in Ember.
Init is one dry sawtooth with every effect out, the place to begin a sound of your own:
without a song a double-click takes a knob back to it, and a program that plays Patina
over [`--osc`](playing.md#osc) finds it.

The Audio Unit gives its host the same list, as presets. The CLAP and VST3 have no list
of sounds yet.

`patina --sounds DIR` writes every sound as a preset of the Audio Unit into a new or an
empty folder, and `patina.json` with all sounds and knobs, for a program that sets them
without the window ([`src/sounds.rs`](../src/sounds.rs) says how to read it). The Audio
Unit carries the `patina.json` of its own build in `Contents/Resources`.

`Save` writes every knob to `patches/user-N.patch` (a Mac app opened from the
Finder: to `patches` in a `Patina` folder in your Music folder). A patch is plain
text, a knob and its value on each line, with the names that songs use. In a song,
`track bass patch=sunbass` plays `sunbass.patch` from `patches` next to the song or
from right beside it, else from `patches` where you started Patina, else the one
built in ([all the names](patches.md#more-names)). On a Mac a name that is in none of
these is looked for in the Music folder too, so a song from a terminal finds what you
saved in the app.

Behind them begins a library: eleven patches so far, in families (basses, a lead, a
pluck, a bell, a pad, strings, keys, brass, a drum). Each says what it is for and
which keys it was made for, and has a short phrase that shows it, at −24 LUFS.
[All of them, with pictures](patches.md). From a terminal:

```
patina patches                          # by family, and all the other names
patina patches bass mono                # those that match both words
patina patches tin-bell                 # one of them: what it's for, its phrase
patina patches tin-bell --render b.wav  # hear the phrase
patina patches tin-bell --song          # the phrase as a song, to go on from
```

A patch introduces itself in its opening comment (`# for:`, `# tags:`, `# keys:`,
`# wheel:`, `# play:`). With those lines, yours reads the same way.

Behind them is a library: a few dozen patches in families (basses, leads, plucks, bells, pads, strings, keys, brass, drums, risers, textures).
Each says what it is for and which keys it was made for, and has a short phrase that
shows it, at −24 LUFS. [All of them, with pictures](patches.md). From a terminal:

```
patina patches                          # by family
patina patches bass mono                # those that match both words
patina patches tin-bell                 # one of them: what it's for, its phrase
patina patches tin-bell --render b.wav  # hear the phrase
patina patches tin-bell --song          # the phrase as a song, to go on from
```

A patch introduces itself in its opening comment (`# for:`, `# tags:`, `# keys:`,
`# wheel:`, `# play:`). With those lines, yours reads the same way.

Every knob below can stand in a patch, be set for a track (`set bass.cutoff=900`)
or move in a lane (`automate bass.cutoff`).

## The high-pass

`hpf` (16–8000 Hz) takes the lows out of every note, after the ladder filter. It is
steep, 24 dB an octave: it takes 12 dB at its own number, 4 dB an octave above that
and still 3 dB at 2.3 times it. So a number from another synth's recipe can leave a
chord thin. For a gentle cut set it to a third of the lowest note's frequency, which
takes 2 dB from that note, or use the track's [`eq_low`](mixer.md). 16 is the lowest,
and on the digital circuit (`circuit 2`) it is off there.

## Macros

A macro is a knob that a patch makes for itself, and it moves many at once. A line in
the patch gives it a name, says where it starts, and from where to where it takes each
knob:

```
macro growl=0.3 cutoff=160..3600 shaper=0..18 osc2_pitch=0..19
macro room reverb_wet=0..0.35
```

On the keys, MIDI controllers 44 to 51 turn a patch's macros. In Logic they stand at
the end of the parameter list, by their names. In a song they have lanes like any knob:

```song
bpm 140
track bass patch=growler
(C2:3 C2:1 G1:2 D#2:2)x4
automate bass.growl
0 1:16@smooth 0.2:16
```

- **Ranges** may run downwards. A curve may follow (`cutoff=200..6000@smooth`), one of a lane's; without it the knob travels as it does under the hand.
- **The knobs stay yours**: turn the cutoff while `growl` is up, and `growl` moves it on from there. With a lane on the same knob, the lane says where it stands: at 1000, with the macro an octave up from its start, you hear 2000.
- **The mod wheel**: with the word `wheel` behind the name (`macro growl=0.3 wheel ...`) it takes the macro from where it is turned to its end, in place of the vibrato. In a song `automate mod_wheel` does that on every track whose macro asks for it.
- **How many**: eight macros in a patch, on 24 knobs together, and each knob on one macro only. They move what turns smoothly: the voice, gain, pan, the reverb, echo, spring and chorus sends, and the effects all sounds share, except the compressor.
- **In a song** a line of its own makes one for any track, and that one can move the track's strip too: `macro bass.growl cutoff=200..3000 dist=0..0.4`. Without a track's name it moves what all tracks share (`macro room reverb_wet=0..0.5`), and the voice of every synth track that has no `patch=` and no line of its own for that knob.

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

## Detune

`detune` (0–30 cents) tunes oscillator 2 up and oscillator 3 down; `unison_detune`
(0–40 cents) is the width of a whole `unison` stack. Two partials `c` cents apart
beat frequency × c × 0.00058 times a second, and 8 to 20 a second is heard as
flutter. So a sound meant for high notes wants fewer cents: a stack 16 cents wide
beats 2.4 times a second at C4 but 9.7 times at C6, and one of 8 cents 4.8 times
there. Overtones beat faster in proportion, so fewer cents can slow those into the
flutter: check by ear.

## Width

`spread` fans successive notes across the field, as an Oberheim does, so chords
spread and a held note never moves. `spread_mode 1` sets the places from the middle
out: a chord struck low to high spreads from its bass, its upper notes widest, the
same way every time. `spread_card` starts a part further out.

## The compressor of the whole mix

Modelled on the SSL 4000 G's, ahead of the tape: `comp_in 1` puts it in, then
`comp_threshold`, and the same knobs as [on a track](mixer.md#compressor).

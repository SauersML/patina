# The mixer

Every track has a strip of its own. Each option below goes on the track line
(`bass gain=0.8`) or in a lane that moves it (`automate bass.gain`); 0 means out,
unless it says otherwise. This is also the order the sound passes through them.

| | |
|---|---|
| **Worn tape** | `wow=` `flutter=` `age=` `hiss=` (0–1) |
| **EQ** | `eq_low=` `eq_mid=` `eq_high=` (dB): a low shelf at `eq_low_freq=` (100 Hz), a peak at `eq_mid_freq=` (1 kHz, `eq_mid_q=` 0.7), a high shelf at `eq_high_freq=` (8 kHz) |
| **Drive** | `dist=` (0–1), its kind `dist_mode=`, its share `dist_mix=` |
| **Three bands** | `ott=` (0–1) |
| **Filter** | `flt_cutoff=` (Hz) puts it in |
| **Fader** | `gain=` (0–4: 1 is as it is, 2 is +6 dB, 4 is +12), times `duck=` and `shape=` |
| **Compressor** | `comp=` (threshold, dBFS) |
| **De-esser** | `deess=` (0–9 dB) |
| **Stereo** | `stereo=` (0–2, 1 is as it is), `stereo_from=` (Hz), `mono_below=` (Hz) |
| **Pan** | `pan=` (−1 to 1) |
| **Sends** | `reverb_send=` `spring_send=` `chorus_send=` `echo_send=` (0–1) |

EQ, drive and compressor hear the whole track, a chord and not each of its notes.

## Worn tape

The cheap cassette that this one part was recorded on, while the rest of the song
stays steady.

```song
bpm 84
track keys patch=feltkeys wow=0.4 flutter=0.3 age=0.4 hiss=0.2
R:1 [A3 C4 E4]:3 [F3 A3 C4]:4
track drums kit=909 gain=0.7
(BD=x... SD=....x...)x4
```

- `wow` is a slow, irregular drift of the pitch (15 cents rms at 1) with a small slip every ten seconds or so, `flutter` a fast shiver. `age` takes the treble first (8 kHz is down 6 dB at 0.4, 15 dB at 1) and drops out now and then. `hiss` comes and goes with the part.
- Every track has a machine of its own, and no two drift alike. A bus puts several on one: `bus old tracks=pad,piano wow=0.4 reverb_send=0.3` (give the bus the sends; a track's own leave before its bus's tape). It is also the way to have the tape after a track's EQ and drive.
- The part stays on the beat, because its notes go out early by as much as the tape is late (27 ms at most). Only a note on the song's very first beat comes late; a short rest at the start avoids that. What listens to the track ahead of its tape hears it early (`duck_from=`, `excite=`), and what modulates it (`fm_from=` and the others) arrives late.
- Under your own hands (`--keys`) the track has no wow and no flutter, so that it answers at once; a tape on its bus stays.
- `tape_wow`, `tape_age` and the other `tape_` knobs are the machine of the whole mix.
  `tape_azimuth=30` there is a head that stands askew: the right channel plays 30 µs late (−100 to 100) and nothing else changes. Above a few kHz that alone makes the mix wide.

## Drive

A driven chord brings notes that nobody played. Octaves stay clear, fifths nearly,
low ones less. If a chord turns to mud, try its third on a track of its own, or
`drive()` [inside your own synth](own-synth.md), which hears each note alone.

`dist_mode=` is 0 tanh, 1 hard clip, 2 foldback, 3 bitcrush (16 down to 2 bits),
4 a lower sample rate (down 7 octaves) or 5 a one-sided tanh. 3 and 4 keep the
level. The others are antialiased, drive by up to 36 dB and give half of it back,
so they thicken more than they get louder: a supersaw chord at −9 dBFS with
`dist=0.5` loses 2.3 dB of peak and gains 4.4 dB of RMS.

One-sided drive puts a bass under two notes that nobody plays, at the distance
between them in Hz. Here G3 stays, E4 steps down to D4, and the bass goes from C3
to G2:

```song
bpm 60
synth two
  out = sine(pitch)
  attack = 30ms
  release = 100ms

track two synth=two dist=0.5 dist_mode=5
[G3 E4]:3 [G3 D4]:3
```

With `dist_mode=0` the C3 is gone. Under the fifth a quieter G2 stays even then,
a little sharp: twice G3 less D4 is 98.3 Hz, and every drive makes that one.

## Three bands

`ott=`, what producers call OTT, makes a sound dense and bright. It splits the
track at 240 Hz and 1.9 kHz and pulls lows, mids and highs towards one level: what
is loud comes down, what is soft comes up, by 12 dB at most. At 0.5 the distance
between loud and soft is halved.

```song
bpm 140
track chord patch=superwall ott=0.5 gain=0.4
[F3 G#3 C4]:4 [C#3 F3 G#3]:4
```

- A soft track gets much louder, so set `gain=` once `ott=` is in. Hiss over about −70 dBFS comes up too.
- The start of a sound is through before its band has come down, so drums get sharper: at 0.5 the peaks of kicks, snares and toms rise by 2 to 3 dB, those of hats by about 6. A saw starts at most 3 dB over the level it settles at, but up to 10 dB over it, for up to 20 ms, when it follows a note 20 dB softer.

## Filter

`flt_mode=` is 0 low-pass, 1 band-pass, 2 high-pass, or 3, 4, 5 for the same at
half the slope. `flt_q=` (0.5–20; 0.707 is flat) rings at the cutoff, `flt_drive=`
(0–1) saturates what goes in, `flt_mix=` blends (0 is out). A patch's `cutoff`
filters each note; this one filters the whole track after its drive, drums and
recordings too (`automate drums.flt_cutoff`).

## Compressor

4:1, 0.1 ms attack, automatic release and make-up, until you say otherwise:
`comp_ratio=` (1–20, N:1), `comp_makeup=` (dB), `comp_mix=`, `comp_sc_hpf=` (Hz), and
two switches that take a position, not a time: `comp_attack=` 0 to 5 is 0.1, 0.3, 1,
3, 10, 30 ms, `comp_release=` 0 to 3 is 0.1, 0.3, 0.6, 1.2 s, and 4 is automatic. So
`comp_attack=0.01` is the fastest, not 10 ms. In a lane
without a track's name they turn the compressor of the whole mix. Before dd3d1c8
`comp_ratio` was a switch: in older songs and patches write 2 for 0, 4 for 1 and
10 for 2 or more.

## De-esser

`deess=` turns an s down by about that many dB and leaves the vowels as they are.
What counts is where a sound has its power, not how loud it is: an s has most of it
over 3.5 kHz, a vowel next to nothing. So one setting does for a whole take, soft or
loud.

```song
bpm 96
track voice vox deess=5 echo_send=0.2
A3:2=S-IY1 C4:2=S-OW1 D4:4=S-AA1
```

Other sharp sounds come down too: a t, a k, a ch, a loud breath. The echo and the
reverb get the voice as it leaves here.

## Stereo

Under 1, `stereo=` narrows the track, down to mono at 0. Over 1 it widens it, a
mono source too: at 2 the two speakers are uncorrelated and equally loud, and
their sum is still exactly what it was. `stereo_from=` keeps that to the top: below
it the track stays as wide as it was. `mono_below=` keeps everything under a
frequency in the middle (the difference between the speakers falls off there by
12 dB an octave), again with the sum unchanged.

```song
bpm 120
track bass patch=sunbass stereo=1.5 mono_below=150   # wide, but not its lowest octaves
(A1:0.5 A1:0.5 A2:0.5 G1:0.5)x4
track pad patch=aurora stereo=1.6 stereo_from=2000   # only its top opens
[A2 E3 C4]:8
```

The width comes a little late: half of it is there about 10 ms after a sharp start,
nearly all after 25. A pad doesn't mind, but a hat gets wide behind its attack.

## Ducking

`duck=` (0.5 is −6 dB, 1 is silence) dips the strip on every kick, or on what
`duck_from=` names:

- `duck_from=lead`, the notes of a track; `duck_from=beat.BD`, one drum or one note of it
- `duck_from=beat.BD,beat.SD@0.6`, several, each with its share of `duck=`: here the snare dips 0.6 as far, however hard either is struck. The deeper dip counts
- `duck_from=loop.onset`, the sound of a track or a bus (also at `gain=0`): each time it jumps by 6 dB, over −50 dBFS and at most every 40 ms
- `duck_from=vox.level`, how loud a track or a bus is: the strip stays down for as long as it sounds, a held note too. All the way from `duck_level=` (dBFS) up, not at all 24 dB below
- `duck_from=kick:..200`, `vox.level:800..5000@0.6`, any of these on one band of the strip (Hz, 20 to 20000, open at either end)
- `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end`, beats, sections, and `A..B/step` ranges up to B. Such a strip skips the kick unless `duck_from=` asks for it

`duck_attack=` `duck_hold=` `duck_release=` (seconds) shape the dip. Without an
attack the strip snaps down, and behind a level it takes 5 ms.

```song
bpm 126
track beat kit=909
(BD=x... SD=....x... HH=..x.)x8
track pad patch=aurora duck=0.8 duck_from=beat.BD,beat.SD@0.6 duck_release=0.2
[A2 E3 C4]:16
```

To make room for a voice, take the pad down where the voice is, by about 5 dB, and
only while it sings:

```song
bpm 96
track choir vox
A3:2=L-AA1 C4:2=L-OW1 A3:4=L-AA1
track pad patch=aurora duck=0.6 duck_from=choir.level:800..5000 duck_hold=0.1 duck_release=0.15
[A2 E3 C4]:10
```

- `duck_level=` is −33 if you don't say. With it, each of 40 recorded singers got most of the dip while they sang. For a voice you know, about 14 dB under its loud places is better.
- That level is rms, before the track's own strip and fader. So a `gain=0` guide holds the others down, and riding the voice's `gain` changes nothing here. Don't read it off the track's stem, which has the strip, the fader and the volume in it (`volume` at its 0.5 alone takes 6 dB). A bus is heard after its tracks' faders.
- A track on a worn tape (`wow=`) is heard before the tape: the dip comes up to 27 ms before the sound.
- A band has gentle slopes, 6 dB an octave: 800 to 5000 goes down by some 10 dB at most. The sides go half as far as the middle, or all the way in a band open at the bottom. In each band the deepest key counts. `bus mix` ducks as a whole.

## Shape

`shape=` turns the volume in time with the song: a curve (`pump` `saw` `ramp`
`sine` `square` `tri`, a beat long) or a gate, `shape=x.x.xx.x` with a sixteenth to
each step (`x` open, `.` shut, `0`–`9` ninths). `shape_beats=` is the length of a
cycle, `shape_depth=` how deep it goes, `shape_smooth=` the seconds an edge takes.

## Sends and the room

A send adds some of a track, after its fader, to an effect that all tracks share.
**The reverb has a second way in:** `reverb_wet` sends the whole mix into it, and it is
0.3 in a song that doesn't mention it. It sets how much goes in, not how loud the room
comes back: at 1 the room can be louder than the sound itself. To choose the room
track by track, turn it off:

```song
bpm 90
set reverb_wet=0                         # no room for the whole mix
track drums kit=909
(BD=x... SD=....x...)x4
track pad patch=aurora reverb_send=0.4   # only for the pad
[D3 A3 F4]:8
```

A lane can throw one note into an effect (`automate lead.spring_send`, then
`0 >8 0.8 >9 0`). A send that opens on the beat of a note takes in all of that
note, on a bus too. One that opens under a held note glides in, most of the way
within 60 ms, so that it doesn't click. On a guitar or a violin, and on a bus with
one of them, it jumps.

## Buses

`bus NAME tracks=a,b,c` mixes tracks, after their faders and pans, into a strip of
its own, which takes everything a track's strip takes, and the
[glitch lanes](effects.md#glitch).

```song
bpm 124
track kick kit=909
(BD:1)x16
track pad patch=dreampad vel=0.6 reverb_send=0.3
[D3 A3 F4]:16
track bass patch=deepsine
D1:8 A1:8
bus music tracks=pad,bass duck=0.7 duck_from=kick.BD duck_release=0.07
bus mix eq_low=-2 eq_high=1.5 shape=xx.x.xx.x.xx.x.x. shape_depth=0
automate mix.shape_depth           # gate the whole mix for the last bar
0 >12 1 >16 0
automate music.stutter             # roll the group into it
0 >11 16 >12 0
```

- The members' own sends still reach the rooms around the bus, so a gated bus leaves its reverb ringing.
- A track sits on one bus at most. A bus takes tracks, not other buses, and plays no notes. Its stem is the group through it, and a member's stem goes through its bus.
- `bus mix` is the whole mix, after every effect and just ahead of the limiter. It takes `gain=`, the duck, the EQ and the shape. `automate mix.stutter` is the same as `automate stutter`.
- Demo: `songs/buses.song`.

## Cross-modulation

One track's sound can drive another. The option goes on the track that is driven
and names its source: any track, itself included. Every depth is a lane.

```song
bpm 100
track mod patch=deepsine gain=0                  # heard only through lead
A3:8
track lead patch=init fm_from=mod fm=3 ringmod_from=mod ringmod=0.2
A2:4 E3:4
track loop patch=init gain=0.5 feed_from=loop feed=1.2 feed_time=0.0023 feed_tone=3000
A2:1 R:7
```

- **`fm_from=SRC fm=`**, linear FM: the oscillators run at f0·(1 + fm·m), m being the source's signal (1 is 0 dBFS). A sine of level A at f_m puts sidebands at f0 ± k·f_m with amplitudes J_k(fm·A·f0/f_m). The frequency stops at 0 Hz.
- **`filter_fm_from=SRC filter_fm=`** moves the cutoff by that many octaves (−8 to 8) per unit of m.
- **`ringmod_from=SRC ringmod=`**, the track times (1 − d + d·m): 1 is a ring modulator, 0.5 is AM.
- **`feed_from=SRC feed=`** brings the source into this strip ahead of its glitch, EQ and drive, through a delay (`feed_time=`, 0–2 s), a low-pass (`feed_tone=`, Hz, 20000 is open), the gain `feed=` (0–2) and a limiter at `feed_limit=` (dBFS, −6). The limiter saturates, as the amplifier of a real feedback loop does, so a loop with a gain over 1 settles into a steady tone just under the ceiling and never passes it. A panic ([CC 120](playing.md#midi)) shuts every feed until one of the routed tracks plays again. Tune a loop to a note's period and only that note's harmonics ring (it runs a sample or two longer than its `feed_time`).

FM and filter FM need a synth, vox or sampler track; the other two work on every
track. The source is heard after its inserts and before its fader, so `gain=0`
mutes a modulator that you only want to hear through another track. A track
without notes can take a feed, as a bus for effects. Sources are read one sample
late, so the order of the tracks doesn't matter, and stems keep every route. FM
runs at 4x oversampling and the ring modulator at 2x. Demo: `songs/cross-mod.song`.

## Master

`automate limit` sets the threshold of a look-ahead limiter (dBFS): the mix comes
up by as much and is held under `limit_ceiling` (−1 dBFS), let go over
`limit_release` seconds. The ceiling holds for the wave between the samples too (the
true peak, read at four times the rate; a finer reading can find a little more).
`automate clip` (dB) drives a soft clipper into the same ceiling first. A song that
uses either runs this stage from its first beat, in place of the engine's soft limit.
`limit_holds samples`, on a line of its own, holds the samples only, 12 of them
sooner. That is the limiter patina had until 16 December 2026, and a song finished
with it keeps its sound that way. How much it takes off depends on how hot the raw
mix is, about raw peak − threshold − ceiling (a render prints it:
`Normalized: peak 0.447` is −7 dBFS). On a dense loop with that peak and a crest of
15.6 dB, `limit -12` leaves 11.9 dB of crest, `-16` 9.6, `-20` 8.3. For a loudness
in LUFS, use [`--lufs`](rendering.md#bounces).

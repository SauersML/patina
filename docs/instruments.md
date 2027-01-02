# Instruments

All of them are models: patina holds no samples. Each plays on a track of its own,
with its own [strip](mixer.md). Is the one you want missing? [Make it](own-synth.md).

## Piano

`track NAME piano` is a physically modelled grand, no samples (`src/piano/`); `piano=felt` is a small, close-miked piano with the practice felt down, and `piano=brief` is the grand as it was before its decay was fitted: held notes die away sooner. It takes ordinary note tokens:

```
track pno piano vel=0.4 reverb_send=0.3
A5:3@0.4 E6:2@0.3 [D3 A3 F#4]:4@0.35        # drops
>12 D2:0.5 A2:0.5 D3:0.5 F#3:0.5            # the left hand: another pass over the same track
automate pno.pno_pedal
(0 R:0.22 1 R:3.78)x8                       # a legato foot: up as the harmony changes, down again
track low piano=felt pno_tone=0.4 pno_noise=1.5
```

- **Strings**: one to three stiff strings a key (inharmonicity B measured from recorded notes), each swinging across and along the board, tied together by the bridge. The coupled equations are solved partial by partial, so the double decay, the beats and their unevenness come out rather than being drawn in: strings together drain into the soundboard fast, strings against each other sing on. After the hammer leaves, a note is only decaying modes, dropped as they fall below hearing.
- **Hammer**: a felt mass on a nonlinear, lossy spring, solved against the moving string at 192 kHz. Harder blows are shorter and brighter, and a re-struck string is hit where it is. `@0.1` to `@1` is about 35 dB in the middle of the keyboard (more in the top octaves).
- **Soundboard**: about two thousand generated modes. The same set gives the bridge admittance that sets each partial's decay and the stereo response you hear. Low strings add longitudinal "phantom" partials.
- **Pedal**: `pno_pedal` 0 to 1 moves at a foot's speed; around 0.5 the dampers only brush the strings. Lifted strings answer whatever the bridge does, so the pedal blooms. The top keys have no dampers. Put both hands on one track, as above: they then share a soundboard, a foot and the sympathetic strings.
- **Knobs** (track options and lanes; default in brackets): `pno_tone` felt soft to hard [0.5], `pno_lid` dark to bright, 8 dB either way above 2.5 kHz [0.5], `pno_detune` unison mistuning [1; 3 is an old piano, 8 a saloon], `pno_corda` una corda [0], `pno_res` sympathetic strings [1], `pno_noise` knock, keys, dampers and pedal [1], `pno_width` [1], `pno_mic` inside the lid 0 to out in the room 1 [0.35], `pno_decay` every ringing time [1], `pno_stretch` octave stretch, derived from the strings' own inharmonicity [1; 0 is plain equal temperament]. Tone and una corda act on the next blow, detune, decay and stretch when a key is next struck. `tuning=` and cents (`A4+13.7c`) work as on any track, and the unplayed strings are tuned to the same scale.
- What is measured and what is not: levels, decays, spectra and knock were fitted against the grand in the University of Iowa's Musical Instrument Samples (`examples/piano_notes.rs` writes single notes for such comparisons); lengths, tensions and felt constants are plausible values, not one maker's drawing. `src/piano/scale.rs` and `board.rs` say which is which, and [piano-model.md](piano-model.md) how far each key's decay is from the recorded one.
- Demo: `songs/first-rain.song`.

## Acoustic guitar

`track NAME guitar` (a steel-string dreadnought) or `guitar=nylon` (a classical) is a
physical model (`src/guitar/`; what it is built on is in
[guitar-model.md](guitar-model.md)): six strings on one bridge, driving a body fitted
to published measurements of a Martin D-28, so open strings ring in sympathy. Frets
are real obstacles, so hard playing or a low `gtr_action` buzzes. Fretted notes play
a few cents sharp and hard plucks start sharp, as on the instrument.

```
track strum guitar=steel vel=0.7
C:4=d.du.udu G:4=d.du.udu Am:4=d.dx.udu F:4=d.du.udu   # strums, eighth-note slots
track pick guitar=steel gtr_finger=1
C:4=b3a2b3a2 G:4=b3a2b3a2                              # Travis picking on held shapes
track lead guitar=nylon gtr_finger=1
3/5:0.5h7:0.5 2/5:1 3/7:0.5p5:0.5 3/4:1s9:1 2/10:2v 3/9:1b1:1 3/12*:1 [E2 B3 E4]:4
```

- **Chords**: a name (`C Am G7 F#m7 Bb Cadd9 Dsus4 Em/B Cmaj7 Bm7b5 E_5`), a shape from low to high (`x32010`, `8.10.10.9.8.8`), or `Am^5` (a voicing at or above fret 5). A chord holds for its `:beats` and plays a pattern, a character for each `grid=` slot (0.5 beat): `d` `u` strum down and up, `D` `U` accented, `x` chuck, `.` nothing, `1`–`6` pluck a string, `b` the bass, `a` the other bass, `[61]` several at once. Strings that keep their fret ring on into the next chord.
- **Notes**: `S/F` is string S (1 is the high e) at fret F, `5/x` a dead note; or a pitch, `E4`, `E4/2` on string 2, `[E2 B2 E3]`. `R` rests and lets the strings ring, `X` stops them all.
- **On from a note**: `h7` hammer-on, `p5` pull-off (`h5x1.2`, `p3x0.4` scale the left hand's force, 0 to 2; `x0` changes fret without a new impulse), `s9` slide, fret by fret, `b2` bend up 2 semitones, `B1` bent before it starts, `r` release, `v` or `v0.4` vibrato (its whole width in semitones: up from the note on steel, a small bend; half above and half below it on nylon, where the finger rocks along the string).
- **Flags**: `L` let ring, `M` palm-muted (`M0.3` lighter), `u` upstroke, `*` natural harmonic over the fret (`3/12*`, `3/2.67*`), `*14` artificial, `S*N` string S at the node of its mode N (`3*7`). A harmonic is picked where its mode moves most, unless the track sets `gtr_pos`; a mode that doesn't move there is an error.
- **Strokes**: `stroke thumb finger=0.6 pos=0.25` names a way of plucking for the guitars below it, and `'thumb` plays a note, a chain, a `[..]` or a chord's pattern that way (`6/0:1L'thumb@0.7`, `G:4=d.du'thumb`), last but for `@`, `~` and `!`. `finger=` `edge=` `pos=` `angle=` `push=` are the `gtr_` knobs of those names, for that one note; the rest follows the track. So thumb and fingers share one guitar:

```song
bpm 90
stroke thumb finger=1 edge=1 pos=0.25
stroke nail finger=0.5 edge=0 pos=0.12
track gtr guitar=nylon
(6/0:1L'thumb 3/2:0.5L'nail 2/1:0.5L'nail 1/0:2L'nail)x2
```
- **Damping**: `!G,D` at the end of a note (`2*7:4!G`) mutes those strings as it is played; `damp=G,D`, in the part or on the track, from there on, and `damp=` lets go. A muted string sounds again when it is played. `lean=1@0.005` rests a fingertip on a ringing string until it is next played (0.005 grazes it, 3 stops it). Strings are 1–6 or their open notes; of two with one name, capitals are the lower.
- **Tunings and sizes**: `capo=N`, `tune=` (`dropd dadgad openg opend opene halfdown`, `tune=D2,A2,D3,G3,B3,E4`, with cents per string `B1+40c,...` or for all `standard-15c`), `gauge6=pb070` (a heavier low string, for B1), `body_size=` (0.8–1.3; 1.13 is a jumbo).
- **Knobs** (track options and lanes): `gtr_pos` (where it is picked, a fraction of the string from the saddle), `gtr_finger` (0 plectrum, 1 fingertip), `gtr_edge` (0 a nail's or plectrum's edge, 1 flesh; follows `gtr_finger`, and nails are `gtr_finger=0.5 gtr_edge=0`), `gtr_palm`, `gtr_push` (seconds the finger loads the string; 0 is from `gtr_finger`, 1.5 to 100 ms), `gtr_action` (string height), `gtr_strum` (seconds across six strings), `gtr_human` (scatter, which depends on the note itself, so editing one changes no other), `gtr_vib_rate`, `gtr_slide` (the longest a slide takes, 0.12 s), `gtr_squeak` (0, the default, to 1: a finger moving along a wound string squeaks, in every slide and in about a third of the shifts of two frets or more along one string, always the same ones; for a squeak at one spot write a slide there, `5/3:1s7:1`), `gtr_angle` (degrees: + a free stroke, − a rest stroke or slap), `gtr_loss` (0–1: upper partials die sooner, for a short metallic attack over a rounder tone).
- **On the beat**: a finger takes up to 100 ms to load a string, so a song tells the guitar each note that much ahead and the string is let go on the beat. A key played live, or a note in a song's first 100 ms, gets the quickest stroke instead and speaks 1.5 to 9.5 ms late.
- **In a mix** the room (`reverb_wet`) holds the body's knock at about 205 Hz longer than the guitar does; less room lowers it.
- **`recording_chain tilt=+4.6 corner=191`** on a line of its own is not part of the guitar: it makes a render sound as if it had gone through one particular recording's microphones and EQ, flat below `corner` Hz, then `tilt` dB an octave. `gain=` (dB) sets the level after the soft limit. A song that uses it should say which recording it was fitted to.
- **Checks**: `patina guitar-check body steel`, `note 6 0 steel 0.9`, `wav FILE E2`, `song FILE.song` measure the body, a note, a recording, a song. Headless: `cargo run --release --no-default-features --example guitar_check -- ...`.
- Demo: `songs/guitar.song`.

## Bowed strings

Physical models, no samples. `track NAME violin`, `viola`, `cello` or `contrabass` is one player; `players=N` (up to 32) makes it a section (`src/strings/section.rs`). **Every player is a whole bowed string** (a waveguide with warm-rosin friction) with their own intonation and drift, vibrato, lateness, bow weight, bow noise, chair and body. Nothing is a copy of anything else, so a held chord shimmers the way a section does: partials of ten violins here are 10-14 cents wide and beat like a crowd's, as they do in recordings of real sections. Eight players run per SIMD register, so an orchestra of 48 fits several times over in one core. `violin=strad|guarneri|chamber` is a second, heavier model of one violin (`src/strings/violin.rs`): four modal strings, a standing bridge and a corpus, all coupled, so its open strings ring along, with its own `mics=`.

On a **solo cello**, the four strings share a moving bridge. A string can answer the bow on another string, even before its first written note. The player moves one bow along the strings: shortening a string changes the contact fraction before the bow has time to follow. Brief lifts retain the contact distance; motion toward the bridge or fingerboard is limited to 0.45 open lengths per second. After 400 ms off the strings the next stroke can start at a fresh position. At adjacent double stops the inclination of the hair across the bridge transfers weight between the strings. This is automatic, not a new score control. Try a slurred `[2/0 1/7]:0.3L` between `2/0` and `1/7` to let the bow touch both during a crossing. A section still uses independent players, not a bridge shared between chairs.

```
track vn1 violin players=10 stage=0.6 vel=0.6
A4:4@0.05>0.9v0.18 B4:2L C5:2L | [E5 G5 C6]:4 R:4   # hairpin, slurs, divisi
track vc cello vel=0.7                                # one player: the whole instrument
D3:2v0.2 A3>D4:2L | [C2 G2 E3]:2 G2:1p R:1
automate vn1.vln_dyn                                  # one track's lane; unscoped it moves them all
0.0 0.9:8 0.0:8
```

- **Notes**: `A4`, `A4/3` (on string 3; 1 is the highest), `3/5` (string/semitones), `A4-14c`; `:beats`, `@vel`, `~shift`. `L` slurs (no new bow), `d` / `u` down- and up-bow (otherwise alternating), `A4>C5` a slide over the note, `v0.2` vibrato depth in semitones (0.1 narrow, 0.2 warm, 0.35 molto; `v0` senza), `t` sul tasto, `P` sul ponticello, `s` spiccato, `p` pizzicato, `*` / `*3` harmonic, `R` lifts the bow, `X` damps. `@0.1>0.9` is a hairpin over the note. `%` is tremolo (`%7`: strokes per second), each player at their own speed (not on `violin=`).
- **Chords**: one player double-stops, `[D4 A4]` (or bows three or four strings at once); a section divides, the players shared out over the notes from the bottom.
- **Dynamics**: velocity, `@a>b` and the lane `vln_dyn` (0-1; 0.75 plays every note as written) move bow speed, weight and contact point together, so soft is dark and loud is bright; the last few percent fade to nothing (dal niente).
- **Starts**: a soft note that starts from rest swells in, over 0.4 s at most; a loud one, a bow change or a slur does not. In a song the bow leaves early enough for the note to be heard on its beat, and after a rest of less than half a second it swells less.
- **Bowing**: a bow is about 60 cm of hair. A section's players turn when theirs runs out, each at their own moment, so a chord can be held for minutes without a gap.
- **Vibrato onset**: `A3:1dv0.12V0` starts fading vibrato in as the player attacks; `V0.08` waits 80 ms. Uppercase `V` is a delay in seconds (0–10, no unit suffix), lowercase `v` is depth in semitones. The delay is independent of tempo and of the smooth fade-in. Without `V`, a fresh stroke keeps the usual 100–220 ms wait and a connected slur carries the envelope. On a slur, explicit `V` restarts only the vibrato envelope, without re-bowing or resetting phase. Use `automate TRACK.vln_vib` to ease off during a note. Available on bowed section-model notes, including a solo cello, not pizzicato or `violin=` models.
- **Options and lanes**: `players=`, `stage=` (how wide they sit, 0-1), `tune=` (four notes low to high; `tune=C1,A1,D2,G2` for a contrabass with an extension), `body_size=`, `vln_ring=long` (cello and contrabass: strings that ring on longer and brighter than real ones, as they did before 16 December 2026), `vln_stroke=light` (not on `violin=`: less weight on the bow, slower to speak and without the swell, as it was before 16 December 2026), `vln_body=hollow` (plain violin only: a body that gives less between 550 and 960 Hz, as it was before 17 December 2026); `vln_vib`, `vln_vib_rate` (Hz), `vln_port` (how much slurs slide), `vln_mute` (con sordino, 0-1), `vln_force` (0.68), `vln_pos` (0.115 of the string from the bridge), `vln_loss`, `vln_human` (scatter: 0.35; 0 is a machine), `vln_bow` (draw the bow yourself, signed m/s). A section is as loud with 4 players as with 16; its size is in the texture.
- Violins stay clean up to about E7; a contrabass bowed very softly on its lowest string takes a few tenths of a second to speak.
- Demo: `songs/strings.song`, a chorale for forty-four players and one.
- The body curves are fitted to the University of Iowa's anechoic recordings of single notes, within a few dB per band from pianissimo to fortissimo.

## Strings and struck bodies

Physical models play on their own tracks (`src/physical.rs`), each with its own strip and stem:

```
track guitar string str_stiff=0.0003 str_decay=4   # plucked
track piano string=strike str_hard=0.7 str_stiff=0.0005
track cello string=bow str_pressure=0.6 str_pos=0.11 attack=0.15
track bell modal=bell modal_bright=0.3 modal_spread=0.6
modes chime 1 2.76:2 5.4:1:0.5                      # a body of your own: ratio:t60:gain
track chimes modal=chime
track plate modal=plate excite=drums modal_decay=2  # the kit rings the plate
track wire modal=string modal_excite=2 modal_stretch=0.002 modal_damp=0.2 modal_spread=0.4 attack=0.4
```

- **String** (`string=pluck|strike|bow|none`): a digital waveguide whose loop is solved to the note's period exactly (every filter's delay counted; the tests hold it within 0.05 cents from 41 Hz to 2 kHz). `str_decay` is the fundamental's T60 in seconds and `str_damp` shortens partial f to T60/(1 + damp·(f/f1 − 1)). `str_stiff` is the inharmonicity B: an allpass cascade (8 to 32 sections, fitted per note) puts partial k at k·f0·√(1 + B·k²): within 2 cents through the 16th partial for B up to 0.001 (piano-like), about 8 cents at 0.002; a stiffer low string runs out of loop and stretches less than asked. `str_pos` is where the pluck, hammer or bow touches (harmonics with a node there drop out), `str_hard` the plectrum or felt, `str_pressure` the bow (velocity is bow speed, so loudness), `str_mute` how hard a note-off damps. A bow speaks in clean Helmholtz motion near the bridge (`str_pos` 0.08 to 0.15) and breaks into multi-slip further out.
- **Modal bank** (`modal=bar|glass|plate|bell|string|gong|cymbal`, or a `modes` line): up to 512 two-pole resonators. `modal_decay` scales every T60, `modal_damp` shortens the high modes, `modal_stretch` makes ratios inharmonic, `modal_bright` tilts the gains, `modal_spread` puts odd modes left and even right, `modal_modes` sounds the lowest N. `modal_excite` picks a mallet strike (`modal_hard`), a noise burst (`modal_burst` seconds), a noise bow that sustains while the note is held, or none. For noise strikes (`modal_excite=1`), `modal_diffuse` blends the modes with a broad band of direct contact noise from the same excitation. At 0 (default) only the modes ring; try 0.45 for wires or a brush. The direct part lasts `modal_burst` seconds, takes its colour from `modal_hard` and follows `modal_seed`; changes apply to the next strike.
- **Excite**: `excite=TRACK` drives the body with another track's audio (its raw output, so a source at `gain=0` still drives it) or a bus's (its tracks after their faders), scaled by `excite_gain`. The instrument's own notes tune the body and hold it open; `attack=`/`release=` on the track line shape that gate. A pitched source on a body tuned to it resonates hard: turn `excite_gain` down. Bodies that excite each other in a circle, straight or over each other's buses, can howl: the song says so when it loads.
- Every knob is a track option and a lane (`automate wire.str_decay`); unscoped, it turns every instrument that has it. Notes bend (`C4:2>G3`). On a sounding bank the decay, damping, stretch and brightness glide to a new value over about 10 ms, the spread pans over 5 ms, and a mode the count or the stretch drops dies away over 20 ms instead of being cut, so fast lanes never click. A body driven very hard bends under a ceiling 24 dB over a note's level instead of running away.
- Demo: `songs/wire-and-bell.song`.

## The metal plate

`track NAME plate` is a square of metal: a gong when it is struck, and a singing Chladni plate when it is bowed. Its modes are solved, not listed (a free Kirchhoff plate by Ritz's method, 360 modes; the first few match Leissa's tables), and everything touches it at a point, so a blow on a mode's nodal line leaves that mode silent.

```
track gong plate root=A0 plt_hard=0.2 reverb_send=0.3      # a soft beater on a big thin plate
A0:8@0.3 A0:12@1                                           # quiet, then a bloom
track disc plate=steel root=17hz plt_excite=1 attack=3     # a violin bow on its edge
D5:8 E5:8
automate disc.plt_mode                                     # which figure sings
49 48:8
```

- **Struck** (`plt_excite=0`): `plt_hard` runs from a big soft beater to brass, `plt_x`, `plt_y` is where. With `root=` the track is one plate that rings on under every blow; without, each note is a plate of that pitch.
- **Bowed** (`plt_excite=1`): one mode sings, a nearly pure tone that grows from nothing. It is the mode nearest the note, or the one `plt_mode` names, tuned onto the note (`plt_tune=0` leaves the plate alone). Velocity is loudness, `plt_speed` is a lane for swells, `plt_force` how fast the bow takes hold and how much it rasps.
- **Bloom**: a thin plate bent by more than its thickness stretches, and stretching couples every mode to every other (von Karman's equations, with a truncated stress function, stepped so that the energy cannot grow by itself). A hard, soft-headed blow starts dark, boils up over a few tenths of a second and sags in pitch as it settles. `plt_bloom` is how thin the plate is.
- **Metal**: `plate=bronze|steel|brass|glass`, `plt_decay`, `plt_damp`, `plt_hold` (the stand), `plt_split` (cents between a square's twin modes: the slow beating). The losses are fitted by ear and by kind, not measured from one plate.
- **Loud and low**: a bowed note loud enough to stretch the plate would go sharp; the player corrects by ear and is in tune within a second. Past a velocity times `plt_speed` of about 0.75 a plate of `plt_bloom=1` breaks up into many modes at once and leaves its pitch, a cry rather than a note. For a purely melodic part `plt_bloom=0` keeps it exact (and cheaper).
- **For pictures**: the film Grain (`films/grain`), a million grains of sand on this plate, is played by it and drawn from the same modes. `patina plate-modes --out modes.bin --sheet figures.png` writes the mode shapes, `patina --plate-energy song.song out.bin` how much each mode rings, 60 times a second (formats in `src/plate/export.rs`; headless: `--example plate`).

A bowed plate costs about a tenth of a core and is much quieter than a struck one (give its track `gain=2` or 3). A loud, stretching plate costs around a third of a core on a 2.3 GHz AVX-512 machine, and next to nothing once it has settled; `modes=128` on the track line keeps only the lowest modes, for less.

## Lockstep

A room of humming amps turns into one wall. Ten amps hum the octave of the key and the fifth above it, each a hair off, so the hum throbs. Then they pull at each other: the throb gets slower, turns into single thuds, hangs, and the last thud doesn't end. That is the wall: heavy, rough, wide, with the key itself under it. In a song: `track amps synth=lockstep`, and the notes under that line.

```song
bpm 80
set reverb_wet=0
track amps synth=lockstep by=6s gain=2 reverb_send=0.2
E1:8 [E1 B1]:4                        # held: it falls into step on the ninth beat
automate amps.pull                    # and from there on it's a wall at once
0 >8 1
```

- `pull` is the transformation: 0 is the hum, at 0.7 they lock, 1 is the wall. Between 0.3 and 0.65 the wall flashes up in thuds, slower the higher it is, and between two thuds it is quiet. Use it as a lane, or set it and leave it there.
- `by` lets a held key do it alone: that many seconds until they lock, so short notes stay hum and a long one tips over. `by=0` turns it off, which is what you want with a lane.
- `apart` is how fast the hum throbs: `2.5hz` is eighths at 75 bpm. `heat` is how hard the wall drives the loudspeaker, and how rough it is.
- The slipping is Adler's equation of 1946 for two oscillators that pull at each other, solved exactly, so it is the same on every render and at every speed of a lane. In tune at both ends, and a little louder after than before (a held E1 has -29 and -26 LUFS, and about 18 dB less than the hum between the last thuds): what changes most is where the sound sits. The key's own tone comes up by about 12 dB, 800 to 2500 Hz by about 20. Left and right only differ above 180 Hz, so the bass holds in mono. The last slow thuds are as heavy below 60 Hz as the wall itself; if the wall should be the first to have that weight, hold them back with a lane on `eq_low`.
- It is made for the two lowest octaves. One note takes about 7 % of a processor core. The whole instrument is a [`synth` block](own-synth.md) in `patches/lockstep.patch`: copy it into a song and change it.
- Demo: `songs/lockstep.song`.

## Additive voice

`track NAME additive` plays each note as up to 512 sine partials (`src/additive.rs`). Nine knobs shape the spectrum, and every one is a track option and a click-free lane:

```
partials organ 1 2:0.5 3:0.3:-0.5 4.2:0.2:0.5   # a table of your own: ratio:amp:pan
track org additive=organ add_tilt=0
track pad additive add_partials=256 add_tilt=0.7 add_spread=12 attack=1.5 release=3
[C3 G3 D4]:16
automate pad.add_comb_phase                       # sweep the comb through the partials
0 25:16
```

- Partial k at ratio r (k for the default harmonic table) sounds at f0·r·(1 + `add_stretch`·(r − 1)), detuned by up to ±`add_spread` cents (a fixed random pattern per partial).
- Its amplitude is its table amp × r^−`add_tilt` (0 flat, 1 saw, 2 dark), with even partials × (1 − `add_odd`) (1 is square-like), × a comb 1 − `add_comb_depth`·(0.5 + 0.5·cos(2π·r·`add_comb_freq` + `add_comb_phase`)). `add_width` fans the partials alternately left and right.
- `add_partials` (default 64) sound; partials past 0.95 Nyquist drop out, and the total power stays constant as the count, tilt and comb move. Every knob glides toward its lane (about 15 ms), is read every 64 samples and glides across them, and each partial keeps its phase, so fast lanes never click or zipper. `attack=`/`release=` on the track line are the note's gate; 8 voices; notes bend and take tunings.
- Demo: `songs/partials.song`.

## The growl

`track NAME growl` is a throat with nobody around it (`src/growl.rs`): a bass that walks from vowel to vowel and is rough because something in it shakes.

```
track beast growl                                  # says roar on every note
track beast growl=roar,wow grl_size=24 attack=0.01 # two words to choose from, and a bigger beast
E1:2 G1:1=wow*2 A1:2>E1=mia E1:1=worm*-5           # or a word on the note itself
automate beast.grl_open                            # the mouth, from shut to wide open
0.2 1:4
```

- **The glottis** gives a pulse of air for every period: it swells and snaps shut (Klatt and Klatt's pulse of 1990). It is read from tables that hold only the partials there is room for, so high notes don't alias.
- **The upper folds** are where the growl is. Singers who growl swing a second pair of folds above the vocal ones. Here it has a rate of its own (`grl_fold`, 70 Hz), and every pulse knocks it about. Near a half or a third of the note the two fall into step; elsewhere they drift, and a bend takes them from one to the next. A note that is no faster than they are leaves them behind: then they take every second pulse, or every fourth, so a low bass growls at 17 or 35 Hz. Over a note much higher than their own rate they stand still, open, so high notes are clean. `grl_rough` is how far they shut, and how unsteady the glottis is. It is a multiplication at the source, not a distortion of the result, and the fundamental goes round it, so the bottom holds.
- **The mouth** walks by letters: `a e i o u`, `r l w` and `m`, up to 16 in a word. `=roar` after a note is said once over the note, `=wow*2` twice a beat there and back, `=mia*-5` five times a beat from the first letter each time. A note without letters does what the one before it did. `grl_path` (1 is the track's first word) and `grl_walk` do the same from a lane.
- `grl_open` runs from an `m` to wide open, and a harder note opens the lips further. On the keys the **mod wheel** opens what the knob leaves shut, unless a [macro](synth.md#macros) has it, and the pitch wheel bends. `grl_size` is the throat's length in cm (17.5 is a man's, 60 something you don't want to meet), `grl_breath` the air in it.
- No two notes are alike, and still every render of a song is the same. `attack=`/`release=` are the note's gate; 8 voices; notes bend and take tunings.
- Demo: `songs/gremlin.song`.

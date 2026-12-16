# Instruments

## Piano

`track NAME piano` is a physically modelled grand, no samples (`src/piano/`); `piano=felt` is a small, close-miked piano with the practice felt down. It takes ordinary note tokens:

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
- What is measured and what is not: levels, decays, spectra and knock were fitted against the grand in the University of Iowa's Musical Instrument Samples (`examples/piano_notes.rs` writes single notes for such comparisons); lengths, tensions and felt constants are plausible values, not one maker's drawing. `src/piano/scale.rs` and `board.rs` say which is which.
- Demo: `songs/first-rain.song`.

## Acoustic guitar

`track NAME guitar` (a steel-string dreadnought) or `guitar=nylon` (a classical) is a physical model, no samples (`src/guitar/`, the model choice and its sources in [docs/guitar-model.md](guitar-model.md)): six modal strings in two polarizations on one bridge, driving a modal body fitted to published measurements (Martin D-28: 102, 193, 204 Hz), so open strings ring in sympathy. Inharmonicity, losses and tensions come from measured strings; frets are real obstacles (hard playing or a low `gtr_action` buzzes); fretted notes play sharp as on a real guitar: the fretting finger pushes the string 0.5 mm below the fret's crown and stretches it, and the saddle is set back the way a luthier intonates at the 12th fret (about 2.4 mm on the high e to 4.7 mm on the low E, the B string a step further back), so frets 1-3 run 3-7 cents sharp, the 12th is in tune, and a string tuned below the pitch it is made for plays sharp all the way up (a higher `gtr_action` is pressed further, sharper); hard plucks start sharp (tension modulation); fingers, palm and harmonic touches are local dampers. A pluck is a push that loads the string and then lets go: a fingertip takes 100 ms (Pavlidou measured 84–170 ms), a plectrum 1.5 ms (no published figure covers a flatpick). A song tells the guitar each note 100 ms ahead, so the push starts early and the string is released exactly on the beat; the fretting hand's moves on that string happen as the push starts, so a note on the same string just before it is cut that much earlier, as the player's finger cuts it. Under a quicker stroke (a plectrum or nail), a change of fret on the string leaves the old note 50 ms before the pick (the old finger eases off, the new one lands), as a fingerpicker's left hand does in a measured recording. A slide (`s9`) steps one fret at a time, each as the finger passes over a wire, as on a fretted neck (a smooth glide is a bottleneck's). A key played live (no lookahead) or a note in a song's first 100 ms gets the quickest stroke (1.5–9.5 ms) and speaks that much late.

```
track strum guitar=steel vel=0.7
C:4=d.du.udu G:4=d.du.udu Am:4=d.dx.udu F:4=d.du.udu   # strums, eighth-note slots
track pick guitar=steel gtr_finger=1
C:4=b3a2b3a2 G:4=b3a2b3a2                              # Travis picking on held shapes
track lead guitar=nylon gtr_finger=1
3/5:0.5h7:0.5 2/5:1 3/7:0.5p5:0.5 3/4:1s9:1 2/10:2v 3/9:1b1:1 3/12*:1 [E2 B3 E4]:4
```

- **Chords**: a name (`C Am G7 F#m7 Bb Cadd9 Dsus4 Em/B Cmaj7 Bm7b5 E_5`: open voicings as players use them, else a barre), a shape low to high (`x32010`, `8.10.10.9.8.8`), or `Am^5` (a voicing at or above fret 5). A chord holds for its `:beats` and plays a pattern, one character per `grid=` slot (default 0.5 beat): `d`/`u` strum down/up, `D`/`U` accented, `x` chuck, `.` nothing, `1`-`6` pluck a string, `b` the bass, `a` the alternate bass, `[61]` several at once. Strings that keep their fret into the next chord ring on; the rest are damped at the change.
- **Notes**: `S/F` is string S (1 = high e, 6 = low E) at fret F (`5/x` a dead note), or a pitch (`E4`, `E4/2` on string 2, `[E2 B2 E3]` at once). Chains: `h7` hammer-on, `p5` pull-off (optional `x` scales the added left-hand force, 0–2, default 1: `2/3:0.5h5x1.2:0.25p3x0.4:0.25@0.6` accents the hammer and softens the pull independently of pick velocity; `x0` changes fret without a new impulse), `s9` slide, `b2` bend up 2 semitones over the segment, `B1` pre-bend, `r` release, `v`/`v0.4` vibrato; flags `*` natural harmonic touched over the fret (`3/12*`; a fractional fret touches between frets, `3/2.67*`), `*14` artificial, `L` let ring, `M` palm-muted (`M0.3` a lighter palm: 0-1, light = the palm's edge at the saddle, heavy = more palm further forward), `u` upstroke. `S*N` touches string S at the node of mode N, 1/N of its length from the nut (`3*7` sounds G's 7th partial, about 1372 Hz). A harmonic is picked where its mode moves, the antinode nearest the bridge (1/(2N) of the length: about 46 mm for mode 7), unless the track sets `gtr_pos`, which then holds for harmonics too; a mode whose antinode lies under the pick or fingertip is an error. Damping: `!G,D` at the end of a note (`2*7:4!G`, before any `@vel`) mutes those strings as it is played, a fingertip resting on each; `damp=G,D` (a token in the part, or a track option) mutes them from there on; either way a muted string sounds again when it is played, and `damp=` lifts the passage's fingers. `lean=1@0.005` lays a fretting fingertip lightly on a ringing string, a dashpot of that many wave impedances a quarter of the vibrating length from the fret or nut (0.005 is a graze that takes ~10 dB/s more off an open treble string's fundamental, 3 stops it), until the string is next played (write it just after the pluck); `lean=` lifts them all. Strings are 1-6 or their open notes in the tuning (`G`, `F#`, `Bb`); a name two strings share means the lower in capitals and the higher in lower case (`E` low, `e` high); an unknown name is an error. Open strings otherwise ring in sympathy, as on the instrument: a high harmonic on a classical guitar can lose to the open G (its fundamental sits under the body's 205 Hz mode) unless the G is damped. The default room (the bus reverb, on unless `reverb_wet` is 0) sustains the body's knock, its ~205 Hz mode, which the dry guitar loses within about 0.1 s; so a full-mix FFT can show a low peak beside a soft high harmonic that the guitar itself puts well on top. Less room (`reverb_wet`, the track's `reverb_send`) lowers it. `R` rests (strings ring), `X` stops every string.
- **Strokes**: `stroke thumb finger=0.6 pos=0.25 angle=-15` names a way of plucking for every guitar track below it, and `'thumb` plays a note, a chain, a `[..]` or a chord's pattern that way: `6/0:1L'thumb@0.7`, `G:4=d.du'thumb`. It goes last, before any `@`, `~` or `!`. Fields are `finger= edge= pos= angle= push=`, each the `gtr_` knob of that name for that one note; what a stroke leaves out follows the track, so on a track with `gtr_edge=0` a thumb needs its own `edge=`, or it keeps the nail's. So thumb and fingers play one guitar, with six strings on one bridge, also when they pluck together.
- **Track options**: `capo=N`, `tune=` (`dropd dadgad openg opend opene halfdown` or `tune=D2,A2,D3,G3,B3,E4`; cents under half a semitone, per string `tune=B1+40c,F#2+40c,...` or for a whole named tuning `tune=standard-15c`, so a guitar can sit off A440 the way a recording does), `gauge6=pb070` (steel: D'Addario's .070 baritone low string in place of the set's .053, for open B or other tunings that drop string 6 to B1; its weight and stiffness come from the string's published data, not a fit), `body_size=1.13` (the same body that many times as big in every length, plates and bracing included: every body mode at 1/size of its frequency, masses as size^3, the bridge admittance as size^-2; the steel body's A0 moves from 102 to 90 Hz at 1.13, a jumbo or baritone box; 0.8-1.3, the strings and neck unchanged), `grid=`. Knobs (track options and lanes): `gtr_pos` (picking point, fraction of the scale from the saddle), `gtr_finger` (0 plectrum, 1 fingertip), `gtr_edge` (the edge the string slips off, apart from the hand: 0 hard, a plectrum's or a nail's, quick and narrow; 1 a fingertip's flesh, slower and wider; unset, it follows `gtr_finger`. Fingerstyle with nails is `gtr_finger=0.5 gtr_edge=0`: the finger's push, angle and resting pad, the nail's release), `gtr_palm` (palm mute), `gtr_push` (seconds the finger or thumb holds and loads the string before it lets go; 0 = from `gtr_finger`, 1.5 ms plectrum to 100 ms fingertip: a fast thumb in a running bass is ~0.015-0.025 s, which is also how long it holds a ringing string down), `gtr_action` (string height; low buzzes), `gtr_strum` (seconds a strum takes across six strings), `gtr_human` (the hands' scatter), `gtr_vib_rate`, `gtr_slide` (the longest a slide takes to arrive, s; default 0.12: a slide arrives after half its segment or this, whichever is sooner), `gtr_angle` (the stroke's direction in degrees from the top's plane: + a free stroke pulling away, - a rest stroke or slap pushing the string toward the top and the frets; unset, it follows `gtr_finger`, -17 for a plectrum to +43 for a fingertip). Buzz is not a setting: a string buzzes when it swings into a fret, so low action, slack strings, hard strokes and strokes into the top over the end of the fingerboard buzz, and the frets under the picking hand are watched as well as those the fundamental reaches. Each pluck's scatter (its force and picking point, a strum's sweep and gaps) is seeded from the note itself (track name, string, beat time, fret; identical notes by their order), so editing one note changes no other note's.
- **String decay**: `gtr_loss=0.45` adds internal loss to the upper partials of the strings, for a short metallic attack over a rounder sustained note. This is independent of how hard the player plucks or how far the palm touches the string. It acts before bridge coupling, not as EQ. Track option or automation lane, 0 (unchanged preset) to 1. The added modal loss factor is `0.004 * gtr_loss * f²/(f² + 600²)` at `f` Hz; a voicing control, not a measured string set.
- **Checks**: `patina guitar-check body steel` (bridge admittance peaks against the published modes), `note 6 0 steel 0.9` (partials, fitted B against the string's own and measured, each partial's T60, the pitch glide), `wav FILE E2` (the same on any recording, for an A/B), `song FILE.song` (every guitar note's pitch, B and decay). Headless: `cargo run --release --no-default-features --example guitar_check -- ...`; CI runs them and renders `songs/guitar.song` (`.github/workflows/guitar.yml`).
- Demo: `songs/guitar.song`.
- **Recording chain** (not part of the guitar): `recording_chain tilt=+4.6 corner=191` on its own line makes a song's offline render sound as if it had gone through one particular recording's microphones, placement and EQ. It is flat below `corner` Hz, then rises (or falls) `tilt` dB per octave on the finished mix (src/recchain.rs). An optional `gain=` (dB, +-24) is the recording's own level, applied after the engine's soft limit, so a song can match the recording's loudness with its tracks' gain low enough that the limit's tanh doesn't take the top off the strongest attacks. It is a fit to a recording, not physics. The instruments never use it, and a song that does should say in a comment which recording it was fitted to.

## Bowed strings

Physical models, no samples. `track NAME violin`, `viola`, `cello` or `contrabass` is one player; `players=N` (up to 32) makes it a section (`src/strings/section.rs`). **Every player is a whole bowed string** (a waveguide with warm-rosin friction) with their own intonation and drift, vibrato, lateness, bow weight, bow noise, chair and body. Nothing is a copy of anything else, so a held chord shimmers the way a section does: partials of ten violins here are 10-14 cents wide and beat like a crowd's, as they do in recordings of real sections. Eight players run per SIMD register, so an orchestra of 48 fits several times over in one core. `violin=strad|guarneri|chamber` is a second, heavier model of one violin (`src/strings/violin.rs`): four modal strings, a standing bridge and a corpus, all coupled, so its open strings ring along, with its own `mics=`.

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
- **Bowing**: a bow is about 60 cm of hair. A section's players turn when theirs runs out, each at their own moment, so a chord can be held for minutes without a gap.
- **Options and lanes**: `players=`, `stage=` (how wide they sit, 0-1), `tune=` (four notes low to high; `tune=C1,A1,D2,G2` for a contrabass with an extension), `body_size=`; `vln_vib`, `vln_vib_rate` (Hz), `vln_port` (how much slurs slide), `vln_mute` (con sordino, 0-1), `vln_force` (0.68), `vln_pos` (0.115 of the string from the bridge), `vln_loss`, `vln_human` (scatter: 0.35; 0 is a machine), `vln_bow` (draw the bow yourself, signed m/s). A section is as loud with 4 players as with 16; its size is in the texture.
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
- **Modal bank** (`modal=bar|glass|plate|bell|string|gong|cymbal`, or a `modes` line): up to 512 two-pole resonators, a line-for-line port of Hypha's reference (`tests/data/spec/modal.py`, matched sample for sample by the tests). `modal_decay` scales every T60, `modal_damp` shortens the high modes, `modal_stretch` makes ratios inharmonic, `modal_bright` tilts the gains, `modal_spread` puts odd modes left and even right, `modal_modes` sounds the lowest N. `modal_excite` picks a mallet strike (`modal_hard`), a noise burst (`modal_burst` seconds), a noise bow that sustains while the note is held, or none. For noise strikes (`modal_excite=1`), `modal_diffuse` blends the modes with a broad band of direct contact noise from the same excitation. At 0 (default) only the modes ring; try 0.45 for wires or a brush. The direct part lasts `modal_burst` seconds, takes its colour from `modal_hard` and follows `modal_seed`; changes apply to the next strike.
- **Excite**: `excite=TRACK` drives the body with another track's audio (its raw output, so a source at `gain=0` still drives it) or a bus's (its tracks after their faders), scaled by `excite_gain`. The instrument's own notes tune the body and hold it open; `attack=`/`release=` on the track line shape that gate. A pitched source on a body tuned to it resonates hard: turn `excite_gain` down.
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

## Additive voice

`track NAME additive` plays each note as up to 512 sine partials (`src/additive.rs`, a port of Hypha's reference `tests/data/spec/additive.py`, matched sample for sample by the tests). Nine knobs shape the spectrum, and every one is a track option and a click-free lane:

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
- Cost: 60 s of eight held notes of 512 partials, every spectral lane moving, renders in about 12 s.
- Demo: `songs/partials.song`.

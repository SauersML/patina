# The patches

Written by `patina patches --page` from the patch files themselves. Each picture is its phrase: time from left to right, low notes at the bottom.

`patina patches tin-bell --render bell.wav` plays one.

## Bass

### Tar Pit
A reese. Two saws lean against each other and the low end never sits still. For drum and bass, dark halftime, one long note per chord.

![Tar Pit played](patches/tar-pit.png)

`patch=tar-pit` · C1..G2 · wheel: vibrato · bass, reese, detuned, dark, mono

```
86 | D1:3.5 D1:0.5 | F1:2 E1:2 | Bb1:3 A1:1 | D1:4
```

### Wet Cat
Acid. One saw, a filter close to whistling, slides, and claws when you hit it. For sixteenth lines; play soft notes with a few hard ones, then turn the cutoff.

![Wet Cat played](patches/wet-cat.png)

`patch=wet-cat` · C1..C4 · wheel: vibrato · bass, acid, resonant, mono, slide

```
128 | A1:0.25@0.6 A1:0.25@0.6 A2:0.25@1 A1:0.25@0.5 C2:0.25@0.6 A1:0.25@0.6 G2:0.25@1 E2:0.25@0.6 A1:0.25@0.6 A1:0.25@0.9 D2:0.25@0.6 Eb2:0.25@0.6 E2:0.25@1 G1:0.25@0.6 A1:0.25@0.6 A2:0.25@0.8 | A1:0.25@0.6 A1:0.25@0.6 A2:0.25@1 A1:0.25@0.5 C2:0.25@0.6 C3:0.25@1 G2:0.25@0.7 E2:0.25@0.6 A1:0.25@1 A1:0.25@0.6 D2:0.25@0.6 E2:0.25@1 G2:0.25@0.6 E2:0.25@0.6 D2:0.25@0.8 C2:0.25@0.6 | A1:1@1
```

### Rubber Boots
A short synth bass that bounces. Gone before the next step lands. For arpeggiated bass, italo, synthwave eighths.

![Rubber Boots played](patches/rubber-boots.png)

`patch=rubber-boots` · C1..C3 · wheel: vibrato · bass, pluck, short

```
118 | (E1:0.5 E2:0.5)x4 | (C1:0.5 C2:0.5)x4 | (G1:0.5 G2:0.5)x2 (D1:0.5 D2:0.5)x2 | (E1:0.5 E2:0.5)x3 E1:1
```

## Lead

### Kite String
A soft lead that lives where others get shrill. For high, slow melodies over pads.

![Kite String played](patches/kite-string.png)

`patch=kite-string` · C4..C7 · wheel: vibrato · lead, soft, high, clean, mono, glide

```
76 | E6:1.5 G6:0.5 B6:2 | A6:1 G6:0.5 D6:0.5 E6:2 | C7:1.5 B6:0.5 G6:1 A6:1 | E6:3
```

## Pluck

### Rain Check
The trance pluck. Seven saws open for a blink and close again. For sixteenth arpeggios and offbeat chords; open the filter over a build.

![Rain Check played](patches/rain-check.png)

`patch=rain-check` · C3..C6 · wheel: vibrato · pluck, supersaw, wide, echo

```
134 | (A3:0.25 E4:0.25 A4:0.25 C5:0.25)x4 | (F3:0.25 C4:0.25 A4:0.25 C5:0.25)x4 | (C4:0.25 G4:0.25 C5:0.25 E5:0.25)x4 | (G3:0.25 D4:0.25 B4:0.25 D5:0.25)x2 A4:2
```

## Bell

### Tin Bell
An FM bell with a real clang. Small and proud. For signals, calls to dinner, a melody that should carry.

![Tin Bell played](patches/tin-bell.png)

`patch=tin-bell` · C4..C6 · wheel: vibrato · bell, fm, metal, decay

```
100 | G4:1 D5:1 B4:1 G5:1 | E5:1 C5:1 D5:2 | G4:0.5 B4:0.5 D5:0.5 G5:2.5
```

## Pad

### Cathedral Glass
A bell that starts from nothing and hangs in the roof. For high sustained chords in slow music.

![Cathedral Glass played](patches/cathedral-glass.png)

`patch=cathedral-glass` · C4..C7 · wheel: vibrato · pad, bell, glass, long, high

```
58 | E6:4 | B5:2 F#6:2 | [C5 G5 E6]:4 | [D5 A5 F#6]:6
```

## Strings

### String Theory
A 1970s string machine. One player, forty bows, a chorus that never stops. For high held chords and slow lines on top.

![String Theory played](patches/string-theory.png)

`patch=string-theory` · C3..C7 · wheel: vibrato · strings, ensemble, chorus, bright

```
92 | [E4 G4 B4]:4 | [E4 A4 C5]:4 | [D4 F#4 A4]:2 [F#4 A4 D5]:2 | [E4 G4 B4 E5]:4
```

## Keys

### Kitchen Light
A tine piano that barks when you mean it and hums when you don't. For chords and fills; play it like you're tired and happy.

![Kitchen Light played](patches/kitchen-light.png)

`patch=kitchen-light` · A1..E6 · wheel: vibrato · keys, tine, warm, velocity, decay

```
82 | [F3 A3 C4 E4]:1.5@0.6 [F3 A3 C4 E4]:0.5@0.4 G4:0.5@0.7 E4:0.5@0.5 C4:1@0.6 | [E3 G3 B3 D4]:1.5@0.65 B4:0.5@0.8 A4:0.5@0.6 G4:0.5@0.5 E4:1@0.5 | [D3 F3 A3 C4]:2@0.95 [G2 F3 B3 E4]:2@0.7 | [C3 G3 B3 E4]:3@0.55
```

## Brass

### Big Band of One
Poly brass. Lean on the keys and the bells go up. For fanfares and wide chords, soft or proud.

![Big Band of One played](patches/big-band-of-one.png)

`patch=big-band-of-one` · C3..C6 · wheel: vibrato · brass, poly, analog, warm, velocity

```
96 | [Bb3 D4 F4]:0.75@0.8 [C4 Eb4 G4]:0.25@0.7 [D4 F4 Bb4]:2@0.95 R:1 | [Eb4 G4 Bb4]:1@0.7 [D4 F4 Bb4]:1@0.75 [C4 Eb4 A4]:2@0.85 | [Bb3 D4 F4 Bb4]:3@1
```

## Drum

### Rubber Bucket
The falling electronic tom from every 1984 fill. For fills down the keyboard.

![Rubber Bucket played](patches/rubber-bucket.png)

`patch=rubber-bucket` · C2..C4 · wheel: a slow sway · drum, tom, pitch, decay

```
112 | G3:0.25 G3:0.25 E3:0.25 E3:0.25 C3:0.5 C3:0.5 | A2:0.25 A2:0.25 G2:0.5 E2:0.5 C2:1.5
```

## More names

These go after `patch=` as well. They have no phrase and no picture yet.

`acidline` · `aerial-bass` · `aerial-pad` · `arpeggio` · `arpwash` · `aurora` · `beacon` · `bocuma` · `cassette-choir` · `claude-drive` · `clavier` · `cloud` · `commonrail` · `deepsine` · `depthcharge` · `doorchime` · `dreampad` · `drone` · `ember` · `farvoice` · `fathom` · `feltkeys` · `floor` · `ghostpads` · `glass-anemone` · `glassdyad` · `glasshigh` · `glasslead` · `glasswing` · `glintbell` · `gritlow` · `growler` · `hardkick` · `heartbass` · `heliograph` · `hollowpad` · `init` · `kaini` · `kaini-b` · `kick808` · `lantern` · `livewire` · `loopvoice` · `lowglow` · `mallet` · `moths` · `musicbox` · `mutter` · `nc-bass` · `nc-bed` · `nc-glass` · `nc-keys` · `nc-lead` · `nc-pluck` · `nostalgia-lead` · `peppermint` · `pingkit` · `pulsechord` · `quartz` · `rawbass` · `rawkick` · `ringbell` · `riser` · `rust-engine` · `sea-of-dials` · `skynote` · `slapbass` · `slowkit` · `softpad` · `storylead` · `sunbass` · `sunbell` · `sunlead` · `sunpads` · `superwall` · `syncscream` · `tears` · `tessera-bass` · `tessera-bell` · `tessera-breath` · `tessera-marimba` · `tessera-organ` · `tessera-reed` · `thunder-organ` · `tidal` · `tidewater` · `tungsten` · `vellum` · `velvet-fracture-voice` · `warehouse` · `warmcore` · `warmvoice` · `whistle` · `wurly`

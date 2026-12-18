# Playing live

## The window

- **Keys**: the row Z to M is the lower keyboard (its sharps on S D G H J), the row Q to ] the upper one, an octave up (sharps on 2 3 5 6 7 9 0 =). The arrow keys shift the octave. The mouse plays the keys on the screen.
- **Space holds**: strike a note, and it sounds until the next Space, so that one hand can play and turn the knobs. The bar under the keys does the same with the mouse, and a MIDI keyboard's pedal moves it too. Where you have opened a song or a MIDI file, Space plays and stops that, and the bar holds the notes.
- **Drums**: `,` kick, `.` snare, `/` clap, `K` closed hat, `L` open hat, `;` rim, `'` a soft snare; Shift for an accent. Or click the pads: where you click is how hard. "Keys play" on the Drums page puts them on the piano's keys ([more](#drums-on-the-keys)).
- **With a song that plays at once** (`--play`) the window opens on the settings that `--render` starts from too, and no sound at the top is chosen. One you choose there brings its own volume and room, and the song gets those as well. Space stops the song, and plays it again. A double-click on a knob takes it back to where the song starts with it.
- **Macros**: a sound that has [macros](synth.md#macros), like Growler, has a page "Play" for them. Beside each knob you see what it moves and how far. Drag across that picture to turn it.
- Knobs, waveforms and the list of sounds at the top work while you play. A MIDI keyboard is found by itself, also when you plug it in later (on a Mac, the IAC driver counts as one).

## A song's sound on your keys

`--keys TRACK` puts the sound of one of a song's tracks on the keyboard, on the
screen, on the computer or over MIDI: its patch or instrument, strip, bus, duck and
lanes, while the song plays and after it has ended. Save this as `along.song` and
play over it with `patina --play along.song --keys acid,rhodes`:

```song
bpm 124
track drums kit=909 vel=0.8
(BD=x... SD=....x... HH=..x.)x8
track acid patch=acidline duck=0.4
(A1:0.5 A2:0.25 A1:0.25 C2:0.5 G1:0.5)x8
track rhodes patch=feltkeys reverb_send=0.3
[A3 C4 E4 G4]:8 [F3 A3 C4 E4]:8
automate acid.cutoff
400 1500:16@exp
```

The keys start on the first name, and a row above the piano chooses
between those tracks and the panel's own sound. A key that is down keeps the sound
it began with. The keys play a copy of the track, so a note of the song never ends
one of yours.

- **Tracks**: synth voices, [your own synths](own-synth.md), `additive`, `growl`, `modal=`, `sample=`, `kit=909`, `guitar`, `violin=strad` (`guarneri`, `chamber`) and `piano`. Not yet: `string`, the plain bowed strings, `plate`, the voice box, slices and buses; patina says why.
- **Wheels and pedal**: velocity reaches all of them, and the pedal holds what you let go (a piano moves its dampers; the song's piano has its own lane, `pno_pedal`). The pitch wheel reaches synth voices, samples, `additive` tracks and a `growl`; the mod wheel gives synth voices vibrato and opens a growl's mouth.
- **From other tracks** the keys take the duck, FM, filter FM and ring modulation, but no `feed_from=` or `spec_from=`, which would be heard with no key down.
- **Shared with the song**: the 20 voices of the live synth (ten with `--osc`), so in a busy song one can take the other's. The keys are in equal temperament, whatever the track's `tuning=`. The panel's knobs set the panel's own sound; notes sounding on a synth track follow them until the next one.

## Change the song while it plays

`patina --play x.song --watch`, also with `--keys`: save the file in your editor, and the
music goes on at the same beat with the new text, without a stop. The terminal says which
tracks changed, from which beat, and where the music is. A text with a mistake in it is
reported there too, and the song plays on as it was.

- **What you hold goes on**: keys, pedal and wheels. Exceptions are a key pressed in the last tenth of a second, which is heard twice, and one whose sound has died away. In a song that uses up all the voices, a held key that was cut off for it can sound again.
- **Knobs in the window** stay as you have turned them, and so does a sound chosen at the top, with its macros (a text that has macros for all tracks puts its own in their place). A knob that the old or the new text sets for the whole song, its drums or its voice goes to where the new text has it.
- **You hear only what you changed.** Other notes, new knob settings and new tracks come into the music as it plays: a note you left alone goes on, with its echoes. A held note that is new begins at once, a hit the next time it comes.
- **Some changes take a moment**: words for the voice, the first `limit` or `clip`, `body` on the whole song, `fm_from=` and its like, an option you take out of a line for the whole song. There the new song is first played silently from a few seconds before, as `--range` does, and the two cross over. A song too heavy to be played faster than time never catches up; Patina gives up after 20 seconds and says so.
- **An edit on the note page** plays its phrase alone, and is in the song once you save it or press Space there.
- **Once the song is over**, a change is heard the next time you play it. With a line `round 8 bars` it is never over: those bars go round.
- Only the song's own file is watched, not its patches and recordings. Not together with `--osc`.

## The whole song as one picture

Double-click a song on a Mac, drop one on the window (on Linux only with X11), or type
`patina x.song`: it takes the place of what was open, and a sound that you had changed and
not saved is saved first. All of the song is there at once: time goes to the right, each track
is a band, and its notes lie on it, the thicker the louder. It is silent until you press
Space, which plays from the beginning, and stops. Once you have clicked or scrolled in it,
Space plays from where the pointer is; with Shift only the track under
the pointer is heard. Go closer with the wheel or two fingers and pull a note: up or down
for its pitch, sideways for its time, its right end for its length, its upper edge for how
hard it is struck. In a rest, pull to the right for a new one. Every change goes straight
into the file, so there is nothing to save; Cmd-Z (Ctrl-Z on Windows and Linux) takes your
last one back, and what somebody else saves in the file appears here too. If that text is
from before your last changes, in an editor that had the song open all along, the window
says so, and Shift-Cmd-Z (Ctrl-Shift-Z) makes them again in what was saved.

Tracks that are sung are heard, but not shown yet. The notes of a recorded voice are on
[the Tuner](recordings.md#vocal-tuning), in the window that `patina --play x.song` opens;
there the song plays at once. Not together with `--osc`.

## Sing into it

This is for Windows and Linux for now: the Mac app can't listen yet.

On that picture, point at a track, hold Tab, sing, and let go. What you sang stands there as
notes, on the track's own instrument, and is heard from the next time the music comes by. A
tap on Tab does the same with free hands, until the next one. Escape forgets it, Cmd-Z takes
it out again. If the song stands still, Tab starts it from where the pointer is. Whoever has
the song open with you sees it as one change of yours.

- **Notes** go to the octave the track plays in, so a bass line can be hummed where your voice is.
- **On a drum machine's track** do the drums with your mouth. If all your hits sound alike, a pen on the table for example, they are the drum whose row you point at.
- **In the key and on the beat**, as far as you sing roughly. Whoever sings exactly gets what they sang, notes outside the key too. That all of it is a little late or flat doesn't matter.
- **It is one line of text** under the track, `>16 E4:0.5 G4:0.5 R:1 A4:2`, that can be changed like any other.
- **The microphone** is open only while you sing, and no recording is kept. Patina takes what your loudspeakers play out of it; headphones are better still.

The same from a recording: `patina sing x.song take.wav --track lead --at m5`. It can't be
written for guitars and bowed strings yet. A new track needs only its first line, `track bass
patch=init`, and can be sung into. So can a song that is still empty, if it goes round:
`bpm 120`, `round 8 bars`, `track lead`.

## MIDI

Every knob answers to a controller, scaled like the knob on the screen. A MIDI file is
read as General MIDI means it, and there each controller is for one instrument, except
where the table says otherwise. The drums in a file (channel 10) don't hear 1, 5, 64,
65 or 71–79. The whole chart, the drums' and the voice box's too, is `Param::from_cc`
in the code.

| CC | From your keyboard | In a file |
|----|--------------------|-----------|
| 1 | mod wheel (vibrato, or a [macro](synth.md#macros)) | the same |
| 5 | glide time | the same, while portamento (65) is on |
| 7 | volume of everything | the instrument's: 100 is the level without any, 127 is 4 dB more |
| 10 | sampler pan | the instrument's pan |
| 11 | | expression, a second volume: 127 is full |
| 44–51 | the patch's [macros](synth.md#macros) | nothing (the finer halves of others) |
| 64 | sustain pedal | the same |
| 71/74 | resonance / cutoff | from where the patch has them: 64 is no change, 0 and 127 are the knob's ends |
| 72/73/75 | release / attack / decay | likewise |
| 76/77 | LFO rate / pitch | likewise |
| 78 | LFO to filter | nothing |
| 79 | sustain | the same |
| 80/82/83 | sub level / pulse width / detune | the same |
| 85/86/87 | osc 2 level / pitch, osc 3 level | the same |
| 88 | osc 3 pitch | nothing (a finer velocity for the next note) |
| 89/90 | FM / ring | the same |
| 91/93/95 | reverb / chorus / spring for everything | the instrument's sends |
| 92/94 | tape wow / flutter | nothing |
| 102–110 | hpf, drive, saturation, key track, filter env (amount, A/D/S/R) | the same |
| 113–117 | waveforms, circuit, sync | the same |
| 81/111/112/118/119 | noise, chorus rate / mode, tape drive / age | the same, for everything |
| 3/4/8/9/17/18/19 | sampler cutoff / resonance / gain / varispeed / start / attack / release | nothing, a file plays no samples |
| 120 | everything goes silent | the instrument's notes end, whatever the pedal does |
| 121 | your wheels and your pedal go back | the instrument's wheels, pedal, expression and portamento go back |
| 123 | your notes end and your pedal goes up | the instrument's keys go up, and a pedal that is down holds the notes |

The pitch bend is ±2 semitones, or as far as your controller says (RPN 0), ±24 at most.
A program change picks a factory sound, except on channel 10, which plays the drums
([more](#drums-on-the-keys)). A song has wheels and a pedal too (`automate bend`, `mod_wheel`, `pedal`), and they move
the song's notes only, as yours move only yours. Voices over OSC count as yours, singing
too, unless the song has a singing track.

### Drums on the keys

Four sounds at the end of the bank turn the whole keyboard into a drum kit, on any
channel, in the app and in a host such as Logic:

| sound | for |
|---|---|
| 909 Kit | the drum machine, with the hats brought forward |
| Hard 909 Kit | a long, driven kick and everything pushed into the red |
| Break Kit | a small acoustic kit, dry and close, for breaks that get cut up |
| Dusty Break Kit | the same kit off an old tape: more room, less treble, a little unsteady |

The keys are General MIDI's, in Logic's names (C1 is note 36): C1 kick, C#1 rim, D1
snare, D#1 clap, F#1 closed hat, G#1 the hats' pedal, A#1 open hat, G1 B1 D2 toms, C#2
crash, D#2 ride, F2 the ride's bell, A#0 a hand on the crash. The break kits have no
toms, bell or hand. The pedal closes an open hat with the foot, without a stick. Soft
keys are ghost notes.

With every other sound the drums are on channel 10, and on the fourteen lowest notes
of any channel: from C-2 (note 0) up kick, rim, snare, clap, closed hat, open hat,
three toms, crash, ride, bell, hand, pedal. "Keys play" on the Drums page (in a host's list
"Keys Play", in a patch `dr_keys 1`) gives them the whole keyboard.

There are three 909s: today's, today's with the kick of Patina's first one, and the
first one. The switch is over the drums' picture on the Drums page (in a host's list
"909 Version", in a patch `dr_909 0`, `1` or `2`). New sounds have today's. Projects and
patches from 0.1.1 and before keep the first one; to give them the new drums, set the
switch to 909.

All sound off (CC 120) is a panic: everything stops, a playing song's notes too, and
only echoes and the room fade out by themselves, and what a freeze or a stutter holds
stays until it is switched off. The song goes on with its next notes.
All notes off (CC 123) ends what you hold and leaves a playing song alone.

A MIDI file opens like a song (`patina tune.mid`), in the synth's window, and waits for Space.
`patina --play tune.mid --patch ember` plays it at once, every melodic channel on
that patch. An instrument is a channel if the file says which sounds it wants (program
changes). If it names none, or several for one channel, each track is an instrument of
its own, because sequencers put all their tracks on channel 1. Channel 10 is the drum
board.

## OSC

`patina --osc 9000` opens the synth and lets any program that speaks Open Sound Control play it: SuperCollider, TidalCycles, Max, Pure Data, TouchOSC, a script. It is off unless asked for, and then hears this machine only; `--osc 0.0.0.0:9000` hears the network too (anyone on it can play). Each voice has an id you choose, so its pitch, filter, level and place move without touching the others.

| address | arguments | |
|---|---|---|
| `/patina/on` | id note velocity | start a voice (velocity 0 stops it) |
| `/patina/set` | id name value ... | move it while it sounds |
| `/patina/off` | id | let it go |
| `/patina/play` | note velocity seconds | a note with a length, no id needed |
| `/patina/sing` | id syllable note velocity | the voice box sings until `/patina/off` |
| `/patina/say` | syllable note velocity seconds | the same, with a length |
| `/patina/drum` | drum velocity | `BD` `SD` `RS` `CP` `CH` `OH`, or a GM note number |
| `/patina/param` | name value ... | any control of the panel; also `/patina/param/cutoff 800` |
| `/patina/panic` | | silence: every note off, a playing song's too, the pedal up, and whatever was waiting for its time forgotten. Only echoes and the room fade out by themselves, and the song goes on with its next notes |

- A **note** is a MIDI number with any fraction (`60.5`) or text as songs write it (`"A4"`, `"A4+13.7c"`, `"220hz"`). Velocity runs 0 to 1, or 2 to 127 as in MIDI, and is 0.8 when left out.
- **`/patina/set`** takes `note` or `hz` (a slide, up to two octaves from where the voice started), `gain`, `pan`, the sends (`reverb_send`, `echo_send`, `chorus_send`, `spring_send`), and every oscillator, filter, envelope and LFO parameter in `patina --params`. The same pairs can follow the arguments of `on`, `play`, `sing` and `say`.
- **Syllables** are the voice box's own (`"HH-AH-L-OW1."`, up to 16 phonemes); `""` adds a note to the chord under the current one. There is one mouth: sung voices share it and slide together, and what is set on one (`pan`, `gain`) stays for the next.
- **Timing**: a bundle's time tag is kept to the sample. Send a little ahead (SuperCollider's `s.latency`, Tidal's `oLatency`); a sung syllable then starts early enough for its vowel to land on the beat. A score can be sent up to a minute ahead. Without a tag, a message plays at the next audio block.
- A message that makes no sense is reported in the terminal and ignored.

Python, nothing to install:

```python
import socket, struct, time

def osc(address, *args):
    text = lambda s: s.encode() + b"\0" * (4 - len(s.encode()) % 4)
    tags = "," + "".join("s" if isinstance(a, str) else "f" for a in args)
    data = b"".join(text(a) if isinstance(a, str) else struct.pack(">f", a) for a in args)
    udp.sendto(text(address) + text(tags) + data, ("127.0.0.1", 9000))

udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
osc("/patina/on", 1, "A2", 0.8, "cutoff", 400)
for i in range(100):
    osc("/patina/set", 1, "note", 45 + i * 0.12, "cutoff", 400 + i * 40)
    time.sleep(0.02)
osc("/patina/off", 1)
osc("/patina/say", "P-AH-T-IY1-N-AH.", "A2", 0.9, 0.8)
```

SuperCollider:

```supercollider
p = NetAddr("127.0.0.1", 9000);
(
Pbind(
    \degree, Pwhite(0, 9), \scale, Scale.partch_o1, \dur, 0.2,
    \play, {
        p.sendBundle(s.latency,
            ["/patina/play", ~midinote.value.asFloat, 0.7, ~sustain.value, "pan", 1.0.rand2])
    }
).play;
)
```

TidalCycles (needs only GHCi with Tidal, not SuperDirt):

```haskell
import Sound.Tidal.Context
:set -XOverloadedStrings
let target = Target {oName = "patina", oAddress = "127.0.0.1", oPort = 9000, oLatency = 0.2, oSchedule = Pre BundleStamp, oWindow = Nothing, oHandshake = False, oBusPort = Nothing}
let notes = OSC "/patina/play" $ ArgList [("midinote", Nothing), ("velocity", Just $ VF 0.8), ("delta", Just $ VF 0.2)]
let drums = OSC "/patina/drum" $ ArgList [("drum", Nothing), ("velocity", Just $ VF 0.9)]
patina <- startStream defaultConfig [(target, [notes, drums])]
streamReplace patina 1 $ midinote "45 [57 60.5] 52 <64 67>" # velocity 0.7
streamReplace patina 2 $ pS "drum" "BD CH SD [CH OH]"
```

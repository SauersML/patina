# Playing live

## The window

Once Patina is running, you'll see the GUI with various controls:

- Use the sliders to adjust volume, ADSR envelope parameters, filter, chorus, and reverb.
- Select different waveforms.
- Play notes using your whole computer keyboard: the Z row (with home-row sharps S D G H J) is the lower manual; the Q row runs from one octave up through `]`, with sharps on 2 3 5 6 7 9 0 and `=`. Arrow keys shift the octave.
- The right-hand cluster is the 909 pad grid, mirrored as glowing pads beside the on-screen keys: `,` kick, `.` snare, `/` clap on the bottom row; `K` closed hat, `L` open hat, `;` rim, `'` ghost snare above. Hold Shift for accent.
- Click or drag on the on-screen keyboard to play notes with your mouse — pads click too, with strike depth as velocity.
- Connect a MIDI keyboard (or enable the macOS IAC Driver for virtual MIDI).

## MIDI

Every automatable parameter answers to a controller, scaled exactly like
its on-screen knob (log where the knob is log). One chart, defined once in
`Param::from_cc`:

| CC | Parameter | CC | Parameter |
|----|-----------|----|-----------|
| 1 | mod wheel (vibrato) | 85/86 | osc 2 level / pitch |
| 5 | glide time | 87/88 | osc 3 level / pitch |
| 7 | volume | 89/90 | FM / ring |
| 64 | sustain pedal | 91/93/95 | reverb / chorus / spring |
| 71/74 | resonance / cutoff | 92/94 | tape wow / flutter |
| 72/73/75/79 | release / attack / decay / sustain | 102–111 | hpf, drive, saturation, key track, filter env (A/D/S/R), chorus rate |
| 76/77/78 | LFO rate / pitch / filter | 112–119 | chorus mode, waveforms, circuit, sync, tape drive/age |
| 8/9/10 | sampler gain / varispeed / pan | 17/18/19 | sampler start / attack / release |
| 3/4 | sampler cutoff / resonance | | |

Pitch bend is ±2 semitones; in a host it follows the range your controller sends (RPN 0). **Program change** switches factory patches, except on the drum channel (10).
Songs speak the same language — `automate bend`, `automate mod_wheel`, and
`automate pedal` work like any other parameter. The song's wheels and pedal are
not the player's: each works on its own notes, so the pitch wheel no longer
bends a song that plays along. Voices over OSC are the player's, singing too,
unless the song has a singing track.

### A track's sound on the keys

`patina --play x.song --keys growl` puts the keyboard, on screen, on the
computer or over MIDI, on the sound of the song's track `growl`: its patch or
instrument, strip, bus, duck and lanes, while the song plays and after it has
ended. The keys play a copy of the track, so a note of the song never ends a
held key, nor a key a note of the song. With `--keys growl,piano` they start on
`growl`, and the row at the top of the window chooses between the two and the
panel's own sound. A key that is down keeps the sound it began with.

- **Tracks**: synth voices, `additive`, `modal=`, `sample=`, `kit=909`, `guitar`, `violin=strad` (`guarneri`, `chamber`) and `piano`. A `string`, a plain `violin`, `viola`, `cello` or `contrabass` (one player or a section), a `plate`, the voice box, slices and buses can't be played yet; patina says why.
- **Velocity** reaches all of them. The **pedal** holds what you let go; a piano moves its dampers, and the song's piano has its own `pno_pedal` lane (one without a track's name moves every piano, the keys' too). The **pitch wheel** and the mod wheel reach synth voices, the pitch wheel samples too.
- **From other tracks** the keys take the duck, FM, filter FM and ring modulation, but no `feed_from=` and no `spec_from=`: those would be heard with no key down. A track that feeds itself does so on the keys as well.
- What keys and song do share: the ten voice cards of the live synth, so on a synth track a busy song can take a held key's card, or a key the song's.
- The keys are tuned to equal temperament, whatever the track's `tuning=`, and a guitar's `damp=` stays behind. The oscillator, filter and envelope knobs on the panel set the panel's own sound, not the track's; on a synth track they do move the notes that are sounding, until the next one.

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
| `/patina/panic` | | every note off, the pedal up, and whatever was waiting for its time forgotten |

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

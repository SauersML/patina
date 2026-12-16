# 🎹 Patina: An Analog Synth Simulator 🎛️

Patina is a realistic emulation of classic analog synthesizer sounds, built in Rust —
a Moog-inspired ladder filter feeding a Juno-style chorus, with a scriptable song
format for programmatic playback and parameter automation.

## ✨ Features

- 🎚️ 3-oscillator unison per voice built the 901B way: one bandlimited saw core with triangle folded from it, sine as a transistor-rounded triangle, pulse from a comparator with per-unit duty error — at the service manual's (non-normalized) output levels, with correlated bank drift
- 🌫️ One shared transistor noise source distributed into every voice (903A/Juno architecture)
- 🌊 Global LFO after the variable-rate-integrator patent (US 3,943,456): shape morphs saw→triangle→ramp, driving vibrato (in CV space), filter wobble, and PWM on every voice together
- 🛝 Glide per US 3,991,645: the keyboard CV lags through an RC before the exponential converter, so portamento settles exponentially in octave space — the authentic Minimoog/303 swoop
- 📊 Analog-style exponential ADSR amplitude envelope
- 🎯 Dedicated filter envelope (±5 octaves), velocity-to-filter, and keyboard tracking
- 🔊 Polyphonic voices with age-based stealing; the STEREO knob fans successive notes across the field the way a rotating assigner over pan-potted voice cards does (Oberheim-style), so chords spread and balance while a held note never moves. `spread_mode 1` sets the cards' pans in a fan from the center instead (slot 0 in the middle, then right and left a quarter of the way out per pair) and gives each note the lowest slot its track's held notes leave free, so a chord struck low to high spreads from its bass, its upper voices widest, the same way every time; `spread_card=` starts a part further out on the fan
- 🎛️ Moog-inspired ladder filter: 4 tanh stages, 2× oversampled, resonance to self-oscillation, drive, saturation, transistor mismatch, thermal drift
- 🧈 Per-sample parameter smoothing — no zipper noise under automation
- 🌀 Juno-style chorus (modes I–IV), stereo reverb, a 905-style dual-spring reverb (dispersive, fixed mechanical decay, wet/dry only), and a physically-modeled cassette tape stage (wow, flutter, saturation, age)
- 🗜️ A mix-bus "glue" compressor modeled on the SSL 4000 G-series centre-section bus compressor, printing to the tape: feed-forward, stereo-linked, a Blackmer (dbx 202-family) VCA with its real even-order colour, a log-converter soft knee, a ratio switch (2/4/10:1; a song or patch sets any ratio from 1 to 20:1), attack (0.1–30 ms) and release (0.1–1.2 s) switches with a dual-time-constant program-dependent AUTO, make-up, parallel mix, a sidechain high-pass, and a moving-coil gain-reduction meter on the panel. Out by default — and out means bit-identical (`comp_in`, `comp_threshold`, … in songs and patches)
- 🥁 A TR-909 rhythm section built from the service-manual circuits — swept bridged-T kick with click path and waveshaper, twin-shell snare with snappy noise, three-mode rim knock, flam-envelope clap, three toms modelled as drum skins that tighten as they swing, and a no-samples hi-hat (six-oscillator metal bank through the 909's swept high-pass and choke VCAs), with a modelled ride and crash whose energy climbs from low modes to high ones, so a hard crash swells and a roll opens up — living on the same volt bus, effects, and power rail as the keyboard voices. Modern range extensions: kick DRIVE from clean sub to full grit, SWEEP depth, rumble-length decays, and an antialiased bus drive. Triggered from drum tracks in songs (`track beat kit=909` with `BD SD RS CP CH OH LT MT HT CR RD RB CX`, where `RB` is the ride's bell and `CX` a hand that grabs the crash; every kit track is a board of its own), MIDI channel 10 (GM map), pads on the panel, or the plugin
- 🗣️ A voice box: a Klatt-style formant speech synthesizer (glottal pulse + cascade resonators, ARPAbet phonemes) driving a 20-band channel vocoder whose carrier is the synth's own voices, with a VSM-201-style voiced/unvoiced switch that snaps the carrier to noise on consonant frames so words stay legible. Two circuits on the mode switch: the '97 DigiTech Talker "TalkBox" voicing (tube-choked lows, honky mids, instant articulation, amp grit) and a full-range studio board. Lyrics ride the notes in songs (`track choir vox`, `[A2 E3 A3]:2=HH-EH-L-OW`) with per-phoneme duration and dynamics; `wav=` feeds any recorded voice through the same circuit, and `patina --say "HH-AH-L-OW"` speaks from the command line
- 📼 A tape-deck sampler: any WAV becomes an instrument on the keys (`track keys sample=tape.wav`) — band-limited windowed-sinc playback (Kaiser β=8.6, kernel stretched by the read speed so varispeed doesn't alias in *either* direction), sustain loops with equal-power crossfades (a Mellotron whose tape never runs out), `chop=N` slice pads mapped chromatically (the MPC workflow), resampling (`bounce NAME from A..B` renders a span of the song to a reel that `sample=@NAME` plays) with `slice=N` slice tracks whose tokens pick slices (`3 3 7 0r`, each with its own reverse, transposition by resample or by `stretch`, gain and pan), `beats=N` tempo-fitting (break-matching solved at parse), a per-slot resonant ZDF lowpass (the SP/Akai filter-sweep sound), vintage converter emulation (`bits=12 rate=26040` is the SP-1200: band-limited decimation at load, truncation, and a zero-order-hold DAC whose imaging spray is the point), reverse transport, gate/one-shot modes, per-note choke (`mono`), and a live-automatable transport: `smp_pitch` is a varispeed knob (tape-stops on demand), `smp_start` scrubs the needle-drop, `smp_cutoff`/`smp_res` sweep the filter, `smp_gain`/`smp_pan`/`smp_attack`/`smp_release` reshape it mid-song. The heads mix onto the same volt bus as everything else — sampler playback sags the power rail, runs through the fuzz/spring/reverb/chorus/tape chain, and bends with the pitch wheel
- 🥊 Kick-bass on any voice: a per-note pitch envelope (start, time, curve) diving onto the note, key sync, and an antialiased drive stage (tanh, clip, wavefolder) ahead of the ladder as post-filter; plus a seven-saw supersaw bank and a filtered noise oscillator per card for walls and risers
- 🎤 Vocal tuning, Melodyne-style, written in the song: a recorded take (`track lead vocal=take.wav at=8 scale=A:minor`) is tracked (pYIN), cut into notes with a pitch center, drift and vibrato each, and re-pitched and re-timed note by note on its own glottal periods (TD-PSOLA), so the throat, vibrato, slides and breaths stay; `tune lead 3 pitch=E4 drift=0.3` edits one note, and `patina tune` reads back the notes and checks the result
- 🫦 Note bends (`C4:2>G3` glides to the target over the note), and the throat: pitch-synchronous grains that move a voice's formants apart from its pitch, so a sampled voice drops an octave without turning into a monster (`formant`, `smp_formant`, `vox_formant`)
- 💥 Glitch inserts on any track, any bus or the whole mix: beat repeat from 1/8 to 1/64 that can halve itself into a roll, reverse in note slices, and a tape stop with a curve (`stutter`, `stutter_halve`, `reverse`, `tape_stop`, `tape_stop_curve`)
- 🌀 Generative automation lanes: `{expr}` segments of time at control rate, with noise, step sequences and chaotic systems (Lorenz, Rössler, logistic and Hénon maps, a Kuramoto swarm of coupled oscillators, a double pendulum)
- 🔀 Audio-rate cross-modulation between tracks: any track's signal as another's FM, filter FM or ring modulator, and routed feedback loops between tracks through a delay, a tone filter and a safety limiter (`fm_from=`, `filter_fm_from=`, `ringmod_from=`, `feed_from=`)
- 🎹 A modelled grand piano (`track pno piano`, `piano=felt`): felt hammers solved against coupled unison strings on a modal soundboard, sustain pedal with half-pedalling, sympathetic strings, una corda and stretch tuning, no samples
- 〰️ An additive voice: up to 512 sine partials a note, each with its own ratio, amplitude and pan (a `partials` table), shaped by click-free lanes for tilt, odd/even balance, inharmonic stretch, detune spread, a moving comb and a stereo fan (`track pad additive`, `add_tilt`, `add_comb_phase`, ...)
- 📐 Free tuning: notes in cents or Hz (`A4+13.7c`, `220hz`) and tuning tables a track plays in (`tuning=just`, `edo19`, `bp`, `cents=` and `ratios=` lists, Scala `.scl` files)
- 🌾 A granular engine on any track, the whole mix bus, or a send bus any tracks feed: a live capture buffer played back as a cloud of grains with size, density, position, pitch and pan scatter, a pitch set, freeze and reverse probability (`gran`, `gran_size`, `gran_pitches=`, `gran_send=`, a `grains` line, ...)
- 🌈 Spectral inserts on any track or the mix bus: freeze, blur, frequency shift and pitch shift, spectral gate and tilt, and a morph that crossfades one track's spectrum into another's (`spec_freeze`, `spec_morph` with `spec_from=`, ...)
- 🎧 Binaural placement on any track, for headphones: azimuth, elevation and distance around a modelled head (a spherical head with pinna and shoulder echoes, generated, no measured dataset), motion paths, and the Doppler bend of a moving source (`azimuth`, `distance`, `orbit`, `pos_x`, `doppler`, ...)
- 🔔 Bodies: any track or the whole mix bus heard inside a wine glass, a steel box, a wooden crate, a tube, a room, a hall or a cathedral, by convolution with impulse responses generated from each body's physics, and morphs from one body into another (`body=glass..cathedral`, `body_morph`)
- 🎬 [None of Them Knows](films): five films whose music is patina and whose pictures are x86-64 assembly
- 🖥️ Studio-hardware GUI: knobs, ADSR graph, live oscilloscope, keys that light from the engine's real voice state
- ⌨️ QWERTY keyboard input · 🖱️ click-and-drag keys · 🎹 MIDI input · 📡 OSC input
- 📜 Text-based song files with per-track sequencing and full parameter automation

## 🚀 Getting Started

### Prerequisites

- Rust (latest stable version)

### Installation

1. Clone the repository:
   ```
   git clone https://github.com/SauersML/patina.git
   cd patina
   ```

2. Build and run:
   ```
   cargo run --release
   ```

3. Or play a song file:
   ```
   cargo run --release            # opens the live synth, silent until played
   cargo run --release -- --play songs/ferris-wheel.song
   cargo run --release -- --play file.mid --patch ember --render out.wav   # MIDI file, every melodic channel on patches/ember.patch (Init if omitted)
   ```

### The app from a release

Without Rust and without a DAW: download the app for your system from the
[releases](https://github.com/SauersML/patina/releases), unpack it and open it.
It is silent until you play, on the keys in its window or on a MIDI keyboard.

**There is no release yet.** Until there is, the newest green
[build of main](https://github.com/SauersML/patina/actions/workflows/build.yml?query=branch%3Amain+is%3Asuccess)
has the same files under "Artifacts", for anybody signed in to GitHub.

- **macOS** (11 or newer, Apple Silicon and Intel), `Patina-app-macos.zip`. **The first start
  is refused:** "Apple could not verify “Patina” is free of malware that may
  harm your Mac or compromise your privacy." macOS says this about every
  download that Apple has not checked, and Patina has no Apple developer
  account to have it checked with. If you trust this repository, click
  **Done**, not "Move to Trash", then open System Settings > Privacy &
  Security, scroll down to Security and click **Open Anyway**. macOS asks once
  more, and from then on Patina opens like any other app (Apple's
  [explanation](https://support.apple.com/en-us/102445)).
- **Windows**, `Patina-app-windows.zip`. Windows may warn that it doesn't know
  the app: **More info**, then **Run anyway**. It is built and plays into a file
  on a Windows machine, but nobody has opened its window there yet.
- **Linux**, `Patina-app-linux.tar.gz`: Ubuntu 24.04 or as new (glibc 2.39).
  Without a desktop, install ALSA's library first, even for rendering into a
  file: `sudo apt install libasound2t64`.

## 🔌 Plugins

The same engine ships as a plugin for every major host, all three front ends
driven by one shared parameter table (`src/host_params.rs`):

- **CLAP / VST3** — `cargo xtask bundle patina --release --no-default-features --features plugin`
- **Audio Unit (Logic Pro, GarageBand)** — a native AUv2 MusicDevice written
  directly against the AudioComponent ABI, no wrapper frameworks:
  `scripts/bundle-au.sh --validate` builds `Patina.component`, installs it to
  `~/Library/Audio/Plug-Ins/Components`, and runs Apple's `auval` suite
  against it. In Logic, it appears as an instrument under
  **Sauers → Patina**; keyboard voices on any MIDI channel, the 909 board on
  channel 10, and every knob automatable with Logic's parameter curves. It
  carries the **same panel as the standalone app** — the exact knobs, glass,
  and glyphs — software-rendered (`src/editor.rs`, `src/raster.rs`) and
  vended as a CocoaUI view (`src/au/cocoa.rs`) that survives Logic's
  out-of-process view host by drawing through AppKit's `drawRect:` cycle.
  Build with `--no-default-features --features au`. To try a change next to an
  installed Patina, put `PATINA_TEST=1` in front of the script: that builds
  **Patina Test**, which Logic treats as a plug-in of its own.

On macOS the git hooks install all three automatically after every commit
(`scripts/install-plugins.sh`).

### Installing the Audio Unit from a release

1. Download `Patina-AudioUnit-macos.zip` and unzip it.
2. In the Finder, choose Go > Go to Folder, enter
   `~/Library/Audio/Plug-Ins/Components`, and move `Patina.component` there.
3. Open Logic. Patina is under **Sauers → Patina** in the list of instruments.

**macOS will probably refuse it at first.** Patina is not signed with an Apple
developer certificate and Apple has not checked it (notarization), and macOS
expects both of a downloaded plug-in. If you trust this repository, Apple's way
to allow it is:

1. Let Logic try to load it, and close the warning without moving Patina to the
   Trash.
2. Within about an hour, open System Settings > Privacy & Security, scroll down
   to Security and click **Open Anyway** (Apple's
   [instructions](https://support.apple.com/guide/mac-help/mh40616/mac) and
   [what the warnings mean](https://support.apple.com/en-us/102445)).
3. In Logic, open Settings > Plug-in Manager, select Patina and click **Reset &
   Rescan Selection**.

Apple describes that button for apps, and people report that it does not always
appear for plug-ins. We have not tried it. The way without a warning is to build
the plugin on your own Mac with `scripts/bundle-au.sh`: macOS makes these checks
on downloads. The CLAP and VST3 from a release are not signed by a known
developer either.

## 🎚️ Patches

The strip at the top of the panel holds the factory bank (US 3,981,218 style — one click retunes every block at once, live, even under held notes, and every patch lands over Init so nothing leaks from the last one): **Init · Ember · Tidewater · Glasswing · Sea of Dials · Aurora · Vellum · Choir · Thunder · Lantern · Tears · Fathom · Warehouse** — sustained, dimensional voices, level-matched to −20 LUFS, each with its own keyboard register. Init is one dry sawtooth with every effect out, and it is also every control's reset position and every plugin parameter's default. `SAVE` snapshots every control to `patches/user-N.patch` (a Mac app opened from the Finder: to `patches` in the `Patina` folder it makes in your Music folder) — plain text, same parameter names as song automation, edit at will.

## 🎛️ Usage

Once Patina is running, you'll see the GUI with various controls:

- Use the sliders to adjust volume, ADSR envelope parameters, filter, chorus, and reverb.
- Select different waveforms.
- Play notes using your whole computer keyboard: the Z row (with home-row sharps S D G H J) is the lower manual; the Q row runs from one octave up through `]`, with sharps on 2 3 5 6 7 9 0 and `=`. Arrow keys shift the octave.
- The right-hand cluster is the 909 pad grid, mirrored as glowing pads beside the on-screen keys: `,` kick, `.` snare, `/` clap on the bottom row; `K` closed hat, `L` open hat, `;` rim, `'` ghost snare above. Hold Shift for accent.
- Click or drag on the on-screen keyboard to play notes with your mouse — pads click too, with strike depth as velocity.
- Connect a MIDI keyboard (or enable the macOS IAC Driver for virtual MIDI).

## 🎹 MIDI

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

## 📡 OSC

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

## 📜 Song files

`patina --play <file>` plays a plain-text song. Tracks run in parallel;
`#` starts a comment. Full reference at the top of `src/song.rs`.

```
bpm 100
gate 0.85                      # note separation: (1-gate) of the note, capped at 80 ms
section CH1 16..32             # name a beat range: `>CH1` / `>CH1.end` seek to it (or in bars: m5..m9)

track lead vel=0.9 len=0.5     # default velocity and duration (beats)
E5:1 D5 C5 | [C4 E4 G4]:2@0.6 R:2

automate cutoff                # ramp any parameter through breakpoints
500 7000:16@exp R:8 600:8@smooth

automate vox_mode: 1 during CH1 base 0   # one-line section automation
```

- **Notes**: names (`C4`, `F#3`, `Eb5`, with C4 = MIDI 60) or raw MIDI numbers; `[..]` for chords; `R` or `.` for rests (a rest of 1e-6 beats or less, like a generator's `R:0`, is nothing); `:beats` duration; `@vel` velocity; `|` bar lines (for the reader; checked if the song has a `meter`); `>16` as a token of its own seeks the lane to beat 16, forwards or back, on every kind of track and lane alike (`->16` is not a seek; its error says to write `>16`).
- **Phrases**: `phrase riff len=0.5` names the tokens on the lines under it, and any note track plays them by name among its own: `riff riff+5 (riff-12@0.6)x2 C5:2`. `+5` / `-5` moves the notes by semitones, `*2` makes the phrase twice as long, `@0.6` scales its velocities, in any order. `vel=` and `len=` on the `phrase` line are its own defaults (else the track's). A phrase may play phrases defined above it and holds no `>` seek. On a kit it takes `*` and `@`; guitar, violin and slice tracks play it as written. A lane plays phrases too: `phrase breathe` over `400 2000:2@smooth 400:2@smooth`, then `automate pad.cutoff` and `(breathe)x3 breathe*2` (only `*` there: it slows breakpoints down, while an `{expression}` keeps its speed and runs longer).
- **Note bends**: `>target` makes a note glide from its own pitch to the target over its held length, then hold it: `C4:2>G3` (or `C4>G3:2`), `A1:4>-12` (signed semitones, fractions allowed), `[C4 E4 G4]:2>+2` (the whole chord), `[C4>D4 G4]:2` (one chord note). `automate <track>.bend_curve` (−1..1) shapes the glide: 0 is a straight line in pitch, positive moves early and settles, negative holds and falls late. Synth, vox (the carrier), sampler and instrument tracks bend.
- **Swing**: `swing=0.6` on a track line plays every second sixteenth late: the first of each pair gets 60 % of the eighth they share. 0.5 is straight, 0.667 a triplet shuffle, and under 0.5 they come early (0.4 to 0.8). Notes that start anywhere else stay where they are. It works on every kind of note track.
- **Automation**: `automate <param>` starts a curve track. The first token is the starting value; `V:D@shape` ramps to `V` over `D` beats; `R:D` holds. Shapes: `lin`, `exp` (geometric — right for frequencies), `log`, `smooth`, `step`.
- **Set**: `set reverb_wet=0.2 tape_age=0.3 lead.cutoff=900` turns knobs that stay put, any number on a line: each is a lane with one value, so a lane written after it takes over. A track's knobs need its `track` line first.
- **Phasing**: `automate <track>.phase` moves one track's notes off where they are written, in beats: a note written at beat `b` plays at `b + phase(b)` (negative = ahead). A linear ramp is a constant-rate drift and a hold is a lock, so `0 R:96 -0.5:36 R:96` is one Reich phase step: one eighth ahead over six 6-beat figures, then locked. Only that track's notes move (their bends and lyrics with them); automation stays on the song clock. A ramp that falls one beat per beat or faster is refused (the track would stop, then run backwards). `songs/tessera.song` is the demo.
- **Generative lanes**: `{expr}:D` in any lane follows an expression for D beats at control rate (128 steps a beat, fine enough that fast lanes leave no zipper; `{expr}:D@N` takes N steps), and `{expr}` alone runs to the end of the song. It can open a lane or follow any token, and the next token starts from its last value. An expression reads the clock — `t` (seconds, through the tempo lane), `b` (beats), `s` (beats into the segment), `p` (0..1 through it), `v` (the lane's value where it began) — with `+ - * / % ^`, comparisons, `&& || !`, `c ? a : b`, the usual math (`sin cos exp log sqrt abs floor round min max clamp mix pow smoothstep snap mtof db` …), cycle shapes one period a unit (`sine tri saw square`), `step(x)`, `seq(i, a, b, …)` (a step sequence), `noise(x[,seed])` (smooth) and `rand(x[,seed])` (a new 0..1 each integer), and chaotic systems as pure functions of their time argument: `lorenz(time[,axis,rho,sigma,beta])`, `rossler(time[,axis,a,b,c])`, `logistic(n, r[,x0])` (period doubling from r = 3, chaos past 3.57; a map swept slowly through a doubling lingers on the old cycle, since nothing nudges it off, so step `r` for clean regimes), `henon(n[,axis,a,b])`, `kuramoto(time, k[,which,n,spread])` (n coupled oscillators: their mean field, their coherence with `which=-1`, or one of them) and `pendulum(time[,axis,damping])` (a double pendulum). `automate x: {expr} during CH1` runs it through each section. The tempo and phase lanes take expressions of `b` with a duration (not `t`, since they lay out the clock and the song's end); a phase expression is held to the phase ramp rule.
  ```
  automate pad.cutoff
  800 {2000 + 1500 * lorenz(t / 2)}:32 R:4 600:4@exp
  automate bass.filter_env
  {2 * logistic(b * 4, seq(b / 8, 2.8, 3.2, 3.5, 3.9))}:32   # 1, 2, 4 values, then chaos
  automate lead.pan
  {kuramoto(t, 2 + 6 * p, 3)}              # one voice of a swarm falling into step
  ```
  A value that holds across steps (a `seq`, a stepped map) sends one event, not many, and every jump lands through the engine's knob smoothing, so stepped and chaotic lanes move without clicks. Demo: `songs/generative.song` (a Kuramoto swarm panning three arpeggios into step and apart, an acid line on the logistic map's period doubling, hats accented by the map's chaos, a bell FM'd through a double pendulum).
- **Parameters**: `patina --params` prints the complete chart — every automatable name with its range, taper, and MIDI CC, straight from the single source-of-truth table in `src/song/params.rs` (`param_table!`). Highlights: `waveform` (0–3), `vox_mode` (0 TalkBox / 1 vocoder / 2 Talker / 3 spectral), `vox_level` (0–2: the band vocoder's per-band tanh caps its own level, so post-makeup headroom is the only push), `chorus_mode` (0–4), the 909's `bd_*`/`sd_*`/`hh_*` knobs (per kit track via `automate <track>.hh_tune`, or unscoped to every kit), and the tape deck's `smp_*` transport (per sampler track via `automate <track>.smp_pitch`, or global to all slots).
- **Mixer strips**: every track owns a desk channel. On the track line or as a lane (`automate bass.gain`): `gain=` (linear 0–4: 0 mutes, 2 is +6 dB, 4 is +12 dB), `pan=`, the sends (`reverb_send=` `spring_send=` `chorus_send=` `echo_send=`), and in signal order:
  - **Worn tape** `wow=` `flutter=` `age=` `hiss=` (0–1, 0 = out): the cheap cassette this one part was recorded on, while the rest of the song stays steady. `wow` is a slow, irregular drift of the pitch (15 cents rms at 1, and in proportion below) with a small slip every ten seconds or so, `flutter` the fast shiver, `age` takes the treble first (8 kHz is down 6 dB at 0.4 and 15 dB at 1) and drops out for a moment now and then, `hiss` rises and falls with the part and stops when it does. Every track has a machine of its own and no two drift alike; `bus old tracks=pad,piano wow=0.4 age=0.3 reverb_send=0.3` puts both on the same one (give the bus the sends: a track's own leave before its bus's tape). It comes before the track's EQ and drive; for a tape after them, put it on a bus. The part stays on the beat: its notes go out early by as much as the tape is late (13 ms at `wow=0.4 flutter=0.3`, 27 at most), so only a note on the song's very first beat comes late, and a short rest at the start avoids that. Played by hand (`--keys`), the track comes without its wow and flutter, so that it answers at once (unless its bus has a tape: that one stays). What hears the track before its tape hears it early by the same amount: a track ducked by a taped drum (`duck_from=`), a string it excites (`excite=`). And what modulates a taped track (`fm_from=`, `filter_fm_from=`, `ringmod_from=`, `feed_from=`) reaches it that much late. The master's `tape_*` is the whole mix's machine.
  - **EQ** `eq_low=` `eq_mid=` `eq_high=` (dB, 0 = out) at `eq_low_freq=` (100 Hz) `eq_mid_freq=` (1 kHz, `eq_mid_q=` 0.7) `eq_high_freq=` (8 kHz) — low shelf, peak, high shelf.
  - **Drive** `dist=` (0–1, 0 = out) through `dist_mode=` 0 tanh · 1 hard clip · 2 foldback (all three antialiased) · 3 bitcrush (16 → 2 bits) · 4 sample-rate reduce (down 7 octaves), blended by `dist_mix=`. The shapers drive up to +36 dB and give half of it back, so they thicken rather than just get louder: a −9 dBFS supersaw chord at `dist=0.5` (tanh) loses 2.3 dB of peak, gains 4.4 dB of RMS, and its crest goes from 14.4 to 7.7 dB. The two lo-fi modes keep the level. The EQ, drive and compressor hear the whole track (a chord, not each note), once a sample.
  - **Three bands** `ott=` (0–1, 0 = out), what producers call OTT, makes a sound dense and bright. It splits the track into lows, mids and highs (at 240 Hz and 1.9 kHz) and pulls each of them towards the same level: what is loud comes down, what is soft comes up, by 12 dB at most. At 0.5 the distance between loud and soft is halved. A soft track gets much louder this way, so set its `gain=` once `ott=` is in; hiss over about −70 dBFS comes up too. The start of a sound is through before its band has come down, so drums get sharper: at 0.5 the peaks of kicks, snares and toms come up by 2 to 3 dB and those of hats by about 6. A saw starts at most 3 dB over the level it settles at, but up to 10 dB over it, for up to 20 ms, when it follows a note 20 dB softer. It sits after `dist=` and ahead of the fader and the duck.
  - **Filter** `flt_cutoff=` (Hz) puts it in, with `flt_mode=` 0 low-pass · 1 band-pass · 2 high-pass, or 3 · 4 · 5 for the same three at half the slope, `flt_q=` (0.5–20: 0.707 is flat, more rings at the cutoff), `flt_drive=` (0–1, saturates what goes in) and `flt_mix=` (0 = out). A patch's `cutoff` filters each note, this one the whole track after its drive, drums and recordings too: `automate drums.flt_cutoff`.
  - **Fader**, times the **duck** and the **shaper**. `duck=` (depth 0–1: 0.5 = −6 dB) dips the strip on every kick, or on the notes of one track with `duck_from=kick` (`duck_from=beat.BD` keys off one drum voice, or one note, of a track), on several of them at once, each with its share of `duck=` (`duck_from=kick.BD,kick.SD@0.6`: the snare dips 0.6 as far as the kick, however hard either is struck, and the deeper dip counts at every moment), on the audio of one track with `duck_from=loop.onset` (an onset detector on its raw output: a fast peak follower jumping 6 dB over a 100 ms one, above −50 dBFS, at most one per 40 ms; a `gain=0` track or a bus keys it too), or on a list of beats with `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end` (beats, sections, and `A..B/step` ranges up to B; a listed strip skips the kick unless `duck_from=` asks), shaped by `duck_attack=` `duck_hold=` `duck_release=` (seconds). `shape=` is a tempo-synced volume shaper: a curve (`pump` `saw` `ramp` `sine` `square` `tri`, one beat per cycle) or a trance gate (`shape=x.x.xx.x`: `x` open, `.` shut, `0`–`9` ninths, a sixteenth per step), with `shape_beats=` (cycle length), `shape_depth=` and `shape_smooth=` (step edges, seconds).
  - **Stereo image** `stereo=` (0–2, 1 = as it is): under 1 narrows the track toward mono (0 = mono), over 1 widens it, a mono source too: the side gains the track's own mid through a chain of all-passes, so at 2 the speakers are uncorrelated and equally loud while the mono sum stays exactly the mid. It sits after the compressor and before the pan and the sends. `mono_below=` (Hz, 0 = out) keeps everything under a frequency in the middle: the difference between the speakers falls off there by 12 dB an octave, and the mono sum stays as it was. `stereo=1.5 mono_below=150` widens a bass and leaves its lowest octaves mono.
  - **Compressor** `comp=` (threshold dBFS, 0 = out; 4:1, 0.1 ms, auto release, auto make-up), voiced by the bus compressor's own knobs on the strip: `comp_ratio=` `comp_attack=` `comp_release=` `comp_makeup=` `comp_mix=` `comp_sc_hpf=` (`automate drums.comp_ratio`; unscoped they turn the bus compressor). `comp_ratio` is the ratio itself, N:1 from 1 to 20 (`comp_ratio=6` is 6:1; the panel's switch has 2, 4 and 10). Before dd3d1c8 (11-05) it was the switch's position: 0 = 2:1, 1 = 4:1, 2 or more = 10:1. To convert an old song or patch, write 2 for 0, 4 for 1 and 10 for 2 or more, in `comp_ratio=` options and `automate comp_ratio` lanes alike; unconverted, an old 1 plays 1:1, a 2 plays 2:1, a 4 plays 4:1, and a 0 clamps to 1 with a warning.
  ```
  track kick kit=909
  track bass patch=deepsine gain=1.6 duck=0.7 duck_from=kick duck_hold=0.05 duck_release=0.12
  track pad patch=aurora shape=x.x.xx.x. shape_depth=0.9 eq_low=-6 eq_high=3
  track drums kit=909 dist=0.4 dist_mode=1 comp=-18 comp_ratio=6
  ```
- **Cross-modulation**: one track's signal drives another at audio rate. The route sits on the track it drives and names its source (any track, anywhere in the song, itself included); every depth is a lane (`automate lead.fm`):
  - `fm_from=SRC fm=` linear FM: the track's oscillators run at f0·(1 + fm·m), m being SRC's signal (1 = 0 dBFS). A sine of level A at f_m puts sidebands at f0 ± k·f_m with Bessel amplitudes J_k(fm·A·f0/f_m); the frequency stops at 0 Hz (no through-zero).
  - `filter_fm_from=SRC filter_fm=` the cutoff moves `filter_fm` octaves (−8..8) per unit of m.
  - `ringmod_from=SRC ringmod=` the track times (1 − d + d·m): 1 is a ring modulator (the carrier is gone, f ± f_m are left), 0.5 is AM.
  - `feed_from=SRC feed=` routed feedback: SRC's signal comes into this track's strip ahead of its glitch, EQ and drive, through `feed_time=` (delay, 0–2 s), `feed_tone=` (lowpass Hz, 20000 = open), a DC blocker, the gain `feed=` (0–2) and a safety limiter at `feed_limit=` (dBFS, default −6). The limiter is a saturator, as a real feedback loop's amplifier is: untouched below its knee (4.4 dB under the ceiling), a smooth shoulder above it, run 2x oversampled so a saturated loop's harmonics don't fold back and circulate, behind a gain rider that keeps it from being driven past the ceiling however high `feed=` goes. A loop (a track feeding itself, or two tracks each other) with gain over 1 settles into a steady tone just under the ceiling and never passes it; tune a loop to a note's period and only that note's harmonics ring (the loop runs a sample or two longer than its `feed_time`: the route reads a sample late and the tone filter lags).

  Sound: an FM'd synth card runs its oscillators 4x oversampled and the ring modulator multiplies at 2x, so neither folds its sidebands back off Nyquist (a sawtooth swept 0–2x by FM: the folded lines about 65 dB under the true ones, against about 40 at the base rate; a ring modulator's sum tones above 29 kHz filtered instead of folding); every depth, the feed's tone and its ceiling glide over 20 ms, and `feed_time` glides like tape. FM and filter FM need a synth, vox (its carrier) or sampler track; ring and feed work on every track. The source is SRC's strip after its inserts and before its fader, so `gain=0` silences a modulator you only want to hear through the track it drives, and a track with no notes can take a feed as an effects bus. Routes read their sources one sample late, so any graph runs in one pass whatever the track order, and stems keep every route.
  ```
  track mod patch=deepsine gain=0                  # heard only through lead
  track lead fm_from=mod fm=3 ringmod_from=mod ringmod=0.2
  track loop feed_from=loop feed=1.2 feed_time=0.0023 feed_tone=3000 dist=0.3
  ```
  Demo: `songs/cross-mod.song` (a wire ringing on its own feedback, a bass filter driven by the kick, an FM bell, a ring-modulated pad, two leads feeding each other).
- **Master**: `automate limit` sets a look-ahead brickwall limiter's threshold (dBFS, 0 = out — the mix comes up by −threshold and is held under `limit_ceiling`, default −1 dBFS, released over `limit_release` seconds); `automate clip` drives a soft-knee clipper into the same ceiling first (dB, 0 = out). Engaged, this stage replaces the engine's tanh soft limit, so the ceiling is the bounce's true peak, and a song that limits or clips anywhere runs it from the downbeat. The threshold is absolute, so how much it takes off depends on how hot the raw mix runs (a normalized bounce prints it: `Normalized: peak 0.447`, about −7 dBFS): the loudest peak loses about raw peak − threshold − ceiling dB. On a dense 128 bpm loop with a −7 dBFS raw peak and 15.6 dB crest: `limit -12` gives 11.9 dB crest, `limit -16` 9.6, `limit -20` 8.3, and `clip 8` with `limit -12` 8.2 (−7.8 LUFS).
- **Range warnings**: a value the loader has to clamp is reported, one line each, at load: any parameter outside its range (`patina --params`) on a track line, in a lane, a `during` block or a `patch=` file, and the gate, `vel=`, a note's `@` velocity and the sampler's options. `warning: line 12: gain 6 clamped to 4`.
- **Kits**: `kit=break` is a small acoustic kit, dry and close, for breaks: `BD` `SD` `CH` `OH` `RD` and `CR` (or `CC`), where a quiet hit is a ghost note (more wires, less stick) and no two hits are alike; `br_room` is the air all its drums share, `br_dust` the dirt of an old tape and sampler. `dr_kit` 0/1 switches a board between the 909 and it live, on the panel, in a patch or on a lane. Every `track NAME kit=909` is a 909 board of its own on its own channel, so two kit tracks can carry different tuning, decay, pan, level, track compressor and sends, and each gets its own stem. `automate NAME.sd_tune` (any `bd_`/`sd_`/`rs_`/`cp_`/`hh_`/`ch_`/`oh_`/`tm_`/`dr_` knob, and `lt_tune` `mt_tune` `ht_tune`, the toms' tuning in semitones from E2, A2 and D3) turns that track's board alone; the six voice levels (`bd_level` `sd_level` `rs_level` `cp_level` `tm_level` `hh_level`) are linear gains to 4 (+12 dB over the panel's full level of 1) from a song, `hh_level` to 16 (+24 dB), while a MIDI CC or plugin knob still sweeps the stock 0–1 (a closed hat is a short burst of high noise, so its peak says little about how loud it sounds: at the default `hh_level` 0.7 its hit carries about 28 dB less K-weighted energy than a default kick, at 4 about 13 dB less though it peaks only 1 dB under, and at 16 it is within about 1 dB of the kick); unscoped, a drum knob turns every board. `kit=OTHER` plays the board of an earlier kit track `OTHER` instead (one machine, strip and stem; its closed hat still chokes the other track's open hat).
- **Drum grids**: on a kit track, a row per drum and a character per sixteenth. The rows of a bar play together, and `|` starts the next bar:
  ```
  track beat kit=909
  BD=x...
  SD=....6..2....6...
  HH@0.4=x5x5'x5o.'x5x5'x5x5
  |
  ```
  `x` is a hit at the track's `vel=`, `X` an accent at full velocity (with `vel=0.9` that is hardly louder: lower `vel=`, or write the softer hits as digits), `1`–`9` a hit at that many ninths of full, `.` a gap, `o` and `O` an open hat in an `HH=` row (it rings through the gaps until the next hit closes it). `'` takes no time and only groups a long row. `HH@0.4=` scales the whole row. A row shorter than the bar repeats if it fits a whole number of times, so `BD=x...` is four on the floor. `grid=0.5` on the track line makes a step an eighth (a phrase's rows are sixteenths unless its own line has `grid=`: the track's doesn't reach into it), `SD:4=x..x..x..x..` spreads a row over 4 beats (triplets), and `RS=5/16+2` is five hits as evenly as they go over 16 steps, two steps later. A group or a phrase is a bar of its own each time it plays: `(BD=x... SD=..6.)x4`. A grid stands for the notes you would have typed, mixes with them, and swings with `swing=`; what would play wrong (the same row twice in a bar, 15 steps against 16, one drum hit twice at once) is an error.
- **Bars**: `m17` is the start of bar 17 wherever a beat goes: `>m17`, `section CH1 m17..m33`, `duck_at=m5..m9`, `--range m17..m25`. Any place takes beats on top: `>m17+2`, `>CH1-1` for a pickup. `meter 7/8` sets the meter and `meter 4/4 from m9` changes it; without a `meter` line bars count in 4/4, so `>m17` works in any song; a beat stays a quarter note, so a bar of 7/8 is 3.5 beats. In a song with a `meter` line, a `|` that is not on a bar line is reported, once per track.
- **Sections**: `section NAME A..B` names a beat range. `>NAME` / `>NAME.end` seek any track there, and `automate <param>: <value> during NAME,NAME2 [base <b>]` brackets sections without hand-done beat arithmetic.
- **Bounces**: `--play x.song --render out.wav` (add `--no-normalize` to keep the engine's exact gain; peak/RMS/LUFS are reported either way). `--lufs -14` writes a finished master instead of a peak-normalized mix: turned up into the look-ahead limiter until it reads -14 LUFS (any loudness from -40 to -5), its true peak held at -1 dBTP, with a line saying how much the limiter had to take off. -14 is the level Spotify plays at; for louder masters they advise a true peak under -2 dBTP, which patina does not do for you. The limiter takes at most 12 dB off a peak, and a mix that would need more gets as near as that allows, and a warning. 12 is where patina stops, not a recommendation: how much limiting a song can take is for your ears, and the printed figure is the one to watch. It works with `--say` too. `--render-stems <dir>` writes each track through the full engine, un-normalized, and prints a per-stem level table — measured mixing without text-splitting song files. The song plays once, whatever the number of tracks: each strip's output, with its share of the sends, goes through a master chain of its own (a track on a group bus is still a solo bounce of its own, through the bus alone). `--threads N` spreads one render over N threads (default: every core); the samples are the same on any number. `--bits 16` writes TPDF-dithered 16-bit PCM instead of the default 32-bit float (half the size, plays anywhere), for `--render`, `--render-stems` and `--say`. Every offline render also reports its peak concurrent voice count, and warns once per track when a note found all 64 voice cards (or the tape deck's 24 heads) sounding and had to cut one of that track's, with when it first happened and how many it cut in all: `warning: voice cap: track 'pad' lost a held note at 12.40 s to a note on 'lead' (all 64 voice cards were sounding); 3 held notes and 11 release tails cut in all`. `patina --help` lists every command.
- **Auditioning**: `--range VERSE`, `--range VERSE..CHORUS`, `--range 16..32` (beats, B exclusive; `16..` to the end; `12.5s..20s` in seconds) renders only that span, `--solo bass,pad` / `--mute drums` only those tracks (or buses), and they combine. A range starts from a 3 s pre-roll (`--preroll S`) that is played and thrown away: every parameter stands where its automation left it, notes and strings still sounding are struck again there, recordings (`sample=`, `vocal=`, `wav=`) are at the place they would have reached; the phases of free-running oscillators and LFOs, the noise, and tails older than the pre-roll are not the full render's. It costs the span plus the pre-roll. A solo drops the notes of tracks nobody hears, so it costs what those tracks cost; a track that keys a duck or drives a heard one still plays, unheard. The headless build has the same flags: `cargo run --release --no-default-features --example bounce -- x.song out.wav --range CHORUS --solo pad` ([build recipe](docs/performance.md)).
- **Events**: `--play x.song --export-events out.json` writes the song as data instead of sound: every note and every knob change with its time in seconds, the tempo (`clock`: a beat and its BPM, at the start and wherever it moves), and the names of the tracks, for pictures that move with the music.
- **MIDI, for a sequencer**: `--play x.song --export-midi out.mid` writes a type 1 file, 960 ticks to a beat: the tempo (glides included), the meters, a marker for each section, and a track for each of the song's that has notes, with the notes where Patina plays them and as long. A track's `pitch_shift` lane and its note bends turn the pitch wheel, over the usual 2 semitones, or further where the file says so (whatever plays the notes keeps its own `pitch_shift` at 0), and the pedal is controller 64. `--range ..64` ends the file on beat 64, and `--solo` and `--mute` choose its tracks. What a single MIDI channel can't say, such as notes tuned in cents or a bend inside a chord, is printed, and so are the tracks that aren't in the file: recordings, guitars and bowed strings, and silent ones. `--export-logic DIR` writes the same file as `DIR/song.mid`.

## 🗣️ The voice box

A vox track's notes are the vocoder's **carrier**; its `=lyrics` drive the
**modulator** — the built-in formant voice, or any recording:

```
track choir vox
[A2 E3 A3]:2=HH-OW1-L-D [G2 D3 G3]:2=AA-N | [A2 E3 A3 C4]:6=HH-OW1-M.

track voice vox wav=renders/borrowed.wav wav_at=0   # a recording played on the keys
[D3 A3 D4 F4]:2 [C3 G3 C4 E4]:2
```

The recording starts at the **first vox note-on**. `wav_at=<beat>` pins that
anchor: if editing ever moves the first vox note, the song errors instead of
silently shifting the vocal against every other clock. A `pitch=curve.wav`
performance line (float32-only, MIDI note numbers on the modulator's clock)
rides the same anchor.

Lyrics are dash-joined ARPAbet phonemes riding their note. Onsets speak at
note-on, the vowel sustains while held (pitch = lowest held key), codas
land on the release. Per phoneme: `:ms` fixed length, `@amp` loudness,
stress digits on vowels (`OW1` primary, `AH0` reduced) shaping loudness,
length, and pitch accents. A trailing `.` or `?` ends the phrase with a
fall or rise. `vox_intonation` scales the voice's own prosody (accents,
declination, final falls): keep it low when singing, high when speaking.
`vox_formant` (−24..24 semitones) moves the voice's throat without moving
its pitch: the formant voice scales every resonance, and a `wav=`
recording plays through throat-only PSOLA (its pitch and clock untouched).
Negative is a bigger mouth, positive a smaller one; automate it like any
vox knob (`automate choir.vox_formant`).

- `patina --say "HH-AH-L-OW1. AY1 K-AE-N S-P-IY1-K." [--out say.wav]` speaks from the command line.
- `scripts/borrow-voice.sh "text" out.wav [voice]` renders a recording for `wav=` with the house voice: **Kokoro-82M** on MLX (Apache 2.0, ~300 MB, #1 on TTS Arena at 82M params — chosen by shootout over Piper and Chatterbox Turbo, which have been retired from the repo). `[voice]` picks any of Kokoro's ~50 voices: `af_heart` (default, warm) for songs, `am_michael` (low, steady) for Talker-circuit leads, `bf_emma`/`bm_george` for British color, plus Spanish/French/Hindi/Italian/Japanese/Portuguese/Chinese sets. One-time setup: `uv venv --python 3.12 .venv-voice && uv pip install --python .venv-voice/bin/python mlx-audio "misaki[en]" torch`. Falls back to the macOS system voice when the venv is absent.

## 🎤 Vocal tuning

A sung take on a track of its own, tuned note by note at load (`src/tune`, design and measurements in [docs/vocal-tuning.md](docs/vocal-tuning.md)):

```
track lead vocal=take.wav at=8 scale=A:minor   # the take starts on beat 8, centers snap to A minor
tune lead 3 pitch=E4 drift=0.3                 # note 3 to E4, most of its wander flattened
tune lead 5..7 vibrato=0.5 transition=80       # half the vibrato, 80 ms glides into them
tune lead 9 shift=0.25 len=2                   # a quarter beat later, held two beats
tune lead @1.42s pitch=E4                      # the note sounding 1.42 s into the take
tune lead cut @1.42s                           # a border there: one note becomes two
tune lead join @1.02s..2.1s                    # what is sung from 1.02 s to 2.1 s is one note
```

- `patina tune take.wav` lists the notes the tuner hears (with the number and the `@from..to` time that `tune` lines name them by): pitch center (`A3-22c`), drift, vibrato rate and extent, level, and `~` for a note sung legato from the one before. `patina tune take.wav scale=D:major --out fixed.wav` tunes a take outside a song. `patina tune song.song` does every vocal track of a song: the note table with beats, then before/after per note (sung, target, result, error in cents, drift and vibrato kept) and the checks: pitch error, transition times (and any new hard step under 15 ms, the auto-tune artifact), formant envelope distance against what resampling would do, jitter, shimmer and HNR before and after, and how untouched the breaths and consonants are. A note moved or stretched (`shift=`, `len=`, `timing=`) gets a timing line: start and length before and after, in seconds and beats, and the onset measured on the output. `--curve` prints the pitch line every 20 ms. `patina tune song.song --render tuned.wav` writes the tuned vocals alone on the song's clock, dry and at the take's own level (no master reverb, tape, normalization or tail), so a tuning is judged by itself; `patina song.song --render` is the full mix, through the master chain.
- Targets: notes written on the track's lane are the melody to sing (each sung note goes to the written note it overlaps; those notes play nothing), otherwise `scale=` (`A:minor`, `C#:major`, `dorian`, `mixolydian`, `pentatonic`, `minor_pentatonic`, `blues`, `harmonic_minor`, `chromatic`, ... or a list `C,D,E,G,A`), otherwise the note stays where it was sung. `timing=` (0..1) moves onsets toward the written notes. `grid=0.5` moves the notes with nothing written for them to the song's grid, here every half beat (`0.333333` for triplets), and the written ones all the way to where they are written; with `timing=0.7` both go only 70% of the way. Each grid line takes the note that starts nearest to it and the notes between move along, so a fast run keeps its order. Rests take up the difference. Where that would make a legato note more than half as long again or a third shorter, its onset or the next one stays where it was sung, and the tuner says how many did. Written notes and the notes right before them have no such limit.
- Per note, on the track line (every note) or a `tune TRACK NOTES` line (`3`, `3..5`, `2,4,9`, `@1.42s` the note sounding at that second of the take, `@1.2s..3.4s` what is sung between those, `@1.42s:E3` only the E3 there, `all`; later lines win): `pitch=` (`E4`, `E4+12c`, `220hz`, `+1` semitones, `-30c`, `keep`), `correct=` (0..1, how far a snap moves the center), `drift=` (−1..2: 1 keeps the slow wander, 0 flattens it, −1 mirrors it), `vibrato=` (0..3: 1 as sung, 0 none), `transition=` (ms of the glide into the note; default: the slide as sung, its ends moved; `0` is a hard step), `formant=` (semitones, 0 = the singer's throat), `note_gain=` (dB, or `off`: the note is silent, the consonants around it stay; a note tied to it fades over the 20 ms on either side of their border), `shift=` (beats), `len=` (beats). Prefer the `@from..to` that `patina tune` prints: it still finds its note when a later version of the tuner cuts the take differently, and both halves if it hears two notes there; a number may then mean another note.
- Where the tuner hears one note and you hear two, `cut` it; where it hears two and you hear one, `join` them. All cuts and joins are made before any note is named, joins first, so a join and a cut together move a border; numbers count the notes that result. A cut within 100 ms of a legato border the tuner heard moves that border; for a shorter note, cut at both its ends. Outside a song: `patina tune take.wav --edit "cut @1.42s" --edit "@1.6s pitch=E4" --out fixed.wav`.
- Natural by default: drift and vibrato are kept, slides are kept and re-aimed, a short slurred note rides its neighbours, consonants, attacks and breaths keep their own time and samples, and a note nobody asked to change comes out as it went in. A first note moved back starts the take that much before its `at=`, so the consonant before it is kept.
- The track is a tape-deck track: it takes the mixer strip (`gain=`, `pan=`, sends, inserts) and renders as its own stem.

## 📼 The tape deck

A `sample=` track puts a recording on the keys. Everything is optional but
the file; times are seconds on the source recording:

```
track keys sample=renders/hold-on.wav root=A3 loop=46.5:52.5 xfade=1.5 attack=0.9
A3:8 F3:8 G3:8 A3:8              # varispeed repitch around root=

track pads sample=break.wav chop=8 root=C4 mono
(C4 . D#4 . F4 C4 . G4)x4        # 8 slice pads up from C4, each choking the last

automate keys.smp_pitch          # a varispeed knob, in semitones:
0 R:24 -24:6@smooth              # ...a two-octave tape-stop to end the song
```

- **Options**: `root=` (key of natural speed), `start=`/`end=` (trim), `loop` or `loop=a:b` + `xfade=` (sustain loop, equal-power crossfade), `chop=N` (slice pads, natural speed, one-shot), `beats=N` (varispeed the region/loop to span exactly N beats at the song tempo — drop a breakbeat in and it locks), `bits=`/`rate=` (vintage converters + un-reconstructed ZOH playback; `bits=12 rate=26040` is the SP-1200, `bits=8` the early Fairlight school), `cutoff=`/`res=` (the slot's resonant lowpass), `mode=gate|oneshot`, `reverse`, `fixed` (no keytracking), `mono`/`choke`, `gain=`, `pan=`, `pitch=`, `attack=`, `release=`, `vel_amt=`, and the throat options below.
- **The throat (formants)**: varispeed moves a voice's formants with its pitch, so an octave down sounds like a monster and an octave up like a chipmunk. Three ways out, all on pitch-synchronous grains cut at the recording's glottal pulses:
  - `formant` keeps the recording's own formants at every key while the tape keeps its varispeed time (an octave down is half speed with the same mouth). `formant_keep=K` keeps that fraction of them (0..1).
  - `psola` keeps the formants AND the time: notes change only the pitch (loop and reverse do not apply).
  - `formant=S` (−24..24 semitones) moves the formants on top of either, or alone: `formant=-5` is a bigger throat on the same notes.
  - Automate them as `smp_formant` and `smp_formant_keep` (`automate vox.smp_formant`). Formant heads loop and reverse like tape heads.

```
track vox sample=renders/throat.wav root=C4 formant      # a melody across the keys, one throat
C4:2 G3:2 D#3:4 C3:8                                     # C3 is half speed, not a monster
automate vox.smp_formant                                 # then shrink the throat over 8 beats
0 R:8 7:8@smooth
```
- `songs/magnetic-memory.song` is the demo: the instrument sampling its own bounce of *Hold On* — looped tape choir, vocal chops, reverse swells, and a tape-stop ending.

### Resampling and slices

A song can sample itself. `bounce NAME from A..B` renders beats A to B
(B exclusive; beats or sections, or one section alone, `from VERSE`) of
the song at load, through the master chain, and `sample=@NAME` puts that
render on a tape track. `tracks=x,y` bounces only those tracks (a bus
brings its members); without it the bounce is the whole mix. The reel
replays at the level it printed: a pick at `vel=1` is the bounce again.

`slice=N` (1-128, on a bounce or a WAV) cuts the region into N slices,
and the track's tokens pick them instead of playing notes:

```
bounce knot from 0..4 tracks=drums,bass
track mem sample=@knot slice=16 cutoff=6000
>16 3 3 7 0r | 5+12 [2 9]:0.5 7g-6p-0.5 R      # picks, a sixteenth each
track mem2 sample=@knot slice=16 stretch
>24 3+7 3-5 3:0.5                              # pitched, length kept
```

- A pick is the slice index, then any of `r` (reversed), `+S`/`-S` (semitones), `gD` (gain in dB), `pP` (pan, added to `pan=`), then the note tokens' `:beats`, `@vel` and `~shift`. `[2 9r]` picks two at once and `R` rests.
- A pick lasts one slice (the span's beats over N, or `beats=`'s) unless `:beats` says otherwise; the track gates like a keyboard track (`mode=oneshot` plays the slice out).
- Transposition is by resample, so `+12` is an octave up in half the time. `stretch` pitches by WSOLA grains instead and keeps the slice's length.
- A bounce may hear a track that plays another bounce (they render in order), but not one that plays itself; `slice=` with `chop=`, `psola` or `formant` is an error, and so is `stretch` without `slice=`.
- `songs/resample.song` is the demo.

## 🥊 Kick-bass, walls and risers

Every voice card has a pitch envelope, a drive stage, a supersaw bank and
its own noise oscillator. All of them are knobs like `cutoff`: set them in
a patch, or automate them per track (`automate kick.pitch_env_time`).

```
track kick patch=hardkick          # dives 4 octaves onto each note, driven, filtered
(F1 F1 G#1 F1 | C2 C2 G#1 D#1)     # ...and the tail is the bassline

automate wall.supersaw_detune      # open a supersaw wall
0.2 0.55:32@smooth
automate riser.noise_cutoff        # sweep a track's own noise
300 9000:16@exp
```

- **Pitch envelope**: `pitch_env` (semitones above the note where each gated note starts, −48..96, 0 = off), `pitch_env_time` (seconds to land, 0.001..4), `pitch_env_curve` (−1..1: 0 is straight in octaves, positive drops fast and settles long). The tail sits on the note's own pitch, so the dive and the tail shape separately. Legato moves glide without re-diving. `key_sync 1` restarts the oscillators at one phase on every gate so every hit clicks the same.
- **Drive stage**: `shaper` (0..48 dB) into `shaper_mode` 0 tanh, 1 hard clip, 2 sine wavefolder, between the mixer and the ladder, so the ladder is the post-filter. All three curves are antialiased (ADAA); 0 dB is out and costs nothing.
- **Supersaw**: `supersaw` (0..1) crossfades oscillator 1 into seven polyBLEP saws riding its exact pitch (glide, vibrato, the pitch envelope and bends move all seven), `supersaw_detune` spreads them, `supersaw_mix` brings the six side saws up against the centre at constant loudness. `osc1_level` sets oscillator 1's level in the mixer.
- **Accent**: `vel_env` (0..4, 0 = out) lets velocity shape the filter envelope. At 2, a note at full velocity decays twice as long as one at 0.5 and opens 1.26 times as far; `vel_filter` only shifts the cutoff.
- **LFO in beats**: `lfo_per_beat` (cycles a beat, 0..16, 0 = out) takes the LFO's speed from the tempo instead of `lfo_rate`, and starts it at its low end with every note struck while no other key is down (a chord still fading jumps there too); a slurred note leaves it running. So with `lfo_pitch` such a note starts that many cents flat, and with the mod wheel up, whose vibrato rides on the same LFO, up to 75 more. With `lfo_filter` or `lfo_pwm` that is a wobble you can play on keys. The tempo is the song's or the host's; with neither, 120.
- **Noise oscillator**: `noise_osc` (0..1) is the card's own white noise through its own resonant filter, `noise_cutoff` (Hz), `noise_res`, `noise_mode` (0 lowpass, 1 bandpass, 2 highpass). Unlike `noise` (one shared source into every voice), each card's noise is its own.
- Patches: `hardkick` (hardstyle kick-bass), `rawkick` (wavefolded screech), `kick808` (long 808), `superwall`, `riser`. `songs/kick-bass.song` is the demo.

## 📐 Free tuning

Notes need not sit on 12-TET. `A4+13.7c` moves a note by cents, `220hz` plays a frequency, and a track line's `tuning=` retunes every key it plays (`src/tuning.rs`):

```
tuning dj just root=D4                      # five-limit just intonation on D
tuning slendro cents=240,480,720,960,1200   # or ratios=9/8,5/4,3/2,2, or scl=file.scl
track lute string tuning=dj
D4 F#4 A4 [D4 F#4 A4]:2
track bells modal=bell tuning=edo31         # 31 keys to the octave
track drone
110hz:16 [110hz 165hz 220hz]:16
```

- Built-ins: `12tet`, `just`, `harmonic` (the overtone series over the root: every key one of its partials over 16, so the fourth is 21/16 and the minor seventh 7/4), `pythagorean`, `meantone` (quarter-comma), `werckmeister3`, `edoN` (any N, `edo19`, `edo24`, `edo31`, ...), `bp` (Bohlen-Pierce, 13 steps to the 3:1 tritave). A `tuning NAME BASE` line names a table with its own `root=` (the key that keeps its 12-TET pitch, C4 by default) and `a4=` (440 by default).
- `root=bass` is adaptive just intonation: the scale is rooted anew on each chord's lowest note, which keeps its 12-TET pitch, and the rest of the chord takes the scale's intervals over it, so every chord is pure in any key and a held note moves by a comma when the chord under it changes (`tuning pure harmonic root=bass`).
- Keys map to scale steps one for one from the root (the Scala convention), so a 12-note scale lands where its note names say and a 19- or 31-step one runs up the keyboard a step a key.
- The engine plays every pitch as a key plus cents. Two different pitches near one key never share it: the second takes the nearest free key, so each keeps its own note-off. Synth, vox (the carrier), sampler and instrument tracks sound the cents exactly; 12-TET songs send none and render bit-for-bit as before.
- Demo: `songs/just-and-otherwise.song`.

## 🪕 Strings and struck bodies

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
- **Excite**: `excite=TRACK` drives the body with another track's audio (its raw output, so a source at `gain=0` still drives it), scaled by `excite_gain`. The instrument's own notes tune the body and hold it open; `attack=`/`release=` on the track line shape that gate. A pitched source on a body tuned to it resonates hard: turn `excite_gain` down.
- Every knob is a track option and a lane (`automate wire.str_decay`); unscoped, it turns every instrument that has it. Notes bend (`C4:2>G3`). On a sounding bank the decay, damping, stretch and brightness glide to a new value over about 10 ms, the spread pans over 5 ms, and a mode the count or the stretch drops dies away over 20 ms instead of being cut, so fast lanes never click. A body driven very hard bends under a ceiling 24 dB over a note's level instead of running away.
- Demo: `songs/wire-and-bell.song`.

## 🎻 Bowed strings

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

## 🥁 The metal plate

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

## 🎸 Acoustic guitar

`track NAME guitar` (a steel-string dreadnought) or `guitar=nylon` (a classical) is a physical model, no samples (`src/guitar/`, the model choice and its sources in [docs/guitar-model.md](docs/guitar-model.md)): six modal strings in two polarizations on one bridge, driving a modal body fitted to published measurements (Martin D-28: 102, 193, 204 Hz), so open strings ring in sympathy. Inharmonicity, losses and tensions come from measured strings; frets are real obstacles (hard playing or a low `gtr_action` buzzes); fretted notes play sharp as on a real guitar: the fretting finger pushes the string 0.5 mm below the fret's crown and stretches it, and the saddle is set back the way a luthier intonates at the 12th fret (about 2.4 mm on the high e to 4.7 mm on the low E, the B string a step further back), so frets 1-3 run 3-7 cents sharp, the 12th is in tune, and a string tuned below the pitch it is made for plays sharp all the way up (a higher `gtr_action` is pressed further, sharper); hard plucks start sharp (tension modulation); fingers, palm and harmonic touches are local dampers. A pluck is a push that loads the string and then lets go: a fingertip takes 100 ms (Pavlidou measured 84–170 ms), a plectrum 1.5 ms (no published figure covers a flatpick). A song tells the guitar each note 100 ms ahead, so the push starts early and the string is released exactly on the beat; the fretting hand's moves on that string happen as the push starts, so a note on the same string just before it is cut that much earlier, as the player's finger cuts it. Under a quicker stroke (a plectrum or nail), a change of fret on the string leaves the old note 50 ms before the pick (the old finger eases off, the new one lands), as a fingerpicker's left hand does in a measured recording. A slide (`s9`) steps one fret at a time, each as the finger passes over a wire, as on a fretted neck (a smooth glide is a bottleneck's). A key played live (no lookahead) or a note in a song's first 100 ms gets the quickest stroke (1.5–9.5 ms) and speaks that much late.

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

## 🎹 Piano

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

## 〰️ Additive voice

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

## 💥 Glitch

Three glitch inserts: a beat repeat, a reverser and a tape stop. Automate them on one track (`automate kick.stutter`, on that track's strip), on a bus (`automate music.stutter`) or with no track across the whole mix bus (`automate stutter` or `automate mix.stutter`, after the tape, so the finished mix catches and stops). Lengths are in notes and beats and follow the tempo lane. `stutter_halve H` halves a running repeat every H beats, down to a 1/256 note (`stutter 16` with `stutter_halve 0.5` is two 16ths, four 32nds and eight 64ths, an eighth note each). `tape_stop_curve C` shapes the next stop: the speed falls as (1 − t/T)^C, so 1 is the constant rate and 2 drops fast and drags a long tail (0.25 to 4).

```
automate kick.stutter              # the roll into a drop: the kick at beat 12 is
0 >12 8 >13 16 >14 32 >15 64 >16 0 # caught and repeated as 1/8, 1/16, 1/32, 1/64
automate stab.reverse              # the stab backwards, a beat behind
0 >8 4 >16 0
automate tape_stop                 # the whole mix winds down over 3 beats
0 >25 3
automate tape_stop_curve           # ...front-loaded: speed (1 - t/T)^1.6
1.6
```

- **Beat repeat**: `stutter N` catches the next 1/N note from the moment it reaches N ≥ 1 (8 an eighth, 16 a sixteenth, 64 a 64th, 12 an eighth-note triplet) and repeats it until it returns to 0. The first pass is live, so the repeat keeps the downbeat it caught. Raising N while it runs shortens the repeat on the caught audio.
- **Reverse**: `reverse N` plays the track backwards in 1/N-note slices, one slice behind, so it sounds the moment it engages. (The tape deck's `reverse` option flips a reel; this flips whatever the strip hears.)
- **Tape stop**: `tape_stop B` winds the tape down to a halt over B beats at a constant rate, pitch and level falling together, then holds silence until it returns to 0 and the music comes back live.
- Every seam (each repeat, each reversed slice, switching in and out) is declicked. A song that never touches them renders exactly as before. `songs/glitch.song` is the demo; `songs/buses.song` rolls and curves them on buses and the mix.

## 🎚️ Buses

`bus NAME tracks=a,b,c` mixes those tracks' strips, after their faders and pans, into one strip of its own. The bus takes every strip option and lane a track takes: `gain=` `pan=` the sends, `duck=` and `duck_from=`, `shape=` (so `shape=xx.x.xx.x.xx....` is a sixteenth-step gate on the group), the EQ, the drive, `comp=`, and the glitch lanes (`automate music.stutter`). The members' own sends still reach the rooms around the bus, as on a console's group, so a gated bus leaves its reverb tails ungated. A track sits on one bus at most; a bus takes tracks, not other buses, and plays no notes. Its stem (`--render-stems`) is the group through it, and a member's stem goes through its bus.

`bus mix` is the whole mix, after the tape and the bus glitch: it takes `gain=`, the duck (`duck=` `duck_from=` `duck_at=` and its times), the EQ and the shape, so `bus mix shape=xx.x.xx.x.xx.... shape_depth=0` with an `automate mix.shape_depth` lane gates the finished two-track, rooms and all, for one bar. `automate mix.stutter` is the same insert as unscoped `automate stutter`. `bus mix eq_low=-2 eq_high=1.5` is the tone control for the whole song: a track's EQ, after every effect and just ahead of the limiter, and `automate mix.eq_low` rides it.

```
bus music tracks=pad,bass,lead duck=0.7 duck_from=kick.BD duck_release=0.07
bus mix shape=xx.x.xx.x.xx.x.x. shape_depth=0
automate mix.shape_depth           # gate the whole mix for bar 8
0 >28 1 >32 0
automate music.stutter             # roll the group into the drop
0 >31 16 >32 0
automate music.stutter_halve
0.25
```

## 👂 Listen

`patina listen <song.song>` plays a song once, offline, and says on one screen what you would otherwise need ears for (or an agent that has none):

- the whole: length, loudness and its range, true peak
- **every track**: its loudness in the mix while it plays, how much of it is **heard** among the others, how many of its **attacks** get through, what it loses in mono (when it loses something), where most of it is, and how far its held notes sound from their written pitch
- **every track in every section**, in LUFS
- **the three things most worth changing**, each with its place and something to paste, then the rest in a line each (`--all`: all of them, with advice)

For a hidden track or lost attacks it tries three moves on paper: that track up (at most 10 dB), a cut in the one that covers it where they meet, and that one down (at most 6 dB each; an EQ the song has there is turned, not written twice). It names the one that moves the least loudness of those that let at least 30 % of the track (or two thirds of the lost attacks) through and hide nobody else, and says so when none of them does.

What it finds: a track hidden behind another (under 15 % of its loudness gets through), attacks that drown, a bass of which more than 40 % of the attacks (and at least five) start under the kick, two tracks about equally strong (within 6 dB) in the same low band, a track with notes and no sound at all, sides that cancel in mono (more than 6 dB), a low end that is weaker on one loudspeaker (more than 2 dB), a mix too hot for the output stage or a limiter that works hard, notes that make no sound, a track that sounds on after its last note, a song that stops while it still sounds, tracks out of tune with their score or with each other, two tracks a semitone apart for long, and held notes lost to the voice cap.

```
patina listen songs/first-rain.song
patina listen song.song --range CHORUS                      # only that part, and only its time
patina listen song.song --balance "lead over pads by 4"     # the gain= that gets you there
patina listen song.song --json                              # the same for a program
```

The second time is quicker: a modelled instrument (guitar, piano, bowed string, plate) whose notes and patch have not changed is not played again but read from disk, bit for bit the same (at most 1 GB, in the system's folder for caches or in `PATINA_CACHE`; `PATINA_CACHE=off` keeps nothing). Synth voices and drums share a power supply and hear each other through it, so they always play; `--range` helps there.

Places are written as `--range` takes them (beats, and bars too where the song has a `meter` line), so you can go and hear one. "Heard" is the partial loudness of Moore, Glasberg and Baer (1997), simplified: two equally loud tracks in the same range leave each other about 25 %, and in exactly the same range one 3 dB softer is already gone. An attack is judged the same way, by what it adds in its first 60 ms. Not counted: reverb and echo, panning (two tracks apart count as on top of each other), and what is done to the whole mix (compressor, tape, `bus mix`). These are measurements: nobody has listened, and a mix may break every rule on purpose.

## 🫨 Feel

`patina feel <song.song | file.wav | file.mid>` plays a song (rendered in memory) or a bounce through a modelled festival rig and reports what a body in the ground right under the subwoofer would feel: the sub feed (mono, 90 Hz Linkwitz-Riley crossover, the cabinet's roll-off), its force on the floor at a calibrated level, the floor's vertical acceleration where you are, and that acceleration weighted the way a body feels it (ISO 2631-1 Wk), against the perception threshold (0.015 m/s²) and the standard's comfort bands.

```
patina feel songs/under-the-sub.song                    # buried 30 cm under a festival sub
patina feel mix.wav --venue house                       # in a boomy timber floor, at home volume
patina feel songs/kick-bass.song --venue club --distance 2 --out /tmp/kb
```

It prints a time-ordered report (still stretches, each section's hits with their peak in g, frequency, ring-down and tempo, and what hums between them) and writes `PREFIX.feel.json` (the 50 fps Wk envelope, every hit, the sections and the settings) and `PREFIX.feel.png`, a seismograph: the Wk peak, 125 ms and 1 s r.m.s. on a log scale against the perception threshold and the comfort bands, every hit ticked above it, still stretches shaded.

- `--venue field|club|house`: soft soil over firmer ground (you buried, `--depth` 0.3 m), a 150 mm concrete slab on grade (`--distance` 1 m), a suspended timber floor that booms at 28 Hz.
- `--level festival|club|home|<dB>`: the sub's peak SPL at 1 m for a full-scale signal: festival 143 dB (the field's default), club 135 (the slab's), home 112 (the house's). Songs and WAVs are normalized to −1 dBFS first, like a mastered track; `--no-normalize` keeps a song's engine gain.
- `--wav PATH` writes the ground motion itself (the vertical acceleration at you, not weighted) as mono 32-bit float audio at 8 kHz, its peak at −1 dBFS, with the scale (what 1.0 is in m/s²) in the report and the JSON: play it through a tactile transducer (a bass shaker on a chair or floor) and feel what the report describes.
- `--crossover HZ`, `--sub-hz HZ`, `--sealed`/`--vented`, `--out PREFIX`, `--json PATH`, `--png PATH`, `--patch NAME` (the voice a MIDI file plays). `patina feel --help` lists them.
- The model, every parameter and its sources: design.md §2. `cargo run --release --example feel_venues` prints each venue's transfer function. `songs/under-the-sub.song` is the demo.

## 🌾 Granular

A grain cloud on one track (`automate pad.gran`, or `gran=0.7` on its track line) or with no track across the whole mix bus (`automate gran`). From the downbeat it records what it hears into a 12-second capture buffer, and plays that back as overlapping Hann-windowed grains, each with its own position, speed, direction and pan.

```
track pad patch=aurora gran=0.7 gran_size=150 gran_density=40 gran_spray=0.4 gran_pan_scatter=0.8
[C3 G3 D4]:16 [A2 E3 B3]:16
automate pad.gran_pos              # read further and further back
0.1 3:16@smooth
automate pad.gran_freeze           # catch the chord at beat 16 and hold it
0 >16 1
```

- `gran` is the wet/dry blend (0 is out, 1 is grains only). `gran_size` (ms, 2 to 2000) and `gran_density` (grains a second, 0.5 to 500) set the texture: density x size grains overlap at once.
- `gran_pos` is how far behind the live input a grain reads (seconds, 0 to 10), and `gran_spray` spreads it at random. Frozen (`gran_freeze 1`), the buffer stops recording, and `gran_pos` scrubs through what it caught.
- `gran_pitch` (semitones) sets each grain's playback speed: a grain an octave up reads twice as much of the recording in the same `gran_size`, so the pitch moves while the cloud keeps the music's tempo. `gran_pitch_scatter` spreads it at random, `gran_pan_scatter` (0 to 1) spreads the grains across the field, `gran_reverse` is the chance a grain plays backwards, and `gran_jitter` moves the onsets from a steady clock (0) to a random Poisson stream (1).
- A pitch set, `gran_pitches=0,7,12` on the track line (or a `gran_pitches 0,7,12` line for the bus engine), gives each grain one of its intervals at random, on top of `gran_pitch`: a cloud that sounds a chord of its input. Semitones, -24 to 24, up to 16 of them. A set with no engine to draw it (no `gran` knob or lane on its track, no unscoped gran lane for the line, no track with `gran_send=` for the `grains` line) is an error.
- Level: at density x size = 2 with no scatter, the windows sum to exactly one and the cloud is the input itself, `gran_pos` late. Denser clouds scale by sqrt(2/N), so a thick cloud stays near the input's loudness. A grain never reads past the recording head: pitched-up grains start far enough back not to overtake it.
- Clean at any setting: a grain read faster than the recording reads a copy filtered and kept at half the rate (or a quarter, down to a sixteenth), so a cloud pitched up two octaves does not fold its treble back down as aliases. `gran_freeze` can switch every sixteenth note without a click: a grain that would run into the stopped head, or into audio the restarted head overwrites, fades out over 5 ms, and the seam in the recording is faded too.
- A song that never touches the engine builds none and renders exactly as before; at `gran 0` it is a wire that keeps recording.

### Granular send

The same engine on a bus of its own: any tracks feed it with `gran_send=` (0 to 1, like `echo_send`), and it returns only its cloud into the mix, ahead of the spring, echo and reverb, so the grains sit in the same rooms as the notes. Its knobs go on a `grains` line, written like a track line, and its lanes are `automate grains.<knob>`. `gran` is the return level (default 1).

```
grains gran_size=40 gran_density=60 gran_spray=0.8 gran_pitches=0,12,24,7 gran_reverse=0.5 gran_pan_scatter=0.9
track wire string gran_send=0.6
A2:8 E2:8
track keys patch=feltkeys gran_send=0.3
(A3 E4 C5 E4)x8
automate grains.gran_density       # the cloud thickens
15 275:16@exp
```

The cloud hears only what is sent, from the downbeat. A track cannot be named `grains`. `songs/grain-send.song` is the demo.

## 🌈 Spectral inserts

One short-time FFT processor (2048 points, 75% overlap, ~23 Hz bins at 48 kHz) on a track (`automate pad.spec_freeze`, or `spec_blur=0.5` on its track line) or with no track across the whole mix bus. Every stage at rest passes its bins untouched.

```
track voice patch=cassette-choir gain=0              # muted, but still feeding the morph
[D3 A3 F4]:32
track pad patch=aurora spec_from=voice spec_blur=0.4
[D3 A3 E4]:16 [C3 G3 D4]:16
automate pad.spec_morph                     # the pad turns into the choir
0 1:16@smooth
automate pad.spec_freeze                    # ...and is caught at beat 24
0 >24 1
```

- `spec_morph` (0 to 1) crossfades the magnitudes toward the sound of the track named by `spec_from=NAME` on this track's line. Each bin keeps the phase of whichever side gives it more, so 0 is this track and 1 is NAME exactly. The source is heard before its own strip, so `gain=0` mutes it in the mix while it keeps feeding the morph.
- `spec_blur` (seconds, 0 to 10) smears each bin's level over that time constant: transients soften and endings ring on, as tones at their own pitch rather than as noise.
- `spec_freeze` (0 to 1) catches the frame the moment it leaves 0 and holds it, each bin turning at the frequency it had, so a frozen chord rings steadily instead of buzzing at the frame rate. Between 0 and 1 the held frame and the live one crossfade; back at 0 it lets go, and the next rise catches a new frame.
- `spec_shift` (Hz, -4000 to 4000) adds to every partial's frequency, so harmonics go inharmonic; `spec_pitch` (semitones, -24 to 24) multiplies, a pitch shift that keeps time. Each spectral peak moves with its whole lobe and the bins keep their phases locked to the peak (the Laroche-Dolson phase vocoder), so a shifted tone stays one tone.
- `spec_gate` (dB, 0 is out) keeps only the bins within that many dB of the frame's loudest, so noise and room fall away and the strongest partials stay. `spec_tilt` is dB per octave about 1 kHz. `spec_mix` blends the processed spectrum with the input's.
- The insert delays its track by one frame, 2048 samples (43 ms at 48 kHz). Any track a spectral lane or option touches gets its insert at the downbeat, so the delay is the same all song and never jumps in mid-song.

## 🎧 Binaural

For headphones: a track placed at a point around the listener's head (`azimuth=-60 distance=3` on its track line, or `automate bird.azimuth`), in place of its pan. The head is modelled, not measured: an 8.75 cm sphere with Brown and Duda's head shadow, five pinna echoes that move with elevation and a shoulder reflection. Each ear hears the source along its own path through the air (around the head where the head is in the way), so the time and level differences between the ears, and the Doppler bend of a moving source, come out of the geometry.

```
track bird patch=glintbell azimuth=-60 distance=3
(A5 . E5 . C6 . .)x4
automate bird.azimuth            # once around the head, ahead to behind and back
-60 300:16@smooth
track car patch=sunlead distance=3
A3:8
automate car.pos_x               # passes 3 m ahead, left to right
-40 40:6
```

- `azimuth` is degrees: 0 ahead, 90 right, -90 left, 180 behind, and past 180 it keeps turning. `elevation` is degrees from -90 (below) to 90 (overhead). `distance` is metres from the head's centre (0.15 to 100, default 1): the level falls as 1/d, the air takes the treble (0.15 dB a metre at 10 kHz), and the sound arrives its travel time late.
- Paths: `orbit` keeps the azimuth turning (degrees a second). `pos_x`, `pos_y` and `pos_z` add a straight-line offset in metres (x right, y ahead, z up), for fly-bys. `doppler` (0 to 1, default 1) is how much of the travel time is heard: 1 is physical, so a source closing at 30 m/s rises about 10%; 0 keeps only the head's own time differences.
- Sizes, as measured on real heads: at 90 degrees the far ear hears the sound 0.65 ms late, and up to 16 dB quieter at 6 kHz (under 2 dB at 300 Hz). Straight ahead both ears hear the track at unity.
- The reverb, spring, echo and chorus sends hear the source at one level at any distance, as a room fills the same however far back a source stands, so pulling a track back makes it wetter: the strongest distance cue there is.
- A placement belongs to one track, so an unscoped `automate azimuth` is an error. A song that never places a track renders exactly as before. `songs/binaural.song` is the demo.

## 🔔 Bodies

A track heard inside a modelled object or room: `body=glass` on its track line, or a `body cathedral` line for the whole mix bus. The sound is convolved with the body's impulse response, generated from its physics when the song loads, so nothing is sampled.

```
track bell patch=mallet body=glass..cathedral body_mix=0.8
(E5:0.5 G5:0.5 B5:0.5 D6:0.5)x8
automate bell.body_morph         # from inside a wine glass out into a cathedral
0 1:16@smooth
body hall                        # and the whole mix in a hall, a third wet
automate body_mix
0.3
```

- The bodies: `glass` (a wine glass: the ring modes of a thin shell at 760 Hz and 2.83, 5.42, 8.77... times it, each a split pair that beats slowly), `metal` (a box of 1.2 mm steel panels: their bending modes and the box's cavity), `wood` (a plywood crate with a port), `tube` (a 2 m steel tube's axial resonances), `room`, `hall` and `cathedral`.
- Each response is built from three parts: the body's modes (a frequency, decay time and level each); the cavity's early reflections, traced off its walls by the image-source method; and a diffuse tail at the level the room's absorption gives, with every frequency decaying at its own reverberation time (a cathedral holds 8 s in the bass, 6.5 s in the middle and 3.5 s in the treble). Every response is scaled to unit energy, so a broadband track keeps its loudness inside any body. A steady tone right on a long-ringing mode builds up far louder, as it does in a real glass (a 4-second glass mode is half a hertz wide); the glass's modes sit between the equal-tempered notes.
- `body=room..cathedral` morphs: `body_morph` (0 to 1) runs through 17 bodies, the two ends and 15 interpolated between them, dimensions and decay times moving geometrically and the modes moving in pairs, so halfway between a room and a cathedral is a plausible mid-sized hall, not a crossfade of the two. All of them share the track's input history, so each rings with everything already played into it.
- `body_mix` is the wet share (default 1, all inside the body). The convolution adds no latency. A body lane on a track without `body=`, or an unscoped one without a `body` line, is an error. A song that names no body renders exactly as before. `songs/bodies.song` is the demo.

## 🔌 The Substrate

Patina models the *chassis*, not just the modules. Three shared physical states couple everything, with magnitudes taken from the service specs rather than tuned by ear:

- **The power rail** — a regulated source (±0.075%, 5 mV ripple) behind the 10Ω/100µF local filter drawn on the 904A blueprint. Summed voice current sags it; the rail feeds every expo converter, so heavy playing microscopically flattens *everything together*, and mains ripple adds correlated micro-FM.
- **Chassis heat** — the instrument powers on slightly flat with the filters low and warms up over minutes (the manuals' 30-minute alignment warm-up), each voice card converging at its own thermal rate. Playing hard adds dissipation heat. Offline bounces and the plugins play a warmed instrument.
- **The board** — adjacent voice cards leak their *differentiated* pre-filter signal into each other at ~−64 dB (trace capacitance differentiates); the 902-style VCA control feedthrough makes fast attacks physically thump (post-trim residue, per-unit); and the summing amp's finite slew rate (0.5 V/µs) shaves only the hottest multi-voice transients.

No knobs — it's the chassis. It is simply *on*, the way gravity is.

## 🧪 Technical Details

- **Audio Engine**: CPAL (Cross-Platform Audio Library) for low-latency audio output.
- **Oscillators**: 3-oscillator unison, polyBLEP anti-aliasing, free-running phases, bounded-random-walk pitch drift.
- **Filter**: the Huovilainen model of the Moog transistor ladder (US 3,475,623) — four one-pole stages with tanh differential-pair nonlinearities at thermal-voltage signal scale, 2× oversampled with half-sample-averaged feedback, published cutoff/resonance tuning-compensation polynomials, authentic passband thinning at high resonance, self-oscillation at k = 4, per-sample cutoff modulation, smoothed parameters, transistor mismatch, thermal drift.
- **Digital circuit** (`circuit 2`): the ideal virtual-analog voice beside the Moog and ARP models: exact pitch (no drift, tracking residue or V/oct error), every waveform at one level and perfectly symmetric (a bipolar pulse, a true sine), no output-stage clipping, a linear zero-delay-feedback 4-pole ladder (Zavalishin's TPT form) that steps out of the path at the top of its range, the high-pass switched out at its 16 Hz floor, a 5 Hz DC blocker and a VCA that closes to silence. Moog and ARP render bit-for-bit as before.
- **VCO circuit tolerances**: per-oscillator V/octave scaling error (±1.5 cents/octave from the calibration point) and finite integrator-reset time that flattens high notes — the imperfections that make analog chords bloom.
- **High-pass**: 904B-style 24 dB/oct high-pass ladder per voice (trapezoidal zero-delay one-poles) — in series with the low-pass it recreates the 904C band-pass coupling.
- **Fuzz**: germanium Fuzz-Face-style stage on the bus — biased soft-knee saturation with even-harmonic asymmetry (after the DAFx-17 GBJT study), AC-coupled, antialiased.
- **Antialiasing**: first-order antiderivative antialiasing (ln cosh form, Parker et al.) on the filter's saturation stage and the fuzz nonlinearity.
- **Envelopes**: exponential RC-curve ADSR for amplitude and filter, click-free retriggering.
- **Chorus**: modeled on the Roland Juno bucket-brigade chorus, modes I–IV.
- **Tape**: cassette model with wow/flutter/drift transport, Langevin magnetization curve, head bump, gap loss, dropouts, and hiss.
- **Voice Management**: polyphonic with age-based voice stealing (idle voices first, then releasing, then oldest), equal-power stereo voice spread, DC-blocked and soft-limited master bus.

See [engine and bounce performance](docs/performance.md) for streaming-render
memory behavior, measured CPU costs, and benchmark commands.

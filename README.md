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

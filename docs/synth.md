# The synth voice

The strip at the top of the panel holds the factory bank (US 3,981,218 style — one click retunes every block at once, live, even under held notes, and every patch lands over Init so nothing leaks from the last one): **Init · Ember · Tidewater · Glasswing · Sea of Dials · Aurora · Vellum · Choir · Thunder · Lantern · Tears · Fathom · Warehouse** — sustained, dimensional voices, level-matched to −20 LUFS, each with its own keyboard register. Init is one dry sawtooth with every effect out, and it is also every control's reset position and every plugin parameter's default. `SAVE` snapshots every control to `patches/user-N.patch` (a Mac app opened from the Finder: to `patches` in the `Patina` folder it makes in your Music folder) — plain text, same parameter names as song automation, edit at will.

## Kick-bass, walls and risers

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

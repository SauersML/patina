# How it works inside

## The circuits

- **Oscillators** built the 901B way: one bandlimited saw core, the triangle folded from it, the sine a rounded triangle, the pulse from a comparator with each unit's own duty error, at the service manual's levels, with a drift the bank shares.
- **LFO** after US 3,943,456: its shape runs from saw through triangle to ramp, and it drives vibrato, filter and pulse width on every voice together.
- **Glide** after US 3,991,645: the key's voltage lags through an RC ahead of the exponential converter, so it settles as on a Minimoog.
- **Noise**: one transistor source for every voice (903A, Juno). **Spring reverb**: a dual spring after the 905.
- **Bus compressor** after the SSL 4000 G: feed-forward, stereo-linked, a Blackmer VCA with its even-order colour, a soft knee, AUTO release with two time constants. Out means bit-identical.
- **Drums** from the TR-909's service manual, with a modelled skin for the toms, modelled cymbals and no samples, not even in the hats ([the circuits](tr909-circuit-reference.md)).
- **Voice box**: a Klatt-style formant synthesizer into a 20-band vocoder that switches its carrier to noise on consonants, so that words stay legible.

## The chassis

Three things that all voices share tie them together, with magnitudes from the service manuals:

- **The power rail** — a regulated source (±0.075%, 5 mV ripple) behind the 10Ω/100µF local filter drawn on the 904A blueprint. Summed voice current sags it; the rail feeds every expo converter, so heavy playing microscopically flattens *everything together*, and mains ripple adds correlated micro-FM.
- **Chassis heat** — the instrument powers on slightly flat with the filters low and warms up over minutes (the manuals' 30-minute alignment warm-up), each voice card converging at its own thermal rate. Playing hard adds dissipation heat. Offline bounces and the plugins play a warmed instrument.
- **The board** — adjacent voice cards leak their *differentiated* pre-filter signal into each other at ~−64 dB (trace capacitance differentiates); the 902-style VCA control feedthrough makes fast attacks physically thump (post-trim residue, per-unit); and the summing amp's finite slew rate (0.5 V/µs) shaves only the hottest multi-voice transients.

There are no knobs for it.

## Details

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

See [engine and bounce performance](performance.md) for streaming-render
memory behavior, measured CPU costs, and benchmark commands.

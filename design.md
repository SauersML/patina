# patina design notes

## 1. Setter idempotence (house rule)

- Song automation re-asserts parameter values every block, so **every
  setter that allocates, rebuilds filters, re-randomizes, or otherwise
  resets state MUST early-return when the value is unchanged**. A
  setter that only stores a float may skip the guard.
- Violations are subtle and audible: `Talker::set_clarity` once rebuilt
  its output filters per call and the cascade never rang up (the voice
  lost its top end); `Chorus::set_mode` rebuilt BBD voices per set
  event. Guarded examples: `Talker::set_clarity`, `Chorus::set_mode` /
  `set_rate` / `set_depth`, `Tape::set_drive` / `set_age`,
  `VoxBox::set_mode`, `BusComp::set_makeup` (every other `BusComp`
  setter stores a value or a time constant and needs no guard;
  `buscomp::tests::reasserting_settings_is_a_no_op` pins it), the strip
  inserts' `Eq3::set` (redesigns a band only on a change) and
  `Dist::set_mode` (reseeds its ADAA memory only on a change;
  `inserts::tests::reasserting_a_setting_is_a_no_op`).
- The next structural parameter you add will hit this trap: write the
  guard first, and a test that re-asserting the same value leaves
  internal state untouched (see `chorus::tests::reasserting_the_same_mode_is_a_no_op`).

## 2. Feel: what the floor does (`patina feel`)

`patina feel <song.song | file.wav | file.mid>` plays a piece through a
modelled big sound system and reports what a body in the floor or soil
right under the subwoofer would feel, over time (src/feel.rs). It is
analysis only: it reads the same offline bounce `--render` makes, in
memory, so a render is bit-identical whether or not anyone feels it.

```
mix -> mono -> LR4 crossover -> sub's low-frequency limit       (sound system)
    -> pressure at 1 m on the ground (the --level calibration)  (level)
    -> soil | slab | timber floor                               (venue)
    -> vertical acceleration a(t) at the body, m/s²
    -> ISO 2631-1 Wk -> running r.m.s., MTVV, VDV               (human feel)
    -> hits, tempo, sections -> report, JSON
```

Every stage is a linear filter given as an analog prototype (second-order
sections), applied as f64 biquads by the bilinear transform at an 8 kHz
analysis rate. The exact analog response is what the JSON and
`examples/feel_venues.rs` print, and the tests hold the digital filters to
it (within 1% at 50 Hz for the whole chain, 0.2% for Wk).

### 2.1 Sound system

- **Mono**: (L + R) / 2. A song is first normalized the way `--render`
  normalizes a bounce (peak to −1 dBFS), since that is the file a sound
  engineer would get; `--no-normalize` keeps the engine's gain. A WAV
  plays at its own level.
- **Crossover**: 4th-order Linkwitz-Riley low-pass (two cascaded
  Butterworth 2nd-order sections, −6 dB at the crossover), 90 Hz for the
  PA rigs, 80 Hz for the house. The tops are ignored: what they put into
  the floor is not modelled. The crossover is also the anti-alias filter
  for the step down to 8 kHz (more than 130 dB down at 4 kHz).
- **The sub's own limit**: a vented or horn box rolls off as a 4th-order
  Butterworth high-pass (the B4 alignment), at 32 Hz for the PA rigs (an
  L-Acoustics KS28 is −10 dB at 25 Hz); the house sub is a sealed box,
  2nd order (Qtc 0.707) at 25 Hz. `--sub-hz`, `--sealed`, `--vented`.

### 2.2 Level: digital full scale to pressure and force

`--level` names the peak SPL at 1 m (half space, sub on the ground) that a
full-scale sub-band signal reaches, i.e. where the system's limiter sits:

| level | dB peak at 1 m | Pa | basis |
|---|---|---|---|
| festival | 143 | 283 | one KS28-class cabinet at its rated maximum (data sheet: 143 dB peak at 1 m, half space, pink noise of crest factor 4) |
| club | 135 | 112 | a club double-18 run near its limit (estimate) |
| home | 112 | 8.0 | a large home subwoofer near its limit (estimate) |

or any number (`--level 128`). Assumptions, all stated in every report:

- Full scale in the sub band is the limiter. The absolute scale is an
  estimate; it is the same in every run, so runs compare.
- A sub on the ground radiates as a monopole on a rigid half space,
  p(r) = ρ0 Q′(t − r/c) / (2π r). At full scale and 143 dB the cones'
  volume acceleration is Q′ = 2π (1 m) p / ρ0 = 1,480 m³/s², and the
  motors push 2.35 kg/m² × Q′ = 3.5 kN on the cones (an 18" woofer moves
  about 0.27 kg over 0.115 m²). The report prints both.
- What loads the ground is the sound pressure on it:
  q(r) = p1 × (1 m) / max(r, 0.5 m) around the sub's centre, held at its
  cabinet-face value inside the cabinet's half-depth. The cabinet passes
  the pressure on its top through to the ground under it. At festival
  level that is 1.33 kN on the soil within 1 m of the sub.
- The cone's own recoil is not a vertical load: a front-firing box
  recoils horizontally, as a shear force and an overturning moment at its
  base, and both are antisymmetric about the box's centre, so on the
  centreline under it they cancel in the vertical. They do shake the
  ground sideways, which this model does not report (that is ISO
  2631-1's Wd axis, not Wk).
- No limiter or power compression is modelled (the LR4 can overshoot full
  scale slightly on a transient), and the system is linear throughout:
  soil strains here are around 10⁻⁶, far below where soil softens.

### 2.3 Venues

Each venue reduces to a static compliance C at the body (metres per
pascal of the sub's 1 m pressure), one resonance f0 and its Q:

a / p1 = C ω0² s² / (s² + (ω0/Q) s + ω0²)

so acceleration rises 12 dB/oct below f0 (stiffness-controlled), peaks by
about Q at f0, and is flat above (mass-controlled). A free ring falls
20 dB in ln 10 / σ, σ = ω0/(2Q) (the slow root when overdamped).

**field** (`--venue field`, the default): a festival field, the sub on
soft soil, you buried `--depth` (0.3 m) under its centre, `--distance` to
the side (0-2 m).
- Soil: soft layer Vs 150 m/s, ρ 1,800 kg/m³, ν 0.35, material Q 10
  (damping ratio 5%), H = 1.5 m deep, over firmer ground Vs 450 m/s,
  ρ 2,000 kg/m³ (typical topsoil-over-subsoil values).
- Static: Boussinesq's displacement under a surface point load,
  u_z = P [2(1−ν) + z²/R²] / (4π G R), summed over the near-field load
  within 1 m (about a quarter shear wavelength at 40 Hz; beyond it the
  loads arrive out of phase and the quasi-static sum stops), then divided
  by Gazetas' (1991) stratum factor 1 + 1.28 a/H for the firmer ground
  below. C = 1.30 × 10⁻⁸ m/Pa.
- Resonance: the soft layer's vertical (compression-extension)
  resonance, f0 = V_La / 4H, with Lysmer's analog speed
  V_La = 3.4 Vs / (π(1 − ν)) = 250 m/s (Gazetas 1991): f0 = 41.6 Hz, right
  under a kick's fundamental. The layer's shear resonance Vs/4H = 25 Hz is
  the one that shakes the ground sideways, so it does not appear here.
- Q: the peak amplification of a damped layer on an elastic base,
  1 / (α + πζ/2) (Kramer 1996, sec. 7.2), α the impedance ratio
  ρ1Vs1/ρ2Vs2 = 0.30: Q = 2.6.
- The material loss along the 0.3 m path, exp(−π f z / (Q Vs)), is under
  6% below 90 Hz and is left out (the damping is in Q).
- Check against measurement: at 50 Hz the model moves the soil
  6.4 µm/s per pascal; outdoor acoustic-to-seismic coupling ratios of
  soils measure about 1 to 13 µm/s per pascal (the Sabatier, Bass and
  Bolen line of work, JASA 80, 646, 1986, and later site surveys).

**club** (`--venue club`): a concrete slab on grade, you lying on it
`--distance` (1.0 m, up to 3 m) from the sub.
- Slab 150 mm, E 30 GPa, ν 0.2, 2,400 kg/m³, on a compacted subgrade of
  modulus k = 100 MN/m³ (ρ 1,900, Vs 200 m/s, ν 0.3).
- Static: Westergaard's plate on a dense-liquid (Winkler) foundation, a
  point load deflecting w(ρ) = −(ℓ²/2πD) kei(ρ/ℓ), radius of relative
  stiffness ℓ = (D/k)^¼ = 0.55 m, summed over the sub's direct field out
  to 4 m. kei is the Kelvin function (series of Abramowitz & Stegun
  9.9.12, its asymptote beyond 10, checked against the integral for
  K0). C = 1.05 × 10⁻⁸ m/Pa.
- Resonance: the slab's mass on the subgrade spring, f0 = √(k/m)/2π =
  84 Hz, damped by radiation into the ground with Lysmer's dashpot ρV_La
  per area: damping ratio 1.55, Q = 0.32, overdamped. The slab does not
  ring (12 ms to −20 dB); it is the dead floor.

**house** (`--venue house`): a suspended timber floor, you in it at
midspan under the sub, `--distance` along the span from midspan.
- 47 × 220 mm C24 joists (E 11 GPa) at 400 mm, 3.0 m span, floor width
  4 m, 45 kg/m² with boards, ceiling below and some furnishing.
- Resonance: a one-way simply supported floor, f1 = (π / 2L²) √(EI/m) =
  27.9 Hz. Damping 3% (Q 17): Eurocode 5 designs residential timber
  floors on 1%, measured furnished floors run 1.5-4%. It rings 438 ms to
  −20 dB: the boomy floor.
- Static: the first mode, w = φ(x) ∫ q φ dA / (M1 ω1²), with
  ∫ φ dA = (2/π) L B and M1 = m L B / 2, driven by the sub's direct field
  weighted by the mode shape (0.98 p1 on average over the 3 × 4 m bay).
  C = 9.1 × 10⁻⁷ m/Pa.
  Room gain below the room's first mode would raise the pressure further
  and is not modelled.

Transfer functions (`cargo run --release --example feel_venues`), the
venue alone in (m/s²)/Pa, and the whole chain at each venue's own rig and
level, a full-scale sine in m/s² peak:

| Hz | field /Pa | field FS | club /Pa | club FS | house /Pa | house FS |
|---|---|---|---|---|---|---|
| 20 | 2.6e-4 | 0.011 | 1.4e-4 | 0.0023 | 2.9e-2 | 0.13 |
| 25 | 4.7e-4 | 0.046 | 2.0e-4 | 0.0078 | 1.1e-1 | 0.62 |
| 31.5 | 9.9e-4 | 0.19 | 2.8e-4 | 0.022 | 1.2e-1 | 0.82 |
| 40 | 2.2e-3 | 0.56 | 4.0e-4 | 0.040 | 5.4e-2 | 0.38 |
| 50 | 2.0e-3 | 0.51 | 5.3e-4 | 0.054 | 4.0e-2 | 0.27 |
| 63 | 1.4e-3 | 0.33 | 6.9e-4 | 0.063 | 3.5e-2 | 0.20 |
| 80 | 1.2e-3 | 0.20 | 8.9e-4 | 0.062 | 3.2e-2 | 0.13 |
| 100 | 1.1e-3 | 0.12 | 1.1e-3 | 0.050 | 3.0e-2 | 0.070 |

The field boosts its kick band around its 42 Hz layer; the slab barely
moves at any frequency (a full-scale 50 Hz sine at 1 m stays under the
perception threshold once weighted); per pascal the timber floor moves 20
to 550 times more than either (most near its 28 Hz resonance) and rings
nine times longer than the field.

### 2.4 Human feel

- **Wk** (ISO 2631-1:1997, vertical whole-body), built from the
  standard's Annex A: band limiting (Butterworth high-pass 0.4 Hz,
  low-pass 100 Hz), acceleration-velocity transition (f3 = f4 = 12.5 Hz,
  Q4 = 0.63) and upward step (f5 = 2.37 Hz, Q5 = 0.91, f6 = 3.35 Hz,
  Q6 = 0.91). Against the standard's Table 3 at 1, 2, 4, 6.3, 8, 12.5,
  16, 31.5, 50, 63, 80 and 100 Hz it is within 0.3% everywhere
  (`wk_matches_the_standards_table`).
- **Running r.m.s.** a_w(t0) over the τ seconds up to t0 (linear
  integration, ISO 2631-1 6.3.1), τ = 1 s and a fast 125 ms; **MTVV** is
  the largest 1 s value. **VDV** (∫a_w⁴ dt)^¼ and the crest factor are
  reported because kicks are shocks (the standard's basic r.m.s. method
  underestimates above a crest factor of 9).
- **Perception**: half of alert, fit people detect a Wk-weighted vertical
  vibration of 0.015 m/s² peak (Annex C.3; interquartile range about 0.01
  to 0.02). It is compared with the Wk peak.
- **Comfort**: Annex C.2.3, on the r.m.s.: under 0.315 m/s² not
  uncomfortable; 0.315-0.63 a little; 0.5-1 fairly; 0.8-1.6
  uncomfortable; 1.25-2.5 very; over 2 extremely uncomfortable. The bands
  overlap on purpose; a value in two is reported as between them.

### 2.5 What the report reads

- **Hits** (a kick or a bass note's onset): on the Wk signal's 25 ms
  r.m.s. at 5 ms hops, a rise of 6 dB over the quietest point 15-60 ms
  before (after a hit, measured from the dip after its top), in the whole
  signal or in one of four bands (below 40, 40-63, 63-100, above 100 Hz,
  Linkwitz-Riley slopes) that carries some share of it (within 20 dB). A
  held bass sits in one or two bands, so a kick on top of it, whose
  falling pitch sweeps through the others, still shows there when the
  whole signal barely rises. A rise's crest is where it stops (1.5 dB
  under the running top), and it must reach half the perception
  threshold. Rises inside a hit's first 80 ms, or before its top over its
  first 90 ms (a kick's tail beating against a held bass swells again
  within 90 ms when the two are 11 Hz or more apart), belong to it; a
  ripple in a ring just before a real hit is replaced by it. A hit brings
  new energy: in a signal that rose, the 50 ms and the 160 ms after its
  onset carry twice the energy of the 160 ms before (in a band, while the
  whole signal also gains a quarter); two notes beating against a kick's
  tail do not. The hit's time is the earliest, among the signals rising
  on the way to its crest, of where the r.m.s. last comes up within 20 dB
  of its top (or 3 dB over the dip it rose from): the steep front of the
  attack, 5 to 10 ms after the note on the modelled 909 kick (its pitch
  falls from 262 Hz, over the sub's range; over a held sine bass about as
  strong once weighted, 16 ms on average and up to 31 ms). Per hit: raw
  peak (m/s², g) in its first 100 ms, Wk peak,
  dominant frequency of its first 160 ms (Hann-windowed DFT, 15-200 Hz,
  parabolic peak), ring-down from the 40 ms envelope's peak to −20 dB
  (extrapolated from the decay rate when the next hit comes first, to at
  most four times the stretch it was fitted on), what
  is felt over the last 40% of the gap to the next hit (Wk r.m.s., peak,
  frequency), and for songs the tracks whose notes start on it, among
  those that can reach the sub: kick drums, samples, and notes at E3
  (165 Hz) or below. A section names the tracks on 90% of its hits, or
  failing that on half of them.
- **Beating**: two low tones a few hertz apart make the ground swell at
  their difference rate, and the body feels that throb; the report
  counts those swells as hits. In hypha's `underground` the bass's Bb1
  (58 Hz) against a 55 Hz partial of the drone under it throbs every
  0.32 s before any kick comes in, and reads as hits at "189 bpm".
- **Tempo**: the most common hit spacing (the spacing with the most
  others within 4% of it, refined to their mean), reported when at least
  half the spacings fit it.
- **Sections**: an optimal piecewise-constant fit of the 2 s Wk level
  (four values a second, everything under a quarter of the threshold
  counted as still; at least 4 s each, or 2 s for a still break; a new
  section costs what a 3 dB step between two 8 s halves would),
  neighbours closer than 3 dB merged, each boundary moved to the sharpest
  step within 2 s (and an upward step onto its first hit). A section is
  still when no hit in it reaches the threshold and at most 2% of it
  does; under a tenth of the threshold the report says nothing reaches
  the ground, above that that the ground moves below the threshold (or,
  when a moment of it crosses, that only the tail of what came before
  does).

- **Seismograph** (`PREFIX.feel.png`, 1580 x 640): the Wk peak, 125 ms
  r.m.s. and 1 s r.m.s. per pixel column (each column's largest value) on
  a log scale from 0.001 to 4 m/s², the perception threshold (a peak
  measure) and the comfort bands (r.m.s. measures) as labelled lines,
  section boundaries dashed, still sections shaded, a tick per hit above
  the plot (dark when felt). It is written by a small encoder in
  `src/feel/seismograph.rs` (4-bit palette, stored deflate blocks, crc32,
  adler32, a 5x7 bitmap font), so it adds no dependency.

- **Ground WAV** (`--wav PATH`): a(t) itself, vertical and unweighted
  (the body does the weighting), mono 32-bit float at the 8 kHz analysis
  rate, scaled so its peak sits at −1 dBFS; the report and the JSON
  (`ground_wav.full_scale_ms2`) say what 1.0 is in m/s². Driving a
  tactile transducer at that scale needs its own calibration (shaker,
  amplifier, the mass on it); the file keeps the waveform and the scale.

### 2.6 Not modelled

The sound on the body through the air (chest and trouser-leg buzz, which
at a festival is most of what is felt), horizontal ground motion, room
modes and room gain, the crowd (jumping crowds shake floors at 2-3 Hz
far harder than any PA), limiters and power compression, the body's own
mass loading the soil (it moves with the ground here), and anything from
the tops.

### 2.7 Sources

- ISO 2631-1:1997, Mechanical vibration and shock: evaluation of human
  exposure to whole-body vibration, Annex A (weightings), Table 3, Annex C.
- G. Gazetas, "Foundation vibrations", ch. 15 of the Foundation
  Engineering Handbook (2nd ed., 1991): Lysmer's analog, stratum factors.
- S. L. Kramer, Geotechnical Earthquake Engineering (1996), sec. 7.2:
  amplification of a damped layer on an elastic base.
- J. Boussinesq (1885); K. L. Johnson, Contact Mechanics (1985), 3.2.
- H. M. Westergaard, "Stresses in concrete pavements computed by
  theoretical analysis", Public Roads 7 (1926).
- M. Abramowitz and I. Stegun, Handbook of Mathematical Functions, 9.9-9.10.
- J. M. Sabatier, H. E. Bass, L. N. Bolen and K. Attenborough, JASA 80,
  646 (1986), and later outdoor acoustic-to-seismic coupling surveys.
- EN 1995-1-1 (Eurocode 5) 7.3: timber floor vibration, 1% damping.
- L-Acoustics KS28 data sheet: 143 dB peak at 1 m.

## 3. Space: grains, spectra, a head and bodies

Four inserts that change where and in what a sound is heard: a granular
engine (src/granular.rs), a spectral processor (src/spectral_fx.rs),
binaural placement (src/binaural.rs) and convolution with generated
bodies (src/body.rs). Each sits on one track's strip or across the mix
bus, and each exists only for a song that uses it: the song player builds
it at the downbeat, so a song that never names one renders bit-identical
to a build without it.

```
track strip:  xmod in -> glitch -> gran -> spec -> body -> EQ -> drive -> fader -> comp -> binaural | pan -> sends
mix bus:      fuzz -> + granular send return -> spring -> echo -> reverb -> chorus -> comp -> tape
                -> glitch -> gran -> spec -> body -> width
```

A lane scoped to a track (`automate pad.gran`) or an option on its track
line (`gran=0.7`) reaches that track's insert; an unscoped lane
(`automate gran`) reaches the bus. Every knob is an automation lane with a
range in the parameter table (`patina --params`); none is a host
parameter.

### 3.1 Granular

```
track pad patch=aurora gran=0.7 gran_size=150 gran_density=40 gran_spray=0.4 gran_pan_scatter=0.8
[C3 G3 D4]:16 [A2 E3 B3]:16
automate pad.gran_pos       # read further back
0.1 3:16@smooth
automate pad.gran_freeze    # catch the chord at beat 16
0 >16 1
```

Knobs: `gran` (wet, 0 to 1), `gran_size` (ms, 2 to 2000), `gran_density`
(grains a second, 0.5 to 500), `gran_pos` and `gran_spray` (seconds behind
the live input, and its random spread), `gran_pitch` and
`gran_pitch_scatter` (semitones), `gran_pan_scatter`, `gran_reverse` (the
chance a grain plays backwards), `gran_freeze` (step), `gran_jitter` (clock
to Poisson onsets). Not a lane: `gran_pitches=0,7,12` on the track line
(or a `gran_pitches 0,7,12` line for the bus engine), a pitch set.

- **Capture**: a 12 s stereo ring, written every sample unless frozen. A
  grain is a Hann-windowed read at a delay, a speed (2^(semitones/12)), a
  direction and a pan, drawn when it starts. The window runs as a complex
  phasor rotation, not a cosine per grain per sample. At most 256 grains
  sound at once.
- **Level**: N = density × size grains overlap. At N = 2 with no scatter
  the periodic Hann windows sum to one and the cloud is the input, delayed
  by `gran_pos`, to the sample (a test pins it). Denser clouds scale by
  sqrt(2/N), the power sum of uncorrelated grains.
- **Reads never pass the head**: a grain faster than the recording starts
  far enough back not to overtake it; a reversed one starts at the end of
  a stretch already written. Reads are 4-point Hermite.
- **Antialiasing**: a grain read at speed s > 1 would fold everything
  above sr / 2s back down. The engine keeps four more copies of the
  recording, each half the rate of the one before, made by a 63-tap
  Kaiser (β 8) half-band (flat to 0.21 of its input rate, 80 dB down from
  0.29). Copy k's sample j stands for recording time 2^k j − 31 (2^k − 1),
  so every copy lines up with the recording. A grain at speed s reads copy
  ceil(log2 s), at a speed of one or less. Test: an octave-up cloud keeps
  6 kHz → 12 kHz at full level and leaves nothing at 18 kHz from a 15 kHz
  input (an unfiltered read put 1.09 there); two octaves up the same from 3
  and 9 kHz.
- **Freeze without clicks**: freezing stops the head, so a grain reading
  near it would run into the last sample; thawing restarts it, so a grain
  reading far back would hit overwritten audio. At each switch those
  grains fade out over 5 ms with their reads held inside the recording,
  and on a thaw the seam is faded (the last 5 ms before the freeze out,
  the first 5 ms after in). Test: switching every 37 ms under a tone keeps
  the output's largest second difference at 0.013, against 0.39 without
  the fades.
- **Pitch set**: with `gran_pitches=` each grain draws one interval of the
  set, uniformly, and adds it to `gran_pitch` before the scatter, so a
  cloud plays a chord of its input instead of a smear around it. Without
  a set no draw is made, so the random sequence is the same as before.
- **The send**: the same engine on a bus of its own. `gran_send=` (0 to 1)
  taps a strip after its fader and pan like `echo_send`; the summed sends
  go to one engine whose knobs are a `grains` line (track-line syntax,
  `grains gran_size=40 gran_density=60 gran_pitches=0,12`) and lanes
  `automate grains.<knob>`. It returns only its cloud (no dry copy of the
  sends), `gran` as the return level (default 1), onto the mix bus after
  the fuzz and ahead of the spring, echo and reverb, so the grains sit in
  the same rooms as the notes. It is built at the downbeat when any track
  sends to it; a stem bounce hears only the soloed track's send. Its
  channel, u16::MAX − 2, is reserved between the sampler slots and the
  voice box, so a track cannot be named `grains`.
- **Cost**: 60 s of one engine at its heaviest (2 s grains at 500 a second,
  so 256 always sounding, with pitch scatter and reverse) renders in
  26 s of CPU time.

### 3.2 Spectral inserts

```
track voice patch=cassette-choir gain=0      # muted, still feeding the morph
[D3 A3 F4]:32
track pad patch=aurora spec_from=voice spec_blur=0.4
[D3 A3 E4]:16 [C3 G3 D4]:16
automate pad.spec_morph
0 1:16@smooth
```

Knobs: `spec_morph` (toward the `spec_from=` track), `spec_blur` (s),
`spec_freeze` (0 to 1), `spec_shift` (Hz, ±4000), `spec_pitch`
(semitones, ±24), `spec_gate` (dB, 0 is out), `spec_tilt` (dB an octave
about 1 kHz), `spec_mix`.

- **Frame**: 2048 points, hop 512, Hann in and out (overlap-add gain 1.5),
  left and right packed into one complex transform. Per frame: morph →
  blur → freeze → shift → gate → tilt → mix. Every stage at rest passes
  its bins untouched, so the insert at rest is the input delayed by 2048
  samples, a latency fixed from the downbeat.
- **Morph** crossfades magnitudes; each bin keeps the phase of the louder
  side, so 0 and 1 are the two tracks exactly. The source is read from the
  shared track taps (the mechanism cross-modulation uses), one sample late,
  before its own strip, so `gain=0` mutes it in the mix but not here.
- **Blur and freeze** are phase vocoders: a bin whose smeared or held
  level outlasts its input keeps turning at the frequency last measured
  there, so tails and frozen chords ring as tones instead of buzzing at the
  frame rate. Freeze catches the frame on the frame it leaves 0; the
  setter only stores the value, so re-sending 1 does not re-catch.
- **Shift** moves each spectral peak with its whole lobe and keeps the
  neighbouring bins' phase offsets to the peak (Laroche and Dolson's
  phase-locked vocoder). Bins moved past Nyquist or below 0 Hz are
  dropped, never folded.
- **Smoothness**: a knob changes once a frame, but every output sample is
  the overlap of four windowed frames, so a step becomes a 2048-sample
  crossfade. Stepping freeze, morph, shift and pitch every 1/16 to 1/6
  beat leaves the largest second difference where the unautomated render
  has it (0.019 against 0.018).
- **Cost**: four full inserts plus one on the bus, 60 s: 11 s.

### 3.3 Binaural placement

```
track bird patch=glintbell azimuth=-60 distance=3
(A5 . E5 . C6 . .)x4
automate bird.azimuth
-60 300:16@smooth
```

Knobs: `azimuth` (degrees, 0 ahead, 90 right), `elevation`, `distance`
(m, 0.15 to 100), `orbit` (degrees a second), `pos_x`, `pos_y`, `pos_z`
(m), `doppler` (0 to 1). A placement replaces the track's pan; an
unscoped placement lane is an error.

- **Head**: Brown and Duda's structural model. A sphere of radius 8.75 cm
  with ears at ±a on the x axis. Each ear's path is the straight line
  where it sees the source, else the tangent plus the arc around the
  sphere (Woodworth): at 90 degrees and 2 m the far ear hears 0.66 ms
  late. Head shadow is Brown-Duda's one-pole one-zero at c/a, its zero set
  by the angle between source and ear axis (α = 1.05 + 0.95 cos(1.2 θ)).
  Five pinna echoes at Brown-Duda's elevation-dependent delays, a shoulder
  echo 0.2 to 1.2 ms late, and up to 5 dB of treble loss for sources
  behind.
- **Air**: 1/d from 1 m, ISO 9613-style absorption (0.15 dB a metre at
  10 kHz) as a one-pole whose cutoff falls with distance, and the travel
  time itself, read from a 65536-sample line with 4-point Hermite.
- **Doppler**: the travel time is solved as D = T(now − D) by fixed-point
  iteration from the last sample's D, the exact moving-source shift
  f c / (c + v). The read is slewed so it never moves more than half a
  sample per sample. At physical speeds (under 50 m/s, read rates under
  1.17) only content above 20 kHz can fold, so the line is not
  oversampled.
- **Smoothness**: every position control runs through two 25 ms one-pole
  stages before the geometry, so azimuth jumps glide; a fresh insert
  snaps to its first values.
- **Sends** hear the source at one level at any distance, delayed by its
  travel time, so a farther source is wetter.
- **Cost**: eight placed, orbiting and moving tracks for 60 s: 36 s of CPU,
  against 21 s for the same song unplaced.

### 3.4 Bodies

```
track bell patch=mallet body=glass..cathedral body_mix=0.8
(E5:0.5 G5:0.5 B5:0.5 D6:0.5)x8
automate bell.body_morph
0 1:16@smooth
body hall                   # the mix bus, inside a hall
automate body_mix
0.3
```

Bodies: `glass`, `metal`, `wood`, `tube`, `room`, `hall`, `cathedral`;
`body=A..B` on a track line or `body A..B` for the bus. Knobs: `body_mix`
(wet, default 1) and `body_morph` (A to B). A body lane without a body is
an error.

- **Model**: one parametric body. Modes (frequency, T60, level): a wine
  glass's thin-ring modes m = 2..7 over 760 Hz as split doublets, 1.2 mm
  steel panel bending modes, plywood panels with a port, a 2 m tube's
  n c / 2L series, a room's low modes. A shoebox cavity: early reflections
  by the image-source method out to 1.5 mixing times (sqrt(V) ms), walls
  reflecting sqrt(1 − α) with Sabine's α; a diffuse tail at the level the
  diffuse field holds against the direct sound (4/R against 1/4πd²),
  shaped in a 1024-point short-time transform (hop 256) so every
  frequency decays at its own T60, interpolated in log frequency from
  three anchors (250 Hz, 1 to 2 kHz, 8 kHz). Left and right are two
  listening points; each mode reaches both with one sign, a moment apart.
  Every response is scaled to unit energy.
- **Morph**: 17 bodies from A to B, dimensions and T60s interpolated
  geometrically, modes paired by frequency, generated in parallel threads
  at load. `body_morph` crossfades the two nearest, smoothed over 50 ms.
  All 17 share one input history, so a body the morph arrives at already
  rings with what was played before.
- **Convolution** without latency: the first 64 taps direct, then
  uniformly partitioned tiers of 64, 2048 and 16384-sample blocks (FFT up
  to 32768), each block computed when its input completes, one block
  before it sounds. Left and right ride one complex spectrum.
- **Checks**: a delta at any offset convolves to identity and a random
  20000-tap response matches the direct sum; a cathedral measures T60
  6.58 s at 1 kHz (6.5 built) and 3.89 s at 8 kHz (3.5), a room 0.43 s;
  halfway from room to cathedral rings 1.75 s.
- **Cost**: five bodies morphing at once (four tracks and the bus, 85
  responses), 60 s: 40 s of CPU.

### 3.5 Sources

- C. P. Brown and R. O. Duda, "A structural model for binaural sound
  synthesis", IEEE Trans. Speech and Audio Processing 6(5), 1998.
- R. S. Woodworth, Experimental Psychology (1938): the path around a
  spherical head.
- J. Laroche and M. Dolson, "Improved phase vocoder time-scale
  modification of audio", IEEE Trans. Speech and Audio Processing 7(3),
  1999.
- J. B. Allen and D. A. Berkley, "Image method for efficiently simulating
  small-room acoustics", JASA 65(4), 1979.
- W. C. Sabine, Collected Papers on Acoustics (1922); H. Kuttruff, Room
  Acoustics, ch. 5 (diffuse field level).
- W. G. Gardner, "Efficient convolution without input-output delay", JAES
  43(3), 1995.
- N. H. Fletcher and T. D. Rossing, The Physics of Musical Instruments
  (1998): ring, plate and tube modes.
- C. Roads, Microsound (2001): granular synthesis.
- ISO 9613-1:1993, attenuation of sound by the atmosphere.

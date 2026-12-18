# The acoustic guitar: which model, and why

`track NAME guitar` (or `guitar=steel|nylon`) is a physical model of an
acoustic guitar. Nothing is sampled. This note records which string and
body models were considered, which were chosen, and the published data
they rest on. The code is in `src/guitar/`.

## Candidates

| Approach | Strengths | Why not (alone) |
|---|---|---|
| Extended Karplus-Strong / digital waveguide (Jaffe & Smith 1983; Karjalainen, Välimäki & Tolonen 1998; patina's own `string`) | very cheap; exact pitch from a solved loop | one filter sets every partial's decay and stretch at once, so per-partial losses from a published loss model, two polarizations with their own bridge coupling, and a point obstacle (a fret) along the string do not fit naturally. Commuted body synthesis needs a measured body response, which is not freely available. |
| Finite differences (Bilbao 2009; Bilbao & Torin 2015; Derveaux et al. 2003) | collisions with frets and fingerboard, fingers and full geometry fall out of the grid | numerical dispersion shifts high partials unless the scheme sits at its stability limit; frequency-dependent loss is approximated by a few terms; a 3-D body is far beyond real time |
| Modal synthesis of string and body coupled at the bridge (Woodhouse 2004; Issanchou et al. 2017 for collisions in modal form; Van Walstijn et al. 2016) | every partial's frequency and decay comes straight from the physics or a measurement; the bridge coupling is a driving-point admittance, which is what guitar acousticians measure; collisions and tension modulation are forces projected onto the modes | needs care to stay stable when forces are applied explicitly |

## Choice

Modal string and modal body, coupled through the bridge, stepped in the
time domain so that the nonlinear and moving parts (frets, fingers, tension)
can act:

- **String** (`string.rs`): modes of the vibrating length (bridge to the
  fret), each stepped exactly under a zero-order-hold force, in **two
  polarizations** (normal to the top and parallel to it). Frequencies
  k f0 sqrt(1 + B k^2) with B from the string's measured bending stiffness
  (Woodhouse et al. 2012, Table I); per-mode losses from Woodhouse et al.
  2012's fitted loss law (friction, air and bending terms measured per string).
  Two values are then moved toward recordings, inside the range Woodhouse
  measured: the air term at his lowest value on every string (six CC0
  recordings of four notes ring about twice as long in their fundamentals as
  his per-string values gave), and the steel low E's stiffness at a measured
  wound-string EI that matches three low E recordings on two guitars
  (`src/guitar/presets.rs`; the A/B runs in CI).
  **Tension modulation** (Kirchhoff-Carrier): the tension follows the
  string's stretch each sample, so hard plucks start sharp.
  **Frets** are one-sided obstacles under the string at their real heights
  (action, relief, nut height from the maker's setup specs): a hard pluck or a
  low action makes the string slap the next fret (buzz). A setup change
  (`gtr_action`) never moves a fret into the string: one that would come up
  inside it waits where the string is and rises as the string moves off, so
  the contact only takes energy and any lane, stepped at any rate, stays
  stable (a step used to throw a slack string off the frets harder each time,
  until it ran to infinity). A change of fret
  projects the string's state onto the new length's modes (hammer-ons,
  pull-offs, chord changes), slides change the length continuously, bends raise
  the tension. Fingers, palm and harmonic touches are local dampers.
- **Plucks** are forces at a point with a contact width, a holding phase and a
  release (finger: ~0.5 ms slip, Pavlidou 1997; 7.5 mm width, Woodhouse
  2012), pulling at an angle to the top: a plectrum mostly along the top, a
  finger up and away. A strum is the pick crossing the strings one after the
  other (adagio six-string strums take 37-46 ms, Freire et al. 2018).
- **Body** (`body.rs`): the lowest three modes from a coupled top plate,
  back plate and soundhole air model (Christensen & Vistisen 1980, extended
  with the back), fitted to the Martin D-28's measured 102, 193 and 204 Hz
  (Fletcher & Rossing 1998) or a classical guitar's; then published higher
  modes; above about 1 kHz a statistical set with the measured mean spacing,
  Q of 30-80 and the measured mean admittance (Woodhouse 2004; Elie, Gautier
  & David 2012; Woodhouse et al. 2012). Each mode moves each string's saddle
  point vertically and (less) horizontally, at a modal angle as measured by
  Woodhouse 2004; this is what couples the polarizations and the strings.
- **Coupling**: each sample the strings' forces drive the body; the bridge's
  acceleration drives every string's end. Open strings therefore ring in
  sympathy, and decays and the pitch near body resonances shift as on a real
  guitar.
- **Sound**: the monopole radiation of the body's volume acceleration at two
  microphones a metre away (the low modes' net volume flow from the physics,
  higher modes with random-sign weights, so the low end is mono and the top
  is wide).

## Sources

- J. Woodhouse, "On the synthesis of guitar plucks" and "Plucked guitar
  transients: comparison of measurements and synthesis", Acta Acustica 90
  (2004) 928-944 and 945-965.
- J. Woodhouse, E. K. Y. Manuel, L. A. Smith, A. J. C. Wheble, C. Fritz,
  "Perceptual thresholds for acoustical guitar models", Acta Acustica 98
  (2012) 475-486 (string tensions, densities, EI, B, loss laws, admittance).
- C. Issanchou, S. Bilbao, J.-L. Le Carrou, C. Touzé, O. Doaré, "A
  modal-based approach to the nonlinear vibration of strings against a
  unilateral obstacle", J. Sound Vib. 393 (2017).
- O. Christensen, B. B. Vistisen, "Simple model for low-frequency guitar
  function", JASA 68 (1980) 758.
- N. H. Fletcher, T. D. Rossing, The Physics of Musical Instruments (1998),
  ch. 9 (Martin D-28 modes); T. D. Rossing (ed.), The Science of String
  Instruments (2010), ch. 3.
- A. Elie, F. Gautier, B. David, "Macro parameters describing the
  mechanical behavior of classical guitars", JASA 132 (2012) 4013.
- S. Bilbao, A. Torin, "Numerical modeling and sound synthesis for
  articulated string/fretboard interactions", JAES 63 (2015).
- B. Bank, "Energy-based synthesis of tension modulation in strings", DAFx
  2009; T. Tolonen, V. Välimäki, M. Karjalainen, IEEE TSAP 8 (2000).
- G. Derveaux, A. Chaigne, P. Joly, E. Bécache, "Time-domain simulation of
  a guitar", JASA 114 (2003); F. Pavlidou, PhD thesis (1997), via
  D. Chadefaux et al., JASA 131 (2012) 844.
- S. Freire et al., "Strumming on an acoustic nylon guitar", SMC 2018.
- J. Pakarinen, H. Penttinen, B. Bank, "Analysis of handling noises on wound
  strings", JASA 122 (2007) EL197 (abstract only); J. Pakarinen, V. Välimäki,
  T. Puputti, "Slide guitar synthesizer with gestural control", NIME 2008
  (the squeak, `gtr_squeak`).
- D'Addario string tension charts (EJ16, EJ45); C. F. Martin service
  specifications (action, relief).

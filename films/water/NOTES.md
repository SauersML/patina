# III  water

Rain on a small old pool. One piano note is one drop; there are 1044 of each and no others.

**Same system twice.** Pitch is a place (the note's name is the angle round the pool, E at the left, clockwise by
semitones; its height is the distance from the middle), velocity is size, the onset is the instant of impact. The water is
solved exactly: 1024 x 512 standing modes of a 3.2 x 1.8 x 0.25 m pool, each an oscillator with real gravity-capillary
dispersion, `w^2 = (g k + s k^3) tanh(k d)`. A drop adds to every mode with the phase of its true sub-frame onset; an inverse
cosine transform (own AVX-512 FFT) sums them. The walls' reflections come free. The sum is the interference pattern.

**Light.** B-spline resampling of the surface to the shot's window (2048 x 1152, at shutter open and close), 2.4 M photons a
frame refracted to the floor in three colours, camera rays with lens and shutter, Fresnel, absorption. Sampling is adaptive
(4 per pixel, more where four disagree). Floor: a worn mosaic of wave-scales, cut and laid in code; re-baked at each cut.
Sky: clouds, trees and a branch grown in code, as a stereographic map relit every frame.

**The missing note.** Five gold discs lie on the floor: four where E F# B A land, the fifth where G# would. The melody never
sounds G#. In shot 9 the ring of another note crosses the fifth disc; that is all it gets until film V.

**Form.** I, E major, overcast: figure alone, then two strains (bass E C# A F# B / G# A F# B, then sinking E D# D C#).
II, rain: figuration from 2 to about 26 notes a beat, bass by minor thirds G Bb Db E, B pedal; the figure in octaves; break.
III: the same four notes in the same four places, but the ground has moved to C (lydian). Home through a minor plagal.

| # | shot | first frame | |
|---|---|---|---|
| 1 | mirror | 0 | a dusk sky with trees; the first note shows it is water |
| 2 | plan | 734 | straight down, the tune as a figure |
| 3 | front | 1193 | one ring crossing the stones |
| 4 | under | 1674 | from the floor, through Snell's window |
| 5 | low | 2093 | the branch's reflection, first rain |
| 6 | descend | 2646 | down into the rings until they cannot be counted |
| 7 | storm | 3136 | low, black and silver |
| 8 | after | 3572 | a flash on the break: the whole pattern, once; dark; the sun on the C chord (3880) |
| 9 | gold | 4404 | the fifth disc |
| 10 | last | 4844 | the mirror again, dusk; last drop 5151; black by 5500 |

Build: `python3 films/water/score.py` (runs compose.py; writes water.song, score.bin, lanes), then make.py.
Edit compose.py (music), shots.py (camera, light), piano.txt / mix.txt / glass.txt (sound). `sheet.sh out.png WxH frames..`
Previews that start late simulate only the last 16 s; a full run simulates everything.

Cost at 1080p, CPU ms per frame measured with the box at load 14 (cost.py): straight-down shots 210-250, others 370-730.
Not measured on a quiet box. The dial is `spp` in shots.py.

Learned: a wave equation without dispersion does not look like water. Fold rays back into the pool instead of clamping: the
cosine modes already are their own mirror image. Keep raking cameras under the horizon. Two lightning pulses, not three.

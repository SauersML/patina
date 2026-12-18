# IV - ice

One line sung by six voices; one crystal grown by one local rule in the weather those voices make. No symmetry is imposed:
the whole hexagonal lattice is simulated, with a grain of difference (0.06 %) from place to place, and the six arms match only
because they stand in the same air. A round of six phrases moved on by one phrase is the crystal turned by one arm.

## Music (`ice.py` -> `ice.song`, bpm 60, B, just ratios)
- The line is six phrases of 8 beats: the motif B C# F# E (3:1:2:2) / the motif at the fifth / the summit, held / a breath and
  down / descent to C natural / the motif's mirror (B A E F#). A voice enters every 8 beats.
- With all six in, each bar stacks into B F# C# | A C# E G# C# | E D F# A C# | F# C E G B D. `ice.py -v` prints every vertical
  and its roughness, which climbs through each cycle (.04 .15 .24 .29) and falls. Ratios are chosen per slot, not per scale, so
  every chord is pure; the one interval that is not simple is C-F# (64/45), wanted.
- No D# anywhere, nor a fifth partial in any voice made for this song: the chord at 1:24 is overtones 8 9 12 14 18 22 of a low B
  with that hole in it. The third comes home in film V.
- 0:08 entries, 0:48 all six, 0:56 celesta runs round the arms, 1:20 silence (the lake cracks), 1:24 the chord,
  1:38 motif against mirror, 1:49 motif in stretto one beat apart, 2:12 the motif once more, unanswered.

## Weather (`weather.py`)
Nine numbers a frame from voice count and onsets: thin texture = plate, three voices and more = ridged sectors, all six = every
onset is a gust of vapour that every tip answers at once. So the side branches stand 3:1:2:2 apart: the rhythm can be read off
the ice from centre to tip. When the music stops the air stops and the tips turn to facets.

## Picture (`ice.asm`, `look.inc`, `fall.inc`)
- Growth: Gravner-Griffeath 2008 (diffusion, freezing, attachment, melting), 1536^2, about 71,000 steps. Ice is coded as
  vapour = -1; only vectors that touch ice go on a list for the edge pass. Thickness settles over a few frames and diffuses while
  young. Time of attachment is kept per cell.
- Light: arm j glows amber where the ice grew when the first voice sang what voice j sings now, 8 j seconds ago. Amber is only
  ever a voice (plus one faint lamp).
- Ice is thickness sampled with a 14-tap six-sided kernel; its slope bends a backlight (one cold window, one lamp; a full ring of
  light for the chord), slightly more for blue; interference colour only during the chord.
- The mist is drops sized by the vapour at their place, so they vanish ahead of the ice.
- The flakes behind and at the end are eight more crystals from the same rule, each given the film's weather in another order.

## Shots
| s | frames | |
|---|---|---|
| 0-20 | 0-599 | a speck in the mist becomes a plate |
| 20-34 | 600-1019 | the corner where the first voice is |
| 34-48 | 1020-1439 | facet; voices two and three pass inside |
| 48-60 | 1440-1799 | a corner breaks into an arm |
| 60-70 | 1800-2099 | two neighbours, eight seconds apart in the light |
| 70-84 | 2100-2519 | the race at the leading tip, then silence and dark |
| 84-98 | 2520-2939 | the whole crystal, lit from the seed outward |
| 98-109 | 2940-3269 | motif and mirror run out along opposite arms |
| 109-123 | 3270-3689 | the round as a spiral of six lights |
| 123-147 | 3690-4403 | pull back: one of thousands |

## Working on it
`python3 films/ice/ice.py && python3 films/ice/score.py`, then `make.py`. `mix.sh` renders the song and trims it to -1.2 dBTP (about -18 LUFS). If `/tmp/ice_ck` exists the
renderer keeps simulation states there every 200 frames so late stills are quick; `score.py` clears them when the weather
changes, but after editing the growth code delete them by hand. Remove the directory for a final render.
`radius.txt` (crystal radius per frame, for the camera) came from a C prototype of the same rule and must be remade if
`weather.py` changes.

# Grain

A free square steel plate, solved by Ritz on Legendre products (modes.py, 160 modes; the first eigenvalues sit within a few
percent of the published ones for a slightly different Poisson ratio). A 40 cm sheet about 0.85 mm thick has its fundamental
near 17 Hz, and then its 49th, 50th, 66th and 61st modes lie within about a third of a semitone of D5, E5, A5 and G5. The
motif is already in the metal. The last note is mode 89, twelve cents from D6.

**Sand** (grain.asm): the plate's motion is the sum of the modes that are ringing. A grain at rest is thrown if the plate
under it moves hard enough: up, a little sideways at random, a little downhill in amplitude. It flies under gravity, lands,
slides off slopes steeper than sand can hold. Nothing knows about nodal lines. Grains are drawn as ellipsoids with facets,
z-buffered per shutter sample; fast ones as lines of light. The steel is brushed, and where it vibrates its slope trembles
faster than the shutter, so the lamp's reflection blurs exactly where the sand has fled from.

**Licence**: the amplitudes that move the sand are computed from the same list of gestures as the song (piece.py), not read
back from the sound. The gongs you hear are other, larger plates; the sand feels them as blows on this one. After the
climax the lost sand is allowed to fall back from above.

| time | |
|---|---|
| 0:01 | one grain |
| 0:10 | D: the first figure |
| 0:22, 0:30, 0:41 | E, A, G |
| 0:54 | the dance: five against three against seven; at 1:00 more sand rains in |
| 1:36 | everything leaves the plate |
| 1:47 | one high D, and the figure it makes |

**The mix**: the film's sound was rendered with the plate instrument as it stood just before it landed (8b50c73). On main the
gongs ring longer and brighter, so a re-render of grain.song is a sibling of the film's soundtrack, not a copy: its hush after
the climax is less deep. Lower the gongs' `plt_decay` and set `plt_bloom` to about two thirds to come close.

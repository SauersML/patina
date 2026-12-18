# ii  thread

A loom card is a step sequencer. `gen.py` writes one table: 16 warp voices by 1216 picks (sixteenths at 130), plus the
melodic notes. The song and the cloth are both read off it.

**What is true in the picture**
- One repeat is 16 warps, one per voice: treadle (kick), bass (vermilion), five plucked strings (saffron, meter 5), four
  mallets (bone, meter 7), three high strings (jade, meter 12), tick, batten/hidden motif. A warp lies on top of the cloth
  exactly while its voice sounds; above the fell it is up in the shed on that pick. A plucked warp rings.
- Height in the cloth is time, distance from the centre line is pitch, mirrored left and right as on a real loom. The
  register of the piece over its whole form is a swallow: tenor = fork, bass = body, the high strings that open from the very
  top at bar 43 and come down and in = wings, the bass's last motif = throat and head (the only red).
- Which birds are notes: notes of the wings, tune, counter-melody and bass each lay one bird if there is room and they fall
  inside the outline. **Licence, and there is a lot of it**: `gen.py` draws the outline by hand (LE, TE, BODY) and the wing
  music is made to fit it; a row of birds marks the edge; gaps are filled with birds that belong to no single note; bass birds are spread
  over the body's width; the fork is evenly spaced along the tenor's bars; the far flock is the middle voice's long notes at
  scaled pitches. `gen.py` prints the counts. The ground weave has no licence: it is the score.
- The reveal (bars 71-76) is damask: warps and wefts are fibres at right angles, so with the lamp up the warp the cloth is
  plain gold; the lamp swings and only the wefts answer. After the last pick a wave starts at the spine and runs out to both
  selvedges: the bird beats its wings once.
- Bar 24 stops dead (bass and one plucked thread only): a bare indigo band across the finished cloth. It comes back on A7
  with the beat in threes for four bars.
- In bars 39-42 two warps are left: the motif low on the bass string, answered by the first plucked string a fifth-and-octave
  up, five picks later. The motif's fourth (C) always lands on a chord that has room for it; it never gets its B.

**Files** `gen.py` music + card, `mix.py` desk, `balance.py` sets faders (`gains.json`) by measuring each voice alone,
`solo.py B0 B1 [tracks]` auditions bars, `clear.py` measures how far the tune stands above the rest in its own bands, `trim.py` sets true peak, `shots.py` camera and lamp, `score.py` lanes + card, `thread.asm`, `lens.inc` (depth
of field). `preview.py` draws the card flat.

    python3 films/thread/gen.py; films/thread/listen.sh          # song, mix, numbers
    python3 films/thread/score.py; python3 films/make.py film thread --wav films/thread/build/thread.wav

**Shots** (first frame) 39 one thread, the loom started by hand · 260 along the fell · 703 straight down, readable · 1147 low
across the hills · 1590 pulling out, the floats are birds · 2033 threads come off · 2365 two threads · 2587 the far edge, birds
come in · 3251 the tune, close · 3473 the wing · 3694 flight to the throat · 4137 the whole cloth, plain, then the lamp swings.

**Learned** Silk is its highlight: fibres lit as cones, every float bowed so the light sits in its middle, no two yarns level.
A register that a call clobbers looks like a material. Reed at full strength strobes at 8.7 Hz: it is mostly transparent
once the loom runs. Blocks of pixels that see the open shed get twice the samples, the second set half way between the first.

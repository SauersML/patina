# V, bird

A winter dusk over flooded fields. A melody is sung by one violin and picked up by others a moment late and slightly
changed; a starling does the same with its neighbours. By the end a hundred thousand of them have made something none of
them knows, and then they pour into the reeds and are gone.

## The one idea
The string orchestra has eight desks from high to low (v1 v2 v3 v4 a1 a2 c1 c2; v5 doubles, the basses are the ground).
The flock has a spine of eight nodes. **Node k turns when desk k plays its new note.** Harmony is never struck together in
this piece: it passes from desk to desk, and the turn you hear crossing the orchestra is the turn you see crossing the flock.
Everything else the birds do is each other.

## The withheld note
There is no F# (nor Gb) anywhere before the last page; `compose.py: test()` fails if one appears. The motif D E A G is left
open, answered in passing by F natural, and at the peak the whole orchestra gives the wrong answer, fff: F natural over B flat.
After the roost, silence, one violin asks once more, the G dies away, and then the F# comes, alone. The first star is
invisible until that note; its light is the note's.

## Files
- `compose.py` the music: form, voices, tempo map (rubato), checks, the song file. `-v` prints the sounding chord each second.
- `score.py` + `shots.py` notes to spine, flock manners, falcon, light, cameras. `bird.asm` includes `sim.inc` (the flock),
  `flock.inc` (birds to light, near birds with beating wings, the falcon), `sky.inc` (afterglow, cirrus, painted shore), `comp.inc` (film rows, water, star).
- `dev.py` state files every 5 s, so a late still does not cost the whole simulation. Not needed to render the film.

      python3 films/bird/compose.py && target/fast/examples/bounce films/bird/build/bird.song films/bird/build/bird.wav     # from the repo root
      python3 films/bird/score.py && python3 films/make.py film bird --wav films/bird/build/bird.wav

## Shots (first frame, 30 fps; 5996 frames, 199.9 s)
| from | | |
|---|---|---|
| 0 | the water | title over the reflection; the first birds are seen in it before the camera tilts up and finds them |
| 994 | gathering | canon over a falling ground; parties arrive, some from behind us |
| 1673 | the first turns | harmony passes desk to desk, node to node |
| 2126 | the wide | the flock and its reflection |
| 2533 | the falcon | tremolo on one note, struck at 2670; the flock is torn open and heals |
| 2983 | inside | the canon at arm's length, wings all round, the ember through them |
| 3352 | everything | the long melody, celli climbing against the ground |
| 3817 | from under it | the climax; the sky goes black; the wrong answer (F natural) at 4557 |
| 4697 | the roost | one scale, every desk at its own speed; a rope into the reeds; empty by 5100 |
| 5009 | empty | the question once more; the F# at 5455 lights the star |

## The last G
The bow leaves it the moment it is reached, so that it dies away by itself and the F# comes alone.

## Tuning of the last chord
The solo violin model settles about 11 cents low on this F#. Kept and finished by hand (-3 cents) so that it is a pure
major third (measured 384.6 cents, pure is 386.3) over the D that comes in beneath it.

`watched.npy` is the flock's true centre, written by `dev.py sim`; the cameras follow it. Rerun that after changing the
flock's manners, then run `score.py` again.

## What I learned
- Birds first crystallised (stiff separation), then collapsed (soft separation: 5700 in one 2 m cell). What fixed it was
  a pressure: the sort's own cell counts, blurred on a 4 m grid, pushing down their gradient.
- Sampling only the first 48 neighbours in a crowd makes every bird see the same 48, and the rest are drawn to a point.
- One boundary for all gives discs and boxes. Give each bird its own reach and tear the boundary with a slow field.
- The dark bands need no trick: apparent area is wing area times the cosine of the bank, and a turn is a bank.

`bird.song` here is what compose.py writes to build/bird.song, kept so the music can be read and played without running it.

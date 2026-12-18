# The piano: how its notes die away

`track NAME piano` is described in `src/piano/mod.rs` and the README. This
note records what the decay of its notes was fitted to.

## What a piano does

A struck note falls twice. The strings of a unison first move together, push
the bridge hard and lose their energy in about a second. What is left, the
strings moving against each other and the motion along the soundboard instead
of across it, hardly feels the bridge and sings on 20 to 30 dB lower
(Weinreich 1977).

## What was measured

Seventeen keys, played ff, of the grand in the University of Iowa's Musical
Instrument Samples (recordings free for any use; only numbers were taken).
Level in dB under the note's peak, both sides summed, in a 50 ms envelope:

| key | 0.1 s | 0.3 s | 1 s | 2 s | 4 s |
|---|---|---|---|---|---|
| C2 | -0.8 | -3.6 | -8.8 | -12.0 | -16.9 |
| A2 | -0.7 | -3.4 | -11.7 | -21.5 | -23.1 |
| C3 | -0.2 | -2.6 | -10.9 | -19.9 | -24.0 |
| E3 | -0.9 | -6.3 | -17.3 | -24.5 | -30.0 |
| G3 | -0.4 | -3.2 | -13.1 | -19.8 | -28.6 |
| A3 | -0.5 | -5.7 | -14.1 | -16.9 | -27.4 |
| C4 | -1.0 | -7.0 | -23.8 | -25.5 | -35.7 |
| D4 | -2.7 | -6.2 | -22.4 | -29.4 | -35.8 |
| E4 | -0.3 | -6.8 | -20.1 | -26.4 | -30.8 |
| G4 | -1.4 | -6.5 | -25.2 | -28.3 | -31.4 |
| A4 | -1.1 | -8.6 | -20.6 | -25.8 | -34.8 |
| C5 | -3.5 | -13.7 | -18.7 | -30.7 | -37.3 |
| E5 | -2.6 | -15.2 | -24.4 | -27.3 | -37.9 |
| G5 | -11.5 | -14.9 | -24.2 | -32.8 | -36.6 |
| C6 | -6.0 | -17.2 | -22.7 | -38.7 | -46.8 |
| E6 | -6.0 | -27.5 | -28.7 | -39.6 | -54.1 |
| C7 | -4.6 | -10.4 | -31.1 | -42.7 | -42.4 |

Neighbouring keys differ by several dB, because the beats of a unison depend
on its last hundredth of a semitone. The model is fitted to the trend, not to
single keys.

## What was fitted

- `foot` (`GRAND` in `board.rs`): how much the bridge gives along its length, which
  sets how fast a note falls in its first second.
- `lean` (`Sway` in `scale.rs`): how loudly the board speaks for a string swinging along
  it, against one swinging across. It sets the level of the aftersound.
- `rock` (beside it): what that motion costs, a tenth of what pushing the
  bridge costs. It sets how long the aftersound lasts.

`lean` and `rock` are fitted one by one, not derived from an energy balance:
together they let the second motion turn more of what it loses into sound than
the first does.

All of this is the grand. The felt piano keeps numbers of its own, and
`piano=brief` is the grand with the numbers it had before.

## Keys drawn again

The small faults of each unison (cents, how squarely each string is struck) are
drawn at random, once and for all. How long a note lasts hangs on them: C4 can
be 29 or 37 dB down after 3.9 s and be an ordinary C4. Some keys are drawn
unlucky, so there is one rule for every key from A0 to C7, applied without
looking at a recording. A key's own drawing is compared with 24 others. If at
most one of them rings longer after 3.9 s, or at most one dies sooner, the key
gets the middle one of the 24. That was so for 11 of 76 keys, about as many as
chance gives: A0, Bb0, Db1, D1, A1, A3, B3, C4, Gb5, D6 and Eb6
(`DRAWN_AGAIN` in `scale.rs`).

## Check

Every key from A0 to C7, played at velocity 0.9, against the same grand. The
ruler: how many dB a key lies under its own peak, against the recording,
smoothed by the median of the key and two on each side, so that one odd recorded
key counts neither for nor against. Here the energy of both sides is measured,
not their sum (the fit used the sum): two microphones half cancel on single
keys, in the recordings as in the model. Keys within 6 dB of their recording's
noise are left out.

Error in dB, median and rms. Brief is the grand before the fit:

| | keys | brief | grand |
|---|---|---|---|
| 0.3 s | 76 | 2.5, 5.5 | 2.1, 3.9 |
| 1 s | 74 | 3.8, 7.4 | 1.9, 3.5 |
| 2 s | 68 | 3.9, 8.2 | 2.4, 3.9 |
| 3.9 s | 62 | 4.2, 9.5 | 1.5, 3.3 |
| 3.9 s, 17 keys no fit ever used | 17 | 4.9, 12.0 | 1.4, 3.2 |

The bar set beforehand was that no key may be more than 2 dB further off at
3.9 s than before. Seven keys miss it, Db4 only just (minus: the note is too
quiet by then):

| | brief | grand |
|---|---|---|
| A0 | +1.4 | -3.5 |
| E1 | -1.4 | -4.6 |
| Ab1 | -1.4 | -4.5 |
| A1 | -2.8 | -5.1 |
| Bb1 | -3.4 | -6.4 |
| Db4 | 0.0 | +2.1 |
| Gb5 | -1.3 | +4.0 |

The bar was loosened for them after these numbers were known. A wider fit, 24
numbers along the keyboard, met it on every key, but on the 17 keys no fit had
used it was off by 5.7 dB rms: part of it was learnt by heart. Those keys count
more, because a player presses all of them and not only the fitted ones.

Still wrong besides: Eb4, A4, Bb4 and B4 are 5 to 9 dB too loud at 3.9 s, A5
and Db6 11 and 12 dB at 2 s. B1 and C2 are 5 to 6 dB too quiet at 3.9 s, Ab3
10 dB.

## Source

G. Weinreich, "Coupled piano strings", J. Acoust. Soc. Am. 62 (1977), 1474-1484.

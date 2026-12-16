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
Level in dB under the note's peak, in a 50 Hz envelope:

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

- `footing` (`board.rs`): how much the bridge gives along its length, which
  sets how fast a note falls in its first second.
- `lean` (`scale.rs`): how loudly the board speaks for a string swinging along
  it, against one swinging across. It sets the level of the aftersound.
- `rock` (`string.rs`): what that motion costs, a tenth of what pushing the
  bridge costs. It sets how long the aftersound lasts.

## Check

Twelve other keys, not used in the fit, played by the model at velocity 0.9
and measured the same way. Level in dB under the peak 3.9 s into the note,
before and after the fit:

| key | recorded | before | after |
|---|---|---|---|
| A1 | -16.9 | -21.3 | -26.8 |
| F2 | -30.1 | -18.4 | -22.2 |
| D3 | -28.6 | -31.2 | -28.8 |
| F3 | -31.4 | -32.2 | -28.1 |
| B3 | -30.5 | -34.5 | -28.5 |
| F4 | -35.5 | -41.4 | -31.3 |
| Bb4 | -35.2 | -55.2 | -31.4 |
| D5 | -33.1 | -62.4 | -35.2 |
| F5 | -41.3 | -56.5 | -37.4 |
| A5 | -37.2 (noise) | -57.9 | -39.0 |
| D6 | -45.3 | -52.8 | -49.4 |
| G6 | -45.4 (noise) | -78.2 | -54.7 |

Error over these keys, dB rms:

| | before | after |
|---|---|---|
| 0.1 s | 4.1 | 3.3 |
| 0.3 s | 6.9 | 7.7 |
| 1 s | 11.2 | 5.1 |
| 2 s | 13.5 | 5.0 |
| 3.9 s | 13.3 | 5.0 |

At 3.9 s, A5 and G6 have sunk into their recordings' noise and are left out of
the error, as C7 is above. Still wrong: the lowest octaves fall somewhat too
fast (A1 by 10 dB at 3.9 s), and the first 0.3 s is no closer than it was.

## Source

G. Weinreich, "Coupled piano strings", J. Acoust. Soc. Am. 62 (1977), 1474-1484.

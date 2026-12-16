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

All of this is the grand. The felt piano keeps numbers of its own.

## Check

The other 71 keys of the same grand, not used in the fit, against the model
played at velocity 0.9. Here the energy of both sides is measured, not their
sum (the fit used the sum): two microphones half cancel on single keys, in the
recordings as in the model. Keys within 6 dB of their recording's noise are
left out, which at 3.9 s is nearly everything above C6.

Error, dB rms:

| | keys | before | after |
|---|---|---|---|
| 0.1 s | 71 | 4.7 | 3.6 |
| 0.3 s | 71 | 7.9 | 5.6 |
| 1 s | 59 | 8.8 | 4.8 |
| 2 s | 54 | 9.3 | 5.1 |
| 3.9 s | 48 | 8.8 | 4.7 |

At 3.9 s by region, with the median (minus: the model dies too soon):

| | keys | rms before | rms after | median before | median after |
|---|---|---|---|---|---|
| A0 to B2 | 25 | 4.1 | 3.5 | +1.2 | -1.5 |
| C3 to B4 | 15 | 8.1 | 5.8 | -4.8 | +2.3 |
| C5 up | 8 | 17.0 | 5.5 | -12.6 | +1.3 |

Between C1 and B5 a real key's level at 3.9 s lies 2.1 dB rms from the median of
its neighbours, three on either side; the model's 2.3, before the fit 4.2.

Still wrong: A1 dies 9 dB too soon (3 before the fit) and most of the lowest
octave a little too soon; B4 and C4 now ring 12 and 9 dB too long; Ab3 still
dies 10 dB too soon.

## Source

G. Weinreich, "Coupled piano strings", J. Acoust. Soc. Am. 62 (1977), 1474-1484.

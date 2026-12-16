# Song files

`patina --play <file>` plays a plain-text song. Tracks run in parallel;
`#` starts a comment. Full reference at the top of `src/song.rs`.

```
bpm 100
gate 0.85                      # note separation: (1-gate) of the note, capped at 80 ms
section CH1 16..32             # name a beat range: `>CH1` / `>CH1.end` seek to it (or in bars: m5..m9)

track lead vel=0.9 len=0.5     # default velocity and duration (beats)
E5:1 D5 C5 | [C4 E4 G4]:2@0.6 R:2

automate cutoff                # ramp any parameter through breakpoints
500 7000:16@exp R:8 600:8@smooth

automate vox_mode: 1 during CH1 base 0   # one-line section automation
```

## Notes

Names (`C4`, `F#3`, `Eb5`, with C4 = MIDI 60) or raw MIDI numbers; `[..]` for chords; `R` or `.` for rests (a rest of 1e-6 beats or less, like a generator's `R:0`, is nothing); `:beats` duration; `@vel` velocity; `|` bar lines (for the reader; checked if the song has a `meter`); `>16` as a token of its own seeks the lane to beat 16, forwards or back, on every kind of track and lane alike (`->16` is not a seek; its error says to write `>16`).

## Note bends

`>target` makes a note glide from its own pitch to the target over its held length, then hold it: `C4:2>G3` (or `C4>G3:2`), `A1:4>-12` (signed semitones, fractions allowed), `[C4 E4 G4]:2>+2` (the whole chord), `[C4>D4 G4]:2` (one chord note). `automate <track>.bend_curve` (−1..1) shapes the glide: 0 is a straight line in pitch, positive moves early and settles, negative holds and falls late. Synth, vox (the carrier), sampler and instrument tracks bend.

## Phrases

`phrase riff len=0.5` names the tokens on the lines under it, and any note track plays them by name among its own: `riff riff+5 (riff-12@0.6)x2 C5:2`. `+5` / `-5` moves the notes by semitones, `*2` makes the phrase twice as long, `@0.6` scales its velocities, in any order. `vel=` and `len=` on the `phrase` line are its own defaults (else the track's). A phrase may play phrases defined above it and holds no `>` seek. On a kit it takes `*` and `@`; guitar, violin and slice tracks play it as written. A lane plays phrases too: `phrase breathe` over `400 2000:2@smooth 400:2@smooth`, then `automate pad.cutoff` and `(breathe)x3 breathe*2` (only `*` there: it slows breakpoints down, while an `{expression}` keeps its speed and runs longer).

## Drum grids

On a kit track, a row per drum and a character per sixteenth. The rows of a bar play together, and `|` starts the next bar:
```
track beat kit=909
BD=x...
SD=....6..2....6...
HH@0.4=x5x5'x5o.'x5x5'x5x5
|
```
`x` is a hit at the track's `vel=`, `X` an accent at full velocity (with `vel=0.9` that is hardly louder: lower `vel=`, or write the softer hits as digits), `1`–`9` a hit at that many ninths of full, `.` a gap, `o` and `O` an open hat in an `HH=` row (it rings through the gaps until the next hit closes it). `'` takes no time and only groups a long row. `HH@0.4=` scales the whole row. A row shorter than the bar repeats if it fits a whole number of times, so `BD=x...` is four on the floor. `grid=0.5` on the track line makes a step an eighth (a phrase's rows are sixteenths unless its own line has `grid=`: the track's doesn't reach into it), `SD:4=x..x..x..x..` spreads a row over 4 beats (triplets), and `RS=5/16+2` is five hits as evenly as they go over 16 steps, two steps later. A group or a phrase is a bar of its own each time it plays: `(BD=x... SD=..6.)x4`. A grid stands for the notes you would have typed, mixes with them, and swings with `swing=`; what would play wrong (the same row twice in a bar, 15 steps against 16, one drum hit twice at once) is an error.

## Swing

`swing=0.6` on a track line plays every second sixteenth late: the first of each pair gets 60 % of the eighth they share. 0.5 is straight, 0.667 a triplet shuffle, and under 0.5 they come early (0.4 to 0.8). Notes that start anywhere else stay where they are. It works on every kind of note track.

## Sections

`section NAME A..B` names a beat range. `>NAME` / `>NAME.end` seek any track there, and `automate <param>: <value> during NAME,NAME2 [base <b>]` brackets sections without hand-done beat arithmetic.

## Bars

`m17` is the start of bar 17 wherever a beat goes: `>m17`, `section CH1 m17..m33`, `duck_at=m5..m9`, `--range m17..m25`. Any place takes beats on top: `>m17+2`, `>CH1-1` for a pickup. `meter 7/8` sets the meter and `meter 4/4 from m9` changes it; without a `meter` line bars count in 4/4, so `>m17` works in any song; a beat stays a quarter note, so a bar of 7/8 is 3.5 beats. In a song with a `meter` line, a `|` that is not on a bar line is reported, once per track.

## Automation

`automate <param>` starts a curve track. The first token is the starting value; `V:D@shape` ramps to `V` over `D` beats; `R:D` holds. Shapes: `lin`, `exp` (geometric — right for frequencies), `log`, `smooth`, `step`.

## Set

`set reverb_wet=0.2 tape_age=0.3 lead.cutoff=900` turns knobs that stay put, any number on a line: each is a lane with one value, so a lane written after it takes over. A track's knobs need its `track` line first.

## Generative lanes

`{expr}:D` in any lane follows an expression for D beats at control rate (128 steps a beat, fine enough that fast lanes leave no zipper; `{expr}:D@N` takes N steps), and `{expr}` alone runs to the end of the song. It can open a lane or follow any token, and the next token starts from its last value. An expression reads the clock — `t` (seconds, through the tempo lane), `b` (beats), `s` (beats into the segment), `p` (0..1 through it), `v` (the lane's value where it began) — with `+ - * / % ^`, comparisons, `&& || !`, `c ? a : b`, the usual math (`sin cos exp log sqrt abs floor round min max clamp mix pow smoothstep snap mtof db` …), cycle shapes one period a unit (`sine tri saw square`), `step(x)`, `seq(i, a, b, …)` (a step sequence), `noise(x[,seed])` (smooth) and `rand(x[,seed])` (a new 0..1 each integer), and chaotic systems as pure functions of their time argument: `lorenz(time[,axis,rho,sigma,beta])`, `rossler(time[,axis,a,b,c])`, `logistic(n, r[,x0])` (period doubling from r = 3, chaos past 3.57; a map swept slowly through a doubling lingers on the old cycle, since nothing nudges it off, so step `r` for clean regimes), `henon(n[,axis,a,b])`, `kuramoto(time, k[,which,n,spread])` (n coupled oscillators: their mean field, their coherence with `which=-1`, or one of them) and `pendulum(time[,axis,damping])` (a double pendulum). `automate x: {expr} during CH1` runs it through each section. The tempo and phase lanes take expressions of `b` with a duration (not `t`, since they lay out the clock and the song's end); a phase expression is held to the phase ramp rule.
```
automate pad.cutoff
800 {2000 + 1500 * lorenz(t / 2)}:32 R:4 600:4@exp
automate bass.filter_env
{2 * logistic(b * 4, seq(b / 8, 2.8, 3.2, 3.5, 3.9))}:32   # 1, 2, 4 values, then chaos
automate lead.pan
{kuramoto(t, 2 + 6 * p, 3)}              # one voice of a swarm falling into step
```
A value that holds across steps (a `seq`, a stepped map) sends one event, not many, and every jump lands through the engine's knob smoothing, so stepped and chaotic lanes move without clicks. Demo: `songs/generative.song` (a Kuramoto swarm panning three arpeggios into step and apart, an acid line on the logistic map's period doubling, hats accented by the map's chaos, a bell FM'd through a double pendulum).

## Phasing

`automate <track>.phase` moves one track's notes off where they are written, in beats: a note written at beat `b` plays at `b + phase(b)` (negative = ahead). A linear ramp is a constant-rate drift and a hold is a lock, so `0 R:96 -0.5:36 R:96` is one Reich phase step: one eighth ahead over six 6-beat figures, then locked. Only that track's notes move (their bends and lyrics with them); automation stays on the song clock. A ramp that falls one beat per beat or faster is refused (the track would stop, then run backwards). `songs/tessera.song` is the demo.

## Parameters

`patina --params` prints the complete chart — every automatable name with its range, taper, and MIDI CC, straight from the single source-of-truth table in `src/song/params.rs` (`param_table!`). Highlights: `waveform` (0–3), `vox_mode` (0 TalkBox / 1 vocoder / 2 Talker / 3 spectral), `vox_level` (0–2: the band vocoder's per-band tanh caps its own level, so post-makeup headroom is the only push), `chorus_mode` (0–4), the 909's `bd_*`/`sd_*`/`hh_*` knobs (per kit track via `automate <track>.hh_tune`, or unscoped to every kit), and the tape deck's `smp_*` transport (per sampler track via `automate <track>.smp_pitch`, or global to all slots).

## Kits

`kit=break` is a small acoustic kit, dry and close, for breaks: `BD` `SD` `CH` `OH` `RD` and `CR` (or `CC`), where a quiet hit is a ghost note (more wires, less stick) and no two hits are alike; `br_room` is the air all its drums share, `br_dust` the dirt of an old tape and sampler. `dr_kit` 0/1 switches a board between the 909 and it live, on the panel, in a patch or on a lane. Every `track NAME kit=909` is a 909 board of its own on its own channel, so two kit tracks can carry different tuning, decay, pan, level, track compressor and sends, and each gets its own stem. `automate NAME.sd_tune` (any `bd_`/`sd_`/`rs_`/`cp_`/`hh_`/`ch_`/`oh_`/`tm_`/`dr_` knob, and `lt_tune` `mt_tune` `ht_tune`, the toms' tuning in semitones from E2, A2 and D3) turns that track's board alone; the six voice levels (`bd_level` `sd_level` `rs_level` `cp_level` `tm_level` `hh_level`) are linear gains to 4 (+12 dB over the panel's full level of 1) from a song, `hh_level` to 16 (+24 dB), while a MIDI CC or plugin knob still sweeps the stock 0–1 (a closed hat is a short burst of high noise, so its peak says little about how loud it sounds: at the default `hh_level` 0.7 its hit carries about 28 dB less K-weighted energy than a default kick, at 4 about 13 dB less though it peaks only 1 dB under, and at 16 it is within about 1 dB of the kick); unscoped, a drum knob turns every board. `kit=OTHER` plays the board of an earlier kit track `OTHER` instead (one machine, strip and stem; its closed hat still chokes the other track's open hat).

## Free tuning

Notes need not sit on 12-TET. `A4+13.7c` moves a note by cents, `220hz` plays a frequency, and a track line's `tuning=` retunes every key it plays (`src/tuning.rs`):

```
tuning dj just root=D4                      # five-limit just intonation on D
tuning slendro cents=240,480,720,960,1200   # or ratios=9/8,5/4,3/2,2, or scl=file.scl
track lute string tuning=dj
D4 F#4 A4 [D4 F#4 A4]:2
track bells modal=bell tuning=edo31         # 31 keys to the octave
track drone
110hz:16 [110hz 165hz 220hz]:16
```

- Built-ins: `12tet`, `just`, `harmonic` (the overtone series over the root: every key one of its partials over 16, so the fourth is 21/16 and the minor seventh 7/4), `pythagorean`, `meantone` (quarter-comma), `werckmeister3`, `edoN` (any N, `edo19`, `edo24`, `edo31`, ...), `bp` (Bohlen-Pierce, 13 steps to the 3:1 tritave). A `tuning NAME BASE` line names a table with its own `root=` (the key that keeps its 12-TET pitch, C4 by default) and `a4=` (440 by default).
- `root=bass` is adaptive just intonation: the scale is rooted anew on each chord's lowest note, which keeps its 12-TET pitch, and the rest of the chord takes the scale's intervals over it, so every chord is pure in any key and a held note moves by a comma when the chord under it changes (`tuning pure harmonic root=bass`).
- Keys map to scale steps one for one from the root (the Scala convention), so a 12-note scale lands where its note names say and a 19- or 31-step one runs up the keyboard a step a key.
- The engine plays every pitch as a key plus cents. Two different pitches near one key never share it: the second takes the nearest free key, so each keeps its own note-off. Synth, vox (the carrier), sampler and instrument tracks sound the cents exactly; 12-TET songs send none and render bit-for-bit as before.
- Demo: `songs/just-and-otherwise.song`.

## Range warnings

A value the loader has to clamp is reported, one line each, at load: any parameter outside its range (`patina --params`) on a track line, in a lane, a `during` block or a `patch=` file, and the gate, `vel=`, a note's `@` velocity and the sampler's options. `warning: line 12: gain 6 clamped to 4`.

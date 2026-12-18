// src/song.rs
//
// A tiny text-based song format and player, used via `patina --play <file>`.
// Notes and parameter automation go through the VoiceManager exactly as if
// they came from the on-screen keyboard, a MIDI device, or the UI sliders.
//
// Format (one directive or a run of event tokens per line, `#` starts a comment):
//
//   bpm 100                  # global tempo (set once, at the top)
//   gate 0.85                # fraction of each note's duration it is held
//                            # (default 0.9). The musical intent is "a
//                            # small separation": the gap is (1-gate) of
//                            # the note but never more than 80 ms, so a
//                            # long pad doesn't end with beats of silence.
//   tail 0.25                # seconds rendered after the final event;
//                            # short for an abrupt ending, long for reverb.
//   section CH1 144..180     # name a beat range. Sections make the beat
//                            # arithmetic the parser's job: `>CH1` seeks
//                            # any track to the section start, `>CH1.end`
//                            # to its end, and one-line automation can
//                            # target sections directly:
//                            #   automate vox_mode: 1 during CH1,CH2 base 0
//                            # (set 1 at each section start; `base` is the
//                            # value everywhere else — asserted at beat 0
//                            # and restored at each section end).
//   meter 7/8                # count in bars (bars.rs): `m17` names the
//                            # start of bar 17 wherever a beat goes, so
//                            # `section CH1 m17..m33` or `>m17+2` (any
//                            # place takes + or - beats, `>CH1-1`). A beat
//                            # stays a quarter note. `meter 4/4 from m9`
//                            # changes it. Without a line it is 4/4; with
//                            # one, a `|` off its bar is reported.
//
//   track lead vel=0.9 len=0.5   # start a note track; tracks play in parallel.
//                                # vel = default velocity (0..1)
//                                # len = default token duration in beats (default 1)
//                                # swing=0.56 leans every offbeat 16th late
//                                # by (swing-0.5) of the pair (0.5 = straight).
//                                # Mixer-strip options set the track's desk
//                                # channel at bar one (every one is also a
//                                # lane: `automate lead.gain`):
//                                # gain= (linear 0..4: 0 mutes, 2 = +6 dB,
//                                # 4 = +12 dB) pan= (-1..1)
//                                # stereo= (0..2: 0 mono, 1 as it is, 2 a
//                                # mono source widened to uncorrelated
//                                # speakers, its mono sum unchanged)
//                                # stereo_from= (Hz, 0 = everything: stereo=
//                                # works only above it)
//                                # mono_below= (Hz, 0 = out: no difference
//                                # between the speakers under it)
//                                # deess= (dB, 0 = out: an s comes down
//                                # by that much, vowels stay)
//                                # reverb_send= spring_send= chorus_send=
//                                # echo_send= (0..1, into the shared tanks at unity)
//                                # duck= (sidechain depth 0..1: 0.5 = -6 dB,
//                                # 1 = silence at the dip), keyed by every
//                                # kick, or by `duck_from=TRACK` (that
//                                # track's notes) / `duck_from=TRACK.BD`
//                                # (one drum voice, or one note, of it) or
//                                # several, each with its share of duck=
//                                # (kick.BD,kick.SD@0.6; the deepest dip
//                                # counts) /
//                                # `duck_from=TRACK.onset` (that track's
//                                # audio: an onset detector on its raw
//                                # output, so a gain=0 track or a bus can
//                                # key it) / `duck_from=TRACK.level` (how
//                                # loud that audio is: down as long as it
//                                # sounds, all the way from duck_level= dBFS
//                                # up, not at all 24 dB below; before
//                                # TRACK's own strip and fader and the
//                                # volume, which its stem has in it), any
//                                # of them on one band of this strip only
//                                # (`kick:..200`, `vox.level:800..5000@0.6`,
//                                # Hz), or by a list of beats,
//                                # `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end`
//                                # (beats, sections, A..B/step ranges);
//                                # duck_attack= duck_hold= (seconds; 0 =
//                                # snap, or 5 ms behind a level / no
//                                # hold) and duck_release= (the
//                                # time constant back to full).
//                                # shape=pump|saw|ramp|sine|square|tri or
//                                # shape=x.x.xx.x (a trance gate: x open,
//                                # . shut, 0-9 ninths, one 16th a step):
//                                # a volume shaper on the song's beat;
//                                # shape_beats= (cycle length; 1 for the
//                                # curves, steps/4 for a pattern),
//                                # shape_depth= (0..1, default 1),
//                                # shape_smooth= (step edges, seconds).
//                                # Inserts, before the fader: eq_low=
//                                # eq_mid= eq_high= (dB, 0 = out) at
//                                # eq_low_freq= (100) eq_mid_freq= (1000,
//                                # Q eq_mid_q= 0.7) eq_high_freq= (8000);
//                                # dist= (0..1, 0 = out) through
//                                # dist_mode= (0 tanh, 1 hard clip, 2
//                                # foldback, 3 bitcrush, 4 sample-rate
//                                # reduce), dist_mix= (wet 0..1);
//                                # ott= (0..1, 0 = out: three bands, each
//                                # pulled towards the same level);
//                                # flt_mode= (0 LP24, 1 BP24, 2 HP24, 3
//                                # LP12, 4 BP12, 5 HP12), flt_cutoff= Hz,
//                                # flt_q= (0.5..20, 0.707 Butterworth),
//                                # flt_drive= (0..1 pre-drive saturation),
//                                # flt_mix= (wet 0..1);
//                                # wow= flutter= age= hiss= (0..1, 0 =
//                                # out): the worn cassette the track comes
//                                # off, ahead of the EQ (worn.rs). Every
//                                # track drifts its own way; on a bus its
//                                # tracks share one machine. The
//                                # shapers drive up to +36 dB and make up
//                                # half of it in dB: denser, peaks down,
//                                # RMS up (a -9 dBFS supersaw chord at
//                                # dist=0.5 tanh: peak -2.3 dB, RMS
//                                # +4.4 dB, crest 14.4 -> 7.7 dB); trim
//                                # with gain=. The EQ, the drive and the
//                                # compressor hear the track's summed
//                                # voices, once a sample.
//                                # comp= (strip compressor threshold dBFS,
//                                # 0 = out) and, on the strip, the bus
//                                # compressor's own knobs: comp_ratio=
//                                # comp_attack= comp_release= comp_makeup=
//                                # comp_mix= comp_sc_hpf=.
//     E5:2 D5 C5 R:4 [C4 E4 G4]:2@0.6  | A4
//
//   track beat kit=909 len=0.5   # a drum track: kit= routes it to the
//     BD SD:0.5 [BD CH] OH@0.6   # rhythm section. Tokens are drum names
//                                # (BD SD RS CP CH OH LT MT HT CR RD, RB
//                                # = the ride's bell, CX = a hand that
//                                # grabs the crash, PH = the hat's
//                                # pedal; give a last CR `tail 7`)
//                                # or GM notes; velocity
//                                # is the accent bus (@1 = full accent).
//                                # Every kit=909 track is a 909 board of
//                                # its own: its knobs (`automate
//                                # beat.hh_tune`), strip and stem are its
//                                # alone. kit=break is such a board with a
//                                # small acoustic kit in a room (BD SD CH
//                                # OH PH RD CR), whose quiet hits are
//                                # ghost notes. kit=909-first is Patina's
//                                # first 909, for songs mixed on it, and
//                                # kit=909-first-kick has only its kick.
//                                # kit=<track> plays an earlier kit
//                                # track's board instead: one machine, one
//                                # strip, one stem, and a closed hat on one
//                                # track still chokes the other's open hat.
//
//   track beat kit=909           # the same kind of track as a grid
//     BD=x...                    # (grid.rs): a row a drum, a character a
//     SD=....6..2....6...        # sixteenth (`grid=0.5` on the track line
//     HH@0.4=x5x5x5o.x5x5x5x5    # makes it an eighth). x a hit at vel=, X
//     |                          # an accent, 1-9 ninths of full, . a gap
//     BD:4=x..x..x..x..          # (an open hat rings on through it), o O an
//     RS=5/16+2                  # open hat (HH= only), ' groups for the
//                                # eye. @0.4 scales the row, :4 spreads it
//                                # over 4 beats, 5/16+2 is five hits over 16
//                                # steps, two steps later. Rows play together
//                                # until a |; a shorter one repeats if it
//                                # fits. A group or a phrase is a bar of its
//                                # own each time: (BD=x... SD=..6.)x4.
//
//   synth twang                  # an instrument of the song's own (synth/;
//     soft = 3khz 200hz..12khz   # docs/own-synth.md): every line is
//     pick = hiss()*exp(-t/2ms) | lowpass(soft)
//     out = delay(pick, 1/pitch, 0.99)   # `name = sound`, `out` is heard.
//     release = 200ms            # A number alone is a knob.
//   track harp synth=twang soft=6khz   # ...or the one in twang.patch
//     C3 G3:0.5 Eb4:0.5 [C4 G4]:2
//   automate harp.soft           # the block ends where a line starts with a
//     800 6000:4                 # word of the format (track, automate ...)
//
//   track choir vox              # a vox track: notes play the CARRIER
//     [A2 E3 A3]:2=HH-EH-L-OW    # (the synth chord) while the lyric drives
//     [F2 C3 F3]:2=W-ER-L-D      # the formant voice through the vocoder.
//                                # Lyrics are dash-joined ARPAbet phonemes
//                                # on the note: `=S-IH-NG`. Each phoneme
//                                # takes optional `:ms` (fixed length, ms)
//                                # and `@amp`: `=S:200@0.6-IH-NG-Z`.
//                                # Onsets speak at note-on, the vowel
//                                # sustains while held (pitch = lowest held
//                                # note), the coda speaks at note-off. A
//                                # word starts on time and cuts what is left
//                                # of the last one; with `words=wait` on the
//                                # track it waits for it, as it used to.
//                                # `wav=file.wav` on the track replaces the
//                                # built-in voice with a recording as the
//                                # vocoder's modulator (any voice you like).
//                                # The recording's clock is anchored to the
//                                # FIRST vox note-on; `wav_at=<beat>` makes
//                                # that anchor explicit and errors if the
//                                # first vox note is anywhere else — so
//                                # editing other tracks can never silently
//                                # shift the vocal. `pitch=curve.wav` (a
//                                # float32 wav of MIDI note numbers on the
//                                # modulator's clock) rides the same anchor.
//
//   track keys sample=tape.wav root=C3 loop=0.5:2.4 xfade=0.08
//     C3:4 [C3 Eb3 G3]:8    # a sampler track: the recording becomes an
//                           # instrument on the keys (sampler.rs). A file
//                           # is looked for next to the song, then where
//                           # Patina was started; with spaces in its name
//                           # it is in quotes: sample="my tape.wav". Notes
//                           # repitch the tape around root= (varispeed).
//                           # Options: start=/end= trim the region (secs),
//                           # loop or loop=a:b sustains it (equal-power
//                           # xfade= crossfade), chop=N slices the region
//                           # into N pads mapped chromatically up from
//                           # root (natural speed, one-shot), mode=gate|
//                           # oneshot, reverse, fixed (no keytracking),
//                           # mono/choke (new note cuts the last),
//                           # gain= pan= pitch= attack= release= vel_amt=,
//                           # cutoff=/res= (the slot's resonant lowpass),
//                           # beats=N (varispeed the region/loop to span
//                           # exactly N beats at the song tempo — break
//                           # matching), bits=/rate= (vintage converter:
//                           # resample+truncate at load and play through
//                           # the un-reconstructed ZOH DAC; bits=12
//                           # rate=26040 is the SP-1200's converter).
//                           # Playback is band-limited windowed-sinc with
//                           # the kernel widened when pitching up, so
//                           # varispeed doesn't alias in either direction.
//                           # Automate the transport per track:
//                           # `automate keys.smp_pitch` is a varispeed
//                           # knob in semitones; smp_start scrubs where
//                           # notes drop the needle; smp_cutoff/smp_res
//                           # sweep the filter; smp_gain, smp_pan,
//                           # smp_attack, smp_release reshape it live.
//                           # The throat: `psola` keeps a voice's
//                           # formants and time while notes change its
//                           # pitch. `formant` keeps the formants on the
//                           # varispeed tape instead (pitch AND time still
//                           # follow the key: an octave down is half
//                           # speed, not a monster); formant=S moves them
//                           # S semitones (-24..24) on top, formant_keep=K
//                           # (0..1) keeps that much of them. Automate
//                           # smp_formant / smp_formant_keep alike.
//
//   bounce knot from 0..16 tracks=drums,bass   # resampling: beats 0-16 of
//                           # this song (those tracks, or every track
//                           # without tracks=; a bus brings its own), A..B
//                           # beats or sections, B exclusive, or one
//                           # section alone (`from VERSE`), rendered at
//                           # load through the master chain to a reel.
//   track mem sample=@knot slice=16          # `sample=@NAME` plays a
//     3 3 7 0r | 5+12 [2 9]:0.5 7g-6p-0.5 R  # bounce (defined above) as a
//                           # tape (at the level it printed); slice=N
//                           # (1-128, a WAV too) cuts the region into N
//                           # slices and the track's tokens pick them:
//                           # the slice index, then any of r (reversed),
//                           # +S/-S (semitones), gD (dB), pP (pan, added to
//                           # pan=), and the note tokens' :beats @vel
//                           # ~shift; [a b] picks two at once, R rests. A
//                           # pick lasts one slice unless :beats says. It
//                           # transposes by resample (shorter up, longer
//                           # down); `stretch` keeps the slice's own time
//                           # (WSOLA grains). A bounce that hears a track
//                           # playing it is an error (it would need itself).
//
//   track wire string str_stiff=0.0004    # an instrument track: each note
//     A1:4 E2:4                           # plucks a waveguide string tuned
//   track bell modal=bell                 # to it, or strikes a modal body
//     C4:2 G4:2                           # (physical.rs; see "Physical
//                                         # instruments" below)
//   track pad additive add_partials=256   # 512-partial additive voice
//     [C3 G3]:8                           # (additive.rs; see "Additive
//                                         # voice" below)
//
// Note-track tokens:
//   C4  F#3  Eb5  60      note names (C4 = MIDI 60) or raw MIDI numbers
//   A4+13.7c  C4-30c      a note moved by cents (on top of its tuning)
//   220hz  261.63Hz       a note at an exact frequency
//   [C4 E4 G4]            chord (notes start and stop together)
//   R  or  .              rest (`R:0`, any rest of 1e-6 beats or less,
//                         is nothing: rounding noise from a generator)
//   :2                    duration suffix, in beats (floats allowed)
//   @0.7                  velocity suffix (0..1)
//   ~+0.02  ~-0.01        microtiming, in beats: push or drag this hit
//                         off the grid (the cursor stays on it)
//   >G3  >-12  >+0.5      note bend: the note glides from its own pitch
//                         to the target over its held length, then holds
//                         it (C4:2>G3 and C4>G3:2 are the same; a note,
//                         a MIDI number, or signed semitones).
//                         [C4 E4]:2>-12 bends a whole chord;
//                         [C4>D4 G4]:2 bends one chord note. The track's
//                         bend_curve (-1..1) shapes the glide: 0 straight
//                         in pitch, + moves early, - holds and falls
//                         late. Synth tracks, vox tracks (the carrier),
//                         sampler and instrument tracks bend; kit hits
//                         cannot. In a tuning, a note target bends to
//                         that key's tuned pitch.
//   |                     bar line, for the reader (checked in a song
//                         with a `meter` line)
//   >16  >CH1             a seek, as a token of its own: the lane's
//                         cursor jumps to beat 16 (or a section's start,
//                         `>CH1.end` its end), forwards or back. It works
//                         the same on every lane: synth, kit, sampler,
//                         vox and instrument tracks, automation, tempo
//                         and phase lanes. (`->16` is not a seek; its
//                         error says to write `>16`.)
//
// Free tuning (tuning.rs). Every track plays 12-TET at A4 = 440 Hz unless
// its track line names a tuning: `tuning=NAME`, a built-in (12tet, just,
// harmonic, pythagorean, meantone, werckmeister3, edoN such as edo19 or
// edo31, bp) on C, or a table defined above it. `harmonic` is the
// overtone series over the root, the keys its partials over 16 (17/16
// 9/8 19/16 5/4 21/16 11/8 3/2 13/8 27/16 7/4 15/8):
//   tuning NAME BASE [root=NOTE] [a4=HZ]
// BASE is a built-in, cents=c1,c2,...,period or ratios=r1,r2,...,period
// (the pitches after the root, the last one the period, as Scala lists
// them), or scl=FILE (a Scala .scl file). Keys map to scale steps one for
// one up from the root key, which keeps its 12-TET pitch against a4: a
// 12-note scale lands where its names say (D is the second step from C),
// an edo19 octave spans 19 keys, bp repeats at the tritave (3:1).
// `root=bass` roots the scale anew on every chord's lowest note, which
// keeps its 12-TET pitch while the chord's other notes take the scale's
// intervals over it: adaptive just intonation, so every chord is pure in
// every key and one key moves by a comma from chord to chord (F is 5/4
// over Db, 9/8 over Eb); `tuning pure harmonic root=bass`, and a lone
// note plays its 12-TET pitch. Cents and Hz notes work on any pitched
// track, tuned or not. A tuned note plays
// the key nearest its pitch that the track is not holding at another pitch
// and sends the engine its cents: synth, vox (the carrier), sampler and
// instrument tracks sound them exactly; the voice box's own voice and the
// drum kits do not take tunings.
//   tuning dj just root=D4
//   tuning slendro cents=240,480,720,960,1200
//   track lute string tuning=dj
//   D4 F#4 A4 [D4 F#4 A4]:2
//   track glass modal=glass tuning=edo31
//   track drone
//   110hz:16 [110hz 165hz]:16
//
// Phrases (compose.rs): `phrase NAME` names the tokens on the lines after
//   it, and any note track plays them by that name, in line with its own:
//     phrase riff len=0.5
//     C4 D4 E4:1 | G4 E4 D4:1
//     track lead
//     riff riff+5 (riff-12@0.6)x2 C5:2
//   +5 / -5 moves its notes by semitones, *2 makes it twice as long, @0.6
//   scales its velocities. `vel=` and `len=` are its own defaults (the
//   track's without them), and `grid=` its grid's step (a sixteenth
//   without it, whatever the track says). A phrase may play phrases above
//   it. It holds no seek. Guitar, violin and slice tracks play it as
//   written, without a suffix; on a kit it takes * and @. A lane plays
//   phrases too (its breakpoints, holds and {expr}), and takes *:
//     phrase breathe
//     400 2000:2@smooth 400:2@smooth
//     automate pad.cutoff
//     (breathe)x3 breathe*2
//   `*2` slows breakpoints down. An {expr} keeps its speed and runs twice
//   as long; only what it says with `p` stretches.
//
// Automation tracks ramp a synth parameter through breakpoints:
//
//   automate cutoff       # a voice knob with no track name plays every
//     400 8000:16@exp R:8 400:4@smooth
//                         # synth track that has no patch= and no lane of
//                         # its own for it (`automate lead.cutoff`)
//
//   macro bass.growl=0.2 cutoff=200..3200@exp gain=1..0.6
//   automate bass.growl   # one knob that moves many (macros.rs): each
//     0.2 1:16            # from its place at 0 to its place at 1, the
//                         # start 0.2. The macros of a patch= file have
//                         # lanes by their names too. Without a track:
//                         # macro room reverb_wet=0..0.5
//                         # A lane on one of its knobs says where that
//                         # stands, and the macro moves it on from there.
//                         # (On a track with wow= it goes out early with
//                         # the notes, and a fader it moves does too.)
//
//   automate bpm          # the tempo itself is a lane: ritardando,
//     170 90:16@smooth    # accelerando, half-time snaps — beats keep
//                         # their musical positions, time stretches
//
//   automate m2.phase     # a track's own clock offset, in beats: its
//     0 R:96 -0.5:36 R:96 # notes play at written beat b + phase(b)
//                         # (negative = ahead). A linear ramp is a
//                         # constant-rate drift, Reich's phasing: -0.5
//                         # over 36 beats slides one eighth ahead in six
//                         # 6-beat figures; a hold is a lock. Only that
//                         # track's notes move (bends and lyrics with
//                         # them, even on a shared kit=<track> board);
//                         # automation stays on the song clock. Evaluated
//                         # exactly at every note, no grid. A ramp may
//                         # not fall one beat per beat or faster (the
//                         # track would stop, then run backwards).
//
//   A knob that stands at one value all song needs no lane: `set` turns any
//   number of them at the downbeat, a track's own by its name (`track` line
//   first). It is the same as a lane with one value, so a lane written after
//   it wins:
//     set reverb_wet=0.2 tape_age=0.3 lead.cutoff=900
//
//   Per-track mixer lanes ride the same syntax: `automate lead.gain`,
//   `automate pad.pan`, `automate snare.reverb_send` (dub throws that
//   touch only the snare), `automate bass.duck`. `automate chorus_mix`
//   overrides the mode switch's insert mix (0 = bus dry, sends only).
//   A track prefix needs a control the track owns: its voice, its strip,
//   its tape slot, a kit track's own 909 board, the voice box on a vox
//   track. The bus circuits under every track (noise, reverb_wet, spring,
//   chorus, tape, volume) refuse one; automate them unscoped.
//
//   The first token must be a plain value (the starting point). After that,
//   V:D@shape means "ramp to V over D beats". R:D / .:D holds the current
//   value. Shapes: lin (default), exp (musical/geometric — right for
//   frequencies), log (fast start), smooth (S-curve), step (jump at the end).
//
//   Generative segments (gen.rs): `{expr}:D` follows an expression for D
//   beats at control rate (128 steps a beat; `{expr}:D@N` takes N), and
//   `{expr}` alone runs to the end of the song (the lane's last token).
//   It may open a lane, or follow any token; the next token starts from
//   its last value. It reads the clock: t (seconds, through the tempo
//   lane), b (beats), s (beats into the segment), p (0..1 through it) and
//   v (the lane's value where it began); operators + - * / % ^, < <= >
//   >= == != && || !, c ? a : b; math (sin cos tan exp log sqrt abs
//   floor round min max clamp mix pow smoothstep snap mtof db and the
//   rest); cycles one period a unit, -1..1 (sine tri saw square(x,duty));
//   step(x), seq(i, a, b, ..) (a step sequence), noise(x[,seed]) (smooth)
//   and rand(x[,seed]) (a new 0..1 each integer); and chaotic systems,
//   each about -1..1 unless noted, pure functions of their time argument:
//   lorenz(time[,axis 0..2[,rho,sigma,beta]]), rossler(time[,axis[,a,b,c]]),
//   logistic(n, r[,x0]) (0..1: a fixed point under r = 3, period doubling
//   to 3.57, chaos to 4), henon(n[,axis[,a,b]]), kuramoto(time, k[,which[,
//   n[,spread]]]) (n coupled oscillators: which 0 their mean field, -1
//   their coherence 0..1, i the i-th), pendulum(time[,axis[,damping]]) (a
//   double pendulum). `automate x: {expr} during CH1` runs it through each
//   section. The tempo and phase lanes take expressions of b with a
//   duration (not t: they lay out the clock and the song's end), a phase
//   expression as straight lines between its steps, held to the phase
//   ramp rule.
//     automate pad.cutoff
//       800 {2000 + 1500 * lorenz(t / 2)}:32 R:4 600:4@exp
//     automate lead.gain
//       {0.8 + 0.2 * seq(b * 4, 1, 0, 0.5, 0) * step(b - 16)}
//
// Automatable parameters: volume, output (post-effects arrangement trim),
// waveform (0=sine 1=square 2=saw 3=tri,
// use plain sets), detune, cutoff, resonance, drive, saturation, hpf
// (high-pass cutoff Hz, 16 = off), fuzz (0..1 germanium fuzz), noise
// (0..1 shared noise into the voices), spring (0..1 spring reverb wet),
// vox_level (0..1 vocoder into the bus), vox_dry (0..1 raw formant voice),
// vox_breath (0..1 aspiration), vox_vibrato (0..1 voice vibrato depth),
// vox_mode (0 = TalkBox-voiced band vocoder, 1 = full-range band
// vocoder, 2 = true Talker: LPC formant tracking, one continuous
// filter, no bands — the real talk-box circuit, 3 = spectral
// cross-synthesis: ~500-band FFT envelopes, words fully clear over the
// carrier's tone; plain sets),
// vox_intonation (0..1 autonomous pitch prosody: accents, declination,
// final falls — keep low when singing, high when speaking),
// vox_formant (semitones, -24..24: the voice's throat moved without its
// pitch — the formant voice's resonances scale, a wav= recording plays
// through throat-only PSOLA; -5 is a bigger mouth, +5 a smaller one),
// glide (from the track's last note, seconds per octave, 0 = off; the
// notes of a chord start in tune; `glide_from=any` on the track line: from
// the last note of any synth track, and a chord's first note slides too),
// mono (1 = one voice per track,
// last-note priority, overlapping notes slur legato; plain sets),
// vel_amp (0..1 how far a soft strike drops the level, default 0.7),
// vel_filter (octaves the velocity swing moves the cutoff, default
// 0.8), vel_env (0..4, an accent: octaves the velocity swing stretches
// the filter envelope's decay, and a third of that in height, 0 = out),
// pitch_shift (channel-local
// semitones -24..24 for independently gliding chord-voice tracks),
// sub (0..1 octave-down square),
// osc2_wave/osc3_wave (0-3), osc2_pitch/osc3_pitch (semitones -24..24),
// osc2_level/osc3_level (0..1; `waveform` is a macro setting all three
// oscillators, per-osc waves override after it), pulse_width (0.05..0.95), lfo_rate (Hz), lfo_shape (0=saw 0.5=tri
// 1=ramp), lfo_pitch (vibrato cents), lfo_filter (octaves), lfo_pwm
// (width swing 0..0.45), lfo_per_beat (cycles a beat instead of lfo_rate's
// Hz, 0 = out; it then begins again, at its low end, with every note struck
// while no other is held), attack, decay, sustain, release, filter_env (octaves, -5..+5), filter_attack,
// filter_decay, filter_sustain, filter_release, reverb_decay, reverb_wet,
// chorus_mode (0=off..4=IV, use plain sets), chorus_rate, chorus_depth,
// tape_wow, tape_flutter, tape_drive, tape_age, tape_azimuth (how many
// microseconds late the right channel is, -100..100: the head stands askew.
// Above a few kHz that alone makes a stereo image wide).
//
// The echo (echo.rs; a clean stereo delay before the reverb, so repeats
// sit in the same room as the notes they answer): echo (0..1 insert
// level; per track use `echo_send=`), echo_time (seconds, 0.02..2.5 —
// 60/bpm is a quarter note), echo_beats (the same in beats, 0..4: 0.75 is
// a dotted eighth, and it follows the tempo lane; 0 = echo_time counts; over
// 2.5 s it is halved until it fits), echo_feedback (0..0.95), echo_tone (Hz,
// the loop lowpass: each repeat a little darker), echo_pingpong (0..1,
// repeats alternate sides). A fixed 120 Hz high-pass in the loop thins
// each repeat so echoes never pile up under the music.
//
// The master peak control (limiter.rs; after the width, before the output
// trim): clip (dB of drive into a soft-knee clipper at the ceiling, 0 =
// out), limit (look-ahead brickwall limiter threshold, dBFS, -30..0, 0 =
// out: the mix comes up by -limit and is held under the ceiling),
// limit_ceiling (dBFS, -12..0, default -1), limit_release (seconds, default
// 0.08). Engaged, it replaces the engine's tanh soft limit (the ceiling is
// the bounce's true peak, the wave between the samples included), and a
// song that sets limit < 0 or clip > 0 anywhere runs it from the downbeat.
// The threshold is absolute: the loudest peak loses about (raw mix peak -
// limit - ceiling) dB. `limit_holds samples` on a line of its own holds the
// samples only and comes 12 of them sooner, as before 16 December 2026: for
// songs finished with that limiter.
//
// Out-of-range values are clamped to the parameter's range (`patina
// --params`) and the loader warns, one line each: "line 12: gain 3.8
// clamped to 4". So do the gate, vel=, a note's @ velocity, the sampler
// options and the values in a patch= file.
//
// The mix-bus compressor (buscomp.rs; SSL G-series bus comp, printing to
// the tape): comp_in (0 = out, 1 = in; plain sets), comp_threshold (dBFS
// peak, -48..0), comp_ratio (the ratio N:1, 1..20: 4 is 4:1; the card's
// switch has 2, 4 and 10, and before 11-05 songs wrote those as 0, 1, 2),
// comp_attack (0..5 = 0.1, 0.3, 1, 3, 10, 30 ms), comp_release (0..3 =
// 0.1, 0.3, 0.6, 1.2 s, 4 = AUTO) — the two switches and comp_in take
// plain sets — comp_makeup (dB, 0..15),
// comp_mix (0..1 parallel blend, 1 = compressor alone), comp_sc_hpf
// (sidechain high-pass Hz, 20..400; 20 = the card's own coupling).
//
// Rhythm section (the 909 board; 0..1 panel knobs, except the eight
// voice levels bd_ sd_ rs_ cp_ tm_ cr_ rd_level, linear gains to 4 = +12 dB over the
// panel's full 1, and hh_level to 16 = +24 dB, so a closed hat can be
// as loud as the kick to the ear, not just at peak): bd_level, bd_tune,
// bd_attack, bd_decay, bd_sweep, bd_sweep_time (seconds; 0 = stock 909),
// bd_sweep_curve (-1..1; 0 = linear in octaves), bd_drive, sd_level, sd_tune, sd_tone,
// sd_snappy, sd_decay, rs_level, rs_tune, cp_level, cp_decay, hh_level,
// hh_tune, hh_metal, ch_decay, oh_decay, tm_level, tm_decay, lt_tune,
// mt_tune, ht_tune (the toms, in semitones from E2, A2 and D3: ht_tune 2
// makes the high one an E3), cr_level, cr_tune, cr_decay, rd_level,
// rd_tune, rd_decay (crash and ride of either kit, the tuning in
// semitones from their own), dr_drive, dr_tone (bus lowpass:
// 1 = wire, 0 = felt blanket — the dusty-kit knob), dr_kit (0 = 909,
// 1 = break, as kit= sets it; from the next hit on), br_room and
// br_dust (the break kit's air and dirt), dr_909 (0 = 909,
// 1 = 909-first-kick, 2 = 909-first, as kit= sets it). Per kit track via
// `automate <track>.<knob>` (that track's board alone), or unscoped to
// turn every kit's board at once, as the panel does.
//
// The tape deck (per sampler track via `automate <track>.<param>`, or
// global to all slots): smp_pitch (semitones, -48..48 — four octaves of
// varispeed, enough for a tape-stop swoop), smp_start (0..1
// needle-drop point), smp_gain (0..2), smp_pan (-1..1), smp_attack,
// smp_release (seconds), smp_cutoff (Hz, 20000 = open), smp_res (0..1),
// smp_formant (semitones, -24..24: the throat moved without the pitch),
// smp_formant_keep (0..1: how much of each note's varispeed the throat
// refuses; 1 = the recording's own formants at every key and smp_pitch).
// The two need the slot's epochs, found at load for a `psola`/`formant`
// slot or any slot a smp_formant lane reaches.
//
// Kick-bass, walls and risers (voice-card knobs, so per track via
// `automate <track>.<param>` like cutoff): pitch_env (semitones, -48..96:
// every gated note STARTS this far above its own pitch and dives onto it;
// 0 = off), pitch_env_time (seconds of the dive, 0.001..4),
// pitch_env_curve (-1..1: 0 = straight in octaves, + = fast drop and a
// long settle — the kick's snap, - = slow start, fast landing). The tail
// holds the note's pitch, so the kick is also the bass, and the dive and
// the tail (decay, cutoff) shape separately. key_sync (1 = every gate
// restarts the oscillators at one phase, so every hit clicks alike).
// shaper (dB of drive, 0..48, into a waveshaper between the mixer and the
// ladder, so the ladder is its post-filter; 0 = out), shaper_mode (0
// tanh, 1 hard clip, 2 sine wavefolder). supersaw (0..1, crossfades
// oscillator 1 into seven detuned saws), supersaw_detune (0..1 spread),
// supersaw_mix (0..1, the six side saws against the centre one),
// osc1_level (0..1, oscillator 1 into the mixer). noise_osc (0..1, the
// card's own white noise ahead of the drive and ladder), noise_cutoff
// (Hz, 20..20000, its own resonant filter), noise_res (0..1), noise_mode
// (0 lowpass, 1 bandpass, 2 highpass). Switches take plain sets.
//
// Glitch inserts (glitch.rs), on one track's strip as `automate
// <track>.stutter`, or unscoped across the whole mix bus (after the tape,
// so the finished mix stutters and stops):
//   stutter N   beat repeat: from the moment it reaches N >= 1, the next
//               1/N note (8 an eighth, 16 a sixteenth, 64 a 64th; 12 an
//               eighth-note triplet) is caught and repeated until it goes
//               back to 0. Raising N while it runs shortens the repeat on
//               the caught audio, the roll into a drop:
//                 automate kick.stutter
//                   0 >12 8 >13 16 >14 32 >15 64 >16 0
//   reverse N   plays the track backwards in 1/N-note slices, one slice
//               behind (each slice is the one before it, reversed); 0 off
//   tape_stop B the tape winds down to a halt over B beats, pitch and
//               level falling together, then silence until it goes back
//               to 0, when the music returns live:
//                 automate tape_stop
//                   0 >60 4
//   stutter_halve H   while a stutter runs, halve its repeat every H
//               beats (1/16, 1/32, 1/64 ... down to 1/256); 0 holds it.
//               `stutter 16` with `stutter_halve 0.5` is the roll: two
//               16ths, four 32nds, eight 64ths, an eighth note each.
//   tape_stop_curve C the slowdown's shape, speed (1 - t/T)^C, latched
//               when a stop engages (0.25..4; 1, the default, is the
//               constant rate; 2 drops fast and drags a long tail).
// Lengths follow the song's tempo lane. Every seam is declicked.
//
// Buses: `bus NAME tracks=a,b,c [strip options]` mixes those tracks'
// strips (after their faders and pans) into one strip of its own, which
// takes every strip option and lane a track does: gain= pan= the sends,
// duck= duck_from= shape= (a step gate: shape=xx.x.xx.x.xx....), the EQ,
// the drive, comp=, and the glitch lanes (`automate music.stutter`).
// The members' own sends still reach the rooms around the bus, as on a
// console's group. A track sits on one bus at most; a bus takes tracks,
// not other buses, and plays no notes. Its stem is the group through it;
// a member's stem goes through its bus.
//   bus mix [gain= duck= duck_from= duck_at= duck_level= duck_attack= duck_hold= duck_release=
//            shape= shape_beats= shape_depth= shape_smooth= eq_low= eq_mid= eq_high= ...]
// is the whole mix after the tape and the bus glitch: its fader, EQ, duck
// and gate ride the finished two-track, and `automate mix.stutter` is the
// same insert as unscoped `automate stutter`.
//
// Cross-modulation (xmod.rs): any track's signal drives another track at
// audio rate. A route lives on the track it drives, naming its source
// (any track, defined anywhere in the song, itself included), with a depth
// that is a strip lane like gain (`automate lead.fm`):
//   fm_from=SRC fm=D       linear FM: the track's oscillators run at
//                          f0 (1 + D m), m = SRC's signal (1 = 0 dBFS); a
//                          sine of level A at fm puts sidebands at
//                          f0 +- k fm with Bessel amplitudes J_k(D A f0/fm).
//                          The frequency stops at 0 Hz (no through-zero).
//   filter_fm_from=SRC filter_fm=D   the cutoff moves D octaves (-8..8)
//                          per unit of m
//   ringmod_from=SRC ringmod=D   the track times (1 - D + D m): 1 = ring
//                          modulation (carrier gone), 0.5 = AM
//   feed_from=SRC feed=G   routed feedback: SRC's signal into this track's
//                          strip ahead of its glitch, EQ and drive, through
//                          feed_time (delay, seconds, 0..2), feed_tone
//                          (lowpass Hz, 20000 = open), a DC blocker, the
//                          gain G (0..2) and a safety limiter whose ceiling
//                          is feed_limit (dBFS, default -6). A loop with
//                          gain over 1 rings up to the ceiling and stays.
// FM and filter FM need a synth, vox (the carrier) or sampler track; ring
// and feed work on every track. The source is SRC's strip after its
// inserts and before its fader, so `gain=0` mutes a modulator that should
// only be heard through the track it drives; a track with no notes can
// take a feed (an effects bus). Routes read their sources one sample late,
// so any graph, loops included, runs in one pass.
//   track mod patch=deepsine gain=0         # heard only through lead
//   track lead fm_from=mod fm=3 ringmod_from=mod ringmod=0.2
//   track loop feed_from=loop feed=1.2 feed_time=0.0023 feed_tone=3000 dist=0.3
//
// Physical instruments (physical.rs), one per track, each its own stem:
//   string (string=pluck|strike|bow|none) is a digital waveguide: a delay
// loop whose phase at the note is exactly one period (every filter's delay
// counted), a loss filter giving the fundamental a T60 of str_decay
// seconds (0.05..60) and partial f the T60 str_decay / (1 + str_damp
// (f/f1 - 1)), and for stiffness a cascade of 8 to 32 allpasses fitted so
// partial k sits at k f0 sqrt(1 + B k^2), B = str_stiff (0..0.01): within
// 2 cents through the 16th partial up to 0.001 (piano-like), about 8 cents
// at 0.002; a stiffer low string runs out of loop and stretches less. The
// excitation enters str_pos of the way from the bridge (0.01..0.5,
// default 0.13; harmonics with a node there
// stay out): a pluck (noise one period long, brighter with str_hard and
// the velocity), a strike (a felt hammer, shorter and brighter with
// str_hard and the velocity), a bow (stick-slip friction: the velocity is
// the bow's speed, so its loudness, and str_pressure 0..1 a light to a
// heavy bow; clean Helmholtz motion near the bridge, str_pos 0.08..0.15,
// multi-slip further out), or none. A note-off lets the string ring on;
// str_mute (0..1) damps it, toward 60 ms at 1. 16 voices.
//   modal=bar|glass|plate|bell|string|gong|cymbal|NAME is a modal bank,
// the reference (specs/modal.py) line for line: one two-pole resonator
// per mode (up to 512), mode m at f0 ratio_m (1 + modal_stretch (ratio_m
// - 1)) with T60 modal_decay t60_m / (1 + modal_damp (ratio_m - 1)) and
// gain ratio_m^(modal_bright - 1), normalised; odd modes left, even right
// by modal_spread; the lowest modal_modes modes sound. modal_excite: 0
// strike (a mallet pulse, harder with modal_hard and the velocity), 1 a
// noise burst modal_burst seconds long, 2 a noise bow (sustained while the
// note is held), 3 none. modal_mute damps a released note. modal_seed
// (0 = free-running default, 1..65535 = fixed integer seed reset on each
// attack independent of allocated voice). 8 voices.
//   modes NAME ratio[:t60[:gain]] ...   a body of the song's own for
// modal=NAME (t60 default 3 s, gain default 1/ratio), defined above it.
//   excite=TRACK feeds TRACK's audio into the body: its raw output before
// its strip, so a source at gain=0 is silent in the mix and still drives
// it, times excite_gain (0..16). The instrument's notes tune the body and
// hold it open to the input, the gate shaped by attack= and release= on
// the track line (as are the bows). An excited body only listens unless
// its own excitation is set too (modal_excite=0 strikes it as well).
// Notes bend (`C4:2>G3` slides the string's stop, retunes the bank). Every
// knob is a track option, a lane (`automate wire.str_decay`), or unscoped
// turns every instrument that has it. On a sounding bank modal_decay,
// _damp, _stretch and _bright glide to a new value (~10 ms) and
// modal_spread pans across ~5 ms; a mode the count or the stretch drops
// dies away over ~20 ms rather than being cut, so lanes never click. An
// instrument's output bends under a ceiling of 16x a note's level (a long
// body driven hard through excite=), untouched below 70% of it.
//   modes chime 1 2.76:2 5.4:1:0.5
//   track drums kit=909
//   track plate modal=plate excite=drums modal_decay=2   # rung by the kit
//   track wire modal=string modal_excite=2 modal_stretch=0.002 modal_damp=0.2 modal_spread=0.4 attack=0.4
//   track cello string=bow str_pressure=0.6 str_pos=0.11 attack=0.15
//
// Piano (piano/): `track NAME piano` (a grand), `piano=brief` (the same
// grand, its notes dying sooner) or `piano=felt` (small, close, practice
// felt down) plays ordinary notes and chords. Its knobs are track options
// and lanes: pno_tone (felt, 0..1), pno_lid (dark..bright),
// pno_detune, pno_pedal (0..1, half-pedals between), pno_corda, pno_res
// (sympathetic strings), pno_noise, pno_width, pno_mic (close..room),
// pno_decay, pno_stretch (1 = stretched octaves, 0 = none):
//
//   track pno piano vel=0.4
//   [D3 A3]:4 F#5:2@0.5 E5:2@0.4
//   automate pno.pno_pedal
//   (0 R:0.2 1 R:3.8)x2
//
// The metal plate (plate/): `track NAME plate` (`plate=bronze|steel|brass|
// glass`) is one free square plate (`aspect=1.5` for a rectangle), solved for
// its 360 lowest modes, and everything touches it at a point. root=NOTE (or
// 17hz) makes it one plate of that fundamental, struck and bowed over and
// over; without it each struck note is a plate of its own. plt_excite: 0 a
// mallet (plt_hard 0 a big soft beater .. 1 brass) at plt_x, plt_y (0..1; a
// blow on a mode's nodal line leaves it silent), 1 a violin bow on the edge,
// 2 nothing but an excite= track. A bowed note sings one mode, a pure tone
// swelling from nothing over attack= and the bow's own grip (plt_force):
// the mode nearest the note, or plt_mode=N (1 the lowest), which is tuned
// onto the note (plt_tune=0 leaves it where it is). Velocity is the bow's
// speed, so its loudness, times the plt_speed lane. The bow finds the mode's
// antinode and the fingers its nodes (plt_aim=0: they stay at plt_x, plt_y
// and plt_touch_x, plt_touch_y); plt_touch is how hard the fingers damp the
// rest. plt_bloom is how thin the plate is: hit hard at 1 its pitch sags as
// it settles and its low modes boil up into the treble; 0 never does.
// plt_decay scales every T60, plt_damp the treble's losses, plt_hold the
// stand's grip at the centre; plt_bright tilts what is heard, plt_spread
// parts the pickups, plt_split (cents) pulls a square's twin modes apart, so
// they beat; plt_mute damps a released note; modes=N on the track line
// keeps the lowest N modes (a loud plate costs by their square or so).
//   track gong plate root=A0 plt_hard=0.2          # A0:8@1 blooms
//   track disc plate=steel root=17hz plt_excite=1 attack=3
//   automate disc.plt_mode
//   49 48:8 65:8
//
// Additive voice (additive.rs, the reference specs/additive.py, matched
// sample for sample): `track NAME additive` plays up to 512 sine partials
// a note, the harmonic series unless `additive=NAME` names a table:
//   partials NAME ratio[:amp[:pan]] ...   (amp 1, pan 0 when left out)
// Partial k of a note at f0, from its ratio r, amp a and pan p, sounds at
//   f0 r (1 + add_stretch (r - 1)) 2^(add_spread d_k / 1200)
// (d_k a fixed random detune in -1..1, add_spread in cents 0..1200), with
// amplitude a r^-add_tilt (tilt -2..4: 0 flat, 1 saw, 2 dark), the even
// partials times 1 - add_odd (1 leaves the odd ones, a square), times the
// comb 1 - add_comb_depth (0.5 + 0.5 cos(2 pi r add_comb_freq +
// add_comb_phase)) (comb_freq in cycles per harmonic, phase in radians:
// ramp it to sweep the notches through the spectrum, a phaser on the
// partials), panned p + add_width (+-1 alternating, scaled 0.5 + 0.5
// sin(2.4 k)). add_partials (1..512, default 64) sound; partials at or
// over 0.95 Nyquist drop out, and the total power stays the same whatever
// the count, tilt and comb do. Every knob glides toward its lane (~15 ms)
// and is read each 64 samples and glided across them, so any lane runs
// without clicks or zipper noise; each partial keeps its phase through
// every change. attack= and release= on the track line are
// the note's linear gate; velocity scales it. 8 voices. Notes bend, and
// tunings and cents notes play exactly.
//   partials organ 1 2:0.5 3:0.3:-0.5 4.2:0.2:0.5
//   track pad additive add_partials=256 add_tilt=0.7 add_spread=12 attack=1.5 release=3
//   [C3 G3 D4]:16
//   automate pad.add_comb_phase
//   0 25:16
//   track org additive=organ add_tilt=0
//
// The growl (growl.rs): `track NAME growl` is a throat. A pulse of air for
// every period, a second pair of folds above it that swings at a rate of its
// own and roughens it, and a mouth that walks by letters: a e i o u, r l w and
// m, up to 16 in a word. `growl` alone says roar, `growl=roar,wow` gives the
// track two paths, and a note may bring its own after everything else it has:
//   E1:2@0.9=roar      once over the note
//   G1:1=wow*2         twice a beat, there and back
//   A1:2=mia*-5        five times a beat, from the first letter each time
// (a new path joins the track's, up to 256; a note without letters does what
// the one before it did, or what the lanes grl_path and grl_walk say).
// grl_open (0 an m, 1 wide open, default 0.7), grl_rough (0 a steady buzz, 1
// all growl, default 0.5), grl_fold (the upper folds' own rate, 5..200 Hz,
// default 70: near a half or a third of the note they fall into step with it,
// and over three quarters of it they swing half as fast, or a quarter),
// grl_size (the throat in cm, 10..60, default 17.5, a man's), grl_breath
// (default 0.1). Knobs glide (~15 ms). attack= and release= are the note's
// gate, velocity scales it and opens the lips. 8 voices, no two notes alike,
// and every render the same. Notes bend and take tunings.
//   track beast growl grl_open=0.4 grl_size=24 attack=0.01 release=0.05
//   E1:2=roar E1:1>G1 B0:1=wow*2
//   automate beast.grl_open
//   0.4 1:4
//
// The granular engine (granular.rs), on one track's strip (after the
// glitch insert; track-line options `gran=0.6 gran_size=120` or lanes
// `automate pad.gran`) or unscoped across the whole mix bus (after the
// bus glitch). It records what it hears into a 12 s capture buffer from
// the downbeat and plays it back as overlapping Hann-windowed grains:
//   gran               wet/dry blend, 0..1 (0 = out, 1 = grains only)
//   gran_size          grain length, ms (2..2000, default 80)
//   gran_density       grains a second (0.5..500, default 20; N =
//                      density x size overlap, and past 2 the cloud
//                      scales by sqrt(2/N) to hold its loudness)
//   gran_pos           seconds behind the live input a grain reads
//                      (0..10); in a frozen buffer it scrubs through
//                      what was caught
//   gran_spray         random spread around gran_pos, +- seconds
//   gran_pitch         semitones (-24..24): each grain's read speed (an
//                      octave up reads twice the recording in the same
//                      gran_size, so the cloud keeps the tempo)
//   gran_pitch_scatter random spread around gran_pitch, +- semitones
//   gran_pan_scatter   each grain panned at random within +-this (0..1)
//   gran_reverse       the chance a grain plays backwards (0..1)
//   gran_freeze        1 stops the recording: the cloud keeps what it
//                      caught; 0 records again (plain sets)
//   gran_jitter        onset randomness: 0 a clock, 1 Poisson
//   gran_pitches=0,7,12  a pitch set (track-line option, or a
//                      `gran_pitches 0,7,12` line for the bus engine):
//                      each grain takes one interval at random, on top of
//                      gran_pitch and its scatter (semitones, at most 16);
//                      a set with no engine to draw it is an error
//                 track pad patch=aurora gran=0.7 gran_size=150 gran_spray=0.4
//                 automate pad.gran_freeze
//                   0 >16 1
// At density x size = 2 with no scatter the cloud is the input exactly,
// gran_pos late. A grain never reads ahead of the recording.
//
// The granular send: the same engine on its own bus, fed by `gran_send=`
// (0..1, a strip send like echo_send) on any tracks, its cloud returned
// into the mix bus ahead of the spring, echo and reverb (so the grains sit
// in the same rooms). Its knobs go on a `grains` line, written like a
// track line's, and its lanes are `automate grains.<knob>`; `gran` is the
// return level (default 1), and it hears only what is sent:
//                 grains gran_size=40 gran_density=60 gran_spray=0.8 gran_pitches=0,12,24,7 gran_reverse=0.5
//                 track wire string gran_send=0.6
//                 automate grains.gran_density
//                   15 275:12@exp
// A track cannot be named `grains`.
//
// Spectral inserts (spectral_fx.rs), one short-time FFT processor (2048
// points, 75% overlap) on a track's strip after the grains (track-line
// options or `automate pad.spec_freeze`), or unscoped across the mix bus
// after the bus grains. In signal order, each at rest passes untouched:
//   spec_morph  0..1: magnitudes crossfade toward the sound of the track
//               named by `spec_from=NAME` on this track's line (heard
//               before NAME's own strip: `gain=0` mutes NAME in the mix
//               and keeps it feeding the morph). Each bin keeps the phase
//               of the louder side, so 1 is NAME exactly.
//   spec_blur   seconds (0..10): each bin's level smears over this time
//               constant; tails ring on as tones at their own pitch
//   spec_freeze 0..1: the frame is caught the moment it leaves 0 and
//               held, each bin turning at its own frequency (a steady
//               chord, no frame-rate buzz); between 0 and 1 the held and
//               live frames crossfade; back to 0 lets go
//   spec_shift  Hz added to every partial (-4000..4000; inharmonic)
//   spec_pitch  semitones (-24..24): a pitch shift that keeps time (each
//               peak moves with its lobe, phases locked to it)
//   spec_gate   dB (0..96, 0 = out): keeps the bins within this much of
//               the frame's loudest, so noise and room fall away
//   spec_tilt   dB per octave about 1 kHz (-12..12)
//   spec_mix    wet/dry, 0..1 (default 1)
//                 track b patch=cassette-choir gain=0
//                 track a patch=aurora spec_from=b spec_blur=0.5
//                 automate a.spec_morph
//                   0 1:16@smooth
// The insert delays its track by one frame, 2048 samples (43 ms at
// 48 kHz). The song player builds it at the downbeat for any track a
// spectral lane or option touches, so the delay is constant all song.
//
// Binaural placement (binaural.rs), for headphones: on one track's strip in
// place of its pan (track-line options `azimuth=-60 distance=3` or lanes
// `automate bird.azimuth`; a placement belongs to one track, so an
// unscoped lane is an error). A modelled head (an 8.75 cm sphere with
// Brown-Duda head shadow, pinna and shoulder echoes) hears the track at a
// point around it:
//   azimuth    degrees: 0 ahead, 90 right, -90 left, 180 behind; past
//              +-180 it keeps turning (-720..720)
//   elevation  degrees, -90 below to 90 overhead
//   distance   metres from the head's centre (0.15..100, default 1): the
//              level falls as 1/d, the air takes the treble, and the sound
//              arrives its travel time late
//   orbit      degrees a second the azimuth keeps turning (-720..720)
//   pos_x pos_y pos_z  a straight-line offset, metres (x right, y ahead,
//              z up), added to the point the three above give
//   doppler    0..1 (default 1): how much of the travel time is heard; 1
//              is physical, and a moving source bends its pitch
//                 track bird patch=glintbell azimuth=-60 distance=3
//                 automate bird.azimuth
//                   -60 300:16@smooth
//                 track car patch=sunlead distance=3
//                 automate car.pos_x
//                   -40 40:6
// Each ear hears the source along its own path (around the head where the
// head is in the way), so the time and level differences and the Doppler
// bend come from the geometry. The sends hear the source at one level at
// any distance, so a far source is wetter, as in a room.
//
// Bodies (body.rs): a track heard inside a modelled object or room,
// `body=glass` on its track line (after the spectral inserts, before the
// EQ), or the whole mix bus with a `body` line (`body cathedral`, after
// the bus spectral inserts). The bodies: glass (a wine glass's ring
// modes), metal (a 1.2 mm steel box), wood (a plywood crate with a port),
// tube (a 2 m steel tube), room, hall, cathedral; `body=room..cathedral`
// (or `body room..cathedral`) morphs from the first to the second:
//   body_mix    the wet share, 0..1 (default 1: all inside the body)
//   body_morph  0..1, from the first body to the second
//                 track bell patch=mallet body=glass..cathedral body_mix=0.8
//                 automate bell.body_morph
//                   0 1:16@smooth
//                 body hall
//                 automate body_mix
//                   0.3
// Each body's impulse response is generated from its physics (its modes,
// image-source reflections off its walls, a diffuse tail with every
// frequency decaying at its own T60) at unit energy, and convolved with no
// latency. A morph passes through 17 bodies, the two ends and 15 between,
// all generated before the first sample. A body lane on a track without
// `body=`, or unscoped without a `body` line, is an error.

mod params;
pub mod places;
pub(crate) mod recordings;
mod round;
pub use params::*;
pub use round::Round;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::macros::Wiring;
use crate::voice_manager::{ParamValues, VoiceManager};
use places::{By, Piece, Place, Places};
use recordings::{Mono, Recordings};

// Automation curves are sampled at this many points per beat
const AUTOMATION_STEPS_PER_BEAT: f64 = 32.0;
/// A generative segment's default control rate. Fine enough that the
/// engine's 21 ms knob smoothing leaves no zipper under a fast lane (the
/// staircase sits at 256 Hz at 120 bpm, 30 dB down through the
/// smoother); a value that holds across steps sends one event, not many.
const GEN_STEPS_PER_BEAT: f64 = 128.0;

/// The score clock may deliberately enter audio-rate territory so a repeated
/// figure can accelerate continuously into a pitched blur. This is a song-DSL
/// limit, not the much narrower range of a conventional front-panel tempo knob.
/// 400 beats a second already puts a sixteenth-note figure at 1.6 kHz; past
/// it the tempo map's 1/32-beat grid step falls toward a single sample and
/// the clock can no longer place the notes it is asked for.
const MAX_SONG_BPM: f32 = 24_000.0;

/// The last beat a song may reach: over a day at 60 bpm, and a tempo map
/// of a few million steps.
const MAX_SONG_BEATS: f64 = 100_000.0;

/// The longest silence `gate` may carve off a note's end, in seconds:
/// enough to articulate a separation, never enough to eat a word.
const GATE_GAP_MAX_S: f64 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Lin,
    Exp,
    Log,
    Smooth,
    Step,
}

impl Shape {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "lin" => Shape::Lin,
            "exp" => Shape::Exp,
            "log" => Shape::Log,
            "smooth" => Shape::Smooth,
            "step" => Shape::Step,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Shape::Lin => "lin",
            Shape::Exp => "exp",
            Shape::Log => "log",
            Shape::Smooth => "smooth",
            Shape::Step => "step",
        }
    }

    pub(crate) fn interpolate(self, from: f32, to: f32, t: f32) -> f32 {
        let eased = match self {
            Shape::Lin => t,
            // Geometric interpolation for positive endpoints (perceptually even
            // for frequencies); fall back to an ease-in power curve otherwise
            Shape::Exp => {
                if from > 0.0 && to > 0.0 {
                    return from * (to / from).powf(t);
                }
                t * t
            }
            Shape::Log => 1.0 - (1.0 - t) * (1.0 - t),
            Shape::Smooth => t * t * (3.0 - 2.0 * t),
            Shape::Step => return if t >= 1.0 { to } else { from },
        };
        from + (to - from) * eased
    }
}

#[derive(Clone, Debug)]
pub enum EventKind {
    NoteOn {
        note: u8,
        velocity: f32,
        channel: u16,
    },
    NoteOff {
        note: u8,
        channel: u16,
    },
    Param {
        param: Param,
        value: f32,
        channel: u16,
    },
    /// A syllable for the voice box, fired `onset_lead_ms` BEFORE its
    /// note-on so the onset consonants speak early and the vowel lands
    /// on the beat (sung diction: the vowel owns the beat). `note` is
    /// the pitch the onset approaches; the note-on holds the nucleus. The
    /// next syllable is fired `next` seconds later.
    VoxLead {
        syl: crate::vox::Syllable,
        note: u8,
        velocity: f32,
        next: f32,
        /// When that note is, seconds from the song's start.
        at: f64,
    },
    /// A note bend (`C4:2>G3`): the note just struck on `channel` glides
    /// `semitones` from its own pitch over `seconds` (its held length),
    /// along the track's `bend_curve`. Sorts right after its note-on.
    Bend {
        note: u8,
        channel: u16,
        semitones: f32,
        seconds: f64,
    },
    /// A tuned note's offset: the note-on that follows on `channel` and
    /// `note` sounds `cents` away from the key's 12-TET pitch (a tuning, a
    /// `+13.7c` note, a `220hz` note). Sorts right before its note-on.
    Tune {
        note: u8,
        channel: u16,
        cents: f32,
    },
    /// How long the note-on that follows on `channel` is written, for a
    /// `synth` block that shapes its sound over the note (synth/) and a growl
    /// whose mouth walks over it. Sorts right before its note-on; only their
    /// tracks carry these.
    Length { channel: u16, seconds: f64 },
    /// The song's beat clock: at this event the song is at `beat`, moving
    /// at `bpm` until the next one. Every song carries these, and so does a
    /// .mid file that counts in beats: one at the downbeat, then one wherever
    /// the tempo moves.
    Clock { beat: f64, bpm: f64 },
    /// A listed sidechain hit (`duck_at=`): the strip on `channel` ducks.
    DuckHit { channel: u16 },
    /// A pick on a slice track (`slice=N`): a tape head on one slice.
    SliceOn {
        channel: u16,
        hit: crate::sampler::SliceHit,
    },
    /// A guitar track's hands (guitar/score.rs); a span's end beat
    /// becomes seconds like a Bend's. Sent `ahead` seconds before it is
    /// due (`guitar::LEAD_S`, less at the song's start), so a pluck's push
    /// can start early and the string lets go on the beat.
    Guitar {
        channel: u16,
        ev: crate::guitar::GtrEvent,
        ahead: f64,
        /// When it is due, seconds from the song's start (its beat): with
        /// the track and the string, what identifies a note for its
        /// `gtr_human` scatter.
        at: f64,
    },
    /// A violin track's bowing, fingering, pizzicato and vibrato (strings/violin_score.rs).
    Violin {
        channel: u16,
        ev: crate::strings::violin::VlnEvent,
        ahead: f64,
        at: f64,
    },
}

impl EventKind {
    /// Whether the instrument on `channel` could answer to this event: its
    /// own events, and whatever is said to the whole engine.
    pub(crate) fn is_for_instrument(&self, channel: u16) -> bool {
        match *self {
            EventKind::NoteOn { channel: c, .. }
            | EventKind::NoteOff { channel: c, .. }
            | EventKind::Bend { channel: c, .. }
            | EventKind::Tune { channel: c, .. }
            | EventKind::Length { channel: c, .. }
            | EventKind::Guitar { channel: c, .. }
            | EventKind::Violin { channel: c, .. } => c == channel,
            EventKind::Param { channel: c, .. } => c == channel || c == 0,
            EventKind::Clock { .. } => true,
            EventKind::VoxLead { .. } | EventKind::DuckHit { .. } | EventKind::SliceOn { .. } => false,
        }
    }

    /// The track it is for. None: all of them, or the voice box.
    pub(crate) fn channel_mut(&mut self) -> Option<&mut u16> {
        match self {
            EventKind::NoteOn { channel, .. }
            | EventKind::NoteOff { channel, .. }
            | EventKind::Param { channel, .. }
            | EventKind::Bend { channel, .. }
            | EventKind::Tune { channel, .. }
            | EventKind::Length { channel, .. }
            | EventKind::DuckHit { channel }
            | EventKind::SliceOn { channel, .. }
            | EventKind::Guitar { channel, .. }
            | EventKind::Violin { channel, .. } => Some(channel),
            EventKind::VoxLead { .. } | EventKind::Clock { .. } => None,
        }
    }

    /// Whether the master chain could answer to this event: the clock, and
    /// every parameter but the ones a track's own strip keeps.
    pub(crate) fn is_for_master(&self) -> bool {
        use crate::voice_manager::MIX_CHANNEL;
        match *self {
            EventKind::Clock { .. } => true,
            EventKind::Param { param, channel, .. } => {
                matches!(channel, 0 | MIX_CHANNEL | crate::granular::GRAN_SEND_CHANNEL)
                    || !(param.is_on_the_strip() || param.macro_slot().is_some())
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SongEvent {
    pub time: f64, // seconds from song start, when it is sent
    pub kind: EventKind,
}

impl SongEvent {
    /// When the event takes effect: its time, or for a guitar event sent
    /// ahead, its beat.
    pub fn at(&self) -> f64 {
        match self.kind {
            EventKind::Guitar { ahead, .. } => self.time + ahead,
            EventKind::Violin { ahead, .. } => self.time + ahead,
            _ => self.time,
        }
    }
}

/// A parsed song: the timed events plus each patch channel's parameter
/// snapshot (channel N+1 = channels[N]; channel 0 is the live panel).
#[derive(Clone)]
pub struct Song {
    pub events: Vec<SongEvent>,
    /// Exact offline-render allowance after the last event.
    pub tail_seconds: f64,
    pub channels: Vec<ParamValues>,
    /// A recorded vocoder modulator (`wav=` on a vox track): mono samples
    /// and their source rate, resampled by the engine on registration.
    pub vox_wav: Option<Arc<Mono>>,
    /// The performance pitch line (`pitch=` on a vox track): MIDI note
    /// numbers in a float32 wav, on the modulator's clock.
    pub vox_pitch: Option<Arc<Mono>>,
    /// The tape deck: slot i (= channel SAMPLER_CHANNEL_BASE + i) holds a
    /// loaded reel and its transport, from `sample=` tracks.
    pub samplers: Vec<crate::sampler::SamplerSlot>,
    /// Every `track` line's name and the channel it landed on, in file
    /// order — the map that stem bounces and event exports speak.
    pub tracks: Vec<(String, u16)>,
    /// Strip routing set once at the downbeat: sidechain keys and shapers.
    pub mix: SongMix,
    /// Physical-model instruments: instrument i (= channel
    /// physical::INSTRUMENT_CHANNEL_BASE + i) from `string` / `modal=` tracks.
    pub instruments: Vec<crate::physical::InstrumentSpec>,
    /// What the parser had to change to play the song (a value clamped
    /// into its parameter's range), one line each, e.g.
    /// "line 12: gain 3.8 clamped to 4". The loader prints them.
    pub warnings: Vec<String>,
    /// `bounce` lines: spans of the song rendered to reels for the
    /// sampler tracks that play them (`sample=@NAME`), filled at load.
    pub bounces: Vec<Bounce>,
    /// `vocal=` tracks: recorded takes tuned at load (src/tune), each
    /// playing on its tape-deck slot from its `at=` beat.
    pub vocals: Vec<crate::tune::Vocal>,
    /// `recording_chain tilt= corner=`: a fit to one recording's chain
    /// (microphones, placement, EQ) on the finished mix, offline renders
    /// only. Not part of any instrument (src/recchain.rs).
    pub recording_chain: Option<crate::recchain::RecordingChain>,
    /// Beats and section names to seconds, for `--range` (audition.rs).
    pub clock: SongClock,
    /// What the tape deck and the voice box play, alone, for `lead_s`
    /// seconds before the first sample: a song cut to start in its middle
    /// (audition.rs) has its long recordings under way. Empty otherwise.
    pub lead: Vec<SongEvent>,
    pub lead_s: f64,
    /// A bounce that starts late: `lead` is its kits' hits and every setting
    /// from the first beat on, for the drum boards and the master chain.
    pub runs_on: bool,
}

/// A song's time map as a renderer needs it after parsing.
#[derive(Clone, Default)]
pub struct SongClock {
    /// `section` lines: name -> (first beat, end beat).
    pub sections: std::collections::HashMap<String, (f64, f64)>,
    /// `meter` lines: where bar `m17` starts.
    pub bars: crate::bars::Bars,
    /// `round 8 bars`: played live, it goes round.
    pub round: Option<Round>,
    /// Beats to seconds through the tempo lane (None for a MIDI file).
    pub time_of: Option<Arc<dyn Fn(f64) -> f64 + Send + Sync>>,
}

/// A `bounce NAME from A..B tracks=x,y` line: the song's own render of
/// that span (of those tracks, or of the whole mix), un-normalized and
/// through the master chain, as a reel at 48 kHz.
#[derive(Clone, Debug, PartialEq)]
pub struct Bounce {
    pub name: String,
    pub from_beat: f64,
    pub to_beat: f64,
    /// The span through the tempo lane, in seconds.
    pub from_s: f64,
    pub to_s: f64,
    /// The channels it hears (a bus brings its tracks); None = the mix.
    pub tracks: Option<Vec<u16>>,
    /// The slots that play it, with the reel preparation their track
    /// lines asked for, run once the bounce exists: (slot, bits=, rate=,
    /// seconds the `beats=` fit stretches the region to).
    pub reels: Vec<(usize, Option<u32>, Option<u32>, Option<f64>)>,
}

/// The mixer-strip routing a song's track lines declare.
#[derive(Clone, Default)]
pub struct SongMix {
    /// `duck_from=`: (keyed strip's channel, one of its keys).
    pub duck_keys: Vec<(u16, crate::voice_manager::DuckKey)>,
    /// `shape=`: (channel, its tempo-synced volume shaper).
    pub shapers: Vec<(u16, crate::inserts::Shaper)>,
    /// Cross-track routes (`fm_from=`, `filter_fm_from=`,
    /// `ringmod_from=`, `feed_from=`; xmod.rs).
    pub routes: Vec<crate::xmod::Route>,
    /// `spec_from=`: (morphing strip's channel, the source track's).
    pub spec_sources: Vec<(u16, u16)>,
    /// `gran_pitches=` and the `gran_pitches` line: (channel, 0 for the
    /// bus engine, GRAN_SEND_CHANNEL for the send; its pitch set).
    pub gran_pitches: Vec<(u16, Vec<f32>)>,
    /// `body=` and the `body` line: (channel, 0 for the bus; the body;
    /// the body its morph runs to).
    pub bodies: Vec<(u16, crate::body::BodyKind, Option<crate::body::BodyKind>)>,
    /// `bus NAME tracks=a,b`: (the bus's channel, its member channels);
    /// `bus mix` is (MIX_CHANNEL, none).
    pub buses: Vec<(u16, Vec<u16>)>,
    /// `duck_at=`: strips keyed by the song's listed hits.
    pub duck_lists: Vec<u16>,
    /// `glide_from=any`: tracks that glide from the last note of any track.
    pub glide_from_any: Vec<u16>,
    /// `words=wait`: a word of the voice box waits for the last one's end.
    pub words_wait: bool,
    /// `wow=` `flutter=` `age=` `hiss=`: (channel, how late its tape plays);
    /// found by worn::even_out.
    pub worn: Vec<(u16, u32)>,
    /// The macros of channels without a patch: instruments, kits, tapes,
    /// buses, and the panel's (0).
    pub macros: Vec<(u16, Wiring)>,
    /// `limit_holds samples`: the limiter reads no curve between them.
    pub limit_holds_samples: bool,
    /// The strips of recorded voices that stand outside the default room
    /// (`voices_aside`).
    pub aside: Vec<u16>,
}

/// `0,7,12`: a granular pitch set, semitones (-24..24, at most 16).
fn parse_pitch_set(spec: &str) -> Result<Vec<f32>, String> {
    let set = spec
        .split(',')
        .map(|t| {
            t.trim()
                .parse_finite::<f32>()
                .ok()
                .filter(|v| (-24.0..=24.0).contains(v))
                .ok_or_else(|| format!("gran_pitches: '{t}' is not a semitone interval in -24..24"))
        })
        .collect::<Result<Vec<f32>, String>>()?;
    if set.len() > crate::granular::MAX_PITCHES {
        return Err(format!("gran_pitches: at most {} intervals", crate::granular::MAX_PITCHES));
    }
    Ok(set)
}

/// `glass` or `room..cathedral`: a body, and the body its morph runs to.
fn parse_body(
    spec: &str,
) -> Result<(crate::body::BodyKind, Option<crate::body::BodyKind>), String> {
    use crate::body::BodyKind;
    let one = |n: &str| {
        BodyKind::from_name(n)
            .ok_or_else(|| format!("unknown body '{n}' (bodies: {})", BodyKind::NAMES))
    };
    match spec.split_once("..") {
        Some((a, b)) => Ok((one(a)?, Some(one(b)?))),
        None => Ok((one(spec)?, None)),
    }
}

/// A rest this short is rounding noise from a generator, not a rest:
/// it plays as nothing (`R:0` used to be a hard error).
pub(crate) const REST_EPSILON_BEATS: f64 = 1e-6;

/// Seconds rendered after the last event unless a song says otherwise.
pub(crate) const DEFAULT_TAIL_SECONDS: f64 = 4.0;

pub fn load_song(path: &str) -> Result<Song, String> {
    load_song_with_patch(path, None)
}

/// Load a song, or import a Standard MIDI File (`.mid`/`.midi`, see
/// src/midi_file.rs) whose melodic channels all play `patch`
/// (`patches/NAME.patch`; Init when None). A song file names its voices
/// per track (`patch=`), so an override for one is refused rather than
/// silently ignored.
pub fn load_song_with_patch(path: &str, patch: Option<&str>) -> Result<Song, String> {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "mid" || ext == "midi" {
        #[cfg(feature = "app")]
        return crate::midi_file::load(path, patch);
        #[cfg(not(feature = "app"))]
        return Err(format!(
            "'{}': MIDI file import is part of the app build",
            path
        ));
    }
    if let Some(name) = patch {
        return Err(format!(
            "patch '{}' applies to MIDI files; '{}' picks its voices per track (patch=)",
            name, path
        ));
    }
    let text = text_of(path).map_err(|e| format!("could not read song file {e}"))?;
    read_song(path, &text)
}

/// What a song's file says. If Patina was stopped just when it gave its place to a new text, it gets
/// its name back first (src/aside.rs). If a byte in it is no text (from an old editor, or a disk that
/// fails), this says where it is, so that somebody can mend it.
pub fn text_of(path: impl AsRef<std::path::Path>) -> Result<String, String> {
    let path = path.as_ref();
    let bytes = crate::aside::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| {
        let good = String::from_utf8_lossy(&e.as_bytes()[..e.utf8_error().valid_up_to()]);
        let (line, before) = good.split('\n').enumerate().last().unwrap_or((0, ""));
        let place = if before.is_empty() { "its beginning".to_string() } else { format!("what follows `{before}`") };
        format!("{}: line {}: {place} is no text. Write it again there, and save the file as UTF-8", path.display(), line + 1)
    })
}

/// The song this text says, if it stands in the file at `path`: it finds what
/// lies next to that. What had to be clamped is printed.
pub fn read_song(path: &str, text: &str) -> Result<Song, String> {
    read_song_on(path, text, &mut Recordings::default())
}

/// The same, with the recordings of the text that was read before.
pub(crate) fn read_song_on(path: &str, text: &str, recordings: &mut Recordings) -> Result<Song, String> {
    let song = parse_song_in(text, std::path::Path::new(path).parent(), recordings)?;
    // A generator's systematic slip can clamp thousands of values: the
    // first ones say what and where, the count says how many
    const SHOWN: usize = 20;
    for w in song.warnings.iter().take(SHOWN) {
        eprintln!("warning: {}", w);
    }
    if song.warnings.len() > SHOWN {
        eprintln!(
            "warning: ... and {} more values clamped",
            song.warnings.len() - SHOWN
        );
    }
    Ok(song)
}

/// Parse song text directly (the `--say` builder and tests use this).
pub fn parse_song_text(text: &str) -> Result<Song, String> {
    parse_song(text)
}

pub(crate) fn dispatch(vm: &mut VoiceManager, kind: &EventKind) {
    match kind {
        &EventKind::NoteOn {
            note,
            velocity,
            channel,
        } => vm.note_on_channel(note, velocity, channel),
        &EventKind::NoteOff { note, channel } => vm.note_off_channel(note, channel),
        // (the player's hands and foot have wheels and a pedal of their own)
        &EventKind::Param { param: Param::PitchBendSemis, value, channel: 0 } => vm.set_song_bend(value),
        &EventKind::Param { param: Param::ModWheel, value, channel: 0 } => vm.set_song_mod_wheel(value),
        // (a .mid file's instrument has its own; no track of a .song can)
        &EventKind::Param { param: Param::PitchBendSemis, value, channel } => vm.set_channel_bend(channel, value),
        &EventKind::Param { param: Param::ModWheel, value, channel } => vm.set_channel_mod_wheel(channel, value),
        &EventKind::Param { param: Param::SustainPedal, value, .. } => vm.set_song_pedal(value >= 0.5),
        &EventKind::Param {
            param,
            value,
            channel,
        } => vm.set_channel_param(channel, param, value),
        EventKind::VoxLead {
            syl,
            note,
            velocity,
            next,
            ..
        } => {
            vm.vox_speak(&syl.phones, syl.boundary, *note, *velocity);
            vm.vox_next_in(*next);
        }
        &EventKind::Bend {
            note,
            channel,
            semitones,
            seconds,
        } => vm.bend_note(channel, note, semitones, seconds as f32),
        &EventKind::Length { channel, seconds } => vm.set_note_length(channel, seconds),
        &EventKind::Clock { beat, bpm } => vm.set_song_clock(beat, bpm),
        &EventKind::DuckHit { channel } => vm.duck_hit(channel),
        EventKind::SliceOn { channel, hit } => vm.slice_on(*channel, hit),
        EventKind::Guitar { channel, ev, ahead, at } => vm.guitar_event(*channel, ev, *ahead, *at),
        EventKind::Violin { channel, ev, ahead, at } => vm.violin_event(*channel, ev, *ahead, *at),
        &EventKind::Tune {
            note,
            channel,
            cents,
        } => vm.set_note_tune(channel, note, cents),
    }
}

/// Which of the engine's stages a song is being set up on (pipeline.rs).
#[derive(Clone, Copy)]
pub(crate) enum Part<'a> {
    Whole,
    /// Every source but the instruments in `ahead`, and the strips.
    Desk { ahead: &'a [usize] },
    /// One instrument; `open`: its strip on the desk runs through silence.
    Ahead { index: usize, open: bool },
    /// The master chain; which halves of it this engine runs.
    Master { effects: bool, out: bool },
    /// These tracks, for an engine that plays already (`VoiceManager::take_in`), and
    /// the buses.
    Joining(&'a [u16]),
}

/// Does this put the master peak control in the song's path?
fn limits(e: &SongEvent) -> bool {
    match e.kind {
        EventKind::Param { param: Param::Limit, value, .. } => value < 0.0,
        EventKind::Param { param: Param::Clip, value, .. } => value > 0.0,
        _ => false,
    }
}

/// What an engine has to build before a song begins because one of its events asks
/// for it, and on which channel (0: for the whole song).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Need {
    /// The voice box. (A song that never speaks goes without: in its default
    /// circuit its silence is zeros.)
    Voice,
    /// A granular strip, or the bus engine, records from the downbeat, so its buffer
    /// already holds the track when the first grain starts. And a track sending to
    /// the granular send builds the send engine.
    Grains,
    /// A spectral insert delays its track by a frame: built at the downbeat, the
    /// delay is there from the first sample, never mid-song.
    Spectrum,
    /// A song that limits or clips anywhere runs the master peak control from its
    /// downbeat (see VoiceManager::arm_master_peak).
    Limiter,
    /// A throat lane on the voice box or a slot needs its recording's glottal epochs,
    /// found once at the start rather than mid-song.
    Throat,
    /// A placed track is binaural from the downbeat: its pan never gives way to the
    /// head mid-song.
    Head,
}

impl Song {
    pub(crate) fn needs(&self) -> std::collections::BTreeSet<(Need, u16)> {
        use crate::granular::GRAN_SEND_CHANNEL;
        use crate::vox::VOX_CHANNEL;
        let speaks = |e: &SongEvent| match e.kind {
            EventKind::VoxLead { .. } => true,
            EventKind::NoteOn { channel, .. } => channel == VOX_CHANNEL,
            EventKind::Param { param, value, .. } => param == Param::VoxModeSel && value != 0.0,
            _ => false,
        };
        let mut needs = std::collections::BTreeSet::new();
        if self.lead.iter().chain(&self.events).any(speaks) {
            needs.insert((Need::Voice, 0));
        }
        for e in &self.events {
            let EventKind::Param { param, value, channel } = e.kind else { continue };
            let kinds = [
                (param.is_granular(), Need::Grains, channel),
                (param == Param::GranSend && value > 0.0, Need::Grains, GRAN_SEND_CHANNEL),
                (param.is_spectral(), Need::Spectrum, channel),
                (param.is_binaural(), Need::Head, channel),
                (limits(e), Need::Limiter, 0),
                (param == Param::VoxFormant, Need::Throat, VOX_CHANNEL),
                (matches!(param, Param::SmpFormant | Param::SmpFormantKeep), Need::Throat, channel),
            ];
            needs.extend(kinds.iter().filter(|k| k.0).map(|k| (k.1, k.2)));
        }
        needs
    }
}

fn register_channels(vm: &mut VoiceManager, song: &Song) {
    register_part(vm, song, Part::Whole)
}

pub(crate) fn register_part(vm: &mut VoiceManager, song: &Song, part: Part) {
    use crate::granular::GRAN_SEND_CHANNEL;
    let joins = |channel: u16| !matches!(part, Part::Joining(tracks) if !tracks.contains(&channel));
    // (ahead of the macros: one that turns a tape up would build a machine
    // that plays as late as any can)
    if !matches!(part, Part::Ahead { .. }) {
        for &(channel, steps) in song.mix.worn.iter().filter(|w| joins(w.0)) {
            vm.arm_worn(channel, steps);
        }
    }
    for (channel, p) in (1..).zip(&song.channels).filter(|p| joins(p.0)) {
        vm.set_channel_params(channel, *p);
    }
    vm.set_song_sings(song.tracks.iter().any(|t| t.1 == crate::vox::VOX_CHANNEL));
    for &(channel, wiring) in song.mix.macros.iter().filter(|m| joins(m.0)) {
        let wiring = match part {
            // (its strip is on the desk)
            Part::Ahead { .. } if channel != 0 => wiring.only(|p| {
                crate::physical::is_instrument_param(p) || matches!(p, Param::Attack | Param::Release)
            }),
            _ => wiring,
        };
        vm.set_macros(channel, wiring);
    }
    if let Part::Ahead { index, open } = part {
        vm.set_instrument(index, &song.instruments[index]);
        if open {
            vm.hold_strip_open(crate::physical::INSTRUMENT_CHANNEL_BASE + index as u16);
        }
        return;
    }
    // Which inserts are this part's: the master chain has the bus's (channel
    // 0) and the send engine, the desk has every strip's
    let ours = |channel: u16| match part {
        Part::Whole => true,
        Part::Master { .. } => matches!(channel, 0 | GRAN_SEND_CHANNEL),
        _ => !matches!(channel, 0 | GRAN_SEND_CHANNEL) && joins(channel),
    };
    let needs = song.needs();
    let on = |what: Need| needs.iter().filter(move |n| n.0 == what).map(|n| n.1);
    if !matches!(part, Part::Master { .. }) && on(Need::Voice).next().is_some() {
        vm.wake_vox();
    }
    // Every kit track's board exists from the first sample, as board 0
    // always has, so unscoped drum automation at beat 0 reaches them all
    if !matches!(part, Part::Master { .. }) {
        for &(_, channel) in song.tracks.iter().filter(|t| joins(t.1)) {
            vm.add_kit(channel);
        }
    }
    for channel in on(Need::Grains).filter(|&c| ours(c)) {
        vm.arm_granular(channel);
    }
    for (channel, set) in song.mix.gran_pitches.iter().filter(|g| ours(g.0)) {
        vm.set_gran_pitches(*channel, set);
    }
    for channel in on(Need::Spectrum).filter(|&c| ours(c)) {
        vm.arm_spectral(channel);
    }
    if !matches!(part, Part::Master { .. }) {
        for &(channel, source) in song.mix.spec_sources.iter().filter(|s| joins(s.0)) {
            vm.set_spec_source(channel, source);
        }
    }
    // Every body (and every body a morph passes through) is generated
    // here, before the first sample
    for &(channel, a, b) in song.mix.bodies.iter().filter(|b| ours(b.0)) {
        vm.arm_body(channel, a, b);
    }
    if on(Need::Limiter).next().is_some() {
        vm.arm_master_peak();
        if song.mix.limit_holds_samples {
            vm.limit_holds_samples();
        }
    }
    if matches!(part, Part::Master { .. }) {
        return;
    }
    let sings = joins(crate::vox::VOX_CHANNEL);
    if sings && needs.contains(&(Need::Throat, crate::vox::VOX_CHANNEL)) {
        vm.vox.prepare_formant();
    }
    for channel in on(Need::Head).filter(|&c| joins(c)) {
        vm.arm_binaural(channel);
    }
    if let Some((samples, rate)) = song.vox_wav.as_deref().filter(|_| sings) {
        vm.set_vox_wav(samples, *rate);
    }
    if let Some((samples, rate)) = song.vox_pitch.as_deref().filter(|_| sings) {
        vm.set_vox_pitch(samples, *rate);
    }
    for (i, slot) in song.samplers.iter().enumerate() {
        let mut slot = slot.clone();
        let ch = crate::sampler::SAMPLER_CHANNEL_BASE + i as u16;
        if !joins(ch) {
            continue;
        }
        slot.cfg.formant |= moves_throat(song, ch);
        vm.set_sampler_slot(i, slot);
    }
    for (i, spec) in song.instruments.iter().enumerate() {
        match part {
            Part::Desk { ahead } if ahead.contains(&i) => vm.set_ahead(i),
            Part::Joining(_) if !joins(crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16) => {}
            _ => vm.set_instrument(i, spec),
        }
    }
    for (bus, members) in &song.mix.buses {
        vm.set_bus(*bus, members);
    }
    vm.set_aside(&song.mix.aside);
    for &(channel, key) in song.mix.duck_keys.iter().filter(|k| joins(k.0)) {
        vm.add_duck_key(channel, key);
    }
    for &channel in song.mix.duck_lists.iter().filter(|&&c| joins(c)) {
        vm.set_duck_listed(channel);
    }
    for &channel in &song.mix.glide_from_any {
        vm.set_glide_from_any(channel);
    }
    vm.set_words_wait(song.mix.words_wait);
    for (channel, shaper) in song.mix.shapers.iter().filter(|s| joins(s.0)) {
        vm.set_shaper(*channel, shaper.clone());
    }
    for &route in song.mix.routes.iter().filter(|r| joins(r.dst)) {
        vm.add_route(route);
    }
}

/// Tell every word how long after it the next one begins.
fn time_the_words(events: &mut [SongEvent]) {
    let mut spoken = f64::INFINITY;
    for e in events.iter_mut().rev() {
        if let EventKind::VoxLead { next, .. } = &mut e.kind {
            *next = (spoken - e.time) as f32;
            spoken = e.time;
        }
    }
}

/// Play a cut song's `lead` on `part`'s engine, unheard, before its first sample.
pub(crate) fn lead_in(vm: &mut VoiceManager, song: &Song, sample_rate: f64, part: Part) {
    let (master, effects, out) = match part {
        Part::Master { effects, out } => (true, effects, out),
        Part::Desk { .. } => (false, false, false),
        // (the engine it joins plays already)
        Part::Joining(_) => return,
        _ => (false, true, true),
    };
    if master && !song.runs_on {
        return;
    }
    let mut next = 0;
    for frame in 0..(song.lead_s * sample_rate).round() as usize {
        let t = frame as f64 / sample_rate;
        while next < song.lead.len() && song.lead[next].time <= t {
            match song.lead[next].kind {
                ref kind if master && !kind.is_for_master() => {}
                EventKind::NoteOn { note, velocity, channel } if song.runs_on => vm.hit_board(channel, note, velocity),
                ref kind => dispatch(vm, kind),
            }
            next += 1;
        }
        if !song.runs_on {
            vm.run_recordings();
            continue;
        }
        vm.turn_macros();
        if !master {
            vm.run_boards();
        }
        vm.run_master(effects, out);
    }
    for e in &song.lead[next..] {
        dispatch(vm, &e.kind);
    }
}

/// A sample-accurate offline bounce. Audio is generated on demand; keeping
/// a long song in memory is the caller's explicit choice via `collect()`.
pub struct OfflineRender<'a> {
    engine: OfflineEngine<'a>,
    tracks: &'a [(String, u16)],
    frame: usize,
    total: usize,
    /// the song's `recording_chain`, on the finished mix
    chain: Option<crate::recchain::ChainFilter>,
}

enum OfflineEngine<'a> {
    /// The engine as it is played live, one sample at a time.
    Serial(Box<Serial<'a>>),
    /// The same samples from several threads (pipeline.rs), a block at a
    /// time: the block being handed out, and how far into it we are.
    Threads(crate::pipeline::Pipeline, [Vec<(f32, f32)>; 1], usize),
}

struct Serial<'a> {
    vm: VoiceManager,
    events: &'a [SongEvent],
    next_event: usize,
    sample_rate: f64,
    peak_voices: usize,
}

/// Voice cards an offline bounce runs. Unison multiplies voice demand, and
/// 64 distinct boards keep busy arrangements from stealing held notes.
pub(crate) const OFFLINE_CARDS: usize = 64;

impl OfflineRender<'_> {
    /// Render this bounce's voice cards on `lanes` threads (see
    /// `VoiceManager::set_card_lanes`). Bit-identical to the serial loop.
    /// (A threaded render takes its lanes when it is built.)
    pub fn with_card_lanes(mut self, lanes: usize) -> Self {
        if let OfflineEngine::Serial(s) = &mut self.engine {
            s.vm.set_card_lanes(lanes);
        }
        self
    }

    /// The lanes as if they had just stalled: the first `rounds` samples'
    /// cards render on one thread, then the lanes resume (tests).
    #[cfg(test)]
    fn with_stalled_lanes(mut self, rounds: usize) -> Self {
        if let OfflineEngine::Serial(s) = &mut self.engine {
            s.vm.stall_card_lanes(rounds);
        }
        self
    }

    pub fn peak_voices(&self) -> usize {
        match &self.engine {
            OfflineEngine::Serial(s) => s.peak_voices,
            OfflineEngine::Threads(p, ..) => p.stats().0,
        }
    }

    /// One warning per track that lost sound to the voice cap so far: a
    /// new note found all 64 voice cards (or the tape deck's heads)
    /// sounding and cut one of that track's, with when it first happened.
    pub fn steal_warnings(&self) -> Vec<String> {
        match &self.engine {
            OfflineEngine::Serial(s) => steal_warnings(s.vm.voice_steals(), self.tracks, OFFLINE_CARDS),
            OfflineEngine::Threads(p, ..) => steal_warnings(&p.stats().1, self.tracks, OFFLINE_CARDS),
        }
    }
}

/// The voice-cap warnings for `steals` (see `OfflineRender::steal_warnings`).
pub fn steal_warnings(
    steals: &[crate::voice_manager::VoiceSteal],
    tracks: &[(String, u16)],
    cards: usize,
) -> Vec<String> {
    let name = |ch: u16| -> String {
        let names: Vec<&str> = tracks
            .iter()
            .filter(|(_, c)| *c == ch)
            .map(|(n, _)| n.as_str())
            .collect();
        match names.len() {
            0 if ch == 0 => "the panel".to_string(),
            0 => format!("channel {}", ch),
            _ => format!("'{}'", names.join("'/'")),
        }
    };
    steals
        .iter()
        .map(|s| {
            let what = if s.head {
                format!(
                    "the tape deck's {} heads were all playing",
                    crate::sampler::NUM_HEADS
                )
            } else {
                format!("all {} voice cards were sounding", cards)
            };
            match (s.first_held, s.first_tail) {
                (Some((t, by)), _) => format!(
                    "voice cap: track {} lost a held note at {:.2} s to a note on {} ({}); \
                     {} held note{} and {} release tail{} cut in all",
                    name(s.victim),
                    t,
                    name(by),
                    what,
                    s.held,
                    if s.held == 1 { "" } else { "s" },
                    s.tails,
                    if s.tails == 1 { "" } else { "s" },
                ),
                (None, Some((t, by))) => format!(
                    "voice cap: track {} had a release tail cut at {:.2} s by a note on {} ({}); \
                     {} tail{} cut in all",
                    name(s.victim),
                    t,
                    name(by),
                    what,
                    s.tails,
                    if s.tails == 1 { "" } else { "s" },
                ),
                (None, None) => unreachable!("a steal records what it cut"),
            }
        })
        .collect()
}

impl Serial<'_> {
    #[inline]
    fn next(&mut self, frame: usize) -> (f32, f32) {
        let t = frame as f64 / self.sample_rate;
        let mut fired = false;
        while self.next_event < self.events.len() && self.events[self.next_event].time <= t {
            dispatch(&mut self.vm, &self.events[self.next_event].kind);
            self.next_event += 1;
            fired = true;
        }
        if fired {
            self.peak_voices = self
                .peak_voices
                .max(self.vm.voices.iter().filter(|v| v.is_active()).count());
        }
        self.vm.render_next()
    }
}

impl Iterator for OfflineRender<'_> {
    type Item = (f32, f32);

    fn next(&mut self) -> Option<Self::Item> {
        if self.frame == self.total {
            return None;
        }
        let out = match &mut self.engine {
            OfflineEngine::Serial(s) => s.next(self.frame),
            OfflineEngine::Threads(pipe, block, at) => {
                if *at == block[0].len() {
                    pipe.next_block(block);
                    *at = 0;
                }
                *at += 1;
                block[0][*at - 1]
            }
        };
        self.frame += 1;
        Some(match self.chain.as_mut() {
            Some(c) => c.process(out.0, out.1),
            None => out,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.total - self.frame;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for OfflineRender<'_> {}
impl std::iter::FusedIterator for OfflineRender<'_> {}

/// Threads a full offline bounce renders its voice cards on: the
/// `PATINA_LANES` environment variable, default 1. Measured on an M5 Pro,
/// 4 lanes bounce ~1.3x faster for ~3x the CPU (the lanes spin through
/// every sample's serial bus work), so it is opt-in for when wall time
/// matters more than heat. Stems run serially inside and in parallel with
/// one another instead (see `render_stems`).
pub fn card_lanes() -> usize {
    std::env::var("PATINA_LANES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

/// Stream a song through the full engine, including its configured tail.
pub fn render_offline(song: &Song, sample_rate: f32) -> OfflineRender<'_> {
    render_offline_solo(song, sample_rate, None)
}

/// Stream a stem: all events and circuits still run, but only the solo
/// channel's strip reaches the bus and effect sends.
pub fn render_offline_solo(song: &Song, sample_rate: f32, solo: Option<u16>) -> OfflineRender<'_> {
    render_offline_set(song, sample_rate, solo.map(|c| vec![c]))
}

/// The same with several channels heard (a `bounce` of some tracks).
pub fn render_offline_set(
    song: &Song,
    sample_rate: f32,
    solo: Option<Vec<u16>>,
) -> OfflineRender<'_> {
    render_offline_threads(song, sample_rate, solo, 1)
}

impl Song {
    /// A copy to play (`watch::Line::play`). It knows which tracks are tuned takes;
    /// what came of the tuning, which only the note page needs, stays here.
    pub fn copy_to_play(&mut self) -> Song {
        let results: Vec<_> = self.vocals.iter_mut().map(|v| v.result.take()).collect();
        let copy = self.clone();
        self.vocals.iter_mut().zip(results).for_each(|(v, result)| v.result = result);
        copy
    }

    /// Put an edited take in, where the song would have it if the edit had been in
    /// its text.
    pub fn change_reel(&mut self, reel: &crate::sampler::Reel) {
        let Some(on) = self.samplers.get_mut(reel.slot).filter(|on| on.cfg.placed.is_some()) else { return };
        (on.data, on.cfg.placed) = (Arc::clone(&reel.data), Some(reel.placed));
        let secs = reel.data.frames() as f64 / reel.data.rate.max(1) as f64;
        let its = crate::sampler::SAMPLER_CHANNEL_BASE + reel.slot as u16;
        let (notes, others): (Vec<SongEvent>, Vec<SongEvent>) =
            std::mem::take(&mut self.events).into_iter().partition(|e| match e.kind {
                EventKind::NoteOn { channel, .. } | EventKind::NoteOff { channel, .. } => channel == its,
                _ => false,
            });
        self.events = others;
        for mut e in notes {
            let starts = matches!(e.kind, EventKind::NoteOn { .. });
            let at = if starts { reel.placed.start } else { reel.placed.start + secs + 0.01 };
            e.time = (at - crate::worn::early(&self.mix, &e.kind)).max(0.0);
            let i = self.events.partition_point(|x| x.time <= e.time);
            self.events.insert(i, e);
        }
    }
}

/// When `song` is over, tail included.
pub(crate) fn end_seconds(song: &Song) -> f64 {
    song.events.iter().map(SongEvent::at).fold(0.0, f64::max) + song.tail_seconds
}

/// How many frames `song` plays, tail included.
pub(crate) fn offline_frames(song: &Song, sample_rate: f32) -> usize {
    (end_seconds(song) * sample_rate as f64) as usize
}

/// The same on `threads` threads (pipeline.rs): the same samples, sooner.
/// One thread is the plain serial loop.
pub fn render_offline_threads(
    song: &Song,
    sample_rate: f32,
    solo: Option<Vec<u16>>,
    threads: usize,
) -> OfflineRender<'_> {
    let total = offline_frames(song, sample_rate);
    let engine = if threads > 1 {
        let pipe = crate::pipeline::Pipeline::new(
            song,
            sample_rate,
            total,
            threads,
            solo,
            crate::pipeline::Outputs::Mix,
            card_lanes(),
        );
        OfflineEngine::Threads(pipe, [Vec::new()], 0)
    } else {
        let mut vm = VoiceManager::new(sample_rate, OFFLINE_CARDS);
        match solo {
            Some(set) => vm.set_solo_set(set),
            None => vm.set_solo(None),
        }
        vm.warm_up();
        register_channels(&mut vm, song);
        lead_in(&mut vm, song, sample_rate as f64, Part::Whole);
        OfflineEngine::Serial(Box::new(Serial {
            vm,
            events: &song.events,
            next_event: 0,
            sample_rate: sample_rate as f64,
            peak_voices: 0,
        }))
    };
    OfflineRender {
        engine,
        tracks: &song.tracks,
        frame: 0,
        total,
        chain: song.recording_chain.as_ref().map(|c| crate::recchain::ChainFilter::new(c, sample_rate as f64)),
    }
}

/// The longest silence before a live song's downbeat, seconds. The window
/// opens in it and ends it with `Player::cue`; one that never draws cannot
/// keep the song back.
const LEAD_IN_S: f64 = 1.2;

/// The shortest: headphones that have to wake up swallow what comes sooner.
const WAKE_S: f64 = 0.4;

/// A song on the live engine. The audio callback steps it, so every event
/// lands on its own sample as in a bounce. (A thread sleeping from event to
/// event could only reach the engine between callbacks: the whole song came
/// out quantized to the device's buffer, plus the scheduler's lateness.)
pub struct Player {
    events: Vec<SongEvent>,
    next_event: usize,
    takes: Vec<TakeOn>,
    /// Samples of silence left, and how many when the cue begins to count.
    lead_in: u64,
    cue_from: u64,
    cue: Arc<AtomicBool>,
    frame: u64,
    sample_rate: f64,
    /// When the song and its tail are over, seconds; never, once they were.
    end: f64,
}

/// The one note that starts a tuned take.
struct TakeOn {
    slot: usize,
    channel: u16,
    /// When it is sent, seconds, and how much earlier than the take starts
    /// (worn.rs). In a song that was cut (audition.rs) that may have been before
    /// its first sample.
    at: f64,
    early: f64,
}

impl TakeOn {
    fn all(song: &Song) -> Vec<TakeOn> {
        let of = |(slot, reel): (usize, &crate::sampler::SamplerSlot)| {
            reel.cfg.placed?;
            let channel = crate::sampler::SAMPLER_CHANNEL_BASE + slot as u16;
            let starts = |e: &&SongEvent| matches!(e.kind, EventKind::NoteOn { channel: c, .. } if c == channel);
            let waits = song.events.iter().find(starts);
            // (a song that was cut may have it under way already, or be past it)
            let on = waits.or_else(|| song.lead.iter().find(starts));
            let early = on.map_or(0.0, |e| crate::worn::early(&song.mix, &e.kind));
            Some(TakeOn { slot, channel, at: waits.map_or(f64::NEG_INFINITY, |e| e.time), early })
        };
        song.samplers.iter().enumerate().filter_map(of).collect()
    }
}

/// What `song` sets on the panel with its first event: for the whole song, and
/// on the first kit, whose knobs are the panel's. (So are the voice box's, but no
/// window has a knob for it.)
pub(crate) fn sets_at_the_start(song: &Song) -> Vec<(Param, f32)> {
    // (a string is told of its note a little ahead)
    let first = song.events.first().map_or(0.0, |e| e.time.max(0.0));
    let set = |e: &SongEvent| {
        let EventKind::Param { param, value, channel } = e.kind else { return None };
        let drum = || ParamValues::default().drum_knob_mut(param).is_some();
        (channel == 0 || channel == crate::drums::DRUM_CHANNEL && drum()).then_some((param, value))
    };
    song.events.iter().take_while(|e| e.time <= first).filter_map(set).collect()
}

impl Player {
    /// Set `vm` up for `song`. The heavy work (instruments, reels, bodies)
    /// happens here, so call it before the audio stream starts.
    pub fn new(vm: &mut VoiceManager, song: Song) -> Self {
        register_channels(vm, &song);
        vm.song_sets = Some(sets_at_the_start(&song));
        let sample_rate = vm.sample_rate() as f64;
        self::lead_in(vm, &song, sample_rate, Part::Whole);
        let lead_in = (LEAD_IN_S * sample_rate) as u64;
        let end = end_seconds(&song);
        Player {
            takes: TakeOn::all(&song),
            events: song.events,
            next_event: 0,
            lead_in,
            cue_from: lead_in - (WAKE_S * sample_rate) as u64,
            cue: Arc::default(),
            frame: 0,
            sample_rate,
            end,
        }
    }

    /// One that plays at once, from `start` seconds on, a song that was cut to
    /// begin there (audition.rs).
    pub(crate) fn cut_in(vm: &mut VoiceManager, mut song: Song, start: f64) -> Self {
        song.events.iter_mut().for_each(|e| e.time += start);
        let frame = (start * vm.sample_rate() as f64).round() as u64;
        Player { lead_in: 0, frame, ..Player::new(vm, song) }
    }

    /// Go on at sample `frame` of another song with what comes there: `events`, which
    /// has the old ones then. The audio callback calls this, and it neither makes nor
    /// frees anything.
    pub(crate) fn go_on(&mut self, events: &mut Vec<SongEvent>, frame: u64, end: f64) {
        std::mem::swap(&mut self.events, events);
        (self.next_event, self.frame, self.end) = (0, frame, end);
    }

    /// When it is over, seconds.
    #[cfg(test)]
    pub(crate) fn ends_at(&self) -> f64 {
        self.end
    }

    /// How many samples of the song have been asked for.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Set it, from any thread, and the song starts: now, or once the sound
    /// has been on for `WAKE_S`.
    pub fn cue(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cue)
    }

    /// The song's second that comes next, below zero in the silence before it.
    pub fn place(&self) -> f64 {
        (self.frame as f64 - self.lead_in as f64) / self.sample_rate
    }

    /// Play an edited take from here on. One that hasn't begun starts when the
    /// song would start it if it were read again. The audio callback calls this,
    /// and it neither makes nor frees anything. The reel comes back when it isn't
    /// time yet: ask again at the next block.
    pub fn change_reel(&mut self, vm: &mut VoiceManager, reel: crate::sampler::Reel) -> Result<(), crate::sampler::Reel> {
        let Some(take) = self.takes.iter_mut().find(|t| t.slot == reel.slot) else {
            return Err(reel);
        };
        let at = (reel.placed.start - take.early).max(0.0);
        let first = self.events.partition_point(|e| e.time < take.at);
        let starts = |e: &SongEvent| matches!(e.kind, EventKind::NoteOn { channel, .. } if channel == take.channel);
        let on = self.events[first..].iter().position(starts).map(|i| first + i);
        let on = on.filter(|&i| i >= self.next_event);
        if on.is_some() && at < self.frame as f64 / self.sample_rate {
            // It should be sounding already. Let the old one begin: the new
            // one then comes in at the right place.
            return Err(reel);
        }
        vm.sampler.change_reel(reel)?;
        if let Some(from) = on {
            // (after what is sent at the same time, where reading puts it)
            let to = self.events.partition_point(|e| e.time <= at);
            self.events[from].time = at;
            if to > from {
                self.events[from..to].rotate_left(1);
            } else {
                self.events[to..=from].rotate_right(1);
            }
        }
        take.at = at;
        Ok(())
    }

    /// Send `vm` what is due before its next sample.
    #[inline]
    pub fn step(&mut self, vm: &mut VoiceManager) {
        if self.lead_in > 0 {
            if self.lead_in > self.cue_from || !self.cue.load(Ordering::Relaxed) {
                self.lead_in -= 1;
                return;
            }
            self.lead_in = 0;
        }
        let t = self.frame as f64 / self.sample_rate;
        while let Some(event) = self.events.get(self.next_event).filter(|e| e.time <= t) {
            dispatch(vm, &event.kind);
            self.next_event += 1;
        }
        // A song may end with its pedal down. The instrument plays on, and
        // the last chord would keep its voice cards for good.
        if t >= self.end {
            self.end = f64::INFINITY;
            vm.set_song_pedal(false);
        }
        self.frame += 1;
    }
}

enum TrackMode {
    None,
    Notes {
        vel: f32,
        len: f64,
        channel: u16,
        swing: f64,
        /// index into `track_channels`: whose notes these are
        track: usize,
        /// a slice track's (slices, one slice in beats): its tokens are
        /// slice picks, not notes
        slices: Option<(usize, f64)>,
        /// index into `tunings`: the track's `tuning=`, if any
        tuning: Option<usize>,
        /// index into `guitars`: a guitar track's tokens go to its parser
        guitar: Option<usize>,
        /// index into `violins`: a violin track's tokens go to its parser
        violin: Option<usize>,
        /// the rows of a drum grid's bar so far (grid.rs)
        bar: crate::grid::Bar,
    },
    Automation {
        param: Param,
        current: Option<f32>,
        channel: u16,
    },
    /// `automate bpm`: tokens land on the tempo map, not the event list
    Tempo {
        current: Option<f32>,
    },
    /// `automate <track>.phase`: tokens land on that track's time warp
    Phase {
        track: usize,
        current: Option<f32>,
    },
    /// A `bus` line: no notes of its own
    Bus,
    /// `phrase NAME`: tokens for note tracks to play by that name
    Phrase(String),
}

/// The words that start a line of the format, which no phrase can be named.
pub(crate) const DIRECTIVES: &[&str] = &[
    "automate", "body", "bounce", "bpm", "bus", "gate", "grains", "gran_pitches", "limit_holds",
    "macro", "meter", "modes", "partials", "phrase", "recording_chain", "round", "section", "set",
    "stroke", "synth", "tail", "track", "tune", "tuning",
];

// (beats, order-rank, kind); rank makes offs < params < ons at equal times
type RawEvent = (f64, u8, EventKind);

/// The clock a generative lane (`{expr}`, gen.rs) reads. `t` runs through
/// the tempo lane, which may sit anywhere in the file, and an open-ended
/// `{expr}` runs to where the rest of the song ends, so a song with one
/// is parsed twice: a scouting pass that skips the expressions and keeps
/// the tempo lane and the last beat, then the real pass with them.
#[derive(Default)]
struct GenClock {
    /// The real pass: beats to seconds, and the scouted last beat.
    time_of: Option<Box<dyn Fn(f64) -> f64>>,
    end_beat: f64,
    /// The scouting pass leaves (base bpm, tempo lane, last beat) here.
    scouted: Option<(f64, Vec<(f64, AutoToken)>, f64)>,
}

/// Does the song move the throat of the sampler track on `channel`?
pub(crate) fn moves_throat(song: &Song, channel: u16) -> bool {
    song.events.iter().any(|e| match e.kind {
        EventKind::Param { param: Param::SmpFormant | Param::SmpFormantKeep, channel: c, .. } => c == channel || c == 0,
        _ => false,
    })
}

fn parse_song(text: &str) -> Result<Song, String> {
    parse_song_in(text, None, &mut Recordings::default())
}

/// `folder` is the song's own, where the files it names are looked for first.
fn parse_song_in(
    text: &str,
    folder: Option<&std::path::Path>,
    recordings: &mut Recordings,
) -> Result<Song, String> {
    let mut song = song_as_written(text, folder, &mut Places::default(), recordings)?;
    crate::tune::resolve(&mut song)?;
    crate::worn::even_out(&mut song);
    resolve_bounces(&mut song)?;
    Ok(song)
}

/// A song as its text says it: no vocal tuned yet, nothing bounced.
fn song_as_written(
    text: &str,
    folder: Option<&std::path::Path>,
    places: &mut Places,
    recordings: &mut Recordings,
) -> Result<Song, String> {
    // (some editors start a file with a byte order mark)
    let song = parse_song_gens(text.trim_start_matches('\u{feff}'), folder, places, recordings)?;
    recordings.tidy();
    if song.mix.limit_holds_samples && !song.events.iter().any(limits) {
        return Err("limit_holds: nothing limits this song (e.g. automate limit, then -6 on the next line)".into());
    }
    Ok(song)
}

/// The same, and each of its tokens as it was played, with its place in
/// `text`: for hand.rs, which keeps the `recordings` for the next reading.
pub(crate) fn read_with_places(
    text: &str,
    folder: Option<&std::path::Path>,
    recordings: &mut Recordings,
) -> Result<(Song, Vec<places::Step>), String> {
    let mut places = Places { on: true, ..Places::default() };
    let song = song_as_written(text, folder, &mut places, recordings)?;
    let mark = text.len() - text.trim_start_matches('\u{feff}').len();
    for step in &mut places.steps {
        step.place.from += mark;
        step.place.to += mark;
    }
    Ok((song, places.steps))
}

fn parse_song_gens(
    text: &str,
    folder: Option<&std::path::Path>,
    places: &mut Places,
    recordings: &mut Recordings,
) -> Result<Song, String> {
    if !text.contains('{') {
        return parse_song_pass(text, folder, &mut GenClock::default(), places, recordings);
    }
    let mut scout = GenClock::default();
    parse_song_pass(text, folder, &mut scout, &mut Places::default(), recordings)?;
    let (bpm, lane, end) = scout.scouted.take().expect("the scouting pass keeps its clock");
    let mut clock = GenClock {
        time_of: Some(Box::new(tempo_map(bpm, &lane, end))),
        end_beat: end,
        scouted: None,
    };
    parse_song_pass(text, folder, &mut clock, places, recordings)
}

fn parse_song_pass(
    text: &str,
    folder: Option<&std::path::Path>,
    gen: &mut GenClock,
    places: &mut Places,
    recordings: &mut Recordings,
) -> Result<Song, String> {
    let mut bpm = 120.0_f64;
    let mut bpm_line: Option<usize> = None;
    let mut gate = 0.9_f64;
    let mut tail_seconds = DEFAULT_TAIL_SECONDS;
    let mut round: Option<f64> = None;
    let mut events: Vec<RawEvent> = Vec::new();
    // Per-track patches: channel N+1 = channels[N]; channel 0 = the panel
    let mut channels: Vec<ParamValues> = Vec::new();
    let mut track_channels: Vec<(String, u16)> = Vec::new();
    // The synth tracks without a `patch=`, by channel
    let mut bare: Vec<u16> = Vec::new();
    let mut macros: Vec<(u16, Wiring)> = Vec::new();
    // `automate bpm` breakpoints, kept in beat-space until the end
    let mut tempo_lane: Vec<(f64, AutoToken)> = Vec::new();
    let mut vox_wav: Option<Arc<Mono>> = None;
    let mut vox_pitch: Option<Arc<Mono>> = None;
    // `wav_at=`: the beat the vox recording's clock is anchored to
    let mut vox_wav_at: Option<f64> = None;
    let mut samplers: Vec<crate::sampler::SamplerSlot> = Vec::new();
    // `kit=909` tracks so far: each one is a 909 board of its own
    let mut kit_boards = 0usize;
    let mut kits: Vec<(u16, crate::drums::Kit)> = Vec::new();
    // Named beat ranges (`section CH1 144..180`), for seeks and `during`
    let mut sections: std::collections::HashMap<String, (f64, f64)> =
        std::collections::HashMap::new();
    // Every section a knob is set `during`: (knob, channel, start, end,
    // where in `events` its values are), and where the `base` values are
    let mut during: Vec<(Param, u16, f64, f64, std::ops::Range<usize>)> = Vec::new();
    let mut bases: Vec<usize> = Vec::new();
    // Values the parser clamped into range, reported line by line
    let mut warnings: Vec<String> = Vec::new();
    // Strip routing: shapers as they come, `duck_from=` keys resolved
    // once every track is known (line, keyed channel, key spec)
    let mut mix = SongMix::default();
    let mut recording_chain: Option<crate::recchain::RecordingChain> = None;
    let mut duck_from: Vec<(usize, u16, String)> = Vec::new();
    // Cross-track routes, resolved like duck keys once every track is
    // known (line, driven channel, where it lands, source track)
    let mut xmod_from: Vec<(usize, u16, crate::xmod::Dest, String)> = Vec::new();
    // Physical-model instruments, their `excite=` sources (resolved once
    // every track is known) and the `modes` bodies defined so far
    let mut instruments: Vec<crate::physical::InstrumentSpec> = Vec::new();
    // guitar tracks' parsers: (channel, track index, parser)
    let mut guitars: Vec<(u16, usize, crate::guitar::score::GuitarScore)> = Vec::new();
    // `stroke NAME ...` lines: ways of plucking, for the guitars below them
    let mut strokes: std::collections::BTreeMap<String, crate::guitar::Stroke> = std::collections::BTreeMap::new();
    // violin tracks' parsers: (channel, track index, parser)
    let mut violins: Vec<(u16, usize, crate::strings::violin_score::ViolinScore)> = Vec::new();
    let mut excite_from: Vec<(usize, usize, String)> = Vec::new();
    // `bus` lines: (line, bus channel, member track names), resolved once
    // every track is known
    let mut bus_from: Vec<(usize, u16, Vec<String>)> = Vec::new();
    // `bounce` lines: (line, name, from beat, to beat, track names), and
    // the reels that play them: (bounce, slot, bits, rate, fit seconds)
    let mut bounce_lines: Vec<(usize, String, f64, f64, Option<Vec<String>>)> = Vec::new();
    let mut bounce_reels: Vec<(usize, usize, Option<u32>, Option<u32>, Option<f64>)> = Vec::new();
    let mut mode_sets: std::collections::HashMap<String, crate::physical::ModeSet> =
        std::collections::HashMap::new();
    // `spec_from=` morph sources, resolved like the duck keys once every
    // track is known
    let mut spec_from: Vec<(usize, u16, String)> = Vec::new();
    let mut partial_sets: std::collections::HashMap<String, crate::additive::PartialSet> =
        std::collections::HashMap::new();
    // `tuning NAME ...` tables (and the built-ins tracks name directly),
    // and every tuned note's key so far, per track: key -> (on, off, Hz)
    let mut tunings: Vec<(String, crate::tuning::Tuning)> = Vec::new();
    // `vocal=` tracks: (line, track, slot, channel, at beat, path, request),
    // and the `tune TRACK NOTES ...` lines that edit them
    let mut vocal_specs: Vec<(usize, String, usize, u16, f64, String, crate::tune::Request)> = Vec::new();
    let mut tune_lines: Vec<(usize, String, String)> = Vec::new();
    let mut tuned_keys: std::collections::HashMap<(usize, u8), Vec<(f64, f64, f64)>> =
        std::collections::HashMap::new();

    let mut phrases = crate::compose::Phrases::default();
    // every `{expr}` so far: a phrase keeps the number of its own
    let mut gens: Vec<crate::gen::Expr> = Vec::new();

    // `synth` blocks first, wherever they are: a track above may play one,
    // and their lines are nobody else's
    let mut synths = crate::synth::Blocks::read(text, DIRECTIVES)?;
    warnings.append(&mut synths.warnings);

    // `meter` lines first, wherever they are: every line may count in bars
    let mut bars = crate::bars::Bars::default();
    for (i, raw) in text.lines().enumerate().filter(|(i, _)| !synths.holds(*i)) {
        let words: Vec<&str> = strip_comment(raw).split_whitespace().collect();
        if let Some((&"meter", rest)) = words.split_first() {
            bars.change(rest).map_err(|m| format!("line {}: {}", i + 1, m))?;
        }
    }
    // The track whose `|` was last reported off its bar
    let mut off_bar: Option<usize> = None;

    let mut mode = TrackMode::None;
    let mut track_beat = 0.0_f64;
    // (first event, end, track index) for every line of note tokens, so a
    // track's phase lane can find exactly its own events afterwards
    let mut note_spans: Vec<(usize, usize, usize)> = Vec::new();
    // `automate <track>.phase` breakpoints per track index, in beats
    let mut phase_lanes: std::collections::HashMap<usize, Vec<(f64, AutoToken)>> =
        std::collections::HashMap::new();

    for (line_no, raw) in text.lines().enumerate() {
        let err = |msg: String| format!("line {}: {}", line_no + 1, msg);
        let line = strip_comment(raw).trim();
        if line.is_empty() || synths.holds(line_no) {
            continue;
        }

        // A generative segment's `{expr}` may hold spaces and parentheses:
        // lift each out of a lane's or a phrase's line, leaving `{K}` behind
        let written = Piece::of(line, text, places);
        let lane_line = line.starts_with("automate")
            || matches!(
                mode,
                TrackMode::Automation { .. }
                    | TrackMode::Tempo { .. }
                    | TrackMode::Phase { .. }
                    | TrackMode::Phrase(_)
            );
        let written = if lane_line && line.contains('{') {
            lift_gens(&written, &mut gens).map_err(&err)?
        } else {
            written
        };
        let line = written.text.as_str();
        let first = line.split_whitespace().next().unwrap();
        if matches!(first, "track" | "automate") {
            places.part = line_no + 1;
        }
        match first {
            "bpm" => {
                bpm = line[3..]
                    .trim()
                    .parse_finite::<f64>()
                    .map_err(|_| err("invalid bpm".into()))?;
                if !(20.0..=MAX_SONG_BPM as f64).contains(&bpm) {
                    return Err(err(format!("bpm must be 20-{MAX_SONG_BPM}")));
                }
                if let Some(first) = bpm_line.replace(line_no + 1) {
                    warnings.push(err(format!(
                        "this bpm replaces line {first}'s for the whole song; to change the \
                         tempo on the way, use an `automate bpm` lane"
                    )));
                }
            }
            "gate" => {
                gate = line[4..]
                    .trim()
                    .parse_finite::<f64>()
                    .map_err(|_| err("invalid gate".into()))?;
                warnings.extend(range_warning("gate", gate as f32, 0.05, 1.0).map(&err));
                gate = gate.clamp(0.05, 1.0);
            }
            "recording_chain" => {
                // a fit to a recording's chain, not an instrument: see
                // src/recchain.rs
                recording_chain =
                    Some(crate::recchain::RecordingChain::parse(&line["recording_chain".len()..]).map_err(&err)?);
            }
            "limit_holds" => {
                if line["limit_holds".len()..].trim() != "samples" {
                    return Err(err("limit_holds takes `samples`; without this line the limiter holds the true peak".into()));
                }
                mix.limit_holds_samples = true;
            }
            "body" => {
                // the mix bus inside a body: `body cathedral`, `body room..hall`
                let spec = line[4..].trim();
                if spec.is_empty() || spec.contains(char::is_whitespace) {
                    return Err(err(format!(
                        "body needs one body or a morph, e.g. body cathedral or body room..hall ({})",
                        crate::body::BodyKind::NAMES
                    )));
                }
                let (a, b) = parse_body(spec).map_err(err)?;
                mix.bodies.retain(|(c, _, _)| *c != 0);
                mix.bodies.push((0, a, b));
            }
            "grains" => {
                // the granular send's knobs, as on a track line:
                // `grains gran_size=40 gran_density=60 gran_pitches=0,12`
                let ch = crate::granular::GRAN_SEND_CHANNEL;
                for opt in line.split_whitespace().skip(1) {
                    if let Some(v) = opt.strip_prefix("gran_pitches=") {
                        let set = parse_pitch_set(v).map_err(err)?;
                        mix.gran_pitches.retain(|(c, _)| *c != ch);
                        mix.gran_pitches.push((ch, set));
                        continue;
                    }
                    let (param, v) = opt
                        .split_once('=')
                        .and_then(|(k, v)| Param::from_name(k).filter(|p| p.is_granular()).map(|p| (p, v)))
                        .ok_or_else(|| {
                            err(format!(
                                "grains takes the granular knobs (gran=, gran_size=, gran_density=, \
                                 gran_pos=, gran_spray=, gran_pitch=, gran_pitches=, gran_reverse=, ...), \
                                 not '{opt}'"
                            ))
                        })?;
                    let value = v
                        .parse_finite::<f32>()
                        .map_err(|_| err(format!("invalid {} '{}'", param.name(), v)))?;
                    if let Some(w) = clamp_warning(param, value) {
                        warnings.push(err(w));
                    }
                    events.push((0.0, 1, param_event(param, value, ch)));
                }
            }
            "gran_pitches" => {
                // the mix-bus engine's pitch set: `gran_pitches 0,7,12`
                let spec = line["gran_pitches".len()..].trim();
                if spec.is_empty() || spec.contains(char::is_whitespace) {
                    return Err(err(
                        "gran_pitches needs intervals in semitones, e.g. gran_pitches 0,7,12".into(),
                    ));
                }
                let set = parse_pitch_set(spec).map_err(err)?;
                mix.gran_pitches.retain(|(c, _)| *c != 0);
                mix.gran_pitches.push((0, set));
            }
            "tune" => {
                // `tune TRACK ...`: edit a vocal take (tune::Request::read_line)
                let rest = line["tune".len()..].trim_start();
                let (track, edit) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| err(crate::tune::LINE_USAGE.into()))?;
                tune_lines.push((line_no, track.to_string(), edit.to_string()));
            }
            "set" => {
                // `set reverb_wet=0.2 lead.cutoff=900`: knobs that stand at
                // one value from the downbeat
                for opt in line.split_whitespace().skip(1) {
                    let (name, v) = opt.split_once('=').ok_or_else(|| {
                        err(format!("set takes knob=value, e.g. set reverb_wet=0.2, not '{opt}'"))
                    })?;
                    let (channel, pname) =
                        lane_target("set", name, &track_channels, &instruments, &macros).map_err(&err)?;
                    warnings.extend(idle_strip_knob("set", channel, pname).map(&err));
                    let synth = synth_of(channel, &instruments);
                    if let Some((s, i)) = synth.and_then(|s| Some((s, s.knob(pname)?))) {
                        let (value, warning) = s.knob_value(i, v).map_err(&err)?;
                        warnings.extend(warning.map(&err));
                        events.push((0.0, 1, param_event(Param::Knob(i), value, channel)));
                        continue;
                    }
                    let param = Param::from_name(pname).ok_or_else(|| {
                        err(match pname {
                            _ if synth.is_some() => format!("set {opt}: {}", synth.unwrap().knob_names()),
                            "bpm" => format!("set {opt}: the tempo has a line of its own, bpm {v}"),
                            "phase" => format!("set {opt}: a phase is a lane, automate {name}"),
                            _ => format!("set {opt}: unknown parameter '{pname}'"),
                        })
                    })?;
                    let value: f32 = v
                        .parse_finite()
                        .map_err(|_| err(format!("set {opt}: invalid value '{v}'")))?;
                    warnings.extend(clamp_warning(param, value).map(&err));
                    events.push((0.0, 1, param_event(param, value, channel)));
                }
            }
            "macro" => {
                // `macro bass.growl=0.3 cutoff=200..6000 gain=1..0.7`
                let name = crate::macros::name_in(line);
                let track = name.split_once('.').map(|(track, _)| track);
                let on = |knob: &str| track.map_or(knob.to_string(), |t| format!("{t}.{knob}"));
                let channel = match track {
                    Some(_) => lane_target("macro", &on("gain"), &track_channels, &instruments, &[]).map_err(&err)?.0,
                    None => 0,
                };
                if track.is_none() && line.split_whitespace().skip(2).any(|word| word == "wheel") {
                    return Err(err(format!(
                        "macro {name}: a song's mod wheel turns macros of its tracks; one for all tracks gets a lane, `automate {name}`"
                    )));
                }
                let line = line.replacen(&on(""), "", 1);
                let i = macros.iter().position(|(c, _)| *c == channel).unwrap_or_else(|| {
                    macros.push((channel, Wiring::default()));
                    macros.len() - 1
                });
                let wiring = &mut macros[i].1;
                wiring.add(&line).map_err(&err)?;
                for (param, value) in wiring.settings(&line) {
                    if param.macro_slot().is_none() {
                        lane_target("macro", &on(param.name()), &track_channels, &instruments, &[]).map_err(&err)?;
                        if let Param::Knob(_) = lane_param(channel, param.name(), &instruments).map_err(&err)? {
                            return Err(err(format!("macro {name}: {} is the synth block's own, and a macro can't move that yet", param.name())));
                        }
                        if channel == 0 && param.is_strip() {
                            warnings.push(err(format!(
                                "macro {name}: every track has its own {0}, so without a track this reaches none of them: `macro TRACK.{name} {0}=...`",
                                param.name()
                            )));
                        }
                    }
                    events.push((0.0, 1, param_event(param, value, channel)));
                }
            }
            "meter" => {} // read before the first line
            "round" => round = Some(Round::beats(line, &bars).map_err(&err)?),
            "phrase" => {
                // `phrase NAME [vel=] [len=]`: tokens to play by name (compose.rs)
                let words: Vec<&str> = line.split_whitespace().skip(1).collect();
                let Some((&name, options)) = words.split_first() else {
                    return Err(err("phrase needs a name: phrase riff".into()));
                };
                let taken = if DIRECTIVES.contains(&name) {
                    Some("the word a line of its own starts with")
                } else if parse_note(name).is_ok() {
                    Some("a note")
                } else if crate::drums::note_from_name(name).is_some() {
                    Some("a drum")
                } else if name.eq_ignore_ascii_case("r") {
                    Some("a rest")
                } else {
                    None
                };
                if let Some(what) = taken {
                    return Err(err(format!("phrase '{name}': that is already {what}; pick another name")));
                }
                phrases.define(name, options, line_no + 1).map_err(err)?;
                mode = TrackMode::Phrase(name.to_string());
            }
            "stroke" => {
                let mut words = line.split_whitespace().skip(1);
                let name = words
                    .next()
                    .filter(|n| crate::guitar::Stroke::is_name(n))
                    .ok_or_else(|| err("stroke needs a name, e.g. stroke thumb finger=0.6 pos=0.25".into()))?;
                let mut stroke = crate::guitar::Stroke::default();
                for opt in words {
                    let (knob, field, value) = opt
                        .split_once('=')
                        .and_then(|(k, v)| {
                            let knob = Param::from_name(&format!("gtr_{k}"))?;
                            Some((knob, stroke.field(knob)?, v.parse_finite::<f32>().ok()?))
                        })
                        .ok_or_else(|| {
                            err(format!("stroke {name}: '{opt}' is not finger=, edge=, pos=, angle= or push= and a number"))
                        })?;
                    warnings.extend(clamp_warning(knob, value).map(&err));
                    let (lo, hi) = knob.accepts();
                    *field = Some(value.clamp(lo, hi));
                }
                if strokes.insert(name.to_string(), stroke).is_some() {
                    return Err(err(format!("stroke '{name}' defined twice")));
                }
            }
            "tail" => {
                tail_seconds = line[4..]
                    .trim()
                    .parse_finite::<f64>()
                    .map_err(|_| err("invalid tail duration".into()))?;
                if !(0.0..=30.0).contains(&tail_seconds) {
                    return Err(err("tail must be between 0 and 30 seconds".into()));
                }
            }
            "section" => {
                let mut it = line.split_whitespace().skip(1);
                let name = it.next().ok_or_else(|| {
                    err("section needs a name and a range: section CH1 144..180".into())
                })?;
                let range = it
                    .next()
                    .ok_or_else(|| err(format!("section {} needs a range, e.g. 144..180", name)))?;
                let (a, b) = range
                    .split_once("..")
                    .ok_or_else(|| err(format!("section range must be A..B, got '{}'", range)))?;
                let a = resolve_seek(a, &sections, &bars)
                    .map_err(|_| err(format!("invalid section start '{}'", a)))?;
                let b = resolve_seek(b, &sections, &bars)
                    .map_err(|_| err(format!("invalid section end '{}'", b)))?;
                if b <= a || a < 0.0 {
                    return Err(err(format!("section {}: end must be after start", name)));
                }
                if let Some(extra) = it.next() {
                    warnings.push(err(format!(
                        "'{extra}' is not read: one section a line (section {name} {range})"
                    )));
                }
                if name.parse_finite::<f64>().is_ok() {
                    warnings.push(err(format!(
                        "section '{name}' reads as a number, so `>{name}` seeks beat {name}, not \
                         this section; give it a name with a letter"
                    )));
                }
                if sections.insert(name.to_string(), (a, b)).is_some() {
                    return Err(err(format!("section '{}' defined twice", name)));
                }
            }
            "tuning" => {
                // `tuning NAME BASE [root=NOTE] [a4=HZ]`: a table for
                // `tuning=NAME` tracks (tuning.rs)
                let toks: Vec<&str> = words(line).skip(1).collect();
                let Some((&name, rest)) = toks.split_first() else {
                    return Err(err("tuning needs a name and a scale: tuning mine just root=D4".into()));
                };
                if crate::tuning::Tuning::named(name).is_some() || name.contains('=') {
                    return Err(err(format!(
                        "tuning '{}': give the table a name of its own first \
                         (tuning mine {} ...), then tuning=mine on a track",
                        name, name
                    )));
                }
                let t = crate::tuning::Tuning::parse(rest, parse_note, |name| {
                    let path = file_named(name, folder)?;
                    std::fs::read_to_string(&path).map_err(|e| format!("scl={}: {}", path, e))
                })
                .map_err(&err)?;
                if tunings.iter().any(|(n, _)| n == name) {
                    return Err(err(format!("tuning '{}' defined twice", name)));
                }
                tunings.push((name.to_string(), t));
            }
            "partials" => {
                // `partials NAME ratio[:amp[:pan]] ...`: a partial table
                // for `additive=NAME` tracks
                let mut it = line.split_whitespace().skip(1);
                let name = it.next().ok_or_else(|| {
                    err("partials needs a name and its partials: partials organ 1 2:0.5 3:0.3:-0.5"
                        .into())
                })?;
                let list = it
                    .map(crate::additive::PartialSet::parse_partial)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(&err)?;
                let set = crate::additive::PartialSet::from_list(&list)
                    .map_err(|e| err(format!("partials {}: {}", name, e)))?;
                if partial_sets.insert(name.to_string(), set).is_some() {
                    return Err(err(format!("partials '{}' defined twice", name)));
                }
            }
            "modes" => {
                // `modes NAME ratio[:t60[:gain]] ...`: a modal body of
                // your own for `modal=NAME` tracks
                let mut it = line.split_whitespace().skip(1);
                let name = it.next().ok_or_else(|| {
                    err("modes needs a name and its modes: modes wire 1 2.01:3 3.03:2:0.5".into())
                })?;
                if crate::physical::ModeSet::preset(name).is_some() {
                    return Err(err(format!("modes '{}' is a built-in body's name", name)));
                }
                let mut set = crate::physical::ModeSet {
                    ratios: Vec::new(),
                    t60: Vec::new(),
                    gains: Vec::new(),
                };
                for tok in it {
                    let (r, t, g) = crate::physical::ModeSet::parse_mode(tok).map_err(&err)?;
                    set.ratios.push(r);
                    set.t60.push(t);
                    set.gains.push(g);
                }
                if set.ratios.is_empty() {
                    return Err(err(format!("modes {} lists no modes", name)));
                }
                if set.ratios.len() > crate::physical::MAX_MODES {
                    return Err(err(format!(
                        "modes {}: {} modes, at most {}",
                        name,
                        set.ratios.len(),
                        crate::physical::MAX_MODES
                    )));
                }
                if mode_sets.insert(name.to_string(), set).is_some() {
                    return Err(err(format!("modes '{}' defined twice", name)));
                }
            }
            "bounce" => {
                // `bounce NAME from A..B [tracks=x,y]`: a span of this song
                // rendered to a reel for `sample=@NAME` tracks
                let mut it = line.split_whitespace().skip(1);
                let usage = "bounce NAME from A..B [tracks=x,y] (A and B beats or sections)";
                let name = it.next().ok_or_else(|| err(format!("bounce needs a name: {usage}")))?;
                if bounce_lines.iter().any(|b| b.1 == name) {
                    return Err(err(format!("bounce '{}' defined twice", name)));
                }
                if it.next() != Some("from") {
                    return Err(err(format!("bounce {} needs its span: {usage}", name)));
                }
                let span = it
                    .next()
                    .ok_or_else(|| err(format!("bounce {} needs its span: {usage}", name)))?;
                let (a, b) = match span.split_once("..") {
                    Some((a, b)) => (
                        resolve_seek(a, &sections, &bars).map_err(&err)?,
                        resolve_seek(b, &sections, &bars).map_err(&err)?,
                    ),
                    None => *sections.get(span).ok_or_else(|| {
                        err(format!("bounce {}: '{}' is not A..B or a section", name, span))
                    })?,
                };
                if b <= a {
                    return Err(err(format!("bounce {}: the span ends before it starts", name)));
                }
                let mut tracks = None;
                for opt in it {
                    match opt.strip_prefix("tracks=") {
                        Some(v) => {
                            tracks = Some(
                                v.split(',')
                                    .filter(|t| !t.is_empty())
                                    .map(str::to_string)
                                    .collect::<Vec<String>>(),
                            )
                        }
                        None => {
                            return Err(err(format!("unknown bounce option '{}' ({usage})", opt)))
                        }
                    }
                }
                bounce_lines.push((line_no, name.to_string(), a, b, tracks));
                mode = TrackMode::None;
            }
            "bus" => {
                // A group bus: its tracks' strips sum into one strip of
                // its own (or `bus mix`, the finished two-track)
                use crate::voice_manager::{BUS_CHANNEL_BASE, MAX_BUSES, MIX_CHANNEL};
                track_beat = 0.0;
                let mut it = line.split_whitespace().skip(1);
                let name = it
                    .next()
                    .ok_or_else(|| err("bus needs a name: bus music tracks=pad,lead".into()))?
                    .to_string();
                if track_channels.iter().any(|(t, _)| *t == name) {
                    return Err(err(format!("'{}' already names a track or a bus", name)));
                }
                let is_mix = name == "mix";
                let channel = if is_mix {
                    MIX_CHANNEL
                } else {
                    if bus_from.len() >= MAX_BUSES {
                        return Err(err(format!("too many buses (max {})", MAX_BUSES)));
                    }
                    BUS_CHANNEL_BASE + bus_from.len() as u16
                };
                let mut members: Option<Vec<String>> = None;
                let mut shape_spec: Option<String> = None;
                let mut shape_beats: Option<f64> = None;
                let mut opts: Vec<(Param, f32)> = Vec::new();
                let mut duck_at: Option<Vec<f64>> = None;
                for opt in it {
                    if let Some(v) = opt.strip_prefix("tracks=") {
                        if is_mix {
                            return Err(err(
                                "bus mix is the whole mix; it takes no tracks= (name the \
                                 group something else)"
                                    .into(),
                            ));
                        }
                        members = Some(
                            v.split(',')
                                .filter(|t| !t.is_empty())
                                .map(str::to_string)
                                .collect(),
                        );
                    } else if let Some(v) = opt.strip_prefix("shape=") {
                        shape_spec = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("shape_beats=") {
                        shape_beats = Some(
                            v.parse_finite::<f64>()
                                .map_err(|_| err(format!("invalid shape_beats '{}'", v)))?,
                        );
                    } else if let Some(v) = opt.strip_prefix("duck_from=") {
                        duck_from.push((line_no, channel, v.to_string()));
                    } else if let Some(v) = opt.strip_prefix("duck_at=") {
                        duck_at = Some(parse_hit_list(v, &sections, &bars).map_err(err)?);
                    } else if let Some((k, v)) = opt.split_once('=').filter(|(k, _)| {
                        Param::from_name(k).map_or(false, |p| {
                            (p.is_strip() || p.is_strip_comp_knob())
                                && crate::xmod::Dest::of_param(p).is_none()
                        })
                    }) {
                        let param = Param::from_name(k).unwrap();
                        if is_mix && !param.reaches_track(MIX_CHANNEL) {
                            return Err(err(format!(
                                "bus mix takes gain, the EQ, the duck and the shape; {}= belongs on \
                                 a bus with tracks= or the master's own knobs",
                                k
                            )));
                        }
                        let value = v
                            .parse_finite::<f32>()
                            .map_err(|_| err(format!("invalid {} '{}'", k, v)))?;
                        if let Some(w) = clamp_warning(param, value) {
                            warnings.push(err(w));
                        }
                        opts.push((param, value));
                    } else {
                        return Err(err(format!(
                            "unknown bus option '{}' (a bus takes tracks= and strip \
                             options: gain= pan= duck= shape= eq_low= comp= ...)",
                            opt
                        )));
                    }
                }
                let members = match (is_mix, members) {
                    (true, _) => Vec::new(),
                    (false, Some(m)) if !m.is_empty() => m,
                    (false, _) => {
                        return Err(err(format!(
                            "bus {} needs its tracks: bus {} tracks=pad,lead",
                            name, name
                        )))
                    }
                };
                if let Some(spec) = shape_spec {
                    let shaper = crate::inserts::Shaper::parse(&spec, shape_beats).map_err(err)?;
                    mix.shapers.push((channel, shaper));
                } else if shape_beats.is_some() {
                    return Err(err("shape_beats= needs a shape= on the same line".into()));
                }
                if let Some(hits) = duck_at {
                    push_duck_hits(&mut events, &mut mix, channel, &hits);
                }
                for (param, value) in opts {
                    events.push((0.0, 1, param_event(param, value, channel)));
                }
                if !is_mix {
                    bus_from.push((line_no, channel, members));
                } else {
                    mix.buses.push((channel, Vec::new()));
                }
                track_channels.push((name, channel));
                mode = TrackMode::Bus;
            }
            "track" => {
                track_beat = 0.0;
                let name = line
                    .split_whitespace()
                    .nth(1)
                    .ok_or_else(|| err("track needs a name".into()))?
                    .to_string();
                if name.contains('=') {
                    warnings.push(err(format!(
                        "this track is now called '{name}'; a name comes before the options: \
                         track NAME {name}"
                    )));
                }
                if track_channels.iter().any(|(t, _)| *t == name) {
                    warnings.push(err(format!(
                        "'{name}' already names a track or a bus: `{name}.` lanes, routes and \
                         buses reach the first one only"
                    )));
                }
                if name == "grains" {
                    return Err(err(
                        "'grains' names the granular send (`automate grains.gran_density`); \
                         give the track another name"
                            .into(),
                    ));
                }
                let mut vel = 0.8_f32;
                let mut len = 1.0_f64;
                let mut channel = 0u16;
                // A sampler track: `sample=` loads a reel and the other
                // tape-deck options refine its transport, in any order
                // A vocal (or chords=) track: a recorded take on a tape-deck slot of its
                // own, tuned at load (src/tune); its notes are the melody
                // the take should sing, not sounds
                let vocal_line = words(line).skip(2).any(|o| o.starts_with("vocal=") || o.starts_with("chords="));
                let mut vocal: Option<(String, f64, crate::tune::Request)> = None;
                let mut smp: Option<crate::sampler::SlotConfig> =
                    if words(line).any(|o| o.starts_with("sample=")) || vocal_line {
                        Some(Default::default())
                    } else {
                        None
                    };
                let mut smp_data: Option<std::sync::Arc<crate::sampler::SampleData>> = None;
                // `sample=@NAME`: the bounce this reel waits for
                let mut smp_bounce: Option<usize> = None;
                // a slice track: (slices, one slice's length in beats)
                let mut slice_track: Option<(usize, f64)> = None;
                let mut smp_mode_set = false;
                // Reel-preparation options, applied once the file is known
                let mut smp_bits: Option<u32> = None;
                let mut smp_rate: Option<u32> = None;
                let mut smp_beats: Option<f64> = None;
                let mut swing = 0.5f64;
                // mixer-strip options (gain= pan= reverb_send= ... duck=)
                // become Param events at beat 0 on this track's channel
                let mut mix_opts: Vec<(Param, f32)> = Vec::new();
                let mut track_duck_from: Option<String> = None;
                let mut track_duck_at: Option<Vec<f64>> = None;
                let mut track_routes: Vec<(crate::xmod::Dest, String)> = Vec::new();
                let mut track_spec_from: Option<String> = None;
                let mut track_body: Option<String> = None;
                let mut track_pitches: Option<Vec<f32>> = None;
                let mut glide_from_any = false;
                let mut words_wait = false;
                let mut shape_spec: Option<String> = None;
                let mut shape_beats: Option<f64> = None;
                // A physical-model instrument: its body, its excite source
                // and its own knobs (`str_decay=8`), set at the downbeat
                let mut inst_kind: Option<crate::physical::InstrumentKind> = None;
                let mut inst_excite: Option<String> = None;
                let mut plate_aspect: Option<f64> = None;
                let mut plate_root: Option<f64> = None;
                let mut plate_modes: Option<usize> = None;
                let mut inst_opts: Vec<(Param, f32)> = Vec::new();
                let mut track_tuning: Option<usize> = None;
                // a guitar or violin: preset, capo, tuning, mics, body size
                let mut gtr_preset: Option<crate::guitar::presets::Preset> = None;
                let mut vln_preset: Option<crate::strings::violin::VlnPreset> = None;
                let mut bowed: Option<crate::strings::family::Family> = None;
                let mut players: Option<usize> = None;
                let mut stage: Option<f32> = None;
                let mut long_ring = false;
                let mut light_stroke = false;
                let mut hollow_body = false;
                let mut gtr_capo: Option<u8> = None;
                let mut raw_tune: Option<String> = None;
                let mut gtr_grid: Option<f64> = None;
                let mut gtr_damp: Option<String> = None;
                let mut gtr_gauge6: Option<crate::guitar::presets::Gauge6> = None;
                let mut gtr_mics: Option<crate::guitar::body::Mics> = None;
                let mut gtr_body_size: Option<f64> = None;
                // `synth=NAME`: a sound of the song's own, whose knobs are
                // options of this line
                let track_synth = words(line)
                    .skip(2)
                    .find_map(|o| o.strip_prefix("synth="))
                    .map(|name| synths.find(name, folder))
                    .transpose()
                    .map_err(&err)?;
                // (on an instrument's line, attack= and release= shape its
                // gate; on a tape track they are the slot's own)
                let inst_line = track_synth.is_some() || words(line).skip(2).any(|o| {
                    o == "string"
                        || o.starts_with("string=")
                        || o == "modal"
                        || o.starts_with("modal=")
                        || o == "additive"
                        || o.starts_with("additive=")
                        || o == "growl"
                        || o.starts_with("growl=")
                        || o == "guitar"
                        || o.starts_with("guitar=")
                        || o == "violin"
                        || o.starts_with("violin=")
                        || o == "piano"
                        || o.starts_with("piano=")
                        || crate::strings::family::Family::from_name(o).is_some()
                        || o == "plate"
                        || o.starts_with("plate=")
                });
                for opt in words(line).skip(2) {
                    if vocal_line {
                        let (path, at, req) = vocal.get_or_insert_with(|| (String::new(), 0.0, Default::default()));
                        if let Some((kind @ ("vocal" | "chords"), v)) = opt.split_once('=') {
                            if !path.is_empty() || words(line).any(|o| o.starts_with("sample=")) {
                                return Err(err(format!("a {kind}= track is one take on its own tape track")));
                            }
                            req.chords = kind == "chords";
                            *path = file_named(v, folder).map_err(err)?;
                            smp_data = Some(recordings.tape(path).map_err(err)?);
                            continue;
                        } else if let Some(v) = opt.strip_prefix("at=") {
                            *at = resolve_seek(v, &sections, &bars).map_err(&err)?;
                            if *at < 0.0 {
                                return Err(err("at= is the beat the take starts on: 0 or later".into()));
                            }
                            continue;
                        } else if let Some(v) = opt.strip_prefix("scale=") {
                            req.scale = Some(crate::tune::Scale::parse(v).map_err(err)?);
                            continue;
                        } else if let Some(v) = opt.strip_prefix("timing=") {
                            let t = v
                                .parse_finite::<f64>()
                                .map_err(|_| err(format!("invalid timing '{}'", v)))?;
                            if !(0.0..=1.0).contains(&t) {
                                return Err(err("timing= is 0..1 (how far onsets move to the written notes or the grid)".into()));
                            }
                            req.timing = Some(t);
                            continue;
                        } else if let Some(v) = opt.strip_prefix("grid=") {
                            req.grid = Some(crate::tune::parse_grid(v).map_err(err)?);
                            continue;
                        } else if req.defaults.parse_option(opt).map_err(err)? {
                            continue;
                        } else if ["chop=", "slice=", "loop", "psola", "stretch", "reverse", "beats=", "bits=", "rate=", "mode="]
                            .iter()
                            .any(|o| opt.starts_with(o))
                        {
                            return Err(err(format!(
                                "{} is a tape-deck option; a vocal= or chords= track plays its take once, tuned",
                                opt
                            )));
                        }
                    }
                    if let Some(s) = &track_synth {
                        if opt.starts_with("synth=") {
                            if inst_kind.is_some() {
                                return Err(err("a track plays one instrument".into()));
                            }
                            inst_kind = Some(crate::physical::InstrumentKind::Synth(s.clone()));
                            // (the block's own, before what this line says)
                            inst_opts.insert(0, (Param::Attack, s.attack));
                            inst_opts.insert(1, (Param::Release, s.release));
                            continue;
                        }
                        if let Some((i, v)) = opt.split_once('=').and_then(|(k, v)| Some((s.knob(k)?, v))) {
                            let (value, warning) = s.knob_value(i, v).map_err(&err)?;
                            warnings.extend(warning.map(&err));
                            inst_opts.push((Param::Knob(i), value));
                            continue;
                        }
                    }
                    if let Some(v) = opt.strip_prefix("vel=") {
                        vel = v
                            .parse_finite::<f32>()
                            .map_err(|_| err(format!("invalid vel '{}'", v)))?;
                        warnings.extend(range_warning("vel", vel, 0.0, 1.0).map(&err));
                        vel = vel.clamp(0.0, 1.0);
                    } else if let Some(v) = opt.strip_prefix("len=") {
                        len = v
                            .parse_finite::<f64>()
                            .map_err(|_| err(format!("invalid len '{}'", v)))?;
                    } else if let Some(v) = opt.strip_prefix("swing=") {
                        swing = v
                            .parse_finite::<f64>()
                            .map_err(|_| err(format!("invalid swing '{}'", v)))?;
                        if !(0.4..=0.8).contains(&swing) {
                            return Err(err("swing must be 0.4-0.8 (0.5 = straight)".into()));
                        }
                    } else if let Some(v) = opt.strip_prefix("duck_from=") {
                        // Key this strip's duck off another track's notes
                        // (resolved below, once every track is known)
                        track_duck_from = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("duck_at=") {
                        // ...or off a list of beats
                        track_duck_at = Some(parse_hit_list(v, &sections, &bars).map_err(err)?);
                    } else if let Some((dest, v)) = opt
                        .split_once('=')
                        .and_then(|(k, v)| crate::xmod::Dest::from_option(k).map(|d| (d, v)))
                    {
                        // A cross-track route into this track (xmod.rs),
                        // resolved once every track is known
                        if track_routes.iter().any(|(d, _)| *d == dest) {
                            return Err(err(format!("{} given twice", dest.option())));
                        }
                        track_routes.push((dest, v.to_string()));
                    } else if let Some(v) = opt.strip_prefix("spec_from=") {
                        // The track the spectral morph moves toward
                        track_spec_from = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("body=") {
                        track_body = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("gran_pitches=") {
                        track_pitches = Some(parse_pitch_set(v).map_err(err)?);
                    } else if let Some(v) = opt.strip_prefix("glide_from=") {
                        if v != "any" {
                            return Err(err(format!(
                                "glide_from={v}: only glide_from=any is known, the last note of any synth \
                                 track; without it a note glides from its own track's last"
                            )));
                        }
                        glide_from_any = true;
                    } else if let Some(v) = opt.strip_prefix("words=") {
                        if v != "wait" {
                            return Err(err(format!(
                                "words={v}: only words=wait is known, a word waits for the end of the last \
                                 one; without it every word starts on time"
                            )));
                        }
                        words_wait = true;
                    } else if let Some(v) = opt.strip_prefix("shape=") {
                        shape_spec = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("shape_beats=") {
                        shape_beats = Some(
                            v.parse_finite::<f64>()
                                .map_err(|_| err(format!("invalid shape_beats '{}'", v)))?,
                        );
                    } else if opt == "plate" || opt.starts_with("plate=") {
                        // A metal plate (plate/mod.rs)
                        if inst_kind.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let v = opt.strip_prefix("plate=").unwrap_or("bronze");
                        let metal = crate::plate::Metal::from_name(v).ok_or_else(|| {
                            err(format!("plate={}: the metals are {}", v, crate::plate::Metal::NAMES))
                        })?;
                        inst_kind = Some(crate::physical::InstrumentKind::Plate(crate::plate::PlateSpec {
                            metal,
                            aspect: 1.0, // (its options are read below)
                            root: None,
                            modes: crate::plate::ritz::PLATE_MODES,
                        }));
                    } else if let Some(v) = opt.strip_prefix("aspect=") {
                        // (either side of `plate` on the line)
                        plate_aspect = Some(v.parse_finite::<f64>().ok().filter(|a| (0.25..=4.0).contains(a)).ok_or_else(
                            || err(format!("aspect={}: a plate's x side over its y side, 0.25-4", v)),
                        )?);
                    } else if let Some(v) = opt.strip_prefix("modes=") {
                        let most = crate::plate::ritz::PLATE_MODES;
                        plate_modes = Some(v.parse::<usize>().ok().filter(|n| (8..=most).contains(n)).ok_or_else(|| {
                            err(format!("modes={}: how many of a plate's modes sound, 8-{}", v, most))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("root=").filter(|_| smp.is_none()) {
                        // (a tape track has a root= of its own, below)
                        plate_root = Some(pitch_hz(v).map_err(|m| err(format!("root={}: {}", v, m)))?);
                    } else if opt == "string" || opt.starts_with("string=") {
                        if inst_kind.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        inst_kind = Some(crate::physical::InstrumentKind::String);
                        if let Some(v) = opt.strip_prefix("string=") {
                            let e = match v {
                                "pluck" => 0.0,
                                "strike" => 1.0,
                                "bow" => 2.0,
                                "none" => 3.0,
                                _ => {
                                    return Err(err(format!(
                                        "string={} : the excitation is pluck, strike, bow or none",
                                        v
                                    )))
                                }
                            };
                            inst_opts.push((Param::StrExcite, e));
                        }
                    } else if opt == "modal" || opt.starts_with("modal=") {
                        if inst_kind.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let name = opt.strip_prefix("modal=").unwrap_or("bar");
                        let set = mode_sets
                            .get(name)
                            .cloned()
                            .or_else(|| crate::physical::ModeSet::preset(name))
                            .ok_or_else(|| {
                                err(format!(
                                    "modal={}: not a built-in body ({}) or a `modes` line above",
                                    name,
                                    crate::physical::MODAL_PRESETS.join(" ")
                                ))
                            })?;
                        inst_kind = Some(crate::physical::InstrumentKind::Modal(set));
                    } else if opt == "additive" || opt.starts_with("additive=") {
                        if inst_kind.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let set = match opt.strip_prefix("additive=") {
                            None => crate::additive::PartialSet::harmonic(),
                            Some(name) => partial_sets.get(name).cloned().ok_or_else(|| {
                                err(format!("additive={}: no `partials {}` line above", name, name))
                            })?,
                        };
                        inst_kind = Some(crate::physical::InstrumentKind::Additive(set));
                    } else if opt == "growl" || opt.starts_with("growl=") {
                        if inst_kind.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let words = opt.strip_prefix("growl=").unwrap_or(crate::growl::GrowlSpec::WORD);
                        let spec = crate::growl::GrowlSpec::parse(words)
                            .map_err(|m| err(format!("growl={words}: {m}")))?;
                        inst_kind = Some(crate::physical::InstrumentKind::Growl(spec));
                    } else if opt == "guitar" || opt.starts_with("guitar=") {
                        if inst_kind.is_some() || gtr_preset.is_some() || vln_preset.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let v = opt.strip_prefix("guitar=").unwrap_or("steel");
                        gtr_preset = Some(crate::guitar::presets::Preset::from_name(v).ok_or_else(
                            || {
                                err(format!(
                                    "guitar={}: the guitars are {}",
                                    v,
                                    crate::guitar::presets::Preset::NAMES
                                ))
                            },
                        )?);
                    } else if opt.starts_with("violin=") {
                        if inst_kind.is_some() || gtr_preset.is_some() || vln_preset.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let v = opt.strip_prefix("violin=").unwrap_or("strad");
                        vln_preset = Some(crate::strings::violin::VlnPreset::from_name(v).ok_or_else(
                            || {
                                err(format!(
                                    "violin={}: the violins are {}",
                                    v,
                                    crate::strings::violin::VlnPreset::NAMES
                                ))
                            },
                        )?);
                    } else if opt == "piano" || opt.starts_with("piano=") {
                        if inst_kind.is_some() || gtr_preset.is_some() || vln_preset.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        let v = opt.strip_prefix("piano=").unwrap_or("grand");
                        let preset = crate::piano::Preset::from_name(v).ok_or_else(|| {
                            err(format!("piano={}: the pianos are {}", v, crate::piano::Preset::NAMES))
                        })?;
                        inst_kind = Some(crate::physical::InstrumentKind::Piano(
                            crate::piano::PianoSpec { preset, temper: None },
                        ));
                    } else if let Some(f) = crate::strings::family::Family::from_name(opt) {
                        if inst_kind.is_some() || gtr_preset.is_some() || vln_preset.is_some() || bowed.is_some() {
                            return Err(err("a track plays one instrument".into()));
                        }
                        bowed = Some(f);
                    } else if let Some(v) = opt.strip_prefix("players=") {
                        let most = crate::strings::section::MAX_PLAYERS;
                        players = Some(v.parse().ok().filter(|n| (1..=most).contains(n)).ok_or_else(|| {
                            err(format!("players={}: 1 to {} on one track", v, most))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("stage=") {
                        stage = Some(v.parse().ok().filter(|w| (0.0..=1.0).contains(w)).ok_or_else(|| {
                            err(format!("stage={}: how wide the players sit, 0 to 1", v))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("vln_ring=") {
                        if v != "long" {
                            return Err(err(format!("vln_ring={v}: `long`, or leave it out")));
                        }
                        long_ring = true;
                    } else if let Some(v) = opt.strip_prefix("vln_stroke=") {
                        if v != "light" {
                            return Err(err(format!("vln_stroke={v}: `light`, or leave it out")));
                        }
                        light_stroke = true;
                    } else if let Some(v) = opt.strip_prefix("vln_body=") {
                        if v != "hollow" {
                            return Err(err(format!("vln_body={v}: `hollow`, or leave it out")));
                        }
                        hollow_body = true;
                    } else if let Some(v) = opt.strip_prefix("capo=") {
                        gtr_capo = Some(v.parse().ok().filter(|c| *c <= 12).ok_or_else(|| {
                            err(format!("capo={}: a fret 0-12", v))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("tune=") {
                        raw_tune = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("damp=") {
                        gtr_damp = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("mics=") {
                        gtr_mics = Some(crate::guitar::parse_mics(v).map_err(err)?);
                    } else if let Some(v) = opt.strip_prefix("body_size=") {
                        let (lo, hi) = crate::guitar::body::BODY_SIZE;
                        gtr_body_size = Some(v.parse::<f64>().ok().filter(|x| (lo..=hi).contains(x)).ok_or_else(|| {
                            err(format!("body_size={}: a scale of the body, {}-{} (1 is the preset's own)", v, lo, hi))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("gauge6=") {
                        gtr_gauge6 = Some(crate::guitar::presets::Gauge6::from_name(v).ok_or_else(|| {
                            err(format!(
                                "gauge6={}: the low strings are {}",
                                v,
                                crate::guitar::presets::Gauge6::NAMES
                            ))
                        })?);
                    } else if let Some(v) = opt.strip_prefix("grid=") {
                        let g = v
                            .parse_finite::<f64>()
                            .ok()
                            .filter(|g| *g > 0.0)
                            .ok_or_else(|| err(format!("grid={}: beats per pattern slot", v)))?;
                        gtr_grid = Some(g);
                    } else if let Some(v) = opt.strip_prefix("excite=") {
                        inst_excite = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("tuning=") {
                        let i = match tunings.iter().position(|(n, _)| n == v) {
                            Some(i) => i,
                            None => {
                                let t = crate::tuning::Tuning::named(v).ok_or_else(|| {
                                    err(format!(
                                        "tuning={}: not a `tuning` line above or a built-in ({})",
                                        v,
                                        crate::tuning::BUILTINS.join(" ")
                                    ))
                                })?;
                                tunings.push((v.to_string(), t));
                                tunings.len() - 1
                            }
                        };
                        track_tuning = Some(i);
                    } else if let Some((k, v)) = opt.split_once('=').filter(|(k, _)| {
                        Param::from_name(k).map_or(false, |p| {
                            crate::physical::is_instrument_param(p)
                                || (inst_line && matches!(p, Param::Attack | Param::Release))
                        })
                    }) {
                        let value = v
                            .parse_finite::<f32>()
                            .map_err(|_| err(format!("invalid {} '{}'", k, v)))?;
                        let param = Param::from_name(k).unwrap();
                        if let Some(w) = clamp_warning(param, value) {
                            warnings.push(err(w));
                        }
                        inst_opts.push((param, value));
                    } else if let Some((k, v)) = opt.split_once('=').filter(|(k, _)| {
                        Param::from_name(k).map_or(false, |p| {
                            p.is_strip() || p.is_strip_comp_knob() || p.is_strip_insert()
                        })
                    }) {
                        let value = v
                            .parse_finite::<f32>()
                            .map_err(|_| err(format!("invalid {} '{}'", k, v)))?;
                        let param = Param::from_name(k).unwrap();
                        if let Some(w) = clamp_warning(param, value) {
                            warnings.push(err(w));
                        }
                        mix_opts.push((param, value));
                    } else if let Some(kit) = opt.strip_prefix("kit=") {
                        // A drum track: `kit=909` gives the track a 909
                        // board of its own on its own channel (the first
                        // on DRUM_CHANNEL), so its knobs, strip and stem
                        // are its alone. `kit=<track>` plays an earlier
                        // kit track's board instead: one machine, one
                        // strip, one stem, and the closed hat still
                        // chokes the open one across the two tracks. Any
                        // other name used to play the 909 too, so
                        // `kit=808` sounded like it had been honored.
                        channel = if let Some(own) = crate::drums::Kit::from_name(kit) {
                            if kit_boards == crate::drums::MAX_KITS {
                                return Err(err(format!(
                                    "too many kit=909 tracks (max {}, kit=break included); kit=<track> \
                                     shares an earlier kit track's board",
                                    crate::drums::MAX_KITS
                                )));
                            }
                            kit_boards += 1;
                            // the 909 says so too: a new board starts where
                            // the panel's knobs stand
                            let turned = own == crate::drums::Kit::Break;
                            mix_opts.push((Param::DrumKit, turned as u8 as f32));
                            let which = crate::drums::Kit::ALL_909.iter().position(|&k| k == own);
                            mix_opts.push((Param::Drum909, which.unwrap_or(0) as f32));
                            let board = crate::drums::kit_channel(kit_boards - 1);
                            kits.push((board, own));
                            board
                        } else {
                            track_channels
                                .iter()
                                .find(|(t, c)| {
                                    t == kit && crate::drums::kit_for_channel(*c).is_some()
                                })
                                .map(|(_, c)| *c)
                                .ok_or_else(|| {
                                    err(format!(
                                        "unknown kit '{}': kit=909 and kit=break give the \
                                         track its own board, kit=<track> shares the board of a kit \
                                         track defined above",
                                        kit
                                    ))
                                })?
                        };
                    } else if opt == "vox" {
                        // The voice box: notes play the vocoder's carrier,
                        // `=lyric` suffixes drive the formant voice
                        channel = crate::vox::VOX_CHANNEL;
                    } else if let Some(v) = opt.strip_prefix("wav=") {
                        // A recorded modulator for the vocoder, instead of
                        // the built-in formant voice
                        let path = file_named(v, folder).map_err(err)?;
                        vox_wav = Some(recordings.voice(&path).map_err(err)?);
                        channel = crate::vox::VOX_CHANNEL;
                    } else if let Some(v) = opt.strip_prefix("pitch=") {
                        // The performance line: sample-accurate carrier
                        // pitch (portamento, scoops, vibrato), authored
                        // as MIDI notes in a float32 wav on the
                        // modulator's clock. Float32 ONLY: a PCM curve
                        // would arrive normalized and transpose the
                        // melody to nonsense.
                        let path = file_named(v, folder).map_err(err)?;
                        let line = recordings.pitches(&path).map_err(err)?;
                        let top = line.0.iter().fold(0.0f32, |top, &m| top.max(m));
                        if top > 127.0 {
                            warnings.push(err(format!(
                                "pitch={v} goes up to {top:.0}: the line is in MIDI notes \
                                 (A4 is 69, the highest is 127), not in hertz or cents"
                            )));
                        }
                        vox_pitch = Some(line);
                        channel = crate::vox::VOX_CHANNEL;
                    } else if let Some(v) = opt.strip_prefix("wav_at=") {
                        // The modulator clock, made explicit: the wav
                        // (and any pitch= curve) starts at the FIRST vox
                        // note-on, and this declares which beat that is —
                        // checked after parsing, so removing some other
                        // note can never silently shift the vocal
                        let b = v
                            .parse_finite::<f64>()
                            .map_err(|_| err(format!("invalid wav_at '{}'", v)))?;
                        if b < 0.0 {
                            return Err(err("wav_at must be >= 0".into()));
                        }
                        vox_wav_at = Some(b);
                    } else if let Some(v) = opt.strip_prefix("patch=") {
                        // A private patch for this track: the file's
                        // voice-level parameters become this channel
                        let text = crate::patch::find(v, folder).map_err(err)?;
                        if crate::synth::is_block(&text) {
                            return Err(err(format!("{v}.patch is a synth block: a track plays it with synth={v}")));
                        }
                        let lines = patch_lines(&text).map_err(err)?;
                        // (a kit for the keys: on a track only the synth behind it would play)
                        let set = |p: Param| lines.iter().any(|&(param, value)| param == p && value >= 0.5);
                        if set(Param::DrumKeys) {
                            let kit = if set(Param::DrumKit) { "break" } else { "909" };
                            return Err(err(format!("patch '{v}' puts the drums on the keys: a track plays them with kit={kit}")));
                        }
                        for (param, value) in lines {
                            warnings.extend(
                                clamp_warning(param, value)
                                    .map(|w| err(format!("patch '{}': {}", v, w))),
                            );
                        }
                        let p = params_from_patch(&text).map_err(err)?;
                        channels.push(p);
                        channel = channels.len() as u16;
                        macros.push((channel, p.wiring));
                    } else if let Some(name) = opt.strip_prefix("sample=@") {
                        // a bounce of this song, rendered once it parses
                        let k = bounce_lines.iter().position(|b| b.1 == name).ok_or_else(|| {
                            err(format!(
                                "sample=@{}: no `bounce {} from ...` line above",
                                name, name
                            ))
                        })?;
                        smp_bounce = Some(k);
                        smp_data = Some(std::sync::Arc::new(crate::sampler::SampleData {
                            left: Vec::new(),
                            right: Vec::new(),
                            rate: 48000,
                        }));
                    } else if let Some(v) = opt.strip_prefix("sample=") {
                        let path = file_named(v, folder).map_err(err)?;
                        smp_data = Some(recordings.tape(&path).map_err(err)?);
                    } else if smp.is_some() && opt.starts_with("bits=") {
                        let v = &opt[5..];
                        let n: u32 = v
                            .parse()
                            .map_err(|_| err(format!("invalid bits '{}'", v)))?;
                        if !(4..=16).contains(&n) {
                            return Err(err("bits must be 4-16".into()));
                        }
                        smp_bits = Some(n);
                    } else if smp.is_some() && opt.starts_with("rate=") {
                        let v = &opt[5..];
                        let n: u32 = v
                            .parse()
                            .map_err(|_| err(format!("invalid rate '{}'", v)))?;
                        if !(2000..=96000).contains(&n) {
                            return Err(err("rate must be 2000-96000 Hz".into()));
                        }
                        smp_rate = Some(n);
                    } else if smp.is_some() && opt.starts_with("beats=") {
                        let v = &opt[6..];
                        let n: f64 = v
                            .parse_finite()
                            .map_err(|_| err(format!("invalid beats '{}'", v)))?;
                        if n <= 0.0 {
                            return Err(err("beats must be positive".into()));
                        }
                        smp_beats = Some(n);
                    } else if let Some(cfg) = smp.as_mut() {
                        let mut clamped = Vec::new();
                        parse_sampler_option(cfg, opt, &mut smp_mode_set, &mut clamped)
                            .map_err(err)?;
                        warnings.extend(clamped.into_iter().map(err));
                    } else if opt == "synth" {
                        return Err(err("which synth? synth=NAME plays the block that starts `synth NAME`".into()));
                    } else {
                        let knobs = track_synth.as_ref().map_or(String::new(), |s| format!(": {}", s.knob_names()));
                        return Err(err(format!("unknown track option '{}'{}", opt, knobs)));
                    }
                }
                if vln_preset.is_some() && players.is_some() {
                    return Err(err("players= goes with plain violin, viola, cello or contrabass, not violin=".into()));
                }
                if bowed.is_none() && (players.is_some() || stage.is_some()) {
                    return Err(err("players= and stage= belong to a violin, viola, cello or contrabass track".into()));
                }
                if long_ring && !matches!(bowed, Some(crate::strings::family::Family::Cello | crate::strings::family::Family::Bass)) {
                    return Err(err("vln_ring= belongs to a cello or contrabass track".into()));
                }
                if hollow_body && (vln_preset.is_some() || !matches!(bowed, Some(crate::strings::family::Family::Violin))) {
                    return Err(err("vln_body= belongs to a plain violin track, not violin=".into()));
                }
                if light_stroke && (vln_preset.is_some() || bowed.is_none()) {
                    return Err(err("vln_stroke= belongs to a plain violin, viola, cello or contrabass track, not violin=".into()));
                }
                let mut gtr_score = None;
                let mut vln_score = None;
                if let Some(preset) = gtr_preset {
                    if inst_kind.is_some() {
                        return Err(err("a track plays one instrument".into()));
                    }
                    if track_tuning.is_some() {
                        return Err(err("a guitar is tuned with tune= (standard dropd ... or \
                                        six notes low to high), not tuning="
                            .into()));
                    }
                    let tuning = match &raw_tune {
                        Some(v) => crate::guitar::score::parse_tuning(v).map_err(err)?,
                        None => crate::guitar::score::STANDARD,
                    };
                    let capo = gtr_capo.unwrap_or(0);
                    let gauge6 = gtr_gauge6.unwrap_or_default();
                    let body_size = gtr_body_size.unwrap_or(1.0);
                    if let Some(m) = &gtr_mics {
                        crate::guitar::body::GuitarBody::check_mics_sized(preset, m, body_size).map_err(err)?;
                    }
                    if gauge6 != crate::guitar::presets::Gauge6::Set
                        && preset != crate::guitar::presets::Preset::Steel
                    {
                        return Err(err("gauge6=pb070 is a steel string: use it with guitar=steel".into()));
                    }
                    let mut score = crate::guitar::score::GuitarScore::new(
                        tuning,
                        capo,
                        gtr_grid.unwrap_or(0.5),
                    );
                    if let Some(v) = &gtr_damp {
                        score.damp_strings(v, 0.0).map_err(err)?;
                    }
                    score.strokes = strokes.clone();
                    gtr_score = Some(score);
                    inst_kind = Some(crate::physical::InstrumentKind::Guitar(
                        crate::guitar::GuitarSpec {
                            preset,
                            tuning,
                            capo,
                            gauge6,
                            mics: gtr_mics,
                            human: crate::guitar::HumanSeed::for_track(&name),
                            body_size,
                        },
                    ));
                } else if let Some(family) = bowed {
                    if inst_kind.is_some() {
                        return Err(err("a track plays one instrument".into()));
                    }
                    if gtr_capo.is_some() || gtr_grid.is_some() || gtr_damp.is_some() || gtr_gauge6.is_some() || gtr_mics.is_some() {
                        return Err(err("capo=, grid=, damp=, gauge6= and mics= belong to a guitar track".into()));
                    }
                    if track_tuning.is_some() {
                        return Err(err("bowed strings are tuned with tune= (four notes low to high), not tuning=".into()));
                    }
                    let tuning = match raw_tune.as_deref() {
                        None | Some("standard") => family.tuning(),
                        Some(v) => crate::strings::violin_score::parse_tuning(v).map_err(err)?,
                    };
                    let body_size = gtr_body_size.unwrap_or(1.0);
                    if !(crate::strings::BODY_SIZE.0..=crate::strings::BODY_SIZE.1).contains(&body_size) {
                        return Err(err(format!("body_size={body_size}: 0.8-1.3")));
                    }
                    let players = players.unwrap_or(1);
                    vln_score = Some(crate::strings::violin_score::ViolinScore::section(tuning, players));
                    inst_kind = Some(crate::physical::InstrumentKind::Section(crate::strings::section::SectionSpec {
                        family,
                        players,
                        tuning,
                        human: crate::strings::HumanSeed::for_track(&name),
                        body_size,
                        width: stage.unwrap_or(0.5),
                        long_ring,
                        light_stroke,
                        hollow_body,
                    }));
                } else if let Some(preset) = vln_preset {
                    if inst_kind.is_some() {
                        return Err(err("a track plays one instrument".into()));
                    }
                    if gtr_capo.is_some()
                        || gtr_grid.is_some()
                        || gtr_damp.is_some()
                        || gtr_gauge6.is_some()
                    {
                        return Err(err("capo=, grid=, damp= and gauge6= belong to a guitar track".into()));
                    }
                    if track_tuning.is_some() {
                        return Err(err("a violin is tuned with tune= (standard cross sawmill calico baroque or four notes low to high), not tuning=".into()));
                    }
                    let tuning = match &raw_tune {
                        Some(v) => crate::strings::violin_score::parse_tuning(v).map_err(err)?,
                        None => crate::strings::violin::STANDARD_TUNING,
                    };
                    let body_size = gtr_body_size.unwrap_or(1.0);
                    if let Some(m) = &gtr_mics {
                        crate::strings::violin::ViolinSpec::check_mics_sized(preset, m, body_size).map_err(err)?;
                    }
                    vln_score = Some(crate::strings::violin_score::ViolinScore::new(tuning));
                    inst_kind = Some(crate::physical::InstrumentKind::Violin(
                        crate::strings::violin::ViolinSpec {
                            preset,
                            tuning,
                            mics: gtr_mics,
                            human: crate::strings::HumanSeed::for_track(&name),
                            body_size,
                        },
                    ));
                } else if gtr_capo.is_some()
                    || raw_tune.is_some()
                    || (gtr_grid.is_some() && crate::drums::kit_for_channel(channel).is_none())
                    || gtr_damp.is_some()
                    || gtr_gauge6.is_some()
                    || gtr_mics.is_some()
                    || gtr_body_size.is_some()
                {
                    return Err(err("capo=, tune=, grid=, damp=, gauge6=, mics= and body_size= belong to a guitar or violin track (grid= also to a kit)".into()));
                }
                // a piano's unplayed strings stand in the track's tuning too
                if let (Some(crate::physical::InstrumentKind::Piano(spec)), Some(t)) =
                    (&mut inst_kind, track_tuning)
                {
                    let mut cents = vec![0.0f32; 128];
                    for k in 0..128 {
                        if let Some((key, c)) = crate::tuning::nearest_key(tunings[t].1.hz(k)) {
                            cents[key as usize] = c as f32;
                        }
                    }
                    spec.temper = Some(cents);
                }
                if let Some(crate::physical::InstrumentKind::Plate(p)) = &mut inst_kind {
                    p.aspect = plate_aspect.unwrap_or(1.0);
                    p.root = plate_root;
                    p.modes = plate_modes.unwrap_or(p.modes);
                } else if plate_aspect.is_some() || plate_root.is_some() || plate_modes.is_some() {
                    return Err(err("aspect=, root= and modes= belong to a plate track".into()));
                }
                if let Some(kind) = inst_kind {
                    if smp.is_some() || channel != 0 {
                        return Err(err(
                            "an instrument track (string, modal=, additive, growl, piano, synth=) cannot also be a \
                             sample=, kit=, vox or patch= track"
                                .into(),
                        ));
                    }
                    if inst_excite.is_some() && !kind.excitable() {
                        return Err(err(
                            "excite= drives a string or modal= body; an additive voice, a growl or a synth has none"
                                .into(),
                        ));
                    }
                    if instruments.len() >= crate::physical::MAX_INSTRUMENTS {
                        return Err(err(format!(
                            "too many instrument tracks (max {})",
                            crate::physical::MAX_INSTRUMENTS
                        )));
                    }
                    for &(param, _) in &inst_opts {
                        if crate::physical::is_instrument_param(param) && !kind.takes(param) {
                            return Err(err(format!(
                                "{}= belongs to a{} {} track",
                                param.name(),
                                if crate::physical::param_owner(param) == "additive" { "n" } else { "" },
                                crate::physical::param_owner(param)
                            )));
                        }
                    }
                    channel =
                        crate::physical::INSTRUMENT_CHANNEL_BASE + instruments.len() as u16;
                    if let Some(src) = inst_excite.take() {
                        excite_from.push((line_no, instruments.len(), src));
                    }
                    instruments.push(crate::physical::InstrumentSpec { kind, excite: None });
                    for (param, value) in inst_opts.drain(..) {
                        events.push((0.0, 1, param_event(param, value, channel)));
                    }
                } else if let Some((param, _)) = inst_opts.first() {
                    return Err(err(format!(
                        "unknown track option '{}=' (it belongs to an instrument track: {})",
                        param.name(),
                        crate::physical::param_owner(*param)
                    )));
                } else if inst_excite.is_some() {
                    return Err(err(
                        "excite= needs an instrument track to excite (string or modal=)".into(),
                    ));
                }
                if let Some(mut cfg) = smp {
                    let mut data = smp_data
                        .ok_or_else(|| err("sampler track needs sample=file.wav".into()))?;
                    if vocal.is_some() {
                        // the take plays once, at its own speed, from at=
                        cfg.keytrack = false;
                        cfg.mode = crate::sampler::PlayMode::OneShot;
                    }
                    // Chop pads are drum pads: fire-and-forget unless the
                    // track says otherwise
                    if cfg.chop > 1 && !smp_mode_set {
                        cfg.mode = crate::sampler::PlayMode::OneShot;
                    }
                    if cfg.slices > 0 {
                        if cfg.chop > 1 {
                            return Err(err("slice= and chop= are two ways to cut a reel; pick one".into()));
                        }
                        if cfg.psola || cfg.formant {
                            return Err(err("a slice track pitches by resample or by `stretch`, not psola or formant".into()));
                        }
                        if !smp_mode_set {
                            cfg.mode = crate::sampler::PlayMode::Gate;
                        }
                        // one slice's length in beats, the picks' default
                        let beats = match (smp_beats, smp_bounce) {
                            (Some(b), _) => b,
                            (None, Some(k)) => {
                                let (a, b) = (bounce_lines[k].2, bounce_lines[k].3);
                                let total = (b - a) * 60.0 / bpm;
                                let r0 = (cfg.start as f64).min(total);
                                let r1 = if cfg.end > 0.0 { (cfg.end as f64).min(total) } else { total };
                                (r1 - r0).max(0.0) * bpm / 60.0
                            }
                            (None, None) => {
                                let rate = data.rate.max(1) as f64;
                                let total = data.frames() as f64 / rate;
                                let r0 = (cfg.start as f64).min(total);
                                let r1 = if cfg.end > 0.0 { (cfg.end as f64).min(total) } else { total };
                                (r1 - r0).max(0.0) / cfg.speed.max(0.03) as f64 * bpm / 60.0
                            }
                        };
                        let one = beats / cfg.slices as f64;
                        if one <= REST_EPSILON_BEATS {
                            return Err(err("the reel's slices have no length".into()));
                        }
                        slice_track = Some((cfg.slices, one));
                    } else if cfg.stretch {
                        return Err(err("`stretch` pitches a slice track's picks: add slice=N".into()));
                    }
                    if let Some(k) = smp_bounce {
                        // bits=, rate= and beats= wait for the bounce
                        bounce_reels.push((
                            k,
                            samplers.len(),
                            smp_bits.take(),
                            smp_rate.take(),
                            smp_beats.take().map(|b| b * 60.0 / bpm),
                        ));
                    }
                    // Vintage converters: resample/truncate the reel once
                    // at load, and play it back through the ZOH DAC
                    if smp_bits.is_some() || smp_rate.is_some() {
                        data = recordings.crunched(&data, smp_bits, smp_rate);
                        cfg.zoh = true;
                    }
                    // beats=N: fit the playback region (the loop if there
                    // is one) to exactly N beats at the song's tempo
                    if let Some(beats) = smp_beats {
                        let rate = data.rate.max(1) as f64;
                        let total = data.frames() as f64 / rate;
                        let (a, b) = match cfg.loop_pts {
                            Some((a, b)) => {
                                ((a as f64).max(cfg.start as f64), (b as f64).min(total))
                            }
                            None => (
                                cfg.start as f64,
                                if cfg.end > 0.0 { cfg.end as f64 } else { total },
                            ),
                        };
                        let secs = (b - a).max(1e-3);
                        let speed = secs / (beats * 60.0 / bpm);
                        warnings.extend(
                            range_warning(&format!("beats={} needs playback speed", beats), speed as f32, 0.03, 32.0)
                                .map(&err),
                        );
                        cfg.speed = speed.clamp(0.03, 32.0) as f32;
                    }
                    if samplers.len() >= crate::sampler::MAX_SLOTS {
                        return Err(err(format!(
                            "too many sampler tracks (max {})",
                            crate::sampler::MAX_SLOTS
                        )));
                    }
                    channel = crate::sampler::SAMPLER_CHANNEL_BASE + samplers.len() as u16;
                    samplers.push(crate::sampler::SamplerSlot { data, cfg });
                    if let Some((path, at, req)) = vocal.take() {
                        vocal_specs.push((line_no, name.clone(), samplers.len() - 1, channel, at, path, req));
                    }
                }
                // A bare synth track gets a PRIVATE channel seeded from
                // the panel's musical default. It used to play on channel
                // 0 — the live panel itself — where per-track voice-level
                // automation silently lost to (or fought over) the shared
                // panel state: `automate sub.waveform 0` left three
                // detuned saws playing. Same sound at rest, but now the
                // track's automation actually lands on its own voice.
                if channel == 0 {
                    channels.push(ParamValues::default());
                    channel = channels.len() as u16;
                    bare.push(channel);
                }
                if track_tuning.is_some() && crate::drums::kit_for_channel(channel).is_some() {
                    return Err(err("a kit track plays drum voices, not pitches: no tuning=".into()));
                }
                if track_tuning.is_some() && slice_track.is_some() {
                    return Err(err("a slice track plays slice picks, not pitches: no tuning=".into()));
                }
                if glide_from_any {
                    let synth = crate::drums::kit_for_channel(channel).is_none()
                        && crate::sampler::slot_for_channel(channel).is_none()
                        && crate::physical::instrument_for_channel(channel).is_none();
                    if !synth {
                        return Err(err("glide_from= needs a synth track, no other has `glide`".into()));
                    }
                    mix.glide_from_any.push(channel);
                }
                if words_wait && channel != crate::vox::VOX_CHANNEL {
                    return Err(err("words= needs a vox track, no other sings words".into()));
                }
                mix.words_wait |= words_wait;
                if let Some(spec) = shape_spec {
                    let shaper = crate::inserts::Shaper::parse(&spec, shape_beats).map_err(err)?;
                    // one strip per channel: a later shape on a shared
                    // board replaces the earlier one
                    mix.shapers.retain(|(c, _)| *c != channel);
                    mix.shapers.push((channel, shaper));
                } else if shape_beats.is_some() {
                    return Err(err("shape_beats= needs a shape= on the same track".into()));
                }
                if let Some(spec) = track_duck_from {
                    duck_from.push((line_no, channel, spec));
                }
                if let Some(hits) = track_duck_at {
                    push_duck_hits(&mut events, &mut mix, channel, &hits);
                }
                for (dest, spec) in track_routes {
                    xmod_from.push((line_no, channel, dest, spec));
                }
                if let Some(name) = track_spec_from {
                    spec_from.push((line_no, channel, name));
                }
                if let Some(spec) = track_body {
                    let (a, b) = parse_body(&spec).map_err(err)?;
                    mix.bodies.retain(|(c, _, _)| *c != channel);
                    mix.bodies.push((channel, a, b));
                }
                if let Some(set) = track_pitches {
                    mix.gran_pitches.retain(|(c, _)| *c != channel);
                    mix.gran_pitches.push((channel, set));
                }
                for (param, value) in mix_opts {
                    events.push((
                        0.0,
                        1,
                        param_event(param, value, channel),
                    ));
                }
                track_channels.push((name, channel));
                let guitar = gtr_score.map(|g| {
                    guitars.push((channel, track_channels.len() - 1, g));
                    guitars.len() - 1
                });
                let violin = vln_score.map(|v| {
                    violins.push((channel, track_channels.len() - 1, v));
                    violins.len() - 1
                });
                mode = TrackMode::Notes {
                    vel,
                    len,
                    channel,
                    swing,
                    track: track_channels.len() - 1,
                    slices: slice_track,
                    tuning: track_tuning,
                    guitar,
                    violin,
                    bar: gtr_grid.map(crate::grid::Bar::new).unwrap_or_default(),
                };
            }
            "automate" => {
                let toks: Vec<&str> = line.split_whitespace().collect();
                let name = toks
                    .get(1)
                    .copied()
                    .ok_or_else(|| err("automate needs a parameter name".into()))?
                    .trim_end_matches(':');
                // `automate m2.phase`: a time warp on one track's notes
                if name == "phase" {
                    return Err(err("phase belongs to a track: automate <track>.phase".into()));
                }
                if let Some(track) = name.strip_suffix(".phase") {
                    let idx = track_channels
                        .iter()
                        .position(|(t, _)| t == track)
                        .ok_or_else(|| {
                            err(format!(
                                "automate '{}': no track named '{}' defined above",
                                name, track
                            ))
                        })?;
                    if toks.len() > 2 {
                        return Err(err(
                            "a phase lane takes breakpoints on the following lines".into(),
                        ));
                    }
                    track_beat = 0.0;
                    mode = TrackMode::Phase {
                        track: idx,
                        current: None,
                    };
                    continue;
                }
                let (channel, pname) =
                    lane_target("automate", name, &track_channels, &instruments, &macros).map_err(&err)?;
                warnings.extend(idle_strip_knob("automate", channel, pname).map(&err));
                // One-line section automation:
                //   automate vox_mode: 1 during CH1,CH2 [base 0]
                // sets the value at each section's start; `base` is the
                // value everywhere else (asserted at beat 0, restored at
                // each section end). The beat arithmetic that used to be
                // hand-built R:.../value token chains is the parser's job.
                if toks.get(3).copied() == Some("during") {
                    if pname == "bpm" {
                        return Err(err("`during` cannot drive the tempo lane".into()));
                    }
                    let param = lane_param(channel, pname, &instruments).map_err(&err)?;
                    // `{expr}` during a section runs through each one
                    let gen_value = match gen_index(toks[2]) {
                        Some(k) => Some(gens.get(k).ok_or_else(|| err("bad expression".into()))?),
                        None => None,
                    };
                    let value: f32 = if gen_value.is_some() {
                        0.0
                    } else {
                        toks[2]
                            .parse_finite()
                            .map_err(|_| err(format!("invalid value '{}'", toks[2])))?
                    };
                    if let Some(w) = clamp_warning(param, value).filter(|_| gen_value.is_none()) {
                        warnings.push(err(w));
                    }
                    let names = toks.get(4).copied().ok_or_else(|| {
                        err("`during` needs section names, e.g. during CH1,CH2".into())
                    })?;
                    let base: Option<f32> = match toks.get(5).copied() {
                        Some("base") => Some(
                            toks.get(6)
                                .copied()
                                .ok_or_else(|| err("`base` needs a value".into()))?
                                .parse_finite()
                                .map_err(|_| err("invalid base value".into()))?,
                        ),
                        Some(t) => return Err(err(format!("unexpected token '{}'", t))),
                        None => None,
                    };
                    if toks.len() > 7 {
                        return Err(err(format!("unexpected token '{}'", toks[7])));
                    }
                    if let Some(w) = base.and_then(|b| clamp_warning(param, b)) {
                        warnings.push(err(w));
                    }
                    if let Some(base) = base {
                        bases.push(events.len());
                        events.push((
                            0.0,
                            1,
                            param_event(param, base, channel),
                        ));
                    }
                    for sname in names.split(',').filter(|s| !s.is_empty()) {
                        let &(a, b) = sections.get(sname).ok_or_else(|| {
                            err(format!("unknown section '{}' (define it above)", sname))
                        })?;
                        let first = events.len();
                        if let Some(expr) = gen_value {
                            let seg = GenSegment { start: a, dur: Some(b - a), rate: GEN_STEPS_PER_BEAT };
                            let (points, warn) = seg
                                .run(expr, param, base, gen)
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            warnings.extend(warn.map(&err));
                            for (beat, v) in points {
                                events.push((beat, 1, param_event(param, v, channel)));
                            }
                        } else {
                            events.push((
                                a,
                                1,
                                param_event(param, value, channel),
                            ));
                        }
                        during.push((param, channel, a, b, first..events.len()));
                        if let Some(base) = base {
                            bases.push(events.len());
                            events.push((
                                b,
                                1,
                                param_event(param, base, channel),
                            ));
                        }
                    }
                    mode = TrackMode::None;
                    continue;
                }
                if toks.len() > 2 {
                    warnings.push(err(format!(
                        "automate {name}: the values on this line are not read; they go on the \
                         next one (or here as `VALUE during SECTION`)"
                    )));
                }
                if pname == "bpm" && channel == 0 {
                    track_beat = 0.0;
                    mode = TrackMode::Tempo { current: None };
                    continue;
                }
                let param = lane_param(channel, pname, &instruments).map_err(&err)?;
                track_beat = 0.0;
                mode = TrackMode::Automation {
                    param,
                    current: None,
                    channel,
                };
            }
            _ => match &mut mode {
                TrackMode::None => {
                    return Err(err(
                        "event tokens before any 'track' or 'automate' line".into()
                    ));
                }
                TrackMode::Bus => {
                    return Err(err(
                        "a bus plays no notes: its tracks= do (start a track line first)".into(),
                    ));
                }
                TrackMode::Phrase(name) => {
                    let line = expand_groups(&written).map_err(err)?;
                    phrases.write(name, tokenize(&line).map_err(err)?, line_no + 1).map_err(err)?;
                }
                TrackMode::Notes {
                    vel,
                    len,
                    channel,
                    swing,
                    track,
                    slices,
                    tuning,
                    guitar,
                    violin,
                    bar,
                } => {
                    let swing = *swing;
                    let guitar = *guitar;
                    let violin = *violin;
                    let (vel, len, channel, track, slices) = (*vel, *len, *channel, *track, *slices);
                    let tuning = tuning.map(|i| &tunings[i].1);
                    let first_event = events.len();
                    let drums = kit_played(&kits, channel);
                    let by = match (guitar, violin, slices, drums) {
                        (Some(_), ..) => By::Guitar,
                        (_, Some(v), ..) if violins[v].2.fingers() => By::Violin,
                        (_, Some(_), ..) => By::Section,
                        (_, _, Some(_), _) => By::Slices,
                        (.., Some(_)) => By::Drums,
                        _ => By::Keys,
                    };
                    let line = expand_groups(&written).map_err(err)?;
                    let tokens = tokenize(&line).map_err(err)?;
                    for (token, played) in phrases.steps(tokens, bar).map_err(err)? {
                        // (a mistake in a phrase is on another line)
                        let err = |msg: String| err(written_on(played.line, msg));
                        places.end(track_beat);
                        track_beat -= played.back * played.stretch;
                        places.step(&token, &played, by, channel, track_beat);
                        if token == "|" {
                            // (once a track: every later one is off as well.
                            // A stretched phrase has bars of its own.)
                            if off_bar != Some(track) && played.stretch == 1.0 {
                                if let Some(why) = bars.misplaced(track_beat) {
                                    warnings.push(err(why));
                                    off_bar = Some(track);
                                }
                            }
                            continue;
                        }
                        if let Some(beat) = seek_target(&token) {
                            track_beat = resolve_seek(beat, &sections, &bars).map_err(err)?;
                            continue;
                        }
                        if gen_index(&token).is_some() {
                            return Err(err("an {expression} is for lanes, not for notes".into()));
                        }
                        let vel = played.default_vel.unwrap_or(vel);
                        let len = played.default_len.unwrap_or(len);
                        if played.is_changed() && (guitar.is_some() || violin.is_some() || slices.is_some()) {
                            return Err(err(format!(
                                "token '{token}': guitar, violin and slice tracks play a phrase as \
                                 written, without + - * or @"
                            )));
                        }
                        // A guitar track's tokens: guitar/score.rs
                        if let Some(g) = guitar {
                            let ctx = crate::guitar::score::Ctx { vel, len, swing };
                            let before = places.on.then(|| guitars[g].2.mark());
                            track_beat += guitars[g]
                                .2
                                .token(&token, track_beat, ctx)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                            places.played(before.and_then(|b| guitars[g].2.heard_since(b)));
                            continue;
                        }
                        // A violin track's tokens: strings/violin_score.rs
                        if let Some(v) = violin {
                            let ctx = crate::strings::violin_score::Ctx { vel, len, swing };
                            let before = places.on.then(|| violins[v].2.mark());
                            track_beat += violins[v]
                                .2
                                .token(&token, track_beat, ctx)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                            places.played(before.and_then(|b| violins[v].2.heard_since(b)));
                            continue;
                        }
                        // A slice track's picks: `7`, `7r`, `7+3`, `[2 9]:0.5`
                        if let Some((n, one)) = slices {
                            let (picks, dur, vel, shift) = parse_slice_token(&token, n, vel)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                            let dur = if dur.is_nan() { one } else { dur };
                            if dur <= REST_EPSILON_BEATS {
                                continue;
                            }
                            warnings.extend(
                                range_warning(&format!("token '{}': velocity", token), vel, 0.0, 1.0)
                                    .map(&err),
                            );
                            let vel = vel.clamp(0.0, 1.0);
                            let ph = track_beat.rem_euclid(0.5);
                            let lean = if swing != 0.5 && (ph - 0.25).abs() < 1e-6 {
                                (swing - 0.5) * 0.5
                            } else {
                                0.0
                            };
                            let sound_beat = (track_beat + shift + lean).max(0.0);
                            let gap = ((1.0 - gate) * dur).min(GATE_GAP_MAX_S * bpm / 60.0);
                            let off_beat = sound_beat + dur - gap;
                            for mut hit in picks.iter().copied() {
                                hit.velocity = vel;
                                events.push((sound_beat, 2, EventKind::SliceOn { channel, hit }));
                            }
                            for hit in &picks {
                                events.push((off_beat, 0, EventKind::NoteOff { note: hit.note, channel }));
                            }
                            track_beat += dur;
                            continue;
                        }
                        // `=lyric` rides the note it belongs to; split it
                        // off before note parsing (phoneme durations use
                        // ':' and '@' of their own)
                        let (token, lyric) = match token.rfind('=') {
                            Some(i) => (token[..i].to_string(), Some(&token[i + 1..])),
                            None => (token.clone(), None),
                        };
                        // `>target` note bends ride the note (`C4:2>G3`,
                        // `[C4>D4 G4]`, `[..]>-12`); split them off too
                        let (token, mut bends) = split_bends(&token)
                            .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                        let (mut notes, dur, vel, shift, mut fine) =
                            parse_note_token(&token, vel, len, drums)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                        let (dur, vel, shift) = (dur * played.stretch, vel * played.vel, shift * played.stretch);
                        if played.semitones != 0 {
                            if drums.is_some() {
                                return Err(err(format!("token '{token}': a drum hit has no pitch to move")));
                            }
                            transpose(&mut notes, &mut fine, &mut bends, played.semitones)
                                .map_err(|m| err(format!("token '{token}': {m}")))?;
                        }
                        if !bends.is_empty() {
                            if notes.is_empty() {
                                return Err(err(format!(
                                    "token '{}': a rest has no pitch to bend",
                                    token
                                )));
                            }
                            if drums.is_some() {
                                return Err(err(format!(
                                    "token '{}': a drum hit has no pitch to bend",
                                    token
                                )));
                            }
                        }
                        // the track's own vel= is clamped already: this is an
                        // explicit `@` past the range
                        warnings.extend(
                            range_warning(&format!("token '{}': velocity", token), vel, 0.0, 1.0)
                                .map(&err),
                        );
                        let vel = vel.clamp(0.0, 1.0);
                        // swing: every offbeat 16th in the pair leans late
                        // by (swing - 0.5) of the pair; the cursor stays
                        // on the grid so durations never accumulate error
                        let ph = track_beat.rem_euclid(0.5);
                        let lean = if swing != 0.5 && (ph - 0.25).abs() < 1e-6 {
                            (swing - 0.5) * 0.5
                        } else {
                            0.0
                        };
                        let sound_beat = (track_beat + shift + lean).max(0.0);
                        places.notes(sound_beat, vel, &notes, &fine);
                        // A `root=bass` tuning roots itself on this chord's
                        // lowest note (adaptive just intonation)
                        let rebased = tuning
                            .filter(|t| t.follow_bass)
                            .and_then(|t| notes.iter().min().map(|&bass| t.over(bass)));
                        let tuning = rebased.as_ref().or(tuning);
                        // On a growl they are letters too, for its mouth to
                        // walk by: `E1:2=roar*3` (growl.rs)
                        let growl = crate::physical::instrument_for_channel(channel)
                            .and_then(|i| instruments.get_mut(i))
                            .and_then(|s| match &mut s.kind {
                                crate::physical::InstrumentKind::Growl(growl) => Some(growl),
                                _ => None,
                            });
                        let growls = growl.is_some();
                        let lyric = match (lyric, growl) {
                            (Some(word), Some(growl)) => {
                                let (path, walk) = growl
                                    .walk(word)
                                    .map_err(|m| err(format!("token '{token}={word}': {m}")))?;
                                if notes.is_empty() {
                                    return Err(err(format!("token '{token}={word}': a rest has nothing to growl")));
                                }
                                for (param, value) in [(Param::GrlPath, path), (Param::GrlWalk, walk)] {
                                    events.push((sound_beat, 1, param_event(param, value, channel)));
                                }
                                None
                            }
                            (lyric, _) => lyric,
                        };
                        if let Some(lyric) = lyric {
                            if channel != crate::vox::VOX_CHANNEL {
                                return Err(err(format!(
                                    "token '{}': lyrics need a vox track (add `vox` to the track line)",
                                    token
                                )));
                            }
                            if notes.is_empty() {
                                return Err(err(format!(
                                    "token '{}': a lyric needs a note to ride on, not a rest",
                                    token
                                )));
                            }
                            let syl = crate::vox::parse_lyric(lyric)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                            // The vowel owns the beat: the syllable
                            // fires early by its onset length, so the
                            // consonants speak into the note and the
                            // nucleus lands on the note-on
                            let lead_beats =
                                crate::vox::onset_lead_ms(&syl) as f64 * 0.001 * bpm / 60.0;
                            let note = *notes.iter().min().unwrap();
                            let note = note_pitch(note, fine[0], tuning)
                                .and_then(crate::tuning::nearest_key)
                                .map_or(note, |(k, _)| k);
                            events.push((
                                (sound_beat - lead_beats).max(0.0),
                                1,
                                EventKind::VoxLead {
                                    syl,
                                    note,
                                    velocity: vel,
                                    next: f32::INFINITY,
                                    at: sound_beat,
                                },
                            ));
                        }
                        // gate means "a small separation", not a fraction
                        // of ANY note: proportional for short notes,
                        // capped at 80 ms for long ones — gate 0.98 on a
                        // 128-beat pad must not cut beats of held keys.
                        // (The cap uses the base bpm; a tempo lane
                        // stretches it with everything else.)
                        let gap = ((1.0 - gate) * dur).min(GATE_GAP_MAX_S * bpm / 60.0);
                        let off_beat = sound_beat + dur - gap;
                        // A tuned note (the track's tuning=, `+13.7c`,
                        // `220hz`) plays the key nearest its pitch that the
                        // track is not holding at another pitch, and tells
                        // the engine the cents from that key's 12-TET pitch
                        let tuned = tuning.is_some() || fine.iter().any(|f| *f != Fine::Key);
                        if drums.is_some() && fine.iter().any(|f| *f != Fine::Key) {
                            return Err(err(format!(
                                "token '{}': a drum hit has no pitch to tune",
                                token
                            )));
                        }
                        let mut keys = notes.clone();
                        let mut tunes: Vec<Option<f32>> = vec![None; notes.len()];
                        let mut pitches: Vec<f64> = Vec::with_capacity(notes.len());
                        for (k, &note) in notes.iter().enumerate() {
                            if drums.is_some() {
                                break;
                            }
                            let hz = note_pitch(note, fine[k], tuning).unwrap_or(0.0);
                            pitches.push(hz);
                            // a key the track holds at another pitch
                            let busy = |key: u8| {
                                tuned_keys.get(&(track, key)).map_or(false, |held| {
                                    held.iter().any(|&(on, off, f)| {
                                        on < off_beat && sound_beat < off && (f / hz - 1.0).abs() > 1e-9
                                    })
                                })
                            };
                            // (a plain note moves off a key a tuned one holds)
                            if tuned || busy(note) {
                                let Some((near, _)) = crate::tuning::nearest_key(hz) else {
                                    return Err(err(format!(
                                        "token '{}': {:.2} Hz is off the keyboard",
                                        token, hz
                                    )));
                                };
                                let key = (0..=12i32)
                                    .flat_map(|d| [d, -d])
                                    .map(|d| near as i32 + d)
                                    .find(|&k| (0..=127).contains(&k) && !busy(k as u8))
                                    .ok_or_else(|| {
                                        err(format!(
                                            "token '{}': every key near {:.2} Hz is held at another pitch",
                                            token, hz
                                        ))
                                    })? as u8;
                                keys[k] = key;
                                // (a pitch exactly on its key sends none)
                                let cents = 1200.0
                                    * (hz / crate::tuning::equal_hz(key as f64, 440.0)).log2();
                                tunes[k] = (cents.abs() > 1e-6).then_some(cents as f32);
                            }
                            tuned_keys
                                .entry((track, keys[k]))
                                .or_default()
                                .push((sound_beat, off_beat, hz));
                        }
                        for (k, &note) in keys.iter().enumerate() {
                            if let Some(cents) = tunes[k] {
                                events.push((
                                    sound_beat,
                                    2,
                                    EventKind::Tune {
                                        note,
                                        channel,
                                        cents,
                                    },
                                ));
                            }
                            // (the off beat, seconds below, like a bend's)
                            if growls || synth_of(channel, &instruments).is_some() {
                                events.push((sound_beat, 2, EventKind::Length { channel, seconds: off_beat }));
                            }
                            events.push((
                                sound_beat,
                                2,
                                EventKind::NoteOn {
                                    note,
                                    velocity: vel,
                                    channel,
                                },
                            ));
                        }
                        for &note in &keys {
                            events.push((off_beat, 0, EventKind::NoteOff { note, channel }));
                        }
                        // Each bend glides over its note's held length;
                        // `seconds` holds the off beat until the tempo map
                        // turns it into a length below
                        for (k, &note) in keys.iter().enumerate() {
                            let Some(target) = bends.target(k) else {
                                continue;
                            };
                            // in tune: from the note's own pitch to the
                            // target's pitch in the track's tuning
                            let semitones = match target {
                                BendTarget::Note(t) if tuned => {
                                    let to = note_pitch(t, Fine::Key, tuning).unwrap_or(pitches[k]);
                                    (12.0 * (to / pitches[k]).log2()) as f32
                                }
                                _ => target.semitones_from(notes[k]),
                            };
                            if semitones != 0.0 {
                                events.push((
                                    sound_beat,
                                    3,
                                    EventKind::Bend {
                                        note,
                                        channel,
                                        semitones,
                                        seconds: off_beat,
                                    },
                                ));
                            }
                        }
                        track_beat += dur;
                    }
                    places.end(track_beat);
                    note_spans.push((first_event, events.len(), track));
                }
                TrackMode::Automation {
                    param,
                    current,
                    channel,
                } => {
                    let (param, channel) = (*param, *channel);
                    let tokens = lane_tokens(&written, &mut phrases).map_err(err)?;
                    let last = tokens.len().saturating_sub(1);
                    for (ti, (token, played)) in tokens.into_iter().enumerate() {
                        let err = |msg: String| err(written_on(played.line, msg));
                        places.step(&token, &played, By::Lane, channel, track_beat);
                        if token == "|" {
                            continue;
                        }
                        if let Some(beat) = seek_target(&token) {
                            track_beat = resolve_seek(beat, &sections, &bars).map_err(err)?;
                            continue;
                        }
                        if let Some(k) = gen_index(&token) {
                            // A generative segment: the expression at
                            // control rate for its duration
                            let expr = gens.get(k).ok_or_else(|| err("bad expression".into()))?;
                            let seg = GenSegment::parse(&token, track_beat)
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            if seg.dur.is_none() && ti != last {
                                return Err(err(format!(
                                    "{} with no duration runs to the end of the song, so it \
                                     ends its lane; give it one ({}:16) to go on",
                                    expr, expr
                                )));
                            }
                            let (points, warn) = seg
                                .run(expr, param, *current, gen)
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            warnings.extend(warn.map(&err));
                            for &(beat, v) in &points {
                                events.push((beat, 1, param_event(param, v, channel)));
                            }
                            if let Some(&(_, last)) = points.last() {
                                *current = Some(last);
                            }
                            track_beat = seg.end(gen).max(track_beat);
                            continue;
                        }
                        let seg = parse_automation_token(&token)
                            .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                        warnings.extend(idle_shape(&token).map(&err));
                        places.lane(&seg);
                        match seg {
                            AutoToken::Hold(dur) => track_beat += dur,
                            AutoToken::Set(value) => {
                                if let Some(w) = clamp_warning(param, value) {
                                    warnings.push(err(w));
                                }
                                events.push((
                                    track_beat,
                                    1,
                                    param_event(param, value, channel),
                                ));
                                *current = Some(value);
                            }
                            AutoToken::Ramp { to, dur, shape } => {
                                if let Some(w) = clamp_warning(param, to) {
                                    warnings.push(err(w));
                                }
                                let from = current.ok_or_else(|| {
                                    err(format!(
                                        "token '{}': first token of an automate track must be a plain starting value",
                                        token
                                    ))
                                })?;
                                emit_ramp(
                                    &mut events,
                                    param,
                                    channel,
                                    from,
                                    to,
                                    track_beat,
                                    dur,
                                    shape,
                                );
                                *current = Some(to);
                                track_beat += dur;
                            }
                        }
                    }
                    places.end(track_beat);
                }
                TrackMode::Tempo { current } => {
                    for (token, played) in lane_tokens(&written, &mut phrases).map_err(err)? {
                        let err = |msg: String| err(written_on(played.line, msg));
                        places.step(&token, &played, By::Lane, 0, track_beat);
                        if token == "|" {
                            continue;
                        }
                        if let Some(beat) = seek_target(&token) {
                            track_beat = resolve_seek(beat, &sections, &bars).map_err(err)?;
                            continue;
                        }
                        if let Some(k) = gen_index(&token) {
                            // The tempo itself from an expression: the
                            // grid steps land as plain sets
                            let expr = gens.get(k).ok_or_else(|| err("bad expression".into()))?;
                            let seg = GenSegment::parse(&token, track_beat)
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            let points = seg
                                .run_untimed(expr, *current, "the tempo lane sets the clock t runs on")
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            for &(beat, v) in &points {
                                if !(20.0..=MAX_SONG_BPM).contains(&v) {
                                    return Err(err(format!(
                                        "{}: bpm {} at beat {} (bpm must be 20-{MAX_SONG_BPM})",
                                        expr, v, beat
                                    )));
                                }
                                tempo_lane.push((beat, AutoToken::Set(v)));
                            }
                            if let Some(&(_, last)) = points.last() {
                                *current = Some(last);
                            }
                            track_beat += seg.dur.unwrap_or(0.0);
                            continue;
                        }
                        let seg = parse_automation_token(&token)
                            .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                        warnings.extend(idle_shape(&token).map(&err));
                        places.lane(&seg);
                        match seg {
                            AutoToken::Hold(dur) => track_beat += dur,
                            AutoToken::Set(value) => {
                                if !(20.0..=MAX_SONG_BPM).contains(&value) {
                                    return Err(err(format!("bpm must be 20-{MAX_SONG_BPM}")));
                                }
                                tempo_lane.push((track_beat, AutoToken::Set(value)));
                                *current = Some(value);
                            }
                            AutoToken::Ramp { to, dur, shape } => {
                                if current.is_none() {
                                    return Err(
                                        err("first bpm token must be a plain value".into()),
                                    );
                                }
                                if !(20.0..=MAX_SONG_BPM).contains(&to) {
                                    return Err(err(format!("bpm must be 20-{MAX_SONG_BPM}")));
                                }
                                tempo_lane.push((track_beat, AutoToken::Ramp { to, dur, shape }));
                                *current = Some(to);
                                track_beat += dur;
                            }
                        }
                    }
                    places.end(track_beat);
                }
                TrackMode::Phase { track, current } => {
                    let track = *track;
                    for (token, played) in lane_tokens(&written, &mut phrases).map_err(err)? {
                        let err = |msg: String| err(written_on(played.line, msg));
                        places.step(&token, &played, By::Lane, 0, track_beat);
                        if token == "|" {
                            continue;
                        }
                        if let Some(beat) = seek_target(&token) {
                            track_beat = resolve_seek(beat, &sections, &bars).map_err(err)?;
                            continue;
                        }
                        if let Some(k) = gen_index(&token) {
                            // The phase from an expression: a jump to its
                            // first value, then straight lines between the
                            // control steps, each held to the ramp rule
                            let expr = gens.get(k).ok_or_else(|| err("bad expression".into()))?;
                            let seg = GenSegment::parse(&token, track_beat)
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            let points = seg
                                .run_untimed(
                                    expr,
                                    *current,
                                    "a phase lane moves notes before the song's clock is laid out",
                                )
                                .map_err(|m| err(format!("{}: {}", expr, m)))?;
                            let lane = phase_lanes.entry(track).or_default();
                            for (i, &(beat, v)) in points.iter().enumerate() {
                                if i == 0 {
                                    lane.push((beat, AutoToken::Set(v)));
                                    continue;
                                }
                                let (from_beat, from) = points[i - 1];
                                let dur = beat - from_beat;
                                check_phase_ramp(from, v, dur, Shape::Lin).map_err(|m| {
                                    err(format!("{}: at beat {:.3}: {}", expr, from_beat, m))
                                })?;
                                lane.push((from_beat, AutoToken::Ramp { to: v, dur, shape: Shape::Lin }));
                            }
                            if let Some(&(_, last)) = points.last() {
                                *current = Some(last);
                            }
                            track_beat += seg.dur.unwrap_or(0.0);
                            continue;
                        }
                        let seg = parse_automation_token(&token)
                            .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                        warnings.extend(idle_shape(&token).map(&err));
                        places.lane(&seg);
                        let lane = phase_lanes.entry(track).or_default();
                        match seg {
                            AutoToken::Hold(dur) => track_beat += dur,
                            AutoToken::Set(value) => {
                                lane.push((track_beat, AutoToken::Set(value)));
                                *current = Some(value);
                            }
                            AutoToken::Ramp { to, dur, shape } => {
                                let from = current.ok_or_else(|| {
                                    err("first phase token must be a plain value".into())
                                })?;
                                check_phase_ramp(from, to, dur, shape)
                                    .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                                lane.push((track_beat, AutoToken::Ramp { to, dur, shape }));
                                *current = Some(to);
                                track_beat += dur;
                            }
                        }
                    }
                    places.end(track_beat);
                }
            },
        }
    }
    for (line, name) in phrases.unplayed() {
        warnings.push(format!("line {line}: phrase {name} is never played"));
    }

    // Guitar tracks' hands join the song (cancelled damps dropped)
    for (channel, track, g) in guitars {
        let a = events.len();
        for (beat, order, ev) in g.finish() {
            events.push((beat, order, EventKind::Guitar { channel, ev, ahead: 0.0, at: 0.0 }));
        }
        note_spans.push((a, events.len(), track));
    }

    // Violin tracks' events join the song (cancelled lifts dropped)
    for (channel, track, v) in violins {
        let a = events.len();
        for (beat, order, ev) in v.finish() {
            events.push((beat, order, EventKind::Violin { channel, ev, ahead: 0.0, at: 0.0 }));
        }
        note_spans.push((a, events.len(), track));
    }

    // Phase lanes: each laned track's events (note-ons, note-offs, lyric
    // onsets, bends and the off beat a bend glides to) move from beat b
    // to b + phase(b). Automation stays on the song clock.
    for (&track, lane) in &mut phase_lanes {
        lane.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for &(a, b, t) in &note_spans {
            if t != track {
                continue;
            }
            let moved = |beat: f64| (beat + phase_at(lane, beat)).max(0.0);
            // A note whose end would land before its start (the lane jumps
            // back inside it, or pulls it ahead of beat 0) keeps the length
            // it was written with, or it would ring on
            let end = |off: f64, (written, plays): (f64, f64)| {
                if moved(off) > plays { moved(off) } else { plays + off - written }
            };
            let mut note = (0.0, 0.0);
            for e in &mut events[a..b] {
                let start = (e.0, moved(e.0));
                e.0 = start.1;
                match &mut e.2 {
                    EventKind::NoteOn { .. } | EventKind::SliceOn { .. } => note = start,
                    EventKind::NoteOff { .. } => e.0 = end(start.0, note),
                    EventKind::Bend { seconds: off, .. } | EventKind::Length { seconds: off, .. } => {
                        *off = end(*off, start)
                    }
                    EventKind::Guitar { ev, .. } => {
                        if let Some(off) = ev.span_mut() {
                            *off = end(*off, start);
                        }
                    }
                    EventKind::Violin { ev, .. } => {
                        if let Some(off) = ev.span_mut() {
                            *off = end(*off, start);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // `base` is the value outside a knob's sections: where one of them
    // plays (the one that started last), it is that one's value just then
    for i in bases {
        let (beat, _, EventKind::Param { param, channel, .. }) = events[i] else {
            continue;
        };
        let section = during
            .iter()
            .filter(|d| (d.0, d.1) == (param, channel) && (d.2..d.3).contains(&beat))
            .max_by(|x, y| x.2.total_cmp(&y.2));
        let playing = section
            .and_then(|d| events[d.4.clone()].iter().rev().find(|e| e.0 <= beat))
            .map(|e| e.2.clone());
        if let Some(value) = playing {
            events[i].2 = value;
        }
    }

    // (one that goes round waits for its first note)
    if events.is_empty() && vocal_specs.is_empty() && round.is_none() {
        return Err("song contains no events".into());
    }
    share_panel_macros(&mut events, &mut macros, &bare)?;
    share_panel_lanes(&mut events, &bare);

    // wav_at: the vox recording (and its pitch curve) starts playing at
    // the first vox note-on — an implicit anchor that once let a removed
    // chord silently shift the whole vocal 4.8 s against every other
    // clock. When declared, the anchor is enforced.
    if let Some(at) = vox_wav_at {
        if vox_wav.is_none() && vox_pitch.is_none() {
            return Err("wav_at= needs a wav= or pitch= vox track".into());
        }
        let first = events
            .iter()
            .filter(|(_, _, k)| {
                matches!(k, EventKind::NoteOn { channel, .. }
                    if *channel == crate::vox::VOX_CHANNEL)
            })
            .map(|(b, _, _)| *b)
            .fold(f64::INFINITY, f64::min);
        if !first.is_finite() {
            return Err(format!(
                "wav_at={}: the song has no vox notes to start the wav",
                at
            ));
        }
        if (first - at).abs() > 1e-6 {
            return Err(format!(
                "wav_at={}: the vox wav starts at the FIRST vox note-on, which is at beat {} — \
                 move the note or the anchor so the modulator clock stays explicit",
                at, first
            ));
        }
    }

    events.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    end_notes_at_restrike(&mut events);

    let max_beat = events.iter().map(|e| e.0).fold(0.0f64, f64::max);
    // The tempo map holds one step per 1/32 beat to the last event, so a
    // stray seek like `>1e9` would size it past memory
    if max_beat > MAX_SONG_BEATS {
        return Err(format!(
            "the song runs to beat {max_beat}, past the {MAX_SONG_BEATS}-beat limit"
        ));
    }

    // Cross-track routes: `fm_from=NAME` (and the others) listen to track
    // NAME, defined anywhere in the song; a track may name itself
    for (line_no, channel, dest, spec) in xmod_from {
        let e = |m: String| format!("line {}: {}={}: {}", line_no + 1, dest.option(), spec, m);
        let src = track_channels
            .iter()
            .find(|(t, _)| *t == spec)
            .map(|(_, c)| *c)
            .ok_or_else(|| e("no track by that name".into()))?;
        if dest.needs_pitch_or_filter() && crate::drums::kit_for_channel(channel).is_some() {
            return Err(e(
                "a kit track has no oscillator or filter to modulate; ringmod_from= and \
                 feed_from= work on any track"
                    .into(),
            ));
        }
        if dest.needs_pitch_or_filter()
            && crate::physical::instrument_for_channel(channel).is_some()
        {
            return Err(e(
                "an instrument track (string, modal=) has no oscillator or filter to \
                 modulate; excite= drives its body, ringmod_from= and feed_from= its strip"
                    .into(),
            ));
        }
        if mix.routes.iter().any(|r| r.dst == channel && r.dest == dest) {
            return Err(e(format!(
                "this track's channel already takes a {} route (kit=<track> shares one board)",
                dest.option()
            )));
        }
        mix.routes.push(crate::xmod::Route {
            dest,
            src,
            dst: channel,
        });
    }
    // Every routing knob needs its route: `fm=2` with no `fm_from=` has
    // nothing to listen to
    for (_, _, kind) in &events {
        if let EventKind::Param { param, channel, .. } = kind {
            if let Some(dest) = crate::xmod::Dest::of_param(*param) {
                if !mix.routes.iter().any(|r| r.dst == *channel && r.dest == dest) {
                    let track = track_channels
                        .iter()
                        .find(|(_, c)| c == channel)
                        .map_or("?", |(t, _)| t.as_str());
                    return Err(format!(
                        "track '{}' sets {} but names no source: add {}=TRACK to its track line",
                        track,
                        param.name(),
                        dest.option()
                    ));
                }
            }
        }
    }

    // `bus NAME tracks=a,b`: each member's strip mixes into the bus. A
    // member is a track (not a bus, not the mix), on one bus at most;
    // tracks sharing a channel (kit=<track>) go together
    for (line_no, bus, names) in bus_from {
        let e = |m: String| format!("line {}: bus tracks=: {}", line_no + 1, m);
        let mut chans: Vec<u16> = Vec::new();
        for n in &names {
            let ch = track_channels
                .iter()
                .find(|(t, _)| t == n)
                .map(|(_, c)| *c)
                .ok_or_else(|| e(format!("no track named '{}'", n)))?;
            if crate::voice_manager::bus_for_channel(ch).is_some()
                || ch == crate::voice_manager::MIX_CHANNEL
            {
                return Err(e(format!(
                    "'{}' is a bus; a bus takes tracks (list the other bus's tracks here)",
                    n
                )));
            }
            if let Some((other, _)) = mix.buses.iter().find(|(_, m)| m.contains(&ch)) {
                let other = track_channels
                    .iter()
                    .find(|(_, c)| c == other)
                    .map_or("?", |(t, _)| t.as_str());
                return Err(e(format!("'{}' is already on bus {}", n, other)));
            }
            if !chans.contains(&ch) {
                chans.push(ch);
            }
        }
        mix.buses.push((bus, chans));
    }

    // `duck_from=NAME` keys a strip off every note of track NAME;
    // `duck_from=NAME.X` off one drum voice (BD SD RS CP CH OH LT MT HT CR RD RB PH) or one
    // note of it; `duck_from=A,B@0.6` off several, B at 0.6 of `duck=`
    for (line_no, channel, spec) in &duck_from {
        // a strip's later duck_from= stands in for its earlier one
        mix.duck_keys.retain(|(c, _)| c != channel);
        for name in spec.split(',') {
            let e = |m: String| format!("line {}: duck_from={}: {}", line_no + 1, spec, m);
            let key = parse_duck_key(name, *channel, &track_channels, &kits).map_err(e)?;
            let same = |(c, k): &(u16, crate::voice_manager::DuckKey)| {
                c == channel && (k.channel, k.filter, k.band) == (key.channel, key.filter, key.band)
            };
            if mix.duck_keys.iter().any(same) {
                return Err(e(format!("'{name}' is there twice")));
            }
            mix.duck_keys.push((*channel, key));
        }
    }

    // A listed, onset or level key, or one with its share of the depth or a
    // band, dips nothing with no depth anywhere
    let keyed = mix.duck_lists.iter().copied().chain(
        mix.duck_keys
            .iter()
            .filter(|(_, k)| {
                use crate::voice_manager::KeyFilter;
                matches!(k.filter, KeyFilter::Onset | KeyFilter::Level)
                    || k.depth < 1.0
                    || k.band.is_some()
            })
            .map(|(c, _)| *c),
    );
    let mut keyed: Vec<u16> = keyed.collect();
    keyed.dedup();
    for channel in keyed {
        let deep = events.iter().any(|(_, _, k)| {
            matches!(k, EventKind::Param { param: Param::DuckAmount, value, channel: c }
                if *c == channel && *value > 0.0)
        });
        if !deep {
            let track = track_channels
                .iter()
                .find(|(_, c)| *c == channel)
                .map_or("?", |(t, _)| t.as_str());
            warnings.push(format!(
                "'{}' keys its duck but never sets duck= (its depth), so it dips nothing",
                track
            ));
        }
    }

    // `duck_level=` is how loud a `.level` key has to be, and nothing else
    let mut unread: Vec<u16> = Vec::new();
    for (_, _, kind) in &events {
        if let EventKind::Param { param: Param::DuckLevel, channel, .. } = kind {
            let read = mix.duck_keys.iter().any(|(c, k)| {
                c == channel && k.filter == crate::voice_manager::KeyFilter::Level
            });
            if !read && !unread.contains(channel) {
                unread.push(*channel);
                let track = track_channels
                    .iter()
                    .find(|(_, c)| c == channel)
                    .map_or("?", |(t, _)| t.as_str());
                warnings.push(format!(
                    "'{track}' sets duck_level= but no duck_from=TRACK.level reads it"
                ));
            }
        }
    }

    // `excite=NAME`: the instrument hears track NAME's raw output
    for (line_no, idx, name) in excite_from {
        let source = track_channels
            .iter()
            .find(|(t, _)| *t == name)
            .map(|(_, c)| *c)
            .ok_or_else(|| {
                format!("line {}: excite={}: no track named '{}'", line_no + 1, name, name)
            })?;
        if crate::physical::instrument_for_channel(source) == Some(idx) {
            return Err(format!(
                "line {}: excite={}: an instrument cannot excite itself",
                line_no + 1,
                name
            ));
        }
        instruments[idx].excite = Some(source);
        let channel = crate::physical::INSTRUMENT_CHANNEL_BASE + idx as u16;
        if source == crate::voice_manager::MIX_CHANNEL
            || mix.buses.iter().any(|(bus, on)| *bus == source && on.contains(&channel))
        {
            warnings.push(format!(
                "line {}: excite={}: this instrument plays through {} itself, and an instrument \
                 cannot excite itself, so it hears nothing",
                line_no + 1,
                name,
                name
            ));
        }
        if !events
            .iter()
            .any(|(_, _, k)| matches!(k, EventKind::NoteOn { channel: c, .. } if *c == channel))
        {
            let track = track_channels
                .iter()
                .find(|(_, c)| *c == channel)
                .map_or("?", |(t, _)| t.as_str());
            warnings.push(format!(
                "line {}: excite={}: track '{}' plays no notes, so its body never opens to \
                 the input (its notes tune it and hold it open)",
                line_no + 1,
                name,
                track
            ));
        }
    }

    // Bodies that excite each other in a circle, straight or over each
    // other's buses, ring each other up
    let hears = |i: usize| -> Vec<usize> {
        let body = |c: &u16| crate::physical::instrument_for_channel(*c);
        let Some(source) = instruments[i].excite else {
            return Vec::new();
        };
        match mix.buses.iter().find(|(bus, _)| *bus == source) {
            // (it doesn't hear the bus it is on)
            Some((_, on)) if on.iter().any(|c| body(c) == Some(i)) => Vec::new(),
            Some((_, on)) => on.iter().filter_map(body).collect(),
            None => body(&source).into_iter().collect(),
        }
    };
    // every body that rings body `i`, over however many others
    let rings = |i: usize| -> Vec<usize> {
        let mut all = hears(i);
        let mut k = 0;
        while k < all.len() {
            for j in hears(all[k]) {
                if !all.contains(&j) {
                    all.push(j);
                }
            }
            k += 1;
        }
        all
    };
    for i in 0..instruments.len() {
        let mut circle = rings(i);
        circle.retain(|&j| rings(j).contains(&i));
        // (once a circle: its first body speaks for all)
        if circle.iter().min() == Some(&i) {
            let names: Vec<String> = track_channels
                .iter()
                .filter(|(_, c)| {
                    crate::physical::instrument_for_channel(*c).map_or(false, |j| circle.contains(&j))
                })
                .map(|(t, _)| format!("'{t}'"))
                .collect();
            warnings.push(format!(
                "{} excite each other in a circle, which can howl far louder than any of them \
                 alone: turn excite_gain= down",
                names.join(" and ")
            ));
        }
    }

    // `spec_from=NAME`: this strip's spectral morph moves toward track
    // NAME's sound (heard before NAME's own strip, so `gain=0` mutes it in
    // the mix and keeps it feeding the morph)
    for (line_no, channel, name) in spec_from {
        let e = |m: String| format!("line {}: spec_from={}: {}", line_no + 1, name, m);
        let source = track_channels
            .iter()
            .find(|(t, _)| *t == name)
            .map(|(_, c)| *c)
            .ok_or_else(|| e(format!("no track named '{}'", name)))?;
        if source == channel {
            return Err(e("a track cannot morph toward itself".into()));
        }
        mix.spec_sources.retain(|(c, _)| *c != channel);
        mix.spec_sources.push((channel, source));
    }

    // A body lane needs a body to turn: `body=` on its track, or the
    // `body` line for an unscoped one
    for (_, _, k) in &events {
        if let EventKind::Param { param, channel, .. } = k {
            if param.is_body() && !mix.bodies.iter().any(|(c, _, _)| c == channel) {
                let pname = param.name();
                return Err(if *channel == 0 {
                    format!("{pname} without a track needs a `body` line for the mix bus (e.g. body cathedral)")
                } else {
                    let track = track_channels
                        .iter()
                        .find(|(_, c)| c == channel)
                        .map_or("?", |(t, _)| t.as_str());
                    format!("{pname} on track '{track}', which has no body= (e.g. body=glass)")
                });
            }
        }
    }

    // A pitch set needs an engine to draw from: a gran knob or lane on its
    // track (or unscoped, for the bus engine), or a track sending to the
    // `grains` send
    for (channel, _) in &mix.gran_pitches {
        let send = *channel == crate::granular::GRAN_SEND_CHANNEL;
        let armed = events.iter().any(|(_, _, k)| match k {
            EventKind::Param { param, .. } if send => *param == Param::GranSend,
            EventKind::Param { param, channel: c, .. } => param.is_granular() && c == channel,
            _ => false,
        });
        if !armed {
            return Err(if *channel == 0 {
                "a `gran_pitches` line needs the bus engine: an unscoped gran lane (e.g. automate gran)".into()
            } else if send {
                "the `grains` line's gran_pitches= needs a track with gran_send= to feed it".into()
            } else {
                let track = track_channels
                    .iter()
                    .find(|(_, c)| c == channel)
                    .map_or("?", |(t, _)| t.as_str());
                format!("gran_pitches= on track '{track}', which has no granular engine (e.g. gran=0.5)")
            });
        }
    }

    // (a tempo lane may be written in any order, like every other lane)
    tempo_lane.sort_by(|a, b| a.0.total_cmp(&b.0));

    // The engine keeps the song's tempo, for whatever counts in beats: its
    // own tracks, or a patch on the keys while it plays
    events = with_tempo(events, &bpm_grid(bpm, &tempo_lane, max_beat), max_beat);

    if gen.time_of.is_none() {
        gen.scouted = Some((bpm, tempo_lane.clone(), max_beat));
    }
    let time_of = tempo_map(bpm, &tempo_lane, max_beat);
    // vocal takes: their anchors in seconds, the beat clock around them,
    // and the `tune` lines that edit them
    let mut vocals = Vec::new();
    for (line_no, track, slot, channel, at_beat, path, mut request) in vocal_specs {
        let take = &samplers[slot].data;
        let secs = take.frames() as f64 / take.rate.max(1) as f64;
        let last = max_beat.max(at_beat) + secs * 8.0 + 16.0;
        let beat_secs: Vec<f64> = (0..=(last * 16.0).ceil() as usize).map(|k| time_of(k as f64 / 16.0)).collect();
        for (line_no, _, edit) in tune_lines.iter().filter(|l| l.1 == track) {
            request.read_line(edit).map_err(|e| format!("line {}: {}", line_no + 1, e))?;
        }
        let _ = line_no;
        vocals.push(crate::tune::Vocal {
            track,
            path,
            slot,
            channel,
            at_beat,
            at_s: time_of(at_beat),
            request,
            beat_secs,
            result: None,
            bounced: false,
            in_grains: false,
        });
    }
    for (line_no, track, _) in &tune_lines {
        if !vocals.iter().any(|v| &v.track == track) {
            return Err(format!(
                "line {}: tune {}: no `track {} vocal=take.wav` (or chords=) line",
                line_no + 1,
                track,
                track
            ));
        }
    }
    // `bounce` lines: their spans in seconds, the channels they hear, and
    // the reels waiting on them
    let mut bounces = Vec::new();
    for (k, (line_no, name, a, b, names)) in bounce_lines.into_iter().enumerate() {
        let tracks = match names {
            None => None,
            Some(names) => {
                let mut chans = Vec::new();
                for n in &names {
                    let ch = track_channels
                        .iter()
                        .find(|(t, _)| t == n)
                        .map(|(_, c)| *c)
                        .ok_or_else(|| {
                            format!("line {}: bounce {}: no track named '{}'", line_no + 1, name, n)
                        })?;
                    if ch == crate::voice_manager::MIX_CHANNEL {
                        return Err(format!(
                            "line {}: bounce {}: the mix is every track; leave tracks= out",
                            line_no + 1,
                            name
                        ));
                    }
                    if !chans.contains(&ch) {
                        chans.push(ch);
                    }
                }
                Some(chans)
            }
        };
        bounces.push(Bounce {
            name,
            from_beat: a,
            to_beat: b,
            from_s: time_of(a),
            to_s: time_of(b),
            tracks,
            reels: bounce_reels
                .iter()
                .filter(|r| r.0 == k)
                .map(|r| (r.1, r.2, r.3, r.4))
                .collect(),
        });
    }
    let mut events: Vec<SongEvent> = events
        .into_iter()
        .map(|(beats, _, mut kind)| {
            // A bend's off beat becomes its length in seconds, a note's too
            if let EventKind::Bend { seconds, .. } | EventKind::Length { seconds, .. } = &mut kind {
                *seconds = (time_of(*seconds) - time_of(beats)).max(0.0);
            }
            if let EventKind::VoxLead { at, .. } = &mut kind {
                *at = time_of(*at);
            }
            let mut time = time_of(beats);
            if let EventKind::Guitar { ev, ahead, at, .. } = &mut kind {
                if let Some(end) = ev.span_mut() {
                    *end = (time_of(*end) - time_of(beats)).max(0.0);
                }
                // sent ahead of its beat (from the song's start at the
                // earliest), so a pluck can be pushed and let go on it
                let sent = (time - crate::guitar::LEAD_S).max(0.0);
                *ahead = time - sent;
                *at = time;
                time = sent;
            }
            if let EventKind::Violin { channel, ev, ahead, at } = &mut kind {
                if let Some(end) = ev.span_mut() {
                    *end = (time_of(*end) - time_of(beats)).max(0.0);
                }
                let lead = crate::physical::instrument_for_channel(*channel).and_then(|i| instruments.get(i)).map_or(
                    crate::strings::violin::LEAD_S,
                    |s| match &s.kind {
                        crate::physical::InstrumentKind::Section(spec) => spec.lead_s(),
                        _ => crate::strings::violin::LEAD_S,
                    },
                );
                let sent = (time - lead).max(0.0);
                *ahead = time - sent;
                *at = time;
                time = sent;
            }
            SongEvent { time, kind }
        })
        .collect();
    // (stable: events sent at one time keep their order)
    events.sort_by(|a, b| a.time.total_cmp(&b.time));
    time_the_words(&mut events);
    for (channel, wiring) in macros {
        // (a patch played on the keys may turn what in a song is everybody's)
        let turned = |m: Param, start: f32| {
            let on_it = |e: &SongEvent| matches!(e.kind, EventKind::Param { param, value, channel: c } if (param, c) == (m, channel) && value != start);
            events.iter().any(on_it)
        };
        for (m, name, start) in wiring.macros().filter(|_| channel != 0) {
            let shared: Vec<&str> = wiring.moves(m).map(|w| w.param).filter(|p| !p.reaches_track(channel)).map(Param::name).collect();
            if !shared.is_empty() && turned(m, start) {
                let track = track_channels.iter().find(|t| t.1 == channel).map_or("", |t| &t.0);
                warnings.push(format!(
                    "{track}.{0} doesn't move {1}, which every track shares; a macro without a track's name can: `macro all_{0} {2}=...`",
                    name.as_str(),
                    shared.join(" and "),
                    shared[0]
                ));
            }
        }
        match channels.get_mut((channel as usize).wrapping_sub(1)) {
            Some(p) => (p.wiring, p.macros) = (wiring, wiring.starts()),
            None => mix.macros.push((channel, wiring)),
        }
    }
    mix.aside = voices_aside(&vocals, &mix, &events);
    let round = round.map(|beats| Round { beats, secs: time_of(beats) });
    let time_of = Some(match round {
        Some(round) => round.clock(time_of),
        None => Arc::new(time_of) as _,
    });
    Ok(Song {
        events,
        tail_seconds,
        channels,
        vox_wav,
        vox_pitch,
        samplers,
        tracks: track_channels,
        mix,
        instruments,
        warnings,
        bounces,
        vocals,
        recording_chain,
        clock: SongClock { sections, bars, round, time_of },
        lead: Vec::new(),
        lead_s: 0.0,
        runs_on: false,
    })
}

/// The strips of the recorded voices that stand outside the room: each
/// `vocal=` track, or the bus it is on when only such tracks are. Nobody asked
/// for that room, and it costs a sung line about one word in eight. A song that
/// names `reverb_wet` has asked, and so has a voice with a `reverb_send`; one
/// placed around the head needs the room to stand in. (A `chords=` track is no
/// voice: it has no words to lose.)
fn voices_aside(vocals: &[crate::tune::Vocal], mix: &SongMix, events: &[SongEvent]) -> Vec<u16> {
    let set = |on: u16, which: &dyn Fn(Param) -> bool| {
        events.iter().any(|e| matches!(e.kind, EventKind::Param { param, channel, .. } if channel == on && which(param)))
    };
    let named = |param: Param, on: u16| {
        [0, on].iter().any(|&c| set(c, &|p| p == param) || mix.macros.iter().any(|(m, wiring)| *m == c && wiring.has(param)))
    };
    let mut strips = Vec::new();
    if named(Param::ReverbWet, 0) {
        return strips;
    }
    let voices = || vocals.iter().filter(|v| !v.request.chords);
    for voice in voices() {
        let alone = (voice.channel, vec![voice.channel]);
        let (strip, on_it) = mix.buses.iter().find(|bus| bus.1.contains(&voice.channel)).unwrap_or(&alone);
        let sings = |c: &u16| voices().any(|v| v.channel == *c);
        let own_way = |&c: &u16| named(Param::ReverbSend, c) || set(c, &Param::is_binaural);
        if on_it.iter().all(sings) && !on_it.iter().chain([strip]).any(own_way) && !strips.contains(strip) {
            strips.push(*strip);
        }
    }
    strips
}

/// The warning for a value outside what `param` takes, if it is.
fn clamp_warning(param: Param, value: f32) -> Option<String> {
    clamp_warning_as(param.name(), param, value)
}

/// The same, naming the value as the song wrote it (`res=` on a sampler
/// track is the smp_res parameter).
fn clamp_warning_as(label: &str, param: Param, value: f32) -> Option<String> {
    let (lo, hi) = param.accepts();
    range_warning(label, value, lo, hi)
}

/// A strip knob without a track turns the panel's strip, and no track of a
/// song plays through that one.
fn idle_strip_knob(what: &str, channel: u16, name: &str) -> Option<String> {
    (channel == 0 && Param::from_name(name).is_some_and(Param::is_strip)).then(|| {
        format!("{what} {name}: every track has its own {name}, so without a track this reaches none of them: {what} TRACK.{name}")
    })
}

/// The `synth` block the track on `channel` plays, if it plays one.
fn synth_of(channel: u16, instruments: &[crate::physical::InstrumentSpec]) -> Option<&crate::synth::Synth> {
    match &instruments.get(crate::physical::instrument_for_channel(channel)?)?.kind {
        crate::physical::InstrumentKind::Synth(s) => Some(s),
        _ => None,
    }
}

/// What a lane's name means on `channel`: a synth's own knob, or one of the
/// table's.
fn lane_param(channel: u16, name: &str, instruments: &[crate::physical::InstrumentSpec]) -> Result<Param, String> {
    let synth = synth_of(channel, instruments);
    if let Some(i) = synth.and_then(|s| s.knob(name)) {
        return Ok(Param::Knob(i));
    }
    let param = Param::from_name(name).ok_or_else(|| match synth {
        Some(s) => format!("unknown parameter '{name}': {}", s.knob_names()),
        None => format!("unknown parameter '{name}'"),
    })?;
    // (the panel's voice knobs turn nothing on a synth track but its gate and the shape of its glides)
    let panel = param.macro_slot().is_none() && param.apply_to_params(&mut ParamValues::default(), param.range().0);
    match synth {
        Some(s) if panel && !matches!(param, Param::Attack | Param::Release | Param::BendCurve) => {
            Err(format!("'{name}' is a knob of the panel's synth, which this track doesn't play: {}", s.knob_names()))
        }
        _ => Ok(param),
    }
}

/// The channel and parameter a lane's name points at: `cutoff` turns the
/// panel (channel 0), `lead.cutoff` track `lead`'s own, and
/// `grains.gran_density` the granular send. `what` is the line's first word.
fn lane_target<'a>(
    what: &str,
    name: &'a str,
    track_channels: &[(String, u16)],
    instruments: &[crate::physical::InstrumentSpec],
    macros: &[(u16, Wiring)],
) -> Result<(u16, &'a str), String> {
    let (channel, pname) = match name.split_once('.') {
        // ...and `grains.gran_density` the granular send
        Some(("grains", pname)) => {
            if !Param::from_name(pname).map_or(false, |p| p.is_granular()) {
                return Err(format!(
                    "{what} '{name}': the granular send takes the granular \
                     knobs (gran, gran_size, gran_density, ...), not {pname}"
                ));
            }
            (crate::granular::GRAN_SEND_CHANNEL, pname)
        }
        Some((track, pname)) => {
            let ch = track_channels
                .iter()
                .find(|(t, _)| t == track)
                .map(|(_, c)| *c)
                .ok_or_else(|| {
                    format!(
                        "{what} '{}': no track named '{}' defined above",
                        name, track
                    )
                })?;
            if let Some(param) = Param::from_name(pname) {
                // (a synth block's own names come first)
                if synth_of(ch, instruments).is_some_and(|s| s.knob(pname).is_some()) {
                    return Ok((ch, pname));
                }
                if let Some(i) = crate::physical::instrument_for_channel(ch) {
                    let takes = instruments.get(i).map_or(true, |s| s.kind.takes(param));
                    if crate::physical::is_instrument_param(param) && !takes {
                        return Err(format!(
                            "{what} '{}': {} belongs to a {} track",
                            name,
                            pname,
                            crate::physical::param_owner(param)
                        ));
                    }
                }
                let bus = crate::voice_manager::bus_for_channel(ch).is_some()
                    || ch == crate::voice_manager::MIX_CHANNEL;
                if bus && !param.reaches_track(ch) {
                    return Err(format!(
                        "{what} '{}': {} {}",
                        name,
                        track,
                        if ch == crate::voice_manager::MIX_CHANNEL {
                            "is the whole mix: it takes gain, the EQ, the duck, the shape \
                             and the glitch lanes (other mix knobs are unscoped)"
                        } else {
                            "is a bus: it takes its strip's controls and the \
                             glitch lanes, not an instrument's knobs"
                        }
                    ));
                }
                if !param.reaches_track(ch) {
                    return Err(format!(
                        "{what} '{}': {} is shared by every track, so a \
                         track cannot own it; automate it unscoped \
                         (`automate {}`){}",
                        name,
                        pname,
                        pname,
                        match param {
                            Param::ReverbWet => ", or this track's reverb_send",
                            Param::SpringWet => ", or this track's spring_send",
                            Param::EchoWet => ", or this track's echo_send",
                            _ => "",
                        }
                    ));
                }
            }
            (ch, pname)
        }
        None => (0u16, name),
    };
    // a macro goes by the name its patch gives it
    let of_channel = macros.iter().find(|(c, _)| *c == channel);
    if let Some(param) = of_channel.and_then(|(_, wiring)| wiring.find(pname)) {
        return Ok((channel, param.name()));
    }
    if channel == 0 {
        if let Some(dest) = Param::from_name(pname).and_then(crate::xmod::Dest::of_param) {
            return Err(format!(
                "{what} '{}': a cross-track route lives on the track it drives; \
                 automate it there (`automate lead.{}`, with {}= on that track's line)",
                name,
                pname,
                dest.option()
            ));
        }
        if Param::from_name(pname).map_or(false, |p| p.is_binaural()) {
            return Err(format!(
                "{what} '{pname}': a placement belongs to one track \
                 (`automate <track>.{pname}`)"
            ));
        }
    }
    Ok((channel, pname))
}

/// The warning for a value the song wrote outside `lo..=hi`, if it is.
fn range_warning(label: &str, value: f32, lo: f32, hi: f32) -> Option<String> {
    (value < lo || value > hi)
        .then(|| format!("{} {} clamped to {}", label, value, value.clamp(lo, hi)))
}

/// A parameter event, its value clamped to what the engine takes (and
/// so to what any warning said it would be).
fn param_event(param: Param, value: f32, channel: u16) -> EventKind {
    let (lo, hi) = param.accepts();
    EventKind::Param {
        param,
        value: value.clamp(lo, hi),
        channel,
    }
}

/// A voice knob's lane with no track name (`automate cutoff`) turns the
/// panel, and no track plays on the panel's channel. The `bare` tracks,
/// whose sound such lanes describe, play it too, each on its own channel,
/// unless the track has a lane of its own for that knob.
fn share_panel_lanes(events: &mut Vec<RawEvent>, bare: &[u16]) {
    let mut own: Vec<(u16, Param)> = Vec::new();
    for (_, _, kind) in events.iter() {
        if let &EventKind::Param { param, channel, .. } = kind {
            if bare.contains(&channel) && !own.contains(&(channel, param)) {
                own.push((channel, param));
            }
        }
    }
    let mut shared: Vec<RawEvent> = Vec::new();
    for (beat, rank, kind) in events.iter() {
        if let &EventKind::Param { param, value, channel: 0 } = kind {
            if param.is_voice() && param.macro_slot().is_none() {
                let takes = bare.iter().filter(|&&c| !own.contains(&(c, param)));
                shared.extend(takes.map(|&c| (*beat, *rank, param_event(param, value, c))));
            }
        }
    }
    // First, so that a track's own `osc2_wave` still comes after a
    // `waveform` for everybody, which sets all three oscillators
    events.splice(0..0, shared);
}

/// And so with a macro that has no track name: each of the `bare` tracks gets
/// it, with the voice's knobs that it moves and the track has no lane for.
fn share_panel_macros(events: &mut Vec<RawEvent>, macros: &mut Vec<(u16, Wiring)>, bare: &[u16]) -> Result<(), String> {
    let Some(panel) = macros.iter().find(|m| m.0 == 0).map(|m| m.1) else {
        return Ok(());
    };
    let mut shared: Vec<RawEvent> = Vec::new();
    for &c in bare {
        let on = |e: &RawEvent, on: (Param, u16)| matches!(e.2, EventKind::Param { param, channel, .. } if (param, channel) == on);
        let at = macros.iter().position(|m| m.0 == c);
        let mut wiring = at.map_or(Wiring::default(), |at| macros[at].1);
        for (param, name, _) in panel.macros() {
            let takes = |p: Param| p.is_voice() && !events.iter().any(|e| on(e, (p, c)));
            let own = wiring.adopt(&panel, param, takes);
            let own = own.map_err(|e| format!("macro {}, which plays every track without a patch: {e}", name.as_str()))?;
            let Some(own) = own else { continue };
            for (beat, rank, kind) in events.iter().filter(|&e| on(e, (param, 0))) {
                if let &EventKind::Param { value, .. } = kind {
                    shared.push((*beat, *rank, param_event(own, value, c)));
                }
            }
        }
        match at {
            Some(at) => macros[at].1 = wiring,
            None if !wiring.is_empty() => macros.push((c, wiring)),
            None => {}
        }
    }
    events.splice(0..0, shared);
    Ok(())
}

/// One key cannot be held twice: striking it again ends the earlier press.
/// A note whose off lands after the next strike of the same key on the
/// same channel -- a swung offbeat leaning into the next grid note, a
/// `~+` drag, a long note under a repeated one -- would otherwise release
/// the NEW note (the engine retriggers the held card on the re-strike, and
/// the stale off then lifts it), cutting it to a click. The earlier note's
/// off moves to the re-strike's beat, where it sorts before the on exactly
/// as a gate-1 repeat does. `events` must already be sorted.
fn end_notes_at_restrike(events: &mut Vec<(f64, u8, EventKind)>) {
    let mut held: std::collections::HashMap<(u16, u8), u32> = std::collections::HashMap::new();
    let mut i = 0;
    while i < events.len() {
        // a slice pick is a note-on of its slice's id
        let on = match events[i].2 {
            EventKind::NoteOn { note, channel, .. } => Some((note, channel)),
            EventKind::SliceOn { channel, hit } => Some((hit.note, channel)),
            _ => None,
        };
        match events[i].2 {
            _ if on.is_some() => {
                let (note, channel) = on.unwrap();
                let count = held.entry((channel, note)).or_insert(0);
                if *count > 0 {
                    let stale = events[i + 1..].iter().position(|e| {
                        matches!(e.2, EventKind::NoteOff { note: n, channel: c }
                            if n == note && c == channel)
                    });
                    if let Some(k) = stale {
                        let (_, _, off) = events.remove(i + 1 + k);
                        events.insert(i, (events[i].0, 0, off));
                        i += 1;
                    }
                } else {
                    *count = 1;
                }
            }
            EventKind::NoteOff { note, channel } => {
                if let Some(count) = held.get_mut(&(channel, note)) {
                    *count = count.saturating_sub(1);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// A phase lane's offset (beats) at beat `b`: the lane's breakpoints
/// evaluated exactly (no automation grid: phasing is all small, precise
/// differences), 0 before the first breakpoint and the last value held
/// past the end.
fn phase_at(lane: &[(f64, AutoToken)], b: f64) -> f64 {
    let mut v = 0.0f64;
    for &(at, ref tok) in lane {
        if b < at {
            break;
        }
        match *tok {
            AutoToken::Set(x) => v = x as f64,
            AutoToken::Ramp { to, dur, shape } => {
                if b < at + dur {
                    let t = ((b - at) / dur) as f32;
                    return shape.interpolate(v as f32, to, t) as f64;
                }
                v = to as f64;
            }
            AutoToken::Hold(_) => {}
        }
    }
    v
}

/// A phase ramp must never run a track's time backwards: if the offset
/// falls one beat per beat, the track's notes pile up on one instant;
/// faster, they play in reverse. Jumps (`@step`, plain values) are fine.
fn check_phase_ramp(from: f32, to: f32, dur: f64, shape: Shape) -> Result<(), String> {
    if matches!(shape, Shape::Step) || dur <= 0.0 {
        return Ok(());
    }
    const N: usize = 256;
    let mut prev = from as f64;
    for k in 1..=N {
        let v = shape.interpolate(from, to, k as f32 / N as f32) as f64;
        let slope = (v - prev) / (dur / N as f64);
        if slope <= -1.0 {
            return Err(format!(
                "phase falls {:.3} beats per beat here; it must stay above -1 \
                 (at -1 the track stops, below it runs backwards): stretch the ramp",
                -slope
            ));
        }
        prev = v;
    }
    Ok(())
}

/// Compile the tempo lane into beat -> seconds. The lane is sampled at
/// automation resolution and 60/bpm integrated cumulatively, so ramps
/// (ritardando, accelerando, with any shape) land sample-accurately —
/// events keep their musical positions and time stretches around them.
fn tempo_map(base_bpm: f64, lane: &[(f64, AutoToken)], max_beat: f64) -> impl Fn(f64) -> f64 {
    let res = AUTOMATION_STEPS_PER_BEAT;
    let bpm_at = bpm_grid(base_bpm, lane, max_beat);
    let n = bpm_at.len();
    let mut time = vec![0.0f64; n];
    for i in 1..n {
        let mid = 0.5 * (bpm_at[i - 1] + bpm_at[i]) as f64;
        time[i] = time[i - 1] + (60.0 / mid) / res;
    }
    move |beat: f64| {
        let x = (beat * res).max(0.0);
        let i = (x as usize).min(n - 2);
        let frac = x - i as f64;
        time[i] + (time[i + 1] - time[i]) * frac
    }
}

/// `events` with the song's clock between them: at the downbeat, and again at
/// every grid step where the tempo moves. A clock goes behind what else is
/// set on its beat and before the beat's notes. Nothing else changes places:
/// sorting instead would pull the offs `end_notes_at_restrike` puts right
/// before their re-strike to the front of the beat.
fn with_tempo(events: Vec<RawEvent>, grid: &[f32], max_beat: f64) -> Vec<RawEvent> {
    let mut last = f64::NAN;
    let mut clocks = (0..grid.len() - 1)
        .map(|i| {
            // the tempo map advances each step at the mean of its ends
            (i as f64 / AUTOMATION_STEPS_PER_BEAT, 0.5 * (grid[i] + grid[i + 1]) as f64)
        })
        .take_while(|c| c.0 <= max_beat)
        .filter(|c| std::mem::replace(&mut last, c.1) != c.1)
        .map(|(beat, bpm)| (beat, 1, EventKind::Clock { beat, bpm }))
        .peekable();
    let mut out = Vec::with_capacity(events.len() + 1);
    for e in events {
        while let Some(clock) = clocks.next_if(|c| e.0 > c.0 || (e.0 == c.0 && e.1 > c.1)) {
            out.push(clock);
        }
        out.push(e);
    }
    out.extend(clocks);
    out
}

/// The tempo lane sampled at automation resolution: bpm at every 1/32
/// beat from 0 to 8 beats past `max_beat`.
fn bpm_grid(base_bpm: f64, lane: &[(f64, AutoToken)], max_beat: f64) -> Vec<f32> {
    let res = AUTOMATION_STEPS_PER_BEAT;
    let n = ((max_beat + 8.0) * res).ceil() as usize + 2;
    let mut bpm_at = vec![base_bpm as f32; n];
    for &(beat, ref tok) in lane {
        let i0 = ((beat * res).round() as usize).min(n - 1);
        match *tok {
            AutoToken::Set(v) => {
                for x in &mut bpm_at[i0..] {
                    *x = v;
                }
            }
            AutoToken::Ramp { to, dur, shape } => {
                // (a ramp may go on past the grid: it is cut off, not squeezed)
                let i1 = (((beat + dur) * res).round() as usize).max(i0 + 1);
                let from = bpm_at[i0];
                for k in i0..i1.min(n) {
                    let t = (k - i0) as f32 / (i1 - i0) as f32;
                    bpm_at[k] = shape.interpolate(from, to, t);
                }
                for x in &mut bpm_at[i1.min(n)..] {
                    *x = to;
                }
            }
            AutoToken::Hold(_) => {}
        }
    }
    bpm_at
}

/// One tape-deck track option. Times are seconds on the source recording;
/// `root=` takes a note name, `loop=a:b` a pair of times.
fn parse_sampler_option(
    cfg: &mut crate::sampler::SlotConfig,
    opt: &str,
    mode_set: &mut bool,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    use crate::sampler::PlayMode;
    let secs = |v: &str, what: &str| -> Result<f32, String> {
        v.parse_finite::<f32>()
            .map_err(|_| format!("invalid {} '{}'", what, v))
    };
    let key = opt.split_once('=').map_or(opt, |(k, _)| k);
    let mut clamp = |param: Param, v: f32| -> f32 {
        warnings.extend(clamp_warning_as(key, param, v));
        param.clamp(v)
    };
    if let Some(v) = opt.strip_prefix("root=") {
        cfg.root = parse_note(v)?;
    } else if let Some(v) = opt.strip_prefix("start=") {
        cfg.start = secs(v, "start")?.max(0.0);
    } else if let Some(v) = opt.strip_prefix("end=") {
        cfg.end = secs(v, "end")?;
    } else if opt == "loop" {
        // Loop the whole region; note_on clamps the sentinel to the tape
        cfg.loop_pts = Some((0.0, f32::MAX));
    } else if let Some(v) = opt.strip_prefix("loop=") {
        let (a, b) = v
            .split_once(':')
            .ok_or_else(|| format!("loop needs two times, e.g. loop=0.1:0.9, got '{}'", v))?;
        let (a, b) = (secs(a, "loop start")?, secs(b, "loop end")?);
        if b <= a {
            return Err(format!("loop end must be after loop start ('{}')", v));
        }
        cfg.loop_pts = Some((a, b));
    } else if let Some(v) = opt.strip_prefix("xfade=") {
        let x = secs(v, "xfade")?;
        warnings.extend(range_warning("xfade", x, 0.0, 2.0));
        cfg.xfade = x.clamp(0.0, 2.0);
    } else if let Some(v) = opt.strip_prefix("chop=") {
        let n: usize = v
            .parse()
            .map_err(|_| format!("invalid chop count '{}'", v))?;
        if !(2..=128).contains(&n) {
            return Err("chop count must be 2-128".into());
        }
        cfg.chop = n;
    } else if let Some(v) = opt.strip_prefix("slice=") {
        let n: usize = v
            .parse()
            .map_err(|_| format!("invalid slice count '{}'", v))?;
        if !(1..=128).contains(&n) {
            return Err("slice count must be 1-128".into());
        }
        cfg.slices = n;
    } else if opt == "stretch" {
        cfg.stretch = true;
    } else if let Some(v) = opt.strip_prefix("mode=") {
        cfg.mode = match v {
            "gate" => PlayMode::Gate,
            "oneshot" => PlayMode::OneShot,
            _ => return Err(format!("mode must be gate or oneshot, got '{}'", v)),
        };
        *mode_set = true;
    } else if opt == "psola" {
        cfg.psola = true;
    } else if opt == "formant" {
        // the recording's own throat at every key
        cfg.formant = true;
        cfg.formant_keep = 1.0;
    } else if let Some(v) = opt.strip_prefix("formant=") {
        cfg.formant = true;
        cfg.formant_semis = Param::SmpFormant.clamp(secs(v, "formant")?);
    } else if let Some(v) = opt.strip_prefix("formant_keep=") {
        cfg.formant = true;
        cfg.formant_keep = Param::SmpFormantKeep.clamp(secs(v, "formant_keep")?);
    } else if opt == "reverse" {
        cfg.reverse = true;
    } else if opt == "fixed" {
        cfg.keytrack = false;
    } else if opt == "mono" || opt == "choke" {
        cfg.mono = true;
    } else if let Some(v) = opt.strip_prefix("gain=") {
        cfg.gain = clamp(Param::SmpGain, secs(v, "gain")?);
    } else if let Some(v) = opt.strip_prefix("pan=") {
        cfg.pan = clamp(Param::SmpPan, secs(v, "pan")?);
    } else if let Some(v) = opt.strip_prefix("pitch=") {
        cfg.pitch_semis = clamp(Param::SmpPitch, secs(v, "pitch")?);
    } else if let Some(v) = opt.strip_prefix("attack=") {
        cfg.attack = clamp(Param::SmpAttack, secs(v, "attack")?);
    } else if let Some(v) = opt.strip_prefix("release=") {
        cfg.release = clamp(Param::SmpRelease, secs(v, "release")?);
    } else if let Some(v) = opt.strip_prefix("vel_amt=") {
        let x = secs(v, "vel_amt")?;
        warnings.extend(range_warning("vel_amt", x, 0.0, 1.0));
        cfg.vel_amt = x.clamp(0.0, 1.0);
    } else if let Some(v) = opt.strip_prefix("cutoff=") {
        cfg.cutoff = clamp(Param::SmpCutoff, secs(v, "cutoff")?);
    } else if let Some(v) = opt.strip_prefix("res=") {
        cfg.res = clamp(Param::SmpRes, secs(v, "res")?);
    } else {
        return Err(format!("unknown track option '{}'", opt));
    }
    Ok(())
}

fn emit_ramp(
    events: &mut Vec<RawEvent>,
    param: Param,
    channel: u16,
    from: f32,
    to: f32,
    start_beat: f64,
    dur: f64,
    shape: Shape,
) {
    if matches!(shape, Shape::Step) || from == to {
        events.push((
            start_beat + dur,
            1,
            param_event(param, to, channel),
        ));
        return;
    }
    let steps = ((dur * AUTOMATION_STEPS_PER_BEAT).ceil() as usize).clamp(1, 4096);
    for k in 1..=steps {
        let t = k as f64 / steps as f64;
        let value = shape.interpolate(from, to, t as f32);
        events.push((
            start_beat + dur * t,
            1,
            param_event(param, value, channel),
        ));
    }
}

#[derive(Clone)]
enum AutoToken {
    Set(f32),
    Hold(f64),
    Ramp { to: f32, dur: f64, shape: Shape },
}

/// Lift every `{expr}` out of a lane line, compiled, leaving `{K}` (its
/// index) in its place for the tokenizer and the repeat groups.
fn lift_gens(line: &Piece, exprs: &mut Vec<crate::gen::Expr>) -> Result<Piece, String> {
    let mut out = line.like();
    let mut done = 0;
    while let Some(open) = line.text[done..].find('{') {
        let open = done + open;
        out.push(line, done..open);
        let close = line.text[open..]
            .find('}')
            .ok_or_else(|| "unmatched '{' (an expression runs {like + this}:4)".to_string())?
            + open;
        let src = &line.text[open + 1..close];
        if src.contains('{') {
            return Err("an expression cannot hold another '{'".into());
        }
        let expr = crate::gen::Expr::parse(src).map_err(|m| format!("{{{}}}: {}", src.trim(), m))?;
        out.push(line, open..open + 1);
        out.write(&exprs.len().to_string(), line, open);
        out.push(line, close..close + 1);
        exprs.push(expr);
        done = close + 1;
    }
    if line.text[done..].contains('}') {
        return Err("unmatched '}'".into());
    }
    out.push(line, done..line.text.len());
    Ok(out)
}

/// The expression index of a lifted `{K}` token (with or without its
/// `:D@N` suffix).
fn gen_index(token: &str) -> Option<usize> {
    let rest = token.strip_prefix('{')?;
    let (k, _) = rest.split_once('}')?;
    k.parse().ok()
}

/// One generative segment of a lane: `{expr}` from `start` for `dur`
/// beats (None = to the end of the song), at `rate` steps a beat.
struct GenSegment {
    start: f64,
    dur: Option<f64>,
    rate: f64,
}

impl GenSegment {
    /// `{K}`, `{K}:D` or `{K}:D@N` (N steps a beat), starting at `start`.
    fn parse(token: &str, start: f64) -> Result<Self, String> {
        let suffix = token.split_once('}').map_or("", |(_, r)| r);
        let (dur, rate) = match suffix.split_once('@') {
            Some((d, n)) => (d, Some(n)),
            None => (suffix, None),
        };
        let dur = match dur.strip_prefix(':') {
            Some(d) => {
                let d: f64 = d.parse_finite().map_err(|_| format!("invalid duration '{}'", d))?;
                if d <= 0.0 {
                    return Err("duration must be positive".into());
                }
                Some(d)
            }
            None if dur.is_empty() => None,
            None => return Err(format!("unexpected '{}' after the expression", dur)),
        };
        let rate = match rate {
            Some(n) => {
                let n: f64 = n.parse_finite().map_err(|_| format!("invalid rate '@{}'", n))?;
                if !(1.0..=1024.0).contains(&n) {
                    return Err("the control rate @N is 1 to 1024 steps a beat".into());
                }
                n
            }
            None => GEN_STEPS_PER_BEAT,
        };
        Ok(Self { start, dur, rate })
    }

    /// Where the segment ends: its duration, or the scouted song end.
    fn end(&self, gen: &GenClock) -> f64 {
        match self.dur {
            Some(d) => self.start + d,
            None => gen.end_beat.max(self.start),
        }
    }

    /// The control points (beat, value), from the segment's start to its
    /// end inclusive, and one warning if any value had to be clamped. The
    /// scouting pass only marks the segment's end.
    fn run(
        &self,
        expr: &crate::gen::Expr,
        param: Param,
        start_value: Option<f32>,
        gen: &GenClock,
    ) -> Result<(Vec<(f64, f32)>, Option<String>), String> {
        let Some(time_of) = gen.time_of.as_ref() else {
            let mark = start_value.unwrap_or(param.accepts().0);
            return Ok((self.dur.map(|d| vec![(self.start + d, mark)]).unwrap_or_default(), None));
        };
        if expr.reads_start_value() && start_value.is_none() {
            return Err("reads v, the lane's value where it begins, but nothing comes before it".into());
        }
        let mut points = self.points_to(self.end(gen), expr, start_value, &|b| time_of(b))?;
        let (lo, hi) = param.accepts();
        let out: Vec<f32> = points.iter().map(|p| p.1).filter(|v| *v < lo || *v > hi).collect();
        let warn = out.first().map(|_| {
            let worst = out
                .iter()
                .copied()
                .fold(f32::NAN, |w, v| if w.is_nan() || (v - v.clamp(lo, hi)).abs() > (w - w.clamp(lo, hi)).abs() { v } else { w });
            format!(
                "{}: {} {} clamped to {}..{} ({} of {} values)",
                expr,
                param.name(),
                worst,
                lo,
                hi,
                out.len(),
                points.len()
            )
        });
        for pt in &mut points {
            pt.1 = pt.1.clamp(lo, hi);
        }
        Ok((points, warn))
    }

    /// A tempo or phase lane's points: the same in both passes, since
    /// they lay out the clock `t` runs on and where the song ends (so
    /// they cannot read t, and need a duration). `why` says which.
    fn run_untimed(
        &self,
        expr: &crate::gen::Expr,
        start_value: Option<f32>,
        why: &str,
    ) -> Result<Vec<(f64, f32)>, String> {
        if expr.reads_time() {
            return Err(format!("{why}, so it cannot read t (use b)"));
        }
        if self.dur.is_none() {
            return Err(format!("{why}, so an expression here needs a duration, e.g. {expr}:32"));
        }
        if expr.reads_start_value() && start_value.is_none() {
            return Err("reads v, the lane's value where it begins, but nothing comes before it".into());
        }
        let end = self.start + self.dur.unwrap_or(0.0);
        self.points_to(end, expr, start_value, &|_| f64::NAN)
    }

    /// Every control step from the start to `end`, both ends included.
    fn points_to(
        &self,
        end: f64,
        expr: &crate::gen::Expr,
        start_value: Option<f32>,
        time_of: &dyn Fn(f64) -> f64,
    ) -> Result<Vec<(f64, f32)>, String> {
        let len = end - self.start;
        if len <= 0.0 {
            return Ok(Vec::new());
        }
        let steps = ((len * self.rate).ceil() as usize).clamp(1, 1 << 20);
        let mut ev = expr.eval();
        let v = start_value.map_or(f64::NAN, |v| v as f64);
        let mut out = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let p = k as f64 / steps as f64;
            let b = self.start + len * p;
            let ctx = crate::gen::Ctx {
                t: time_of(b),
                b,
                s: b - self.start,
                p,
                v,
            };
            let x = ev.value(&ctx)?;
            if !x.is_finite() {
                return Err(format!("is {} at beat {}", x, b));
            }
            // a held value is one event (both ends always land)
            let x = x as f32;
            if k == 0 || k == steps || out.last().map_or(true, |&(_, y)| y != x) {
                out.push((b, x));
            }
        }
        Ok(out)
    }
}

/// One slice-track token: `7` (slice 7), `7r` (reversed), `7+3` / `7-5`
/// (semitones), `7g-6` (gain, dB), `7p0.5` (pan, added to the slot's), in
/// any order after the index, then the note tokens' `:beats` `@vel`
/// `~shift`; `[2 9r]` picks two at once, `R` rests. Returns (picks,
/// duration or NaN for one slice, velocity, shift).
fn parse_slice_token(
    token: &str,
    slices: usize,
    default_vel: f32,
) -> Result<(Vec<crate::sampler::SliceHit>, f64, f32, f64), String> {
    let t = token.trim();
    let (heads, tail) = if let Some(rest) = t.strip_prefix('[') {
        let close = rest.find(']').ok_or("unmatched '['")?;
        (rest[..close].split_whitespace().collect::<Vec<_>>(), &rest[close + 1..])
    } else {
        let cut = t.find([':', '@', '~']).unwrap_or(t.len());
        (vec![&t[..cut]], &t[cut..])
    };
    // the timing suffixes are the note tokens' own
    let rest = heads.len() == 1 && (heads[0] == "." || heads[0].eq_ignore_ascii_case("r"));
    let (_, dur, vel, shift, _) = parse_note_token(&format!("C4{}", tail), default_vel, f64::NAN, None)?;
    if rest {
        return Ok((Vec::new(), dur, vel, 0.0));
    }
    let mut picks = Vec::new();
    for h in heads {
        let b = h.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 {
            return Err(format!("'{}' is not a slice: a pick starts with its number (0-{})", h, slices - 1));
        }
        let slice: usize = h[..i].parse().map_err(|_| format!("invalid slice '{}'", h))?;
        if slice >= slices {
            return Err(format!("slice {} past the last one ({} slices, 0-{})", slice, slices, slices - 1));
        }
        let mut hit = crate::sampler::SliceHit {
            slice: slice as u16,
            note: slice as u8,
            velocity: default_vel,
            reverse: false,
            semis: 0.0,
            gain: 1.0,
            pan: 0.0,
        };
        // a signed number from byte `i` on
        let number = |i: &mut usize| -> Result<f32, String> {
            let start = *i;
            if *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
                *i += 1;
            }
            while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.') {
                *i += 1;
            }
            h[start..*i].parse_finite::<f32>().map_err(|_| format!("'{}': a number after {} is missing", h, &h[..start]))
        };
        while i < b.len() {
            match b[i] {
                b'r' => {
                    hit.reverse = true;
                    i += 1;
                }
                b'+' | b'-' => hit.semis = number(&mut i)?.clamp(-48.0, 48.0),
                b'g' => {
                    i += 1;
                    let db = number(&mut i)?;
                    if !(-96.0..=24.0).contains(&db) {
                        return Err(format!("'{}': gain g{} dB is outside -96..24", h, db));
                    }
                    hit.gain = 10f32.powf(db / 20.0);
                }
                b'p' => {
                    i += 1;
                    hit.pan = number(&mut i)?.clamp(-1.0, 1.0);
                }
                _ => {
                    return Err(format!(
                        "'{}': after the slice, r reverses, +S/-S transposes, gD sets dB, pP pans",
                        h
                    ))
                }
            }
        }
        picks.push(hit);
    }
    Ok((picks, dur, vel, shift))
}

/// A drum is hit.
fn is_hit(kind: &EventKind) -> bool {
    matches!(kind, EventKind::NoteOn { channel, .. } if crate::drums::kit_for_channel(*channel).is_some())
}

/// Of what stopped sounding this long ago, seconds, nothing is heard any more.
const QUIET_S: f64 = 30.0;

/// What a bounce of frames `a` to `b` plays: `song`, and of its tracks only those
/// heard (None: all). Where they have been silent for QUIET_S it starts, a second
/// before they go on, and not at the first beat. Also how many frames come before `a`.
fn part_to_bounce(song: &mut Song, heard: Option<&[u16]>, a: usize, b: usize, rate: f64) -> (Song, usize) {
    let end = end_seconds(song).min((b + 1) as f64 / rate);
    let mut part = song.copy_to_play();
    if let Some(heard) = heard {
        crate::audition::drop_unheard(&mut part, heard);
    }
    let sounds = |e: &SongEvent| !crate::keys::is_a_setting(&e.kind);
    let span = a as f64 / rate;
    let (mut last, mut goes_on) = (0.0, 0.0);
    for t in part.events.iter().filter(|e| sounds(e)).map(|e| e.time).filter(|t| *t < span).chain([span]) {
        if t - last >= QUIET_S {
            goes_on = t;
        }
        last = t;
    }
    let start = ((goes_on - 1.0).max(0.0) * rate) as usize;
    let from = start as f64 / rate;
    let mut late = part.clone();
    crate::audition::seek(&mut late, from, Some(end));
    // (a note held all that time, or a recording under way, is no silence)
    if late.lead.is_empty() && !late.events.iter().any(|e| e.time <= 0.0 && sounds(e)) {
        // No two hits of a kit are alike, and what one is like hangs on every hit
        // before it; the room and the tape wander from the first sample on. So the
        // boards and the master chain run alone, unheard, up to where it starts
        part.events.retain(|e| e.time < from && (is_hit(&e.kind) || !sounds(e)));
        (late.lead, late.lead_s, late.runs_on) = (part.events, from, true);
        return (late, a - start);
    }
    crate::audition::seek(&mut part, 0.0, Some(end));
    (part, a)
}

/// Render every `bounce` and load its reels: in dependency order (a
/// bounce that hears a track playing another bounce renders after it),
/// each a render of its tracks alone (or of the whole mix), cut to its span.
fn resolve_bounces(song: &mut Song) -> Result<(), String> {
    if song.bounces.is_empty() {
        return Ok(());
    }
    const RATE: f32 = 48000.0;
    let n = song.bounces.len();
    let slot_channel = |slot: usize| crate::sampler::SAMPLER_CHANNEL_BASE + slot as u16;
    let bus_of = |ch: u16| {
        song.mix
            .buses
            .iter()
            .find(|(_, m)| m.contains(&ch))
            .map(|(b, _)| *b)
    };
    let hears = |k: usize, ch: u16| match &song.bounces[k].tracks {
        None => true,
        Some(t) => t.contains(&ch) || bus_of(ch).map_or(false, |b| t.contains(&b)),
    };
    let deps: Vec<Vec<usize>> = (0..n)
        .map(|k| {
            (0..n)
                .filter(|&j| song.bounces[j].reels.iter().any(|r| hears(k, slot_channel(r.0))))
                .collect()
        })
        .collect();
    let mut order = Vec::new();
    let mut state = vec![0u8; n];
    fn visit(k: usize, deps: &[Vec<usize>], state: &mut [u8], order: &mut Vec<usize>, names: &[String]) -> Result<(), String> {
        match state[k] {
            2 => return Ok(()),
            1 => {
                return Err(format!(
                    "bounce {} hears a track that plays it (sample=@{}), so it would need itself \
                     to render; give it tracks= without that one",
                    names[k], names[k]
                ))
            }
            _ => {}
        }
        state[k] = 1;
        for &j in &deps[k] {
            visit(j, deps, state, order, names)?;
        }
        state[k] = 2;
        order.push(k);
        Ok(())
    }
    let bounced: Vec<bool> = song.vocals.iter().map(|v| (0..n).any(|k| hears(k, v.channel))).collect();
    for (vocal, bounced) in song.vocals.iter_mut().zip(bounced) {
        vocal.bounced = bounced;
    }
    let names: Vec<String> = song.bounces.iter().map(|b| b.name.clone()).collect();
    for k in 0..n {
        visit(k, &deps, &mut state, &mut order, &names)?;
    }
    let channels: Vec<u16> = song.tracks.iter().map(|t| t.1).collect();
    let own: Vec<Vec<u16>> = (0..n).map(|k| channels.iter().copied().filter(|&ch| hears(k, ch)).collect()).collect();
    for k in order {
        let (from, to) = (song.bounces[k].from_s, song.bounces[k].to_s);
        let a = (from * RATE as f64).round() as usize;
        let b = (to * RATE as f64).round() as usize;
        let tracks = song.bounces[k].tracks.clone();
        let (part, early) = part_to_bounce(song, tracks.is_some().then_some(&own[k][..]), a, b, RATE as f64);
        let (mut left, mut right): (Vec<f32>, Vec<f32>) =
            render_offline_threads(&part, RATE, tracks, crate::render::default_threads()).skip(early).take(b - a).unzip();
        // a span past the song's end bounces the silence after it
        left.resize(b - a, 0.0);
        right.resize(b - a, 0.0);
        let data = crate::sampler::SampleData { left, right, rate: RATE as u32 };
        // The reel loads at deck unity: a pick at vel=1 through a unity
        // strip prints at the bounce's own level, so the deck's default
        // gain (0.8; a track's own gain= still scales it), the bus's
        // volts-to-samples scale (0.7 x volume) and the output trim, as
        // they stood where the bounce starts, are taken back out
        let knob = |param: Param, default: f32| {
            song.events
                .iter()
                .take_while(|e| e.time <= from)
                .filter_map(|e| match e.kind {
                    EventKind::Param { param: p, value, channel: 0 } if p == param => Some(value),
                    _ => None,
                })
                .last()
                .unwrap_or(default)
        };
        let printed = 0.7 * knob(Param::Volume, ParamValues::default().volume)
            * knob(Param::Output, ParamValues::default().output);
        let reels = song.bounces[k].reels.clone();
        for (slot, bits, rate, fit) in reels {
            let s = &mut song.samplers[slot];
            let deck = crate::sampler::SlotConfig::default().gain;
            let unity = (1.0 / (deck * printed).max(0.01)).min(100.0);
            let mut reel = crate::sampler::SampleData {
                left: data.left.iter().map(|x| x * unity).collect(),
                right: data.right.iter().map(|x| x * unity).collect(),
                rate: data.rate,
            };
            if bits.is_some() || rate.is_some() {
                reel = crate::sampler::crunch(&reel, bits, rate);
                s.cfg.zoh = true;
            }
            if let Some(want) = fit {
                let total = reel.frames() as f64 / reel.rate.max(1) as f64;
                let (x, y) = match s.cfg.loop_pts {
                    Some((x, y)) => ((x as f64).max(s.cfg.start as f64), (y as f64).min(total)),
                    None => (
                        s.cfg.start as f64,
                        if s.cfg.end > 0.0 { s.cfg.end as f64 } else { total },
                    ),
                };
                let speed = (y - x).max(1e-3) / want.max(1e-6);
                if !(0.03..=32.0).contains(&speed) {
                    song.warnings.push(format!(
                        "bounce {}: beats= needs playback speed {:.3}, clamped to 0.03..32",
                        song.bounces[k].name, speed
                    ));
                }
                s.cfg.speed = speed.clamp(0.03, 32.0) as f32;
            }
            s.data = std::sync::Arc::new(reel);
        }
    }
    Ok(())
}

/// One of `duck_from=`'s keys for the strip on `channel`: `NAME`, `NAME.X`
/// (a drum voice or a note), `NAME.onset` or `NAME.level`, then `:800..5000`
/// (Hz, open at either end) for the band it dips and `@0.6` for its share of
/// the strip's depth.
fn parse_duck_key(
    spec: &str,
    channel: u16,
    track_channels: &[(String, u16)],
    kits: &[(u16, crate::drums::Kit)],
) -> Result<crate::voice_manager::DuckKey, String> {
    use crate::voice_manager::{DuckKey, KeyFilter};
    let (source, depth) = match spec.split_once('@') {
        None => (spec, 1.0),
        Some((source, d)) => match d.parse_finite::<f32>() {
            Ok(depth) if depth > 0.0 && depth <= 1.0 => (source, depth),
            _ => {
                return Err(format!("'{spec}': '@{d}' is no share of duck= (over 0, to 1)"));
            }
        },
    };
    let find = |name: &str| track_channels.iter().find(|(t, _)| t == name).map(|(_, c)| *c);
    // (a colon may also belong to the track's name)
    let named = source.split('.').next().filter(|n| n.contains(':')).and_then(find).is_some();
    let (source, band) = match source.split_once(':') {
        Some((source, hz)) if !named => (source, Some(parse_duck_band(hz)?)),
        _ => (source, None),
    };
    if band.is_some() && channel == crate::voice_manager::MIX_CHANNEL {
        return Err("bus mix ducks as a whole; a band works on a track or a group bus".into());
    }
    let (name, part) = match source.split_once('.') {
        Some((n, p)) => (n, Some(p)),
        None => (source, None),
    };
    let source = find(name).ok_or_else(|| format!("no track named '{}'", name))?;
    // (what it hears of the audio, not of the notes)
    let audio = match part {
        Some("onset") => Some(KeyFilter::Onset),
        Some("level") => Some(KeyFilter::Level),
        _ => None,
    };
    if source == crate::voice_manager::MIX_CHANNEL {
        return Err("the mix cannot key a duck; key off a track or a bus".into());
    }
    if crate::voice_manager::bus_for_channel(source).is_some() && audio.is_none() {
        return Err(format!(
            "'{}' is a bus, which plays no notes: key off one of its tracks, or \
             off its audio with duck_from={}.onset or {}.level",
            name, name, name
        ));
    }
    if source == channel && audio.is_some() {
        return Err("a strip cannot duck off its own sound".into());
    }
    let filter = match (audio, part) {
        (Some(audio), _) => audio,
        (None, None) => KeyFilter::Any,
        (None, Some(p)) => {
            let kit = kit_played(kits, source);
            let drum = kit.map_or(Ok(None), |k| drum_named(p, k))?;
            match drum {
                Some(voice) => KeyFilter::Drum(voice),
                None => KeyFilter::Note(parse_note(p)?),
            }
        }
    };
    Ok(DuckKey { channel: source, filter, depth, band })
}

/// `800..5000`, `..200` or `5000..`: from and to, in Hz.
fn parse_duck_band(spec: &str) -> Result<(f32, f32), String> {
    let edge = |s: &str, open: f32| match s {
        "" => Some(open),
        s => s.parse_finite::<f32>().ok().filter(|hz| (20.0..=20000.0).contains(hz)),
    };
    let band = spec
        .split_once("..")
        .filter(|_| spec != "..")
        .and_then(|(from, to)| Some((edge(from, 0.0)?, edge(to, f32::INFINITY)?)))
        .filter(|(from, to)| from < to);
    band.ok_or_else(|| {
        format!("':{spec}' is no band: from..to in Hz, 20 to 20000 (:800..5000, :..200, :5000..)")
    })
}

/// The most hits one `duck_at=` list expands to.
const MAX_DUCK_HITS: usize = 100_000;

/// `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end`: the beats a strip's duck
/// fires on. An item is a beat or a section (as a seek names one), or a
/// range `A..B/S`: every S beats (default 1) from A up to, not including,
/// B. Sorted, repeats dropped.
fn parse_hit_list(
    spec: &str,
    sections: &std::collections::HashMap<String, (f64, f64)>,
    bars: &crate::bars::Bars,
) -> Result<Vec<f64>, String> {
    let mut hits = Vec::new();
    for item in spec.split(',').filter(|i| !i.is_empty()) {
        let e = |m: &str| format!("duck_at={}: '{}' {}", spec, item, m);
        match item.split_once("..") {
            None => hits.push(resolve_seek(item, sections, bars).map_err(|m| e(&m))?),
            Some((a, rest)) => {
                let (b, step) = match rest.split_once('/') {
                    Some((b, s)) => (
                        b,
                        s.parse_finite::<f64>()
                            .map_err(|_| e("has a step that is not a number"))?,
                    ),
                    None => (rest, 1.0),
                };
                let a = resolve_seek(a, sections, bars).map_err(|m| e(&m))?;
                let b = resolve_seek(b, sections, bars).map_err(|m| e(&m))?;
                if step <= 0.0 {
                    return Err(e("needs a step above 0"));
                }
                if b <= a {
                    return Err(e("ends before it starts"));
                }
                let mut k = 0usize;
                loop {
                    let t = a + k as f64 * step;
                    if t >= b - 1e-9 {
                        break;
                    }
                    hits.push(t);
                    k += 1;
                    if hits.len() > MAX_DUCK_HITS {
                        return Err(e(&format!("lists more than {} hits", MAX_DUCK_HITS)));
                    }
                }
            }
        }
    }
    if hits.is_empty() {
        return Err(format!("duck_at={}: lists no beats", spec));
    }
    hits.sort_by(f64::total_cmp);
    hits.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    Ok(hits)
}

/// A strip's listed hits become DuckHit events at their beats.
fn push_duck_hits(events: &mut Vec<RawEvent>, mix: &mut SongMix, channel: u16, hits: &[f64]) {
    for &b in hits {
        events.push((b, 2, EventKind::DuckHit { channel }));
    }
    if !mix.duck_lists.contains(&channel) {
        mix.duck_lists.push(channel);
    }
}

/// A seek token's target: `>16` (the same jump on every kind of lane),
/// `>CH1`, `>CH1.end`. A token that is anything else is not a seek
/// (`C4>G3` is a note bend), except that `->16` comes back whole, so
/// resolve_seek can say how a seek is written instead of the lane
/// reading it as a note named '-'.
fn seek_target(token: &str) -> Option<&str> {
    if token.starts_with("->") {
        return Some(token);
    }
    token.strip_prefix('>')
}

/// Resolve a `>` seek target: a plain beat number, a section name (its
/// start), `NAME.end` (its end) or a bar (`m17`), the last three with beats
/// added or taken away if need be (`CH1-1`, `m17+2`).
pub(crate) fn resolve_seek(
    spec: &str,
    sections: &std::collections::HashMap<String, (f64, f64)>,
    bars: &crate::bars::Bars,
) -> Result<f64, String> {
    if let Some(to) = spec.strip_prefix("->") {
        return Err(format!("unknown token '{}'; a time seek is written >{}", spec, to));
    }
    if let Ok(beat) = spec.parse_finite::<f64>() {
        if beat < 0.0 {
            return Err(format!("invalid seek '>{}' (before the song starts)", spec));
        }
        return Ok(beat);
    }
    let place = |name: &str| match name.strip_suffix(".end") {
        Some(name) => sections.get(name).map(|r| r.1),
        None => sections.get(name).map(|r| r.0).or_else(|| bars.beat(name)),
    };
    let moved = || {
        let i = spec.rfind(['+', '-'])?;
        Some(place(&spec[..i])? + spec[i..].parse_finite::<f64>().ok()?)
    };
    match place(spec).or_else(moved) {
        Some(beat) if beat < 0.0 => Err(format!("invalid seek '>{}' (before the song starts)", spec)),
        Some(beat) => Ok(beat),
        None => Err(format!(
            "invalid seek '>{}' (not a beat or a defined section, nor a bar like m17)",
            spec
        )),
    }
}

/// Parse one automation token: `V`, `V:D`, `V:D@shape`, or `R:D` / `.:D`.
fn parse_automation_token(token: &str) -> Result<AutoToken, String> {
    let mut s = token;
    let mut shape = Shape::Lin;
    let mut dur: Option<f64> = None;

    if let Some(i) = s.rfind('@') {
        let name = &s[i + 1..];
        shape = Shape::from_name(name).ok_or_else(|| format!("unknown shape '{}'", name))?;
        s = &s[..i];
    }
    if let Some(i) = s.rfind(':') {
        let d = s[i + 1..]
            .parse_finite::<f64>()
            .map_err(|_| "invalid duration".to_string())?;
        let hold = &s[..i] == "." || s[..i].eq_ignore_ascii_case("r");
        // A hold within rounding of zero (`R:0`) is nothing
        if hold && d.abs() <= REST_EPSILON_BEATS {
            return Ok(AutoToken::Hold(0.0));
        }
        if d <= 0.0 {
            return Err("duration must be positive".into());
        }
        dur = Some(d);
        s = &s[..i];
    }

    if s == "." || s.eq_ignore_ascii_case("r") {
        return Ok(AutoToken::Hold(
            dur.ok_or("hold needs a duration, e.g. R:4")?,
        ));
    }

    let value = s.parse_finite::<f32>().map_err(|_| match crate::compose::word(s) {
        name if name.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            format!("'{name}' is not a number, and no phrase above this line has that name")
        }
        _ => "invalid value".to_string(),
    })?;
    match dur {
        Some(dur) => Ok(AutoToken::Ramp {
            to: value,
            dur,
            shape,
        }),
        None => Ok(AutoToken::Set(value)),
    }
}

/// What to say of a shape with no time to run over: `600@smooth` is a jump
/// (as `600@step` is meant to be).
fn idle_shape(token: &str) -> Option<String> {
    let (value, shape) = token.rsplit_once('@')?;
    (!value.contains(':') && shape != "step")
        .then(|| format!("token '{token}' jumps: a shape needs a value before it and a duration, like `0 {value}:4@{shape}`"))
}

/// Expand `( tokens )xN` repeat groups textually, innermost first, so
/// loops read as loops instead of walls of copy-paste. `(...)` with no
/// suffix is a plain grouping. Nesting works: `((C4)x2 D4)x2`.
fn expand_groups(line: &Piece) -> Result<Piece, String> {
    let mut s = line.clone();
    let mut guard = 0;
    while let Some(open) = s.text.rfind('(') {
        guard += 1;
        if guard > 64 {
            return Err("too many nested/expanded groups".into());
        }
        let close = s.text[open..]
            .find(')')
            .ok_or_else(|| "unmatched '(': a group ends on the line it begins on".to_string())?
            + open;
        let content = s.text[open + 1..close].trim_start();
        let from = close - content.len();
        let content = content.trim_end();
        let to = from + content.len();
        let rest = &s.text[close + 1..];
        let (n, rest_start) = if let Some(r) = rest.strip_prefix('x') {
            let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                return Err("repeat group needs a count, e.g. (C4 E4)x4".into());
            }
            let n: usize = digits.parse().map_err(|_| "bad repeat count".to_string())?;
            if n == 0 || n > 256 {
                return Err("repeat count must be 1-256".into());
            }
            (n, close + 1 + 1 + digits.len())
        } else {
            (1, close + 1)
        };
        // (a drum grid's bar ends with its group, each time)
        let rows = content.split_whitespace().any(crate::grid::is_row);
        let gap = if rows { format!(" {} ", crate::grid::BREAK) } else { " ".into() };
        let mut spelled = s.like();
        spelled.push(&s, 0..open);
        for _ in 0..n {
            spelled.write(&gap, &s, open);
            spelled.push(&s, from..to);
        }
        spelled.write(&gap, &s, close);
        spelled.push(&s, rest_start..s.text.len());
        s = spelled;
    }
    Ok(s)
}

/// Whether a character is part of a file's name in quotes, asked for each one
/// of a line in turn: `="` opens the name, the next `"` closes it.
fn in_quotes() -> impl FnMut(char) -> bool {
    let (mut inside, mut before) = (false, ' ');
    move |c| {
        inside = if inside { c != '"' } else { c == '"' && before == '=' };
        before = c;
        inside
    }
}

/// The words of a line that may name files: `sample="my break.wav"` is one.
pub(crate) fn words(line: &str) -> impl Iterator<Item = &str> {
    let mut quoted = in_quotes();
    line.split(move |c: char| !quoted(c) && c.is_whitespace()).filter(|w| !w.is_empty())
}

/// The file an option names, in quotes or not: next to the song if it's there
/// (`folder` is the song's), else seen from where Patina was started.
fn file_named(name: &str, folder: Option<&std::path::Path>) -> Result<String, String> {
    let name = match name.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"').ok_or_else(|| format!("{name}: no closing quote"))?,
        None => name,
    };
    crate::live::fence::lets(name)?;
    // (behind the fence only the song's folder counts, even for what isn't there)
    let beside = folder.map(|f| f.join(name)).filter(|p| crate::live::fence::is_up() || p.exists());
    Ok(beside.and_then(|p| Some(p.to_str()?.to_string())).unwrap_or_else(|| name.to_string()))
}

/// A `#` starts a comment only at line start or after whitespace, so sharp
/// note names like F#4 survive, and not in a file's name in quotes.
pub(crate) fn strip_comment(raw: &str) -> &str {
    let (mut quoted, mut before) = (in_quotes(), ' ');
    for (i, c) in raw.char_indices() {
        if !quoted(c) && c == '#' && before.is_ascii_whitespace() {
            return &raw[..i];
        }
        before = c;
    }
    raw
}

/// A lane's tokens with every phrase spelled out, already as long as they are
/// played. `breathe*2` takes twice as long.
fn lane_tokens(
    line: &Piece,
    phrases: &mut crate::compose::Phrases,
) -> Result<Vec<crate::compose::Step>, String> {
    let tokens = tokenize(&expand_groups(line)?)?;
    let is_length = |s: &str| s.strip_prefix('*').map_or(s.is_empty(), |x| x.parse::<f64>().is_ok());
    if let Some((token, _)) = tokens.iter().find(|t| phrases.suffix(&t.0).map_or(false, |s| !is_length(s))) {
        return Err(format!(
            "'{token}': a lane's phrase takes only a length, like *2 or *0.5; + - and @ are for notes"
        ));
    }
    let steps = phrases.steps(tokens, &mut crate::grid::Bar::default())?;
    let spelled = steps.into_iter().map(|(token, played)| {
        if played.semitones != 0 || played.vel != 1.0 {
            return Err("this phrase plays another one with + - or @, and those are for notes".into());
        }
        // (`V:D@shape`, `R:D`, `{K}:D@N`: only D changes)
        let longer = token.split_once(':').filter(|_| played.stretch != 1.0).and_then(|(value, rest)| {
            let end = rest.find('@').unwrap_or(rest.len());
            let beats = rest[..end].parse_finite::<f64>().ok()? * played.stretch;
            Some(format!("{value}:{beats}{}", &rest[end..]))
        });
        Ok((longer.unwrap_or(token), played))
    });
    spelled.collect()
}

/// A mistake in a phrase, with the line it is really on (0: this one).
fn written_on(line: usize, msg: String) -> String {
    match line {
        0 => msg,
        line => format!("{msg} (written on line {line})"),
    }
}

/// Split a line into tokens, keeping bracketed chords together.
fn tokenize(line: &Piece) -> Result<Vec<(String, Place)>, String> {
    let mut tokens = Vec::new();
    let mut from = None;
    let mut depth = 0i32;
    let token = |range: std::ops::Range<usize>| (line.text[range.clone()].to_string(), line.place(range));

    for (i, c) in line.text.char_indices() {
        if c.is_whitespace() && depth == 0 {
            tokens.extend(from.take().map(|from| token(from..i)));
            continue;
        }
        from.get_or_insert(i);
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return Err("unmatched ']'".into());
        }
    }
    if depth != 0 {
        return Err("unmatched '['".into());
    }
    tokens.extend(from.map(|from| token(from..line.text.len())));
    Ok(tokens)
}

/// The kit that sounds on `channel`, if it is a drum board's. A board no
/// `kit=` line named is a 909.
fn kit_played(kits: &[(u16, crate::drums::Kit)], channel: u16) -> Option<crate::drums::Kit> {
    crate::drums::kit_for_channel(channel)?;
    let named = kits.iter().find(|(c, _)| *c == channel);
    Some(named.map_or(crate::drums::Kit::Tr909, |(_, kit)| *kit))
}

/// A drum by its name, or None. One this kit doesn't have is an error.
fn drum_named(s: &str, kit: crate::drums::Kit) -> Result<Option<crate::drums::DrumVoice>, String> {
    match crate::drums::DrumVoice::from_name(s) {
        Some(voice) if !kit.has(voice) => Err(format!("this kit has no {voice:?} ('{s}')")),
        voice => Ok(voice),
    }
}

/// Parse one note-track token into
/// (notes, duration-in-beats, velocity, timing-shift).
/// An empty notes list is a rest. On drum tracks the instrument names
/// (BD SD RS CP CH OH LT MT HT CR RD RB CX PH) are valid notes too.
fn parse_note_token(
    token: &str,
    default_vel: f32,
    default_len: f64,
    drums: Option<crate::drums::Kit>,
) -> Result<(Vec<u8>, f64, f32, f64, Vec<Fine>), String> {
    let mut s = token;
    let mut vel = default_vel;
    let mut dur = default_len;
    // `~+0.02` / `~-0.01`: push or drag this hit by beats without moving
    // the grid — feel, at last, without absolute-seek gymnastics
    let mut shift = 0.0f64;
    if let Some(i) = s.rfind('~') {
        shift = s[i + 1..]
            .parse_finite::<f64>()
            .map_err(|_| "invalid timing shift".to_string())?;
        if shift.abs() > 0.5 {
            return Err("timing shift must be within +/-0.5 beats".into());
        }
        s = &s[..i];
    }

    if let Some(i) = s.rfind('@') {
        vel = s[i + 1..]
            .parse_finite::<f32>()
            .map_err(|_| "invalid velocity".to_string())?;
        s = &s[..i];
    }
    if let Some(i) = s.rfind(':') {
        dur = s[i + 1..]
            .parse_finite::<f64>()
            .map_err(|_| "invalid duration".to_string())?;
        s = &s[..i];
    }
    let rest = s == "." || s.eq_ignore_ascii_case("r");
    // A rest within rounding of zero (`R:0` from a generator) is nothing
    if rest && dur.abs() <= REST_EPSILON_BEATS {
        return Ok((Vec::new(), 0.0, vel, 0.0, Vec::new()));
    }
    if dur <= 0.0 {
        return Err("duration must be positive".into());
    }

    let one = |s: &str| -> Result<(u8, Fine), String> {
        match drums {
            Some(kit) => {
                if let Some(voice) = drum_named(s, kit)? {
                    return Ok((voice.gm_note(), Fine::Key));
                }
            }
            // (a grid's row has become such notes)
            None if crate::drums::DrumVoice::from_name(s).is_some() => {
                return Err(format!(
                    "{s} is a drum, and this track has no kit (kit=909). A pattern of notes is written out: \
                     (C2:0.25 R:0.75)x4"
                ));
            }
            None => {}
        }
        parse_pitch(s)
    };
    let pitched = if rest {
        Vec::new()
    } else if let Some(inner) = s.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        inner
            .split_whitespace()
            .map(one)
            .collect::<Result<Vec<_>, String>>()?
    } else {
        vec![one(s)?]
    };
    let (notes, fine) = pitched.into_iter().unzip();

    // unclamped: the caller clamps it, and warns when it must
    Ok((notes, dur, vel, shift, fine))
}

/// A note's pitch beyond its key: the key itself (in the track's tuning),
/// cents on top of it (`A4+13.7c`), or an exact frequency (`220hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fine {
    Key,
    Cents(f64),
    Hz(f64),
}

/// A pitched note: a name or MIDI number, `+C`/`-C` cents on it
/// (`A4+13.7c`, `60-25c`), or a frequency (`220hz`, `261.63Hz`), whose key
/// is the nearest one.
fn parse_pitch(s: &str) -> Result<(u8, Fine), String> {
    // (compared as bytes: "hz" is ASCII, so a match leaves a char boundary
    // before it, and a token ending in a wider character never slices one)
    if s.len() > 2 && s.as_bytes()[s.len() - 2..].eq_ignore_ascii_case(b"hz") {
        let hz = s[..s.len() - 2]
            .parse_finite::<f64>()
            .map_err(|_| format!("invalid frequency '{}'", s))?;
        let (key, _) = crate::tuning::nearest_key(hz)
            .filter(|_| hz >= 8.0)
            .ok_or_else(|| format!("{} is off the keyboard (8 Hz .. 12.5 kHz)", s))?;
        return Ok((key, Fine::Hz(hz)));
    }
    if let Some(body) = s.strip_suffix('c') {
        if let Some(i) = body.rfind(['+', '-']).filter(|&i| i > 0) {
            if let Ok(cents) = body[i..].parse_finite::<f64>() {
                if cents.abs() > 1200.0 {
                    return Err(format!("{}: cents past an octave", s));
                }
                return Ok((parse_note(&body[..i])?, Fine::Cents(cents)));
            }
        }
    }
    Ok((parse_note(s)?, Fine::Key))
}

/// A pitch written as in a score (`C2`, `F#3+20c`, `65.4hz`), in Hz.
pub fn pitch_hz(s: &str) -> Result<f64, String> {
    let (key, fine) = parse_pitch(s)?;
    note_pitch(key, fine, None).ok_or_else(|| format!("'{}' has no pitch", s))
}

/// The frequency a note plays: its key in `tuning` (12-TET at A4 440 when
/// None), moved by its cents, or its own frequency.
fn note_pitch(key: u8, fine: Fine, tuning: Option<&crate::tuning::Tuning>) -> Option<f64> {
    let base = || match tuning {
        Some(t) => t.hz(key as i32),
        None => crate::tuning::equal_hz(key as f64, 440.0),
    };
    let hz = match fine {
        Fine::Hz(h) => h,
        Fine::Cents(c) => base() * (c / 1200.0).exp2(),
        Fine::Key => base(),
    };
    Some(hz)
}

/// A pitch as a fractional MIDI note, for a player outside a song.
pub(crate) fn note_from_text(s: &str) -> Result<f64, String> {
    let (key, fine) = parse_pitch(s)?;
    let hz = note_pitch(key, fine, None).ok_or_else(|| format!("'{s}' has no pitch"))?;
    Ok(69.0 + 12.0 * (hz / 440.0).log2())
}

/// Where a note bend goes: a note (`>G3`, `>55`) or a signed interval in
/// semitones (`>-12`, `>+0.5`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum BendTarget {
    Note(u8),
    By(f32),
}

impl BendTarget {
    fn parse(s: &str) -> Result<Self, String> {
        if s.starts_with('+') || s.starts_with('-') {
            let by = s
                .parse_finite::<f32>()
                .map_err(|_| format!("invalid bend interval '{}'", s))?;
            if by.abs() > 48.0 {
                return Err(format!("bend interval {} is past +/-48 semitones", s));
            }
            return Ok(BendTarget::By(by));
        }
        parse_note(s)
            .map(BendTarget::Note)
            .map_err(|m| format!("bend target: {}", m))
    }

    fn semitones_from(self, note: u8) -> f32 {
        match self {
            BendTarget::Note(n) => n as f32 - note as f32,
            BendTarget::By(by) => by,
        }
    }
}

/// The bends a note token carries: one for the whole token, or one per
/// chord note (empty when the token bends nothing).
#[derive(Debug, Default, PartialEq)]
struct Bends {
    all: Option<BendTarget>,
    each: Vec<Option<BendTarget>>,
}

impl Bends {
    fn is_empty(&self) -> bool {
        self.all.is_none() && self.each.iter().all(|b| b.is_none())
    }

    fn target(&self, k: usize) -> Option<BendTarget> {
        self.all.or_else(|| self.each.get(k).copied().flatten())
    }
}

/// Move a token's notes, and the notes they bend to, by `semitones`.
fn transpose(notes: &mut [u8], fine: &mut [Fine], bends: &mut Bends, semitones: i32) -> Result<(), String> {
    let moved = |note: u8| {
        u8::try_from(note as i32 + semitones)
            .ok()
            .filter(|n| *n <= 127)
            .ok_or_else(|| format!("{semitones:+} semitones takes it off the keyboard"))
    };
    for (note, fine) in notes.iter_mut().zip(fine) {
        *note = moved(*note)?;
        if let Fine::Hz(hz) = fine {
            *hz *= (semitones as f64 / 12.0).exp2();
        }
    }
    for bend in bends.all.iter_mut().chain(bends.each.iter_mut().flatten()) {
        if let BendTarget::Note(to) = bend {
            *to = moved(*to)?;
        }
    }
    Ok(())
}

/// Split note bends off a note token, returning the plain token for
/// `parse_note_token`. `C4:2>G3` and `C4>G3:2` bend the note to G3 over
/// its held length; `[C4 E4]:2>-12` bends a whole chord down an octave;
/// `[C4>D4 G4]:2` bends one chord note and holds the other.
fn split_bends(token: &str) -> Result<(String, Bends), String> {
    if !token.contains('>') {
        return Ok((token.to_string(), Bends::default()));
    }
    // A target runs from its '>' to the next suffix (':', '@', '~') or the end
    let take_target = |rest: &str| -> Result<(String, Option<BendTarget>), String> {
        let Some(i) = rest.find('>') else {
            return Ok((rest.to_string(), None));
        };
        let after = &rest[i + 1..];
        let end = after.find([':', '@', '~']).unwrap_or(after.len());
        if after[end..].contains('>') {
            return Err("a note bends to one target".into());
        }
        let target = BendTarget::parse(&after[..end])?;
        Ok((format!("{}{}", &rest[..i], &after[end..]), Some(target)))
    };
    let mut bends = Bends::default();
    if let Some(inner) = token.strip_prefix('[') {
        let close = inner.find(']').ok_or("unmatched '['")?;
        let mut notes = Vec::new();
        for part in inner[..close].split_whitespace() {
            let (note, target) = match part.split_once('>') {
                Some((n, t)) => (n, Some(BendTarget::parse(t)?)),
                None => (part, None),
            };
            notes.push(note);
            bends.each.push(target);
        }
        let (rest, all) = take_target(&inner[close + 1..])?;
        if all.is_some() && bends.each.iter().any(|b| b.is_some()) {
            return Err("a chord bends as a whole (`]>`) or note by note, not both".into());
        }
        bends.all = all;
        return Ok((format!("[{}]{}", notes.join(" "), rest), bends));
    }
    let (plain, all) = take_target(token)?;
    bends.all = all;
    Ok((plain, bends))
}

/// Parse a note name like C4, F#3, Eb5 (C4 = MIDI 60), or a raw MIDI number.
fn parse_note(s: &str) -> Result<u8, String> {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        let n = s
            .parse::<u8>()
            .map_err(|_| format!("invalid MIDI number '{}'", s))?;
        if n > 127 {
            return Err(format!("MIDI number {} out of range", n));
        }
        return Ok(n);
    }

    let mut chars = s.chars();
    let letter = chars.next().ok_or("no note here (a space before a ':' or '@'?)")?;
    let mut semitone: i32 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        other => return Err(format!("invalid note letter '{}'", other)),
    };

    let rest: String = chars.collect();
    let mut rest = rest.as_str();
    while let Some(r) = rest.strip_prefix('#') {
        semitone += 1;
        rest = r;
    }
    while let Some(r) = rest.strip_prefix('b') {
        semitone -= 1;
        rest = r;
    }

    let octave = rest
        .parse::<i8>()
        .map_err(|_| format!("invalid octave '{}'", rest))?;
    let midi = (octave as i32 + 1) * 12 + semitone;
    if !(0..=127).contains(&midi) {
        return Err(format!("note '{}' out of MIDI range", s));
    }
    Ok(midi as u8)
}

#[cfg(test)]
mod tests;

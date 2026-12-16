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
//                                # reverb_send= spring_send= chorus_send=
//                                # echo_send= (0..1, into the shared tanks at unity)
//                                # duck= (sidechain depth 0..1: 0.5 = -6 dB,
//                                # 1 = silence at the dip), keyed by every
//                                # kick, or by `duck_from=TRACK` (that
//                                # track's notes) / `duck_from=TRACK.BD`
//                                # (one drum voice, or one note, of it) /
//                                # `duck_from=TRACK.onset` (that track's
//                                # audio: an onset detector on its raw
//                                # output, so a gain=0 track or a bus can
//                                # key it), or by a list of beats,
//                                # `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end`
//                                # (beats, sections, A..B/step ranges);
//                                # duck_attack= duck_hold= (seconds; 0 =
//                                # snap / no hold) and duck_release= (the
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
//                                # flt_mode= (0 LP24, 1 BP24, 2 HP24, 3
//                                # LP12, 4 BP12, 5 HP12), flt_cutoff= Hz,
//                                # flt_q= (0.5..20, 0.707 Butterworth),
//                                # flt_drive= (0..1 pre-drive saturation),
//                                # flt_mix= (wet 0..1). The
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
//                                # (BD SD RS CP CH OH) or GM notes; velocity
//                                # is the accent bus (@1 = full accent).
//                                # Every kit=909 track is a 909 board of
//                                # its own: its knobs (`automate
//                                # beat.hh_tune`), strip and stem are its
//                                # alone. kit=<track> plays an earlier kit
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
//   track choir vox              # a vox track: notes play the CARRIER
//     [A2 E3 A3]:2=HH-EH-L-OW    # (the synth chord) while the lyric drives
//     [F2 C3 F3]:2=W-ER-L-D      # the formant voice through the vocoder.
//                                # Lyrics are dash-joined ARPAbet phonemes
//                                # on the note: `=S-IH-NG`. Each phoneme
//                                # takes optional `:ms` (fixed length, ms)
//                                # and `@amp`: `=S:200@0.6-IH-NG-Z`.
//                                # Onsets speak at note-on, the vowel
//                                # sustains while held (pitch = lowest held
//                                # note), the coda speaks at note-off.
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
//                           # instrument on the keys (sampler.rs). Notes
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
//   track's without them), and `grid=` its grid's step. A phrase may play phrases above it. It holds no
//   seek. Guitar, violin and slice tracks play it as written, without a
//   suffix; on a kit it takes * and @.
//
// Automation tracks ramp a synth parameter through breakpoints:
//
//   automate cutoff
//     400 8000:16@exp R:8 400:4@smooth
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
// glide (portamento seconds, 0 = off), mono (1 = one voice per track,
// last-note priority, overlapping notes slur legato; plain sets),
// vel_amp (0..1 how far a soft strike drops the level, default 0.7),
// vel_filter (octaves the velocity swing moves the cutoff, default
// 0.8), pitch_shift (channel-local
// semitones -24..24 for independently gliding chord-voice tracks),
// sub (0..1 octave-down square),
// osc2_wave/osc3_wave (0-3), osc2_pitch/osc3_pitch (semitones -24..24),
// osc2_level/osc3_level (0..1; `waveform` is a macro setting all three
// oscillators, per-osc waves override after it), pulse_width (0.05..0.95), lfo_rate (Hz), lfo_shape (0=saw 0.5=tri
// 1=ramp), lfo_pitch (vibrato cents), lfo_filter (octaves), lfo_pwm
// (width swing 0..0.45), attack,
// decay, sustain, release, filter_env (octaves, -5..+5), filter_attack,
// filter_decay, filter_sustain, filter_release, reverb_decay, reverb_wet,
// chorus_mode (0=off..4=IV, use plain sets), chorus_rate, chorus_depth,
// tape_wow, tape_flutter, tape_drive, tape_age.
//
// The echo (echo.rs; a clean stereo delay before the reverb, so repeats
// sit in the same room as the notes they answer): echo (0..1 insert
// level; per track use `echo_send=`), echo_time (seconds, 0.02..2.5 —
// 60/bpm is a quarter note), echo_feedback (0..0.95), echo_tone (Hz,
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
// the bounce's true peak), and a song that sets limit < 0 or clip > 0
// anywhere runs it from the downbeat. The threshold is absolute: the
// loudest peak loses about (raw mix peak - limit - ceiling) dB.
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
// Rhythm section (the 909 board; 0..1 panel knobs, except the five voice
// levels bd_ sd_ rs_ cp_level, linear gains to 4 = +12 dB over the
// panel's full 1, and hh_level to 16 = +24 dB, so a closed hat can be
// as loud as the kick to the ear, not just at peak): bd_level, bd_tune,
// bd_attack, bd_decay, bd_sweep, bd_sweep_time (seconds; 0 = stock 909),
// bd_sweep_curve (-1..1; 0 = linear in octaves), bd_drive, sd_level, sd_tune, sd_tone,
// sd_snappy, sd_decay, rs_level, rs_tune, cp_level, cp_decay, hh_level,
// hh_tune, hh_metal, ch_decay, oh_decay, dr_drive, dr_tone (bus lowpass:
// 1 = wire, 0 = felt blanket — the dusty-kit knob). Per kit track via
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
//   bus mix [gain= duck= duck_from= duck_at= duck_attack= duck_hold= duck_release=
//            shape= shape_beats= shape_depth= shape_smooth=]
// is the whole mix after the tape and the bus glitch: its fader, duck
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
// Hypha's reference (specs/modal.py) line for line: one two-pole resonator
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
// Piano (piano/): `track NAME piano` (a grand) or `piano=felt` (small,
// close, practice felt down) plays ordinary notes and chords. Its knobs are
// track options and lanes: pno_tone (felt, 0..1), pno_lid (dark..bright),
// pno_detune, pno_pedal (0..1, half-pedals between), pno_corda, pno_res
// (sympathetic strings), pno_noise, pno_width, pno_mic (close..room),
// pno_decay, pno_stretch (1 = stretched octaves, 0 = none):
//
//   track pno piano vel=0.4
//   [D3 A3]:4 F#5:2@0.5 E5:2@0.4
//   automate pno.pno_pedal
//   (0 R:0.2 1 R:3.8)x2
//
// Additive voice (additive.rs, Hypha's reference specs/additive.py, matched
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

use std::sync::Arc;

use crate::chorus::ChorusMode;
use crate::oscillator::Waveform;
use crate::voice_manager::{ParamValues, VoiceManager};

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

/// How a parameter's range is traversed by a fader or knob.
#[derive(Clone, Copy, PartialEq)]
pub enum Curve {
    Lin,
    Log,
    Step,
}

/// One row of THE parameter table (see `param_table!` below).
pub struct ParamDef {
    pub name: &'static str,
    pub param: Param,
    pub cc: Option<u8>,
}

/// The structural unification: a single macro invocation declares every
/// parameter's variant, song-file name, MIDI CC, range, and taper in ONE
/// row, and generates the `Param` enum, `PARAM_DEFS`, and `range()` from
/// it. A variant cannot exist without its name/cc/range, and they cannot
/// disagree — the mismatch is unrepresentable, not merely tested-for.
macro_rules! param_table {
    ($( $(#[$meta:meta])* $variant:ident : $name:literal, $cc:expr, ($lo:expr, $hi:expr, $curve:ident); )+) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Param {
            $( $(#[$meta])* $variant, )+
        }

        /// Every parameter's name/cc row, in table order (`--params`,
        /// the parser, the CC chart, and the sweep test all walk this).
        pub const PARAM_DEFS: &[ParamDef] = &[
            $( ParamDef { name: $name, param: Param::$variant, cc: $cc }, )+
        ];

        impl Param {
            /// Bounds and taper, straight from the table row. Knobs,
            /// MIDI CCs, and setter clamps (via `Param::clamp`) all read
            /// this, so a range change lands everywhere at once.
            pub fn range(self) -> (f32, f32, Curve) {
                match self {
                    $( Param::$variant => ($lo, $hi, Curve::$curve), )+
                }
            }
        }
    };
}

#[rustfmt::skip]
param_table! {
    // ------------------------------------------------------------------
    // THE parameter table. One row = one parameter: enum variant, song-
    // file name, MIDI CC, range and taper. The macro generates the Param
    // enum, PARAM_DEFS, and Param::range() from these SAME rows, so a
    // parameter cannot exist with a missing or contradictory name/cc/
    // range — the old three-place-edit class of bug is unrepresentable.
    // Setter clamps derive their bounds via Param::clamp (backstopped by
    // the no_silently_clamped_params sweep test).
    //
    // The CC chart keeps its standard assignments where they exist
    // (1 mod wheel, 5 portamento, 7 volume, 64 sustain, 71/74
    // resonance/cutoff, 72/73/75/79 envelope, 91/93 sends); the 102-119
    // block carries the engine-specific rest, the drums claim 20-31 and
    // 52-60, the tape deck the leftover low block.
    //
    // Envelope times run to 10 s, the Moog 911's own range (2 ms-10 s per
    // segment); a 2 s ceiling cut every slow swell and long bloom short.
    // ------------------------------------------------------------------
    Volume:          "volume",         Some(7),   (0.0, 1.0, Lin);
    Output:          "output",         None,      (0.0, 1.0, Lin);
    // Master mid/side after the tape: 0 folds the finished mix to mono,
    // 1 leaves it untouched, above 1 widens. The effects each add their
    // own decorrelation; this is the one knob that sets the image.
    Width:           "width",          None,      (0.0, 2.0, Lin);
    WaveformSel:     "waveform",       Some(113), (0.0, 3.0, Step);
    Detune:          "detune",         Some(83),  (0.0, 30.0, Lin);
    Cutoff:          "cutoff",         Some(74),  (20.0, 20000.0, Log);
    Resonance:       "resonance",      Some(71),  (0.0, 4.0, Lin);
    Drive:           "drive",          Some(103), (0.1, 5.0, Lin);
    Saturation:      "saturation",     Some(104), (0.0, 2.0, Lin);
    Attack:          "attack",         Some(73),  (0.0001, 10.0, Log);
    Decay:           "decay",          Some(75),  (0.001, 10.0, Log);
    Sustain:         "sustain",        Some(79),  (0.0, 1.0, Lin);
    Release:         "release",        Some(72),  (0.001, 10.0, Log);
    HpfCutoff:       "hpf",            Some(102), (16.0, 8000.0, Log);
    FuzzAmount:      "fuzz",           None,      (0.0, 1.0, Lin);
    NoiseLevel:      "noise",          Some(81),  (0.0, 1.0, Lin);
    SpringWet:       "spring",         Some(95),  (0.0, 1.0, Lin);
    Glide:           "glide",          Some(5),   (0.0, 2.0, Lin);
    // Mono voice mode, the SH-101's assigner: 1 = the track owns one
    // voice (or one unison stack), last-note priority, overlapped notes
    // slur without re-striking the envelopes
    MonoSel:         "mono",           None,      (0.0, 1.0, Step);
    // Channel-local pitch CV. Put chord voices on separate tracks to glide
    // each one independently to an exact destination note.
    PitchShift:      "pitch_shift",    None,      (-24.0, 24.0, Lin);
    SubLevel:        "sub",            Some(80),  (0.0, 1.0, Lin);
    Osc2Wave:        "osc2_wave",      Some(114), (0.0, 3.0, Step);
    Osc2Pitch:       "osc2_pitch",     Some(86),  (-24.0, 24.0, Step);
    Osc2Level:       "osc2_level",     Some(85),  (0.0, 1.0, Lin);
    Osc3Wave:        "osc3_wave",      Some(115), (0.0, 3.0, Step);
    Osc3Pitch:       "osc3_pitch",     Some(88),  (-24.0, 24.0, Step);
    Osc3Level:       "osc3_level",     Some(87),  (0.0, 1.0, Lin);
    CircuitSel:      "circuit",        Some(116), (0.0, 2.0, Step);
    KeyTrack:        "key_track",      Some(105), (0.0, 1.0, Lin);
    OscFm:           "osc_fm",         Some(89),  (0.0, 1.0, Lin);
    SyncSel:         "sync",           Some(117), (0.0, 1.0, Step);
    RingAmount:      "ring",           Some(90),  (0.0, 1.0, Lin);
    // Keyboard register the UI should sit at; patches set it so a bass
    // preset arrives with the keys already down where it lives
    UiOctave:        "octave",         None,      (0.0, 8.0, Step);
    PitchBendSemis:  "bend",           None,      (-2.0, 2.0, Lin);
    ModWheel:        "mod_wheel",      Some(1),   (0.0, 1.0, Lin);
    SustainPedal:    "pedal",          Some(64),  (0.0, 1.0, Lin);
    PulseWidth:      "pulse_width",    Some(82),  (0.05, 0.95, Lin);
    // Oscillator 1's source mixer: four 0..1 converter levels
    MixSaw:          "mix_saw",        None,      (0.0, 1.0, Lin);
    MixPulse:        "mix_pulse",      None,      (0.0, 1.0, Lin);
    MixTri:          "mix_tri",        None,      (0.0, 1.0, Lin);
    MixSine:         "mix_sine",       None,      (0.0, 1.0, Lin);
    LfoRate:         "lfo_rate",       Some(76),  (0.1, 30.0, Log);
    LfoShape:        "lfo_shape",      None,      (0.0, 1.0, Lin);
    LfoPitch:        "lfo_pitch",      Some(77),  (0.0, 200.0, Lin);
    LfoFilter:       "lfo_filter",     Some(78),  (0.0, 4.0, Lin);
    LfoPwm:          "lfo_pwm",        None,      (0.0, 0.45, Lin);
    FilterEnvAmount: "filter_env",     Some(106), (-5.0, 5.0, Lin);
    FilterAttack:    "filter_attack",  Some(107), (0.001, 10.0, Log);
    FilterDecay:     "filter_decay",   Some(108), (0.01, 10.0, Log);
    FilterSustain:   "filter_sustain", Some(109), (0.0, 1.0, Lin);
    FilterRelease:   "filter_release", Some(110), (0.01, 10.0, Log);
    // Velocity sensitivity: how far a soft strike drops the VCA (0 =
    // velocity ignored), and how many octaves the full velocity swing
    // moves the cutoff
    VelAmp:          "vel_amp",        None,      (0.0, 1.0, Lin);
    VelFilter:       "vel_filter",     None,      (0.0, 4.0, Lin);
    ReverbDecay:     "reverb_decay",   None,      (0.0, 0.99, Lin);
    ReverbWet:       "reverb_wet",     Some(91),  (0.0, 1.0, Lin);
    ReverbTone:      "reverb_tone",    None,      (800.0, 20000.0, Log);
    ReverbPre:       "reverb_pre",     None,      (0.0, 0.08, Lin);
    // the tank's input low cut, Hz; 20 (its floor) = out of the path
    ReverbLowcut:    "reverb_lowcut",  None,      (20.0, 2000.0, Log);
    // The echo (echo.rs): insert level, time in seconds, feedback, the
    // loop lowpass, and how far repeats cross sides
    EchoWet:         "echo",           None,      (0.0, 1.0, Lin);
    EchoTime:        "echo_time",      None,      (0.02, 2.5, Log);
    EchoFeedback:    "echo_feedback",  None,      (0.0, 0.95, Lin);
    EchoTone:        "echo_tone",      None,      (500.0, 12000.0, Log);
    EchoPingPong:    "echo_pingpong",  None,      (0.0, 1.0, Lin);
    Unison:          "unison",         None,      (1.0, 4.0, Step);
    UnisonDetune:    "unison_detune",  None,      (0.0, 40.0, Lin);
    // Stereo spread of the voice cards (0 = every note centered); how
    // notes are placed (0 = the rotating assigner: successive notes fan
    // out by the golden ratio; 1 = the fan: each held note takes the
    // lowest free slot of a center-out fan, so a chord struck low to high
    // spreads from its bass, right then left, its upper voices widest);
    // and the fan slot a track's first note takes (a part on a higher
    // group of cards)
    Spread:          "spread",         None,      (0.0, 1.0, Lin);
    SpreadMode:      "spread_mode",    None,      (0.0, 1.0, Step);
    SpreadCard:      "spread_card",    None,      (0.0, 15.0, Step);
    ChorusModeSel:   "chorus_mode",    Some(112), (0.0, 4.0, Step);
    ChorusRate:      "chorus_rate",    Some(111), (0.1, 10.0, Log);
    ChorusDepth:     "chorus_depth",   Some(93),  (0.0, 1.0, Lin);
    ChorusHiss:      "chorus_hiss",    None,      (0.0, 2.0, Lin);
    TapeWow:         "tape_wow",       Some(92),  (0.0, 1.0, Lin);
    TapeFlutter:     "tape_flutter",   Some(94),  (0.0, 1.0, Lin);
    TapeDrive:       "tape_drive",     Some(118), (0.0, 1.0, Lin);
    TapeAge:         "tape_age",       Some(119), (0.0, 1.0, Lin);
    // The mix-bus compressor (buscomp.rs): the console's centre section,
    // printing to the tape. Attack and release are stepped like the card's
    // switches (0.1..30 ms, 0.1..1.2 s + AUTO); the ratio is N:1 itself,
    // 1..20, of which the card's switch has 2, 4 and 10 (a panel or
    // plugin turns that switch: see `knob_range`).
    CompIn:          "comp_in",        None,      (0.0, 1.0, Step);
    CompThreshold:   "comp_threshold", None,      (-48.0, 0.0, Lin);
    CompRatio:       "comp_ratio",     None,      (1.0, 20.0, Log);
    CompAttack:      "comp_attack",    None,      (0.0, 5.0, Step);
    CompRelease:     "comp_release",   None,      (0.0, 4.0, Step);
    CompMakeup:      "comp_makeup",    None,      (0.0, 15.0, Lin);
    CompMix:         "comp_mix",       None,      (0.0, 1.0, Lin);
    CompScHpf:       "comp_sc_hpf",    None,      (20.0, 400.0, Log);
    // The rhythm section: the 909 panel. Unscoped (the panel, MIDI CCs,
    // patches, `automate bd_tune`) a knob turns every kit's board; scoped
    // (`automate beat.bd_tune`) it turns that kit track's board alone.
    // Unitless 0..1 panel knob rotations; the circuits map them onto
    // their electrical ranges. The five voice levels are linear gains
    // reaching 4 (+12 dB over a full panel level of 1), the hats' 16
    // (+24 dB, drums.rs HH_LEVEL_MAX): the stock knob positions (0..1)
    // sound exactly as they did, and a hat or rim can be brought up to
    // sit against the kick
    BdLevel:         "bd_level",       Some(20),  (0.0, 4.0, Lin);
    BdTune:          "bd_tune",        Some(21),  (0.0, 1.0, Lin);
    BdAttack:        "bd_attack",      Some(22),  (0.0, 1.0, Lin);
    BdDecay:         "bd_decay",       Some(23),  (0.0, 1.0, Lin);
    BdSweep:         "bd_sweep",       Some(24),  (0.0, 1.0, Lin);
    BdSweepTime:     "bd_sweep_time",  None,      (0.0, 2.0, Lin);
    BdSweepCurve:    "bd_sweep_curve", None,      (-1.0, 1.0, Lin);
    BdDrive:         "bd_drive",       Some(25),  (0.0, 1.0, Lin);
    SdLevel:         "sd_level",       Some(26),  (0.0, 4.0, Lin);
    SdTune:          "sd_tune",        Some(27),  (0.0, 1.0, Lin);
    SdTone:          "sd_tone",        Some(28),  (0.0, 1.0, Lin);
    SdSnappy:        "sd_snappy",      Some(29),  (0.0, 1.0, Lin);
    SdDecay:         "sd_decay",       Some(30),  (0.0, 1.0, Lin);
    RsLevel:         "rs_level",       Some(31),  (0.0, 4.0, Lin);
    RsTune:          "rs_tune",        Some(52),  (0.0, 1.0, Lin);
    CpLevel:         "cp_level",       Some(53),  (0.0, 4.0, Lin);
    CpDecay:         "cp_decay",       Some(54),  (0.0, 1.0, Lin);
    HhLevel:         "hh_level",       Some(55),  (0.0, 16.0, Lin);
    HhTune:          "hh_tune",        Some(56),  (0.0, 1.0, Lin);
    HhMetal:         "hh_metal",       Some(57),  (0.0, 1.0, Lin);
    ChDecay:         "ch_decay",       Some(58),  (0.0, 1.0, Lin);
    OhDecay:         "oh_decay",       Some(59),  (0.0, 1.0, Lin);
    DrumDrive:       "dr_drive",       Some(60),  (0.0, 1.0, Lin);
    DrumTone:        "dr_tone",        Some(61),  (0.0, 1.0, Lin);
    // The voice box (vox.rs). vox_level reaches 2: the band vocoder's
    // per-band tanh caps its own output (see vocoder.rs's gain-staging
    // contract), so headroom above unity is the only push a song can
    // give a vocoder chorus.
    VoxLevel:        "vox_level",      Some(12),  (0.0, 2.0, Lin);
    VoxDry:          "vox_dry",        Some(13),  (0.0, 1.0, Lin);
    // CC2 is the MIDI breath controller -- it belongs to the voice
    VoxBreath:       "vox_breath",     Some(2),   (0.0, 1.0, Lin);
    // Talker circuit only: 0 = reference-matched caricature, 1 = legible
    VoxClarity:      "vox_clarity",    None,      (0.0, 1.0, Lin);
    VoxVibrato:      "vox_vibrato",    Some(14),  (0.0, 1.0, Lin);
    // 0 TalkBox / 1 studio vocoder / 2 Talker (LPC) / 3 spectral
    VoxModeSel:      "vox_mode",       Some(15),  (0.0, 3.0, Step);
    VoxIntonation:   "vox_intonation", Some(16),  (0.0, 1.0, Lin);
    // The tape deck (sampler.rs): per-slot transport controls, routed to
    // a slot by the track's channel (global automation reaches all slots)
    SmpPitch:        "smp_pitch",      Some(9),   (-48.0, 48.0, Lin);
    SmpStart:        "smp_start",      Some(17),  (0.0, 1.0, Lin);
    SmpGain:         "smp_gain",       Some(8),   (0.0, 2.0, Lin);
    // CC10 is the standard pan, which here pans the sampler
    SmpPan:          "smp_pan",        Some(10),  (-1.0, 1.0, Lin);
    SmpAttack:       "smp_attack",     Some(18),  (0.001, 4.0, Log);
    SmpRelease:      "smp_release",    Some(19),  (0.003, 8.0, Log);
    SmpCutoff:       "smp_cutoff",     Some(3),   (60.0, 20000.0, Log);
    SmpRes:          "smp_res",        Some(4),   (0.0, 1.0, Lin);
    // The mixer desk (voice_manager::ChannelMix): every track owns a
    // strip. Channel-scoped: address them as `automate <track>.<param>`.
    // Linear: 0 mutes, 4 is +12 dB
    TrackGain:       "gain",           None,      (0.0, 4.0, Lin);
    TrackPan:        "pan",            None,      (-1.0, 1.0, Lin);
    // The strip's stereo image (inserts::Imager): 1 as it is, 0 mono,
    // 2 widest (a mono source too; the mono sum never changes)
    TrackStereo:     "stereo",         None,      (0.0, 2.0, Lin);
    ReverbSend:      "reverb_send",    None,      (0.0, 1.0, Lin);
    SpringSend:      "spring_send",    None,      (0.0, 1.0, Lin);
    ChorusSend:      "chorus_send",    None,      (0.0, 1.0, Lin);
    EchoSend:        "echo_send",      None,      (0.0, 1.0, Lin);
    DuckAmount:      "duck",           None,      (0.0, 1.0, Lin);
    DuckRelease:     "duck_release",   None,      (0.02, 2.0, Lin);
    // The duck envelope's attack (seconds to full depth; 0 = snap) and
    // hold (seconds at full depth before the release)
    DuckAttack:      "duck_attack",    None,      (0.0, 1.0, Lin);
    DuckHold:        "duck_hold",      None,      (0.0, 2.0, Lin);
    // A compressor on the track's own strip: threshold in dBFS, 0 = out.
    // The bus compressor glues the mix; this one shapes one part (a
    // drum loop) before it reaches the bus, the way a console channel does.
    TrackComp:       "comp",           None,      (-48.0, 0.0, Lin);
    // The tempo-synced volume shaper (`shape=` on the track line): how
    // far the curve pulls the strip down (0 = off, 1 = to silence), and
    // how long each step edge takes, seconds
    ShapeDepth:      "shape_depth",    None,      (0.0, 1.0, Lin);
    ShapeSmooth:     "shape_smooth",   None,      (0.0005, 0.05, Log);
    // The strip's drive stage (inserts.rs), before the fader: amount
    // (0 = out), the circuit (0 tanh, 1 hard clip, 2 foldback, 3 bitcrush,
    // 4 sample-rate reduce) and the wet/dry blend
    Dist:            "dist",           None,      (0.0, 1.0, Lin);
    DistMode:        "dist_mode",      None,      (0.0, 4.0, Step);
    DistMix:         "dist_mix",       None,      (0.0, 1.0, Lin);
    // The strip's three-band EQ, before the drive: gains in dB (0 = the
    // band is out), corners in Hz, the mid band's Q
    EqLow:           "eq_low",         None,      (-24.0, 24.0, Lin);
    EqLowFreq:       "eq_low_freq",    None,      (20.0, 1000.0, Log);
    EqMid:           "eq_mid",         None,      (-24.0, 24.0, Lin);
    EqMidFreq:       "eq_mid_freq",    None,      (100.0, 10000.0, Log);
    EqMidQ:          "eq_mid_q",       None,      (0.2, 10.0, Log);
    EqHigh:          "eq_high",        None,      (-24.0, 24.0, Lin);
    EqHighFreq:      "eq_high_freq",   None,      (1000.0, 20000.0, Log);
    // Strip resonant multimode filter (inserts.rs), after the drive:
    // 0 LP24, 1 BP24, 2 HP24, 3 LP12, 4 BP12, 5 HP12; cutoff Hz, Q, pre-drive
    // into resonant stage saturation (0 = linear) and wet/dry blend (default 1)
    FltMode:         "flt_mode",       None,      (0.0, 5.0, Step);
    FltCutoff:       "flt_cutoff",     None,      (20.0, 20000.0, Log);
    FltQ:            "flt_q",          None,      (0.5, 20.0, Log);
    FltDrive:        "flt_drive",      None,      (0.0, 1.0, Lin);
    FltMix:          "flt_mix",        None,      (0.0, 1.0, Lin);
    // Cross-track modulation (xmod.rs), on the strip of the track a
    // route drives, from the track its `fm_from=` (`filter_fm_from=`,
    // `ringmod_from=`, `feed_from=`) names: linear FM depth (the
    // frequency swings f0 (1 + fm m), m the source signal, 1 = 0 dBFS),
    // filter FM (cutoff octaves per unit m), the ring modulator (1 = the
    // carrier gone), and routed feedback: the feed's gain, its delay
    // (seconds), its lowpass (Hz) and its safety limiter's ceiling (dBFS)
    XFm:             "fm",             None,      (0.0, 16.0, Lin);
    XFilterFm:       "filter_fm",      None,      (-8.0, 8.0, Lin);
    XRing:           "ringmod",        None,      (0.0, 1.0, Lin);
    Feed:            "feed",           None,      (0.0, 2.0, Lin);
    FeedTime:        "feed_time",      None,      (0.0, 2.0, Lin);
    FeedTone:        "feed_tone",      None,      (20.0, 20000.0, Log);
    FeedLimit:       "feed_limit",     None,      (-24.0, 0.0, Lin);
    // The master bus's peak control (limiter.rs), after the width and
    // before the arrangement trim: clipper drive in dB (0 = out), limiter
    // threshold in dBFS (0 = out; the mix comes up by -threshold), the
    // shared ceiling in dBFS, and the limiter's release in seconds
    Clip:            "clip",           None,      (0.0, 24.0, Lin);
    Limit:           "limit",          None,      (-30.0, 0.0, Lin);
    LimitCeiling:    "limit_ceiling",  None,      (-12.0, 0.0, Lin);
    LimitRelease:    "limit_release",  None,      (0.005, 1.0, Log);
    // Global chorus insert mix override (the mode switch re-derives it)
    ChorusMix:       "chorus_mix",     None,      (0.0, 1.0, Lin);
    // The kick-bass voice (voice.rs): a pitch envelope fired by every
    // gate — the note starts `pitch_env` semitones from its own pitch
    // and lands on it after `pitch_env_time` s along `pitch_env_curve`
    // (0 straight, + dives early, - late); the tail holds the note.
    // `key_sync` restarts the oscillators on every gate. `shaper` drives
    // a waveshaper between the mixer and the ladder (dB, 0 = out;
    // `shaper_mode` 0 tanh, 1 hard clip, 2 sine fold), so the ladder
    // is the post-filter.
    PitchEnv:        "pitch_env",      None,      (-48.0, 96.0, Lin);
    PitchEnvTime:    "pitch_env_time", None,      (0.001, 4.0, Log);
    PitchEnvCurve:   "pitch_env_curve", None,     (-1.0, 1.0, Lin);
    KeySync:         "key_sync",       None,      (0.0, 1.0, Step);
    ShaperDrive:     "shaper",         None,      (0.0, 48.0, Lin);
    ShaperModeSel:   "shaper_mode",    None,      (0.0, 2.0, Step);
    // Walls and risers (sources.rs): seven detuned saws crossfaded over
    // oscillator 1, and each card's own filtered noise (cutoff Hz,
    // resonance, mode 0 lowpass / 1 bandpass / 2 highpass)
    Supersaw:        "supersaw",       None,      (0.0, 1.0, Lin);
    // Oscillator 1's level into the mixer (osc 2 and 3 have theirs);
    // 0 leaves a card to its noise oscillator, sub or other oscillators
    Osc1Level:       "osc1_level",     None,      (0.0, 1.0, Lin);
    SupersawDetune:  "supersaw_detune", None,     (0.0, 1.0, Lin);
    SupersawMix:     "supersaw_mix",   None,      (0.0, 1.0, Lin);
    NoiseOsc:        "noise_osc",      None,      (0.0, 1.0, Lin);
    NoiseCutoff:     "noise_cutoff",   None,      (20.0, 20000.0, Log);
    NoiseRes:        "noise_res",      None,      (0.0, 1.0, Lin);
    NoiseModeSel:    "noise_mode",     None,      (0.0, 2.0, Step);
    // The shape of a note bend (`C4:2>G3`): 0 straight, + early, - late
    BendCurve:       "bend_curve",     None,      (-1.0, 1.0, Lin);
    // The throat (sampler.rs, vox.rs): formants moved without moving the
    // pitch, in semitones, on a tape-deck slot or the voice box's voice;
    // and how much of each note's varispeed a slot's throat refuses
    // (1 = the recording's own formants at every key)
    SmpFormant:      "smp_formant",    None,      (-24.0, 24.0, Lin);
    SmpFormantKeep:  "smp_formant_keep", None,    (0.0, 1.0, Lin);
    VoxFormant:      "vox_formant",    None,      (-24.0, 24.0, Lin);
    // Glitch inserts (glitch.rs): a beat repeat of 1/N notes, a reverser
    // in 1/N-note slices (below 1 = off), and a tape stop over N beats
    // (0 = running). On one track's strip as `automate <track>.stutter`;
    // unscoped, across the whole mix bus.
    Stutter:         "stutter",        None,      (0.0, 64.0, Lin);
    Reverse:         "reverse",        None,      (0.0, 64.0, Lin);
    TapeStop:        "tape_stop",      None,      (0.0, 16.0, Lin);
    // ...and their shapes: a beat repeat that halves every N beats while
    // it runs (0 = it holds its division), and the tape stop's slowdown
    // curve, speed (1 - t/T)^C (1 = the constant rate)
    StutterHalve:    "stutter_halve",  None,      (0.0, 16.0, Lin);
    TapeStopCurve:   "tape_stop_curve", None,     (0.25, 4.0, Log);
    // The waveguide string (physical.rs, `track NAME string`): excitation
    // (0 pluck, 1 strike, 2 bow, 3 none: only the excite input), T60 of
    // the fundamental in seconds, high-partial damping (T60(f) = decay /
    // (1 + damp (f/f1 - 1))), stiffness as the inharmonicity coefficient B
    // (partial k at k f0 sqrt(1 + B k^2)), the pluck/hammer/bow point as a
    // fraction of the length from the bridge, plectrum/hammer hardness,
    // bow pressure, and how hard a note-off damps it
    StrExcite:       "str_excite",     None,      (0.0, 3.0, Step);
    StrDecay:        "str_decay",      None,      (0.05, 60.0, Log);
    StrDamp:         "str_damp",       None,      (0.0, 4.0, Lin);
    StrStiff:        "str_stiff",      None,      (0.0, 0.01, Lin);
    StrPos:          "str_pos",        None,      (0.01, 0.5, Lin);
    StrHard:         "str_hard",       None,      (0.0, 1.0, Lin);
    StrPressure:     "str_pressure",   None,      (0.0, 1.0, Lin);
    StrMute:         "str_mute",       None,      (0.0, 1.0, Lin);
    // The guitar (guitar/, `track NAME guitar`): the picking point as a
    // fraction of the scale from the saddle, plectrum 0 .. fingertip 1,
    // the edge the string slips off (0 hard: a plectrum's or a nail's ..
    // 1 a fingertip's flesh; unset, it follows the hand), palm mute,
    // string height times the setup's, seconds a strum takes across six
    // strings, the hands' scatter, vibrato rate in Hz, the longest a slide
    // takes to arrive (seconds; the hand's speed)
    GtrPos:          "gtr_pos",        None,      (0.03, 0.5, Lin);
    GtrFinger:       "gtr_finger",     None,      (0.0, 1.0, Lin);
    GtrEdge:         "gtr_edge",       None,      (0.0, 1.0, Lin);
    GtrPalm:         "gtr_palm",       None,      (0.0, 1.0, Lin);
    GtrAction:       "gtr_action",     None,      (0.2, 3.0, Log);
    GtrStrum:        "gtr_strum",      None,      (0.002, 0.2, Log);
    GtrHuman:        "gtr_human",      None,      (0.0, 2.0, Lin);
    GtrVibRate:      "gtr_vib_rate",   None,      (1.0, 12.0, Lin);
    // ...and the stroke's direction, degrees from the top's plane (+ a
    // free stroke pulling away from the top, - a rest stroke or slap
    // pushing into it; unset: from gtr_finger, -17 plectrum .. +43 finger)
    GtrAngle:        "gtr_angle",      None,      (-90.0, 90.0, Lin);
    // seconds the picking finger or thumb holds and loads the string
    // before it lets go (0: from gtr_finger, 1.5 ms plectrum .. 100 ms
    // fingertip): how fast the stroke is
    GtrPush:         "gtr_push",       None,      (0.0, 0.1, Lin);
    GtrLoss:         "gtr_loss",       None,      (0.0, 1.0, Lin);
    GtrSlide:        "gtr_slide",      None,      (0.005, 1.0, Log);
    // The violin (strings/violin.rs, `track NAME violin`): signed bow velocity
    // (m/s, + down-bow / - up-bow when automated), normal force (N), contact
    // point beta from bridge, vibrato depth (semitones), vibrato rate (Hz),
    // physical bridge mute, extra high-frequency loss, organic humanization
    VlnBow:          "vln_bow",        None,      (-1.5, 1.5, Lin);
    VlnForce:        "vln_force",      None,      (0.0, 4.0, Lin);
    VlnPos:          "vln_pos",        None,      (0.02, 0.35, Lin);
    VlnVib:          "vln_vib",        None,      (0.0, 1.5, Lin);
    VlnVibRate:      "vln_vib_rate",   None,      (1.0, 12.0, Lin);
    VlnMute:         "vln_mute",       None,      (0.0, 1.0, Lin);
    VlnLoss:         "vln_loss",       None,      (0.0, 1.0, Lin);
    VlnHuman:        "vln_human",      None,      (0.0, 2.0, Lin);
    // The piano (piano/, `track NAME piano`): felt hardness (0.5 as voiced),
    // lid and brightness (0.5 as built), the unisons' mistuning, sustain
    // pedal (0..1, the dampers brush the strings between), una corda, how
    // strongly undamped strings answer, action noise, stereo width,
    // microphone distance (0 inside the lid .. 1 in the room), every
    // ringing time scaled, the tuner's stretch (0 none .. 1 as tuned)
    PnoTone:         "pno_tone",       None,      (0.0, 1.0, Lin);
    PnoLid:          "pno_lid",        None,      (0.0, 1.0, Lin);
    PnoDetune:       "pno_detune",     None,      (0.0, 12.0, Lin);
    PnoPedal:        "pno_pedal",      None,      (0.0, 1.0, Lin);
    PnoCorda:        "pno_corda",      None,      (0.0, 1.0, Lin);
    PnoRes:          "pno_res",        None,      (0.0, 3.0, Lin);
    PnoNoise:        "pno_noise",      None,      (0.0, 4.0, Lin);
    PnoWidth:        "pno_width",      None,      (0.0, 2.0, Lin);
    PnoMic:          "pno_mic",        None,      (0.0, 1.0, Lin);
    PnoDecay:        "pno_decay",      None,      (0.1, 4.0, Log);
    PnoStretch:      "pno_stretch",    None,      (0.0, 2.0, Lin);
    // how loud the bow arm plays, whisper to full voice: speed, force and
    // contact point move together (0.75 leaves every note as written)
    VlnDyn:          "vln_dyn",        None,      (0.0, 1.0, Lin);
    // how much slurred notes slide into each other
    VlnPort:         "vln_port",       None,      (0.0, 1.0, Lin);
    // The modal bank (physical.rs, `track NAME modal=bell`): excitation
    // (0 strike, 1 noise burst, 2 noise bow, 3 none), every T60 scaled,
    // high modes damped (t60 / (1 + damp (ratio - 1))), inharmonic stretch
    // (ratio * (1 + stretch (ratio - 1))), gain tilt (ratio^(bright - 1)),
    // odd modes left and even right by spread, how many modes sound, strike
    // hardness, the noise burst's length, how hard a note-off damps it
    ModalExcite:     "modal_excite",   None,      (0.0, 3.0, Step);
    ModalDecay:      "modal_decay",    None,      (0.01, 20.0, Log);
    ModalDamp:       "modal_damp",     None,      (0.0, 4.0, Lin);
    ModalStretch:    "modal_stretch",  None,      (-0.5, 0.5, Lin);
    ModalBright:     "modal_bright",   None,      (-1.0, 2.0, Lin);
    ModalSpread:     "modal_spread",   None,      (0.0, 1.0, Lin);
    ModalModes:      "modal_modes",    None,      (1.0, 512.0, Step);
    ModalHard:       "modal_hard",     None,      (0.0, 1.0, Lin);
    ModalBurst:      "modal_burst",    None,      (0.001, 4.0, Log);
    ModalMute:       "modal_mute",     None,      (0.0, 1.0, Lin);
    ModalSeed:       "modal_seed",     None,      (0.0, 65535.0, Step);
    ModalDiffuse:    "modal_diffuse",  None,      (0.0, 1.0, Lin);
    // How hard an instrument's `excite=` track drives its body (linear)
    ExciteGain:      "excite_gain",    None,      (0.0, 16.0, Lin);
    // The granular engine (granular.rs): grains from a live capture
    // buffer, on one track's strip (`automate pad.gran`) or unscoped
    // across the mix bus. `gran` is the wet/dry blend (0 = out); grain
    // length in ms; grains a second; how far behind the live input they
    // read and the random spread around it (seconds); pitch and its
    // random spread (semitones); pan spread (0..1); the chance a grain
    // plays backwards; freeze (1 = stop recording); onset randomness
    // (0 = a clock, 1 = Poisson)
    Gran:            "gran",           None,      (0.0, 1.0, Lin);
    GranSize:        "gran_size",      None,      (2.0, 2000.0, Log);
    GranDensity:     "gran_density",   None,      (0.5, 500.0, Log);
    GranPos:         "gran_pos",       None,      (0.0, 10.0, Lin);
    GranSpray:       "gran_spray",     None,      (0.0, 10.0, Lin);
    GranPitch:       "gran_pitch",     None,      (-24.0, 24.0, Lin);
    GranPitchScatter: "gran_pitch_scatter", None, (0.0, 24.0, Lin);
    GranPanScatter:  "gran_pan_scatter", None,    (0.0, 1.0, Lin);
    GranReverse:     "gran_reverse",   None,      (0.0, 1.0, Lin);
    GranFreeze:      "gran_freeze",    None,      (0.0, 1.0, Step);
    GranJitter:      "gran_jitter",    None,      (0.0, 1.0, Lin);
    // A track's send into the granular send engine (a `grains` line for
    // its knobs), like echo_send: 0..1 of the strip's signal
    GranSend:        "gran_send",      None,      (0.0, 1.0, Lin);
    // Spectral inserts (spectral_fx.rs): one short-time FFT processor on
    // one track's strip (`automate pad.spec_freeze`) or unscoped across
    // the mix bus. Freeze (0..1: the frame caught as it left 0, against
    // the live one), blur (seconds each bin's level smears over), shift
    // (Hz added to every partial), pitch (semitones, time kept), morph
    // (0..1 toward the `spec_from=` track's spectrum), gate (keeps the
    // bins within this many dB of the loudest; 0 = out), tilt (dB per
    // octave about 1 kHz) and the wet/dry mix
    SpecFreeze:      "spec_freeze",    None,      (0.0, 1.0, Lin);
    SpecBlur:        "spec_blur",      None,      (0.0, 10.0, Lin);
    SpecShift:       "spec_shift",     None,      (-4000.0, 4000.0, Lin);
    SpecPitch:       "spec_pitch",     None,      (-24.0, 24.0, Lin);
    SpecMorph:       "spec_morph",     None,      (0.0, 1.0, Lin);
    SpecGate:        "spec_gate",      None,      (0.0, 96.0, Lin);
    SpecTilt:        "spec_tilt",      None,      (-12.0, 12.0, Lin);
    SpecMix:         "spec_mix",       None,      (0.0, 1.0, Lin);
    // Binaural placement (binaural.rs), on one track's strip in place of
    // its pan: azimuth (degrees: 0 ahead, 90 right, -90 left, 180
    // behind; past +-180 it keeps turning), elevation (degrees), distance
    // (m from the head's centre), orbit (degrees a second of continuous
    // turning), a cartesian offset (m: x right, y ahead, z up) for
    // straight paths, and doppler (0..1: how much of the travel time,
    // and the pitch bend it gives a moving source, is heard)
    Azimuth:         "azimuth",        None,      (-720.0, 720.0, Lin);
    Elevation:       "elevation",      None,      (-90.0, 90.0, Lin);
    Distance:        "distance",       None,      (0.15, 100.0, Log);
    Orbit:           "orbit",          None,      (-720.0, 720.0, Lin);
    PosX:            "pos_x",          None,      (-100.0, 100.0, Lin);
    PosY:            "pos_y",          None,      (-100.0, 100.0, Lin);
    PosZ:            "pos_z",          None,      (-100.0, 100.0, Lin);
    Doppler:         "doppler",        None,      (0.0, 1.0, Lin);
    // Bodies (body.rs): a track's strip (`body=glass`), or the mix bus
    // (a `body cathedral` line), heard inside a modelled object or room
    // through a convolution with its generated impulse response. Mix is
    // the wet share (1 = all inside the body, the default), morph runs
    // from the first body (0) to the second (`body=room..cathedral`, 1)
    BodyMix:         "body_mix",       None,      (0.0, 1.0, Lin);
    BodyMorph:       "body_morph",     None,      (0.0, 1.0, Lin);
    // The additive voice (additive.rs, `track NAME additive`): how many
    // partials sound, tilt (amp ratio^-tilt: 0 flat, 1 saw, 2 dark),
    // how far the even partials drop (1 leaves only the odd ones),
    // inharmonic stretch (ratio (1 + stretch (ratio - 1))), random detune
    // spread in cents, the comb through the spectrum (depth, cycles per
    // harmonic, phase in radians: move it to sweep), stereo fan width
    AddPartials:     "add_partials",   None,      (1.0, 512.0, Step);
    AddTilt:         "add_tilt",       None,      (-2.0, 4.0, Lin);
    AddOdd:          "add_odd",        None,      (0.0, 1.0, Lin);
    AddStretch:      "add_stretch",    None,      (-0.01, 0.05, Lin);
    AddSpread:       "add_spread",     None,      (0.0, 1200.0, Lin);
    AddCombDepth:    "add_comb_depth", None,      (0.0, 1.0, Lin);
    AddCombFreq:     "add_comb_freq",  None,      (0.0, 1.0, Lin);
    AddCombPhase:    "add_comb_phase", None,      (-10000.0, 10000.0, Lin);
    AddWidth:        "add_width",      None,      (-1.0, 1.0, Lin);
}

pub(crate) fn waveform_from_value(value: f32) -> Waveform {
    match value.round() as i32 {
        i32::MIN..=0 => Waveform::Sine,
        1 => Waveform::Square,
        2 => Waveform::Sawtooth,
        _ => Waveform::Triangle,
    }
}

impl Param {
    /// Look a parameter up by its MIDI CC (the chart lives in PARAM_DEFS).
    pub fn from_cc(cc: u8) -> Option<Param> {
        PARAM_DEFS
            .iter()
            .find(|d| d.cc == Some(cc))
            .map(|d| d.param)
    }

    /// Clamp a value to this parameter's documented range. Setters use
    /// this instead of hand-written bounds, so a setter clamp can never
    /// drift from the table (the vox_mode disease). Engine-safety limits
    /// that are DELIBERATELY wider than the musical range (detune,
    /// glide, pitch bend) keep their own literals, with a comment.
    pub fn clamp(self, v: f32) -> f32 {
        let (lo, hi, _) = self.range();
        v.clamp(lo, hi)
    }

    /// The span a knob sweeps: a MIDI controller, a plugin's host
    /// parameter, the app's panel. The table range, except the five 909
    /// voice levels: a song line reaches 4 (+12 dB, the desk channel's
    /// trim; the hats 16), while a knob turns the stock panel's 0..1, as it always has
    /// (CC 55 at full is hh_level 1, a saved plugin session holds its
    /// levels, a .mid file's level CCs render as they did).
    pub fn knob_range(self) -> (f32, f32, Curve) {
        match self {
            Param::BdLevel | Param::SdLevel | Param::RsLevel | Param::CpLevel | Param::HhLevel => {
                (0.0, 1.0, Curve::Lin)
            }
            // The card's ratio switch: three positions (2, 4, 10:1); a
            // song or patch writes the ratio itself (see `switch_value`)
            Param::CompRatio => (0.0, (crate::buscomp::RATIOS.len() - 1) as f32, Curve::Step),
            _ => self.range(),
        }
    }

    /// The engine value a panel or host switch position stands for: the
    /// position itself, except the compressor's ratio switch, whose
    /// positions are the ratios 2, 4 and 10.
    pub fn switch_value(self, index: f32) -> f32 {
        match self {
            Param::CompRatio => {
                let i = (index.round().max(0.0) as usize).min(crate::buscomp::RATIOS.len() - 1);
                crate::buscomp::RATIOS[i]
            }
            _ => index,
        }
    }

    /// The switch position showing an engine value (`switch_value`'s
    /// inverse; a ratio between positions shows the nearest).
    pub fn switch_index(self, value: f32) -> f32 {
        match self {
            Param::CompRatio => crate::buscomp::ratio_switch_index(value) as f32,
            _ => value,
        }
    }

    /// Map a normalized controller position (0..1) onto this parameter's
    /// knob span, honoring its curve.
    pub fn midi_value(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let (lo, hi, curve) = self.knob_range();
        match curve {
            Curve::Lin => lo + (hi - lo) * t,
            Curve::Log => lo * (hi / lo).powf(t),
            Curve::Step => self.switch_value((lo + (hi - lo) * t).round()),
        }
    }
}

impl Param {
    /// This parameter's setting in a snapshot, in the same units a song or
    /// patch line writes (selectors as their index). `None` = the value
    /// lives outside `ParamValues` (mixer strips, sampler slots, MIDI
    /// performance controls, the arrangement trim). Patch SAVE writes every
    /// `Some`, so a saved patch cannot leave a control behind; the sweep test
    /// drives every row through it.
    #[rustfmt::skip]
    pub fn read(self, v: &ParamValues) -> Option<f32> {
        Some(match self {
            Param::WaveformSel => v.waveform as u8 as f32,
            Param::Osc2Wave => v.osc2_wave as u8 as f32,
            Param::Osc3Wave => v.osc3_wave as u8 as f32,
            Param::CircuitSel => match v.circuit {
                crate::oscillator::CircuitModel::Moog => 0.0,
                crate::oscillator::CircuitModel::Arp => 1.0,
                crate::oscillator::CircuitModel::Digital => 2.0,
            },
            Param::SyncSel => if v.sync { 1.0 } else { 0.0 },
            Param::MonoSel => if v.mono { 1.0 } else { 0.0 },
            Param::ChorusModeSel => match v.chorus_mode {
                ChorusMode::Off => 0.0,
                ChorusMode::I => 1.0,
                ChorusMode::II => 2.0,
                ChorusMode::III => 3.0,
                ChorusMode::IV => 4.0,
            },
            Param::Volume => v.volume,
            Param::Detune => v.detune,
            Param::Cutoff => v.cutoff,
            Param::Resonance => v.resonance,
            Param::Drive => v.drive,
            Param::Saturation => v.saturation,
            Param::HpfCutoff => v.hpf_cutoff,
            Param::FuzzAmount => v.fuzz,
            Param::NoiseLevel => v.noise,
            Param::SpringWet => v.spring,
            Param::Glide => v.glide,
            Param::SubLevel => v.sub,
            Param::Osc2Pitch => v.osc2_pitch,
            Param::Osc2Level => v.osc2_level,
            Param::Osc3Pitch => v.osc3_pitch,
            Param::Osc3Level => v.osc3_level,
            Param::KeyTrack => v.key_track,
            Param::OscFm => v.osc_fm,
            Param::RingAmount => v.ring,
            Param::PulseWidth => v.pulse_width,
            Param::MixSaw => v.mix_saw,
            Param::MixPulse => v.mix_pulse,
            Param::MixTri => v.mix_tri,
            Param::MixSine => v.mix_sine,
            Param::UiOctave => v.ui_octave,
            Param::LfoRate => v.lfo_rate,
            Param::LfoShape => v.lfo_shape,
            Param::LfoPitch => v.lfo_pitch,
            Param::LfoFilter => v.lfo_filter,
            Param::LfoPwm => v.lfo_pwm,
            Param::Attack => v.attack,
            Param::Decay => v.decay,
            Param::Sustain => v.sustain,
            Param::Release => v.release,
            Param::FilterEnvAmount => v.filter_env_amount,
            Param::FilterAttack => v.filter_attack,
            Param::FilterDecay => v.filter_decay,
            Param::FilterSustain => v.filter_sustain,
            Param::FilterRelease => v.filter_release,
            Param::VelAmp => v.vel_amp,
            Param::VelFilter => v.vel_filter,
            Param::ReverbDecay => v.reverb_decay,
            Param::ReverbWet => v.reverb_wet,
            Param::ReverbTone => v.reverb_tone,
            Param::ReverbPre => v.reverb_pre,
            Param::ReverbLowcut => v.reverb_lowcut,
            Param::EchoWet => v.echo,
            Param::EchoTime => v.echo_time,
            Param::EchoFeedback => v.echo_feedback,
            Param::EchoTone => v.echo_tone,
            Param::EchoPingPong => v.echo_pingpong,
            Param::Unison => v.unison,
            Param::UnisonDetune => v.unison_detune,
            Param::Spread => v.spread,
            Param::SpreadMode => v.spread_mode,
            Param::SpreadCard => v.spread_card,
            Param::ChorusRate => v.chorus_rate,
            Param::ChorusDepth => v.chorus_depth,
            Param::ChorusHiss => v.chorus_hiss,
            Param::TapeWow => v.tape_wow,
            Param::TapeFlutter => v.tape_flutter,
            Param::TapeDrive => v.tape_drive,
            Param::TapeAge => v.tape_age,
            Param::CompIn => v.comp_in,
            Param::CompThreshold => v.comp_threshold,
            Param::CompRatio => v.comp_ratio,
            Param::CompAttack => v.comp_attack,
            Param::CompRelease => v.comp_release,
            Param::CompMakeup => v.comp_makeup,
            Param::CompMix => v.comp_mix,
            Param::CompScHpf => v.comp_sc_hpf,
            Param::BdLevel => v.bd_level,
            Param::BdTune => v.bd_tune,
            Param::BdAttack => v.bd_attack,
            Param::BdDecay => v.bd_decay,
            Param::BdSweep => v.bd_sweep,
            Param::BdSweepTime => v.bd_sweep_time,
            Param::BdSweepCurve => v.bd_sweep_curve,
            Param::BdDrive => v.bd_drive,
            Param::SdLevel => v.sd_level,
            Param::SdTune => v.sd_tune,
            Param::SdTone => v.sd_tone,
            Param::SdSnappy => v.sd_snappy,
            Param::SdDecay => v.sd_decay,
            Param::RsLevel => v.rs_level,
            Param::RsTune => v.rs_tune,
            Param::CpLevel => v.cp_level,
            Param::CpDecay => v.cp_decay,
            Param::HhLevel => v.hh_level,
            Param::HhTune => v.hh_tune,
            Param::HhMetal => v.hh_metal,
            Param::ChDecay => v.ch_decay,
            Param::OhDecay => v.oh_decay,
            Param::DrumDrive => v.dr_drive,
            Param::DrumTone => v.dr_tone,
            Param::VoxLevel => v.vox_level,
            Param::VoxDry => v.vox_dry,
            Param::VoxBreath => v.vox_breath,
            Param::VoxClarity => v.vox_clarity,
            Param::VoxVibrato => v.vox_vibrato,
            Param::VoxModeSel => v.vox_mode,
            Param::VoxIntonation => v.vox_intonation,
            Param::PitchEnv => v.pitch_env,
            Param::PitchEnvTime => v.pitch_env_time,
            Param::PitchEnvCurve => v.pitch_env_curve,
            Param::KeySync => v.key_sync,
            Param::ShaperDrive => v.shaper,
            Param::ShaperModeSel => v.shaper_mode,
            Param::Supersaw => v.supersaw,
            Param::Osc1Level => v.osc1_level,
            Param::SupersawDetune => v.supersaw_detune,
            Param::SupersawMix => v.supersaw_mix,
            Param::NoiseOsc => v.noise_osc,
            Param::NoiseCutoff => v.noise_cutoff,
            Param::NoiseRes => v.noise_res,
            Param::NoiseModeSel => v.noise_mode,
            Param::BendCurve => v.bend_curve,
            _ => return None,
        })
    }

    /// Look a parameter up by its song-file name (the table is PARAM_DEFS).
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        PARAM_DEFS.iter().find(|d| d.name == name).map(|d| d.param)
    }

    /// The song-file name of this parameter, from the same table.
    pub fn name(self) -> &'static str {
        PARAM_DEFS
            .iter()
            .find(|d| d.param == self)
            .map(|d| d.name)
            .unwrap_or("?")
    }

    pub(crate) fn apply(self, vm: &mut VoiceManager, value: f32) {
        match self {
            Param::Volume => vm.set_volume(value),
            Param::Output => vm.set_output(value),
            Param::Width => vm.set_width(value),
            Param::TrackGain
            | Param::TrackPan
            | Param::TrackStereo
            | Param::ReverbSend
            | Param::SpringSend
            | Param::ChorusSend
            | Param::EchoSend
            | Param::GranSend
            | Param::DuckAmount
            | Param::DuckRelease
            | Param::DuckAttack
            | Param::DuckHold
            | Param::TrackComp
            | Param::ShapeDepth
            | Param::ShapeSmooth
            | Param::Dist
            | Param::DistMode
            | Param::DistMix
            | Param::EqLow
            | Param::EqLowFreq
            | Param::EqMid
            | Param::EqMidFreq
            | Param::EqMidQ
            | Param::EqHigh
            | Param::EqHighFreq
            | Param::FltMode
            | Param::FltCutoff
            | Param::FltQ
            | Param::FltDrive
            | Param::FltMix
            | Param::XFm
            | Param::XFilterFm
            | Param::XRing
            | Param::Feed
            | Param::FeedTime
            | Param::FeedTone
            | Param::FeedLimit => vm.set_track_mix(0, self, value),
            Param::Clip => vm.set_master_clip(value),
            Param::Limit => vm.set_limit(value),
            Param::LimitCeiling => vm.set_limit_ceiling(value),
            Param::LimitRelease => vm.set_limit_release(value),
            // unscoped, the glitch inserts sit across the bus
            Param::Stutter
            | Param::Reverse
            | Param::TapeStop
            | Param::StutterHalve
            | Param::TapeStopCurve => vm.set_glitch(0, self, value),
            // ...and so does the granular engine
            Param::Gran
            | Param::GranSize
            | Param::GranDensity
            | Param::GranPos
            | Param::GranSpray
            | Param::GranPitch
            | Param::GranPitchScatter
            | Param::GranPanScatter
            | Param::GranReverse
            | Param::GranFreeze
            | Param::GranJitter => vm.set_granular(0, self, value),
            Param::SpecFreeze
            | Param::SpecBlur
            | Param::SpecShift
            | Param::SpecPitch
            | Param::SpecMorph
            | Param::SpecGate
            | Param::SpecTilt
            | Param::SpecMix => vm.set_spectral(0, self, value),
            // a placement belongs to one track; the parser refuses it
            // unscoped, and the bus has none
            Param::Azimuth
            | Param::Elevation
            | Param::Distance
            | Param::Orbit
            | Param::PosX
            | Param::PosY
            | Param::PosZ
            | Param::Doppler => {}
            Param::BodyMix | Param::BodyMorph => vm.set_body(0, self, value),
            Param::ChorusMix => vm.set_chorus_mix(value),
            Param::WaveformSel => vm.set_waveform(waveform_from_value(value)),
            Param::Detune => vm.set_detune(value),
            Param::Cutoff => vm.set_filter_cutoff(value),
            Param::Resonance => vm.set_filter_resonance(value),
            Param::Drive => vm.set_filter_drive(value),
            Param::Saturation => vm.set_filter_saturation(value),
            Param::Attack => vm.set_attack(value),
            Param::Decay => vm.set_decay(value),
            Param::Sustain => vm.set_sustain(value),
            Param::Release => vm.set_release(value),
            Param::HpfCutoff => vm.set_hpf_cutoff(value),
            Param::FuzzAmount => vm.set_fuzz(value),
            Param::NoiseLevel => vm.set_noise(value),
            Param::SpringWet => vm.set_spring(value),
            Param::Glide => vm.set_glide(value),
            Param::MonoSel => vm.set_mono(value.round() as i32 >= 1),
            Param::PitchShift => vm.set_pitch_shift(value),
            Param::SubLevel => vm.set_sub(value),
            Param::Osc2Wave => vm.set_osc_wave(1, waveform_from_value(value)),
            Param::Osc2Pitch => vm.set_osc_pitch(1, value),
            Param::Osc2Level => vm.set_osc_level(1, value),
            Param::Osc3Wave => vm.set_osc_wave(2, waveform_from_value(value)),
            Param::Osc3Pitch => vm.set_osc_pitch(2, value),
            Param::Osc3Level => vm.set_osc_level(2, value),
            Param::CircuitSel => vm.set_circuit(crate::oscillator::CircuitModel::from_value(value)),
            Param::KeyTrack => vm.set_key_track(value),
            Param::OscFm => vm.set_osc_fm(value),
            Param::SyncSel => vm.set_sync(value.round() as i32 >= 1),
            Param::RingAmount => vm.set_ring(value),
            Param::UiOctave => vm.set_ui_octave(value),
            Param::PitchBendSemis => vm.set_pitch_bend(value),
            Param::ModWheel => vm.set_mod_wheel(value.clamp(0.0, 1.0)),
            Param::SustainPedal => vm.set_sustain_pedal(value >= 0.5),
            Param::PulseWidth => vm.set_pulse_width(value),
            Param::MixSaw => vm.set_osc1_mix_component(0, value),
            Param::MixPulse => vm.set_osc1_mix_component(1, value),
            Param::MixTri => vm.set_osc1_mix_component(2, value),
            Param::MixSine => vm.set_osc1_mix_component(3, value),
            Param::LfoRate => vm.set_lfo_rate(value),
            Param::LfoShape => vm.set_lfo_shape(value),
            Param::LfoPitch => vm.set_lfo_pitch(value),
            Param::LfoFilter => vm.set_lfo_filter(value),
            Param::LfoPwm => vm.set_lfo_pwm(value),
            Param::FilterEnvAmount => vm.set_filter_env_amount(value),
            Param::FilterAttack => vm.set_filter_attack(value),
            Param::FilterDecay => vm.set_filter_decay(value),
            Param::FilterSustain => vm.set_filter_sustain(value),
            Param::FilterRelease => vm.set_filter_release(value),
            Param::VelAmp => vm.set_vel_amp(value),
            Param::VelFilter => vm.set_vel_filter(value),
            Param::ReverbDecay => vm.set_reverb_decay(value),
            Param::ReverbWet => vm.set_reverb_wet(value),
            Param::ReverbTone => vm.set_reverb_tone(value),
            Param::ReverbPre => vm.set_reverb_pre(value),
            Param::ReverbLowcut => vm.set_reverb_lowcut(value),
            Param::EchoWet => vm.set_echo(value),
            Param::EchoTime => vm.set_echo_time(value),
            Param::EchoFeedback => vm.set_echo_feedback(value),
            Param::EchoTone => vm.set_echo_tone(value),
            Param::EchoPingPong => vm.set_echo_pingpong(value),
            Param::Unison => vm.set_unison(value),
            Param::UnisonDetune => vm.set_unison_detune(value),
            Param::Spread => vm.set_spread(value),
            Param::SpreadMode => vm.set_spread_mode(value),
            Param::SpreadCard => vm.set_spread_card(value),
            Param::ChorusModeSel => {
                let mode = match value.round() as i32 {
                    i32::MIN..=0 => ChorusMode::Off,
                    1 => ChorusMode::I,
                    2 => ChorusMode::II,
                    3 => ChorusMode::III,
                    _ => ChorusMode::IV,
                };
                vm.set_chorus_mode(mode);
            }
            Param::ChorusRate => vm.set_chorus_rate(value),
            Param::ChorusDepth => vm.set_chorus_depth(value),
            Param::ChorusHiss => vm.set_chorus_hiss(value),
            Param::TapeWow => vm.set_tape_wow(value),
            Param::TapeFlutter => vm.set_tape_flutter(value),
            Param::TapeDrive => vm.set_tape_drive(value),
            Param::TapeAge => vm.set_tape_age(value),
            Param::CompIn => vm.set_comp_in(value),
            Param::CompThreshold => vm.set_comp_threshold(value),
            Param::CompRatio => vm.set_comp_ratio(value),
            Param::CompAttack => vm.set_comp_attack(value),
            Param::CompRelease => vm.set_comp_release(value),
            Param::CompMakeup => vm.set_comp_makeup(value),
            Param::CompMix => vm.set_comp_mix(value),
            Param::CompScHpf => vm.set_comp_sc_hpf(value),
            Param::BdLevel
            | Param::BdTune
            | Param::BdAttack
            | Param::BdDecay
            | Param::BdSweep
            | Param::BdSweepTime
            | Param::BdSweepCurve
            | Param::BdDrive
            | Param::SdLevel
            | Param::SdTune
            | Param::SdTone
            | Param::SdSnappy
            | Param::SdDecay
            | Param::RsLevel
            | Param::RsTune
            | Param::CpLevel
            | Param::CpDecay
            | Param::HhLevel
            | Param::HhTune
            | Param::HhMetal
            | Param::ChDecay
            | Param::OhDecay
            | Param::DrumDrive
            | Param::DrumTone => vm.set_drum_knob(self, value),
            Param::VoxLevel => vm.set_vox_level(value),
            Param::VoxDry => vm.set_vox_dry(value),
            Param::VoxBreath => vm.set_vox_breath(value),
            Param::VoxClarity => vm.set_vox_clarity(value),
            Param::VoxVibrato => vm.set_vox_vibrato(value),
            Param::VoxModeSel => vm.set_vox_mode(value),
            Param::VoxIntonation => vm.set_vox_intonation(value),
            Param::VoxFormant => vm.set_vox_formant(value),
            // Un-addressed sampler automation reaches every slot (the
            // per-track path routes by channel before it gets here)
            Param::SmpPitch
            | Param::SmpStart
            | Param::SmpGain
            | Param::SmpPan
            | Param::SmpAttack
            | Param::SmpRelease
            | Param::SmpCutoff
            | Param::SmpRes
            | Param::SmpFormant
            | Param::SmpFormantKeep => vm.set_sampler_all(self, value),
            Param::PitchEnv
            | Param::PitchEnvTime
            | Param::PitchEnvCurve
            | Param::KeySync
            | Param::ShaperDrive
            | Param::ShaperModeSel
            | Param::Supersaw
            | Param::Osc1Level
            | Param::SupersawDetune
            | Param::SupersawMix
            | Param::NoiseOsc
            | Param::NoiseCutoff
            | Param::NoiseRes
            | Param::NoiseModeSel
            | Param::BendCurve => vm.set_source_param(self, value),
            // Un-addressed, an instrument knob turns every instrument
            // that has it (a track prefix routes by channel first)
            Param::StrExcite
            | Param::StrDecay
            | Param::StrDamp
            | Param::StrStiff
            | Param::StrPos
            | Param::StrHard
            | Param::StrPressure
            | Param::StrMute
            | Param::ModalExcite
            | Param::ModalDecay
            | Param::ModalDamp
            | Param::ModalStretch
            | Param::ModalBright
            | Param::ModalSpread
            | Param::ModalModes
            | Param::ModalHard
            | Param::ModalBurst
            | Param::ModalMute
            | Param::ModalSeed
            | Param::ModalDiffuse
            | Param::ExciteGain
            | Param::AddPartials
            | Param::AddTilt
            | Param::AddOdd
            | Param::AddStretch
            | Param::AddSpread
            | Param::AddCombDepth
            | Param::AddCombFreq
            | Param::AddCombPhase
            | Param::AddWidth
            | Param::GtrPos
            | Param::GtrFinger
            | Param::GtrEdge
            | Param::GtrPalm
            | Param::GtrAction
            | Param::GtrStrum
            | Param::GtrHuman
            | Param::GtrVibRate
            | Param::GtrAngle
            | Param::GtrLoss
            | Param::GtrPush
            | Param::GtrSlide
            | Param::VlnBow
            | Param::VlnForce
            | Param::VlnPos
            | Param::VlnVib
            | Param::VlnVibRate
            | Param::VlnMute
            | Param::VlnLoss
            | Param::VlnHuman
            | Param::PnoTone
            | Param::PnoLid
            | Param::PnoDetune
            | Param::PnoPedal
            | Param::PnoCorda
            | Param::PnoRes
            | Param::PnoNoise
            | Param::PnoWidth
            | Param::PnoMic
            | Param::PnoDecay
            | Param::PnoStretch
            | Param::VlnDyn
            | Param::VlnPort => vm.set_instrument_all(self, value),
        }
    }

    /// Whether automation addressed to one track's channel lands on that
    /// track alone. Voice-level controls live in the channel's snapshot
    /// and strip controls on its desk strip; the tape deck's transport
    /// routes to its slot, and the 909 board and the voice box are whole
    /// instruments owned by their one track. Everything else -- the
    /// shared noise generator, the reverb, spring, chorus and tape, the
    /// master volume, the performance controllers -- is one circuit under
    /// every track, and `set_channel_param` hands it to the global path,
    /// so `automate buzz.noise` used to noise up the whole mix.
    pub(crate) fn reaches_track(self, channel: u16) -> bool {
        use Param as P;
        let glitch = matches!(
            self,
            P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve
        );
        // `bus mix` rides the finished mix: its fader, duck, shaper and
        // the bus glitch; a group bus is a strip and nothing else
        if channel == crate::voice_manager::MIX_CHANNEL {
            return glitch
                || matches!(
                    self,
                    P::TrackGain
                        | P::DuckAmount
                        | P::DuckRelease
                        | P::DuckAttack
                        | P::DuckHold
                        | P::ShapeDepth
                        | P::ShapeSmooth
                );
        }
        if crate::voice_manager::bus_for_channel(channel).is_some() {
            return glitch || self.is_strip() || self.is_strip_comp_knob();
        }
        if self.apply_to_params(&mut ParamValues::default(), self.range().0) {
            return true;
        }
        if self.is_strip() || self.is_strip_comp_knob() || self.is_strip_insert() {
            return true;
        }
        match self {
            P::Stutter | P::Reverse | P::TapeStop | P::StutterHalve | P::TapeStopCurve => true,
            P::SmpPitch
            | P::SmpStart
            | P::SmpGain
            | P::SmpPan
            | P::SmpAttack
            | P::SmpRelease
            | P::SmpCutoff
            | P::SmpRes
            | P::SmpFormant
            | P::SmpFormantKeep => crate::sampler::slot_for_channel(channel).is_some(),
            P::BdLevel
            | P::BdTune
            | P::BdAttack
            | P::BdDecay
            | P::BdSweep
            | P::BdSweepTime
            | P::BdSweepCurve
            | P::BdDrive
            | P::SdLevel
            | P::SdTune
            | P::SdTone
            | P::SdSnappy
            | P::SdDecay
            | P::RsLevel
            | P::RsTune
            | P::CpLevel
            | P::CpDecay
            | P::HhLevel
            | P::HhTune
            | P::HhMetal
            | P::ChDecay
            | P::OhDecay
            | P::DrumDrive
            | P::DrumTone => crate::drums::kit_for_channel(channel).is_some(),
            P::VoxLevel
            | P::VoxDry
            | P::VoxBreath
            | P::VoxClarity
            | P::VoxVibrato
            | P::VoxModeSel
            | P::VoxIntonation
            | P::VoxFormant => channel == crate::vox::VOX_CHANNEL,
            _ if crate::physical::is_instrument_param(self) => {
                crate::physical::instrument_for_channel(channel).is_some()
            }
            _ => false,
        }
    }

    /// A control on a track's own mixer strip (voice_manager::ChannelMix):
    /// a track-line option (`gain=0.8`) and a scoped lane
    /// (`automate lead.gain`). Unscoped, it turns the panel channel's strip.
    pub(crate) fn is_strip(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::TrackGain
                | P::TrackPan
                | P::TrackStereo
                | P::ReverbSend
                | P::SpringSend
                | P::ChorusSend
                | P::EchoSend
                | P::GranSend
                | P::DuckAmount
                | P::DuckRelease
                | P::DuckAttack
                | P::DuckHold
                | P::TrackComp
                | P::ShapeDepth
                | P::ShapeSmooth
                | P::Dist
                | P::DistMode
                | P::DistMix
                | P::EqLow
                | P::EqLowFreq
                | P::EqMid
                | P::EqMidFreq
                | P::EqMidQ
                | P::EqHigh
                | P::EqHighFreq
                | P::FltMode
                | P::FltCutoff
                | P::FltQ
                | P::FltDrive
                | P::FltMix
                | P::XFm
                | P::XFilterFm
                | P::XRing
                | P::Feed
                | P::FeedTime
                | P::FeedTone
                | P::FeedLimit
        )
    }

    /// The granular engine's knobs (granular.rs).
    pub(crate) fn is_granular(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::Gran
                | P::GranSize
                | P::GranDensity
                | P::GranPos
                | P::GranSpray
                | P::GranPitch
                | P::GranPitchScatter
                | P::GranPanScatter
                | P::GranReverse
                | P::GranFreeze
                | P::GranJitter
        )
    }

    /// An insert a track's strip builds when a song first touches it (or
    /// that sits across the mix bus, unscoped): a track-line option
    /// (`gran=0.5`) and a scoped lane (`automate pad.gran`) alike.
    pub(crate) fn is_strip_insert(self) -> bool {
        self.is_granular() || self.is_spectral() || self.is_binaural() || self.is_body()
    }

    /// A body's controls (body.rs): on a track with `body=`, or unscoped
    /// on the bus's `body` line.
    pub(crate) fn is_body(self) -> bool {
        matches!(self, Param::BodyMix | Param::BodyMorph)
    }

    /// The binaural placement's controls (binaural.rs): one track's own.
    pub(crate) fn is_binaural(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::Azimuth
                | P::Elevation
                | P::Distance
                | P::Orbit
                | P::PosX
                | P::PosY
                | P::PosZ
                | P::Doppler
        )
    }

    /// The spectral inserts' knobs (spectral_fx.rs).
    pub(crate) fn is_spectral(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::SpecFreeze
                | P::SpecBlur
                | P::SpecShift
                | P::SpecPitch
                | P::SpecMorph
                | P::SpecGate
                | P::SpecTilt
                | P::SpecMix
        )
    }

    /// The bus compressor's knobs. Unscoped they turn the mix-bus
    /// compressor; scoped to a track (`automate drums.comp_ratio`, or
    /// `comp_ratio=` on its track line) they turn that track's strip
    /// compressor, the one `comp=` puts in.
    pub(crate) fn is_strip_comp_knob(self) -> bool {
        use Param as P;
        matches!(
            self,
            P::CompThreshold
                | P::CompRatio
                | P::CompAttack
                | P::CompRelease
                | P::CompMakeup
                | P::CompMix
                | P::CompScHpf
        )
    }

    /// The values the engine takes for this parameter: the table range,
    /// except where an engine-safety limit is deliberately wider (see
    /// `clamp`). The song parser clamps to this and warns when it must.
    pub fn accepts(self) -> (f32, f32) {
        match self {
            Param::Detune => (0.0, 50.0),
            Param::Glide => (0.0, 5.0),
            Param::PitchBendSemis => (-24.0, 24.0),
            _ => {
                let (lo, hi, _) = self.range();
                (lo, hi)
            }
        }
    }

    /// Write a VOICE-LEVEL parameter into a snapshot (per-track patches).
    /// Returns false for master effects, noise, volume and performance
    /// controllers. Oscillator/filter/envelope controls and the track's
    /// own LFO live in this snapshot.
    pub(crate) fn apply_to_params(self, p: &mut ParamValues, value: f32) -> bool {
        match self {
            Param::WaveformSel => {
                // Same macro semantics as the live panel: `waveform` sets
                // all three oscillators; per-osc lines override after it
                let w = waveform_from_value(value);
                p.waveform = w;
                p.osc2_wave = w;
                p.osc3_wave = w;
            }
            Param::Detune => p.detune = value,
            Param::Cutoff => p.cutoff = value,
            Param::Resonance => p.resonance = value,
            Param::Drive => p.drive = value,
            Param::Saturation => p.saturation = value,
            Param::Attack => p.attack = value,
            Param::Decay => p.decay = value,
            Param::Sustain => p.sustain = value,
            Param::Release => p.release = value,
            Param::HpfCutoff => p.hpf_cutoff = value,
            Param::Glide => p.glide = value.clamp(0.0, 5.0),
            Param::PitchShift => p.pitch_shift = self.clamp(value),
            Param::SubLevel => p.sub = value,
            Param::Osc2Wave => p.osc2_wave = waveform_from_value(value),
            Param::Osc2Pitch => p.osc2_pitch = value,
            Param::Osc2Level => p.osc2_level = value,
            Param::Osc3Wave => p.osc3_wave = waveform_from_value(value),
            Param::Osc3Pitch => p.osc3_pitch = value,
            Param::Osc3Level => p.osc3_level = value,
            Param::CircuitSel => p.circuit = crate::oscillator::CircuitModel::from_value(value),
            Param::KeyTrack => p.key_track = value,
            Param::OscFm => p.osc_fm = value,
            Param::SyncSel => p.sync = value.round() as i32 >= 1,
            Param::RingAmount => p.ring = value,
            Param::PulseWidth => p.pulse_width = value.clamp(0.05, 0.95),
            Param::MixSaw => p.mix_saw = value.clamp(0.0, 1.0),
            Param::MixPulse => p.mix_pulse = value.clamp(0.0, 1.0),
            Param::MixTri => p.mix_tri = value.clamp(0.0, 1.0),
            Param::MixSine => p.mix_sine = value.clamp(0.0, 1.0),
            Param::LfoRate => p.lfo_rate = value,
            Param::LfoShape => p.lfo_shape = value,
            Param::LfoPitch => p.lfo_pitch = value,
            Param::LfoFilter => p.lfo_filter = value,
            Param::LfoPwm => p.lfo_pwm = value,
            Param::FilterEnvAmount => p.filter_env_amount = value,
            Param::FilterAttack => p.filter_attack = value,
            Param::FilterDecay => p.filter_decay = value,
            Param::FilterSustain => p.filter_sustain = value,
            Param::FilterRelease => p.filter_release = value,
            Param::VelAmp => p.vel_amp = value,
            Param::VelFilter => p.vel_filter = value,
            // Mono is voice-level: it is how THIS track's notes claim cards
            Param::MonoSel => p.mono = value.round() as i32 >= 1,
            // Unison is voice-level: it decides how many cards THIS track's
            // notes claim, so it must live in the per-channel snapshot, not
            // the shared bus.
            Param::Unison => p.unison = value,
            Param::UnisonDetune => p.unison_detune = value,
            // Spread is voice-level too: where THIS track's notes sit
            Param::Spread => p.spread = value,
            Param::SpreadMode => p.spread_mode = self.clamp(value).round(),
            Param::SpreadCard => p.spread_card = self.clamp(value).round(),
            // The kick-bass, wall and riser controls are the card's own
            Param::PitchEnv => p.pitch_env = self.clamp(value),
            Param::PitchEnvTime => p.pitch_env_time = self.clamp(value),
            Param::PitchEnvCurve => p.pitch_env_curve = self.clamp(value),
            Param::KeySync => p.key_sync = self.clamp(value).round(),
            Param::ShaperDrive => p.shaper = self.clamp(value),
            Param::ShaperModeSel => p.shaper_mode = self.clamp(value).round(),
            Param::Supersaw => p.supersaw = self.clamp(value),
            Param::Osc1Level => p.osc1_level = self.clamp(value),
            Param::SupersawDetune => p.supersaw_detune = self.clamp(value),
            Param::SupersawMix => p.supersaw_mix = self.clamp(value),
            Param::NoiseOsc => p.noise_osc = self.clamp(value),
            Param::NoiseCutoff => p.noise_cutoff = self.clamp(value),
            Param::NoiseRes => p.noise_res = self.clamp(value),
            Param::NoiseModeSel => p.noise_mode = self.clamp(value).round(),
            Param::BendCurve => p.bend_curve = self.clamp(value),
            _ => return false,
        }
        true
    }
}

/// Every number in song and patch text must be finite. Rust's float
/// parser also accepts `nan`, `inf` and `infinity`, and those sail past the
/// range checks (every comparison with NaN is false; `clamp` passes NaN
/// through): `C4:inf` sized the tempo map past memory and panicked, `bpm
/// nan` timed every event at NaN, and a NaN cutoff poisons a recursive
/// filter for good.
pub(crate) trait ParseFinite {
    fn parse_finite<T: std::str::FromStr + Copy + Into<f64>>(&self) -> Result<T, ()>;
}

impl ParseFinite for str {
    fn parse_finite<T: std::str::FromStr + Copy + Into<f64>>(&self) -> Result<T, ()> {
        match self.parse::<T>() {
            Ok(v) if v.into().is_finite() => Ok(v),
            _ => Err(()),
        }
    }
}

/// Parse patch-file text (`param value` lines) into a parameter snapshot.
/// Bus-level lines are ignored — a channel patch describes a voice, not
/// the shared effects.
pub fn params_from_patch(text: &str) -> Result<ParamValues, String> {
    let mut p = ParamValues::neutral();
    for (param, value) in patch_lines(text)? {
        param.apply_to_params(&mut p, value);
    }
    Ok(p)
}

/// Every `name value` line of a patch, parsed and in file order — both
/// halves: the voice lines a snapshot keeps and the bus lines it does not.
pub(crate) fn patch_lines(text: &str) -> Result<Vec<(Param, f32)>, String> {
    let mut lines = Vec::new();
    for (no, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let name = it.next().unwrap();
        let value: f32 = it
            .next()
            .ok_or_else(|| format!("patch line {}: '{}' has no value", no + 1, name))?
            .parse_finite()
            .map_err(|_| format!("patch line {}: bad value for '{}'", no + 1, name))?;
        let param = Param::from_name(name)
            .ok_or_else(|| format!("patch line {}: unknown parameter '{}'", no + 1, name))?;
        lines.push((param, value));
    }
    Ok(lines)
}

#[derive(Clone, Copy, Debug)]
enum Shape {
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

    fn interpolate(self, from: f32, to: f32, t: f32) -> f32 {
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
    /// the pitch the onset approaches; the note-on holds the nucleus.
    VoxLead {
        syl: crate::vox::Syllable,
        note: u8,
        velocity: f32,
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
    /// The song's beat clock: at this event the song is at `beat`, moving
    /// at `bpm` until the next one. Only songs whose strips ride the beat
    /// (`shape=`) carry these: one at the downbeat, then one wherever the
    /// tempo lane moves.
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
            | EventKind::Guitar { channel: c, .. }
            | EventKind::Violin { channel: c, .. } => c == channel,
            EventKind::Param { channel: c, .. } => c == channel || c == 0,
            EventKind::Clock { .. } => true,
            EventKind::VoxLead { .. } | EventKind::DuckHit { .. } | EventKind::SliceOn { .. } => false,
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
                    || !(param.is_strip()
                        || param.is_strip_insert()
                        || param.is_strip_comp_knob()
                        || matches!(
                            param,
                            Param::Stutter
                                | Param::Reverse
                                | Param::TapeStop
                                | Param::StutterHalve
                                | Param::TapeStopCurve
                        ))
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
pub struct Song {
    pub events: Vec<SongEvent>,
    /// Exact offline-render allowance after the last event.
    pub tail_seconds: f64,
    pub channels: Vec<ParamValues>,
    /// A recorded vocoder modulator (`wav=` on a vox track): mono samples
    /// and their source rate, resampled by the engine on registration.
    pub vox_wav: Option<(Vec<f32>, u32)>,
    /// The performance pitch line (`pitch=` on a vox track): MIDI note
    /// numbers in a float32 wav, on the modulator's clock.
    pub vox_pitch: Option<(Vec<f32>, u32)>,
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
}

/// A song's time map as a renderer needs it after parsing.
#[derive(Clone, Default)]
pub struct SongClock {
    /// `section` lines: name -> (first beat, end beat).
    pub sections: std::collections::HashMap<String, (f64, f64)>,
    /// `meter` lines: where bar `m17` starts.
    pub bars: crate::bars::Bars,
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
#[derive(Default)]
pub struct SongMix {
    /// `duck_from=`: (keyed strip's channel, its key).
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
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read song file '{}': {}", path, e))?;
    let song = parse_song(&text)?;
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

/// The text of `patches/NAME.patch`.
pub(crate) fn read_patch_file(name: &str) -> Result<String, String> {
    let path = format!("patches/{}.patch", name);
    std::fs::read_to_string(&path).map_err(|e| format!("patch '{}': {}", path, e))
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
        &EventKind::Param {
            param,
            value,
            channel,
        } => vm.set_channel_param(channel, param, value),
        EventKind::VoxLead {
            syl,
            note,
            velocity,
        } => vm.vox_speak(syl, *note, *velocity),
        &EventKind::Bend {
            note,
            channel,
            semitones,
            seconds,
        } => vm.bend_note(channel, note, semitones, seconds as f32),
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
    Master,
}

fn register_channels(vm: &mut VoiceManager, song: &Song) {
    register_part(vm, song, Part::Whole)
}

pub(crate) fn register_part(vm: &mut VoiceManager, song: &Song, part: Part) {
    use crate::granular::GRAN_SEND_CHANNEL;
    for (i, p) in song.channels.iter().enumerate() {
        vm.set_channel_params((i + 1) as u16, *p);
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
        Part::Master => matches!(channel, 0 | GRAN_SEND_CHANNEL),
        _ => !matches!(channel, 0 | GRAN_SEND_CHANNEL),
    };
    // A song that never speaks does without the voice box (in its default
    // circuit, whose silence is zeros)
    if !matches!(part, Part::Master)
        && !song.lead.iter().chain(&song.events).any(|e| match e.kind {
            EventKind::VoxLead { .. } => true,
            EventKind::NoteOn { channel, .. } => channel == crate::vox::VOX_CHANNEL,
            EventKind::Param { param, .. } => param == Param::VoxModeSel,
            _ => false,
        })
    {
        vm.leave_out_vox();
    }
    // Every kit track's board exists from the first sample, as board 0
    // always has, so unscoped drum automation at beat 0 reaches them all
    if !matches!(part, Part::Master) {
        for &(_, channel) in &song.tracks {
            vm.add_kit(channel);
        }
    }
    // A throat lane on the voice box or a slot needs its recording's
    // glottal epochs, found once here rather than mid-song
    let throat_lane = |on: &dyn Fn(Param, u16) -> bool| {
        song.events.iter().any(|e| match e.kind {
            EventKind::Param { param, channel, .. } => on(param, channel),
            _ => false,
        })
    };
    // A granular strip (or the bus engine) records from the downbeat, so
    // its buffer already holds the track when the first grain starts
    let mut gran_channels: Vec<u16> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param, channel, .. } if param.is_granular() => Some(channel),
            _ => None,
        })
        .collect();
    // ...and a track sending to the granular send builds the send engine
    if song.events.iter().any(|e| {
        matches!(e.kind, EventKind::Param { param: Param::GranSend, value, .. } if value > 0.0)
    }) {
        gran_channels.push(crate::granular::GRAN_SEND_CHANNEL);
    }
    gran_channels.sort_unstable();
    gran_channels.dedup();
    for channel in gran_channels.into_iter().filter(|&c| ours(c)) {
        vm.arm_granular(channel);
    }
    for (channel, set) in song.mix.gran_pitches.iter().filter(|g| ours(g.0)) {
        vm.set_gran_pitches(*channel, set);
    }
    // A spectral insert delays its track by a frame: built at the
    // downbeat, the delay is there from the first sample, never mid-song
    let mut spec_channels: Vec<u16> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param, channel, .. } if param.is_spectral() => Some(channel),
            _ => None,
        })
        .collect();
    spec_channels.sort_unstable();
    spec_channels.dedup();
    for channel in spec_channels.into_iter().filter(|&c| ours(c)) {
        vm.arm_spectral(channel);
    }
    if !matches!(part, Part::Master) {
        for &(channel, source) in &song.mix.spec_sources {
            vm.set_spec_source(channel, source);
        }
    }
    // Every body (and every body a morph passes through) is generated
    // here, before the first sample
    for &(channel, a, b) in song.mix.bodies.iter().filter(|b| ours(b.0)) {
        vm.arm_body(channel, a, b);
    }
    // A song that limits or clips anywhere runs the master peak control
    // from its downbeat (see VoiceManager::arm_master_peak)
    if song.events.iter().any(|e| {
        matches!(e.kind, EventKind::Param { param: Param::Limit, value, .. } if value < 0.0)
            || matches!(e.kind, EventKind::Param { param: Param::Clip, value, .. } if value > 0.0)
    }) {
        vm.arm_master_peak();
    }
    if matches!(part, Part::Master) {
        return;
    }
    // (needs its recording's glottal epochs, as a slot does below)
    if throat_lane(&|p, _| p == Param::VoxFormant) {
        vm.vox.prepare_formant();
    }
    // A placed track is binaural from the downbeat: its pan never gives
    // way to the head mid-song
    let mut placed: Vec<u16> = song
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Param { param, channel, .. } if param.is_binaural() => Some(channel),
            _ => None,
        })
        .collect();
    placed.sort_unstable();
    placed.dedup();
    for channel in placed {
        vm.arm_binaural(channel);
    }
    if let Some((samples, rate)) = &song.vox_wav {
        vm.set_vox_wav(samples, *rate);
    }
    if let Some((samples, rate)) = &song.vox_pitch {
        vm.set_vox_pitch(samples, *rate);
    }
    for (i, slot) in song.samplers.iter().enumerate() {
        let mut slot = slot.clone();
        let ch = crate::sampler::SAMPLER_CHANNEL_BASE + i as u16;
        slot.cfg.formant |= throat_lane(&|p, c| {
            matches!(p, Param::SmpFormant | Param::SmpFormantKeep) && (c == ch || c == 0)
        });
        vm.set_sampler_slot(i, slot);
    }
    for (i, spec) in song.instruments.iter().enumerate() {
        match part {
            Part::Desk { ahead } if ahead.contains(&i) => vm.set_ahead(i),
            _ => vm.set_instrument(i, spec),
        }
    }
    for (bus, members) in &song.mix.buses {
        vm.set_bus(*bus, members);
    }
    for &(channel, key) in &song.mix.duck_keys {
        vm.set_duck_key(channel, key);
    }
    for &channel in &song.mix.duck_lists {
        vm.set_duck_listed(channel);
    }
    for (channel, shaper) in &song.mix.shapers {
        vm.set_shaper(*channel, shaper.clone());
    }
    for &route in &song.mix.routes {
        vm.add_route(route);
    }
}

/// Run the recordings (tape deck, voice box) alone through a cut song's
/// lead (`Song::lead`), so each is where it would be when the song starts.
pub(crate) fn lead_in(vm: &mut VoiceManager, song: &Song, sample_rate: f64) {
    let mut next = 0;
    for frame in 0..(song.lead_s * sample_rate).round() as usize {
        let t = frame as f64 / sample_rate;
        while next < song.lead.len() && song.lead[next].time <= t {
            dispatch(vm, &song.lead[next].kind);
            next += 1;
        }
        vm.run_recordings();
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

/// How many frames `song` plays, tail included.
pub(crate) fn offline_frames(song: &Song, sample_rate: f32) -> usize {
    let end = song.events.iter().map(SongEvent::at).fold(0.0, f64::max) + song.tail_seconds;
    (end * sample_rate as f64) as usize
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
        let pipe = crate::pipeline::Pipeline::new(song, sample_rate, total, threads, solo, None, card_lanes());
        OfflineEngine::Threads(pipe, [Vec::new()], 0)
    } else {
        let mut vm = VoiceManager::new(sample_rate, OFFLINE_CARDS);
        match solo {
            Some(set) => vm.set_solo_set(set),
            None => vm.set_solo(None),
        }
        vm.warm_up();
        register_channels(&mut vm, song);
        lead_in(&mut vm, song, sample_rate as f64);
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

/// The silence before a live song's downbeat, seconds: the audio stream and
/// the window settle in it.
const LEAD_IN_S: f64 = 1.2;

/// A song on the live engine. The audio callback steps it, so every event
/// lands on its own sample as in a bounce. (A thread sleeping from event to
/// event could only reach the engine between callbacks: the whole song came
/// out quantized to the device's buffer, plus the scheduler's lateness.)
pub struct Player {
    events: Vec<SongEvent>,
    next_event: usize,
    lead_in: u64,
    frame: u64,
    sample_rate: f64,
}

impl Player {
    /// Set `vm` up for `song`. The heavy work (instruments, reels, bodies)
    /// happens here, so call it before the audio stream starts.
    pub fn new(vm: &mut VoiceManager, song: Song) -> Self {
        register_channels(vm, &song);
        let sample_rate = vm.sample_rate() as f64;
        Player {
            events: song.events,
            next_event: 0,
            lead_in: (LEAD_IN_S * sample_rate) as u64,
            frame: 0,
            sample_rate,
        }
    }

    /// Send `vm` what is due before its next sample.
    #[inline]
    pub fn step(&mut self, vm: &mut VoiceManager) {
        if self.lead_in > 0 {
            self.lead_in -= 1;
            return;
        }
        let t = self.frame as f64 / self.sample_rate;
        while let Some(event) = self.events.get(self.next_event).filter(|e| e.time <= t) {
            dispatch(vm, &event.kind);
            self.next_event += 1;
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
const DIRECTIVES: &[&str] = &[
    "automate", "body", "bounce", "bpm", "bus", "gate", "grains", "gran_pitches", "meter", "modes",
    "partials", "phrase", "recording_chain", "section", "set", "tail", "track", "tune", "tuning",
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

fn parse_song(text: &str) -> Result<Song, String> {
    let mut song = parse_song_gens(text)?;
    crate::tune::resolve(&mut song)?;
    resolve_bounces(&mut song)?;
    Ok(song)
}

fn parse_song_gens(text: &str) -> Result<Song, String> {
    if !text.contains('{') {
        return parse_song_pass(text, &mut GenClock::default());
    }
    let mut scout = GenClock::default();
    parse_song_pass(text, &mut scout)?;
    let (bpm, lane, end) = scout.scouted.take().expect("the scouting pass keeps its clock");
    let mut clock = GenClock {
        time_of: Some(Box::new(tempo_map(bpm, &lane, end))),
        end_beat: end,
        scouted: None,
    };
    parse_song_pass(text, &mut clock)
}

fn parse_song_pass(text: &str, gen: &mut GenClock) -> Result<Song, String> {
    let mut bpm = 120.0_f64;
    let mut gate = 0.9_f64;
    let mut tail_seconds = DEFAULT_TAIL_SECONDS;
    let mut events: Vec<RawEvent> = Vec::new();
    // Per-track patches: channel N+1 = channels[N]; channel 0 = the panel
    let mut channels: Vec<ParamValues> = Vec::new();
    let mut track_channels: Vec<(String, u16)> = Vec::new();
    // `automate bpm` breakpoints, kept in beat-space until the end
    let mut tempo_lane: Vec<(f64, AutoToken)> = Vec::new();
    let mut vox_wav: Option<(Vec<f32>, u32)> = None;
    let mut vox_pitch: Option<(Vec<f32>, u32)> = None;
    // `wav_at=`: the beat the vox recording's clock is anchored to
    let mut vox_wav_at: Option<f64> = None;
    let mut samplers: Vec<crate::sampler::SamplerSlot> = Vec::new();
    // `kit=909` tracks so far: each one is a 909 board of its own
    let mut kit_boards = 0usize;
    // Named beat ranges (`section CH1 144..180`), for seeks and `during`
    let mut sections: std::collections::HashMap<String, (f64, f64)> =
        std::collections::HashMap::new();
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
    let mut tune_lines: Vec<(usize, String, crate::tune::Select, crate::tune::NoteSettings)> = Vec::new();
    let mut tuned_keys: std::collections::HashMap<(usize, u8), Vec<(f64, f64, f64)>> =
        std::collections::HashMap::new();

    let mut phrases = crate::compose::Phrases::default();

    // `meter` lines first, wherever they are: every line may count in bars
    let mut bars = crate::bars::Bars::default();
    for (i, raw) in text.lines().enumerate() {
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
        if line.is_empty() {
            continue;
        }

        // A generative segment's `{expr}` may hold spaces and parentheses:
        // lift each out of an automation line, leaving `{K}` behind
        let lifted;
        let mut gens: Vec<crate::gen::Expr> = Vec::new();
        let lane_line = line.starts_with("automate")
            || matches!(
                mode,
                TrackMode::Automation { .. } | TrackMode::Tempo { .. } | TrackMode::Phase { .. }
            );
        let line = if lane_line && line.contains('{') {
            let (text, exprs) = lift_gens(line).map_err(&err)?;
            gens = exprs;
            lifted = text;
            lifted.as_str()
        } else {
            line
        };
        let first = line.split_whitespace().next().unwrap();
        match first {
            "bpm" => {
                bpm = line[3..]
                    .trim()
                    .parse_finite::<f64>()
                    .map_err(|_| err("invalid bpm".into()))?;
                if !(20.0..=MAX_SONG_BPM as f64).contains(&bpm) {
                    return Err(err(format!("bpm must be 20-{MAX_SONG_BPM}")));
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
                // `tune TRACK NOTES key=value...`: edit notes of a vocal
                // take, numbered as `patina tune` lists them
                let usage = "tune TRACK NOTES options (NOTES: 3, 3..5, 2,4, all)";
                let mut it = line.split_whitespace().skip(1);
                let track = it.next().ok_or_else(|| err(format!("tune needs a track: {usage}")))?;
                let sel = it.next().ok_or_else(|| err(format!("tune needs the notes: {usage}")))?;
                let sel = crate::tune::Select::parse(sel).map_err(err)?;
                let mut set = crate::tune::NoteSettings::default();
                for opt in it {
                    if !set.parse_option(opt).map_err(err)? {
                        return Err(err(format!(
                            "tune: unknown option '{}' (pitch= correct= drift= vibrato= transition= formant= note_gain= shift= len=)",
                            opt
                        )));
                    }
                }
                tune_lines.push((line_no, track.to_string(), sel, set));
            }
            "set" => {
                // `set reverb_wet=0.2 lead.cutoff=900`: knobs that stand at
                // one value from the downbeat
                for opt in line.split_whitespace().skip(1) {
                    let (name, v) = opt.split_once('=').ok_or_else(|| {
                        err(format!("set takes knob=value, e.g. set reverb_wet=0.2, not '{opt}'"))
                    })?;
                    let (channel, pname) =
                        lane_target("set", name, &track_channels, &instruments).map_err(&err)?;
                    let param = Param::from_name(pname).ok_or_else(|| {
                        err(match pname {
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
            "meter" => {} // read before the first line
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
                if sections.insert(name.to_string(), (a, b)).is_some() {
                    return Err(err(format!("section '{}' defined twice", name)));
                }
            }
            "tuning" => {
                // `tuning NAME BASE [root=NOTE] [a4=HZ]`: a table for
                // `tuning=NAME` tracks (tuning.rs)
                let toks: Vec<&str> = line.split_whitespace().skip(1).collect();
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
                let t = crate::tuning::Tuning::parse(rest, parse_note, |path| {
                    std::fs::read_to_string(path).map_err(|e| format!("scl={}: {}", path, e))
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
                                "bus mix takes gain, the duck and the shape; {}= belongs on \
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
                // A vocal track: a recorded take on a tape-deck slot of its
                // own, tuned at load (src/tune); its notes are the melody
                // the take should sing, not sounds
                let vocal_line = line.split_whitespace().skip(2).any(|o| o.starts_with("vocal="));
                let mut vocal: Option<(String, f64, crate::tune::Request)> = None;
                let mut smp: Option<crate::sampler::SlotConfig> =
                    if line.split_whitespace().any(|o| o.starts_with("sample=")) || vocal_line {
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
                let mut shape_spec: Option<String> = None;
                let mut shape_beats: Option<f64> = None;
                // A physical-model instrument: its body, its excite source
                // and its own knobs (`str_decay=8`), set at the downbeat
                let mut inst_kind: Option<crate::physical::InstrumentKind> = None;
                let mut inst_excite: Option<String> = None;
                let mut inst_opts: Vec<(Param, f32)> = Vec::new();
                let mut track_tuning: Option<usize> = None;
                // a guitar or violin: preset, capo, tuning, mics, body size
                let mut gtr_preset: Option<crate::guitar::presets::Preset> = None;
                let mut vln_preset: Option<crate::strings::violin::VlnPreset> = None;
                let mut bowed: Option<crate::strings::family::Family> = None;
                let mut players: Option<usize> = None;
                let mut stage: Option<f32> = None;
                let mut gtr_capo: Option<u8> = None;
                let mut raw_tune: Option<String> = None;
                let mut gtr_grid: Option<f64> = None;
                let mut gtr_damp: Option<String> = None;
                let mut gtr_gauge6: Option<crate::guitar::presets::Gauge6> = None;
                let mut gtr_mics: Option<crate::guitar::body::Mics> = None;
                let mut gtr_body_size: Option<f64> = None;
                // (on an instrument's line, attack= and release= shape its
                // gate; on a tape track they are the slot's own)
                let inst_line = line.split_whitespace().skip(2).any(|o| {
                    o == "string"
                        || o.starts_with("string=")
                        || o == "modal"
                        || o.starts_with("modal=")
                        || o == "additive"
                        || o.starts_with("additive=")
                        || o == "guitar"
                        || o.starts_with("guitar=")
                        || o == "violin"
                        || o.starts_with("violin=")
                        || o == "piano"
                        || o.starts_with("piano=")
                        || crate::strings::family::Family::from_name(o).is_some()
                });
                for opt in line.split_whitespace().skip(2) {
                    if vocal_line {
                        let (path, at, req) = vocal.get_or_insert_with(|| (String::new(), 0.0, Default::default()));
                        if let Some(v) = opt.strip_prefix("vocal=") {
                            if line.split_whitespace().any(|o| o.starts_with("sample=")) {
                                return Err(err("a vocal= track is its own tape track: no sample=".into()));
                            }
                            smp_data = Some(std::sync::Arc::new(
                                crate::sampler::load_wav_stereo(v).map_err(err)?,
                            ));
                            *path = v.to_string();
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
                                return Err(err("timing= is 0..1 (how far onsets move to the written notes)".into()));
                            }
                            req.timing = t;
                            continue;
                        } else if req.defaults.parse_option(opt).map_err(err)? {
                            continue;
                        } else if ["chop=", "slice=", "loop", "psola", "stretch", "reverse", "beats=", "bits=", "rate=", "mode="]
                            .iter()
                            .any(|o| opt.starts_with(o))
                        {
                            return Err(err(format!(
                                "{} is a tape-deck option; a vocal= track plays its take once, tuned",
                                opt
                            )));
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
                    } else if let Some(v) = opt.strip_prefix("shape=") {
                        shape_spec = Some(v.to_string());
                    } else if let Some(v) = opt.strip_prefix("shape_beats=") {
                        shape_beats = Some(
                            v.parse_finite::<f64>()
                                .map_err(|_| err(format!("invalid shape_beats '{}'", v)))?,
                        );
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
                        channel = if kit == "909" {
                            if kit_boards == crate::drums::MAX_KITS {
                                return Err(err(format!(
                                    "too many kit=909 tracks (max {}); kit=<track> \
                                     shares an earlier kit track's board",
                                    crate::drums::MAX_KITS
                                )));
                            }
                            kit_boards += 1;
                            crate::drums::kit_channel(kit_boards - 1)
                        } else {
                            track_channels
                                .iter()
                                .find(|(t, c)| {
                                    t == kit && crate::drums::kit_for_channel(*c).is_some()
                                })
                                .map(|(_, c)| *c)
                                .ok_or_else(|| {
                                    err(format!(
                                        "unknown kit '{}': kit=909 gives the track its own \
                                         909 board, kit=<track> shares the board of a kit \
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
                        vox_wav = Some(crate::vox::load_wav_mono(v).map_err(err)?);
                        channel = crate::vox::VOX_CHANNEL;
                    } else if let Some(v) = opt.strip_prefix("pitch=") {
                        // The performance line: sample-accurate carrier
                        // pitch (portamento, scoops, vibrato), authored
                        // as MIDI notes in a float32 wav on the
                        // modulator's clock. Float32 ONLY: a PCM curve
                        // would arrive normalized and transpose the
                        // melody to nonsense.
                        vox_pitch = Some(crate::vox::load_wav_mono_float(v).map_err(err)?);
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
                        let text = read_patch_file(v).map_err(err)?;
                        for (param, value) in patch_lines(&text).map_err(err)? {
                            warnings.extend(
                                clamp_warning(param, value)
                                    .map(|w| err(format!("patch '{}': {}", v, w))),
                            );
                        }
                        channels.push(params_from_patch(&text).map_err(err)?);
                        channel = channels.len() as u16;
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
                        smp_data = Some(std::sync::Arc::new(
                            crate::sampler::load_wav_stereo(v).map_err(err)?,
                        ));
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
                    } else {
                        return Err(err(format!("unknown track option '{}'", opt)));
                    }
                }
                if vln_preset.is_some() && players.is_some() {
                    return Err(err("players= goes with plain violin, viola, cello or contrabass, not violin=".into()));
                }
                if bowed.is_none() && (players.is_some() || stage.is_some()) {
                    return Err(err("players= and stage= belong to a violin, viola, cello or contrabass track".into()));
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
                if let Some(kind) = inst_kind {
                    if smp.is_some() || channel != 0 {
                        return Err(err(
                            "an instrument track (string, modal=, additive, piano) cannot also be a \
                             sample=, kit=, vox or patch= track"
                                .into(),
                        ));
                    }
                    if inst_excite.is_some() && !kind.excitable() {
                        return Err(err(
                            "excite= drives a string or modal= body; an additive voice has none"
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
                        data =
                            std::sync::Arc::new(crate::sampler::crunch(&data, smp_bits, smp_rate));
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
                }
                if track_tuning.is_some() && crate::drums::kit_for_channel(channel).is_some() {
                    return Err(err("a kit track plays drum voices, not pitches: no tuning=".into()));
                }
                if track_tuning.is_some() && slice_track.is_some() {
                    return Err(err("a slice track plays slice picks, not pitches: no tuning=".into()));
                }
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
                    lane_target("automate", name, &track_channels, &instruments).map_err(&err)?;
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
                    let param = Param::from_name(pname)
                        .ok_or_else(|| err(format!("unknown parameter '{}'", pname)))?;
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
                        if let Some(base) = base {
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
                if pname == "bpm" && channel == 0 {
                    track_beat = 0.0;
                    mode = TrackMode::Tempo { current: None };
                    continue;
                }
                let param = Param::from_name(pname)
                    .ok_or_else(|| err(format!("unknown parameter '{}'", pname)))?;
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
                    let line = expand_groups(line).map_err(err)?;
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
                    let drums = crate::drums::kit_for_channel(channel).is_some();
                    let line = expand_groups(line).map_err(err)?;
                    let tokens = tokenize(&line).map_err(err)?;
                    for (token, played) in phrases.steps(tokens, bar).map_err(err)? {
                        // (a mistake in a phrase is on another line)
                        let err = |msg: String| match played.line {
                            0 => err(msg),
                            line => err(format!("{msg} (written on line {line})")),
                        };
                        track_beat -= played.back * played.stretch;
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
                            track_beat += guitars[g]
                                .2
                                .token(&token, track_beat, ctx)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
                            continue;
                        }
                        // A violin track's tokens: strings/violin_score.rs
                        if let Some(v) = violin {
                            let ctx = crate::strings::violin_score::Ctx { vel, len, swing };
                            track_beat += violins[v]
                                .2
                                .token(&token, track_beat, ctx)
                                .map_err(|m| err(format!("token '{}': {}", token, m)))?;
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
                            if drums {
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
                            if drums {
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
                        // A `root=bass` tuning roots itself on this chord's
                        // lowest note (adaptive just intonation)
                        let rebased = tuning
                            .filter(|t| t.follow_bass)
                            .and_then(|t| notes.iter().min().map(|&bass| t.over(bass)));
                        let tuning = rebased.as_ref().or(tuning);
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
                        if drums && fine.iter().any(|f| *f != Fine::Key) {
                            return Err(err(format!(
                                "token '{}': a drum hit has no pitch to tune",
                                token
                            )));
                        }
                        let mut keys = notes.clone();
                        let mut tunes: Vec<Option<f32>> = vec![None; notes.len()];
                        let mut pitches: Vec<f64> = Vec::with_capacity(notes.len());
                        for (k, &note) in notes.iter().enumerate() {
                            if drums {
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
                    note_spans.push((first_event, events.len(), track));
                }
                TrackMode::Automation {
                    param,
                    current,
                    channel,
                } => {
                    let (param, channel) = (*param, *channel);
                    let line = expand_groups(line).map_err(err)?;
                    let tokens = tokenize(&line).map_err(err)?;
                    let last = tokens.len().saturating_sub(1);
                    for (ti, token) in tokens.into_iter().enumerate() {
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
                }
                TrackMode::Tempo { current } => {
                    let line = expand_groups(line).map_err(err)?;
                    for token in tokenize(&line).map_err(err)? {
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
                }
                TrackMode::Phase { track, current } => {
                    let track = *track;
                    let line = expand_groups(line).map_err(err)?;
                    for token in tokenize(&line).map_err(err)? {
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
            for e in &mut events[a..b] {
                e.0 = (e.0 + phase_at(lane, e.0)).max(0.0);
                if let EventKind::Bend { seconds: off, .. } = &mut e.2 {
                    *off = (*off + phase_at(lane, *off)).max(0.0);
                }
                if let EventKind::Guitar { ev, .. } = &mut e.2 {
                    if let Some(off) = ev.span_mut() {
                        *off = (*off + phase_at(lane, *off)).max(0.0);
                    }
                }
                if let EventKind::Violin { ev, .. } = &mut e.2 {
                    if let Some(off) = ev.span_mut() {
                        *off = (*off + phase_at(lane, *off)).max(0.0);
                    }
                }
            }
        }
    }

    if events.is_empty() && vocal_specs.is_empty() {
        return Err("song contains no events".into());
    }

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
    // `duck_from=NAME.X` off one drum voice (BD SD RS CP CH OH) or one
    // note of it
    for (line_no, channel, spec) in duck_from {
        let e = |m: String| format!("line {}: duck_from={}: {}", line_no + 1, spec, m);
        let (name, part) = match spec.split_once('.') {
            Some((n, p)) => (n, Some(p)),
            None => (spec.as_str(), None),
        };
        let source = track_channels
            .iter()
            .find(|(t, _)| t == name)
            .map(|(_, c)| *c)
            .ok_or_else(|| e(format!("no track named '{}'", name)))?;
        let onset = part == Some("onset");
        if source == crate::voice_manager::MIX_CHANNEL {
            return Err(e("the mix cannot key a duck; key off a track or a bus".into()));
        }
        if crate::voice_manager::bus_for_channel(source).is_some() && !onset {
            return Err(e(format!(
                "'{}' is a bus, which plays no notes: key off one of its tracks, or \
                 off its audio with duck_from={}.onset",
                name, name
            )));
        }
        if source == channel && onset {
            return Err(e("a strip cannot duck off its own onsets".into()));
        }
        use crate::voice_manager::{DuckKey, KeyFilter};
        let filter = match part {
            None => KeyFilter::Any,
            Some("onset") => KeyFilter::Onset,
            Some(p) => match crate::drums::kit_for_channel(source)
                .and_then(|_| crate::drums::DrumVoice::from_name(p))
            {
                Some(voice) => KeyFilter::Drum(voice),
                None => KeyFilter::Note(parse_note(p).map_err(e)?),
            },
        };
        mix.duck_keys.push((
            channel,
            DuckKey {
                channel: source,
                filter,
            },
        ));
    }

    // A listed or onset key with no depth anywhere dips nothing
    let keyed = mix.duck_lists.iter().copied().chain(
        mix.duck_keys
            .iter()
            .filter(|(_, k)| k.filter == crate::voice_manager::KeyFilter::Onset)
            .map(|(c, _)| *c),
    );
    for channel in keyed.collect::<Vec<u16>>() {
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

    // Shapers ride the beat and glitch lengths follow the tempo: give the
    // engine the song's clock, once at the downbeat and again at every
    // grid step where the tempo moves
    let glitched = events.iter().any(|(_, _, k)| {
        matches!(
            k,
            EventKind::Param {
                param: Param::Stutter | Param::Reverse | Param::TapeStop,
                ..
            }
        )
    });
    if !mix.shapers.is_empty() || glitched {
        let grid = bpm_grid(bpm, &tempo_lane, max_beat);
        let mut last = f64::NAN;
        for i in 0..grid.len() - 1 {
            let beat = i as f64 / AUTOMATION_STEPS_PER_BEAT;
            if beat > max_beat {
                break;
            }
            // the tempo map advances each step at the mean of its ends
            let mid = 0.5 * (grid[i] + grid[i + 1]) as f64;
            if mid != last {
                events.push((beat, 1, EventKind::Clock { beat, bpm: mid }));
                last = mid;
            }
        }
        events.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
    }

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
        for (_, t, sel, set) in tune_lines.iter().filter(|l| l.1 == track) {
            request.edits.push((sel.clone(), set.clone()));
            let _ = t;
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
        });
    }
    for (line_no, track, _, _) in &tune_lines {
        if !vocals.iter().any(|v| &v.track == track) {
            return Err(format!(
                "line {}: tune {}: no `track {} vocal=take.wav` line",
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
            // A bend's off beat becomes its length in seconds
            if let EventKind::Bend { seconds, .. } = &mut kind {
                *seconds = (time_of(*seconds) - time_of(beats)).max(0.0);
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
                let section = crate::physical::instrument_for_channel(*channel)
                    .and_then(|i| instruments.get(i))
                    .is_some_and(|s| matches!(s.kind, crate::physical::InstrumentKind::Section(_)));
                let lead = if section { crate::strings::section::LEAD_S } else { crate::strings::violin::LEAD_S };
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
        clock: SongClock { sections, bars, time_of: Some(Arc::new(time_of)) },
        lead: Vec::new(),
        lead_s: 0.0,
    })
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

/// The channel and parameter a lane's name points at: `cutoff` turns the
/// panel (channel 0), `lead.cutoff` track `lead`'s own, and
/// `grains.gran_density` the granular send. `what` is the line's first word.
fn lane_target<'a>(
    what: &str,
    name: &'a str,
    track_channels: &[(String, u16)],
    instruments: &[crate::physical::InstrumentSpec],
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
                            "is the whole mix: it takes gain, the duck, the shape \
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
                let i1 = (((beat + dur) * res).round() as usize).clamp(i0 + 1, n);
                let from = bpm_at[i0];
                for k in i0..i1 {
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
fn lift_gens(line: &str) -> Result<(String, Vec<crate::gen::Expr>), String> {
    let mut out = String::with_capacity(line.len());
    let mut exprs = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..]
            .find('}')
            .ok_or_else(|| "unmatched '{' (an expression runs {like + this}:4)".to_string())?
            + open;
        let src = &rest[open + 1..close];
        if src.contains('{') {
            return Err("an expression cannot hold another '{'".into());
        }
        let expr = crate::gen::Expr::parse(src).map_err(|m| format!("{{{}}}: {}", src.trim(), m))?;
        out.push_str(&format!("{{{}}}", exprs.len()));
        exprs.push(expr);
        rest = &rest[close + 1..];
    }
    if rest.contains('}') {
        return Err("unmatched '}'".into());
    }
    out.push_str(rest);
    Ok((out, exprs))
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
    let (_, dur, vel, shift, _) = parse_note_token(&format!("C4{}", tail), default_vel, f64::NAN, false)?;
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

/// Render every `bounce` and load its reels: in dependency order (a
/// bounce that hears a track playing another bounce renders after it),
/// each a solo render of its tracks (or the whole mix) cut to its span.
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
    let names: Vec<String> = song.bounces.iter().map(|b| b.name.clone()).collect();
    for k in 0..n {
        visit(k, &deps, &mut state, &mut order, &names)?;
    }
    for k in order {
        let (from, to) = (song.bounces[k].from_s, song.bounces[k].to_s);
        let a = (from * RATE as f64).round() as usize;
        let b = (to * RATE as f64).round() as usize;
        let (mut left, mut right) = (Vec::with_capacity(b - a), Vec::with_capacity(b - a));
        for (i, (l, r)) in render_offline_threads(song, RATE, song.bounces[k].tracks.clone(), crate::render::default_threads())
            .take(b)
            .enumerate()
        {
            if i >= a {
                left.push(l);
                right.push(r);
            }
        }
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

    let value = s
        .parse_finite::<f32>()
        .map_err(|_| "invalid value".to_string())?;
    match dur {
        Some(dur) => Ok(AutoToken::Ramp {
            to: value,
            dur,
            shape,
        }),
        None => Ok(AutoToken::Set(value)),
    }
}

/// Expand `( tokens )xN` repeat groups textually, innermost first, so
/// loops read as loops instead of walls of copy-paste. `(...)` with no
/// suffix is a plain grouping. Nesting works: `((C4)x2 D4)x2`.
fn expand_groups(line: &str) -> Result<String, String> {
    let mut s = line.to_string();
    let mut guard = 0;
    while let Some(open) = s.rfind('(') {
        guard += 1;
        if guard > 64 {
            return Err("too many nested/expanded groups".into());
        }
        let close = s[open..]
            .find(')')
            .ok_or_else(|| "unmatched '('".to_string())?
            + open;
        let content = s[open + 1..close].trim().to_string();
        let rest = &s[close + 1..];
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
        let expanded = vec![content; n].join(gap.as_str());
        s = format!("{}{gap}{}{gap}{}", &s[..open], expanded, &s[rest_start..]);
    }
    Ok(s)
}

/// A `#` starts a comment only at line start or after whitespace, so sharp
/// note names like F#4 survive.
fn strip_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &raw[..i];
        }
    }
    raw
}

/// Split a line into tokens, keeping bracketed chords together.
fn tokenize(line: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;

    for c in line.chars() {
        match c {
            '[' => {
                depth += 1;
                current.push(c);
            }
            ']' => {
                depth -= 1;
                if depth < 0 {
                    return Err("unmatched ']'".into());
                }
                current.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if depth != 0 {
        return Err("unmatched '['".into());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    Ok(tokens)
}

/// Parse one note-track token into
/// (notes, duration-in-beats, velocity, timing-shift).
/// An empty notes list is a rest. On drum tracks the instrument names
/// (BD SD RS CP CH OH) are valid notes too.
fn parse_note_token(
    token: &str,
    default_vel: f32,
    default_len: f64,
    drums: bool,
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
        if drums {
            if let Some(n) = crate::drums::note_from_name(s) {
                return Ok((n, Fine::Key));
            }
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
    if s.chars().all(|c| c.is_ascii_digit()) {
        let n = s
            .parse::<u8>()
            .map_err(|_| format!("invalid MIDI number '{}'", s))?;
        if n > 127 {
            return Err(format!("MIDI number {} out of range", n));
        }
        return Ok(n);
    }

    let mut chars = s.chars();
    let letter = chars.next().ok_or("empty note")?;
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
        .parse::<i32>()
        .map_err(|_| format!("invalid octave '{}'", rest))?;
    let midi = (octave + 1) * 12 + semitone;
    if !(0..=127).contains(&midi) {
        return Err(format!("note '{}' out of MIDI range", s));
    }
    Ok(midi as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key's ons and offs must alternate, each off after its on: an
    /// off that arrives while a LATER strike holds the key releases that
    /// later note instead of its own.
    fn assert_keys_alternate(song: &Song) {
        let mut held = std::collections::HashMap::new();
        for e in &song.events {
            match e.kind {
                EventKind::NoteOn { note, channel, .. } => {
                    let was = held.insert((channel, note), true);
                    assert_ne!(was, Some(true), "note {note} struck again while held");
                }
                EventKind::NoteOff { note, channel } => {
                    let was = held.insert((channel, note), false);
                    assert_eq!(was, Some(true), "note {note} released twice");
                }
                _ => {}
            }
        }
    }

    #[test]
    fn restriking_a_key_ends_the_earlier_note_first() {
        // Swung late, the offbeat 16th's off lands after the next grid C4
        let swung = parse_song("track a swing=0.66\n(C4:0.25)x8\n").unwrap();
        assert_keys_alternate(&swung);
        // Swung early, the offbeat strikes before the onbeat has let go
        let early = parse_song("track a swing=0.4\n(C4:0.25)x8\n").unwrap();
        assert_keys_alternate(&early);
        // A dragged hit and a long note under a repeat
        let dragged = parse_song("track a\nC4~+0.3 C4 C4\n").unwrap();
        assert_keys_alternate(&dragged);
        let under = parse_song("track a\nC4:4 >1 C4\n").unwrap();
        assert_keys_alternate(&under);
        // The moved off sits at the re-strike's time, just before its on
        let ev = &dragged.events;
        let second_on = ev
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .nth(1)
            .unwrap()
            .time;
        assert!(ev
            .iter()
            .any(|e| matches!(e.kind, EventKind::NoteOff { .. }) && e.time == second_on));
    }

    #[test]
    fn non_finite_and_runaway_numbers_are_refused() {
        for text in [
            "track a\nC4:inf\n",
            "track a\nC4:nan\n",
            "track a\nC4@nan\n",
            "track a\nC4~nan\n",
            "track a\n>nan C4\n",
            "track a\n>-2 C4\n",
            "track a\n>1e9 C4\n",
            "track a\nC4:1e12\n",
            "track a swing=nan\nC4\n",
            "track a gain=nan\nC4\n",
            "bpm nan\ntrack a\nC4\n",
            "bpm 1e9\ntrack a\nC4\n",
            "gate nan\ntrack a\nC4\n",
            "tail inf\ntrack a\nC4\n",
            "section A 0..inf\ntrack a\nC4\n",
            "track a\nC4\nautomate cutoff\nnan\n",
            "track a\nC4\nautomate cutoff\n500 inf:1\n",
            "track a\nC4\nautomate cutoff\n500 R:nan\n",
            "track a\nC4\nautomate bpm\n120 nan:1\n",
        ] {
            assert!(parse_song(text).is_err(), "accepted {text:?}");
        }
        assert!(params_from_patch("cutoff nan\n").is_err());
        assert!(params_from_patch("cutoff inf\n").is_err());
        let mut vm = VoiceManager::new(44100.0, 4);
        assert!(crate::patch::apply(&mut vm, "resonance NaN\n").is_err());
    }

    #[test]
    fn scoped_automation_must_land_on_its_track() {
        let head = "track lead\nC4\ntrack beat kit=909\nBD\ntrack sing vox\nC4\n";
        // Voice-level, strip and board controls belong to the track
        for lane in [
            "lead.cutoff",
            "lead.unison",
            "lead.reverb_send",
            "beat.bd_tune",
            "sing.vox_mode",
        ] {
            let text = format!("{head}automate {lane}\n0.5\n");
            assert!(parse_song(&text).is_ok(), "{lane} refused");
        }
        // Bus circuits under every track would silently go global
        for lane in [
            "lead.noise",
            "lead.reverb_wet",
            "lead.spring",
            "lead.tape_wow",
            "lead.volume",
            "lead.bd_tune",
            "beat.vox_level",
            "lead.smp_pitch",
        ] {
            let text = format!("{head}automate {lane}\n0.5\n");
            assert!(parse_song(&text).is_err(), "{lane} accepted");
            let during = format!("{head}section A 0..1\nautomate {lane}: 0.5 during A\n");
            assert!(parse_song(&during).is_err(), "{lane} during accepted");
        }
        // Unscoped, the bus controls are fine
        assert!(parse_song(&format!("{head}automate noise\n0.1\n")).is_ok());
    }

    /// The live player puts a note on the exact sample a bounce does.
    #[test]
    fn the_live_player_is_sample_accurate() {
        let sr = 48_000.0;
        // the second note starts at 0.5 s, the first having let go
        let song = parse_song("bpm 120\ngate 0.5\ntrack a\nA4:1 C5:1\n").unwrap();
        let mut vm = VoiceManager::new(sr, 4);
        let mut player = Player::new(&mut vm, song);
        let mut starts = Vec::new();
        let mut held = false;
        for frame in 0..2 * 48_000 {
            player.step(&mut vm);
            let now = vm.voices.iter().any(|v| v.is_held());
            if now && !held {
                starts.push(frame);
            }
            held = now;
            vm.render_next();
        }
        let lead_in = (LEAD_IN_S * sr as f64) as usize;
        assert_eq!(starts, [lead_in, lead_in + 24_000]);
    }

    #[test]
    fn note_names() {
        assert_eq!(parse_note("C4").unwrap(), 60);
        assert_eq!(parse_note("A4").unwrap(), 69);
        assert_eq!(parse_note("F#3").unwrap(), 54);
        assert_eq!(parse_note("Eb5").unwrap(), 75);
        assert_eq!(parse_note("60").unwrap(), 60);
        assert!(parse_note("H4").is_err());
        assert!(parse_note("C99").is_err());
    }

    /// Note bends ride their note tokens and glide over the held length:
    /// a note to a note, a chord note by note, a whole chord by an
    /// interval, a fractional interval; each sorts right after its note-on.
    #[test]
    fn note_bends_ride_their_notes() {
        let song = parse_song(
            "bpm 120\ngate 1\ntrack a\nC4:2>G3 [C4>D4 G4]:1 [C4 E4]:1>-12 A3>+0.5:1 C4>C4\n",
        )
        .unwrap();
        let bends: Vec<(f64, u8, f32, f64)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Bend {
                    note,
                    semitones,
                    seconds,
                    ..
                } => Some((e.time, note, semitones, seconds)),
                _ => None,
            })
            .collect();
        let want = [
            (0.0, 60, -5.0, 1.0),
            (1.0, 60, 2.0, 0.5),
            (1.5, 60, -12.0, 0.5),
            (1.5, 64, -12.0, 0.5),
            (2.0, 57, 0.5, 0.5),
        ];
        assert_eq!(bends.len(), want.len(), "{bends:?}");
        for (got, want) in bends.iter().zip(want) {
            assert!((got.0 - want.0).abs() < 1e-9, "{got:?} vs {want:?}");
            assert_eq!((got.1, got.2), (want.1, want.2));
            assert!((got.3 - want.3).abs() < 1e-6, "{got:?} vs {want:?}");
        }
        // every bend follows its own note-on
        for (i, e) in song.events.iter().enumerate() {
            if let EventKind::Bend { note, channel, .. } = e.kind {
                let on = song.events[..i].iter().rev().find(|p| {
                    matches!(p.kind, EventKind::NoteOn { note: n, channel: c, .. } if n == note && c == channel)
                });
                assert!(on.map_or(false, |p| p.time == e.time), "bend before its note");
            }
        }
        // the plain token survives for the note parser
        let (plain, bends) = split_bends("[C4>D4 G4]:1@0.5").unwrap();
        assert_eq!(plain, "[C4 G4]:1@0.5");
        assert_eq!(bends.target(0), Some(BendTarget::Note(62)));
        assert_eq!(bends.target(1), None);
        for bad in [
            "track a\nR>C4\n",
            "track b kit=909\nBD>C4\n",
            "track a\n[C4>D4 E4]>E4\n",
            "track a\nC4>G3>A3\n",
            "track a\nC4>+60\n",
            "track a\nC4>H9\n",
        ] {
            assert!(parse_song(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn note_tokens() {
        let (notes, dur, vel, _, _) = parse_note_token("C4:2@0.7", 0.8, 1.0, false).unwrap();
        assert_eq!(notes, vec![60]);
        assert_eq!(dur, 2.0);
        assert_eq!(vel, 0.7);

        let (notes, dur, _, _, _) = parse_note_token("[C4 E4 G4]:0.5", 0.8, 1.0, false).unwrap();
        assert_eq!(notes, vec![60, 64, 67]);
        assert_eq!(dur, 0.5);

        let (notes, dur, _, _, _) = parse_note_token("R:4", 0.8, 1.0, false).unwrap();
        assert!(notes.is_empty());
        assert_eq!(dur, 4.0);

        // default duration comes from the track's len option
        let (_, dur, _, _, _) = parse_note_token("C4", 0.8, 0.5, false).unwrap();
        assert_eq!(dur, 0.5);
    }

    #[test]
    fn full_song() {
        let events = parse_song("bpm 120\ntrack a vel=0.9\nC4 E4:1 | R:2 [C3 G3]:2\n")
            .unwrap()
            .events;
        // 4 sounding notes -> 8 events (on + off each)
        assert_eq!(events.len(), 8);
        assert_eq!(events[0].time, 0.0);
        assert!(matches!(events[0].kind, EventKind::NoteOn { note: 60, .. }));
        // chord starts after 1 + 1 + 2 beats = 2.0 s at 120 bpm
        let chord_on = events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }) && e.time == 2.0)
            .count();
        assert_eq!(chord_on, 2);
    }

    #[test]
    fn tail_directive_sets_exact_offline_render_allowance() {
        let song = parse_song("bpm 60\ngate 1\ntail 0.25\ntrack a\nC4:1\n").unwrap();
        let mut frames = render_offline(&song, 48000.0);
        let total = (1.25 * 48000.0) as usize;
        assert_eq!(frames.len(), total);
        assert_eq!(frames.peak_voices(), 0);
        assert!(frames.next().is_some());
        assert_eq!(frames.peak_voices(), 1);
        assert_eq!(frames.len(), total - 1);
        assert_eq!(frames.by_ref().count(), total - 1);
        assert_eq!(frames.size_hint(), (0, Some(0)));
        assert_eq!(frames.next(), None);
        assert_eq!(frames.next(), None);
        assert!((song.tail_seconds - 0.25).abs() < f64::EPSILON);
        assert!(parse_song("tail -1\ntrack a\nC4\n").is_err());
    }

    #[test]
    fn automation() {
        let events = parse_song("bpm 60\ntrack a\nC4:8\nautomate cutoff\n400 R:2 8000:4@exp\n")
            .unwrap()
            .events;
        let params: Vec<(f64, f32)> = events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param {
                    param: Param::Cutoff,
                    value,
                    ..
                } => Some((e.time, value)),
                _ => None,
            })
            .collect();
        // initial set at t=0, then 4 beats * 32 steps of ramp
        assert_eq!(params.len(), 1 + 128);
        assert_eq!(params[0], (0.0, 400.0));
        // ramp starts after the 2-beat hold (t=2s at 60 bpm) and ends at t=6s
        assert!(params[1].0 > 2.0);
        let last = params.last().unwrap();
        assert_eq!(last.0, 6.0);
        assert!((last.1 - 8000.0).abs() < 0.5);
        // geometric ramp is monotonically increasing
        assert!(params.windows(2).all(|w| w[1].1 > w[0].1));
    }

    #[test]
    fn tempo_lane_can_accelerate_continuously_into_audio_rate() {
        let song = parse_song(
            "bpm 56\ngate 1\ntrack arp\n(C4:0.75 E4:0.75 G4:0.75 B4:0.75)x26\n\
             automate bpm\n56 21600:78@exp\n",
        )
        .unwrap();
        let onsets: Vec<_> = song
            .events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::NoteOn { .. } => Some(event.time),
                _ => None,
            })
            .collect();
        let gaps: Vec<_> = onsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.windows(2).all(|pair| pair[1] < pair[0]));
        assert!(gaps.first().unwrap() > &0.7);
        assert!(gaps.last().unwrap() < &0.003);
        assert!(parse_song("track a\nC4\nautomate bpm\n120 24001:1\n").is_err());
    }

    /// `automate <track>.phase` warps exactly that track's notes by the
    /// lane's offset in beats, evaluated exactly at each note: a linear
    /// ramp is a constant-rate phase (Reich), a hold is a lock. Other
    /// tracks, a kit track sharing the laned track's board, and every
    /// automation lane stay on the song clock.
    #[test]
    fn phase_lane_warps_only_its_track() {
        let ons = |song: &Song, ch: u16| -> Vec<f64> {
            song.events
                .iter()
                .filter_map(|e| match e.kind {
                    EventKind::NoteOn { channel, .. } if channel == ch => Some(e.time),
                    _ => None,
                })
                .collect()
        };
        let channel = |song: &Song, name: &str| {
            song.tracks.iter().find(|(t, _)| t == name).unwrap().1
        };
        let song = parse_song(
            "bpm 60\ntrack a\n(C4:1)x8\ntrack b\n(E4:1)x8\n\
             automate a.cutoff\n500 R:4 900\n\
             automate a.phase\n0 R:2 0.5:4 R:2\n",
        )
        .unwrap();
        let a = ons(&song, channel(&song, "a"));
        let want = [0.0, 1.0, 2.0, 3.125, 4.25, 5.375, 6.5, 7.5];
        assert_eq!(a.len(), want.len());
        for (got, want) in a.iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "a: {a:?}");
        }
        assert_eq!(
            ons(&song, channel(&song, "b")),
            [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
        );
        // the cutoff step is still at beat 4, not warped
        let cut = song.events.iter().find(|e| {
            matches!(e.kind, EventKind::Param { param: Param::Cutoff, value, .. } if value == 900.0)
        });
        assert!((cut.unwrap().time - 4.0).abs() < 1e-9);
        // note-offs travel with their notes: the fifth note still ends
        // inside its own (warped) slot
        let off = song
            .events
            .iter()
            .filter(|e| {
                matches!(e.kind, EventKind::NoteOff { channel: c, .. } if c == channel(&song, "a"))
            })
            .nth(4)
            .unwrap()
            .time;
        assert!(off > 4.25 && off < 5.375, "off {off}");

        // h plays k's board (one channel); only h's hats move
        let song = parse_song(
            "bpm 60\ntrack k kit=909\n(BD)x4\ntrack h kit=k\n(CH)x4\n\
             automate h.phase\n0.25\n",
        )
        .unwrap();
        assert_eq!(channel(&song, "k"), channel(&song, "h"));
        let mut hits = ons(&song, channel(&song, "k"));
        hits.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(hits, [0.0, 0.25, 1.0, 1.25, 2.0, 2.25, 3.0, 3.25]);
    }

    /// A bend rides its warped note: it starts with the note-on and
    /// glides over the note's warped length.
    #[test]
    fn phase_lane_carries_bends() {
        let song = parse_song("bpm 60\ngate 1\ntrack a\nR C4:2>G3\nautomate a.phase\n0 1:4\n")
            .unwrap();
        let on = song
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .unwrap()
            .time;
        let off = song
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::NoteOff { .. }))
            .unwrap()
            .time;
        let (at, secs) = song
            .events
            .iter()
            .find_map(|e| match e.kind {
                EventKind::Bend { seconds, .. } => Some((e.time, seconds)),
                _ => None,
            })
            .unwrap();
        // written 1..3; the lane adds b/4: 1.25..3.75
        assert!((on - 1.25).abs() < 1e-6 && (off - 3.75).abs() < 1e-6, "{on} {off}");
        assert!((at - on).abs() < 1e-9, "bend at {at}, note at {on}");
        assert!((secs - 2.5).abs() < 1e-6, "bend length {secs}");
    }

    #[test]
    fn phase_lane_rejects_what_it_cannot_mean() {
        let e = |text: &str| parse_song(text).err().expect("should not parse");
        assert!(e("track a\nC4\nautomate phase\n0\n").contains("automate <track>.phase"));
        assert!(e("track a\nC4\nautomate b.phase\n0\n").contains("no track named 'b'"));
        assert!(e("track a\nC4\nautomate a.phase: 0 during X\n").contains("following lines"));
        assert!(e("track a\nC4\nautomate a.phase\n-0.5:4\n").contains("plain value"));
        // falling one beat per beat stops time; faster reverses it
        assert!(e("track a\n(C4)x8\nautomate a.phase\n0 -4:4\n").contains("must stay above -1"));
        assert!(e("track a\n(C4)x8\nautomate a.phase\n0 -3:4@smooth\n").contains("above -1"));
        // steep but legal, and jumps (step / plain values) are allowed
        assert!(parse_song("track a\n(C4)x8\nautomate a.phase\n0 -3:4 R:1 0 2:1@step\n").is_ok());
    }

    #[test]
    fn scoped_pitch_shift_automation_reaches_its_track() {
        let song = parse_song(
            "bpm 60\ntrack voice\nC4:4\nautomate voice.pitch_shift\n0 R:1 -12:2@smooth\n",
        )
        .unwrap();
        let spread: Vec<_> = song
            .events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::Param {
                    param: Param::PitchShift,
                    channel,
                    value,
                } => Some((channel, value)),
                _ => None,
            })
            .collect();
        assert!(!spread.is_empty());
        assert!(spread.iter().all(|(channel, _)| *channel == 1));
        assert!((spread.last().unwrap().1 + 12.0).abs() < 1e-6);
    }

    /// `set` is a one-value lane on one line: the same events, clamped and
    /// refused alike, and the track it is written under goes on.
    #[test]
    fn set_is_a_lane_with_one_value() {
        let lanes = "track a\nC4 D4\nautomate reverb_wet\n0.2\nautomate a.cutoff\n900\n";
        let set = "track a\nC4\nset reverb_wet=0.2 a.cutoff=900\nD4\n";
        let events = |s: &str| format!("{:?}", parse_song(s).unwrap().events);
        assert_eq!(events(set), events(lanes));

        let song = parse_song("set cutoff=90000\ntrack a\nC4\n").unwrap();
        assert_eq!(song.warnings, ["line 1: cutoff 90000 clamped to 20000"]);
        for bad in ["set cutoff", "set cutoff=loud", "set wobble=1", "set a.cutoff=1", "set azimuth=9"] {
            let e = parse_song(bad).err().expect(bad);
            assert!(e.starts_with("line 1: set "), "{e}");
        }
        // what looks like a knob and is not says what to write
        for (bad, instead) in [("set bpm=90", "bpm 90"), ("track a\nC4\nset a.phase=0.1", "automate a.phase")] {
            let e = parse_song(bad).err().expect(bad);
            assert!(e.ends_with(instead), "{e}");
        }
    }

    #[test]
    fn automation_errors() {
        // ramp before a starting value
        assert!(parse_song("automate cutoff\n8000:4@exp\n").is_err());
        // unknown parameter and unknown shape
        assert!(parse_song("automate flanger\n1 2:1\n").is_err());
        assert!(parse_song("automate cutoff\n400 800:4@bounce\n").is_err());
    }

    /// Vox tracks: `vox` routes notes to the voice channel, `=lyric`
    /// suffixes emit VoxLead events ahead of their note-ons (the vowel
    /// owns the beat), and the whole path — DSL to voice box to vocoder
    /// to bus — makes sound.
    #[test]
    fn vox_tracks_sing() {
        use crate::vox::{Phoneme, VOX_CHANNEL};
        let song = parse_song(
            "bpm 120\n\
             track choir vox vel=0.9\n\
             R:1 [A2 E3]:2=HH-EH R:1 A2:1=S-IH-NG-Z:200@0.8\n",
        )
        .unwrap();
        let lyrics: Vec<_> = song
            .events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::VoxLead {
                    syl,
                    note,
                    velocity,
                } => Some((e.time, &syl.phones, *note, *velocity)),
                _ => None,
            })
            .collect();
        assert_eq!(lyrics.len(), 2);
        assert_eq!(
            lyrics[0].2, 45,
            "the onset approaches the chord's lowest note (A2)"
        );
        assert!((lyrics[0].3 - 0.9).abs() < 1e-6);
        assert_eq!(lyrics[0].1[0].ph, Phoneme::HH);
        assert_eq!(lyrics[0].1[1].ph, Phoneme::EH);
        // per-phoneme overrides survive the trip
        let z = lyrics[1].1.last().unwrap();
        assert_eq!(z.ph, Phoneme::Z);
        assert_eq!(z.ms, Some(200.0));
        assert!((z.amp - 0.8).abs() < 1e-6);
        // the lyric leads its note-on by exactly the onset length
        let first_on = song
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .unwrap();
        let lead = crate::vox::onset_lead_ms(&crate::vox::parse_lyric("HH-EH").unwrap());
        // event times are seconds; constant tempo maps the lead exactly
        let expect = first_on.time - lead as f64 * 0.001;
        assert!(
            (lyrics[0].0 - expect).abs() < 1e-9 && lead > 0.0,
            "VoxLead at {} should lead the note-on at {} by {} ms",
            lyrics[0].0,
            first_on.time,
            lead
        );
        assert!(
            matches!(first_on.kind, EventKind::NoteOn { channel, .. } if channel == VOX_CHANNEL)
        );

        // lyric grammar errors
        assert!(
            parse_song("bpm 120\ntrack a\nC4=AA\n").is_err(),
            "lyrics need a vox track"
        );
        assert!(
            parse_song("bpm 120\ntrack a vox\nR:2=AA\n").is_err(),
            "no lyric on a rest"
        );
        assert!(
            parse_song("bpm 120\ntrack a vox\nC4=QX\n").is_err(),
            "unknown phoneme"
        );
    }

    /// The full render path: a vox chord singing a vowel must be audible
    /// through the offline bounce (voice -> vocoder -> bus -> effects).
    #[test]
    fn vox_song_renders_audibly() {
        let song = parse_song(
            "bpm 120\n\
             track choir vox\n\
             [A2 E3 A3]:6=AA\n",
        )
        .unwrap();
        let frames: Vec<_> = render_offline(&song, 48000.0).collect();
        let peak = frames
            .iter()
            .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
        assert!(peak > 0.05, "the choir should be audible, peak={peak}");
        assert!(frames.iter().all(|&(l, r)| l.is_finite() && r.is_finite()));
    }

    /// The vowel owns the beat: a lyric's onset consonants are scheduled
    /// ahead of the note (VoxLead), so the sung nucleus opens the
    /// vocoder AT the note-on, with the onset audible before it.
    #[test]
    fn vox_vowel_lands_on_the_beat() {
        let sr = 48000.0;
        let song = parse_song(
            "bpm 120\n\
             track choir vox\n\
             R:2 [A2]:4=S-T-R-AA\n",
        )
        .unwrap();
        // The lead event must sit before the beat-2 note-on
        let lead = song
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::VoxLead { .. }))
            .expect("a lyric compiles to a VoxLead event");
        assert!(
            lead.time < 1.0 && lead.time > 0.5,
            "VoxLead fires ahead of its 1.0 s note-on: {} s",
            lead.time
        );
        let frames: Vec<_> = render_offline(&song, sr).collect();
        let mono: Vec<f32> = frames.iter().map(|&(l, r)| (l + r) * 0.5).collect();
        // 120 bpm: the note-on is at 1.0 s
        let win = |a: f32, b: f32| {
            let s = &mono[(a * sr) as usize..(b * sr) as usize];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        let vowel = win(1.05, 1.6);
        assert!(
            win(1.0, 1.06) > 0.5 * vowel,
            "the nucleus must be open right at the beat: {} vs vowel {}",
            win(1.0, 1.06),
            vowel
        );
        assert!(
            win(0.8, 0.99) > 0.02 * vowel,
            "the onset consonants must speak before the beat, rms={}",
            win(0.8, 0.99)
        );
        assert!(
            win(0.2, 0.7) < 0.05 * vowel,
            "silence before the syllable starts, rms={}",
            win(0.2, 0.7)
        );
    }

    /// Write a small PCM16 mono WAV to the temp dir for sampler tests.
    fn write_test_wav(name: &str) -> String {
        let rate = 22050u32;
        let n = rate as usize / 2; // half a second of 440 Hz
        let mut data = Vec::with_capacity(44 + n * 2);
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 1] {
            data.extend_from_slice(&v.to_le_bytes()); // PCM, mono
        }
        data.extend_from_slice(&rate.to_le_bytes());
        data.extend_from_slice(&(rate * 2).to_le_bytes());
        for v in [2u16, 16] {
            data.extend_from_slice(&v.to_le_bytes()); // block align, bits
        }
        data.extend_from_slice(b"data");
        data.extend_from_slice(&(n as u32 * 2).to_le_bytes());
        let w = std::f32::consts::TAU * 440.0 / rate as f32;
        for i in 0..n {
            let s = ((i as f32 * w).sin() * 0.5 * 32767.0) as i16;
            data.extend_from_slice(&s.to_le_bytes());
        }
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// The throat options parse into the slot, and a smp_formant lane on a
    /// slot with none of them still reaches it: the lane alone makes the
    /// slot a formant slot at load, so +12 moves its sound up.
    #[test]
    fn throat_options_and_lanes_reach_the_slot() {
        let wav = write_test_wav("patina-throat-test.wav");
        let song = parse_song(&format!(
            "track a sample={wav} formant\nC4\n\
             track b sample={wav} formant=-5 formant_keep=0.5\nC4\n\
             track c sample={wav}\nC4\n"
        ))
        .unwrap();
        let cfg = |i: usize| song.samplers[i].cfg;
        assert!(cfg(0).formant && cfg(0).formant_keep == 1.0 && cfg(0).formant_semis == 0.0);
        assert!(cfg(1).formant && cfg(1).formant_keep == 0.5 && cfg(1).formant_semis == -5.0);
        assert!(!cfg(2).formant);
        let centroid = |lane: &str| {
            let song = parse_song(&format!(
                "track keys sample={wav} root=C4 loop\nC4:2\nautomate keys.{lane}\n"
            ))
            .unwrap();
            let x: Vec<f32> = render_offline(&song, 48000.0).map(|(l, _)| l).collect();
            let seg = &x[24000..24000 + 4096];
            let (mut num, mut den) = (0.0f64, 0.0f64);
            for k in 1..400 {
                let f = k as f64 * 20.0;
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, &v) in seg.iter().enumerate() {
                    let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                    re += v as f64 * ph.cos();
                    im += v as f64 * ph.sin();
                }
                num += f * (re * re + im * im);
                den += re * re + im * im;
            }
            num / den
        };
        let (plain, moved) = (centroid("smp_gain\n0.8"), centroid("smp_formant\n12"));
        assert!(moved > 1.4 * plain, "a +12 throat lane: centroid {plain:.0} -> {moved:.0} Hz");
    }

    /// The glitch lanes follow the song's tempo: at 150 bpm a track's
    /// 1/16 stutter repeats every 0.1 s (a rising sine, which never
    /// repeats by itself, correlates with itself one repeat back), and an
    /// unscoped tape stop over a beat leaves the whole mix silent.
    #[test]
    fn glitch_lanes_follow_the_tempo_on_a_track_and_the_bus() {
        let render = |lanes: &str| -> Vec<f32> {
            let song = parse_song(&format!(
                "bpm 150\ngate 1\nautomate reverb_wet\n0\n\
                 track a\nA3:4>A5\nautomate a.waveform\n0\n{lanes}"
            ))
            .unwrap();
            render_offline(&song, 48000.0).map(|(l, _)| l).collect()
        };
        // normalized correlation of x[k] and x[k - lag] over a window
        let corr = |x: &[f32], at: usize, lag: usize| {
            let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
            for k in at..at + 9600 {
                let (a, b) = (x[k] as f64, x[k - lag] as f64);
                xy += a * b;
                xx += a * a;
                yy += b * b;
            }
            xy / (xx * yy).sqrt().max(1e-30)
        };
        // beat 1 is 0.4 s (sample 19200); a 1/16 is 4800 samples
        let plain = render("");
        let stut = render("automate a.stutter\n0 >1 16\n");
        assert!(corr(&plain, 30000, 4800) < 0.5, "the sweep alone repeats");
        assert!(
            corr(&stut, 30000, 4800) > 0.99,
            "a 1/16 stutter at 150 bpm: correlation {:.3} one repeat back",
            corr(&stut, 30000, 4800)
        );
        // the bus: a one-beat stop from beat 1 is over by beat 2 (0.8 s)
        let rms = |x: &[f32], a: usize, b: usize| {
            (x[a..b].iter().map(|v| (v * v) as f64).sum::<f64>() / (b - a) as f64).sqrt()
        };
        let stop = render("automate tape_stop\n0 >1 1\n");
        assert!(rms(&plain, 42000, 72000) > 0.01);
        assert!(rms(&stop, 42000, 72000) < 1e-4, "a stopped bus: rms {:.6}", rms(&stop, 42000, 72000));
        // before it engages, the mix is untouched
        assert_eq!(&stop[..19000], &plain[..19000]);
        // a reverse lane's opening 0 sets the reverser listening, so its
        // first slice (beat 1 to 2) is beat 0 to 1 played backwards
        let rev = render("automate a.reverse\n0 >1 4\n");
        let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
        for u in 500..18700 {
            let (a, b) = (rev[19200 + u] as f64, plain[19199 - u] as f64);
            xy += a * b;
            xx += a * a;
            yy += b * b;
        }
        let c = xy / (xx * yy).sqrt().max(1e-30);
        assert!(c > 0.95, "the first reversed slice against beat 0-1 backwards: {c:.3}");
    }

    /// The granular engine from the song format, on a track and on the
    /// bus. A track's cloud frozen during its first note (A4) keeps
    /// sounding A4 after the track has moved on to E5, which never gets
    /// into the frozen buffer; an unscoped engine an octave up moves the
    /// whole mix to 880 Hz.
    #[test]
    fn granular_lanes_reach_a_track_and_the_bus() {
        let render = |opts: &str, lanes: &str| -> Vec<f32> {
            let song = parse_song(&format!(
                "bpm 120\ngate 1\nautomate reverb_wet\n0\n\
                 track a {opts}\nA4:2 E5:2\nautomate a.waveform\n0\n{lanes}"
            ))
            .unwrap();
            render_offline(&song, 48000.0).map(|(l, _)| l).collect()
        };
        // a sinusoid's amplitude near f: Hann-windowed 1024-sample blocks
        let band = |x: &[f32], f: f64| -> f64 {
            let n = 1024;
            let blocks = x.len() / n;
            let mut sum = 0.0;
            for b in 0..blocks {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for i in 0..n {
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                    let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                    re += x[b * n + i] as f64 * w * ph.cos();
                    im += x[b * n + i] as f64 * w * ph.sin();
                }
                sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
            }
            sum / blocks as f64
        };
        let cloud = "gran=1 gran_size=80 gran_density=50 gran_pos=0.2 gran_spray=0.1";
        // beat 2 is 1 s (48000); the E5 plays 1-2 s
        let live = render(cloud, "");
        let frozen = render(cloud, "automate a.gran_freeze\n0 >1.5 1\n");
        let (lt, ft) = (&live[60000..90000], &frozen[60000..90000]);
        assert!(band(lt, 659.26) > 5.0 * band(lt, 440.0), "live, the cloud follows the track");
        assert!(
            band(ft, 440.0) > 20.0 * band(ft, 659.26),
            "frozen at beat 1.5: A4 {:.4}, E5 {:.4}",
            band(ft, 440.0),
            band(ft, 659.26)
        );
        // the bus engine, an octave up, grains in phase (a 1200-sample
        // clock is 11 cycles of 440 Hz)
        let bus = render(
            "",
            "automate gran\n1\nautomate gran_pitch\n12\nautomate gran_size\n60\n\
             automate gran_density\n40\n",
        );
        let b = &bus[20000..44000];
        assert!(band(b, 880.0) > 10.0 * band(b, 440.0), "the whole mix an octave up");
        // and a song that never touches it builds none: the plain track
        let plain = render("", "");
        let wire = render("gran=0", "");
        assert_eq!(plain.len(), wire.len());
        let worst = plain.iter().zip(&wire).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "gran=0 is a wire on the strip: {worst}");
    }

    /// The granular send from the song format: a track's `gran_send=`
    /// feeds the send engine, whose `grains` line puts every grain an
    /// octave up (a one-interval pitch set), so 880 Hz appears in the mix
    /// beside the track's own 440; a track that sends nothing stays out of
    /// the cloud; and with no send there is no cloud at all.
    #[test]
    fn the_granular_send_hears_only_what_is_sent() {
        let render = |text: &str| -> Vec<f32> {
            let song = parse_song(&format!(
                "bpm 120\ngate 1\nautomate reverb_wet\n0\n\
                 grains gran_size=60 gran_density=40 gran_pos=0.2 gran_pitches=12\n{text}"
            ))
            .unwrap();
            render_offline(&song, 48000.0).map(|(l, _)| l).collect()
        };
        let band = |x: &[f32], f: f64| -> f64 {
            let n = 1024;
            let blocks = x.len() / n;
            let mut sum = 0.0;
            for b in 0..blocks {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for i in 0..n {
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                    let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                    re += x[b * n + i] as f64 * w * ph.cos();
                    im += x[b * n + i] as f64 * w * ph.sin();
                }
                sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
            }
            sum / blocks as f64
        };
        let tracks = |send: &str| {
            format!(
                "track a {send}\nA4:4\nautomate a.waveform\n0\n\
                 track b\nC5:4\nautomate b.waveform\n0\n"
            )
        };
        let sent = render(&tracks("gran_send=1"));
        let dry = render(&tracks("gran_send=0"));
        let (s, d) = (&sent[30000..80000], &dry[30000..80000]);
        let c6 = 2.0 * 523.25;
        assert!(band(s, 880.0) > 0.3 * band(s, 440.0), "the send's octave: {:.4}", band(s, 880.0));
        assert!(band(s, c6) < 0.05 * band(s, 880.0), "b sent nothing: {:.4}", band(s, c6));
        assert!(
            band(s, 880.0) > 20.0 * band(d, 880.0),
            "no send, no cloud: 880 Hz {:.5} sent, {:.5} not",
            band(s, 880.0),
            band(d, 880.0)
        );
        // the dry tracks are untouched by the send's presence
        assert!((band(s, 440.0) / band(d, 440.0) - 1.0).abs() < 0.05);
        // a lane on the send, and the refusals
        assert!(parse_song("track a gran_send=1\nA4\nautomate grains.gran_density\n10 80:4\n").is_ok());
        for bad in [
            "track grains\nA4\n",
            "track a\nA4\nautomate grains.cutoff\n100\n",
            "track a gran_pitches=30\nA4\n",
            "track a gran_pitches=0,x\nA4\n",
            "gran_pitches\ntrack a\nA4\n",
            // a set with no engine to draw it
            "track a gran_pitches=0,12\nA4\n",
            "gran_pitches 0,12\ntrack a\nA4\n",
            "grains gran_pitches=0,12\ntrack a\nA4\n",
            "grains cutoff=100\ntrack a\nA4\n",
        ] {
            assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
        }
    }

    /// spec_freeze holds a frame on any track: a synth, a 909 kit and a
    /// string instrument, each frozen mid-note, keep sounding long after
    /// the dry track has gone quiet.
    #[test]
    fn spectral_freeze_works_on_any_track() {
        let tail = |track: &str, freeze: bool| -> f64 {
            let lane = if freeze { "automate t.spec_freeze\n0 >0.25 1\n" } else { "" };
            let song = parse_song(&format!(
                "bpm 120\ngate 1\ntail 2\nautomate reverb_wet\n0\n{track}\n{lane}"
            ))
            .unwrap();
            render_offline(&song, 48000.0).skip(72000).take(24000).map(|(l, r)| (l * l + r * r) as f64).sum()
        };
        for track in ["track t\nA4:0.5", "track t kit=909\nBD:0.5", "track t string\nA3:0.5"] {
            let (held, dry) = (tail(track, true), tail(track, false));
            assert!(held > 1000.0 * dry.max(1e-12), "{track}: frozen {held:.3e}, dry {dry:.3e}");
        }
    }

    /// The spectral inserts from the song format. A track frozen during
    /// its first note (A4) holds A4 after moving on to E5, which never
    /// gets through; a track morphed fully toward a muted track (`gain=0`
    /// keeps feeding the morph) sounds as that track; an unscoped pitch
    /// lane moves the whole mix an octave.
    #[test]
    fn spectral_lanes_reach_a_track_a_source_and_the_bus() {
        let render = |text: &str| -> Vec<f32> {
            let song = parse_song(&format!("bpm 120\ngate 1\nautomate reverb_wet\n0\n{text}")).unwrap();
            render_offline(&song, 48000.0).map(|(l, _)| l).collect()
        };
        let band = |x: &[f32], f: f64| -> f64 {
            let n = 4096;
            let blocks = x.len() / n;
            let mut sum = 0.0;
            for b in 0..blocks {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for i in 0..n {
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                    let ph = std::f64::consts::TAU * f * i as f64 / 48000.0;
                    re += x[b * n + i] as f64 * w * ph.cos();
                    im += x[b * n + i] as f64 * w * ph.sin();
                }
                sum += (re * re + im * im).sqrt() / (0.25 * n as f64);
            }
            sum / blocks as f64
        };
        let sines = "automate a.waveform\n0\n";
        // the E5 plays 1-2 s
        let frozen = render(&format!("track a\nA4:2 E5:2\n{sines}automate a.spec_freeze\n0 >1.5 1\n"));
        let f = &frozen[60000..90000];
        assert!(
            band(f, 440.0) > 50.0 * band(f, 659.26),
            "frozen at beat 1.5: A4 {:.4}, E5 {:.4}",
            band(f, 440.0),
            band(f, 659.26)
        );
        let morph = render(&format!(
            "track b gain=0\nE5:4\nautomate b.waveform\n0\n\
             track a spec_from=b spec_morph=1\nA4:4\n{sines}"
        ));
        let m = &morph[30000..80000];
        assert!(band(m, 659.26) > 50.0 * band(m, 440.0), "morphed all the way to the muted E5");
        assert!(band(m, 659.26) > 0.01, "the morph is too quiet: {:.4}", band(m, 659.26));
        let bus = render(&format!("track a\nA4:4\n{sines}automate spec_pitch\n12\n"));
        let b = &bus[30000..80000];
        assert!(band(b, 880.0) > 30.0 * band(b, 440.0), "the whole mix an octave up");
        assert!(parse_song("track a spec_from=nope\nA4\n").is_err());
        assert!(parse_song("track a spec_from=a\nA4\n").is_err());
    }

    /// Bodies from the song format: a short note inside a cathedral rings
    /// on for seconds where the dry note has stopped, on a track and across
    /// the bus alike; a morph from a room to the cathedral rings longer the
    /// further it goes; and a body lane with no body to turn is refused.
    #[test]
    fn body_lanes_put_a_track_inside_a_body() {
        let tail = |text: &str| -> f64 {
            let song = parse_song(&format!("bpm 120\ngate 1\ntail 3\nautomate reverb_wet\n0\n{text}")).unwrap();
            let out = render_offline(&song, 48000.0);
            out.skip(72000).take(48000).map(|(l, r)| (l * l + r * r) as f64).sum()
        };
        let dry = tail("track a\nA4:0.5\n");
        let inside = tail("track a body=cathedral\nA4:0.5\n");
        let bus = tail("body cathedral\ntrack a\nA4:0.5\n");
        assert!(inside > 1000.0 * dry.max(1e-9), "the cathedral rings on: {inside:.3e} against {dry:.3e} dry");
        assert!(bus > 1000.0 * dry.max(1e-9), "the bus cathedral rings on: {bus:.3e}");
        let room = tail("track a body=room..cathedral\nA4:0.5\n");
        let half = tail("track a body=room..cathedral body_morph=0.5\nA4:0.5\n");
        let full = tail("track a body=room..cathedral body_morph=1\nA4:0.5\n");
        assert!(room < half && half < full, "the morph lengthens the ring: {room:.3e} {half:.3e} {full:.3e}");
        assert!(parse_song("track a body=nope\nA4\n").is_err());
        assert!(parse_song("track a\nA4\nautomate a.body_mix\n0.5\n").is_err());
        assert!(parse_song("track a\nA4\nautomate body_morph\n0.5\n").is_err());
        assert!(parse_song("body\ntrack a\nA4\n").is_err());
    }

    /// Binaural placement from the song format: a lane sweeping a track
    /// from the left (-90) to the right (+90) moves the louder ear with it,
    /// a track-line `azimuth=90` leads in the right ear, and a placement
    /// with no track is refused.
    #[test]
    fn binaural_lanes_place_a_track() {
        let render = |text: &str| -> (Vec<f32>, Vec<f32>) {
            let song = parse_song(&format!("bpm 120\ngate 1\nautomate reverb_wet\n0\n{text}")).unwrap();
            render_offline(&song, 48000.0).unzip()
        };
        let rms = |x: &[f32]| (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len() as f64).sqrt();
        let (l, r) = render("track a\nA4:8\nautomate a.azimuth\n-90 R:2 90:2 R:4\n");
        // beats 0-2 left (0-1 s), beats 4-8 right (2-4 s)
        let early = 20.0 * (rms(&l[12000..44000]) / rms(&r[12000..44000])).log10();
        let late = 20.0 * (rms(&r[110000..180000]) / rms(&l[110000..180000])).log10();
        assert!(early > 3.0, "at -90 the left ear is louder by {early:.1} dB");
        assert!(late > 3.0, "at +90 the right ear is louder by {late:.1} dB");
        // the right ear hears a click first: cross-correlate the two ears
        let (l, r) = render("track a azimuth=90 distance=2\nA4:2\n");
        let lag = (-60i32..=60)
            .max_by(|&a, &b| {
                let c = |k: i32| -> f64 {
                    (20000..40000).map(|n| l[n] as f64 * r[(n as i32 - k) as usize] as f64).sum()
                };
                c(a).total_cmp(&c(b))
            })
            .unwrap();
        assert!((25..=38).contains(&lag), "the left ear lags the right by {lag} samples");
        assert!(parse_song("track a\nA4\nautomate azimuth\n90\n").is_err());
    }

    /// A `sample=` track becomes a sampler slot on its own channel, its
    /// notes route there, `automate <track>.smp_*` follows, and the whole
    /// path — DSL to tape deck to bus — makes sound.
    #[test]
    fn sampler_tracks_play_the_tape_deck() {
        use crate::sampler::SAMPLER_CHANNEL_BASE;
        let wav = write_test_wav("patina-sampler-test.wav");
        let song = parse_song(&format!(
            "bpm 120\n\
             track keys sample={wav} root=C4 loop xfade=0.02 attack=0.01 release=0.3\n\
             C4:2 G4:2\n\
             automate keys.smp_pitch\n\
             0 -12:2@lin\n"
        ))
        .unwrap();
        assert_eq!(song.samplers.len(), 1);
        assert_eq!(song.samplers[0].cfg.root, 60);
        assert!(song.samplers[0].cfg.loop_pts.is_some());

        let ons: Vec<u16> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { channel, .. } => Some(channel),
                _ => None,
            })
            .collect();
        assert_eq!(ons, vec![SAMPLER_CHANNEL_BASE, SAMPLER_CHANNEL_BASE]);
        assert!(song.events.iter().any(|e| matches!(
            e.kind,
            EventKind::Param { param: Param::SmpPitch, channel, .. }
                if channel == SAMPLER_CHANNEL_BASE
        )));

        let frames: Vec<_> = render_offline(&song, 48000.0).collect();
        let peak = frames
            .iter()
            .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
        assert!(peak > 0.05, "the tape deck should be audible, peak={peak}");
        assert!(frames.iter().all(|&(l, r)| l.is_finite() && r.is_finite()));

        // Vintage converters, tempo-fit, and the slot filter parse into
        // the slot config; beats= solves the varispeed for the tempo
        let song = parse_song(&format!(
            "bpm 120\n\
             track chop sample={wav} chop=4 bits=12 rate=26040 cutoff=1200 res=0.4 beats=1\n\
             C4:1\n"
        ))
        .unwrap();
        let cfg = &song.samplers[0].cfg;
        assert!(cfg.zoh, "bits=/rate= should enable the ZOH DAC");
        assert_eq!(song.samplers[0].data.rate, 26040);
        assert!((cfg.cutoff - 1200.0).abs() < 1e-3);
        assert!((cfg.res - 0.4).abs() < 1e-3);
        // reel is 0.5 s; 1 beat at 120 bpm is 0.5 s -> unity speed
        assert!(
            (cfg.speed - 1.0).abs() < 0.02,
            "beats fit speed {}",
            cfg.speed
        );

        // grammar errors
        assert!(
            parse_song("bpm 120\ntrack a root=C3\nC4\n").is_err(),
            "sampler options need sample="
        );
        assert!(
            parse_song(&format!("bpm 120\ntrack a sample={wav} bits=2\nC4\n")).is_err(),
            "bits out of range"
        );
        assert!(
            parse_song(&format!("bpm 120\ntrack a sample={wav} loop=0.5:0.1\nC4\n")).is_err(),
            "backwards loop points"
        );
        assert!(
            parse_song(&format!("bpm 120\ntrack a sample={wav} mode=maybe\nC4\n")).is_err(),
            "unknown play mode"
        );
    }

    #[test]
    fn bundled_songs_parse() {
        for text in [
            include_str!("../songs/vox-humana.song"),
            include_str!("../songs/ferris-wheel.song"),
            include_str!("../songs/grid-runner.song"),
            include_str!("../songs/tide-engine.song"),
            include_str!("../songs/polaris.song"),
            include_str!("../songs/pressure-lines.song"),
        ] {
            let events = parse_song(text).unwrap().events;
            assert!(!events.is_empty());
            for pair in events.windows(2) {
                assert!(pair[0].time <= pair[1].time);
            }
        }
    }

    #[test]
    fn sharps_survive_comment_stripping() {
        // F#4 must not be truncated as a comment; trailing comments after
        // whitespace still work
        let events = parse_song("bpm 120\ntrack a\nF#4 [G2 F#3]:2 # a comment\n")
            .unwrap()
            .events;
        let ons = events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .count();
        assert_eq!(ons, 3);
    }

    /// Cards rendered on several threads and summed in voice order must be
    /// the serial render, sample for sample: the pool is a speedup, never a
    /// different instrument.
    #[test]
    fn parallel_cards_are_bit_identical() {
        let song = parse_song(
            "bpm 120\ntail 0.5\n\
             track pad patch=tidewater\n[C3 E3 G3 B3]:4 [F3 A3 C4]:4\n\
             track lead patch=init echo_send=0.3\n(C5:0.5 G4:0.5 E5:1)x4\n\
             automate cutoff\n400 3000:8@exp\n",
        )
        .unwrap();
        let serial: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        let parallel: Vec<(f32, f32)> =
            render_offline(&song, 48000.0).with_card_lanes(3).collect();
        // after a stall the owner renders alone for a while, then hands the
        // cards back to the lanes: still the same render
        let stalled: Vec<(f32, f32)> = render_offline(&song, 48000.0)
            .with_card_lanes(3)
            .with_stalled_lanes(50_000)
            .collect();
        for (name, other) in [("parallel", &parallel), ("after a stall", &stalled)] {
            assert_eq!(serial.len(), other.len());
            for (i, (s, p)) in serial.iter().zip(other.iter()).enumerate() {
                assert!(
                    s.0.to_bits() == p.0.to_bits() && s.1.to_bits() == p.1.to_bits(),
                    "sample {i}: serial {s:?} vs {name} {p:?}"
                );
            }
        }
    }

    /// `spread_mode=1` fans a chord out from its bass the same way every
    /// time it is struck: the lowest note in the middle, then right, left,
    /// right and left again a step wider each pair; a note let go frees
    /// its slot for the next; `spread_card=` starts a track further out.
    #[test]
    fn a_fan_track_spreads_each_chord_from_its_bass() {
        // L/R balance (dB, + = left) of the partial at `hz` over 0.5..1.5 s
        let balance = |text: &str, hz: f32| -> f32 {
            let song = parse_song(text).unwrap();
            let out: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
            let (mut l, mut r) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
            for (i, (a, b)) in out[24000..72000].iter().enumerate() {
                let ph = std::f64::consts::TAU * hz as f64 * (24000 + i) as f64 / 48000.0;
                let (c, s) = (ph.cos(), ph.sin());
                l = (l.0 + *a as f64 * c, l.1 + *a as f64 * s);
                r = (r.0 + *b as f64 * c, r.1 + *b as f64 * s);
            }
            (10.0 * ((l.0 * l.0 + l.1 * l.1) / (r.0 * r.0 + r.1 * r.1)).log10()) as f32
        };
        // a fan track: spread 0.8, its notes from slot `card` on
        let fan = |name: &str, card: u32, notes: &str| {
            format!(
                "track {name} patch=init\n{notes}\nautomate {name}.spread\n0.8\n\
                 automate {name}.spread_mode\n1\nautomate {name}.spread_card\n{card}\n"
            )
        };
        let song = |tracks: String| format!("bpm 120\ntail 0\nautomate reverb_wet\n0\n{tracks}");
        // slot 1 at a quarter of 0.85 * spread to the right: L/R -2.34 dB
        let theta = (1.0 + 0.25 * 0.85 * 0.8f32) * std::f32::consts::FRAC_PI_4;
        let step = 20.0 * (theta.sin() / theta.cos()).log10();
        let chord = song(fan("pad", 0, "[C3 E3 G3]:4"));
        let (c, e, g) = (
            balance(&chord, 130.81),
            balance(&chord, 164.81),
            balance(&chord, 196.0),
        );
        assert!(c.abs() < 0.1, "the bass sits in the middle: {c:.2} dB");
        assert!((e + step).abs() < 0.2, "the second note sits right: {e:.2} dB");
        assert!((g - step).abs() < 0.2, "the third note sits left: {g:.2} dB");
        // struck after a four-note chord, the same chord lands the same way
        let again = song(fan("pad", 0, "[C2 D3 F3 A3]:1 [C3 E3 G3]:4"));
        let e_again = balance(&again, 164.81);
        assert!((e_again - e).abs() < 0.05, "E3 moved: {e:.2} then {e_again:.2} dB");
        let held = song(fan("pad", 0, "C3:6") + &fan("pad2", 2, "E3:6"));
        let (c2, e2) = (balance(&held, 130.81), balance(&held, 164.81));
        assert!(c2.abs() < 0.1, "a track's own first note is its slot 0: {c2:.2} dB");
        assert!(
            (e2 - step).abs() < 0.2,
            "spread_card=2 puts the part's first note on slot 2: {e2:.2} dB"
        );
    }

    /// A card one track let go of starts the next track's note from that
    /// track's patch at rest: a driven, key-synced analog sine (kick808)
    /// that takes over a bright digital pad's idle cards attacks as
    /// cleanly as it does alone (the stale open filter and coupling charge
    /// made a click 50 dB over the note's own top end).
    #[test]
    fn a_card_that_changes_hands_carries_nothing_over() {
        let pad = "track pad patch=init\n([C3 G3 C4 E4 B4]:0.25 R:1.75)x4\n\
                   automate pad.circuit\n2\nautomate pad.cutoff\n20000\n\
                   automate pad.release\n0.01\n";
        let kick = "track k patch=kick808\n(R:1 C2:0.5 R:0.5)x4\n";
        let top_end = |text: &str, solo: u16| -> Vec<f32> {
            let song = parse_song(text).unwrap();
            let out: Vec<(f32, f32)> = render_offline_solo(&song, 48000.0, Some(solo)).collect();
            // a 4-pole 3 kHz high-pass (two cascaded 2-pole RBJ sections)
            let (w, q) = (
                std::f32::consts::TAU * 3000.0 / 48000.0,
                std::f32::consts::FRAC_1_SQRT_2,
            );
            let (cw, al) = (w.cos(), w.sin() / (2.0 * q));
            let a0 = 1.0 + al;
            let b = [
                (1.0 + cw) / 2.0 / a0,
                -(1.0 + cw) / a0,
                (1.0 + cw) / 2.0 / a0,
            ];
            let a = [-2.0 * cw / a0, (1.0 - al) / a0];
            let mut x: Vec<f32> = out.iter().map(|f| 0.5 * (f.0 + f.1)).collect();
            for _ in 0..2 {
                let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0, 0.0, 0.0);
                for v in x.iter_mut() {
                    let y = b[0] * *v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                    (x2, x1, y2, y1) = (x1, *v, y1, y);
                    *v = y;
                }
            }
            // each kick's first 20 ms (beats 1, 3, 5, 7 at 120 bpm)
            (0..4)
                .map(|k| {
                    let a = (0.5 + k as f32) * 48000.0;
                    let a = a as usize;
                    x[a..a + 960].iter().fold(0.0f32, |m, v| m.max(v.abs()))
                })
                .collect()
        };
        let alone = top_end(&format!("bpm 120\ntail 0\n{kick}"), 1);
        let after_pad = top_end(&format!("bpm 120\ntail 0\n{pad}{kick}"), 2);
        for (k, (a, p)) in alone.iter().zip(&after_pad).enumerate() {
            let db = 20.0 * (p / a.max(1e-9)).log10();
            assert!(
                db.abs() < 6.0,
                "kick {k}: top end {db:.1} dB off its solo render ({p} vs {a})"
            );
        }
    }

    /// `( ... )xN` groups expand to N repetitions; `>B` seeks the track
    /// cursor to absolute beat B, in both note and automation tracks.
    #[test]
    fn repeat_groups_and_seek_tokens() {
        let song = parse_song("bpm 120\ntrack a\n(C4:1)x4\n>10 E4:1\n").unwrap();
        let ons: Vec<(f64, u8)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { note, .. } => Some((e.time, note)),
                _ => None,
            })
            .collect();
        assert_eq!(ons.len(), 5);
        assert_eq!(ons[0], (0.0, 60));
        assert_eq!(ons[3], (1.5, 60)); // beat 3 at 120 bpm
        assert_eq!(ons[4], (5.0, 64)); // sought to beat 10
                                       // nesting expands innermost-first
        let song = parse_song("bpm 120\ntrack a\n((C4:1)x2 D4:1)x2\n").unwrap();
        let pitches: Vec<u8> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert_eq!(pitches, vec![60, 60, 62, 60, 60, 62]);
        // seek works in automation too
        let song = parse_song("bpm 60\ntrack a\nC4:20\nautomate cutoff\n400 >16 800:2\n").unwrap();
        let last = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param {
                    param: Param::Cutoff,
                    value,
                    ..
                } => Some((e.time, value)),
                _ => None,
            })
            .last()
            .unwrap();
        assert_eq!(last.0, 18.0); // ramp ends at beat 18 = 18 s at 60 bpm
        assert!((last.1 - 800.0).abs() < 0.5);
        assert!(parse_song("track a\n(C4:1\n").is_err());
    }

    /// Channel patches build on the NEUTRAL base — nothing inherited from
    /// the live panel's musical defaults — and `waveform` acts as the
    /// same all-three-oscillators macro it is everywhere else.
    #[test]
    fn patch_base_is_neutral_and_waveform_is_a_macro() {
        let p = params_from_patch("waveform 0\n").unwrap();
        assert_eq!(p.osc2_level, 0.0, "no inherited second oscillator");
        assert_eq!(p.osc3_level, 0.0);
        assert_eq!(p.detune, 0.0);
        assert_eq!(p.sub, 0.0);
        assert_eq!(p.saturation, 0.0, "no inherited saturation stage");
        assert!(matches!(p.waveform, Waveform::Sine));
        assert!(
            matches!(p.osc2_wave, Waveform::Sine),
            "macro sets all three"
        );
        assert!(matches!(p.osc3_wave, Waveform::Sine));
        // per-osc override after the macro still wins
        let p = params_from_patch("waveform 0\nosc2_wave 2\n").unwrap();
        assert!(matches!(p.osc2_wave, Waveform::Sawtooth));
    }

    /// Per-track patches: `patch=` gives the track its own channel with a
    /// parameter snapshot, and `automate <track>.<param>` targets it.
    #[test]
    fn per_track_patches_and_dotted_automation() {
        let song = parse_song(
            "bpm 120\n\
             track lead vel=0.9 patch=init\n\
             C5:2\n\
             track pad\n\
             [C3 G3]:4\n\
             automate lead.cutoff\n\
             400 4000:2@exp\n\
             automate cutoff\n\
             2000\n",
        )
        .unwrap();
        // patch track -> channel 1; the bare pad now gets its own
        // private channel too (2) instead of squatting on the panel
        assert_eq!(song.channels.len(), 2, "patch channel + bare-track channel");
        // lead notes carry channel 1, pad notes channel 0
        let lead_on = song.events.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::NoteOn {
                    note: 72,
                    channel: 1,
                    ..
                }
            )
        });
        let pad_on = song.events.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::NoteOn {
                    note: 48,
                    channel: 2,
                    ..
                }
            )
        });
        assert!(lead_on && pad_on);
        // dotted automation tagged to channel 1, plain to channel 0
        let tagged = song.events.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::Param {
                    param: Param::Cutoff,
                    channel: 1,
                    ..
                }
            )
        });
        let global = song.events.iter().any(|e| {
            matches!(
                e.kind,
                EventKind::Param {
                    param: Param::Cutoff,
                    channel: 0,
                    ..
                }
            )
        });
        assert!(tagged && global);
        // unknown track name in dotted automation is an error
        assert!(parse_song("track a\nC4\nautomate ghost.cutoff\n400\n").is_err());
    }

    /// A guitar track: chords strum, notes pluck, spans become seconds,
    /// knobs and track options parse, mistakes name the token.
    #[test]
    fn guitar_track_parses() {
        use crate::guitar::GtrEvent;
        let song = parse_song(
            "bpm 120\n\
             track g guitar=nylon capo=2 tune=dropd grid=0.25 gtr_pos=0.12 gtr_strum=0.03 vel=0.7\n\
             C:4=d.du.udud.du.udu | G:4 | (3/5:0.5s7:0.5 2/8b2:1r:1)x2\n\
             >20 X:1 [E2 B2 E3]\n\
             automate g.gtr_palm\n0 1:4\n",
        )
        .unwrap();
        let gtr: Vec<(f64, &GtrEvent)> = song
            .events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::Guitar { ev, channel, .. } => {
                    assert!(*channel >= crate::physical::INSTRUMENT_CHANNEL_BASE);
                    Some((e.at(), ev))
                }
                _ => None,
            })
            .collect();
        assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Strum { .. })));
        assert!(!gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Nop)));
        // the bend's span: 1 beat at 120 bpm = 0.5 s
        assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Bend { semis, secs, .. }
            if *semis == 2.0 && (*secs - 0.5).abs() < 1e-9)));
        // the slide's event carries half its segment, 0.25 beat at 120 bpm
        // = 0.125 s (the instrument caps it at gtr_slide, 0.12 s)
        assert!(gtr.iter().any(|(_, e)| matches!(e, GtrEvent::Slide { secs, .. }
            if (*secs - 0.125).abs() < 1e-6)));
        // the stop at beat 20 = 10 s
        assert!(gtr.iter().any(|(t, e)| (*t - 10.0).abs() < 1e-9
            && matches!(e, GtrEvent::Damp { s: 255, .. })));
        // sorted: within a beat, damps before frets before plucks
        assert!(song.events.windows(2).all(|w| w[0].time <= w[1].time));
        for (song, want) in [
            ("track g guitar\n7/3\n", "token '7/3'"),
            ("track g guitar\nC:2=d.du.udu\n", "longer than"),
            ("track g guitar=banjo\nC\n", "guitar=banjo"),
            ("track g guitar capo=13\nC\n", "capo=13"),
            ("track g capo=2\nC4\n", "belong to a guitar"),
            ("track g string gtr_pos=0.2\nC4\n", "gtr_pos"),
        ] {
            match parse_song(song) {
                Ok(_) => panic!("{song:?} parsed"),
                Err(e) => assert!(e.contains(want), "{song:?}: {e}"),
            }
        }
    }

    /// A slack string under a stepped `gtr_action` lane (the report: five
    /// strings let down to A1, a 96/s plectrum tremolo, the action stepped
    /// 0.2 <-> 1.2 or 0.2 <-> 2.0 at 27 Hz) used to blow up: a raw peak
    /// pinned at full scale, then silence for the rest of the song. Each
    /// passage stays finite, within 2.5x the peak of the same tremolo with
    /// the action held at either end, and still sounds in its last half
    /// second.
    #[test]
    fn stepped_action_on_slack_strings_stays_bounded() {
        let order = [6, 2, 4, 1, 5, 3];
        let render = |lane: &str| -> Vec<f32> {
            let picks: Vec<String> = (0..288).map(|k| format!("{}/0:0.0104167@1.000", order[k % 6])).collect();
            let text = format!(
                "bpm 60\ntail 0.5\n\
                 track g guitar=steel tune=A1,A1+9c,A1-13c,A1+22c,A1-6c,A2+16c gtr_finger=0 gtr_pos=0.08 gtr_human=0.3\n\
                 {}\nautomate g.gtr_action\n{lane}\n",
                picks.join(" ")
            );
            let song = parse_song(&text).unwrap();
            render_offline(&song, 48000.0).map(|(l, r)| l.abs().max(r.abs())).collect()
        };
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, &v| a.max(v));
        let rms = |x: &[f32]| (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        // the last half second of the tremolo (it runs 3 s)
        let end = |x: &[f32]| x[(2.5 * 48000.0) as usize..(3.0 * 48000.0) as usize].to_vec();
        // the references: the same tremolo with the action held at either end
        let held = |a: f64| {
            let x = render(&format!("{a} {a}:3"));
            assert!(x.iter().all(|v| v.is_finite()) && peak(&x) > 0.0);
            (peak(&x), rms(&end(&x)))
        };
        let low = held(0.2);
        for hi in [1.2, 2.0] {
            let high = held(hi);
            let (p0, r0) = (low.0.max(high.0), low.1.min(high.1));
            let x = render(&format!("{{0.2 + {}*(0.5 + 0.5*square(27*s))}}:3@1024", hi - 0.2));
            let (p, r) = (peak(&x), rms(&end(&x)));
            println!("action 0.2 <-> {hi} at 27 Hz: peak {p:.3} (held {p0:.3}), last 0.5 s rms {r:.4} (held {r0:.4})");
            assert!(x.iter().all(|v| v.is_finite()), "0.2 <-> {hi}: not finite");
            assert!(p < 2.5 * p0, "0.2 <-> {hi}: peak {p} against {p0} held");
            assert!(r > 0.3 * r0, "0.2 <-> {hi}: silent at the end (rms {r} against {r0} held)");
        }
    }

    /// Velocity response and mono mode are voice-level patch lines: the
    /// neutral base keeps the original response, a patch sets them, a
    /// saved patch carries them, and per-track automation reaches them.
    #[test]
    fn velocity_and_mono_are_patch_lines() {
        let p = params_from_patch("").unwrap();
        assert_eq!((p.vel_amp, p.vel_filter, p.mono), (0.7, 0.8, false));
        let p = params_from_patch("vel_amp 0.25\nvel_filter 2.5\nmono 1\n").unwrap();
        assert_eq!((p.vel_amp, p.vel_filter, p.mono), (0.25, 2.5, true));
        let back = params_from_patch(&crate::patch::serialize(&p)).unwrap();
        assert_eq!(
            (back.vel_amp, back.vel_filter, back.mono),
            (0.25, 2.5, true)
        );

        let song = parse_song(
            "bpm 120\n\
             track lead\n\
             C4 D4\n\
             automate lead.mono\n\
             1\n\
             automate lead.vel_filter\n\
             2\n",
        )
        .unwrap();
        let lead = song.tracks.iter().find(|(n, _)| n == "lead").unwrap().1;
        for want in [Param::MonoSel, Param::VelFilter] {
            assert!(
                song.events.iter().any(|e| matches!(
                    e.kind,
                    EventKind::Param { param, channel, .. } if param == want && channel == lead
                )),
                "`automate lead.{}` did not land on the track",
                want.name()
            );
        }
    }

    #[test]
    fn parse_errors() {
        assert!(parse_song("track a\nnot_a_note\n").is_err());
        assert!(parse_song("C4\n").is_err()); // notes before any track
        assert!(parse_song("bpm 100\n").is_err()); // no events at all
    }

    /// Drum tracks: `kit=` routes the track to the rhythm section, drum
    /// names parse to GM notes, and the whole path — DSL to board to bus —
    /// produces audio through the ordinary offline render.
    #[test]
    fn drum_tracks_trigger_the_rhythm_section() {
        let song = parse_song(
            "bpm 120\n\
             track beat kit=909 len=0.5\n\
             BD CH SD [BD OH]@1 | RS CP BD:1\n",
        )
        .unwrap();
        // Every note event carries the drum channel
        let all_drum = song.events.iter().all(|e| match e.kind {
            EventKind::NoteOn { channel, .. } | EventKind::NoteOff { channel, .. } => {
                channel == crate::drums::DRUM_CHANNEL
            }
            _ => true,
        });
        assert!(all_drum, "kit= tracks must route every note to the board");
        // Drum names outside a kit= track stay errors
        assert!(parse_song("bpm 120\ntrack a\nBD\n").is_err());
        // Another kit name is refused, not ignored
        assert!(parse_song("bpm 120\ntrack beat kit=808\nBD\n").is_err());

        let frames: Vec<_> = render_offline(&song, 48000.0).collect();
        let peak = frames
            .iter()
            .fold(0.0f32, |a, &(l, r)| a.max(l.abs()).max(r.abs()));
        assert!(peak > 0.05, "the beat should be audible, peak={peak}");
    }

    /// Drum knobs are ordinary parameters: unscoped automation lands on
    /// the live panel (and every kit's board) like a patch line or a knob.
    #[test]
    fn drum_params_automate_globally() {
        let song = parse_song(
            "bpm 120\n\
             track beat kit=909\n\
             BD:8\n\
             automate bd_drive\n\
             0.1 0.9:4@lin\n",
        )
        .unwrap();
        let mut vm = VoiceManager::new(48000.0, 4);
        for e in &song.events {
            dispatch(&mut vm, &e.kind);
        }
        assert!(
            (vm.params.bd_drive - 0.9).abs() < 1e-3,
            "bd_drive automation should land on the shared panel, got {}",
            vm.params.bd_drive
        );
    }

    /// Kick glide controls (`bd_sweep_time`, `bd_sweep_curve`) automate both
    /// globally and scoped per kit track without leaking across boards.
    #[test]
    fn kick_sweep_glide_automates_globally_and_per_kit() {
        let song = parse_song(
            "bpm 120
             tail 0.6
             track stock kit=909
             BD:4
             track glide kit=909
             BD:4
             automate glide.bd_sweep
0.72
             automate glide.bd_sweep_time
0.18
             automate glide.bd_sweep_curve
0.25
             automate glide.bd_attack
0.0
             automate glide.bd_drive
0.0
",
        )
        .unwrap();
        let mut vm = VoiceManager::new(48000.0, 4);
        register_channels(&mut vm, &song);
        for e in &song.events {
            dispatch(&mut vm, &e.kind);
        }
        // Scoped automation on board 1 must not move board 0's panel.
        assert_eq!(vm.params.bd_sweep_time, 0.0);
        assert_eq!(vm.params.bd_sweep_curve, 0.0);
        // Board 1's stem must actually differ from board 0's stock kick.
        let stock_stem = stem_bits(&song, channel_of(&song, "stock"));
        let glide_stem = stem_bits(&song, channel_of(&song, "glide"));
        assert_ne!(stock_stem, glide_stem);

        // Unscoped automation lands on the shared panel.
        let global = parse_song(
            "bpm 120
             track beat kit=909
             BD:4
             automate bd_sweep_time
0.22
             automate bd_sweep_curve
-0.3
",
        )
        .unwrap();
        let mut vm2 = VoiceManager::new(48000.0, 4);
        for e in &global.events {
            dispatch(&mut vm2, &e.kind);
        }
        assert!((vm2.params.bd_sweep_time - 0.22).abs() < 1e-4);
        assert!((vm2.params.bd_sweep_curve - (-0.3)).abs() < 1e-4);
    }


    /// One stem's samples, bit for bit: `channel` soloed through the
    /// full engine.
    fn stem_bits(song: &Song, channel: u16) -> Vec<(u32, u32)> {
        render_offline_solo(song, 48000.0, Some(channel))
            .map(|(l, r)| (l.to_bits(), r.to_bits()))
            .collect()
    }

    fn channel_of(song: &Song, track: &str) -> u16 {
        song.tracks.iter().find(|(t, _)| t == track).unwrap().1
    }

    fn stem_of(song: &Song, track: &str) -> Vec<(f32, f32)> {
        render_offline_solo(song, 48000.0, Some(channel_of(song, track))).collect()
    }

    fn energy_of(x: &[(f32, f32)]) -> f64 {
        x.iter().map(|&(l, r)| (l * l + r * r) as f64).sum()
    }

    /// Additive tracks: the harmonic voice and a `partials` table of the
    /// song's own, knobs on the track line and automated per track. A
    /// held note sits within 3 dB of a synth note at the same velocity.
    #[test]
    fn additive_tracks_parse_and_sound() {
        let song = parse_song(
            "automate reverb_wet\n0\ntail 0.1\n\
             partials organ 1 2:0.5 3:0.3:-0.5 4.2:0.2:0.5\n\
             track synth vel=1\nC3:4\n\
             track pad additive vel=1 attack=0.01 add_partials=128\nC3:4\n\
             track org additive=organ add_tilt=0 add_width=0.5\n[C3 G3]:4\n\
             automate pad.add_comb_depth\n0.8\n\
             automate pad.add_comb_phase\n0 30:4\n",
        )
        .unwrap();
        let rms = |t: &str| {
            let x = stem_of(&song, t);
            let seg = &x[24000..72000];
            10.0 * (energy_of(seg) / (2.0 * seg.len() as f64)).log10()
        };
        let (synth, pad) = (rms("synth"), rms("pad"));
        assert!((pad - synth).abs() < 3.0, "pad {pad:.1} dB vs synth {synth:.1} dB");
        assert!(rms("org") > synth - 10.0);
        // the organ table's 4.2 partial sounds on the right of C3
        let org: Vec<f32> = stem_of(&song, "org").iter().map(|s| s.1).collect();
        let c3 = crate::tuning::equal_hz(48.0, 440.0);
        let f = crate::physical::tests::measure_hz(&org, 48000.0, 4.2 * c3, 0.3, 1.2);
        assert!((f / (4.2 * c3) - 1.0).abs() < 1e-4, "{f}");
        for bad in [
            "track s string add_tilt=1\nC4\n",
            "track a additive str_decay=1\nC4\n",
            "track a additive=nope\nC4\n",
            "track d kit=909\nBD\ntrack a additive excite=d\nC4\n",
            "track a additive excite_gain=2\nC4\n",
            "partials x 1:2:3\n",
            "partials x\n",
            "partials x 1\npartials x 2\n",
            "track a additive\nC4\nautomate a.str_decay\n0\n",
            "track a additive modal=bell\nC4\n",
        ] {
            assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
        }
    }

    /// String and modal tracks, a `modes` body of the song's own and an
    /// excited body: each plays on its own instrument channel and sounds
    /// in its own stem.
    #[test]
    fn instrument_tracks_parse_and_sound() {
        let song = parse_song(
            "automate reverb_wet\n0\ntail 0.5\n\
             modes chime 1 2.76:2 5.4:1:0.5\n\
             track drums kit=909\nBD SD BD SD\n\
             track wire string str_decay=6 str_stiff=0.0004\nA2:2 E3:2\n\
             track bell modal=bell modal_bright=0.3\nC4:4\n\
             track chime modal=chime\nG5:4\n\
             track plate modal=plate excite=drums excite_gain=2\nC3:4\n",
        )
        .unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        assert_eq!(song.instruments.len(), 4);
        assert_eq!(song.instruments[3].excite, Some(channel_of(&song, "drums")));
        for (i, name) in ["wire", "bell", "chime", "plate"].iter().enumerate() {
            assert_eq!(
                channel_of(&song, name),
                crate::physical::INSTRUMENT_CHANNEL_BASE + i as u16
            );
            let e = energy_of(&stem_of(&song, name));
            assert!(e > 1.0, "{name} is silent: {e}");
        }
    }

    #[test]
    fn instrument_options_are_checked() {
        let bad = [
            "track a modal=nonsense\nC4\n",
            "track a modal=bell str_decay=2\nC4\n",
            "track a string modal_damp=2\nC4\n",
            "track a str_decay=2\nC4\n",
            "track a string string\nC4\n",
            "track a string=pick\nC4\n",
            "track a string kit=909\nBD\n",
            "track a string excite=nobody\nC4\n",
            "track a string excite=a\nC4\n",
            "track a excite=b\nC4\ntrack b\nC4\n",
            "track a string fm_from=a\nC4\n",
            "track a modal=bell\nC4\nautomate a.str_decay\n2\n",
            "modes bar 1 2\n",
            "modes w 1 2\nmodes w 1 3\n",
            "modes w\n",
            "modes w 1:0\n",
        ];
        for text in bad {
            assert!(parse_song(text).is_err(), "accepted: {text:?}");
        }
        // unscoped, an instrument knob turns every instrument that has it
        assert!(parse_song("track a string\nC4\nautomate str_decay\n2 8:4\n").is_ok());
        assert!(parse_song("track a modal=glass\nC4\nautomate a.modal_decay\n1 0.2:4\n").is_ok());
        // an excited body that plays no notes never opens: a warning
        let quiet = parse_song("track d kit=909\nBD\ntrack p modal=plate excite=d\nR:4\n").unwrap();
        assert!(quiet.warnings.iter().any(|w| w.contains("plays no notes")), "{:?}", quiet.warnings);
    }

    /// An excited body hears its source's own output, before the source's
    /// strip: a source at gain=0 is silent in the mix yet still rings the
    /// body, and the body is silent where its notes do not hold it open.
    #[test]
    fn an_excite_track_drives_the_body_while_its_notes_hold() {
        let take = |notes: &str| {
            parse_song(&format!(
                "automate reverb_wet\n0\ntail 0.2\n\
                 track src gain=0 vel=1\nC3:8\n\
                 track body modal=string excite=src\n{notes}\n"
            ))
            .unwrap()
        };
        let held = take("C3:8");
        assert!(energy_of(&stem_of(&held, "src")) < 1e-12);
        let e_held = energy_of(&stem_of(&held, "body"));
        assert!(e_held > 1.0, "{e_held}");
        // held for the first half only: the second half rings down from
        // the release, far below the first
        let half = take("C3:4 R:4");
        let x = stem_of(&half, "body");
        let n = x.len();
        let (a, b) = (energy_of(&x[..n / 3]), energy_of(&x[2 * n / 3..]));
        assert!(b < 1e-3 * a, "kept ringing with the gate shut: {a} then {b}");
    }

    fn tunes_of(song: &Song) -> Vec<(u8, f32)> {
        song.events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Tune { note, cents, .. } => Some((note, cents)),
                _ => None,
            })
            .collect()
    }

    /// Every note-on's key and the frequency it plays (its tune, if any).
    fn played(song: &Song) -> Vec<(u8, f64)> {
        let mut pending = std::collections::HashMap::new();
        let mut out = Vec::new();
        for e in &song.events {
            match e.kind {
                EventKind::Tune {
                    note,
                    channel,
                    cents,
                } => {
                    pending.insert((channel, note), cents);
                }
                EventKind::NoteOn { note, channel, .. } => {
                    let cents = pending.remove(&(channel, note)).unwrap_or(0.0) as f64;
                    out.push((note, crate::tuning::equal_hz(note as f64, 440.0) * (cents / 1200.0).exp2()));
                }
                _ => {}
            }
        }
        out
    }

    fn pitch_of_stem(song: &Song, track: &str, guess: f64) -> f64 {
        let x: Vec<f32> = stem_of(song, track).iter().map(|&(l, _)| l).collect();
        crate::physical::tests::measure_hz(&x, 48000.0, guess, 0.3, 1.2)
    }

    fn cents_off(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    /// `A3+13.7c` and `233.5hz` play exactly that pitch: the parser sends
    /// the key and its cents, and a string tuned by them sounds there.
    #[test]
    fn cents_and_hz_notes_play_exact_pitches() {
        let head = "automate reverb_wet\n0\ntail 0.1\ntrack s string str_decay=8\n";
        let song = parse_song(&format!("{head}A3+13.7c:4\n")).unwrap();
        assert_eq!(tunes_of(&song), vec![(57, 13.7)]);
        let want = 220.0 * (13.7f64 / 1200.0).exp2();
        let got = pitch_of_stem(&song, "s", want);
        assert!(cents_off(got, want).abs() < 0.05, "{got} vs {want}");

        let song = parse_song(&format!("{head}233.5hz:4\n")).unwrap();
        let (key, cents) = tunes_of(&song)[0];
        assert_eq!(key, 58);
        let exact = 1200.0 * (233.5 / crate::tuning::equal_hz(58.0, 440.0)).log2();
        assert!((cents as f64 - exact).abs() < 1e-4, "{cents} vs {exact}");
        let got = pitch_of_stem(&song, "s", 233.5);
        assert!(cents_off(got, 233.5).abs() < 0.05, "{got}");

        // a synth card moves by the cents too (its analog tracking error
        // is the same at both pitches, so the interval is exact)
        let synth = |note: &str| {
            parse_song(&format!(
                "automate reverb_wet\n0\ntail 0.1\ntrack s patch=deepsine\n{note}:4\n"
            ))
            .unwrap()
        };
        let a = pitch_of_stem(&synth("C4"), "s", 261.6);
        let b = pitch_of_stem(&synth("C4+35c"), "s", 261.6 * (35f64 / 1200.0).exp2());
        assert!((cents_off(b, a) - 35.0).abs() < 0.2, "{a} -> {b}: {}", cents_off(b, a));
        // drum hits have no pitch
        assert!(parse_song("track d kit=909\nBD+10c\n").is_err());
        // a token ending in a wide character is an error, not a panic
        for bad in ["C\u{266F}4", "A4\u{266F}", "C4+3\u{00E7}", "\u{00E9}hz"] {
            assert!(parse_song(&format!("track s\n{bad}\n")).is_err(), "{bad}");
        }
        assert!(parse_song("track d kit=909 tuning=just\nBD\n").is_err());
    }

    /// A tuning table retunes the track's keys: just intonation on D puts
    /// F#4 at 5/4 over D4; edo19 runs a 19-step octave up the keyboard,
    /// each tuned note on a key of its own; 12-TET songs carry no tunes.
    #[test]
    fn tuning_tables_retune_their_tracks() {
        let song = parse_song(
            "automate reverb_wet\n0\ntail 0.1\ntuning dj just root=D4\n\
             track s string tuning=dj str_decay=8\nF#4:4\n",
        )
        .unwrap();
        let want = crate::tuning::equal_hz(62.0, 440.0) * 1.25;
        let got = pitch_of_stem(&song, "s", want);
        assert!(cents_off(got, want).abs() < 0.05, "{got} vs {want}");

        let song = parse_song("track s tuning=edo19\n[C4 C#4 D4 D#4]:2 [C4 C#4]\n").unwrap();
        assert_keys_alternate(&song);
        let p = played(&song);
        let step = 1200.0 / 19.0;
        let c4 = crate::tuning::equal_hz(60.0, 440.0);
        for (i, &(key, hz)) in p.iter().take(4).enumerate() {
            let want = c4 * (i as f64 * step / 1200.0).exp2();
            assert!(cents_off(hz, want).abs() < 1e-3, "step {i}: key {key} {hz} Hz");
        }
        let keys: std::collections::HashSet<u8> = p.iter().take(4).map(|t| t.0).collect();
        assert_eq!(keys.len(), 4, "{p:?}");
        // two pitches near one key take two keys, and once the chord lets
        // go the nearest key is free again
        let c4_30 = c4 * (30.0f64 / 1200.0).exp2();
        let song = parse_song("track s\n[C4 C4+30c]:2 C4+30c\n").unwrap();
        let p = played(&song);
        assert_eq!(p[0], (60, c4));
        assert_ne!(p[1].0, 60);
        assert!(cents_off(p[1].1, c4_30).abs() < 1e-3);
        assert_eq!(p[2].0, 60);
        assert!(cents_off(p[2].1, c4_30).abs() < 1e-3);
        assert_keys_alternate(&song);
        // a plain C4 under a held C4+30c moves to another key, in tune
        let song = parse_song("track s\n[C4+30c C4]:2\n").unwrap();
        let p = played(&song);
        assert_ne!(p[0].0, p[1].0);
        assert!(cents_off(p[0].1, c4_30).abs() < 1e-3);
        assert!(cents_off(p[1].1, c4).abs() < 1e-3, "{p:?}");
        assert_keys_alternate(&song);
        // ... but not under another track's, and a pitch on its own key
        // (12tet named outright) sends no tune
        let song = parse_song("track s\nC4+30c:4\ntrack s2 tuning=12tet\nC4\n").unwrap();
        assert_eq!(tunes_of(&song).len(), 1);
        // plain 12-TET: no tune events at all
        let plain = parse_song("track s\n[C4 E4 G4]:2 A4\ntrack t string\nC2\n").unwrap();
        assert!(tunes_of(&plain).is_empty());
        // tuning lines are checked
        for bad in [
            "tuning just\ntrack s\nC4\n",
            "tuning x\n",
            "tuning x wobble\n",
            "tuning x just\ntuning x edo19\n",
            "track s tuning=nope\nC4\n",
            "track k kit=909 tuning=just\nBD\n",
        ] {
            assert!(parse_song(bad).is_err(), "accepted: {bad:?}");
        }
        // slice picks are not pitches
        let slices = "track k kit=909\nBD BD BD BD\nbounce b from 0..4 tracks=k\n\
                      track m sample=@b slice=4 TUNE\n>4 0\n";
        assert!(parse_song(&slices.replace("TUNE", "")).is_ok());
        let e = parse_song(&slices.replace("TUNE", "tuning=just")).err().unwrap_or_default();
        assert!(e.contains("slice picks"), "{e}");
    }

    /// A string track sounds its note's pitch through the whole engine.
    #[test]
    fn a_string_track_plays_in_tune() {
        let song = parse_song(
            "automate reverb_wet\n0\ntail 0.1\ntrack s string str_decay=8\nA3:4\n",
        )
        .unwrap();
        let x: Vec<f32> = stem_of(&song, "s").iter().map(|&(l, _)| l).collect();
        let hz = crate::physical::tests::measure_hz(&x, 48000.0, 220.0, 0.3, 1.2);
        assert!((1200.0 * (hz / 220.0).log2()).abs() < 0.1, "{hz}");
    }

    /// Every `kit=909` track is a 909 board of its own: the first on the
    /// drum channel, the next on the kit block. A track's drum knob
    /// automation, pan and level reach its own board and strip and no
    /// other: track b's hat tuning leaves track a's stem bit-identical,
    /// while unscoped automation still turns every board.
    #[test]
    fn each_kit_track_owns_its_board_and_strip() {
        let song = |a_tune: f32, b_tune: f32, b_gain: f32, unscoped: Option<f32>| {
            let mut text = format!(
                "bpm 120\ntail 0.5\n\
                 track a kit=909 len=0.25 pan=-0.8\nR (CH CH OH CH)x4\n\
                 track b kit=909 len=0.25 pan=0.8 gain={b_gain}\nR (CH CH OH CH)x4\n\
                 automate a.hh_tune\n{a_tune}\n\
                 automate b.hh_tune\n{b_tune}\n"
            );
            if let Some(v) = unscoped {
                text += &format!("automate hh_tune\n{v}\n");
            }
            parse_song(&text).unwrap()
        };
        let base = song(0.2, 0.2, 1.0, None);
        let (a, b) = (channel_of(&base, "a"), channel_of(&base, "b"));
        assert_eq!(a, crate::drums::DRUM_CHANNEL, "the first kit plays board 0");
        assert_eq!(
            b,
            crate::drums::kit_channel(1),
            "the second kit has a board of its own"
        );
        // Each track's notes and knob lane carry its own channel
        for e in &base.events {
            match e.kind {
                EventKind::Param {
                    param: Param::HhTune,
                    channel,
                    ..
                } => {
                    assert!(channel == a || channel == b)
                }
                EventKind::NoteOn { channel, .. } => assert!(channel == a || channel == b),
                _ => {}
            }
        }
        let retuned_b = song(0.2, 0.9, 1.0, None);
        let retuned_a = song(0.9, 0.2, 1.0, None);
        assert!(
            stem_bits(&base, a) == stem_bits(&retuned_b, a),
            "b.hh_tune reached track a's board"
        );
        assert!(
            stem_bits(&base, b) != stem_bits(&retuned_b, b),
            "b.hh_tune did not retune track b"
        );
        assert!(
            stem_bits(&base, a) != stem_bits(&retuned_a, a),
            "a.hh_tune did not retune track a"
        );
        assert!(
            stem_bits(&base, b) == stem_bits(&retuned_a, b),
            "a.hh_tune reached track b's board"
        );
        // Two kits tuned apart render a different mix than the swap
        let mix = |s: &Song| -> Vec<(u32, u32)> {
            render_offline(s, 48000.0)
                .map(|(l, r)| (l.to_bits(), r.to_bits()))
                .collect()
        };
        assert!(mix(&retuned_a) != mix(&retuned_b));
        // Unscoped hh_tune turns both boards (it lands after the scoped
        // lanes at beat 0, so both stems move)
        let global = song(0.2, 0.2, 1.0, Some(0.9));
        assert!(stem_bits(&base, a) != stem_bits(&global, a));
        assert!(stem_bits(&base, b) != stem_bits(&global, b));
        // Pan and level are the track's own: a sits left, b right, and
        // b's gain=0 silences b alone
        let balance = |bits: &[(u32, u32)]| {
            bits.iter().fold((0.0f64, 0.0f64), |(l, r), &(x, y)| {
                let (x, y) = (f32::from_bits(x) as f64, f32::from_bits(y) as f64);
                (l + x * x, r + y * y)
            })
        };
        let (al, ar) = balance(&stem_bits(&base, a));
        let (bl, br) = balance(&stem_bits(&base, b));
        assert!(al > 4.0 * ar, "track a should sit left: L {al} R {ar}");
        assert!(br > 4.0 * bl, "track b should sit right: L {bl} R {br}");
        let muted = song(0.2, 0.2, 0.0, None);
        let (ml, mr) = balance(&stem_bits(&muted, b));
        assert!(
            ml + mr < (bl + br) * 1e-4,
            "gain=0 must silence track b: {}",
            ml + mr
        );
        assert!(
            stem_bits(&muted, a) == stem_bits(&base, a),
            "b's gain reached track a"
        );
    }

    /// Board 0 is the live panel's board: a knob addressed to the first
    /// kit shows on the panel, one addressed to a later kit does not, and
    /// an unaddressed knob moves the panel and every board.
    #[test]
    fn kit_knobs_reach_the_panel_only_from_board_zero() {
        let mut vm = VoiceManager::new(48000.0, 4);
        let second = crate::drums::kit_channel(1);
        vm.add_kit(second);
        vm.set_channel_param(second, Param::BdTune, 0.9);
        assert_eq!(
            vm.params.bd_tune, 0.35,
            "a later kit's knob moved the panel"
        );
        vm.set_channel_param(crate::drums::DRUM_CHANNEL, Param::BdTune, 0.7);
        assert_eq!(vm.params.bd_tune, 0.7);
        Param::BdTune.apply(&mut vm, 0.1);
        assert_eq!(vm.params.bd_tune, 0.1);
        assert_eq!(vm.kit_boards(), 2);
    }

    /// A one-kit song is the old single shared board: its kit plays board
    /// 0 on the drum channel, no further board is built, and the render is
    /// bit-identical to sending all its drum-knob automation unscoped (on
    /// the shared board, scoped and unscoped were the same knob).
    #[test]
    fn a_one_kit_song_renders_as_the_one_shared_board() {
        let text = "bpm 118\ntail 1\n\
             track bass len=0.5 duck=0.6\n(C2 C2 Eb2 G2)x4\n\
             track beat kit=909 len=0.25 gain=0.8 pan=0.3 reverb_send=0.35 echo_send=0.2 comp=-18\n\
             (BD CH CH CH SD CH [CH BD] OH RS CH CH CP SD CH OH CH)x2\n\
             automate beat.bd_tune\n0.2 0.8:8@lin\n\
             automate beat.oh_decay\n0.3 0.9:8@smooth\n\
             automate beat.pan\n0.3 -0.3:8@lin\n\
             automate dr_drive\n0.0 0.6:8@lin\n";
        let song = parse_song(text).unwrap();
        assert_eq!(channel_of(&song, "beat"), crate::drums::DRUM_CHANNEL);
        let mut vm = VoiceManager::new(48000.0, 8);
        register_channels(&mut vm, &song);
        assert_eq!(vm.kit_boards(), 1, "a one-kit song built a second board");
        let unscoped = parse_song(
            &text
                .replace("automate beat.bd_tune", "automate bd_tune")
                .replace("automate beat.oh_decay", "automate oh_decay"),
        )
        .unwrap();
        let mix = |s: &Song| -> Vec<(u32, u32)> {
            render_offline(s, 48000.0)
                .map(|(l, r)| (l.to_bits(), r.to_bits()))
                .collect()
        };
        let scoped = mix(&song);
        assert!(scoped.iter().any(|&(l, _)| f32::from_bits(l).abs() > 1e-3));
        assert!(
            scoped == mix(&unscoped),
            "the one kit no longer sounds like the shared board"
        );
    }

    /// What the old shared board did, `kit=<track>` still does: a sharing
    /// track's strip options land on the one shared strip (wherever they
    /// are written, the render is the same), and a closed hat on one track
    /// chokes the open hat ringing on the other. On separate boards the
    /// open hat rings on through the closed hit.
    #[test]
    fn a_shared_board_keeps_the_strip_and_the_hat_choke() {
        let mix = |text: &str| -> Vec<(u32, u32)> {
            render_offline(&parse_song(text).unwrap(), 48000.0)
                .map(|(l, r)| (l.to_bits(), r.to_bits()))
                .collect()
        };
        let on_second = mix("bpm 120\ntail 0.5\ntrack a kit=909\nBD R\n\
                             track b kit=a reverb_send=0.3 pan=0.4\nR SD\n");
        let on_first = mix(
            "bpm 120\ntail 0.5\ntrack a kit=909 reverb_send=0.3 pan=0.4\nBD R\n\
             track b kit=a\nR SD\n",
        );
        assert!(
            on_second == on_first,
            "a sharing track's strip options missed the shared strip"
        );
        // A long open hat at 0 on one track, a short closed hat at 0.1 s
        // on another, the reverb dry: 0.2-0.5 s holds whatever the open
        // hat still rings
        let tail = |second: &str| {
            let song = parse_song(&format!(
                "bpm 120\ntail 0.5\nautomate reverb_wet\n0\nautomate oh_decay\n1\n\
                 automate ch_decay\n0\ntrack open kit=909\nOH:2\n\
                 track closed {second}\nR:0.2 CH:1.8\n"
            ))
            .unwrap();
            render_offline(&song, 48000.0)
                .skip(9600)
                .take(14400)
                .map(|(l, r)| (l as f64).powi(2) + (r as f64).powi(2))
                .sum::<f64>()
        };
        let (choked, ringing) = (tail("kit=open"), tail("kit=909"));
        assert!(
            ringing > 100.0 * choked,
            "the closed hat should choke the shared board's open hat: \
             choked {choked:.3e} vs separate boards {ringing:.3e}"
        );
    }

    /// `kit=<track>` plays an earlier kit track's board: same channel (so
    /// the closed hat on one track still chokes the open hat on the
    /// other), one strip, one stem. It must name a kit track above.
    #[test]
    fn kit_names_an_earlier_kit_track_to_share_its_board() {
        let song = parse_song(
            "bpm 120\ntrack hats kit=909 len=0.25\nCH CH CH CH\n\
             track lead\nC4\n\
             track open kit=hats len=0.5\nR OH\n\
             track perc kit=909\nRS\n",
        )
        .unwrap();
        assert_eq!(channel_of(&song, "open"), channel_of(&song, "hats"));
        assert_eq!(channel_of(&song, "perc"), crate::drums::kit_channel(1));
        assert!(
            parse_song("bpm 120\ntrack open kit=hats\nOH\n").is_err(),
            "no such track"
        );
        assert!(
            parse_song("bpm 120\ntrack lead\nC4\ntrack open kit=lead\nOH\n").is_err(),
            "lead is not a kit track"
        );
        // Sixteen boards, then a clear refusal
        let many: String = (0..crate::drums::MAX_KITS)
            .map(|i| format!("track k{i} kit=909\nBD\n"))
            .collect();
        assert!(parse_song(&format!("bpm 120\n{many}")).is_ok());
        let err = parse_song(&format!("bpm 120\n{many}track one_more kit=909\nBD\n"))
            .err()
            .unwrap();
        assert!(err.contains("too many kit=909 tracks"), "{err}");
    }

    /// Write a WAV fixture (PCM16 or float32, mono) to the temp dir.
    fn write_fixture_wav(name: &str, rate: u32, float32: bool, samples: &[f32]) -> String {
        let bytes_per: usize = if float32 { 4 } else { 2 };
        let n = samples.len();
        let mut d = Vec::with_capacity(44 + n * bytes_per);
        d.extend_from_slice(b"RIFF");
        d.extend_from_slice(&(36 + (n * bytes_per) as u32).to_le_bytes());
        d.extend_from_slice(b"WAVE");
        d.extend_from_slice(b"fmt ");
        d.extend_from_slice(&16u32.to_le_bytes());
        d.extend_from_slice(&(if float32 { 3u16 } else { 1u16 }).to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&rate.to_le_bytes());
        d.extend_from_slice(&(rate * bytes_per as u32).to_le_bytes());
        d.extend_from_slice(&(bytes_per as u16).to_le_bytes());
        d.extend_from_slice(&(if float32 { 32u16 } else { 16u16 }).to_le_bytes());
        d.extend_from_slice(b"data");
        d.extend_from_slice(&((n * bytes_per) as u32).to_le_bytes());
        for &s in samples {
            if float32 {
                d.extend_from_slice(&s.to_le_bytes());
            } else {
                d.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, d).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn frames_rms(frames: &[(f32, f32)], t0: f64, t1: f64, sr: f64) -> f32 {
        let a = (t0 * sr) as usize;
        let b = ((t1 * sr) as usize).min(frames.len());
        let ms = frames[a..b]
            .iter()
            .map(|&(l, r)| {
                let m = (l + r) * 0.5;
                m * m
            })
            .sum::<f32>()
            / (b - a).max(1) as f32;
        ms.sqrt()
    }

    /// `wav_at=` makes the vox recording's clock explicit: the anchor
    /// must MATCH the first vox note-on at parse time, and in a render
    /// the recording's first sample lands at exactly that beat.
    #[test]
    fn wav_at_anchors_the_vox_clock() {
        // A modulator with energy from its very first sample
        let sq: Vec<f32> = (0..48000)
            .map(|i| {
                if (i as f32 * 200.0 / 48000.0) % 1.0 < 0.5 {
                    0.8
                } else {
                    -0.8
                }
            })
            .collect();
        let wav = write_fixture_wav("patina-wavat.wav", 48000, false, &sq);

        let song = parse_song(&format!(
            "bpm 120\ntrack v vox wav={wav} wav_at=4\n>4 A2:4\n"
        ))
        .unwrap();
        let first_on = song
            .events
            .iter()
            .find(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .unwrap();
        assert_eq!(first_on.time, 2.0, "beat 4 at 120 bpm");

        // The render: silence until the anchored beat, the recording
        // articulating the carrier right on it
        let frames: Vec<_> = render_offline(&song, 48000.0).collect();
        let before = frames_rms(&frames, 0.0, 1.9, 48000.0);
        let after = frames_rms(&frames, 2.0, 2.3, 48000.0);
        assert!(
            after > 0.01,
            "the recording should speak at its beat, rms={after}"
        );
        assert!(
            before < 0.1 * after,
            "nothing may sound before the anchor: before={before}, after={after}"
        );

        // A moved first note is exactly the 4.8-second-silent-shift bug:
        // it must fail loudly at parse time, naming both beats
        let e = parse_song(&format!(
            "bpm 120\ntrack v vox wav={wav} wav_at=4\n>3 A2:4\n"
        ))
        .err()
        .unwrap();
        assert!(e.contains("wav_at=4") && e.contains("beat 3"), "{e}");
        // An anchor with no recording is meaningless
        assert!(parse_song("bpm 120\ntrack v vox wav_at=4\n>4 A2:1=AA\n")
            .err()
            .unwrap()
            .contains("wav_at"));
    }

    /// `pitch=` curves carry MIDI note numbers, so they must be float32:
    /// a PCM16 curve would decode normalized to ±1 and silently transpose
    /// the melody to nonsense.
    #[test]
    fn pitch_curves_must_be_float32() {
        let sq: Vec<f32> = (0..24000)
            .map(|i| {
                if (i as f32 * 200.0 / 48000.0) % 1.0 < 0.5 {
                    0.8
                } else {
                    -0.8
                }
            })
            .collect();
        let modwav = write_fixture_wav("patina-pitch-mod.wav", 48000, false, &sq);
        let curve = vec![62.0f32; 24000];
        let f32wav = write_fixture_wav("patina-pitch-f32.wav", 48000, true, &curve);
        let pcmwav = write_fixture_wav("patina-pitch-pcm.wav", 48000, false, &curve);

        let song = parse_song(&format!(
            "bpm 120\ntrack v vox wav={modwav} pitch={f32wav} wav_at=0\nA2:2\n"
        ))
        .unwrap();
        let (samples, _) = song.vox_pitch.as_ref().unwrap();
        assert!(
            (samples[100] - 62.0).abs() < 1e-3,
            "values pass through unnormalized"
        );

        let e = parse_song(&format!(
            "bpm 120\ntrack v vox wav={modwav} pitch={pcmwav}\nA2:2\n"
        ))
        .err()
        .unwrap();
        assert!(e.contains("float32"), "{e}");
    }

    /// gate carves "a small separation": proportional on short notes,
    /// capped at 80 ms on long ones — gate 0.9 on a 64-beat pad must not
    /// cut 6.4 beats of held keys.
    #[test]
    fn gate_gap_is_proportional_short_and_capped_long() {
        let song = parse_song("bpm 120\ngate 0.9\ntrack a\nC4:64 C4:1\n").unwrap();
        let offs: Vec<f64> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOff { .. } => Some(e.time),
                _ => None,
            })
            .collect();
        // long note: the gap is 80 ms (0.16 beats at 120), not 6.4 beats
        assert!(
            (offs[0] - (64.0 - 0.16) * 0.5).abs() < 1e-6,
            "long-note gap must cap at 80 ms, off at {}",
            offs[0]
        );
        // short note: the proportional 0.1-beat gap is under the cap
        assert!(
            (offs[1] - (65.0 - 0.1) * 0.5).abs() < 1e-6,
            "short-note gap stays proportional, off at {}",
            offs[1]
        );
    }

    /// Sections make the beat arithmetic the parser's job: `>NAME` and
    /// `>NAME.end` seek any track, and one-line `during` automation
    /// brackets sections with set/restore pairs.
    #[test]
    fn sections_name_the_arithmetic() {
        let song = parse_song(
            "bpm 120\n\
             section A 8..12\n\
             track t\n\
             >A C4:1 >A.end D4:1\n\
             automate vox_mode: 1 during A base 0\n",
        )
        .unwrap();
        let ons: Vec<(f64, u8)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { note, .. } => Some((e.time, note)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ons,
            vec![(4.0, 60), (6.0, 62)],
            "section seeks land on its edges"
        );
        let modes: Vec<(f64, f32)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param {
                    param: Param::VoxModeSel,
                    value,
                    ..
                } => Some((e.time, value)),
                _ => None,
            })
            .collect();
        assert_eq!(
            modes,
            vec![(0.0, 0.0), (4.0, 1.0), (6.0, 0.0)],
            "during = base at 0, value at start, base restored at end"
        );

        // grammar errors: backwards range, unknown section in seek and during
        assert!(parse_song("bpm 120\nsection A 8..4\ntrack t\nC4\n").is_err());
        assert!(parse_song("bpm 120\ntrack t\n>NOPE C4\n").is_err());
        assert!(parse_song("bpm 120\ntrack t\nC4\nautomate cutoff: 1 during NOPE\n").is_err());
        assert!(parse_song("bpm 120\ntrack t\nC4\nautomate bpm: 1 during A\n").is_err());
    }

    /// The "no silently clamped params" sweep: every parameter in THE
    /// table, driven to both documented extremes, must actually land in
    /// the engine. This is the test that would have caught the historic
    /// vox_mode clamp (stuck at 1.0 while the range said 3.0, silently
    /// rerouting circuits 2 and 3 for weeks) and the vox_level 0..2
    /// extension needing edits in three places.
    #[test]
    fn no_silently_clamped_params() {
        let mut vm = VoiceManager::new(48000.0, 4);
        for def in PARAM_DEFS {
            let (lo, hi, _) = def.param.range();
            for target in [lo, hi] {
                def.param.apply(&mut vm, target);
                if let Some(got) = def.param.read(&vm.params) {
                    assert!(
                        (got - target).abs() < 1e-4,
                        "param '{}' set to {} but the engine recorded {} — a stale clamp?",
                        def.name,
                        target,
                        got
                    );
                }
            }
        }
        // The enum-valued selectors, by hand: their range tops must
        // reach the last variant
        Param::WaveformSel.apply(&mut vm, 3.0);
        assert!(matches!(vm.params.waveform, Waveform::Triangle));
        Param::ChorusModeSel.apply(&mut vm, 4.0);
        assert!(matches!(vm.params.chorus_mode, ChorusMode::IV));
        Param::CircuitSel.apply(&mut vm, 1.0);
        assert!(matches!(
            vm.params.circuit,
            crate::oscillator::CircuitModel::Arp
        ));
        Param::SyncSel.apply(&mut vm, 1.0);
        assert!(vm.params.sync);
        // ...and every table name must round-trip through the parser
        for def in PARAM_DEFS {
            assert_eq!(Param::from_name(def.name), Some(def.param), "{}", def.name);
            assert_eq!(def.param.name(), def.name);
            if let Some(cc) = def.cc {
                assert_eq!(Param::from_cc(cc), Some(def.param), "cc {}", cc);
            }
        }
    }

    /// The render-side word-audibility check, as a Rust test: every
    /// sung syllable must be audible in the offline bounce, standing
    /// clear of the gaps between notes.
    #[test]
    fn every_syllable_lands_audibly() {
        let song = parse_song(
            "bpm 120\n\
             track v vox\n\
             A2:1=S-AH R:1 A2:1=B-AA R:1 A2:1=M-IY\n\
             automate reverb_wet\n\
             0\n",
        )
        .unwrap();
        let frames: Vec<_> = render_offline(&song, 48000.0).collect();
        for k in 0..3 {
            let on = k as f64; // notes at beats 0, 2, 4 -> 0, 1, 2 s
            let sung = frames_rms(&frames, on + 0.05, on + 0.4, 48000.0);
            let gap = frames_rms(&frames, on + 0.7, on + 0.95, 48000.0);
            // Absolute floor sized to the engine's un-normalized gain
            // staging (a dark vowel like M-IY sits near 0.008 rms)
            assert!(sung > 0.004, "syllable {k} must be audible, rms={sung}");
            assert!(
                sung > 3.0 * gap,
                "syllable {k} must stand clear of the gap: {sung} vs {gap}"
            );
        }
    }

    #[test]
    fn bare_tracks_get_private_channels() {
        // Two bare synth tracks must not share the live panel (channel
        // 0) — per-track automation must land on a private channel.
        let src = "bpm 120\ntrack a vel=0.8\n  C4:1\ntrack b vel=0.8\n  E4:1\n";
        let dir = std::env::temp_dir().join("patina_bare_ch_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.song");
        std::fs::write(&path, src).unwrap();
        let song = load_song(path.to_str().unwrap()).unwrap();
        let mut chans: Vec<u16> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn { channel, .. } => Some(channel),
                _ => None,
            })
            .collect();
        chans.sort_unstable();
        chans.dedup();
        assert_eq!(chans.len(), 2, "two tracks, two channels: {chans:?}");
        assert!(
            !chans.contains(&0),
            "no bare track may sit on the live panel"
        );
        assert_eq!(song.channels.len(), 2);
    }

    #[test]
    fn sampler_tracks_have_independent_strips() {
        // Two sample tracks; the second at gain=0 must be silent while
        // the first sounds — per-slot strips, not one strip per deck.
        let dir = std::env::temp_dir().join("patina_slotstrip_test");
        std::fs::create_dir_all(&dir).unwrap();
        // a tiny mono wav: 0.2s of 440 Hz
        let n = 9600usize;
        let mut bytes: Vec<u8> = Vec::new();
        let data_len = (n * 2) as u32;
        bytes.extend(b"RIFF");
        bytes.extend((36 + data_len).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(48000u32.to_le_bytes());
        bytes.extend(96000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_len.to_le_bytes());
        for i in 0..n {
            let s = (std::f32::consts::TAU * 440.0 * i as f32 / 48000.0).sin();
            bytes.extend(((s * 20000.0) as i16).to_le_bytes());
        }
        let wav = dir.join("tone.wav");
        std::fs::write(&wav, bytes).unwrap();
        let song_src = format!(
            "bpm 120\ntrack a sample={p} root=C3 mode=oneshot gain=1\n  C3:1\n\
             track b sample={p} root=C3 mode=oneshot gain=0\n  C3:1\n",
            p = wav.display()
        );
        let sp = dir.join("t.song");
        std::fs::write(&sp, song_src).unwrap();
        let song = load_song(sp.to_str().unwrap()).unwrap();
        let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
        register_channels(&mut vm, &song);
        // fire both notes and render a beat; then solo channel of track b
        use crate::sampler::SAMPLER_CHANNEL_BASE;
        for e in &song.events {
            if e.time <= 0.0 {
                dispatch(&mut vm, &e.kind);
            }
        }
        for (slot, _) in song.samplers.iter().enumerate() {
            vm.sampler.note_on(slot, 48, 1.0);
        }
        let mut a_rms = 0.0f64;
        for _ in 0..24000 {
            let (l, _r) = vm.render_next();
            a_rms += (l as f64) * (l as f64);
        }
        let combined = (a_rms / 24000.0).sqrt();
        assert!(combined > 1e-4, "track a must sound: {combined}");
        // now solo track b's channel on a FRESH engine (no reverb tail
        // from phase one): must be (near) silent
        let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
        register_channels(&mut vm, &song);
        for e in &song.events {
            if e.time <= 0.0 {
                dispatch(&mut vm, &e.kind);
            }
        }
        vm.set_solo(Some(SAMPLER_CHANNEL_BASE + 1));
        for (slot, _) in song.samplers.iter().enumerate() {
            vm.sampler.note_on(slot, 48, 1.0);
        }
        let mut b_rms = 0.0f64;
        for _ in 0..24000 {
            let (l, _r) = vm.render_next();
            b_rms += (l as f64) * (l as f64);
        }
        let solo_b = (b_rms / 24000.0).sqrt();
        // a third engine, soloing track a (gain=1) for the reference:
        // idle voice-card bleed (-60 dB VCA floor, volts) is common to
        // both solos, so the RATIO is the honest strip test
        let mut vm = crate::voice_manager::VoiceManager::new(48000.0, 8);
        register_channels(&mut vm, &song);
        for e in &song.events {
            if e.time <= 0.0 {
                dispatch(&mut vm, &e.kind);
            }
        }
        vm.set_solo(Some(SAMPLER_CHANNEL_BASE));
        for (slot, _) in song.samplers.iter().enumerate() {
            vm.sampler.note_on(slot, 48, 1.0);
        }
        let mut a2 = 0.0f64;
        for _ in 0..24000 {
            let (l, _r) = vm.render_next();
            a2 += (l as f64) * (l as f64);
        }
        let solo_a = (a2 / 24000.0).sqrt();
        assert!(
            solo_b < solo_a * 0.35,
            "gain=0 track must be far quieter than gain=1 track through \
             per-slot strips: b={solo_b} a={solo_a}"
        );
    }


    /// The peak of each of a render's hits, `every` seconds apart.
    fn hit_peaks(frames: &[(f32, f32)], every: f64, hits: usize) -> Vec<f32> {
        let w = (every * 48000.0) as usize;
        (0..hits)
            .map(|k| {
                frames[k * w..((k + 1) * w).min(frames.len())]
                    .iter()
                    .fold(0f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()))
            })
            .collect()
    }

    /// hypha's report: a kit track's `gain` barely moved its level
    /// (G=0 -14.5 dBFS, G=0.2 -14.4, G=1 -13.1). The fader itself was
    /// linear; the strip was born at unity and glided to G over ~26 ms,
    /// and a drum's peak lives in its first millisecond, so the first hit
    /// always played at full level and set the song's peak. A strip set
    /// before its channel's first note now starts where it is set.
    #[test]
    fn kit_gain_is_a_true_fader_from_the_first_hit() {
        let take = |gain: &str| {
            let text = format!(
                "automate reverb_wet\n0\nautomate echo\n0\n\
                 track s kit=909 gain={gain}\n(SD:0.25@0.8)x8\n"
            );
            let song = parse_song(&text).unwrap();
            let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
            hit_peaks(&frames, 0.125, 8)
        };
        let unity = take("1");
        let db = |x: f32, r: f32| 20.0 * (x / r).log10();
        for (g, want) in [("0.2", -13.98f32), ("0.5", -6.02)] {
            let peaks = take(g);
            for (k, (&p, &u)) in peaks.iter().zip(&unity).enumerate() {
                assert!(
                    (db(p, u) - want).abs() < 0.3,
                    "gain={g}, hit {k}: {:.2} dB from unity, want {want}",
                    db(p, u)
                );
            }
        }
        // 0 mutes, the first hit included
        assert!(take("0").iter().all(|&p| p == 0.0), "gain=0 must mute");
        // and the lane form: a ramp from 0.2 to 2 spans 20 dB, first hit on
        let text = "automate reverb_wet\n0\nautomate echo\n0\ntrack s kit=909\n\
                    (SD:0.25@0.8)x17\nautomate s.gain\n0.2 2:4\n";
        let frames: Vec<(f32, f32)> =
            render_offline(&parse_song(text).unwrap(), 48000.0).collect();
        let peaks = hit_peaks(&frames, 0.125, 17);
        let span = db(peaks[16], peaks[0]);
        // the master's tanh soft limit takes ~0.5 dB off the loudest hit
        assert!(span > 19.0, "a 0.2 -> 2 gain lane moved the hits {span:.1} dB");
    }

    /// A strip first set after its channel has played still glides there
    /// from unity, as it always did: no step under a sounding note.
    #[test]
    fn a_fader_set_mid_note_still_glides() {
        let text = "track a\nC4:4\nautomate a.gain\n>1 0.25\n";
        let song = parse_song(text).unwrap();
        let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        // 1 beat at 120 bpm = 0.5 s; for the first 8 ms after the move
        // the strip is still near unity, not already at a quarter
        let before = frames_rms(&frames, 0.40, 0.5, 48000.0);
        let just_after = frames_rms(&frames, 0.5, 0.508, 48000.0);
        let later = frames_rms(&frames, 0.7, 0.75, 48000.0);
        assert!(just_after > 0.6 * before, "the fader stepped: {just_after} vs {before}");
        assert!(later < 0.35 * before, "the fader never arrived: {later} vs {before}");
    }

    /// The range is 0..4 now (+12 dB), and anything outside a parameter's
    /// range is clamped with a warning that names the line.
    #[test]
    fn out_of_range_values_are_clamped_with_a_warning() {
        let text = "track a gain=5 pan=-3\nC4\nautomate a.gain\n0 6:4 3.8:2\n\
                    automate detune\n40\nautomate cutoff\n90000\n";
        let song = parse_song(text).unwrap();
        assert_eq!(
            song.warnings,
            vec![
                "line 1: gain 5 clamped to 4",
                "line 1: pan -3 clamped to -1",
                "line 4: gain 6 clamped to 4",
                "line 8: cutoff 90000 clamped to 20000",
            ],
            "detune 40 is inside its engine range (0..50) and stays quiet"
        );
        for e in &song.events {
            if let EventKind::Param { param, value, .. } = e.kind {
                let (lo, hi) = param.accepts();
                assert!((lo..=hi).contains(&value), "{} {}", param.name(), value);
            }
        }
        // a 3.8 swell reaches 3.8, not the old ceiling of 2
        let top = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param {
                    param: Param::TrackGain,
                    value,
                    ..
                } => Some(value),
                _ => None,
            })
            .last()
            .unwrap();
        assert!((top - 3.8).abs() < 1e-6, "{top}");
        // sampler options warn the same way
        let wav = write_test_wav("clamp_warn");
        let song = parse_song(&format!("track k sample={wav} res=3\nC4\n")).unwrap();
        assert_eq!(song.warnings, vec!["line 1: res 3 clamped to 1"]);
        // values that are not table parameters but are clamped all the same:
        // the gate, a track's vel=, a note's @ velocity, sampler options
        let song = parse_song(&format!(
            "gate 1.5\ntrack a vel=1.3\nC4 D4@1.2 E4@0.5\ntrack k sample={wav} xfade=3 vel_amt=-1\nC4\n"
        ))
        .unwrap();
        assert_eq!(
            song.warnings,
            vec![
                "line 1: gate 1.5 clamped to 1",
                "line 2: vel 1.3 clamped to 1",
                "line 3: token 'D4@1.2': velocity 1.2 clamped to 1",
                "line 4: xfade 3 clamped to 2",
                "line 4: vel_amt -1 clamped to 0",
            ]
        );
        let a = channel_of(&song, "a");
        let vels: Vec<f32> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::NoteOn {
                    velocity, channel, ..
                } if channel == a => Some(velocity),
                _ => None,
            })
            .collect();
        assert_eq!(vels, vec![1.0, 1.0, 0.5]);
    }

    /// The 909 voice levels reach 4 (+12 dB) from a song, the hats 16
    /// (+24 dB), while a knob (a MIDI controller, the plugin's host
    /// parameter, the app's panel) still turns the stock 0..1: CC 55 at
    /// full is hh_level 1.
    #[test]
    fn drum_levels_reach_four_in_a_song_but_a_knob_turns_the_panel() {
        for p in [Param::BdLevel, Param::SdLevel, Param::RsLevel, Param::CpLevel, Param::HhLevel] {
            let top = if p == Param::HhLevel { crate::drums::HH_LEVEL_MAX } else { crate::drums::LEVEL_MAX };
            assert_eq!(p.range().1, top, "{}", p.name());
            assert_eq!(p.midi_value(1.0), 1.0, "{}", p.name());
            assert_eq!(p.knob_range().1, 1.0, "{}", p.name());
        }
        let song = parse_song("track d kit=909\nCH\nautomate d.hh_level\n16\n").unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        let song = parse_song("track d kit=909\nCH\nautomate d.hh_level\n20\n").unwrap();
        assert!(song.warnings.iter().any(|w| w.contains("hh_level 20 clamped to 16")), "{:?}", song.warnings);
        let song = parse_song("track d kit=909\nBD\nautomate d.bd_level\n16\n").unwrap();
        assert!(song.warnings.iter().any(|w| w.contains("bd_level 16 clamped to 4")), "{:?}", song.warnings);
    }

    /// Generated scores round tiny rests to `R:0`; those play as nothing.
    #[test]
    fn zero_length_rests_are_nothing() {
        let song = parse_song("track a\nC4 R:0 D4 .:0.0000004 R:-0.0000001 E4\n").unwrap();
        let ons: Vec<f64> = song
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .map(|e| e.time)
            .collect();
        assert_eq!(ons, vec![0.0, 0.5, 1.0]);
        assert!(parse_song("track a\nC4\nautomate cutoff\n500 R:0 800:1\n").is_ok());
        assert!(parse_song("bpm 100\nautomate bpm\n100 R:0 90:4\ntrack a\nC4\n").is_ok());
        // real negative rests and zero-length notes are still errors
        assert!(parse_song("track a\nC4 R:-1 D4\n").is_err());
        assert!(parse_song("track a\nC4:0\n").is_err());
        assert!(parse_song("track a\nC4\nautomate cutoff\n500 R:-0.5\n").is_err());
    }

    #[test]
    fn duck_from_keys_a_strip_off_another_track() {
        let text = "track pad duck=0.5 duck_from=kick\nC4:4\n\
                    track hats duck=0.3 duck_from=beat.CH\nC5\n\
                    track keyed duck=0.3 duck_from=lead.C4\nE4\n\
                    track kick kit=909\nBD\ntrack beat kit=909\nCH\ntrack lead\nC4\n";
        let song = parse_song(text).unwrap();
        use crate::voice_manager::{DuckKey, KeyFilter};
        let key = |t: &str| {
            song.mix
                .duck_keys
                .iter()
                .find(|(c, _)| *c == channel_of(&song, t))
                .unwrap()
                .1
        };
        assert_eq!(
            key("pad"),
            DuckKey {
                channel: channel_of(&song, "kick"),
                filter: KeyFilter::Any
            }
        );
        assert_eq!(
            key("hats").filter,
            KeyFilter::Drum(crate::drums::DrumVoice::ClosedHat)
        );
        assert_eq!(key("keyed").filter, KeyFilter::Note(60));
        assert!(parse_song("track pad duck_from=nobody\nC4\n").is_err());
        assert!(parse_song("track pad duck_from=lead.Q9\nC4\ntrack lead\nC4\n").is_err());
    }

    /// The duck keyed off a track dips the strip by exactly its depth
    /// while it holds, in the bounce: duck=0.5 is -6 dB. Judged against
    /// the same bounce unducked, since a detuned saw stack beats by a
    /// couple of dB on its own.
    #[test]
    fn duck_from_dips_by_the_set_depth() {
        let take = |depth: &str| {
            let text = format!(
                "automate reverb_wet\n0\nautomate echo\n0\n\
                 track pad duck={depth} duck_from=key duck_hold=0.2 duck_release=0.05\n\
                 C4:8\ntrack key kit=909 gain=0\nR:2 SD\n"
            );
            let song = parse_song(&text).unwrap();
            let pad = channel_of(&song, "pad");
            render_offline_solo(&song, 48000.0, Some(pad)).collect::<Vec<(f32, f32)>>()
        };
        let (dry, ducked) = (take("0"), take("0.5"));
        let energy = |f: &[(f32, f32)], t0: f64, t1: f64| {
            f[(t0 * 48000.0) as usize..(t1 * 48000.0) as usize]
                .iter()
                .map(|&(l, r)| (l * l + r * r) as f64)
                .sum::<f64>()
        };
        let db = |t0: f64, t1: f64| {
            10.0 * (energy(&ducked, t0, t1) / energy(&dry, t0, t1)).log10()
        };
        // the key track's snare at beat 2 (1.0 s) keys it: full depth for
        // the 0.2 s hold, then a 50 ms release back to open
        assert!(db(0.5, 0.99).abs() < 0.05, "open before the key: {:.2} dB", db(0.5, 0.99));
        let held = db(1.001, 1.199);
        assert!((held + 6.02).abs() < 0.1, "duck=0.5 held at {held:.2} dB");
        assert!(db(1.6, 1.9).abs() < 0.05, "released: {:.2} dB", db(1.6, 1.9));
    }

    /// (seconds, value) of every `param` event on `channel`.
    fn lane(song: &Song, param: Param, channel: u16) -> Vec<(f64, f32)> {
        song.events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param { param: p, value, channel: c } if p == param && c == channel => {
                    Some((e.time, value))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_generative_lane_follows_its_expression_at_control_rate() {
        let song = parse_song(
            "bpm 120\ntrack lead\nC4:16\nautomate lead.cutoff\n\
             500 R:4 {1000 + 500 * sin(tau * s / 4)}:8 R:2 3000:2\n",
        )
        .unwrap();
        let pts = lane(&song, Param::Cutoff, channel_of(&song, "lead"));
        // the start value, 8 beats at 128 steps a beat (both ends), then
        // the ramp from the expression's last value
        let gen: Vec<_> = pts.iter().filter(|(t, _)| (2.0..=6.0).contains(t)).collect();
        assert_eq!(gen.len(), 8 * 128 + 1);
        for (k, &&(t, v)) in gen.iter().enumerate() {
            let beat = 4.0 + k as f64 / 128.0;
            assert!((t - beat * 0.5).abs() < 1e-9);
            let want = 1000.0 + 500.0 * (std::f64::consts::TAU * (beat - 4.0) / 4.0).sin();
            assert!((v as f64 - want).abs() < 1e-3, "beat {beat}: {v} vs {want}");
        }
        // the ramp after it starts where the expression ended (1000 at s = 8)
        let ramp: Vec<_> = pts.iter().filter(|(t, _)| *t > 7.0).collect();
        assert!((ramp[0].1 - (1000.0 + 2000.0 / 64.0)).abs() < 1.0, "{:?}", ramp[0]);
        assert_eq!(ramp.last().unwrap().1, 3000.0);
    }

    #[test]
    fn a_generative_lane_reads_seconds_through_a_tempo_lane_anywhere_in_the_file() {
        // the expression's lane comes first; the tempo lane that sets t is
        // below it (the scouting pass finds it)
        let song = parse_song(
            "track lead\nC4:16\nautomate lead.pan\n{t / 20}:16\n\
             automate bpm\n60 120:16\n",
        )
        .unwrap();
        let pts = lane(&song, Param::TrackPan, channel_of(&song, "lead"));
        // 16 beats from 60 to 120 bpm take 16 ln 2 = 11.09 s
        assert!((pts.last().unwrap().0 - 16.0 * 2f64.ln()).abs() < 0.01);
        for (secs, v) in pts {
            assert!((v as f64 - secs / 20.0).abs() < 1e-5, "t = {secs} read as {}", v * 20.0);
        }
        // `v` is the lane's value where the segment begins; `@N` is the
        // control rate in steps a beat
        let song = parse_song("track lead\nC4:4\nautomate lead.cutoff\n800 {v * (1 + p)}:4@4\n").unwrap();
        let pts = lane(&song, Param::Cutoff, channel_of(&song, "lead"));
        assert_eq!(pts.len(), 1 + 4 * 4 + 1);
        assert_eq!(pts[1].1, 800.0);
        assert_eq!(pts.last().unwrap().1, 1600.0);
    }

    #[test]
    fn an_open_generative_segment_runs_to_the_end_and_chaos_is_repeatable() {
        let text = "track lead\nC4:24\nautomate lead.cutoff\n\
                    {2000 + 1500 * lorenz(t / 2)}\nautomate lead.resonance: \
                    {0.5 + 0.4 * logistic(b * 4, 3.9)} during B\nsection B 8..12\n";
        // the section is defined below its first use: refused, as always
        assert!(parse_song(text).is_err());
        let text = "section B 8..12\ntrack lead\nC4:24\nautomate lead.cutoff\n\
                    {2000 + 1500 * lorenz(t / 2)}\nautomate lead.resonance: \
                    {0.5 + 0.4 * logistic(b * 4, 3.9)} during B base 0\n";
        let (a, b) = (parse_song(text).unwrap(), parse_song(text).unwrap());
        let lead = channel_of(&a, "lead");
        let cut = lane(&a, Param::Cutoff, lead);
        assert_eq!(cut, lane(&b, Param::Cutoff, lead));
        // to the last note-off (beat 24 minus the gate's gap), the Lorenz
        // attractor's x inside its range
        let end = cut.last().unwrap().0;
        assert!(end > 11.5 && end <= 12.0, "ends at {end} s");
        assert!(cut.iter().all(|&(_, v)| (500.0..=3500.0).contains(&v)));
        let res = lane(&a, Param::Resonance, lead);
        // the map takes a new value each quarter beat; a held value sends
        // one event, so beats 8..12 carry about sixteen
        let inside: Vec<_> = res.iter().filter(|(t, _)| (4.0..6.0).contains(t)).collect();
        assert!((15..=20).contains(&inside.len()), "{} events", inside.len());
        assert!(inside.iter().all(|&&(_, v)| (0.5..=0.9).contains(&v)));
        assert_eq!(res.last().unwrap(), &(6.0, 0.0), "base comes back at the section's end");
    }

    #[test]
    fn generative_lanes_refuse_what_they_cannot_do() {
        let bad = |text: &str, says: &str| {
            let e = parse_song(text).err().unwrap_or_default();
            assert!(e.contains(says), "{text:?} gave {e:?}");
        };
        bad("track a\nC4\nautomate a.cutoff\n{1000 + wobble(t)}:4\n", "unknown function");
        bad("track a\nC4\nautomate a.cutoff\n{1000 + t:4\n", "unmatched '{'");
        bad("track a\nC4\nautomate a.cutoff\n{v * 2}:4\n", "reads v");
        bad("track a\nC4\nautomate a.cutoff\n{1000} 500:4\n", "ends its lane");
        bad("track a\nC4\nautomate a.cutoff\n{log(b - 1)}:4\n", "at beat");
        bad("track a\nC4\nautomate bpm\n{100 + t}:4\n", "cannot read t");
        bad("track a\nC4\nautomate bpm\n{10}:4\n", "bpm must be");
        bad("track a\nC4\nautomate bpm\n{100 + b}\n", "needs a duration, e.g. {100 + b}:32");
        // out of range values clamp, with one warning for the segment
        let song = parse_song("track a\nC4\nautomate a.cutoff\n{30000 * p}:4\n").unwrap();
        assert_eq!(song.warnings.len(), 1, "{:?}", song.warnings);
        assert!(song.warnings[0].contains("clamped"));
        let top = lane(&song, Param::Cutoff, channel_of(&song, "a")).last().unwrap().1;
        assert_eq!(top, Param::Cutoff.accepts().1);
        // a phase lane takes one too: notes at beats 0..4 under a phase
        // of b / 16 play at 17/16 of their beats
        let song = parse_song("track a\nC4 C4 C4 C4 C4\nautomate a.phase\n{b / 16}:4\n").unwrap();
        let ons: Vec<f64> = song
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOn { .. }))
            .map(|e| e.time)
            .collect();
        for (k, on) in ons.iter().enumerate() {
            assert!((on - k as f64 * 0.5 * 17.0 / 16.0).abs() < 1e-6, "note {k} at {on} s");
        }
        bad("track a\nC4\nautomate a.phase\n{t / 8}:4\n", "cannot read t");
        bad("track a\nC4:8\nautomate a.phase\n{-2 * b}:4\n", "at beat");
        // the tempo itself can come from an expression of beats
        let song = parse_song("track a\nC4:8\nautomate bpm\n120 {120 + 60 * step(b - 4)}:8\n").unwrap();
        let off = song.events.iter().find(|e| matches!(e.kind, EventKind::NoteOff { .. })).unwrap();
        // 4 beats at 120 then about 4 at 180 (the gate's gap aside)
        assert!((off.time - (2.0 + 4.0 * 60.0 / 180.0)).abs() < 0.12, "note off at {}", off.time);
    }

    /// Every route at its extreme at once: FM 16 from a loud saw onto a
    /// resonant saw, filter FM 8 octaves, a full ring modulator, and two
    /// tracks feeding each other at gain 2 with no delay through full
    /// drive and a 12 dB treble boost. Nothing goes non-finite and the mix
    /// stays bounded (the feeds' own ceilings are xmod.rs's tests).
    #[test]
    fn every_route_at_its_extreme_stays_finite_and_bounded() {
        let song = parse_song(
            "track src vel=1 gain=0\nC3:4\n\
             track a fm_from=src fm=16 filter_fm_from=src filter_fm=8 \
             ringmod_from=src ringmod=1 feed_from=b feed=2 feed_time=0 dist=1 eq_high=12\nC4:4\n\
             track b filter_fm_from=a filter_fm=-8 feed_from=a feed=2 \
             feed_time=0 feed_limit=0 dist=1\nG4:4\n\
             automate src.waveform\n2\nautomate a.waveform\n2\nautomate b.waveform\n2\n\
             automate a.resonance\n4\nautomate b.resonance\n4\n",
        )
        .unwrap();
        let mut peak = 0.0f32;
        for (l, r) in render_offline(&song, 48_000.0) {
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0.01 && peak < 4.0, "peak {peak}");
    }

    /// A fast lane on a track's gain (a 4 Hz sine at 120 bpm) moves in
    /// 1/128-beat steps: the staircase would put sidebands 256 Hz either
    /// side of the tone, and the knob smoothing leaves them far below the
    /// lane's own 4 Hz sidebands.
    #[test]
    fn a_fast_generative_lane_leaves_no_zipper() {
        let song = parse_song(
            "bpm 120\ntrack a patch=deepsine vel=0.8\nA4:12\nautomate a.gain\n\
             {1 + 0.5 * sine(b * 2)}:12\n",
        )
        .unwrap();
        let sr = 48_000.0f64;
        let x: Vec<f32> = render_offline(&song, sr as f32).map(|(l, r)| 0.5 * (l + r)).collect();
        let seg = &x[(1.0 * sr) as usize..(5.0 * sr) as usize];
        let at = |f: f64| {
            let w = std::f64::consts::TAU * f / sr;
            let (c, mut s1, mut s2) = (2.0 * w.cos(), 0.0f64, 0.0f64);
            for (i, &v) in seg.iter().enumerate() {
                let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / seg.len() as f64).cos();
                let s0 = v as f64 * hann + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            s1 * s1 + s2 * s2 - c * s1 * s2
        };
        let carrier = at(440.0);
        let am = 10.0 * (at(444.0) / carrier).log10();
        let zipper = 10.0 * (at(440.0 + 256.0).max(at(440.0 - 256.0)) / carrier).log10();
        assert!(am > -20.0, "the lane's own sidebands should be strong: {am:.1} dB");
        assert!(zipper < -65.0, "zipper sidebands at {zipper:.1} dB");
    }

    #[test]
    fn routes_resolve_by_name_and_refuse_what_cannot_be_driven() {
        use crate::xmod::{Dest, Route};
        // a source defined below its listener, and a track feeding itself
        let song = parse_song(
            "track lead fm_from=mod fm=2 feed_from=lead feed=0.5\nC4:4\n\
             track mod gain=0\nG2:4\n",
        )
        .unwrap();
        let (lead, modu) = (channel_of(&song, "lead"), channel_of(&song, "mod"));
        assert!(song.mix.routes.contains(&Route { dest: Dest::Fm, src: modu, dst: lead }));
        assert!(song.mix.routes.contains(&Route { dest: Dest::Feed, src: lead, dst: lead }));
        assert_eq!(song.mix.routes.len(), 2);
        // a kit board takes ring and feed, but has no oscillator to FM
        assert!(parse_song("track beat kit=909 ringmod_from=lead ringmod=1\nBD\ntrack lead\nC4\n").is_ok());
        assert!(parse_song("track beat kit=909 fm_from=lead\nBD\ntrack lead\nC4\n").is_err());
        assert!(parse_song("track lead fm_from=nobody\nC4\n").is_err());
        assert!(parse_song("track lead fm_from=lead fm_from=lead\nC4\n").is_err());
        // a depth with nothing to listen to, on the line or in a lane
        assert!(parse_song("track lead fm=2\nC4\n").is_err());
        assert!(parse_song("track lead\nC4\nautomate lead.feed\n0 1:4\n").is_err());
        assert!(parse_song("track lead fm_from=lead\nC4\nautomate lead.fm\n0 2:4\n").is_ok());
        // a route belongs to the track it drives, never the bus
        assert!(parse_song("track lead fm_from=lead\nC4\nautomate fm\n0 2:4\n").is_err());
    }

    #[test]
    fn a_muted_modulator_is_heard_only_through_the_track_it_drives() {
        let take = |route: &str| {
            let text = format!(
                "automate reverb_wet\n0\ntail 0.1\n\
                 track mod gain=0\nD3:2\ntrack lead {route}\nA4:2\n"
            );
            parse_song(&text).unwrap()
        };
        let stem = |song: &Song, name: &str| {
            render_offline_solo(song, 48000.0, Some(channel_of(song, name))).collect::<Vec<(f32, f32)>>()
        };
        let energy = |x: &[(f32, f32)]| x.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>();
        let (plain, fm) = (take(""), take("fm_from=mod fm=4"));
        // the modulator's own stem is silent, yet the lead's stem carries
        // its FM: a stem bounce keeps every route
        assert!(energy(&stem(&fm, "mod")) < 1e-9 * energy(&stem(&fm, "lead")));
        let (a, b) = (stem(&plain, "lead"), stem(&fm, "lead"));
        let diff: f64 = a.iter().zip(&b).map(|(x, y)| ((x.0 - y.0) as f64).powi(2)).sum();
        assert!(diff > 0.1 * energy(&a), "the FM barely moved the lead: {diff}");
    }

    #[test]
    fn shapers_bring_the_song_clock_and_others_do_not() {
        let plain = parse_song("track a\nC4:4\n").unwrap();
        assert!(!plain
            .events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Clock { .. })));
        let gated = parse_song("bpm 100\ntrack a shape=x.\nC4:4\n").unwrap();
        let clocks: Vec<(f64, f64)> = gated
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Clock { beat, bpm } => Some((beat, bpm)),
                _ => None,
            })
            .collect();
        assert_eq!(clocks, vec![(0.0, 100.0)], "a steady tempo needs one clock");
        let ramp = parse_song("bpm 100\nautomate bpm\n100 R:1 140:1\ntrack a shape=pump\nC4:4\n")
            .unwrap();
        let n = ramp
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Clock { .. }))
            .count();
        assert!(n > 30, "a tempo ramp re-clocks every grid step: {n}");
        assert!(parse_song("track a shape=x?\nC4\n").is_err());
        assert!(parse_song("track a shape_beats=2\nC4\n").is_err());
    }

    /// A trance gate opens and shuts on the beat grid.
    #[test]
    fn a_trance_gate_follows_the_beat() {
        // 120 bpm: a sixteenth is 0.125 s; `x.` opens the first and shuts
        // the second of each pair
        let text = "automate reverb_wet\n0\nautomate echo\n0\ntrack a shape=x.\nC4:8\n";
        let song = parse_song(text).unwrap();
        let frames: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        let open = frames_rms(&frames, 0.51, 0.62, 48000.0);
        let shut = frames_rms(&frames, 0.64, 0.74, 48000.0);
        assert!(
            20.0 * (shut / open).log10() < -40.0,
            "gate shut only {:.1} dB",
            20.0 * (shut / open).log10()
        );
    }

    #[test]
    fn strip_inserts_and_the_strip_compressor_are_addressable() {
        let head = "track d kit=909 comp=-20 comp_ratio=2 comp_makeup=3 dist=0.3 dist_mode=2 \
                    eq_low=-4 eq_mid_freq=400\nBD\n";
        for lane in [
            "d.comp_ratio",
            "d.comp_attack",
            "d.dist",
            "d.eq_high",
            "d.flt_mode",
            "d.flt_cutoff",
            "d.flt_q",
            "d.flt_drive",
            "d.flt_mix",
            "d.shape_depth",
            "d.duck_hold",
        ] {
            assert!(
                parse_song(&format!("{head}automate {lane}\n1\n")).is_ok(),
                "{lane} refused"
            );
        }
        // the bus compressor's IN switch has no strip meaning
        assert!(parse_song(&format!("{head}automate d.comp_in\n1\n")).is_err());
        // unscoped, master controls
        assert!(parse_song(&format!("{head}automate limit\n-8\nautomate clip\n3\n")).is_ok());
    }

    /// A strip insert with memory hears the track's summed voices once a
    /// sample. Run per voice card, a sample-rate reducer at 29.6 kHz held
    /// one card's sample for all eight cards of a chord and raised the
    /// track 2.5 dB; on the summed chord it is all but transparent, as it
    /// is on one signal.
    #[test]
    fn strip_inserts_hear_the_whole_chord() {
        let take = |opts: &str| -> Vec<(f32, f32)> {
            let text = format!(
                "tail 0.1\nautomate reverb_wet\n0\nautomate echo\n0\n\
                 track p patch=superwall {opts}\n[F3 G#3 C4 F4]:4\n"
            );
            render_offline(&parse_song(&text).unwrap(), 48000.0).collect()
        };
        let rms = |f: &[(f32, f32)]| {
            (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / f.len() as f64).sqrt()
        };
        let plain = rms(&take(""));
        let held = rms(&take("dist=0.1 dist_mode=4"));
        let db = 20.0 * (held / plain).log10();
        assert!(db.abs() < 0.2, "a near-transparent hold moved the chord {db:+.2} dB");
    }

    /// A strip's EQ on a chord is the plain chord put through that EQ once
    /// a sample: the filter hears the channel's summed voice cards, not
    /// each card in turn. Only the master's tanh, 40 dB down, separates the
    /// two, over the first quarter second (later the supply's load, which
    /// follows the output level, drifts the voices apart).
    #[test]
    fn a_strip_eq_on_a_chord_is_the_eq_run_once_on_the_sum() {
        use crate::inserts::{Eq3, EqKnob};
        let take = |opts: &str| -> Vec<(f32, f32)> {
            let text = format!(
                "automate reverb_wet\n0\nautomate echo\n0\n\
                 track p patch=superwall gain=0.1 chorus_send=0 {opts}\n[F3 G#3 C4 F4]:4\n"
            );
            render_offline(&parse_song(&text).unwrap(), 48000.0)
                .take(12_000)
                .collect()
        };
        let plain = take("");
        let heard = take("eq_low=-12 eq_mid=12 eq_mid_q=2 eq_high=9");
        let mut eq = Eq3::new(48000.0);
        eq.set(EqKnob::LowGain, -12.0);
        eq.set(EqKnob::MidGain, 12.0);
        eq.set(EqKnob::MidQ, 2.0);
        eq.set(EqKnob::HighGain, 9.0);
        let (mut err, mut sig) = (0f64, 0f64);
        for (&(l, r), &(hl, hr)) in plain.iter().zip(&heard) {
            let (el, er) = eq.process(l, r);
            err += ((hl - el) as f64).powi(2) + ((hr - er) as f64).powi(2);
            sig += (hl as f64).powi(2) + (hr as f64).powi(2);
        }
        let db = 10.0 * (err / sig).log10();
        assert!(
            sig > 0.0 && db < -50.0,
            "the chord's EQ is {db:.1} dB off one EQ on the sum"
        );
    }

    #[test]
    fn strip_filter_cuts_drum_highs_and_bypasses_cleanly_at_mix_zero() {
        let take = |opts: &str| -> Vec<(f32, f32)> {
            let text = format!(
                "tail 0.05\nautomate reverb_wet\n0\nautomate echo\n0\n                 track d kit=909 {opts}\nOH:2\n"
            );
            render_offline(&parse_song(&text).unwrap(), 48000.0).collect()
        };
        let rms = |f: &[(f32, f32)]| {
            (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / f.len() as f64).sqrt()
        };
        let plain = take("");
        let bypassed = take("flt_mode=0 flt_cutoff=800 flt_mix=0");
        assert_eq!(plain, bypassed, "flt_mix=0 must match untouched track bit-for-bit");
        let closed = take("flt_mode=0 flt_cutoff=1500 flt_q=0.707");
        let db = 20.0 * (rms(&closed) / rms(&plain)).log10();
        assert!(db < -15.0, "LP24 at 1.5 kHz only cut OH by {db:.1} dB");
    }

    /// The master limiter's ceiling is the bounce's true peak (the DC
    /// blocker runs before it and no tanh after), it lowers a dense loop's
    /// crest, and a threshold first set mid-song lands without a dropout:
    /// the song is armed at its downbeat.
    #[test]
    fn the_master_limiter_holds_its_ceiling_in_a_bounce() {
        let body = "track k kit=909\n(BD)x16\ntrack h kit=909\n(R:0.5 OH:0.5)x16\n\
                    track b patch=deepsine gain=2\n(F1:0.5 F2:0.5)x16\n";
        let take = |head: &str| -> Vec<(f32, f32)> {
            let song = parse_song(&format!("bpm 128\ntail 0.2\n{head}{body}")).unwrap();
            render_offline(&song, 48000.0).collect()
        };
        let peak = |f: &[(f32, f32)]| f.iter().fold(0f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()));
        let rms = |f: &[(f32, f32)]| {
            (f.iter().map(|&(l, r)| (l * l + r * r) as f64).sum::<f64>() / (2 * f.len()) as f64)
                .sqrt() as f32
        };
        let crest = |f: &[(f32, f32)]| 20.0 * (peak(f) / rms(f)).log10();
        let plain = take("");
        let limited = take("automate limit\n-16\nautomate limit_ceiling\n-2\n");
        let ceiling = 10f32.powf(-2.0 / 20.0);
        assert!(peak(&limited) <= ceiling, "peak {} over {ceiling}", peak(&limited));
        assert!(peak(&limited) > ceiling * 0.99, "the ceiling is reached: {}", peak(&limited));
        assert!(
            crest(&limited) < crest(&plain) - 4.0,
            "crest {:.1} -> {:.1}",
            crest(&plain),
            crest(&limited)
        );
        // set at beat 4 (1.875 s): no run of silence where it lands
        let late = take("automate limit\n0 R:4 -16:0.01@step\n");
        let at = (4.0 * 60.0 / 128.0 * 48000.0) as usize;
        let quiet = late[at - 200..at + 400]
            .windows(24)
            .any(|w| w.iter().all(|&(l, r)| l == 0.0 && r == 0.0));
        assert!(!quiet, "engaging the limiter dropped a run of silence into the mix");
    }

    /// A note that finds all 64 cards sounding cuts one, and the bounce
    /// says so: once per track that lost sound, with the time.
    #[test]
    fn the_voice_cap_warns_once_per_track_with_the_time() {
        let notes: Vec<String> = (30..100).map(|n| n.to_string()).collect();
        let text = format!(
            "bpm 120\ntrack pad\n[{}]:2\ntrack lead\nR:1 C5:1\n",
            notes.join(" ")
        );
        let song = parse_song(&text).unwrap();
        let mut r = render_offline(&song, 48000.0);
        for _ in r.by_ref().take(48000) {}
        let w = r.steal_warnings();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].contains("track 'pad' lost a held note at 0.00 s")
                && w[0].contains("7 held notes"),
            "{}",
            w[0]
        );
        // a song inside the cap warns nothing
        let song = parse_song("track pad\n[C4 E4 G4]:2\n").unwrap();
        let mut r = render_offline(&song, 48000.0);
        for _ in r.by_ref().take(4800) {}
        assert!(r.steal_warnings().is_empty());
    }

    /// comp_ratio is the ratio N:1 with a real range, on a strip and on
    /// the bus; values outside 1..20 are clamped with a warning.
    #[test]
    fn comp_ratio_is_the_ratio() {
        let song = parse_song(
            "track d kit=909 comp=-20 comp_ratio=6\nBD\nautomate comp_ratio\n20\n",
        )
        .unwrap();
        assert!(song.warnings.is_empty(), "{:?}", song.warnings);
        let ratios: Vec<f32> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::Param { param: Param::CompRatio, value, .. } => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(ratios, vec![6.0, 20.0]);
        let under = parse_song("track d kit=909\nBD\nautomate comp_ratio\n0\n").unwrap();
        assert_eq!(under.warnings.len(), 1);
        assert!(under.warnings[0].contains("comp_ratio 0 clamped to 1"), "{:?}", under.warnings);
        let over = parse_song("track d kit=909\nBD\nautomate comp_ratio\n30\n").unwrap();
        assert!(over.warnings[0].contains("comp_ratio 30 clamped to 20"), "{:?}", over.warnings);
    }

    /// A group bus sums its tracks' strips into a strip of its own: the
    /// bus's fader moves the group and leaves other tracks alone; its
    /// shaper gates the group on the sixteenths; a member's stem goes
    /// through its bus and the bus's stem is the group.
    #[test]
    fn a_bus_carries_its_tracks_through_its_strip() {
        use crate::voice_manager::{BUS_CHANNEL_BASE, MIX_CHANNEL};
        let base = "bpm 120\ntail 0\ntrack pad\n[C4 E4 G4]:4\ntrack bass\nC2:4\n\
                    track lead\nC5:4\nautomate reverb_wet\n0\nautomate chorus_mix\n0\n";
        let render = |text: &str, solo: Option<u16>| -> Vec<(f32, f32)> {
            let song = parse_song(text).unwrap();
            render_offline_solo(&song, 48000.0, solo).take(96000).collect()
        };
        let plain = render(base, None);
        // unity bus: the same mix (summed in another order)
        let unity = render(&format!("{base}bus music tracks=pad,bass\n"), None);
        let err = plain
            .iter()
            .zip(&unity)
            .map(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs()))
            .fold(0.0f32, f32::max);
        assert!(err < 1e-5, "unity bus off by {err}");
        // the bus fader at 0: only the lead is left, exactly its stem
        let song = parse_song(&format!("{base}bus music tracks=pad,bass gain=0\n")).unwrap();
        assert_eq!(song.mix.buses, vec![(BUS_CHANNEL_BASE, vec![1, 2])]);
        let shut = render(&format!("{base}bus music tracks=pad,bass gain=0\n"), None);
        let lead = render(base, Some(3));
        let err = shut
            .iter()
            .zip(&lead)
            .map(|(a, b)| (a.0 - b.0).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-6, "a muted bus leaves the lead alone: {err}");
        // a member's stem goes through its bus, and the bus's is the group
        let pad = render(&format!("{base}bus music tracks=pad,bass gain=0\n"), Some(1));
        assert!(pad.iter().all(|f| f.0 == 0.0), "the pad's stem is muted with its bus");
        let group = render(&format!("{base}bus music tracks=pad,bass\n"), Some(BUS_CHANNEL_BASE));
        // (the master chain is not linear, so the group is the mix with
        // the lead's fader down, not the sum of two stems)
        let pad_bass = render(&base.replace("track lead", "track lead gain=0"), None);
        let err = group
            .iter()
            .zip(&pad_bass)
            .map(|(a, b)| (a.0 - b.0).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-5, "the bus stem is its tracks: {err}");
        // a step gate on the bus: shut sixteenths drop to silence while
        // the lead plays on
        let gated = render(&format!("{base}bus music tracks=pad,bass shape=x.x.x.x.\n"), None);
        let open = frames_rms(&gated, 0.27, 0.36, 48000.0);
        let shut = frames_rms(&gated, 0.40, 0.48, 48000.0);
        let lead_shut = frames_rms(&lead, 0.40, 0.48, 48000.0);
        assert!(open > 2.0 * shut, "open {open} shut {shut}");
        assert!((shut - lead_shut).abs() < 0.05 * lead_shut, "shut {shut} lead {lead_shut}");
        // `bus mix` gates the whole two-track, lead included
        let mixed = render(&format!("{base}bus mix shape=x.x.x.x.\n"), None);
        assert!(frames_rms(&mixed, 0.40, 0.48, 48000.0) < 1e-4);
        assert!(frames_rms(&mixed, 0.27, 0.36, 48000.0) > 0.01);
        let song = parse_song(&format!("{base}bus mix shape=x.x.x.x.\n")).unwrap();
        assert_eq!(song.mix.buses, vec![(MIX_CHANNEL, vec![])]);
    }

    /// `automate mix.stutter` is the mix-bus glitch, the same insert as
    /// unscoped `automate stutter`.
    #[test]
    fn the_mix_bus_takes_the_glitch_lanes() {
        let base = "bpm 120\ntail 0\ntrack pad\n[C4 E4 G4]:4\nbus mix\n";
        let a = parse_song(&format!("{base}automate stutter\n0 >1 16 >2 0\n")).unwrap();
        let b = parse_song(&format!("{base}automate mix.stutter\n0 >1 16 >2 0\n")).unwrap();
        let ra: Vec<(f32, f32)> = render_offline(&a, 48000.0).take(96000).collect();
        let rb: Vec<(f32, f32)> = render_offline(&b, 48000.0).take(96000).collect();
        assert!(ra == rb);
    }

    /// What a bus line refuses, each with a reason.
    #[test]
    fn bus_lines_say_what_is_wrong() {
        let base = "track pad\nC4\ntrack kick kit=909\nBD\n";
        for (tail, want) in [
            ("bus music tracks=pad,nope\n", "no track named 'nope'"),
            ("bus a tracks=pad\nbus b tracks=pad\n", "'pad' is already on bus a"),
            ("bus a tracks=pad\nbus b tracks=a\n", "'a' is a bus"),
            ("bus music tracks=pad\nC4\n", "a bus plays no notes"),
            ("bus music\n", "bus music needs its tracks"),
            ("bus mix tracks=pad\n", "takes no tracks="),
            ("bus mix eq_low=3\n", "bus mix takes gain, the duck and the shape"),
            ("bus music tracks=pad cutoff=300\n", "unknown bus option 'cutoff=300'"),
            ("bus music tracks=pad\nautomate music.cutoff\n300\n", "is a bus"),
            ("bus mix\nautomate mix.eq_low\n3\n", "is the whole mix"),
            ("bus music tracks=pad duck=0.5 duck_from=music\n", "'music' is a bus"),
            ("bus pad tracks=kick\n", "already names a track"),
        ] {
            let e = parse_song(&format!("{base}{tail}")).err().unwrap_or_default();
            assert!(e.contains(want), "{tail:?}: {e}");
        }
        // a bus keyed off a kick ducks the group on every hit
        let song =
            parse_song(&format!("{base}bus music tracks=pad duck=0.8 duck_from=kick.BD\n")).unwrap();
        assert_eq!(song.mix.duck_keys.len(), 1);
    }

    /// A seek (`>N`) moves the cursor on a synth track exactly as on a
    /// kit track, and on automation lanes; `->N` is not a seek, and every
    /// lane's error says how to write one.
    #[test]
    fn seeks_are_the_same_on_every_lane() {
        for text in [
            "track s\nC4 ->4 D4\n",
            "track k kit=909\nBD ->4 SD\n",
            "track s\nC4:8\nautomate s.cutoff\n500 ->4 900\n",
        ] {
            let e = parse_song(text).err().unwrap_or_default();
            assert!(e.contains("unknown token '->4'; a time seek is written >4"), "{text:?}: {e}");
        }
        let ons = |text: &str| -> Vec<(f64, u8)> {
            parse_song(text)
                .unwrap()
                .events
                .iter()
                .filter_map(|e| match e.kind {
                    EventKind::NoteOn { note, .. } => Some((e.time, note)),
                    _ => None,
                })
                .collect()
        };
        for seek in [">4"] {
            let synth = ons(&format!("bpm 120\ntrack s\nC4 {seek} D4 >1 E4\n"));
            let kit = ons(&format!("bpm 120\ntrack k kit=909\nBD {seek} SD >1 CH\n"));
            let times = |v: &[(f64, u8)]| v.iter().map(|e| e.0).collect::<Vec<_>>();
            assert_eq!(times(&synth), vec![0.0, 0.5, 2.0], "{seek}");
            assert_eq!(times(&synth), times(&kit), "{seek}");
            let lane = parse_song(&format!("track s\nC4:8\nautomate s.cutoff\n500 {seek} 900\n"))
                .unwrap();
            let at: Vec<f64> = lane
                .events
                .iter()
                .filter(|e| matches!(e.kind, EventKind::Param { param: Param::Cutoff, .. }))
                .map(|e| e.time)
                .collect();
            assert_eq!(at, vec![0.0, 2.0], "{seek}");
        }
    }

    /// `duck_at=` lists the beats a strip ducks on (beats, sections and
    /// `A..B/S` ranges); a listed strip ignores the kick unless
    /// `duck_from=` asks for it.
    #[test]
    fn duck_at_dips_on_the_listed_beats() {
        let hits = |spec: &str| {
            let mut sections = std::collections::HashMap::new();
            sections.insert("DROP".to_string(), (8.0, 10.0));
            parse_hit_list(spec, &sections, &Default::default())
        };
        assert_eq!(hits("4,1,2.5").unwrap(), vec![1.0, 2.5, 4.0]);
        assert_eq!(hits("0..2/0.5").unwrap(), vec![0.0, 0.5, 1.0, 1.5]);
        assert_eq!(hits("DROP..DROP.end,3,3").unwrap(), vec![3.0, 8.0, 9.0]);
        assert!(hits("4..2").unwrap_err().contains("ends before it starts"));
        assert!(hits("0..4/0").unwrap_err().contains("step above 0"));
        assert!(hits("NOPE").unwrap_err().contains("not a beat or a defined section"));
        let base = "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack kick kit=909 gain=0\n\
                    BD BD BD BD BD BD BD BD\n";
        let pad = |opts: &str| -> Vec<(f32, f32)> {
            let song = parse_song(&format!("{base}track pad {opts}\n[C4 E4 G4]:4\n")).unwrap();
            assert!(song.warnings.is_empty(), "{:?}", song.warnings);
            render_offline(&song, 48000.0).take(96000).collect()
        };
        let open = pad("");
        let listed = pad("duck=1 duck_release=0.05 duck_at=1.5,3");
        let kicked = pad("duck=1 duck_release=0.05");
        // just after beat 1.5 (0.75 s) and 3 (1.5 s): ducked; just after
        // the kicks on beats 1 and 2: not (and the kick-keyed strip is)
        let w = |x: &[(f32, f32)], t: f64| frames_rms(x, t + 0.004, t + 0.03, 48000.0);
        for t in [0.75, 1.5] {
            assert!(w(&listed, t) < 0.4 * w(&open, t), "listed hit at {t} s");
        }
        for t in [0.5, 1.0] {
            assert!(w(&listed, t) > 0.8 * w(&open, t), "no kick duck at {t} s");
            assert!(w(&kicked, t) < 0.4 * w(&open, t), "kick duck at {t} s");
        }
        let song = parse_song(&format!("{base}track pad duck_at=1\nC4\n")).unwrap();
        assert!(song.warnings[0].contains("never sets duck="), "{:?}", song.warnings);
        // a bus takes the list too
        let song = parse_song(&format!(
            "{base}track pad\nC4\nbus music tracks=pad duck=0.7 duck_at=0..4\n"
        ))
        .unwrap();
        let n = song.events.iter().filter(|e| matches!(e.kind, EventKind::DuckHit { .. })).count();
        assert_eq!(n, 4);
    }

    /// `duck_from=TRACK.onset` keys a duck off that track's audio: a
    /// silent kick (gain=0 still drives it) dips the pad on each hit,
    /// within a few milliseconds of where its note-ons would.
    #[test]
    fn an_onset_key_ducks_on_the_audio_hits() {
        let base = "bpm 120\ntail 0\nautomate reverb_wet\n0\ntrack kick kit=909 gain=0\n\
                    R:0.5 BD BD BD\n";
        let render = |key: &str| -> Vec<(f32, f32)> {
            let song = parse_song(&format!(
                "{base}track pad duck=1 duck_release=0.05 duck_from={key}\n[C4 E4 G4]:4\n"
            ))
            .unwrap();
            assert!(song.warnings.is_empty(), "{:?}", song.warnings);
            render_offline(&song, 48000.0).take(96000).collect()
        };
        let by_onset = render("kick.onset");
        let by_note = render("kick");
        let open = render("kick.CH");
        let w = |x: &[(f32, f32)], t: f64| frames_rms(x, t + 0.006, t + 0.03, 48000.0);
        for t in [0.25, 0.75, 1.25] {
            assert!(w(&by_onset, t) < 0.4 * w(&open, t), "onset duck at {t} s");
            assert!(
                (w(&by_onset, t) - w(&by_note, t)).abs() < 0.05 * w(&open, t),
                "onset vs note key at {t} s"
            );
            // and not before the hit
            let pre = |x: &[(f32, f32)]| frames_rms(x, t - 0.03, t - 0.002, 48000.0);
            assert!(pre(&by_onset) > 0.8 * pre(&open), "early at {t} s");
        }
        // a bus can key off its audio, not its notes
        let ok = parse_song(&format!(
            "{base}track pad duck=0.5 duck_from=drums.onset\nC4\nbus drums tracks=kick\n"
        ));
        assert!(ok.is_ok(), "{:?}", ok.err());
        let e = parse_song(&format!(
            "{base}track pad duck=0.5 duck_from=drums\nC4\nbus drums tracks=kick\n"
        ))
        .err()
        .unwrap();
        assert!(e.contains("duck_from=drums.onset"), "{e}");
    }

    /// The onset detector fires once per transient: on a drum hit, once
    /// for a held tone's start, and never on silence or a steady level.
    #[test]
    fn the_onset_detector_fires_once_per_transient() {
        let sr = 48000.0;
        let mut d = crate::inserts::OnsetDetector::new(sr);
        let mut fired = Vec::new();
        for n in 0..96000usize {
            let t = n as f32 / sr;
            // a 220 Hz tone from 0.2 s to 1.2 s, and clicks at 1.5 and 1.8 s
            let mut x = if (0.2..1.2).contains(&t) {
                0.3 * (std::f32::consts::TAU * 220.0 * t).sin()
            } else {
                0.0
            };
            for c in [1.5f32, 1.8] {
                let k = t - c;
                if (0.0..0.05).contains(&k) {
                    x += 0.5 * (-k / 0.008).exp() * (std::f32::consts::TAU * 80.0 * k).sin();
                }
            }
            if d.step(x) {
                fired.push(t);
            }
        }
        assert_eq!(fired.len(), 3, "{fired:?}");
        for (got, want) in fired.iter().zip([0.2f32, 1.5, 1.8]) {
            assert!((got - want).abs() < 0.003, "{fired:?}");
        }
    }

    /// `bounce` renders a span of the song to a reel; a sampler track
    /// plays it (`sample=@NAME`) at the level it printed, and a slice
    /// track's picks play its slices.
    #[test]
    fn a_bounce_replays_its_span_at_its_own_level() {
        let text = "bpm 120\ntail 0.5\nautomate reverb_wet\n0\ntrack pad\n[C4 E4 G4]:4\n\
                    bounce b from 0..4 tracks=pad\ntrack mem sample=@b slice=1 vel=1\n>6 0\n";
        let song = parse_song(text).unwrap();
        assert_eq!(song.bounces.len(), 1);
        let b = &song.bounces[0];
        assert_eq!((b.from_s, b.to_s, b.tracks.clone()), (0.0, 2.0, Some(vec![1])));
        assert_eq!(song.samplers[0].data.frames(), 96000);
        // the pick is one slice long: 4 beats from beat 6 (3 s), less the
        // gate's 80 ms
        let offs: Vec<f64> = song
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::NoteOff { channel, .. } if channel != 1))
            .map(|e| e.time)
            .collect();
        assert!((offs[0] - 4.92).abs() < 1e-6, "{offs:?}");
        let out: Vec<(f32, f32)> = render_offline(&song, 48000.0).collect();
        let first = frames_rms(&out, 0.2, 1.8, 48000.0);
        let again = frames_rms(&out, 3.2, 4.8, 48000.0);
        let db = 20.0 * (again / first).log10();
        assert!(db.abs() < 1.0, "the replay is {db} dB off the original");
        // and the track's own gain= still sets the replay's level
        let half = parse_song(&text.replace("slice=1 vel=1", "slice=1 vel=1 gain=0.5")).unwrap();
        let out: Vec<(f32, f32)> = render_offline(&half, 48000.0).collect();
        let db = 20.0 * (frames_rms(&out, 3.2, 4.8, 48000.0) / first).log10();
        assert!((db + 6.0).abs() < 1.0, "gain=0.5 replays {db} dB off the original");
    }

    /// Slice-track tokens: an index, `r`, `+S`/`-S`, `gD` (dB), `pP`, in
    /// any order, with the note tokens' `:beats` `@vel` `~shift`; chords
    /// pick several, `R` rests, and a pick lasts one slice by default.
    #[test]
    fn slice_tokens_pick_reverse_pitch_gain_and_pan() {
        let (picks, dur, vel, shift) = parse_slice_token("7r+3g-6p0.5:0.5@0.6~0.01", 16, 0.8).unwrap();
        assert_eq!(picks.len(), 1);
        let h = picks[0];
        assert_eq!((h.slice, h.reverse, h.semis, h.pan), (7, true, 3.0, 0.5));
        assert!((h.gain - 0.501).abs() < 0.001);
        assert_eq!((dur, vel, shift), (0.5, 0.6, 0.01));
        let (picks, dur, ..) = parse_slice_token("[2 9r-12]", 16, 0.8).unwrap();
        assert_eq!(picks.iter().map(|h| (h.slice, h.reverse, h.semis)).collect::<Vec<_>>(),
                   vec![(2, false, 0.0), (9, true, -12.0)]);
        assert!(dur.is_nan(), "no duration: the track's slice length");
        let (picks, dur, ..) = parse_slice_token("R:2", 16, 0.8).unwrap();
        assert!(picks.is_empty() && dur == 2.0);
        assert!(parse_slice_token("16", 16, 0.8).unwrap_err().contains("past the last one"));
        assert!(parse_slice_token("3x", 16, 0.8).unwrap_err().contains("r reverses"));
        assert!(parse_slice_token("3g", 16, 0.8).unwrap_err().contains("number"));
        // on a track: picks default to one slice (a 4-beat bounce in 16
        // slices: a sixteenth each) and land as slice events
        let song = parse_song(
            "bpm 120\ntrack k kit=909\nBD BD BD BD\nbounce b from 0..4 tracks=k\n\
             track mem sample=@b slice=16\n>4 3 3 7 0r\n",
        )
        .unwrap();
        let ons: Vec<(f64, u16, bool)> = song
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::SliceOn { hit, .. } => Some((e.time, hit.slice, hit.reverse)),
                _ => None,
            })
            .collect();
        assert_eq!(ons, vec![(2.0, 3, false), (2.125, 3, false), (2.25, 7, false), (2.375, 0, true)]);
    }

    /// What bounce and slice lines refuse, with a reason; and bounces
    /// render in the order they need (a bounce of a track that plays
    /// another bounce comes after it).
    #[test]
    fn bounces_render_in_order_and_refuse_cycles() {
        let base = "bpm 120\ntrack k kit=909\nBD BD BD BD\n";
        for (tail, want) in [
            ("track m sample=@nope slice=4\n0\n", "no `bounce nope from ...` line above"),
            ("bounce a 0..4\n", "needs its span"),
            ("bounce a from 4..2\n", "ends before it starts"),
            ("bounce a from 0..4 tracks=zz\n", "no track named 'zz'"),
            ("bounce a from 0..4\nbounce a from 0..2\n", "defined twice"),
            ("bounce a from 0..4\ntrack m sample=@a slice=4 chop=4\n0\n", "pick one"),
            ("bounce a from 0..4\ntrack m sample=@a stretch\nC4\n", "add slice=N"),
            ("bounce a from 0..4\ntrack m sample=@a slice=4\n0\n", "hears a track that plays it"),
            ("bounce a from 0..4\ntrack m sample=@a slice=4\n0 4\n", "past the last one"),
        ] {
            let e = parse_song(&format!("{base}{tail}")).err().unwrap_or_default();
            assert!(e.contains(want), "{tail:?}: {e}");
        }
        // b hears m, which plays a: a renders first, and b's reel is not
        // silent where m plays
        let song = parse_song(&format!(
            "{base}bounce a from 0..1 tracks=k\ntrack m sample=@a slice=1 vel=1\n>4 0\n\
             bounce b from 4..5 tracks=m\ntrack n sample=@b slice=1\n>8 0\n"
        ))
        .unwrap();
        let reel = &song.samplers[1].data;
        let peak = reel.left.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.05, "bounce b heard m playing bounce a: peak {peak}");
    }

    /// A piano track takes plain notes and its own knobs, renders, and
    /// refuses other instruments' knobs and unknown presets.
    #[test]
    fn piano_track_parses_and_sounds() {
        let song = parse_song(
            "bpm 120\ntail 0.1\ntrack p piano=felt pno_tone=0.4 tuning=just\n[C4 E4]:0.5@0.6 G4+3c:0.5\nautomate p.pno_pedal\n0 1:0.5\n",
        )
        .unwrap();
        assert!(song.events.iter().any(|e| matches!(e.kind, EventKind::NoteOn { note: 67, .. })));
        let x = stem_of(&song, "p");
        assert!(x.iter().any(|v| v.0.abs() > 1e-3) && x.iter().all(|v| v.0.is_finite() && v.1.is_finite()));
        for bad in ["track p piano=toy\nC4\n", "track p piano str_decay=1\nC4\n", "track s string pno_tone=1\nC4\n"] {
            assert!(parse_song(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn violin_track_parses_slurs_lanes_and_refuses_guitar_opts() {
        let song = parse_song(concat!(
            "bpm 90\n",
            "track v violin=strad vln_force=0.72 vln_pos=0.11 vln_vib_rate=5.8\n",
            "D4:1d F4:0.5L A4>C5:1.5Lv0.24 [D4 A4]:1u G3:0.5p R:0.5\n",
            "automate vln_vib\n",
            "0.0 0.0:1 0.25:2\n",
        ))
        .unwrap();
        assert_eq!(song.instruments.len(), 1);
        assert!(song.events.iter().any(|e| matches!(e.kind, EventKind::Violin { .. })));
        let bad = parse_song("bpm 90\ntrack v violin=strad capo=2\nA4\n").err().unwrap_or_default();
        assert!(bad.contains("guitar track"), "got: {bad}");
    }
}

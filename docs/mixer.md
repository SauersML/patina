# The mixer

Every track owns a desk channel. On the track line or as a lane (`automate bass.gain`): `gain=` (linear 0–4: 0 mutes, 2 is +6 dB, 4 is +12 dB), `pan=`, the sends (`reverb_send=` `spring_send=` `chorus_send=` `echo_send=`), and in signal order:

## Worn tape

`wow=` `flutter=` `age=` `hiss=` (0–1, 0 = out): the cheap cassette this one part was recorded on, while the rest of the song stays steady. `wow` is a slow, irregular drift of the pitch (15 cents rms at 1, and in proportion below) with a small slip every ten seconds or so, `flutter` the fast shiver, `age` takes the treble first (8 kHz is down 6 dB at 0.4 and 15 dB at 1) and drops out for a moment now and then, `hiss` rises and falls with the part and stops when it does. Every track has a machine of its own and no two drift alike; `bus old tracks=pad,piano wow=0.4 age=0.3 reverb_send=0.3` puts both on the same one (give the bus the sends: a track's own leave before its bus's tape). It comes before the track's EQ and drive; for a tape after them, put it on a bus. The part stays on the beat: its notes go out early by as much as the tape is late (13 ms at `wow=0.4 flutter=0.3`, 27 at most), so only a note on the song's very first beat comes late, and a short rest at the start avoids that. Played by hand (`--keys`), the track comes without its wow and flutter, so that it answers at once (unless its bus has a tape: that one stays). What hears the track before its tape hears it early by the same amount: a track ducked by a taped drum (`duck_from=`), a string it excites (`excite=`). And what modulates a taped track (`fm_from=`, `filter_fm_from=`, `ringmod_from=`, `feed_from=`) reaches it that much late. The master's `tape_*` is the whole mix's machine.

## EQ

`eq_low=` `eq_mid=` `eq_high=` (dB, 0 = out) at `eq_low_freq=` (100 Hz) `eq_mid_freq=` (1 kHz, `eq_mid_q=` 0.7) `eq_high_freq=` (8 kHz) — low shelf, peak, high shelf.

## Drive

`dist=` (0–1, 0 = out) through `dist_mode=` 0 tanh · 1 hard clip · 2 foldback (all three antialiased) · 3 bitcrush (16 → 2 bits) · 4 sample-rate reduce (down 7 octaves), blended by `dist_mix=`. The shapers drive up to +36 dB and give half of it back, so they thicken rather than just get louder: a −9 dBFS supersaw chord at `dist=0.5` (tanh) loses 2.3 dB of peak, gains 4.4 dB of RMS, and its crest goes from 14.4 to 7.7 dB. The two lo-fi modes keep the level. The EQ, drive and compressor hear the whole track (a chord, not each note), once a sample.

## Three bands

`ott=` (0–1, 0 = out), what producers call OTT, makes a sound dense and bright. It splits the track into lows, mids and highs (at 240 Hz and 1.9 kHz) and pulls each of them towards the same level: what is loud comes down, what is soft comes up, by 12 dB at most. At 0.5 the distance between loud and soft is halved. A soft track gets much louder this way, so set its `gain=` once `ott=` is in; hiss over about −70 dBFS comes up too. The start of a sound is through before its band has come down, so drums get sharper: at 0.5 the peaks of kicks, snares and toms come up by 2 to 3 dB and those of hats by about 6. A saw starts at most 3 dB over the level it settles at, but up to 10 dB over it, for up to 20 ms, when it follows a note 20 dB softer. It sits after `dist=` and ahead of the fader and the duck.

## Filter

`flt_cutoff=` (Hz) puts it in, with `flt_mode=` 0 low-pass · 1 band-pass · 2 high-pass, or 3 · 4 · 5 for the same three at half the slope, `flt_q=` (0.5–20: 0.707 is flat, more rings at the cutoff), `flt_drive=` (0–1, saturates what goes in) and `flt_mix=` (0 = out). A patch's `cutoff` filters each note, this one the whole track after its drive, drums and recordings too: `automate drums.flt_cutoff`.

## Fader

Times the **duck** and the **shaper**. `duck=` (depth 0–1: 0.5 = −6 dB) dips the strip on every kick, or on the notes of one track with `duck_from=kick` (`duck_from=beat.BD` keys off one drum voice, or one note, of a track), on several of them at once, each with its share of `duck=` (`duck_from=kick.BD,kick.SD@0.6`: the snare dips 0.6 as far as the kick, however hard either is struck, and the deeper dip counts at every moment), on the audio of one track with `duck_from=loop.onset` (an onset detector on its raw output: a fast peak follower jumping 6 dB over a 100 ms one, above −50 dBFS, at most one per 40 ms; a `gain=0` track or a bus keys it too), or on a list of beats with `duck_at=4,8,12.5,16..32/0.5,DROP..DROP.end` (beats, sections, and `A..B/step` ranges up to B; a listed strip skips the kick unless `duck_from=` asks), shaped by `duck_attack=` `duck_hold=` `duck_release=` (seconds). `shape=` is a tempo-synced volume shaper: a curve (`pump` `saw` `ramp` `sine` `square` `tri`, one beat per cycle) or a trance gate (`shape=x.x.xx.x`: `x` open, `.` shut, `0`–`9` ninths, a sixteenth per step), with `shape_beats=` (cycle length), `shape_depth=` and `shape_smooth=` (step edges, seconds).

## Stereo image

`stereo=` (0–2, 1 = as it is): under 1 narrows the track toward mono (0 = mono), over 1 widens it, a mono source too: the side gains the track's own mid through a chain of all-passes, so at 2 the speakers are uncorrelated and equally loud while the mono sum stays exactly the mid. It sits after the compressor and before the pan and the sends. `mono_below=` (Hz, 0 = out) keeps everything under a frequency in the middle: the difference between the speakers falls off there by 12 dB an octave, and the mono sum stays as it was. `stereo=1.5 mono_below=150` widens a bass and leaves its lowest octaves mono.

## Compressor

`comp=` (threshold dBFS, 0 = out; 4:1, 0.1 ms, auto release, auto make-up), voiced by the bus compressor's own knobs on the strip: `comp_ratio=` `comp_attack=` `comp_release=` `comp_makeup=` `comp_mix=` `comp_sc_hpf=` (`automate drums.comp_ratio`; unscoped they turn the bus compressor). `comp_ratio` is the ratio itself, N:1 from 1 to 20 (`comp_ratio=6` is 6:1; the panel's switch has 2, 4 and 10). Before dd3d1c8 (11-05) it was the switch's position: 0 = 2:1, 1 = 4:1, 2 or more = 10:1. To convert an old song or patch, write 2 for 0, 4 for 1 and 10 for 2 or more, in `comp_ratio=` options and `automate comp_ratio` lanes alike; unconverted, an old 1 plays 1:1, a 2 plays 2:1, a 4 plays 4:1, and a 0 clamps to 1 with a warning.
```
track kick kit=909
track bass patch=deepsine gain=1.6 duck=0.7 duck_from=kick duck_hold=0.05 duck_release=0.12
track pad patch=aurora shape=x.x.xx.x. shape_depth=0.9 eq_low=-6 eq_high=3
track drums kit=909 dist=0.4 dist_mode=1 comp=-18 comp_ratio=6
```

## Cross-modulation

One track's signal drives another at audio rate. The route sits on the track it drives and names its source (any track, anywhere in the song, itself included); every depth is a lane (`automate lead.fm`):
- `fm_from=SRC fm=` linear FM: the track's oscillators run at f0·(1 + fm·m), m being SRC's signal (1 = 0 dBFS). A sine of level A at f_m puts sidebands at f0 ± k·f_m with Bessel amplitudes J_k(fm·A·f0/f_m); the frequency stops at 0 Hz (no through-zero).
- `filter_fm_from=SRC filter_fm=` the cutoff moves `filter_fm` octaves (−8..8) per unit of m.
- `ringmod_from=SRC ringmod=` the track times (1 − d + d·m): 1 is a ring modulator (the carrier is gone, f ± f_m are left), 0.5 is AM.
- `feed_from=SRC feed=` routed feedback: SRC's signal comes into this track's strip ahead of its glitch, EQ and drive, through `feed_time=` (delay, 0–2 s), `feed_tone=` (lowpass Hz, 20000 = open), a DC blocker, the gain `feed=` (0–2) and a safety limiter at `feed_limit=` (dBFS, default −6). The limiter is a saturator, as a real feedback loop's amplifier is: untouched below its knee (4.4 dB under the ceiling), a smooth shoulder above it, run 2x oversampled so a saturated loop's harmonics don't fold back and circulate, behind a gain rider that keeps it from being driven past the ceiling however high `feed=` goes. A loop (a track feeding itself, or two tracks each other) with gain over 1 settles into a steady tone just under the ceiling and never passes it; tune a loop to a note's period and only that note's harmonics ring (the loop runs a sample or two longer than its `feed_time`: the route reads a sample late and the tone filter lags).

Sound: an FM'd synth card runs its oscillators 4x oversampled and the ring modulator multiplies at 2x, so neither folds its sidebands back off Nyquist (a sawtooth swept 0–2x by FM: the folded lines about 65 dB under the true ones, against about 40 at the base rate; a ring modulator's sum tones above 29 kHz filtered instead of folding); every depth, the feed's tone and its ceiling glide over 20 ms, and `feed_time` glides like tape. FM and filter FM need a synth, vox (its carrier) or sampler track; ring and feed work on every track. The source is SRC's strip after its inserts and before its fader, so `gain=0` silences a modulator you only want to hear through the track it drives, and a track with no notes can take a feed as an effects bus. Routes read their sources one sample late, so any graph runs in one pass whatever the track order, and stems keep every route.
```
track mod patch=deepsine gain=0                  # heard only through lead
track lead fm_from=mod fm=3 ringmod_from=mod ringmod=0.2
track loop feed_from=loop feed=1.2 feed_time=0.0023 feed_tone=3000 dist=0.3
```
Demo: `songs/cross-mod.song` (a wire ringing on its own feedback, a bass filter driven by the kick, an FM bell, a ring-modulated pad, two leads feeding each other).

## Buses

`bus NAME tracks=a,b,c` mixes those tracks' strips, after their faders and pans, into one strip of its own. The bus takes every strip option and lane a track takes: `gain=` `pan=` the sends, `duck=` and `duck_from=`, `shape=` (so `shape=xx.x.xx.x.xx....` is a sixteenth-step gate on the group), the EQ, the drive, `comp=`, and the glitch lanes (`automate music.stutter`). The members' own sends still reach the rooms around the bus, as on a console's group, so a gated bus leaves its reverb tails ungated. A track sits on one bus at most; a bus takes tracks, not other buses, and plays no notes. Its stem (`--render-stems`) is the group through it, and a member's stem goes through its bus.

`bus mix` is the whole mix, after the tape and the bus glitch: it takes `gain=`, the duck (`duck=` `duck_from=` `duck_at=` and its times), the EQ and the shape, so `bus mix shape=xx.x.xx.x.xx.... shape_depth=0` with an `automate mix.shape_depth` lane gates the finished two-track, rooms and all, for one bar. `automate mix.stutter` is the same insert as unscoped `automate stutter`. `bus mix eq_low=-2 eq_high=1.5` is the tone control for the whole song: a track's EQ, after every effect and just ahead of the limiter, and `automate mix.eq_low` rides it.

```
bus music tracks=pad,bass,lead duck=0.7 duck_from=kick.BD duck_release=0.07
bus mix shape=xx.x.xx.x.xx.x.x. shape_depth=0
automate mix.shape_depth           # gate the whole mix for bar 8
0 >28 1 >32 0
automate music.stutter             # roll the group into the drop
0 >31 16 >32 0
automate music.stutter_halve
0.25
```

## Master

`automate limit` sets a look-ahead brickwall limiter's threshold (dBFS, 0 = out — the mix comes up by −threshold and is held under `limit_ceiling`, default −1 dBFS, released over `limit_release` seconds); `automate clip` drives a soft-knee clipper into the same ceiling first (dB, 0 = out). Engaged, this stage replaces the engine's tanh soft limit, so the ceiling is the bounce's true peak, and a song that limits or clips anywhere runs it from the downbeat. The threshold is absolute, so how much it takes off depends on how hot the raw mix runs (a normalized bounce prints it: `Normalized: peak 0.447`, about −7 dBFS): the loudest peak loses about raw peak − threshold − ceiling dB. On a dense 128 bpm loop with a −7 dBFS raw peak and 15.6 dB crest: `limit -12` gives 11.9 dB crest, `limit -16` 9.6, `limit -20` 8.3, and `clip 8` with `limit -12` 8.2 (−7.8 LUFS).

# None of Them Knows

Five films about many small things following one small rule, making a shape none of them knows. About fifteen minutes.

| | film | picture | sound | the rule |
|---|---|---|---|---|
| I | [grain](grain) | 655,360 grains of sand on a black steel plate | the plate, struck and bowed | a grain is thrown where the plate moves, and stays where it does not |
| II | [thread](thread) | a loom; the weave draft is the drum machine's pattern | the loom, a bass, plucked strings | a thread is up while its voice sounds |
| III | [water](water) | rain on a lit pool; 1,044 notes, 1,044 drops | solo piano | a wave goes where the last one was |
| IV | [ice](ice) | one snow crystal, grown | one line, six voices | the air is the same for everyone |
| V | [bird](bird) | 98,304 starlings at dusk | string orchestra | watch about seven others |

A motif of four notes, scale degrees 1 2 5 4, runs through all five. It asks for a fifth note, the major third above home.
In the first four films it is never answered. (In III a gold disc lies in the mosaic where that drop would fall.) At the
climax of V the whole orchestra answers wrongly. The right note comes once, after everyone has gone.

Image and music are the same system solved twice, once for the ear and once for the eye: nothing in the pictures listens to
the sound, both read the same score. Each folder's NOTES.md says how, and where licence was taken.

## How it is made

The music is patina: the song files here, played by its physical plate, piano, strings, modal and additive instruments. No
samples. The pictures are about fourteen thousand lines of x86-64 assembly (NASM, AVX-512): no graphics library, no shader
language, no libc. [lib/rt.inc](lib/rt.inc) is the whole platform: threads from raw `clone` and futexes; sine, exponential,
logarithm, arctangent, hashing and noise sixteen lanes at a time; a lens that scatters light; a film stock. Each film is one
program on top of it that writes raw frames to a pipe. ffmpeg only packs them. Python prepares what a score or a loom card
would: note times, camera positions, tables.

    RUSTFLAGS="-C target-cpu=native" cargo build --locked --profile fast --no-default-features --example bounce

    python3 films/grain/modes.py && python3 films/grain/score.py && python3 films/grain/compose.py   # I only: the plate itself
    target/fast/examples/bounce films/grain/grain.song films/grain/build/grain.wav
    python3 films/make.py still grain 3010                 # one frame
    python3 films/make.py film grain --wav films/grain/build/grain.wav

It needs a CPU with AVX-512 F, BW, DQ and VL, nasm, ffmpeg, numpy, scipy and pillow, and Cardo Italic for the titles
(`films/tools/title.ttf`, or installed). On two cores a 1080p frame takes roughly 0.1 to 0.4 s. `tools/ear.py` is what the
music was judged with: a spectrogram, loudness, pitch classes, stereo width and a click detector, for someone who cannot hear.

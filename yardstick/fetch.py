"""Fetch the University of Iowa's notes ("freely available ... may be downloaded and used for any
projects, without restrictions", theremin.music.uiowa.edu/MIS.html) and measure them. Runs on CI;
no audio is kept."""
import os, subprocess, urllib.parse, sys
import yard

ROOT = "https://theremin.music.uiowa.edu/sound files/"
P14 = "MIS Pitches - 2014/"
JOBS = []
for d in ("pp", "mf", "ff"):
    JOBS += [("struck", f"MIS/Piano_Other/piano/Piano.{d}.{k}.aiff", f"piano.{d}", k) for k in "Bb0 C2 C3 F3 C4 F4 C5 F5 C6 C7 C8".split()]
for m, ks in (("yarn", "C2 C3 C4 C5 C6"), ("cord", "C3 C4 C5 C6"), ("rubber", "C3 C4 C5 C6"), ("deadstroke", "C4")):
    JOBS += [("bar", f"{P14}Percussion/Marimba/Marimba.{m}.ff.{k}.stereo.aif", f"marimba.{m}.ff", k) for k in ks.split()]
for s in ("sustain", "dampen", "bow"):
    JOBS += [("bar", f"{P14}Percussion/Vibraphone/Vibraphone.{s}.ff.{k}.stereo.aif", f"vibraphone.{s}.ff", k) for k in "F3 C4 C5 C6".split()]
JOBS += [("bar", f"{P14}Percussion/Bells/bells.{m}.ff.{k}.stereo.aif", f"bells.{m}.ff", k) for m in ("plastic", "brass") for k in "C5 G5 C6 C7".split()]
JOBS += [("bar", f"{P14}Percussion/Xylophone/Xylophone.{m}.ff.{k}.stereo.aif", f"xylophone.{m}.ff", k) for m in ("hardrubber", "rosewood") for k in "F4 C5 C6 C7".split()]
W = P14 + "Woodwinds/"
for d in ("ff",):
    JOBS += [("blown", f"{W}Bb Clarinet/BbClarinet.{d}.{k}.stereo.aif", f"clarinet.{d}", k) for k in "D3 A3 E4 C5 A5".split()]
    JOBS += [("blown", f"{W}Flute/Flute.nonvib.{d}.{k}.stereo.aif", f"flute.{d}", k) for k in "C4 G4 D5 A5".split()]
    JOBS += [("blown", f"{W}Eb Alto Saxophone/AltoSax.vib.{d}.{k}.stereo.aif", f"altosax.{d}", k) for k in "Eb3 A3 E4 C5".split()]
    JOBS += [("blown", f"{P14}Brass/BbTrumpet/Trumpet.vib.{d}.{k}.stereo.aif", f"trumpet.{d}", k) for k in "G3 C4 G4 C5".split()]


def get(rel, tmp):
    raw, wav = f"{tmp}/x.aif", f"{tmp}/x.wav"
    subprocess.run(["curl", "-sSfL", "--retry", "3", "-A", "patina-ci/1.0", "-o", raw, ROOT.replace(" ", "%20") + urllib.parse.quote(rel)], check=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", raw, "-c:a", "pcm_s24le", wav], check=True)
    return wav


for kind, rel, name, note in JOBS:
    try:
        yard.measure(kind, get(rel, sys.argv[1]), name, note)
    except Exception as e:
        print(f"{kind} {name} {note}: {type(e).__name__} {e}")
    sys.stdout.flush()

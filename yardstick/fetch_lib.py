"""Fetch one note from the University of Iowa ("freely available ... may be downloaded and used for any
projects, without restrictions", theremin.music.uiowa.edu/MIS.html) and measure it. No audio is kept."""
import subprocess, sys, urllib.parse
import yard

ROOT = "https://theremin.music.uiowa.edu/sound files/"


def get(rel, tmp):
    raw, wav = f"{tmp}/x.aif", f"{tmp}/x.wav"
    subprocess.run(["curl", "-sSfL", "--retry", "3", "-A", "patina-ci/1.0", "-o", raw, ROOT.replace(" ", "%20") + urllib.parse.quote(rel)], check=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", raw, "-c:a", "pcm_s24le", wav], check=True)
    return wav


def job(kind, rel, name, note, tmp):
    try:
        yard.measure(kind, get(rel, tmp), name, note)
    except Exception as e:
        print(f"{kind} {name} {note}: {type(e).__name__} {e}")
    sys.stdout.flush()

"""The lab run: job list in, renders of both sides, one table, WAVs to play.

    run.py jobs.txt WORK OUT      WORK has base/ head/ (sources) and bin/

Job lines (`#` comments; `base none` or `base <branch|commit>` changes the before):
    song songs/x.song [--range A..B] [--solo a,b] [--mute a] [--only CH,OH]
    kit [BD SD CH ...] [bd_tune=0.4 ...] [room]     every voice alone, then 12 equal hits
    exam cello [players=8 ...] [notes=C2,G2] [room]  single notes, hard and soft, then 8 equal ones
    patch ember [notes=C2,C4]                        the same exam on patches/ember.patch
    beat [bd_tune=0.4 ...] [room]                    four bars of kit: accents, ghosts, an open hat choked
    say HH-AH-L-OW W-ER-L-D
    tune twinkle pitch=+3                            a sung take: twinkle, citation, imissyou, or a URL
    floor                                            four bars of four on the floor, nothing else
    peek songs/x.song [--range ...]                  a song's numbers without its WAVs, for sweeps
    time songs/x.song [--range ...]                  render speed, both orders, CPU seconds
    cost BD SD                                       microseconds one hit costs
A song that is newer than the branch: song origin/main:songs/x.song
"""
import glob
import io
import json
import os
import re
import shlex
import subprocess
import sys
import threading
import zlib
from concurrent.futures import ThreadPoolExecutor

import numpy as np
from scipy.io import wavfile

import ears

JOBS, WORK, OUT = sys.argv[1:4]
SIDES = [s for s in ("base", "head") if os.path.exists(f"{WORK}/bin/{s}/patina-lab")]
NAME = {"base": "before", "head": "after"}
TAKES = {
    # Wikimedia Commons (CC0; free licence) and snowflake, "I Miss You", ccMixter, CC BY 3.0
    "citation": "https://commons.wikimedia.org/wiki/Special:FilePath/Citation_sound_effect_-_the_English_word_citation_sung_by_a_soprano_singer.wav",
    "twinkle": "https://commons.wikimedia.org/wiki/Special:FilePath/Twinkle_Twinkle_Little_Star_-_sung_with_full_lyrics.ogg",
    "imissyou": "https://ccmixter.org/content/snowflake/snowflake_-_I_Miss_You_1.flac",
}
try:
    TARGETS = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "targets.json")))
except (OSError, ValueError):
    TARGETS = {"kit": {}, "bowed": {}}                         # the lab works without them
RANGE = {"violin": "G3 D4 A4 E5 B5", "viola": "C3 G3 D4 A4", "cello": "C2 G2 D3 A3 E4", "contrabass": "E1 A1 D2 G2",
         "guitar": "E2 A2 D3 G3 B3 E4", "piano": "C2 C3 C4 C5 C6 C7"}
BOWED = ("violin", "viola", "cello", "contrabass", "string=bow")
LONG = ("CR", "RD", "CRASH", "RIDE", "SPLASH", "CHINA", "GONG", "OH")


def hz(name):
    n = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}[name[0]]
    rest = name[1:]
    n += rest.count("#") - rest[:-1].count("b")
    return 440 * 2 ** ((n + 12 * (int(rest.strip("#b")) + 1) - 69) / 12)


# ---- exams: songs whose every note is known ------------------------------

def head_of(room):
    return "bpm 60\ngate 1\ntail 2\n" + ("" if room else "automate reverb_wet\n0\n")


def kit_song(words):
    voices = [w for w in words if "=" not in w and w != "room"] or "BD SD RS CP CH OH".split()
    knobs = [w.split("=", 1) for w in words if "=" in w]
    strip = [k for k in knobs if not re.match(r"(bd|sd|rs|cp|hh|ch|oh|dr|tm|cy|rd|cr)_", k[0])]
    lanes = "".join(f"automate kit.{k}\n{v}\n" for k, v in knobs if [k, v] not in strip)
    t, line, marks = 1.0, "R:1 ", []
    for v in voices:
        ring = 8.0 if v in LONG else 3.0
        for vel in (1.0, 0.6, 0.3):
            line += f"{v}:0.25@{vel} R:{ring - 0.25} "
            marks.append(("hit", f"{v} {vel}", t, t + ring))
            t += ring
        times = [t + i * 0.5 for i in range(12)]
        line += f"({v}:0.25@0.8 R:0.25)x12 "
        t += 6
        line += f"({v}:0.125@0.7 {v}:0.125@0.5)x8 R:2 \n"     # for people: a sixteenth roll at 120
        t += 4
        marks.append(("same", v, times, None))
    return head_of("room" in words) + f"track kit kit=909 {' '.join('='.join(k) for k in strip)}\n{line}\n{lanes}", marks


STAND_IN = {"CR": "OH", "RD": "CH", "HT": "SD", "MT": "SD", "LT": "SD"}   # what a song had to use before the voice came


def beat_song(words):
    """Eighth hats with accents, backbeat, ghost notes, and closed hats that choke open ones.
    With new voices named (`beat CR RD HT MT LT`) a crash opens and closes it, the ride takes
    bars 3 and 4, and the toms fill the last half bar."""
    lanes = "".join("automate kit.{}\n{}\n".format(*w.split("=", 1)) for w in words if "=" in w)
    new = [w for w in words if "=" not in w and w != "room"]
    toms = [v for v in new if v in ("HT", "MT", "LT")]
    hats = "CH@1 CH@0.5 CH@0.8 CH@0.5 CH@1 CH@0.5 CH@0.8 OH@0.9 "
    ride = "RD@1 RD@0.5 RD@0.8 RD@0.5 RD@1 RD@0.5 RD@0.8 RD@0.6 " if "RD" in new else hats
    half, rest = "BD:1@1 SD:0.75@1 SD:0.25@0.25 ", "BD:0.5@0.8 BD:0.5@0.9 SD:0.75@1 SD:0.25@0.3 "
    fill = " ".join(f"{toms[i * len(toms) // 8]}:0.25@{0.95 if i % 2 == 0 else 0.7}" for i in range(8)) if toms else rest
    drums = (half + rest) * 3 + half + fill + (" BD:4@1" if new else "")
    top = hats * 2 + ride + (" ".join(ride.split()[:4]) + " R:2 " if toms else ride)
    text = ("bpm 112\ntail 2\n" + ("" if "room" in words else "automate reverb_wet\n0\n") +
            f"track kit kit=909\n{drums}\ntrack hats kit=kit len=0.5\n{top}\n")
    if "CR" in new:
        text += "track crash kit=kit\nCR:4@0.9 R:12 CR:4@1\n"
    return text + lanes


def floor_song(words):
    """Four bars of four on the floor, nothing else."""
    return "bpm 126\ntail 1\nautomate reverb_wet\n0\ntrack kick kit=909\n(BD:1)x16\n"


def exam_song(words):
    notes = next((w[6:].split(",") for w in words if w.startswith("notes=")), None)
    line = [w for w in words if not w.startswith("notes=") and w != "room"]
    kind = line[0].split("=")[0]
    notes = notes or RANGE.get(kind, "C2 C4 C6" if kind == "patch" else "C3 C4 C5").split()
    bowed = any(w in BOWED or w.split("=")[0] in BOWED for w in line)
    held, gap, still = (3.0, 1.0, "v0") if bowed else (4.0, 1.0, "")
    # a soloist's open strings ring on for seconds: stop them all, or the last note is measured in the next
    solo = any(w.split("=")[0] in BOWED[:4] for w in line) and not any(w.startswith("players=") for w in line)
    hush = f"X:{gap / 2} R:{gap / 2}" if solo else f"R:{gap}"
    text, marks, t = "R:1 ", [], 1.0
    for vel in (0.9, 0.3):
        for n in notes:
            text += f"{n}:{held}@{vel}{still} {hush} "
            marks.append(("note", f"{n} {vel}", t, (held, hz(n), not bowed)))
            t += held + gap
    if bowed:                                                  # and as people play it, with vibrato
        n = notes[len(notes) // 2]
        text += f"{n}:{held}@0.6v0.2 {hush} "
        marks.append(("note", f"{n} vib", t, (held, hz(n), False)))
        t += held + gap
    n = notes[len(notes) // 2]
    text += f"({n}:0.4@0.7 R:0.4)x8 "
    marks.append(("same", n, [t + 0.8 * i for i in range(8)], None))
    return head_of("room" in words) + f"track it {' '.join(line)}\n{text}\n", marks


def say_song(words):                                           # main.rs, say_song
    s = "bpm 60\ngate 0.97\n" + "".join(f"automate {k}\n{v}\n" for k, v in (
        ("vox_dry", 0.9), ("vox_level", 0.3), ("vox_vibrato", 0.12), ("vox_intonation", 0.85), ("reverb_wet", 0.2)))
    s += "track say vox vel=0.85\n"
    for i, w in enumerate(words):
        end = w[-1] in ".?"
        s += f"A2:{0.25 + 0.15 * (w.count('-') + 1):.2f}={w}{'.' if i + 1 == len(words) and not end else ''} R:{0.45 if end else 0.15} "
    return s + "\n"


# ---- running patina -------------------------------------------------------

def patina(side, args, tool="bounce", threads=2):
    extra = ["--threads", str(threads)] if tool == "bounce" and "--threads" not in args else []
    r = subprocess.run([f"{WORK}/bin/{side}/patina-lab", *args, *extra], cwd=f"{WORK}/{side}",
                       env={**os.environ, "LAB": tool}, capture_output=True, text=True, timeout=1500)
    return r.returncode, r.stdout, r.stderr


def gain(words):
    """The engine's own level, unless the job asks for a finished master."""
    return [] if "--lufs" in words else ["--no-normalize"]


LEVEL = {"BD": "bd_level", "SD": "sd_level", "RS": "rs_level", "CP": "cp_level", "CH": "hh_level", "OH": "hh_level", "PH": "hh_level"}


def only(text, voices):
    """The song with every other voice of its kits turned to nothing, and the kits' tracks. --solo works by
    board: tracks that share one (kit=kick) are always heard together. The notes stay, so a duck still hears its kick."""
    unknown = [v for v in voices if v not in LEVEL]
    boards = re.findall(r"(?m)^[ \t]*track[ \t]+(\S+)[^#\n]*\bkit=909\b", text)
    if unknown or not boards:
        raise ValueError(f"--only knows {' '.join(LEVEL)}, not {' '.join(unknown)}" if unknown else "--only needs a kit=909 track")
    off = sorted(set(LEVEL.values()) - {LEVEL[v] for v in voices})
    kept, inside = [], False
    for line in text.split("\n"):                              # a lane runs on until a line that starts with a word
        if re.match(r"\s*[a-z]", line):
            inside = bool(re.match(rf"\s*automate\s+(\S+\.)?({'|'.join(off)})\b", line))
        if not inside:
            kept.append(line)
    return "\n".join(kept) + "\n" + "".join(f"automate {b}.{k}\n0\n" for b in boards for k in off), boards


FETCHING = threading.Lock()


def take(name):
    """A sung take, fetched once. Two jobs may ask at the same moment: the second waits, and
    the file gets its name only when it is whole (melo-dean heard one with a piece missing)."""
    path = os.path.abspath(f"{WORK}/takes/{re.sub(r'[^A-Za-z0-9]+', '-', name)[-40:]}-{zlib.crc32(name.encode()):08x}.wav")
    with FETCHING:
        if not os.path.exists(path):
            os.makedirs(os.path.dirname(path), exist_ok=True)
            subprocess.run(["curl", "-sSfL", "--retry", "3", "-A", "audio-study/1.0", "-e", "https://ccmixter.org/",
                            "-o", path + ".in", TAKES.get(name, name)], check=True)
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", path + ".in", "-c:a", "pcm_s16le", path + ".part.wav"], check=True)
            os.replace(path + ".part.wav", path)
    return path


def render(job, side):
    """Fills job[side] with the wav path or an error, and what patina printed."""
    d = f"{OUT}/{job['slug']}"
    os.makedirs(d, exist_ok=True)
    wav = os.path.abspath(f"{d}/{NAME[side]}.wav")
    kind, words = job["kind"], job["words"]
    if kind == "tune":
        code, out, err = patina(side, [take(words[0]), *words[1:], "--out", wav], "tune")
        open(f"{d}/{NAME[side]}.txt", "w").write(out + err)
    else:
        song = f"lab-{job['slug']}.song" if "text" in job else words[0]
        if "text" in job:
            for place in (f"{WORK}/{side}/{song}", f"{d}/exam.song"):
                open(place, "w").write(job["text"])
        elif not os.path.exists(f"{WORK}/{side}/{song}") and os.path.exists(f"{WORK}/head/{song}"):
            os.makedirs(os.path.dirname(f"{WORK}/{side}/{song}") or ".", exist_ok=True)
            open(f"{WORK}/{side}/{song}", "w").write(open(f"{WORK}/head/{song}").read())   # a new song on the old engine
        away = [f for f in re.findall(r"=(\S+\.wav)", open(f"{WORK}/{side}/{song}").read()) if not os.path.exists(f"{WORK}/{side}/{f}")]
        if away:
            job[side] = {"error": "needs a recording that is not in the repo: " + ", ".join(sorted(set(away))[:3])}
            return
        if "--only" in words:
            i = words.index("--only")
            try:
                text, boards = only(open(f"{WORK}/{side}/{song}").read(), words[i + 1].split(","))
            except (ValueError, IndexError) as e:
                job[side] = {"error": str(e) or "--only needs voices"}
                return
            song = song[:-5] + f".only-{job['slug'][:2]}.song"
            open(f"{WORK}/{side}/{song}", "w").write(text)
            words = words[:i] + words[i + 2:] + ([] if "--solo" in words else ["--solo", ",".join(boards)])
        code, out, err = patina(side, [song, wav, *gain(words), *words[1:]])
        if code != 0 and side == "base" and kind == "beat":        # the old engine has no such voice yet
            text = re.sub(r"\b(CR|RD|HT|MT|LT)(?=[:@])", lambda v: STAND_IN[v[1]], had := open(f"{WORK}/{side}/{song}").read())
            if text != had:
                open(f"{WORK}/{side}/{song}", "w").write(text)
                code, out, err = patina(side, [song, wav, *gain(words), *words[1:]])
                err += "\nwarning: these voices are new, OH, CH and SD stand in for them before"
    speed = re.search(r"\(([\d.]+)x realtime", out)
    warn = [l for l in err.splitlines() if l.startswith("warning")]
    if code != 0 or not os.path.exists(wav):
        last = [l for l in err.splitlines() if l.strip()][-3:]
        job[side] = {"error": ("CRASH " if code < 0 or code == 101 else "") + " / ".join(last)[:300]}
    else:
        job[side] = {"wav": wav, "speed": float(speed[1]) if speed else 0.0, "warn": warn,
                     "said": [l for l in out.splitlines() if l.startswith("Mastered")]}


def timing(job):
    args = [job["words"][0], f"{WORK}/time.wav", *gain(job["words"]), *job["words"][1:]]
    got = {s: [] for s in SIDES}
    for side in SIDES + SIDES[::-1] + SIDES:
        _, out, err = patina(side, args, threads=os.cpu_count())
        m = re.search(r"in ([\d.]+)s \(([\d.]+)x realtime(?:, ([\d.]+)s of CPU)?", out)
        got[side].append((float(m[1]), float(m[3] or 0)) if m else None)
    for s in SIDES:
        runs = [r for r in got[s] if r]
        print(f"  {NAME[s]:<7}" + ("  ".join(f"{w:.2f}s wall {c:.2f}s cpu" for w, c in runs) +
              f"   best {min(r[0] for r in runs):.2f}s / {min(r[1] for r in runs):.2f}s" if runs else "failed"))
    return any(got["head"])


def costs(job):
    well = True
    for side in SIDES + SIDES[::-1]:
        code, out, err = patina(side, job["words"], "cost")
        well &= code == 0 and " us" in out
        print(f"  {NAME[side]:<7}{out.strip() or err[-300:]}")
    return well


# ---- the table ------------------------------------------------------------

def num(v, d=1):
    return "." if v is None or (isinstance(v, float) and not np.isfinite(v)) else f"{v:.{d}f}" if d else f"{v:.0f}"


def nums(vs, d=1):
    return " ".join(num(v, d) for v in vs)


def rows(what, side, m, label=""):
    s = NAME[side][0]                                          # b(efore) or a(fter)
    if what == "whole":
        flags = "".join(f"  {w}" for w, on in (
            (f"NOT-FINITE {m['bad']}", m["bad"]), ("SILENT", m.get("silent")), (f"OVER-0dBFS {m.get('over')}", m.get("over")),
            (f"FLAT-TOPS {m.get('flat')}", m.get("flat", 0) > 3), (f"DC {m.get('dc', 0):.3f}", m.get("dc", 0) > 0.005),
            (f"HOLE {m.get('hole', (0, 0))[1]:.1f}s at {m.get('hole', (0, 0))[0]:.1f}s", m.get("hole", (0, 0))[1] > 4)) if on)
        if m.get("silent"):
            return f"  {s} {flags}"
        return (f"  {s} {num(m['lufs'])} LUFS  peak {num(m['peak'])} true {num(m['true'])}  crest {num(m['crest'])}  "
                f"width {num(m['width'])}  bands {nums(m['bands'], 0)}  {num(m['secs'], 0)}s{flags}")
    if what == "hit":
        lines = " ".join(f"{f:.0f}({d:.0f})" for f, d in m["modes"][:5])
        return (f"{s} {num(m['lufs']):>6} {num(m['peak']):>6} {num(m['attack']):>5} {num(m['punch']):>5}  {nums(m['bright'], 0):<21} "
                f"{num(m['t20'], 0):>4} {num(m['t40'], 0):>5}  {nums(m['decay'], 2):<44} {nums(m['pitch'], 0):<24} {lines}")
    if what == "note":
        return (f"{s} {num(m['lufs']):>6} {num(m['cents']):>5} {m['B'] * 1e4 if np.isfinite(m['B']) else 0:>6.2f} {num(m['attack'], 0):>4}  "
                f"{nums(m['bright'], 0):<20} {num(m['rest']):>6} {num(m['rough'], 0):>4} {num(m['decay']):>5}  {nums(m['ring']):<40} "
                f"{num(m['vibrato'][0])}Hz {num(m['vibrato'][1], 0)}c  {nums([d for _, d in m['partials'][:10]], 0)}")
    return f"{s} level {num(m['level_sd'], 2)} dB  brightness {num(m['bright_sd'], 2)} %  new in each hit, below 300 / to 3k / above: {nums(m['new'], 0)} dB" + \
        (f"  noise 8k over 1k {num(m['hiss'][0])} dB +-{num(m['hiss'][1])}" if label in HISSY and np.isfinite(m["hiss"][0]) else "")


def outside(job, side):
    """What of the hard hits and hard notes is outside the ranges in targets.json (board/TARGETS.md)."""
    out = []
    for (what, label, _), m in job[side]["m"].items():
        if not m:
            continue
        name, *rest = label.split() or [""]
        t = TARGETS["kit"].get(name)
        have = {}
        if t and what == "hit" and rest == ["1.0"]:
            have = {"attack ms": m["attack"], "t20 ms": m["t20"], "t40 ms": m["t40"],
                    **{f"brightness at {w} ms": v for w, v in zip((0, 10, 50, 200), m["bright"])},
                    "noise strongest Hz": m["hiss"][0], "noise 8k over 1k dB": m["hiss"][1],
                    **{f"T60 at {o} Hz": v for o, v in zip(ears.OCTAVES, m["decay"])}}
        elif t and what == "same":
            have = {"new per hit, 300 to 3k": m["new"][1]}
        elif what == "note" and rest == ["0.9"]:
            notes = TARGETS["bowed"].get(job["line"].split()[1].split("=")[0]) or {}
            midi = 69 + 12 * np.log2(hz(name) / 440)
            near = min(notes, key=lambda k: abs(int(k) - midi), default=None)
            if near and abs(int(near) - midi) <= 3:
                bright, noise = notes[near]
                t = {"brightness at 500 ms": [0.75 * bright, 1.33 * bright], "not a partial dB": [-200, max(noise, -30) + 6]}
                have = {"brightness at 500 ms": m["bright"][2], "not a partial dB": m["rest"]}
        for k, v in have.items():
            if k in t and np.isfinite(v) and not t[k][0] <= v <= t[k][1]:
                far = 10 ** (max(t[k][0] - v, v - t[k][1]) / 20) if k.endswith("dB") else max(t[k][0] / v, v / t[k][1]) if v > 0 and t[k][0] > 0 else 1.0
                n = 2 if "T60" in k else 1 if "8k over" in k else 0
                span = f"{num(t[k][0], n)} to {num(t[k][1], n)}" if t[k][0] > -200 else f"under {num(t[k][1], 0)}"
                out.append((far, f"{name} {k} {num(v, n)} ({span})"))
    return [s for _, s in sorted(out, reverse=True)]


def shape(name, m):
    """Which recorded drum a hard hit is closest to, octave by octave, and how it differs from a 909's.
    Ranges cannot see this: a spectrum can be inside every range and still be nobody's drum."""
    def off(r):
        d = (np.array(m["bands"]) - np.array(r["bands"], float))[1:8]       # 125 Hz to 8 kHz
        d = d - np.nanmean(d)
        return float(np.sqrt(np.nanmean(d ** 2))), d
    models = TARGETS.get("shape", {}).get(name)
    if not models:
        return None
    near = min(models, key=lambda k: off(models[k])[0])
    text = f"{name} is closest to {near} ({off(models[near])[0]:.0f} dB off per octave)"
    if "909" in models:
        r, (far, d) = models["909"], off(models["909"])
        worst = sorted(np.argsort(-np.abs(d))[:3])
        text += (f"; a 909 is {far:.0f} dB off: " if near != "909" else ": ") + ", ".join(f"{label(ears.OCTAVES[i + 1])} {d[i]:+.0f}" for i in worst)
        if name in HISSY:
            text += f"; noise strongest at {label(m['hiss'][0])} (909 {label(r['hiss'][0])}), 8k over 1k {m['hiss'][1]:+.0f} dB (909 {r['hiss'][1]:+.0f})"
    return text


def label(f):
    return "." if not np.isfinite(f) else f"{f / 1000:.3g}k" if f >= 1000 else f"{f:.0f}"


HISSY = ("SD", "CP", "CH", "OH", "PH", "RD", "CR")
HEADS = {
    "hit": f"  {'':<9}   {'LUFS':>6} {'peak':>6} {'atk':>5} {'punch':>5}  {'Hz at 0/10/50/200 ms':<21} {'t20':>4} {'t40':>5}  "
           f"{'T60 s at 63 125 250 500 1k 2k 4k 8k 16k':<44} {'pitch 4 10 20 40 80 160ms':<24} modes Hz(dB)",
    "note": f"  {'':<9}   {'LUFS':>6} {'cents':>5} {'B e-4':>6} {'atk':>4}  {'Hz at 0/.1/.5/1.5 s':<20} {'rest':>6} {'rough':>4} {'T60':>5}  "
            f"{'T60 of partials 1-10':<40} vibrato  partials 1-10 dB",
    "same": "  equal hits, one after another (-100 = a copy, 0 = nothing shared):", "whole": f"  whole file; bands dB: {' '.join(b[0] for b in ears.BANDS)}",
}


def measure(job, side):
    r = job[side]
    if "error" in r:
        return
    x = ears.load(r["wav"])
    r["m"] = {("whole", "", 0): ears.whole(x)}
    for what, label, t, more in job.get("marks", []):
        r["m"][(what, label, 1)] = (ears.hit(x, t, more) if what == "hit" else ears.repeats(x, t) if what == "same"
                                    else ears.note(x, t, *more))
    r["x"] = x


def listen(job):
    """Rewrite the renders as 16-bit, both at the same loudness, peaks under -1 dBFS. A master (--lufs) stays as it came."""
    if "--lufs" in job["words"]:
        return
    done = [job[s] for s in SIDES if "wav" in job[s]]
    loud = [r["m"][("whole", "", 0)] for r in done]
    if not loud or any(m.get("silent") for m in loud):
        return
    aim = min([-16.0] + [m["lufs"] - m["true"] - 1.0 for m in loud])
    rng = np.random.default_rng(0)
    for r, m in zip(done, loud):
        y = np.nan_to_num(r.pop("x")) * 10 ** ((aim - m["lufs"]) / 20) * 32767
        wavfile.write(r["wav"], ears.SR, np.clip(np.round(y + rng.random(y.shape) - rng.random(y.shape)), -32768, 32767).astype(np.int16))


def show(job):
    print(f"\n== {job['line']}   [{job['slug']}]")
    for s in SIDES:
        if "error" in job[s]:
            print(f"  {NAME[s]}: {job[s]['error']}")
        for w in job[s].get("warn", [])[:4]:
            print(f"  {NAME[s]}: {w[:200]}")
        for l in job[s].get("said", []):
            print(f"  {NAME[s]}, by its own account: {l}")
    good = [s for s in SIDES if "m" in job[s]]
    if not good:
        return
    if len(good) == 2:
        d = ears.null(job["base"]["x"], job["head"]["x"])
        if d is None:
            print("  before and after are bit-identical")
            good = ["head"]
        elif d < -110:
            print(f"  before and after are the same to {d:.0f} dB")
            good = ["head"]
        else:
            print(f"  largest difference {d:.0f} dB under the peak")
    print("  render speed " + ", ".join(f"{NAME[s]} {job[s]['speed']:.1f}x" for s in good))
    last = None
    for key in sorted(job[good[-1]]["m"], key=lambda k: ("whole", "hit", "note", "same").index(k[0])):
        what, label, _ = key
        if what != last:
            print(HEADS[what])
            last = what
        for s in good:
            m = job[s]["m"].get(key)
            print((f"  {label if s == good[0] else '':<9} " if what != "whole" else "") + (rows(what, s, m, label) if m else f"{NAME[s][0]} (nothing there)"))


    try:
        against(job, good)
    except Exception as e:                                     # an extra never costs anyone their run
        print(f"  (no comparison with the targets: {type(e).__name__} {e})"[:200])


def against(job, good):
    for s in good:
        for (what, voice, _), m in job[s]["m"].items():
            if what == "hit" and m and voice.endswith(" 1.0") and shape(voice.split()[0], m):
                print(f"  shape {NAME[s]:<7}" + shape(voice.split()[0], m))
    for s in good:
        far = outside(job, s)
        if far:
            print(f"  outside the targets {NAME[s]}, furthest first ({len(far)}): " + "; ".join(far[:14]))


class Later(io.StringIO):
    """The log sees the table as it grows; the table itself is written last, so it can start with the count."""
    def write(self, text):
        sys.stderr.write(text)
        return super().write(text)


def main():
    jobs = []
    for line in open(JOBS):
        line = re.sub(r"(^|\s)#.*", "", line).strip()           # (F#3 is a note, not a comment)
        if not line or line.split()[0] == "base":
            continue
        kind, *words = shlex.split(line)
        peek, name = kind == "peek", kind
        kind = "song" if peek else kind
        if kind == "song" and glob.has_magic(words[0]):
            found = sorted(glob.glob(words[0], root_dir=f"{WORK}/head")) or [words[0]]   # nothing found: let it fail aloud
            i, n = map(int, os.environ.get("SHARD", "0/1").split("/"))
            jobs += [{"line": f"{name} {f}", "kind": kind, "words": [f, *words[1:]], "peek": peek} for f in found[i::n]]
        else:
            jobs.append({"line": line, "kind": kind, "words": words, "peek": peek})
    for j in jobs:
        if j["kind"] == "song" and ":" in j["words"][0]:       # laid beside both sides; if git has no such file, patina says so
            got = subprocess.run(["git", "show", j["words"][0]], cwd=f"{WORK}/head", capture_output=True)
            j["words"] = ["lab-" + re.sub(r"[/:]+", "-", j["words"][0]), *j["words"][1:]]
            for s in SIDES if got.returncode == 0 else []:
                with open(f"{WORK}/{s}/{j['words'][0]}", "wb") as f:
                    f.write(got.stdout)
    for i, j in enumerate(jobs):
        if j["kind"] == "patch":
            j["words"] = [f"patch={j['words'][0]}", *j["words"][1:]]
        if j["kind"] in ("kit", "exam", "patch"):
            j["text"], j["marks"] = (kit_song if j["kind"] == "kit" else exam_song)(j["words"])
            j["words"] = [""]
        elif j["kind"] in ("say", "beat", "floor"):
            cut = next((n for n, w in enumerate(j["words"]) if w.startswith("--")), len(j["words"]))
            j["text"], j["words"] = {"say": say_song, "beat": beat_song, "floor": floor_song}[j["kind"]](j["words"][:cut]), ["", *j["words"][cut:]]
        j["slug"] = f"{i + 1:02d}-" + re.sub(r"[^a-z0-9]+", "-", re.sub(r"songs/|\.song|https?://\S*/", "", j["line"].lower())).strip("-")[:40]
    nothing, table, sys.stdout = [], sys.stdout, Later()
    for j in [j for j in jobs if j["kind"] in ("time", "cost")]:
        print(f"\n== {j['line']}   (every core, wall and CPU)")
        if not (timing if j["kind"] == "time" else costs)(j):
            nothing.append(j["line"])
    todo = [j for j in jobs if j["kind"] not in ("time", "cost")]

    def one(job):
        for s in SIDES:
            try:
                render(job, s)
                measure(job, s)
            except Exception as e:
                job[s] = {"error": f"lab: {type(e).__name__} {e}"[:300]}
        return job

    everything = {}
    with ThreadPoolExecutor(2) as pool:                        # two songs at once, two threads each
        for job in pool.map(one, todo):
            show(job)
            sys.stdout.flush()
            if not job["peek"]:
                listen(job)
            for s in SIDES:
                job[s].pop("x", None)
                wav = f"{OUT}/{job['slug']}/{NAME[s]}.wav"
                if job["peek"] and os.path.exists(wav):
                    os.remove(wav)
            everything[job["line"]] = {NAME[s]: {" ".join(k[:2]).strip(): v for k, v in job[s].get("m", {}).items()} or job[s] for s in SIDES}
            if "error" in job["head"]:
                nothing.append(f"{job['line']} ({job['head']['error'][:90]})")
    json.dump(everything, open(f"{OUT}/numbers.json", "w"), default=float, indent=1)
    body, sys.stdout = sys.stdout.getvalue(), table
    print(f"{len(jobs) - len(nothing)} of {len(jobs)} jobs rendered" + (". Nothing came from: " + "; ".join(nothing) if nothing else ""))
    print(body, end="")
    sys.exit(bool(nothing))


main()

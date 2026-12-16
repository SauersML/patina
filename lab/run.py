"""The lab run: job list in, renders of both sides, one table, WAVs to play.

    run.py jobs.txt WORK OUT      WORK has base/ head/ (sources) and bin/

Job lines (`#` comments; `base none` or `base <branch|commit>` changes the before):
    song songs/x.song [--range A..B] [--solo a,b] [--mute a]
    kit [BD SD CH ...] [bd_tune=0.4 ...] [room]     every voice alone, then 12 equal hits
    exam cello [players=8 ...] [notes=C2,G2] [room]  single notes, hard and soft, then 8 equal ones
    patch ember [notes=C2,C4]                        the same exam on patches/ember.patch
    say HH-AH-L-OW W-ER-L-D
    tune twinkle pitch=+3                            a sung take: twinkle, citation, imissyou, or a URL
    time songs/x.song [--range ...]                  render speed, both orders, CPU seconds
"""
import glob
import json
import os
import re
import subprocess
import sys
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


def exam_song(words):
    notes = next((w[6:].split(",") for w in words if w.startswith("notes=")), None)
    line = [w for w in words if not w.startswith("notes=") and w != "room"]
    kind = line[0].split("=")[0]
    notes = notes or RANGE.get(kind, "C2 C4 C6" if kind == "patch" else "C3 C4 C5").split()
    bowed = any(w in BOWED or w.split("=")[0] in BOWED for w in line)
    held, gap, still = (3.0, 1.0, "v0") if bowed else (4.0, 1.0, "")
    text, marks, t = "R:1 ", [], 1.0
    for vel in (0.9, 0.3):
        for n in notes:
            text += f"{n}:{held}@{vel}{still} R:{gap} "
            marks.append(("note", f"{n} {vel}", t, (held, hz(n), not bowed)))
            t += held + gap
    if bowed:                                                  # and as people play it, with vibrato
        n = notes[len(notes) // 2]
        text += f"{n}:{held}@0.6v0.2 R:{gap} "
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
    extra = ["--threads", str(threads)] if tool == "bounce" else []
    r = subprocess.run([f"{WORK}/bin/{side}/patina-lab", *args, *extra], cwd=f"{WORK}/{side}",
                       env={**os.environ, "LAB": tool}, capture_output=True, text=True, timeout=1500)
    return r.returncode, r.stdout, r.stderr


def take(name):
    path = os.path.abspath(f"{WORK}/takes/{re.sub(r'[^A-Za-z0-9]+', '-', name)[-40:]}.wav")
    if not os.path.exists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        subprocess.run(["curl", "-sSfL", "--retry", "3", "-A", "patina-ci/1.0", "-e", "https://ccmixter.org/",
                        "-o", path + ".in", TAKES.get(name, name)], check=True)
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", path + ".in", "-c:a", "pcm_s16le", path], check=True)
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
        code, out, err = patina(side, [song, wav, "--no-normalize", *words[1:]])
    speed = re.search(r"\(([\d.]+)x realtime", out)
    warn = [l for l in err.splitlines() if l.startswith("warning")]
    if code != 0 or not os.path.exists(wav):
        last = [l for l in err.splitlines() if l.strip()][-3:]
        job[side] = {"error": ("CRASH " if code < 0 or code == 101 else "") + " / ".join(last)[:300]}
    else:
        job[side] = {"wav": wav, "speed": float(speed[1]) if speed else 0.0, "warn": warn}


def timing(job):
    args = [job["words"][0], f"{WORK}/time.wav", "--no-normalize", *job["words"][1:]]
    got = {s: [] for s in SIDES}
    for side in SIDES + SIDES[::-1] + SIDES:
        _, out, err = patina(side, args, threads=os.cpu_count())
        m = re.search(r"in ([\d.]+)s \(([\d.]+)x realtime(?:, ([\d.]+)s of CPU)?", out)
        got[side].append((float(m[1]), float(m[3] or 0)) if m else None)
    for s in SIDES:
        runs = [r for r in got[s] if r]
        print(f"  {NAME[s]:<7}" + ("  ".join(f"{w:.2f}s wall {c:.2f}s cpu" for w, c in runs) +
              f"   best {min(r[0] for r in runs):.2f}s / {min(r[1] for r in runs):.2f}s" if runs else "failed"))


# ---- the table ------------------------------------------------------------

def num(v, d=1):
    return "." if v is None or (isinstance(v, float) and not np.isfinite(v)) else f"{v:.{d}f}" if d else f"{v:.0f}"


def nums(vs, d=1):
    return " ".join(num(v, d) for v in vs)


def rows(what, side, m):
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
    return f"{s} level {num(m['level_sd'], 2)} dB  brightness {num(m['bright_sd'], 2)} %  new in each hit, below 300 / to 3k / above: {nums(m['new'], 0)} dB"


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
    """Rewrite the renders as 16-bit, both at the same loudness, peaks under -1 dBFS."""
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
            print((f"  {label if s == good[0] else '':<9} " if what != "whole" else "") + (rows(what, s, m) if m else f"{NAME[s][0]} (nothing there)"))


def main():
    jobs = []
    for line in open(JOBS):
        line = re.sub(r"(^|\s)#.*", "", line).strip()           # (F#3 is a note, not a comment)
        if not line or line.split()[0] == "base":
            continue
        kind, *words = line.split()
        if kind == "song" and glob.has_magic(words[0]):
            found = sorted(glob.glob(words[0], root_dir=f"{WORK}/head"))
            i, n = map(int, os.environ.get("SHARD", "0/1").split("/"))
            jobs += [{"line": f"song {f}", "kind": kind, "words": [f, *words[1:]]} for f in found[i::n]]
        else:
            jobs.append({"line": line, "kind": kind, "words": words})
    for i, j in enumerate(jobs):
        if j["kind"] == "patch":
            j["words"] = [f"patch={j['words'][0]}", *j["words"][1:]]
        if j["kind"] in ("kit", "exam", "patch"):
            j["text"], j["marks"] = (kit_song if j["kind"] == "kit" else exam_song)(j["words"])
            j["words"] = [""]
        elif j["kind"] == "say":
            j["text"], j["words"] = say_song(j["words"]), [""]
        j["slug"] = f"{i + 1:02d}-" + re.sub(r"[^a-z0-9]+", "-", re.sub(r"songs/|\.song|https?://\S*/", "", j["line"].lower())).strip("-")[:40]
    failed = []
    for j in [j for j in jobs if j["kind"] == "time"]:
        print(f"\n== {j['line']}   (every core, wall and CPU)")
        timing(j)
    todo = [j for j in jobs if j["kind"] != "time"]

    def one(job):
        for s in SIDES:
            try:
                render(job, s)
            except Exception as e:
                job[s] = {"error": f"lab: {e}"[:300]}
            measure(job, s)
        return job

    everything = {}
    with ThreadPoolExecutor(2) as pool:                        # two songs at once, two threads each
        for job in pool.map(one, todo):
            show(job)
            sys.stdout.flush()
            listen(job)
            for s in SIDES:
                job[s].pop("x", None)
            everything[job["line"]] = {NAME[s]: {" ".join(k[:2]).strip(): v for k, v in job[s].get("m", {}).items()} or job[s] for s in SIDES}
            if "error" in job["head"] and not ("base" in SIDES and "error" in job["base"]):
                failed.append(job["line"])
    json.dump(everything, open(f"{OUT}/numbers.json", "w"), default=float, indent=1)
    if failed:
        print("\nfailed after the change only:", "; ".join(failed))
    sys.exit(bool(failed) and "base" in SIDES)


main()

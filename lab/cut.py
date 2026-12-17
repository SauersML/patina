"""cut.py OUT TITLE LINE FONT: lab only. From film.mov the film: a title over its first seconds, a line over its last ones, H.264
and AAC, and small pictures of the moments that minute.py marked. Then it looks into the finished film: do a note's light
and its sound come together?"""
import json
import os
import re
import subprocess
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

OUT, TITLE, LINE, FONT = sys.argv[1:5]
FPS = int(os.environ.get("FPS", "60"))
at = lambda name: os.path.join(OUT, name)


def run(*what):
    done = subprocess.run(list(map(str, what)), capture_output=True, text=True)
    if done.returncode:
        raise SystemExit("%s\n%s" % (" ".join(map(str, what))[:400], done.stderr[-2500:]))
    return done.stdout + done.stderr


with open(at("marks.json")) as f:
    said = json.load(f)
began = said["began"]
moments = [(m["at"] - began, m["what"], m["still"]) for m in said["marks"]]
start = moments[0][0] + 0.3
end = moments[-1][0]
size = run("ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "stream=width,height", "-of", "csv=p=0", at("film.mov"))
wide, high = map(int, re.findall(r"\d+", size)[:2])


def words(name, text, big, y, dark):
    """White-green letters on nothing, over a shade."""
    picture = Image.new("RGBA", (wide, high), (6, 18, 15, dark))
    draw = ImageDraw.Draw(picture)
    font = ImageFont.truetype(FONT, int(big * high))
    for i, line in enumerate(text.split("|")):
        box = draw.textbbox((0, 0), line, font=font)
        draw.text(((wide - box[2] + box[0]) / 2, y * high + 1.3 * i * big * high), line, font=font, fill=(233, 242, 228, 255))
    picture.save(at(name))


words("title.png", TITLE, 0.13, 0.36, 150)
words("line.png", LINE, 0.05, 0.45, 150)
length = end - start
graph = (
    "[0:v]trim=start={a}:end={b},setpts=PTS-STARTPTS,fps={fps},format=yuv444p[film];"
    "[1:v]format=yuva444p,fade=t=out:st=2.0:d=0.7:alpha=1[title];"
    "[2:v]format=yuva444p,fade=t=in:st=0:d=0.8:alpha=1,setpts=PTS+{late}/TB[line];"
    "[film][title]overlay=eof_action=pass:format=yuv444[one];"
    "[one][line]overlay=eof_action=pass:format=yuv444,fade=t=in:st=0:d=0.4,fade=t=out:st={out}:d=0.5,format=yuv420p[v];"
    "[0:a]aresample=async=1:first_pts=0,atrim=start={a}:end={b},asetpts=PTS-STARTPTS,afade=t=out:st={out}:d=0.5[a]"
).format(a=round(start, 4), b=round(end, 4), fps=FPS, late=round(length - 2.8, 3), out=round(length - 0.5, 3))
# (under 25 MB, however long it is)
rate = int(min(2800, 22.5e6 * 8 / length / 1000 - 200))
run("ffmpeg", "-v", "error", "-y", "-i", at("film.mov"), "-loop", 1, "-framerate", FPS, "-t", 2.8, "-i", at("title.png"),
    "-loop", 1, "-framerate", FPS, "-t", 2.8, "-i", at("line.png"), "-filter_complex", graph, "-map", "[v]", "-map", "[a]",
    "-c:v", "libx264", "-preset", os.environ.get("PRESET", "slow"), "-crf", 18, "-maxrate", "%dk" % rate, "-bufsize", "8M", "-profile:v", "high",
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-c:a", "aac", "-b:a", "192k", "-ar", 48000,
    "-t", round(length, 3), "-movflags", "+faststart", at("patina-film.mp4"))
print("the film: %.1f s, %.1f MB, %d x %d" % (length, os.path.getsize(at("patina-film.mp4")) / 1e6, wide, high))
print(run("ffprobe", "-v", "error", "-show_entries", "stream=codec_name,pix_fmt,avg_frame_rate,duration", "-of", "csv=p=0",
          at("patina-film.mp4")).strip())

run("ffmpeg", "-v", "error", "-y", "-i", at("patina-film.mp4"), "-vf", "fps=1/3,scale=640:-2,tile=4x4:padding=6", "-q:v", 5,
    at("sheet-%d.jpg"))
os.makedirs(at("stills"), exist_ok=True)
for i, (t, what, still) in enumerate(m for m in moments if m[2]):
    name = "stills/%d-%s.jpg" % (i + 1, re.sub(r"[^a-z0-9]+", "-", what.lower())[:40])
    run("ffmpeg", "-v", "error", "-y", "-ss", round(t - start + 0.25, 3), "-i", at("patina-film.mp4"), "-frames:v", 1, "-vf",
        "scale=1280:-2", "-q:v", 4, at(name))

# ---- the film as it is: how many pictures are new, and how a note's light and its sound fit

film = at("patina-film.mp4")
seen = run("ffmpeg", "-hide_banner", "-i", film, "-an", "-vf", "mpdecimate=hi=200:lo=100:frac=0.0005,showinfo", "-f", "null", "-")
times = np.array([float(t) for t in re.findall(r"pts_time:([\d.]+)", seen)])
print("pictures that differ from the one before: %d, %.1f a second" % (len(times), len(times) / length))

raw = subprocess.run(["ffmpeg", "-v", "error", "-i", film, "-ac", "1", "-ar", "48000", "-f", "f32le", "-"], capture_output=True).stdout
sound = np.frombuffer(raw, np.float32)
hop = 96
loud = np.sqrt(np.convolve(sound ** 2, np.ones(240) / 240, "same")[::hop] + 1e-12)
print("sound: %.1f s, loudest %.2f, all of it %.1f dB" % (len(sound) / 48000, np.abs(sound).max(), 20 * np.log10(np.sqrt(np.mean(sound ** 2)) + 1e-9)))

layouts, beats = [], []
with open(at("eyes.txt")) as f:
    for line in f:
        if not line.endswith("\n"):
            break
        one = json.loads(line)
        (layouts if "bands" in one else beats).append(one)


def crop(t, box, count):
    """`count` pictures from t on, only this box."""
    left, top, right, low = box
    w, h = max(int(right - left), 2), max(int(low - top), 2)
    out = subprocess.run(["ffmpeg", "-v", "error", "-ss", "%.4f" % t, "-i", film, "-frames:v", str(count), "-vf",
                          "crop=%d:%d:%d:%d:exact=1,format=rgb24" % (w, h, left, top), "-f", "rawvideo", "-"], capture_output=True).stdout
    n = len(out) // (w * h * 3)
    return np.frombuffer(out[: n * w * h * 3], np.uint8).reshape(n, h, w, 3).astype(float)


offs = []
for before, after in zip(beats, beats[1:]):
    if before["now"] is None or after["now"] is None or after["at"] - before["at"] > 0.2 or not before["at"] > began + start:
        continue
    shown = [l for l in layouts if l["at"] <= after["at"]][-1]
    if shown["held"]:
        continue
    scale = said["k"] * shown["zoom"]
    # (the note that begins here, if it is the only one, and nothing began just before)
    notes = [(n, band) for band in shown["bands"] for n in band["notes"]]
    here = [n for n, band in notes if before["now"] < n[0] <= after["now"] and not band["drums"]]
    near = [n for n, _ in notes if after["now"] - 0.4 < n[0] < after["now"] + 0.4]
    if len(here) != 1 or len(near) != 1:
        continue
    n = here[0]
    share = (n[0] - before["now"]) / max(after["now"] - before["now"], 1e-9)
    t = before["at"] + share * (after["at"] - before["at"]) - began - start
    box = [scale * v for v in (n[3] + 3, 0.5 * (n[4] + n[6]) - 3, min(n[5], n[3] + 24), 0.5 * (n[4] + n[6]) + 3)]
    if box[0] < 0 or box[2] > wide or t < 0.4 or t > length - 0.6:
        continue
    first = t - 0.25
    look = crop(first, box, int(0.5 * FPS))
    if len(look) < 20:
        continue
    green = (look[..., 1] - look[..., 0]).mean(axis=(1, 2))
    low, top = np.median(green[:8]), green.max()
    if top - low < 12:
        continue
    lit = first + float(np.argmax(green > 0.5 * (low + top))) / FPS
    i = int((t - 0.2) * 48000 / hop)
    part = np.log(loud[i: i + int(0.45 * 48000 / hop)] + 1e-4)
    rise = part[8:] - part[:-8]
    if rise.max() < 0.5:
        continue
    heard = (i + 8 + int(np.argmax(rise))) * hop / 48000 - 0.008
    offs.append((n[0], lit - t, heard - t, lit - heard))
for beat, lit, heard, off in offs:
    print("   beat %6.2f: the note lights up %+4.0f ms and sounds %+4.0f ms after its time: light - sound %+4.0f ms" % (
        beat, 1000 * lit, 1000 * heard, 1000 * off))
if offs:
    print("light - sound, the middle of %d notes: %+.0f ms" % (len(offs), 1000 * np.median([o[3] for o in offs])))
else:
    print("NO NOTE to compare light and sound")

"""cut.py OUT TITLE LINE FONT: lab only. From film.mov the film: a title over its first seconds, a line over its last ones, H.264
and AAC, and small pictures of the moments that minute.py marked. If the playing line is off its sound by a fixed amount the sound is
moved once, for the whole film; the finished film is measured again."""
import json
import os
import re
import subprocess
import sys
import traceback

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from clap import about, clap, say, size_of

OUT, TITLE, LINE, FONT = sys.argv[1:5]
at = lambda name: os.path.join(OUT, name)


def run(*what):
    done = subprocess.run(list(map(str, what)), capture_output=True, text=True)
    if done.returncode:
        raise SystemExit("%s\n%s" % (" ".join(map(str, what))[:400], done.stderr[-2500:]))
    return done.stdout + done.stderr


with open(at("marks.json")) as f:
    said = json.load(f)
# (more pictures than the screen shows would only be the same ones twice)
FPS = int(os.environ.get("FPS") or (60 if said.get("hz", 60) > 45 else 30))
began = said["began"]
moments = [(m["at"] - began, m["what"], m["still"]) for m in said["marks"]]
start = moments[0][0] + 0.3
end = moments[-1][0]
wide, high = size_of(at("film.mov"))
under = 40 if os.environ.get("KEYS") else 0


def words(name, text, big, y, dark, small=""):
    """White-green letters on nothing, over a shade; `small` is one more line further down, or several."""
    picture = Image.new("RGBA", (wide, high + under), (6, 18, 15, dark))
    draw = ImageDraw.Draw(picture)
    font = ImageFont.truetype(FONT, int(big * high))
    for i, line in enumerate(text.split("|")):
        box = draw.textbbox((0, 0), line, font=font)
        draw.text(((wide - box[2] + box[0]) / 2, y * high + 1.3 * i * big * high), line, font=font, fill=(233, 242, 228, 255))
    # (card.py puts the last of these lines into a film that was finished without it)
    for i, line in enumerate(small.split("|") if small else []):
        font = ImageFont.truetype(FONT, int(0.032 * high))
        draw.text((wide / 2, (y + (1.9 + 1.3 * text.count("|")) * big + 0.046 * i) * high), line, font=font, fill=(205, 220, 204, 255), anchor="ma")
    picture.save(at(name))


words("title.png", TITLE, 0.13, 0.36, 150)
# (real players have had the song for a while when the picture begins, or it would look as if they needed three seconds)
ahead = said.get("ahead")
small = ["Lark and Wren got the song %d seconds before the picture starts." % round(ahead + 0.3)] if ahead else []
small = "|".join(small + (["This is Patina's real window, on a rented Linux computer."] if sys.platform == "linux" else []))
card = said.get("card") or 2.8
words("line.png", LINE, 0.05, 0.42, 150, small)
if small:
    print("on the last card, in small letters: " + small.replace("|", " / "))
length = end - start
# With KEYS=1 there is a dark strip under the picture, and a key that was pressed stands there for a moment: what is in the strip is the
# film's, what is above it is Patina
keys = [(t - start, name) for t, name in said.get("keys", []) if 0 < t - start < length - card
        and not (name == "Enter" and os.environ.get("ENTER") == "no")] if os.environ.get("KEYS") else []
SHOWS = {"Cmd-Z": 3.0, "Ctrl-Z": 3.0}  # (as it is called on the machine that films)
SAYS = dict.fromkeys(SHOWS, "takes back only the hand's own last change")
# (the same key again within a second is one label, and a label is gone when the next key comes, or they would lie on each other)
keys = [k for i, k in enumerate(keys) if not i or k[1] != keys[i - 1][1] or k[0] - keys[i - 1][0] > 1]
shows = [min(SHOWS.get(name, 1.7), max(after - t, 0.5)) for (t, name), after in zip(keys, [t for t, _ in keys[1:]] + [1e9])]


def keycap(name, key):
    size = int(0.56 * under)
    font = ImageFont.truetype(FONT, size)
    picture = Image.new("RGBA", (int(0.4 * wide), under), (0, 0, 0, 0))
    draw = ImageDraw.Draw(picture)
    right = draw.textlength(key, font=font) + 1.1 * size
    draw.rounded_rectangle((1, 5, right, under - 6), radius=int(0.3 * size), outline=(150, 172, 152, 255), width=2)
    draw.text((right / 2, under / 2 - 1), key, font=font, fill=(233, 242, 228, 255), anchor="mm")
    draw.text((right + 0.5 * size, under / 2 - 1), SAYS.get(key, ""), font=font, fill=(205, 220, 204, 255), anchor="lm")
    picture.save(at(name))


def clapped(path, begins, later=0.0):
    """What the clapper says, or why it can't say anything. That must not cost the film."""
    try:
        return say(clap(path, OUT, FPS, begins, later))
    except Exception:
        traceback.print_exc(file=sys.stdout)
        return None


late = said.get("late", 0.0)
print("as it was filmed:")
off = clapped(at("film.mov"), 0.0, late)
move = off if off and 0.012 < abs(off) < 0.25 else 0.0
print("the sound is moved by %+.0f ms, once, for the whole film" % (1000 * move))
film = at("patina-film.mp4")
graph = (
    "[0:v]fps={fps}:start_time=0,trim=start={a}:end={b},setpts=PTS-STARTPTS,format=yuv444p{strip}[film];"
    "[1:v]format=yuva444p,fade=t=out:st=2.0:d=0.7:alpha=1[title];"
    "[2:v]format=yuva444p,fade=t=in:st=0:d=0.8:alpha=1,setpts=PTS+{late}/TB[line];"
    "{caps}[{last}][title]overlay=eof_action=pass:format=yuv444[one];"
    "[one][line]overlay=eof_action=pass:format=yuv444,fade=t=in:st=0:d=0.4,fade=t=out:st={out}:d=0.5,format=yuv420p[v];"
    "[0:a]asetpts=PTS+{sound}/TB,aresample=async=1:first_pts=0,atrim=start={a}:end={b},asetpts=PTS-STARTPTS,afade=t=out:st={fades}:d={fade}[a]"
).format(strip=",pad=%d:%d:0:0:color=0x0a1613" % (wide, high + under) if under else "", caps="".join(
    "[%d:v]format=yuva444p,fade=t=in:st=0:d=0.1:alpha=1,fade=t=out:st=%s:d=0.3:alpha=1,setpts=PTS+%.3f/TB[cap%d];"
    "[%s][cap%d]overlay=x=%d:y=%d:eof_action=pass:format=yuv444[with%d];" % (
        i + 3, round(shows[i] - 0.3, 3), t, i, "with%d" % (i - 1) if i else "film", i, int(0.02 * wide), high, i)
    for i, (t, name) in enumerate(keys)), last="with%d" % (len(keys) - 1) if keys else "film", a=round(start, 4), b=round(end, 4), fps=FPS, sound=round(late + move, 4), fades=round(length - card + 0.6, 3), fade=round(card - 0.6, 3), late=round(length - card, 3), out=round(length - 0.5, 3))
# (under 25 MB, however long it is)
rate = int(min(2800, 22.5e6 * 8 / length / 1000 - 200))
caps = []
for i, (t, name) in enumerate(keys):
    keycap("cap-%d.png" % i, name)
    caps += ["-loop", 1, "-framerate", FPS, "-t", round(shows[i], 3), "-i", at("cap-%d.png" % i)]
if keys:
    print("keys in the strip: " + ", ".join("%s at %.1f s" % (name, t) for t, name in keys))
run("ffmpeg", "-v", "error", "-y", "-i", at("film.mov"), "-loop", 1, "-framerate", FPS, "-t", 2.8, "-i", at("title.png"),
    "-loop", 1, "-framerate", FPS, "-t", card, "-i", at("line.png"), *caps, "-filter_complex", graph, "-map", "[v]", "-map", "[a]",
    "-c:v", "libx264", "-preset", os.environ.get("PRESET", "slow"), "-crf", os.environ.get("CRF", 18),
    *(["-x264-params", os.environ["X264"]] if os.environ.get("X264") else []), "-maxrate", "%dk" % rate, "-bufsize", "8M", "-profile:v", "high",
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-c:a", "aac", "-b:a", "192k", "-ar", 48000,
    "-t", round(length, 3), "-movflags", "+faststart", at("patina-film.mp4"))
print("the film: %.1f s, %.1f MB, %d x %d" % (length, os.path.getsize(at("patina-film.mp4")) / 1e6, wide, high + under))
print("\n".join(about(at("patina-film.mp4"))))

run("ffmpeg", "-v", "error", "-y", "-i", at("patina-film.mp4"), "-vf", "fps=1/3,scale=640:-2,tile=4x4:padding=6", "-q:v", 5,
    at("sheet-%d.jpg"))
os.makedirs(at("stills"), exist_ok=True)
for i, (t, what, still) in enumerate(m for m in moments if m[2]):
    name = "stills/%d-%s.jpg" % (i + 1, re.sub(r"[^a-z0-9]+", "-", what.lower())[:40])
    soon = 0.25 if still is True else still
    run("ffmpeg", "-v", "error", "-y", "-ss", round(t - start + soon, 3), "-i", at("patina-film.mp4"), "-frames:v", 1, "-vf",
        "scale=1280:-2", "-q:v", 4, at(name))

# ---- the film as it is: how many pictures are new, how loud it is, and once more whether sound and picture fit

seen = run("ffmpeg", "-hide_banner", "-i", film, "-an", "-vf", "mpdecimate=hi=200:lo=100:frac=0.0005,showinfo", "-f", "null", "-")
times = np.array([float(t) for t in re.findall(r"pts_time:([\d.]+)", seen)])
print("pictures that differ from the one before: %d, %.1f a second" % (len(times), len(times) / length))

raw = subprocess.run(["ffmpeg", "-v", "error", "-i", film, "-ac", "1", "-ar", "48000", "-f", "f32le", "-"], capture_output=True).stdout
sound = np.frombuffer(raw, np.float32)
print("sound: %.1f s, loudest %.2f, all of it %.1f dB" % (len(sound) / 48000, np.abs(sound).max(), 20 * np.log10(np.sqrt(np.mean(sound ** 2)) + 1e-9)))

try:
    from holes import tell
    tell(at("film.mov"))
except Exception:
    traceback.print_exc(file=sys.stdout)
clapped(film, start)
try:  # (the clapper looks at single rows and takes ghosts of a well-pressed film for the line; this one doesn't)
    from fits import fits
    fits(film, OUT, start)
except Exception:
    traceback.print_exc(file=sys.stdout)

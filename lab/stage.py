"""stage.py: lab only. A stage on GitHub's Mac: Patina's window, a hand that can find every note in it, and the camera.

    s = Stage(out, program, song, points=(1600, 900), zoom=0)
    s.film(); s.hand.rest(1); s.new_note("keys", 4, 72, 1); s.play_from(0); ...; s.cut()

Where things are comes from the window itself (eyes.py): nothing is guessed from a picture. Everything the hand does goes
through the real mouse and the real keyboard. All times are the Mac's own clock."""
import json
import math
import os
import re
import subprocess
import sys
import threading
import time

MAC = sys.platform == "darwin"
SPACE, Z, ENTER, ESCAPE, PLUS, MINUS = 49, 6, 36, 53, 24, 27


def limit(secs, *what):
    """What a program says, or that it took too long: a dialog of the Mac's must not hang the film."""
    try:
        done = subprocess.run(list(map(str, what)), capture_output=True, text=True, timeout=secs)
        return (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return "TOO LONG: " + " ".join(map(str, what))[:80]


def events(what):
    return limit(15, "osascript", "-e", 'tell application "System Events" to ' + what)


class Hand:
    def __init__(self, program):
        self.p = subprocess.Popen([program], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
        self.at = (0, 0)
        self.keys = []  # (when, which)

    def __call__(self, *what):
        if what[0] == "key":
            name = {SPACE: "Space", ENTER: "Enter", Z: "Z"}.get(what[1])
            if name:
                self.keys.append((time.monotonic(), ("Cmd-" if MAC else "Ctrl-") + name if "cmd" in what[2:] else name))
        self.p.stdin.write(" ".join(map(str, what)) + "\n")
        said = []
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("the hand is gone")
            if line.startswith("ok "):
                return "\n".join(said)
            said.append(line.strip())

    def rest(self, secs):
        self("rest", secs)

    def go(self, x, y, secs=None):
        """There, as quickly as a hand that isn't in a hurry."""
        far = math.hypot(x - self.at[0], y - self.at[1])
        self("go", round(x, 1), round(y, 1), round(secs or min(0.45 + far / 1100, 1.35), 2))
        self.at = (x, y)

    def pull(self, x, y, secs=None):
        far = math.hypot(x - self.at[0], y - self.at[1])
        self("pull", round(x, 1), round(y, 1), round(secs or min(0.35 + far / 600, 1.2), 2))
        self.at = (x, y)


class Eyes:
    """What the window says it draws: the newest layout, and the beat it is on."""

    def __init__(self, path):
        self.path, self.layout, self.beat, self.at = path, None, None, 0.0
        self.beats, self.layouts = [], []
        self.ends = False
        threading.Thread(target=self.look, daemon=True).start()

    def look(self):
        while not os.path.exists(self.path):
            time.sleep(0.05)
        rest = ""
        with open(self.path, encoding="utf-8") as f:
            while not self.ends:
                new = f.read()
                if not new:
                    time.sleep(0.01)
                    continue
                *lines, rest = (rest + new).split("\n")
                for line in lines:
                    said = json.loads(line)
                    if "bands" in said:
                        self.layout = said
                        self.layouts.append(said)
                    else:
                        self.beat, self.at = said["now"], said["at"]
                        self.beats.append((said["at"], said["now"]))

    def band(self, name):
        for band in (self.layout or {}).get("bands", []):
            if name in re.split(r"[^\w-]+", band["name"]):
                return band
        return None

    def until(self, what, secs, why):
        end = time.monotonic() + secs
        while time.monotonic() < end:
            if self.layout and what(self):
                return True
            time.sleep(0.02)
        print("NOT SEEN after %s s: %s" % (secs, why), flush=True)
        return False


# So many seconds the view takes to get closer, or back out. (Without a graphics card only half of the pictures come in time while it moves, so the
# steps are smaller if it moves more slowly)
WHEEL = float(os.environ.get("WHEEL", "0.8"))


class NoFilm(Exception):
    """Something that the film can't be without."""


class Gone(Exception):
    """Somebody else has changed the note that the hand was about to take."""


class Stage:
    # How far a view lies left of the beat that the line is on, when it goes along; points (LEFT in the surface's paint.rs)
    LEFT = 92.0

    def __init__(self, out, program, song, points=(1600, 900), zoom=0, env=None, args=("--surface",)):
        self.out, self.song = out, song
        self.marks = []
        self.camera = None
        self.bpm = float(re.search(r"(?m)^bpm ([\d.]+)", open(song, encoding="utf-8").read())[1])
        # (how much closer one notch goes, as a logarithm; `learn_the_wheel` looks)
        self.notch = 0.22
        self.hand = Hand(os.path.join(out, "puppet"))
        for mode in [(1920, 1080, 3840), (1600, 900, 3200), (2560, 1440, 2560), (1920, 1080, 1920), (1600, 900, 1600)]:
            if "NO" not in self.hand("mode", *mode):
                print("the screen: %d x %d points, %d pixels wide" % mode)
                time.sleep(2.5)
                break
        eyes = os.path.join(out, "eyes.txt")
        with open(os.path.join(out, "app.txt"), "w") as log:
            self.app = subprocess.Popen([program, song, *args], stdout=log, stderr=subprocess.STDOUT,
                                        env={**os.environ, **(env or {}), "PATINA_EYES": eyes})
        self.eyes = Eyes(eyes)
        # (macOS draws a small sign into the upper left corner of a window that is recorded: so much isn't filmed)
        self.top = 28 if MAC else 0
        points = (points[0], points[1] + self.top)
        said = self.window_on_a_mac(points) if MAC else self.window_on_linux(points)
        screen = self.hand("screen").split()
        self.k = int(screen[3]) / int(screen[1])
        self.hz = float(screen[5]) if MAC and len(screen) > 5 else 60.0
        for _ in range(zoom):
            self.hand("key", PLUS, "cmd")
            self.hand.rest(0.1)
        time.sleep(0.8)
        print("the window: %s; %.2f pixels a point; surface: %s" % (said, self.k, {
            k: v for k, v in (self.eyes.layout or {}).items() if k != "bands"}), flush=True)

    # ---- the window

    def window_on_a_mac(self, points):
        me = "(first process whose unix id is %d)" % self.app.pid
        for _ in range(60):
            if re.search(r"\d", events("tell %s to get size of window 1" % me)):
                break
            time.sleep(0.5)
        events("set frontmost of %s to true" % me)
        wide = int(self.hand("screen").split()[1])
        for _ in range(15):
            did = events("tell %s to set position of window 1 to {%d, 34}" % (me, max((wide - points[0]) // 2, 0)))
            did += events("tell %s to set size of window 1 to {%d, %d}" % (me, *points))
            time.sleep(0.7)
            said = events("tell %s to get {position, size} of window 1" % me)
            is_ = tuple(map(int, re.findall(r"-?\d+", said)[:4]))
            if is_[2:] == tuple(points):
                break
            print("         the window isn't as ordered yet: %s %s" % (said, did), flush=True)
        self.x, self.y, self.w, self.h = is_
        return said

    def window_on_linux(self, points):
        window = ""
        for _ in range(80):
            window = limit(10, "xdotool", "search", "--onlyvisible", "--name", "Patina").split("\n")[-1]
            if window.isdigit():
                break
            time.sleep(0.5)
        for what in (["windowmove", window, 60, 40], ["windowsize", window, *points], ["windowfocus", window]):
            print("xdotool %s: %s" % (what[0], limit(10, "xdotool", *what) or "yes"), flush=True)
        time.sleep(1.5)
        said = limit(10, "xdotool", "getwindowgeometry", "--shell", window)
        self.x, self.y, self.w, self.h = (int(re.search(r"^%s=(-?\d+)" % k, said, re.M)[1]) for k in ("X", "Y", "WIDTH", "HEIGHT"))
        return said.replace("\n", " ")

    # ---- the camera

    def film(self, codec=os.environ.get("CODEC", "prores"), fps=60):
        if not MAC:
            return self.film_a_virtual_screen()
        # (more pixels than a laptop shows only cost time and room)
        self.k = min(self.k, 1920 / self.w)
        p = [os.path.join(self.out, "camera"), os.path.join(self.out, "film.mov"), self.app.pid, fps, codec, self.x, self.y + self.top,
             self.w, self.h - self.top, int(self.w * self.k) // 2 * 2, int((self.h - self.top) * self.k) // 2 * 2]
        self.camera = subprocess.Popen(list(map(str, p)), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=subprocess.STDOUT, text=True)
        self.began = None
        for line in self.camera.stdout:
            print("camera:", line.strip(), flush=True)
            if line.startswith("began"):
                self.began = float(line.split()[1])
                break
        if self.began is None:
            raise SystemExit("no camera")
        self.mark("film")

    def film_a_virtual_screen(self):
        """Not the film: it shows whether the hand does what it should, and what one hears."""
        self.camera = subprocess.Popen(
            ["ffmpeg", "-hide_banner", "-nostats", "-y", "-thread_queue_size", "1024", "-f", "x11grab", "-draw_mouse", "1",
             "-framerate", "30", "-video_size", "%dx%d" % (self.w // 2 * 2, self.h // 2 * 2),
             "-i", "%s+%d,%d" % (os.environ["DISPLAY"], self.x, self.y), "-thread_queue_size", "1024", "-f", "pulse",
             "-i", "stage.monitor", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "16", "-c:a", "pcm_s16le",
             os.path.join(self.out, "film.mov")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.began = None
        for line in self.camera.stdout:
            found = re.search(r"start: ([\d.]+)", line)
            if found:
                self.began = float(found[1]) - time.time() + time.monotonic()
                break
            print("camera:", line.strip(), flush=True)
        if self.began is None:
            raise SystemExit("no camera")
        time.sleep(1)
        self.mark("film")

    def cut(self):
        self.stop_the_camera()
        self.close()

    def stop_the_camera(self):
        self.mark("cut")
        self.late = 0.0
        try:
            said = self.camera.communicate("\n" if MAC else "q", timeout=60)[0].strip()
            print("camera:", said.replace("\n", "\ncamera: "), flush=True)
            # (on a virtual screen the sound begins later than the picture, and ffmpeg puts both at 0)
            sound = None if MAC else re.search(r"start: ([\d.]+)", said)
            self.late = float(sound[1]) - time.time() + time.monotonic() - self.began if sound else 0.0
        except subprocess.TimeoutExpired:
            self.camera.kill()
            print("camera: TOO LONG")

    def close(self):
        self.eyes.ends = True
        self.app.terminate()
        with open(os.path.join(self.out, "marks.json"), "w") as f:
            json.dump({"began": self.began, "late": self.late, "k": self.k, "top": self.top, "hz": self.hz, "ahead": getattr(self, "ahead", None),
                       "card": getattr(self, "card", None), "heard": getattr(self, "heard", None),
                       "keys": [[t - self.began, name] for t, name in self.hand.keys if t > self.began],
                       "marks": self.marks}, f, indent=1)

    def mark(self, what, still=False):
        """A line in the log; with `still` the cut takes a picture of this moment, or of so many seconds later."""
        now = time.monotonic()
        self.marks.append({"at": now, "what": what, "still": still})
        print("%7.2f  %s" % (now - (self.began or now), what), flush=True)

    # ---- where things are

    def there(self, x, y):
        zoom = self.eyes.layout["zoom"]
        return self.x + x * zoom, self.y + y * zoom

    def note(self, track, beat, key=None):
        """The note of a track nearest to a beat: [beat, end, key, left, top, right, bottom]."""
        band = self.eyes.band(track)
        notes = [n for n in band["notes"] if key is None or n[2] == key] if band else []
        if not notes:
            raise SystemExit("no such note: %s %s %s" % (track, beat, key))
        return min(notes, key=lambda n: abs(n[0] - beat))

    def place(self, track, beat, key, first=None):
        """Where a note would lie, or will lie once `first` is the first beat in the picture."""
        layout, band = self.eyes.layout, self.eyes.band(track)
        x = layout["field"][0] + (beat - (layout["from"] if first is None else first)) * layout["beat"]
        return self.there(x, band["y"] - (key - band["middle"]) * band["semi"])

    # ---- what the hand does

    def learn_the_wheel(self):
        """Before the film: how far does one notch go here?"""
        layout = self.eyes.layout
        self.hand.go(self.x + 0.5 * self.w, self.y + 0.4 * self.h)
        self.hand("wheel", 4, 0.5)
        self.hand.rest(1.3)
        self.notch = math.log(self.eyes.layout["beat"] / layout["beat"]) / 4
        self.hand("wheel", -8, 0.5)
        self.hand.rest(0.7)
        print("one notch of the wheel: %.3f; %.1f points a beat from afar, %.1f after four notches" % (
            self.notch, self.eyes.layout["beat"], layout["beat"] * math.exp(4 * self.notch)), flush=True)
        if not 0.1 < self.notch < 1.2:
            raise NoFilm("the wheel doesn't go closer")

    def command(self, name, code):
        """One key with Cmd while the song plays: how long is there no picture?"""
        at = time.monotonic()
        self.hand("key", code, "cmd")
        self.hand.rest(4)
        drawn = [t for t, _ in self.eyes.beats if t > at - 0.2]
        print("%s: the longest time without a picture is %.2f s (%d pictures in 4 s)" % (
            name, max((b - a for a, b in zip(drawn, drawn[1:])), default=-1), len(drawn)), flush=True)

    def commands(self, *keys):
        """The first key with Cmd makes the window stand still for seconds on a Mac. Which one does, and what happens meanwhile?
        While the song plays, each of these is pressed, four seconds apart. (There is nothing to take back yet.)"""
        self.play_from(0)
        self.hand.rest(1)
        # (`sample` writes down what every thread does)
        sample = subprocess.Popen(["sample", str(self.app.pid), "4", "-file", os.path.join(self.out, "sample.txt")],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.hand.rest(0.8)
        for name, code in keys:
            self.command(name, code)
        self.space()
        try:
            sample.wait(20)
        except subprocess.TimeoutExpired:
            sample.kill()

    def seen(self):
        """The first beat in the picture, and the one at which the view goes along with the line."""
        layout = self.eyes.layout
        return layout["from"], layout["from"] + (layout["field"][2] - layout["field"][0] - 24) / layout["beat"]

    def look(self, track, key, beats=14.5, first=None, at=None, secs=WHEEL, quiet=0):
        """As `closer`, and once more if the view has gone elsewhere with the line."""
        for _ in range(2):
            wanted = self.closer(track, key, beats, first, at, secs, quiet)
            if wanted is None or abs(self.eyes.layout["from"] - wanted) < 1.5:
                return
            print("         the view has gone along with the line: once more", flush=True)
            self.far()
            self.until_beat(0.2)

    def closer(self, track, key, beats, first, at, secs, quiet):
        """The hand goes so close that about so many beats are in the picture: with the wheel, where the pointer is. That is
        beat `at`, or where it has to be for `first` to be the first beat in the picture. For `quiet` beats from now the line
        must not get to the picture's right edge, where the view would go along with it, and it must not be to the right of it either:
        the edge passes over it on the way in. So the hand waits for the next round if it has to. Gives the first beat it wants."""
        layout = self.eyes.layout
        wide = layout["field"][2] - layout["field"][0]
        z0 = layout["beat"]
        notches = round(math.log(wide / beats / z0) / self.notch)
        if notches < 1:
            print("         it is that close already")
            return
        z1 = z0 * math.exp(notches * self.notch)
        if at is None:
            at = layout["from"] + (layout["from"] - first) / (1 / z1 - 1 / z0) / z0
        edge = at - (at - layout["from"]) * z0 / z1 + (wide - 24) / z1
        now = self.eyes.beat
        if quiet and now is not None and now > edge - quiet - (secs - 0.8) * self.bpm / 60:
            print("         waits for the next round: the line is at %.1f, the picture would end at %.1f" % (now, edge), flush=True)
            self.until_beat(0.2)
        self.hand.go(*self.place(track, at, key))
        self.hand.rest(0.1)
        self.hand("wheel", notches, secs)
        self.still_view()
        if abs(math.log(self.eyes.layout["beat"] / z1)) > 0.1:
            print("         that isn't as close as it should be: %.0f points a beat, not %.0f" % (self.eyes.layout["beat"], z1), flush=True)
        print("         closer at beat %.1f: beats %.1f to %.1f are in the picture, %.0f points a beat" % (
            at, *self.seen(), self.eyes.layout["beat"]), flush=True)
        return edge - (wide - 24) / z1

    def lets_the_line_out(self, edge, beats):
        """If the line gets to `edge` within so many beats: wait until it is out of the picture. A picture that shows the end of the
        round goes back to the beginning with the line, so there one waits for the next round."""
        now, end = self.eyes.beat, self.eyes.layout.get("end") or 1e9
        edge = min(edge, end)
        if now is None or not edge - beats < now < edge + 0.3:
            return
        print("         waits until the line is past beat %.1f: %.1f beats" % (edge, edge - now), flush=True)
        self.until_beat(0.2 if edge == end else edge + 0.3)

    def still_view(self, secs=0.15, most=2.5):
        """Until the view hasn't moved for so long."""
        where, since, end = None, time.monotonic(), time.monotonic() + most
        while time.monotonic() < end:
            layout = self.eyes.layout
            now = (layout["from"], layout["beat"], layout["bands"][0]["y"])
            if now != where:
                where, since = now, time.monotonic()
            elif time.monotonic() - since > secs and self.eyes.at > since:
                return True
            time.sleep(0.01)
        print("         the view is still moving after %.1f s" % most, flush=True)
        return False

    def far(self, secs=WHEEL):
        """The whole song in the picture."""
        z = self.eyes.layout["beat"]
        # (the window may have been smaller at first)
        whole = min(l["beat"] for l in self.eyes.layouts if l["field"] == self.eyes.layout["field"])
        self.hand("wheel", -math.ceil(math.log(z / whole) / self.notch + 0.5), secs)
        self.still_view()
        if self.eyes.layout["beat"] > 1.02 * whole:
            print("         NOT the whole song in the picture", flush=True)

    def calm(self, secs):
        """With a note in the hand: wait until the line won't get to the picture's right edge for so long. (There the view
        goes along with it, but never while the hand holds something.)"""
        self.lets_the_line_out(self.seen()[1], secs * self.bpm / 60)

    def new_note(self, track, beat, key, beats, pause=0.12):
        """A note of the hand's. If it isn't in the song then, there is no film."""
        x, y = self.place(track, beat + 0.06, key)
        to = self.place(track, beat + beats, key)[0]
        what = "the hand's note on beat %s (key %d, %s long)" % (beat, key, beats)
        if not self.x < x < to < self.x + self.w:
            raise NoFilm("%s would be out of the picture: beats %.1f to %.1f are in it" % (what, *self.seen()))
        self.hand.go(x, y)
        self.hand.rest(pause)
        for _ in range(3):
            now = self.place(track, beat + 0.06, key)
            if abs(now[0] - x) + abs(now[1] - y) < 3:
                break
            # (the view has gone along with the line while the hand was on its way)
            print("         aims again", flush=True)
            self.still_view()
            x, y = self.place(track, beat + 0.06, key)
            if not self.x < x < self.x + self.w:
                raise NoFilm("%s is out of the picture now" % what)
            self.hand.go(x, y, 0.3)
        self.hand("down")
        self.hand.rest(0.08)
        self.hand.pull(*self.place(track, beat + beats, key))
        self.hand.rest(0.12)
        self.hand("up")
        if not self.eyes.until(lambda e: self.has(track, beat, key) and not e.layout["held"], 1.5, what):
            raise NoFilm("%s isn't in the song" % what)

    def has(self, track, beat, key):
        band = self.eyes.band(track)
        return bool(band) and any(abs(n[0] - beat) < 0.01 and n[2] == key for n in band["notes"])

    def exactly(self, track, beat, key=None):
        """The note on this beat, and no other one: somebody may just have changed it."""
        band = self.eyes.band(track)
        for n in band["notes"] if band else []:
            if abs(n[0] - beat) < 0.01 and key in (None, n[2]):
                return n
        raise Gone("%s, beat %s, key %s" % (track, beat, key))

    def take(self, track, beat, key=None):
        """The hand on a note, beside its name, where it isn't an edge."""
        for _ in range(3):
            n = self.exactly(track, beat, key)
            x, y = self.there(n[3] + min(0.45 * (n[5] - n[3]), 80), 0.5 * (n[4] + n[6]) + 1)
            if not self.x < x < self.x + self.w:
                raise NoFilm("the note on beat %s of %s is out of the picture" % (beat, track))
            self.hand.go(x, y)
            self.hand.rest(0.2)
            now = self.exactly(track, beat, key)
            if abs(now[3] - n[3]) + abs(now[4] - n[4]) < 3:
                break
            # (the view has gone along with the line while the hand was on its way: a click would make a new note)
            print("         aims again", flush=True)
            self.still_view()
        else:
            raise NoFilm("the note on beat %s of %s doesn't stand still" % (beat, track))
        self.hand("down")
        self.hand.rest(0.3)
        return n

    def pull_by(self, track, by):
        """The note in the hand up or down by semitones."""
        semi = self.eyes.band(track)["semi"] * self.eyes.layout["zoom"]
        self.hand.pull(self.hand.at[0] + 3, self.hand.at[1] - by * semi)

    def pitch(self, track, beat, by, key=None, hold=0.5):
        """Pull a note up or down by semitones."""
        self.take(track, beat, key)
        self.pull_by(track, by)
        self.hand.rest(hold)
        self.hand("up")

    def wish(self, beat, words, track=None, secs=1.6):
        """Point at a bar of a track, or above all of them, and say what one would like to hear there."""
        layout = self.eyes.layout
        if track:
            n = self.note(track, beat)
            x, y = 0.5 * (n[3] + n[5]), n[4] - 14
        else:
            x, y = layout["field"][0] + (beat - layout["from"]) * layout["beat"], layout["field"][1] + 46
        x, y = self.there(x, y)
        if not self.x < x < self.x + self.w:
            raise NoFilm("the wish on beat %s would be out of the picture" % beat)
        self.hand.go(x, y)
        self.hand.rest(0.3)
        self.hand("type", secs, words)
        self.hand.rest(0.35)
        self.hand("key", ENTER)

    def play_from(self, beat):
        """Space, with the pointer where the song is to start, under the notes."""
        layout = self.eyes.layout
        f = layout["field"]
        x = f[0] + (max(beat, 0) + 0.3 - layout["from"]) * layout["beat"]
        self.hand.go(*self.there(x, f[3] - 60))
        self.hand.rest(0.25)
        self.space()

    def space(self):
        self.hand("key", SPACE)

    def undo(self):
        self.hand("key", Z, "cmd")

    def until_beat(self, beat, secs=40, slack=1.5):
        """Until the song comes to this beat, in this round or the next; at once if it was there not more than `slack` beats ago."""
        last = [None]

        def there(eyes):
            now, before = eyes.beat, last[0]
            last[0] = now
            if now is None:
                return False
            if before is None:
                return 0 <= now - beat < slack
            return before < beat <= now if now >= before else beat > before or beat <= now
        return self.eyes.until(there, secs, "beat %s" % beat)

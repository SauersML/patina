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

    def __call__(self, *what):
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
        self("pull", round(x, 1), round(y, 1), round(secs or min(0.5 + far / 400, 1.4), 2))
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


class Stage:
    def __init__(self, out, program, song, points=(1600, 900), zoom=0, env=None, args=("--surface",)):
        self.out, self.song = out, song
        self.marks = []
        self.camera = None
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
        said = self.window_on_a_mac(points) if MAC else self.window_on_linux(points)
        screen = self.hand("screen").split()
        self.k = int(screen[3]) / int(screen[1])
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
        events("tell %s to set position of window 1 to {%d, 34}" % (me, max((wide - points[0]) // 2, 0)))
        events("tell %s to set size of window 1 to {%d, %d}" % (me, *points))
        time.sleep(0.7)
        said = events("tell %s to get {position, size} of window 1" % me)
        self.x, self.y, self.w, self.h = map(int, re.findall(r"-?\d+", said)[:4])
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

    def film(self, codec="h264", fps=60):
        if not MAC:
            return self.film_a_virtual_screen()
        # (more pixels than a laptop shows only cost time and room)
        self.k = min(self.k, 1920 / self.w)
        p = [os.path.join(self.out, "camera"), os.path.join(self.out, "film.mov"), self.app.pid, fps, codec, self.x, self.y,
             self.w, self.h, int(self.w * self.k) // 2 * 2, int(self.h * self.k) // 2 * 2]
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
        self.mark("cut")
        try:
            print("camera:", self.camera.communicate("\n" if MAC else "q", timeout=60)[0].strip().replace("\n", "\ncamera: "), flush=True)
        except subprocess.TimeoutExpired:
            self.camera.kill()
            print("camera: TOO LONG")
        self.eyes.ends = True
        self.app.terminate()
        with open(os.path.join(self.out, "marks.json"), "w") as f:
            json.dump({"began": self.began, "k": self.k, "marks": self.marks}, f, indent=1)

    def mark(self, what, still=False):
        """A line in the log; with `still` the cut takes a picture of this moment."""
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

    def place(self, track, beat, key):
        """Where a note would lie."""
        layout, band = self.eyes.layout, self.eyes.band(track)
        x = layout["field"][0] + (beat - layout["from"]) * layout["beat"]
        return self.there(x, band["y"] - (key - band["middle"]) * band["semi"])

    # ---- what the hand does

    def closer(self, track, beat, key, notches, secs=0.9):
        self.hand.go(*self.place(track, beat, key))
        self.hand.rest(0.15)
        self.hand("wheel", notches, secs)
        self.hand.rest(0.45)

    def new_note(self, track, beat, key, beats, pause=0.12):
        self.hand.go(*self.place(track, beat + 0.06, key))
        self.hand.rest(pause)
        self.hand("down")
        self.hand.rest(0.08)
        self.hand.pull(*self.place(track, beat + beats, key))
        self.hand.rest(0.12)
        self.hand("up")

    def take(self, track, beat, key=None):
        """The hand on a note, at its thick end, where it isn't an edge."""
        n = self.note(track, beat, key)
        self.hand.go(*self.there(n[3] + min(0.35 * (n[5] - n[3]), 26), 0.5 * (n[4] + n[6]) + 1))
        self.hand.rest(0.2)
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
        self.hand.go(*self.there(x, y))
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

    def until_beat(self, beat, secs=40):
        """Until the song comes to this beat, in this round or the next; at once if it was there just now."""
        last = [None]

        def there(eyes):
            now, before = eyes.beat, last[0]
            last[0] = now
            if now is None:
                return False
            if before is None:
                return 0 <= now - beat < 1.5
            return before < beat <= now if now >= before else beat > before or beat <= now
        return self.eyes.until(there, secs, "beat %s" % beat)

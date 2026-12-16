"""again.py PATINA README: does Patina ever end by itself when its song is saved, and who refuses a replacement?

1. ten starts, each with the first three saves of watch.py, as in the run that broke off
2. one start with forty changes in a row
3. 1500 replacements of a song: watched by Patina, played without --watch, looked at by a small script that opens it, by
   one that reads the folder's list, and by nobody
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

import watch
from unsaved import OUT, wider_screen, window_of


def longer(text):
    text = text.replace("HH=..x.)x8", "HH=..x.)x200").replace("riff riff riff+3 riff-2", " ".join(["riff riff riff+3 riff-2"] * 25))
    pad = "[A3 C4 E4]:8 [C4 E4 G4]:4 [G3 B3 D4]:4"
    return text.replace(pad, " ".join([pad] * 25))


class Playing:
    def __init__(self, program, text, name, follow=True):
        self.folder = tempfile.mkdtemp(prefix="again ")
        shutil.copytree("patches", os.path.join(self.folder, "patches"))
        self.song, self.log = os.path.join(self.folder, "song.song"), os.path.join(OUT, "again-%s.txt" % name)
        watch.over(self.song, text.encode())
        self.file = open(self.log, "wb")
        self.app = subprocess.Popen([program, "--play", "song.song"] + ["--watch"] * follow, cwd=self.folder, stdout=self.file, stderr=self.file)
        begun, self.w = time.time(), None
        while not self.w and time.time() - begun < 60 and self.app.poll() is None:
            time.sleep(0.05)
            self.w = window_of(self.app.pid)

    def save(self, how, text):
        """Seconds until the terminal answers, or None."""
        n = len(watch.said(self.log))
        how(self.song, text.encode())
        begun = time.time()
        while time.time() - begun < 25 and self.app.poll() is None:
            if len(watch.said(self.log)) > n:
                return time.time() - begun
            time.sleep(0.02)
        return None

    def end(self):
        """True if it was still there, and closed with 0."""
        alone = self.app.poll()
        if alone is not None:
            print("   WRONG: IT ENDED BY ITSELF with %s (%#x)" % (alone, alone & 0xFFFFFFFF))
        well = alone is None and self.w is not None and watch.close(self.app, self.w)
        if self.app.poll() is None:
            self.app.kill()
            self.app.wait()
        self.file.close()
        if not well:
            print("\n".join("      | " + x[:220] for x in watch.said(self.log)[-12:]), flush=True)
        return well


def replaced(song, text, times):
    refused = 0
    for i in range(times):
        fresh = "%s.%d" % (song, i)
        watch.over(fresh, text.encode())
        try:
            os.replace(fresh, song)
        except PermissionError:
            refused += 1
            os.remove(fresh)
        time.sleep(0.013)
    return refused


def main():
    program = os.path.abspath(sys.argv[1])
    with open(sys.argv[2], encoding="utf-8") as f:
        text = longer(re.search(r"```song\n(.*?)```", f.read(), re.S)[1])
    os.makedirs(OUT, exist_ok=True)
    sys.stdout = sys.stderr = watch.Both(os.path.join(OUT, "again-log.txt"))
    wider_screen()
    good = True
    print("== 1. ten starts, three saves each")
    for i in range(10):
        p = Playing(program, text, "start-%d" % i)
        time.sleep(6 if i < 3 else 0.5 * i)
        took = []
        for how, new in [(watch.over, "vel=0.7"), (watch.swap, "vel=0.75"), (watch.vim, "vel=0.6")]:
            took.append(p.save(how, text.replace("vel=0.8", new)))
            time.sleep(2.7 if i < 3 else 0.3 * i)
        print("   start %d: answers after %s s" % (i, ", ".join("%.1f" % t if t else "NEVER" for t in took)), flush=True)
        good = p.end() and None not in took and good
    print("== 2. forty changes in a row")
    p = Playing(program, text, "forty")
    time.sleep(2)
    took = []
    for i in range(40):
        took.append(p.save([watch.over, watch.swap][i % 2], text.replace("vel=0.8", "vel=0.%d" % (61 + i % 30)).replace("bpm 122", "bpm %d" % (118 + i % 7))))
        if took[-1] is None:
            break
    print("   %d changes, answers after %s s" % (len(took), ", ".join("%.1f" % t if t else "NEVER" for t in took)), flush=True)
    good = p.end() and None not in took and good
    print("== 3. 1500 replacements each")
    for name, follow in [("Patina watches", True), ("Patina plays it without --watch", False)]:
        p = Playing(program, text, "replaced-%s" % follow, follow)
        time.sleep(2)
        print("   %s: refused %d times" % (name, replaced(p.song, text, 1500)), flush=True)
        good = p.end() and good
    folder = tempfile.mkdtemp(prefix="again ")
    song = os.path.join(folder, "song.song")
    watch.over(song, text.encode())
    for how in ["open", "list", None]:
        other = how and subprocess.Popen([sys.executable, "lab/poll.py", song, how], stdout=subprocess.PIPE)
        if other:
            other.stdout.readline()
        name = {"open": "a script opens it every 40 ms", "list": "a script reads the folder's list every 40 ms", None: "nobody looks"}[how]
        print("   %s: refused %d times" % (name, replaced(song, text, 1500)), flush=True)
        if other:
            other.kill()
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())

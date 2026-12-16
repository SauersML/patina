"""watch.py PATINA README: `patina --play x.song --watch` on Windows, its song saved the ways editors save.

1. The README's first song, word for word, saved once while it plays: with the source's patches beside it, and alone.
2. A longer one, saved ten times. After each save the terminal must say what changed, or what is wrong with the text;
   the sound output is recorded, and the music may not stop.
"""
import ctypes
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from ctypes import wintypes

import numpy as np

from unsaved import OUT, click, outside, wider_screen, window_of

WAIT = 25
KERNEL = ctypes.WinDLL("kernel32", use_last_error=True)
KERNEL.CreateFileW.restype = wintypes.HANDLE
KERNEL.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
KERNEL.CloseHandle.argtypes = [wintypes.HANDLE]


class Ears:
    """What the output plays, from the virtual cable's other end."""
    def __init__(self):
        self.blocks, self.stream, self.rate, self.why = [], None, 48000, "no recording side of the cable"
        try:
            import sounddevice as sd
            sides = [(i, d) for i, d in enumerate(sd.query_devices()) if d["max_input_channels"] and "CABLE" in d["name"]]
            sides.sort(key=lambda x: "WASAPI" not in sd.query_hostapis(x[1]["hostapi"])["name"])
        except Exception as e:
            sides, self.why = [], "%s: %s" % (type(e).__name__, e)
        for i, d in sides:
            try:
                self.rate = int(d["default_samplerate"])
                stream = sd.InputStream(device=i, samplerate=self.rate, channels=min(2, d["max_input_channels"]), callback=self.hear)
                stream.start()
                self.stream = stream
                print("   listening at %s, %d Hz" % (d["name"], self.rate))
                return
            except Exception as e:
                self.why = "%s: %s" % (type(e).__name__, e)

    def hear(self, block, frames, when, status):
        self.blocks.append((time.time(), np.abs(block).max(axis=1)))

    def close(self):
        if self.stream:
            self.stream.stop()
            self.stream.close()

    def levels(self, begin, end):
        """The loudest sample of each 10 ms between two moments."""
        x = [b for t, b in list(self.blocks) if begin <= t <= end]
        if not x:
            return np.zeros(0)
        x = np.concatenate(x)
        n = self.rate // 100
        return x[:len(x) // n * n].reshape(-1, n).max(axis=1)


def quiet(levels, under):
    """The longest stretch below `under`, seconds."""
    longest = run = 0
    for x in levels:
        run = run + 1 if x < under else 0
        longest = max(longest, run)
    return longest / 100


def said(path):
    with open(path, "rb") as f:
        return [x for x in f.read().decode("utf-8", "replace").splitlines() if x.strip()]


def start(program, folder, song, log):
    env = dict(os.environ, NO_COLOR="1")
    app = subprocess.Popen([program, "--play", song, "--watch"], cwd=folder, stdout=log, stderr=log, env=env)
    begun, w = time.time(), None
    while not w and time.time() - begun < 60 and app.poll() is None:
        time.sleep(0.05)
        w = window_of(app.pid)
    return app, w


def close(app, w):
    _, t, r, _ = outside(w)
    click(r - 28, t + 15)
    try:
        code = app.wait(timeout=20)
        print("   closed: ended with %s" % code)
        return code == 0
    except subprocess.TimeoutExpired:
        print("   WRONG: still running 20 s after it was closed")
        return False


def finish(app, log, path):
    if app.poll() is None:
        app.kill()
        app.wait()
    log.close()
    print("\n".join("      | " + x[:220] for x in said(path)), flush=True)


class Holder(ctypes.Structure):
    _fields_ = [("pid", wintypes.DWORD), ("born", wintypes.DWORD * 2), ("name", wintypes.WCHAR * 256), ("service", wintypes.WCHAR * 64),
                ("kind", wintypes.DWORD), ("status", wintypes.ULONG), ("session", wintypes.DWORD), ("again", wintypes.BOOL)]


def holders(path):
    """The programs that have a file open, as Windows' own restart manager tells it (what setup programs ask)."""
    rm = ctypes.WinDLL("rstrtmgr")
    session, key = wintypes.DWORD(), ctypes.create_unicode_buffer(33)
    if rm.RmStartSession(ctypes.byref(session), 0, key):
        return "not told"
    try:
        files = (wintypes.LPCWSTR * 1)(path)
        said = rm.RmRegisterResources(session, 1, files, 0, None, 0, None)
        need, n, found, why = wintypes.UINT(), wintypes.UINT(16), (Holder * 16)(), wintypes.DWORD()
        said = said or rm.RmGetList(session, ctypes.byref(need), ctypes.byref(n), found, ctypes.byref(why))
        if said:
            return "not told (%d)" % said
        return ", ".join("%s (%d)" % (h.name, h.pid) for h in found[:n.value]) or "nobody any more"
    finally:
        rm.RmEndSession(session)


# ---- how editors save

def patiently(do, *what):
    """Windows refuses this while anybody has the file open. How often, and for how long?"""
    begun, refused, who = time.time(), 0, None
    while True:
        try:
            do(*what)
            break
        except PermissionError as e:
            refused += 1
            if time.time() - begun > 3:
                raise
            why, who = e, who or holders(what[-1] if os.path.exists(what[-1]) else what[0])
            time.sleep(0.01)
    if refused:
        print("   (%s was refused %d times, for %.2f s: %s; open in: %s)" % (do.__name__, refused, time.time() - begun, why, who))


def over(path, new):
    """Notepad, VS Code: emptied and written again"""
    with open(path, "wb") as f:
        f.write(new)


def swap(path, new):
    """a new file that takes the old one's place"""
    with open(path + ".tmp", "wb") as f:
        f.write(new)
    patiently(os.replace, path + ".tmp", path)


def vim(path, new):
    """vim: the old file gets another name, a new one is written, the old one goes"""
    patiently(os.rename, path, path + "~")
    with open(path, "wb") as f:
        f.write(new)
    patiently(os.remove, path + "~")


def slow(path, new):
    """in two halves, 30 ms apart"""
    with open(path, "wb") as f:
        f.write(new[:len(new) // 2])
        f.flush()
        time.sleep(0.03)
        f.write(new[len(new) // 2:])


def locked(path, new):
    """written by a program that lets nobody else read it for a second more"""
    h = KERNEL.CreateFileW(path, 0x40000000, 0, None, 2, 0x80, None)
    if h in (None, wintypes.HANDLE(-1).value):
        raise ctypes.WinError(ctypes.get_last_error())
    n = wintypes.DWORD()
    KERNEL.WriteFile(wintypes.HANDLE(h), new, len(new), ctypes.byref(n), None)
    KERNEL.FlushFileBuffers(wintypes.HANDLE(h))
    time.sleep(1)
    KERNEL.CloseHandle(h)


def crlf(path, new):
    """Notepad's `UTF-8 with BOM`, with Windows line endings"""
    over(path, b"\xef\xbb\xbf" + new.replace(b"\n", b"\r\n"))


def powershell(path, new):
    """Set-Content in Windows PowerShell"""
    over(path + ".new", new)
    subprocess.run(["powershell", "-NoProfile", "-Command", "Get-Content '%s.new' | Set-Content '%s'" % (path, path)], check=True)


# ---- the trials

def readme(program, text, name, patches):
    print("== the README's first song, %s" % name)
    folder = tempfile.mkdtemp(prefix="first song ")
    if patches:
        shutil.copytree("patches", os.path.join(folder, "patches"))
    song = os.path.join(folder, "first.song")
    over(song, text.encode())
    path = os.path.join(OUT, "watch-readme-%s.txt" % ("source" if patches else "alone"))
    log = open(path, "wb")
    app, w = start(program, folder, "first.song", log)
    try:
        if not w:
            print("   NO WINDOW, ended with %s" % app.poll())
            return False
        time.sleep(2.5)
        n = len(said(path))
        saved = time.time()
        over(song, text.replace("duck=0.5", "duck=0.9").encode())
        while len(said(path)) == n and time.time() - saved < WAIT:
            time.sleep(0.02)
        new = said(path)[n:]
        good = any("Plays from beat" in x for x in new)
        print("   %s: %.1f s after the save: %s" % ("ok" if good else "WRONG", time.time() - saved, " / ".join(new) or "nothing was said"))
        return close(app, w) and good
    finally:
        finish(app, log, path)


def saves(program, text):
    print("== a longer one, saved ten times")
    text = text.replace("(BD=x... SD=....x... HH=..x.)x8", "(BD=x... SD=....x... HH=..x.)x200")
    text = text.replace("riff riff riff+3 riff-2", " ".join(["riff riff riff+3 riff-2"] * 25))
    pad = "[A3 C4 E4]:8 [C4 E4 G4]:4 [G3 B3 D4]:4"
    text = text.replace(pad, " ".join([pad] * 25)).replace("track drums kit=909 vel=0.8", "track drums kit=909 vel=0.8 gain=0.9")
    text = text.replace("patch=sunbass duck=0.5", "patch=sunbass duck=0.5 gain=0.8")
    assert text.count("gain=") == 3 and text.count("x200") == 1, text
    soft = re.sub(r"gain=[\d.]+", "gain=0.02", text)
    trials = [
        (over, text.replace("vel=0.8", "vel=0.7"), True),
        (swap, text.replace("vel=0.8", "vel=0.75"), True),
        (vim, text.replace("riff-2", "riff-5"), True),
        (slow, text.replace("duck=0.5", "duck=0.8"), True),
        (locked, text.replace("bpm 122", "bpm 118"), True),
        (crlf, text.replace("bpm 122", "bpm 120"), True),
        (powershell, text.replace("vel=0.8", "vel=0.6"), True),
        (over, text.replace("track pad patch=aurora", "track pad patch=aurorra"), False),
        (over, soft, True),
        (over, text, True),
    ]
    folder = tempfile.mkdtemp(prefix="longer song ")
    shutil.copytree("patches", os.path.join(folder, "patches"))
    song = os.path.join(folder, "länger.song")
    over(song, text.encode())
    path = os.path.join(OUT, "watch-saves.txt")
    log = open(path, "wb")
    ears = Ears()
    app, w = start(program, folder, "länger.song", log)
    good = True
    try:
        if not w:
            print("   NO WINDOW, ended with %s" % app.poll())
            return False
        time.sleep(6)
        begun = time.time()
        plain = ears.levels(begun - 3, begun)
        loud = float(np.median(plain)) if len(plain) else 0.0
        if loud < 1e-3:
            print("   NOT TESTED, what the output plays: %s" % ("the recording is silent" if ears.stream else ears.why))
        else:
            print("   before the first save: longest silence %.2f s" % quiet(plain, 1e-4))
        for i, (how, new, right) in enumerate(trials):
            n, saved = len(said(path)), time.time()
            try:
                how(song, new.encode())
            except Exception:
                print("   WRONG %2d. %s: this script could not save\n%s" % (i + 1, how.__doc__, traceback.format_exc()), flush=True)
                good = False
                continue
            done = time.time()
            while len(said(path)) == n and time.time() - done < WAIT:
                time.sleep(0.02)
            time.sleep(0.2)
            answer, took = said(path)[n:], time.time() - 0.2 - done
            fits = any("Plays from beat" in x for x in answer) if right else any("plays on as it was" in x for x in answer)
            time.sleep(2.5)
            heard = ears.levels(saved, time.time())
            now = ears.levels(time.time() - 2, time.time())
            line = "%4.1f s after it" % took
            if loud >= 1e-3:
                level = 20 * np.log10(max(float(np.median(now)), 1e-6) / loud)
                still = quiet(heard, 1e-4)
                line += "; longest silence %.2f s, now %+.0f dB" % (still, level)
                fits = fits and still < 0.1 and ((level < -15) == (new is soft))
            print("   %s %2d. %s\n          %s: %s" % ("ok   " if fits else "WRONG", i + 1, how.__doc__, line, " / ".join(answer) or "nothing was said"), flush=True)
            good = good and fits
            if app.poll() is not None:
                print("   WRONG: it ended by itself with %s" % app.poll())
                return False
        # (the text stays the same, so Patina looks and reads but changes nothing)
        beside = os.path.join(folder, "beside.song")
        over(beside, text.encode())
        with open(beside, "rb") as f:
            print("   the ruler: a file this script has open itself is open in: %s" % holders(beside))
        for times, pause in [(300, 0.013), (150, 0.1)]:
            for what, target in [("the song that plays", song), ("one that nobody watches", beside)]:
                refused, who = 0, {}
                for i in range(times):
                    fresh = "%s.%d-%d" % (target, times, i)
                    over(fresh, text.encode())
                    try:
                        os.replace(fresh, target)
                    except PermissionError as e:
                        refused += 1
                        told = holders(target)
                        who[told] = who.get(told, 0) + 1
                    time.sleep(pause)
                print("   replaced %d times, every %d ms, %s: refused %d times %s" % (times, 1000 * pause, what, refused, who or ""), flush=True)
        if app.poll() is not None:
            print("   WRONG: it ended by itself with %s" % app.poll())
            return False
        print("   what was left in the folder: %s" % ", ".join(sorted(os.listdir(folder))))
        return close(app, w) and good
    finally:
        ears.close()
        finish(app, log, path)


class Both:
    """The terminal and a file."""
    def __init__(self, path):
        self.file, self.out = open(path, "w", encoding="utf-8"), sys.stdout

    def write(self, text):
        self.file.write(text)
        self.file.flush()
        self.out.write(text)

    def flush(self):
        self.out.flush()


def main():
    program = os.path.abspath(sys.argv[1])
    with open(sys.argv[2], encoding="utf-8") as f:
        text = re.search(r"```song\n(.*?)```", f.read(), re.S)[1]
    os.makedirs(OUT, exist_ok=True)
    sys.stdout = sys.stderr = Both(os.path.join(OUT, "watch-log.txt"))
    wider_screen()
    one = readme(program, text, "with the source's patches", True)
    # (known: no download has the patches; for the notes' words about it, so it doesn't count)
    readme(program, text, "with the download alone", False)
    two = saves(program, text)
    return 0 if one and two else 1


if __name__ == "__main__":
    try:
        code = main()
    except Exception:
        print(traceback.format_exc())
        code = 1
    sys.exit(code)

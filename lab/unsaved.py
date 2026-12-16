"""unsaved.py PATINA: the note page on Windows, with a real mouse and real keys.

A song with a vocal is opened with `song.song.unsaved` beside it, so its page begins
with an edit that isn't saved. The song has Windows line endings, and its folder has a
space and an umlaut in its name.

kill   the control: killed at once, nothing can be written
x      the window's X: the edit waits beside the song
altf4  the same with Alt+F4
save   the page is opened and Ctrl+S pressed: only `tune` lines may differ, nothing is left in the folder
held   the same while another program has the song open: the old file stays whole, the edit
       stays on the page, and once the file is free Ctrl+S saves it
"""
import ctypes
import math
import os
import struct
import subprocess
import sys
import tempfile
import time
import wave
from ctypes import wintypes

from PIL import ImageGrab

from eyes import OTHER, differ, middle

RATE = 44100
USER = ctypes.windll.user32
OUT = os.path.abspath("out")
SONG = ("# Lied für Öl\r\nbpm 120\r\n\r\ntrack lead  vocal=take.wav\t at=4  # die Stimme\r\n"
        "track keys piano=felt\r\nC4:1@0.6\tE4:1@0.6  G4:2@0.6   \r\n# Ende, ohne Zeilenende").encode()
EDIT = b"tune lead 1 pitch=B3\r\n"
EDITS = SONG.split(b"\r\n")[3] + b"\r\n" + EDIT


def sing(path):
    out = []
    for hz, secs in [(220.0, 0.8), (0.0, 0.3), (261.6, 0.8), (0.0, 0.3)]:
        for i in range(int(secs * RATE)):
            t = i / RATE
            fade = min(1.0, t / 0.02, (secs - t) / 0.02)
            x = sum(math.sin(math.tau * k * hz * t) / k for k in range(1, 13)) if hz else 0.0
            out.append(int(9000 * fade * x))
    with wave.open(path, "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(RATE)
        f.writeframes(struct.pack("<%dh" % len(out), *out))


def wider_screen():
    """1024 x 768 cuts the window off."""
    class Mode(ctypes.Structure):
        _fields_ = [("name", wintypes.WCHAR * 32), ("v", wintypes.WORD * 2), ("size", wintypes.WORD),
                    ("extra", wintypes.WORD), ("fields", wintypes.DWORD), ("place", wintypes.LONG * 4),
                    ("s", ctypes.c_short * 5), ("form", wintypes.WCHAR * 32), ("log", wintypes.WORD),
                    ("bits", wintypes.DWORD), ("width", wintypes.DWORD), ("height", wintypes.DWORD),
                    ("rest", wintypes.DWORD * 10)]
    best, mode, i = None, Mode(), 0
    mode.size = ctypes.sizeof(Mode)
    while USER.EnumDisplaySettingsW(None, i, ctypes.byref(mode)):
        if mode.width <= 1920 and mode.height <= 1200 and (best is None or mode.width * mode.height > best[0] * best[1]):
            best = (mode.width, mode.height)
        i += 1
    said = "no modes"
    if best:
        mode.width, mode.height, mode.fields = best[0], best[1], 0x180000
        said = "asked for %d x %d: %d" % (best[0], best[1], USER.ChangeDisplaySettingsW(ctypes.byref(mode), 0))
    time.sleep(2)
    print("screen: %s, now %s" % (said, ImageGrab.grab().size), flush=True)


def window_of(pid):
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(w, _):
        owner, title = wintypes.DWORD(), ctypes.create_unicode_buffer(200)
        USER.GetWindowThreadProcessId(w, ctypes.byref(owner))
        USER.GetWindowTextW(w, title, 200)
        if owner.value == pid and USER.IsWindowVisible(w) and title.value == "Patina":
            found.append(w)
        return True

    USER.EnumWindows(each, 0)
    return found[0] if found else None


def outside(w):
    r = wintypes.RECT()
    USER.GetWindowRect(w, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


def inside(w):
    r, p = wintypes.RECT(), wintypes.POINT(0, 0)
    USER.GetClientRect(w, ctypes.byref(r))
    USER.ClientToScreen(w, ctypes.byref(p))
    return p.x, p.y, p.x + r.right, p.y + r.bottom


def click(x, y):
    USER.SetCursorPos(int(x), int(y))
    time.sleep(0.3)
    USER.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.1)
    USER.mouse_event(4, 0, 0, 0, 0)


def keys(*codes):
    for up, order in [(0, codes), (2, codes[::-1])]:
        for code in order:
            USER.keybd_event(code, USER.MapVirtualKeyW(code, 0), up, 0)
            time.sleep(0.08)


def picture(w, name):
    ImageGrab.grab(bbox=inside(w)).save(os.path.join(OUT, name + ".png"))


def open_page(w):
    """Clicks along the top row, from the right, until most of the window is another picture."""
    left, top, right, _ = inside(w)
    USER.SetCursorPos(left + 60, top + 300)
    time.sleep(1)
    before = ImageGrab.grab(bbox=inside(w)).convert("L")
    for back in range(70, 480, 18):
        click(right - back, top + 24)
        time.sleep(0.7)
        now = ImageGrab.grab(bbox=inside(w)).convert("L")
        part = differ(middle(before), middle(now))
        if part > OTHER:
            print("       Tuner is %d from the right; %.0f %% of the window changed" % (back, 100 * part))
            return True
    return False


def attempt(program, how):
    folder = os.path.join(tempfile.mkdtemp(prefix="page-"), "Lied für Öl 1")
    os.mkdir(folder)
    song = os.path.join(folder, "song.song")
    beside = song + ".unsaved"
    sing(os.path.join(folder, "take.wav"))
    for path, data in [(song, SONG), (beside, EDITS)]:
        with open(path, "wb") as f:
            f.write(data)
        time.sleep(0.1)

    def get(path):
        with open(path, "rb") as f:
            return f.read()

    log = open(os.path.join(OUT, how + ".txt"), "wb")
    app = subprocess.Popen([program, "--play", song], cwd=folder, stdout=log, stderr=log)
    holder = None
    try:
        w, tries = None, 0
        while not w:
            if app.poll() is not None:
                return "NO RESULT: the app ended by itself with %s" % app.returncode
            tries += 1
            if tries > 60:
                return "NO RESULT: no window after a minute"
            time.sleep(1)
            w = window_of(app.pid)
        time.sleep(8)
        l, t, r, b = outside(w)
        USER.MoveWindow(w, 0, 0, r - l, b - t, True)
        USER.SetForegroundWindow(w)
        time.sleep(1)
        if not os.path.exists(beside):
            return "NO RESULT: the app took the edits away at the start"
        if how in ("kill", "x", "altf4"):
            os.remove(beside)
            time.sleep(2)
            if os.path.exists(beside):
                return "NO RESULT: the file came back while the window was open"
        else:
            if not open_page(w):
                picture(w, how + "-no-page")
                return "NO RESULT: the way to the page was not found"
            USER.SetCursorPos(inside(w)[0] + 60, inside(w)[1] + 24)
            time.sleep(1)
            picture(w, how + "-1-page")
            if how == "held":
                code = "import sys, time; f = open(sys.argv[1], 'rb'); print('held', flush=True); time.sleep(300)"
                holder = subprocess.Popen([sys.executable, "-c", code, song], stdout=subprocess.PIPE)
                holder.stdout.readline()
            keys(0x11, 0x53)
            time.sleep(3)
            picture(w, how + "-2-after-ctrl-s")
            if how == "held":
                if get(song) != SONG:
                    return "WRONG: the held song is not as it was: %r" % get(song)
                here = sorted(os.listdir(folder))
                print("       while it is held: the song is whole, in the folder %s" % here)
                if here != ["song.song", "song.song.unsaved", "take.wav"]:
                    return "WRONG: something else lies there"
                holder.kill()
                holder.wait()
                holder = None
                keys(0x11, 0x53)
                time.sleep(3)
                picture(w, "held-3-free-again")
            new = get(song)
            if new == SONG:
                return "WRONG: Ctrl+S saved nothing"
            if EDIT not in new:
                return "WRONG: the edit is not in the song: %r" % new
            rest = b"\n".join(x for x in new.split(b"\n") if not x.startswith(b"tune lead"))
            if rest != SONG or new.count(b"\n") != new.count(b"\r\n"):
                return "WRONG: more than the tune lines changed: %r" % new
        if how == "kill":
            app.kill()
        elif how == "altf4":
            USER.SetForegroundWindow(w)
            time.sleep(0.5)
            keys(0x12, 0x73)
        else:
            _, t, r, _ = outside(w)
            if r > ImageGrab.grab().size[0]:
                print("       (the X is off the screen: closed by the message it sends)")
                USER.PostMessageW(w, 0x112, 0xF060, 0)
            else:
                click(r - 28, t + 15)
        try:
            code = app.wait(timeout=20)
        except subprocess.TimeoutExpired:
            picture(w, how + "-still-there")
            return "NO RESULT: still running 20 s later"
    finally:
        if holder:
            holder.kill()
        if app.poll() is None:
            app.kill()
            app.wait()
        log.close()
    here = sorted(os.listdir(folder))
    print("       ended with %s, in the folder %s" % (code, here))
    if how != "kill" and code != 0:
        return "WRONG: it ended with %s" % code
    if how in ("save", "held"):
        return "ok: saved, only the tune line is new" if here == ["song.song", "take.wav"] else "WRONG: something is left behind"
    if get(song) != SONG:
        return "WRONG: the song itself was written"
    if how == "kill":
        return "ok: nothing there, as it must be" if here == ["song.song", "take.wav"] else "WRONG: a file after a kill"
    if here != ["song.song", "song.song.unsaved", "take.wav"]:
        return "WRONG: the edit is lost, or something else lies there"
    return "ok: the edit waits beside the song" if get(beside) == EDITS else "WRONG: it holds %r" % get(beside)


def main():
    program, bad = os.path.abspath(sys.argv[1]), False
    os.makedirs(OUT, exist_ok=True)
    wider_screen()
    for how in sys.argv[2:] or ["kill", "x", "altf4", "save", "held"]:
        said = attempt(program, how)
        print("%-6s %s" % (how, said), flush=True)
        if not said.startswith("ok"):
            bad = True
            with open(os.path.join(OUT, how + ".txt"), encoding="utf-8", errors="replace") as f:
                print("       the app said: " + f.read()[-1500:], flush=True)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()

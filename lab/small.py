"""small.py PATINA: the lens on a Windows screen of 1024 x 768. Where does it open, does it jump, how small does it get?"""
import ctypes
import os
import subprocess
import sys
import time
from ctypes import wintypes

from PIL import ImageGrab

from eyes import rest
from unsaved import OUT, USER, click, inside, outside, window_of


class Mode(ctypes.Structure):
    _fields_ = [("name", wintypes.WCHAR * 32), ("v", wintypes.WORD * 2), ("size", wintypes.WORD),
                ("extra", wintypes.WORD), ("fields", wintypes.DWORD), ("place", wintypes.LONG * 4),
                ("s", ctypes.c_short * 5), ("form", wintypes.WCHAR * 32), ("log", wintypes.WORD),
                ("bits", wintypes.DWORD), ("width", wintypes.DWORD), ("height", wintypes.DWORD),
                ("rest", wintypes.DWORD * 10)]


def seen(w):
    """Its frame as one sees it, without Windows' invisible border."""
    r = wintypes.RECT()
    ctypes.windll.dwmapi.DwmGetWindowAttribute(w, 9, ctypes.byref(r), ctypes.sizeof(r))
    return r.left, r.top, r.right, r.bottom


def main():
    os.makedirs(OUT, exist_ok=True)
    mode = Mode()
    mode.size = ctypes.sizeof(Mode)
    mode.width, mode.height, mode.fields = 1024, 768, 0x180000
    said = USER.ChangeDisplaySettingsW(ctypes.byref(mode), 0)
    time.sleep(3)
    free = wintypes.RECT()
    USER.SystemParametersInfoW(0x30, 0, ctypes.byref(free), 0)
    free = free.left, free.top, free.right, free.bottom
    print("screen: asked for 1024 x 768 (%s), is %s; free above the taskbar: %s" % (said, ImageGrab.grab().size, free))
    path = os.path.join(OUT, "small.txt")
    log = open(path, "wb")
    app = subprocess.Popen([os.path.abspath(sys.argv[1]), "--play", "songs/already-there.song"], stdout=log, stderr=log)
    start, w = time.time(), None
    while not w and time.time() - start < 60 and app.poll() is None:
        w = window_of(app.pid)
        time.sleep(0.002)
    if not w:
        print("NO WINDOW, ended with %s\n%s" % (app.poll(), rest(path)))
        sys.exit(1)
    came, places, shots = time.time(), [], []
    while time.time() - came < 4:
        now = outside(w), inside(w)
        if not places or places[-1][1:] != now:
            places.append((time.time() - came,) + now)
        # (a look at the screen takes a while, so only every tenth of a second)
        if len(shots) < 12 and time.time() - came > len(shots) * 0.1:
            shots.append((time.time() - came, ImageGrab.grab()))
    print("in view after %.1f s; its places (seconds, with border, inside):" % (came - start))
    for at, out, ins in places:
        print("   %.3f  %s  %s, inside %d x %d" % (at, out, ins, ins[2] - ins[0], ins[3] - ins[1]))
    for i, (at, shot) in enumerate(shots):
        shot.save(os.path.join(OUT, "small-start-%02d-%04d-ms.png" % (i, at * 1000)))
    time.sleep(4)
    frame = seen(w)
    over = max(free[0] - frame[0], free[1] - frame[1], frame[2] - free[2], frame[3] - free[3], 0)
    whole = over <= 1
    print("the frame one sees: %s; %s" % (frame, "%d pixels over the edge" % over))
    ImageGrab.grab().save(os.path.join(OUT, "small-screen.png"))
    ImageGrab.grab(bbox=inside(w)).save(os.path.join(OUT, "small-window.png"))
    # Its corner is dragged with the mouse, as by hand: only that asks the window how small it may be
    USER.MoveWindow(w, 0, 0, 1024, 700, True)
    time.sleep(2)
    _, _, r, b = outside(w)
    USER.SetCursorPos(r - 4, b - 4)
    time.sleep(0.5)
    USER.mouse_event(2, 0, 0, 0, 0)
    for i in range(1, 31):
        USER.SetCursorPos(int(r - 4 - (r - 300) * i / 30), int(b - 4 - (b - 200) * i / 30))
        USER.mouse_event(1, 0, 0, 0, 0)
        time.sleep(0.05)
    USER.mouse_event(4, 0, 0, 0, 0)
    time.sleep(4)
    l, t, r, b = inside(w)
    least = (r - l, b - t)
    print("its corner dragged to 300, 200: inside it stays %d x %d" % least)
    ImageGrab.grab(bbox=(l, t, r, b)).save(os.path.join(OUT, "small-least.png"))
    _, t, r, _ = outside(w)
    click(r - 28, t + 15)
    try:
        code = app.wait(timeout=25)
    except subprocess.TimeoutExpired:
        code = "still running after 25 s"
        app.kill()
        app.wait()
    log.close()
    print("closed: ended with %s\n%s" % (code, rest(path)), flush=True)
    sys.exit(0 if code == 0 and whole and least == (1000, 624) else 1)


main()

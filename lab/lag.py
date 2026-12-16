"""lag.py: does the window keep up when Windows draws in software, does the sound hold, and does the program end well?

    python lab/lag.py PATINA NAME [VARIABLE=1 ...]

Opens a song with a vocal, leaves it alone (how much computing?), clicks Tuner and then the way back,
times both by the picture on the screen, closes the window by its X and says how the program ended.
The program itself writes when each picture was begun and done, and how often the sound output had run dry.
PLAIN=song.song or PLAIN= (no song at all): only open, leave alone, close.
OPEN=x CLOSE=x: where to click, from the left (else one button, 179 from the right).
SECS=n: how long it is left alone (10). CONTROL=1: as long again minimized, so that nothing is drawn.
Its own exit code is 1 when the program did not end with 0.
"""
import os
import subprocess
import sys
import tempfile
import time

import psutil
from PIL import ImageGrab

from eyes import pictures, rest, sound, until_other
from unsaved import OUT, USER, click, inside, outside, picture, sing, wider_screen, window_of

SONG = "bpm 120\n\ntrack lead vocal=take.wav at=4\ntrack keys piano=felt\n" + "C4:1@0.6 E4:1@0.6 G4:2@0.6\n" * 60


def main():
    program, name, extra = os.path.abspath(sys.argv[1]), sys.argv[2], sys.argv[3:]
    os.makedirs(OUT, exist_ok=True)
    wider_screen()
    folder = tempfile.mkdtemp(prefix="lag-")
    song = os.path.join(folder, "song.song")
    sing(os.path.join(folder, "take.wav"))
    with open(song, "w", newline="") as f:
        f.write(SONG)
    path = os.path.join(OUT, "lag-" + name + ".txt")
    log = open(path, "wb")
    extra = dict(x.split("=") for x in extra)
    plain = extra.pop("PLAIN", None)
    there, back = int(extra.pop("OPEN", 0)), int(extra.pop("CLOSE", 0))
    control, secs = extra.pop("CONTROL", None), int(extra.pop("SECS", 10))
    if plain is not None:
        song, folder = plain, os.getcwd()
    call = [program] + (["--play", song] if song else [])
    app = subprocess.Popen(call, cwd=folder, stdout=log, stderr=log, env=dict(os.environ, **extra))
    w, tries = None, 0
    while not w and tries < 60 and app.poll() is None:
        time.sleep(1)
        tries += 1
        w = window_of(app.pid)
    if not w:
        print("== %s: NO WINDOW, ended with %s\n%s" % (name, app.poll(), rest(path)))
        sys.exit(1)
    time.sleep(6)
    l, t, r, b = outside(w)
    USER.MoveWindow(w, 0, 0, r - l, b - t, True)
    USER.SetForegroundWindow(w)
    USER.SetCursorPos(1900, 1000)
    time.sleep(3)
    ps = psutil.Process(app.pid)

    def size():
        return os.path.getsize(path)

    def cores(one):
        return (sum(ps.cpu_times()[:2]) - one) / secs

    def to(at):
        left, top, right, _ = inside(w)
        return lambda: click(left + at if at else right - 179, top + 24)

    def look():
        return ImageGrab.grab(bbox=inside(w))

    print("== %s" % name)
    begin, one = size(), sum(ps.cpu_times()[:2])
    time.sleep(secs)
    print("   left alone: %.2f cores; %s\n      %s" % (cores(one), pictures(path, begin, size()), sound(path, begin, size())))
    if plain is None:
        print("   Tuner opens after " + until_other(look, to(there)))
        picture(w, "lag-" + name + "-page")
        print("   and closes after " + until_other(look, to(back)))
    picture(w, "lag-" + name + "-knobs")
    if control:
        # (the first line of the log after it is back holds the numbers of the whole time)
        begin, one = max(0, size() - 400), sum(ps.cpu_times()[:2])
        USER.ShowWindow(w, 6)
        time.sleep(secs)
        used = cores(one)
        USER.ShowWindow(w, 9)
        time.sleep(0.5)
        print("   minimized: %.2f cores\n      %s" % (used, sound(path, begin, size())))
        time.sleep(1.5)
    _, t, r, _ = outside(w)
    start = time.time()
    click(r - 28, t + 15)
    try:
        code = app.wait(timeout=25)
    except subprocess.TimeoutExpired:
        code = "still running after 25 s"
        app.kill()
        app.wait()
    took = time.time() - start
    log.close()
    print("   closed: ended with %s after %.1f s%s" % (code, took, "" if code == 0 else "   <-- NOT WELL"))
    print("   from beginning to end: %s\n      %s" % (pictures(path), sound(path)))
    print(rest(path), flush=True)
    sys.exit(0 if code == 0 else 1)


main()

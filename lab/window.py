"""window.py FOLDER: the line of the notes on Windows as it stands there, with its window and the sound output (a virtual
cable, recorded at its other end). In FOLDER are the unpacked app and first.song."""
import os
import subprocess
import sys
import time

import numpy as np

from unsaved import OUT, picture, wider_screen, window_of
from watch import Ears, close, finish, quiet

os.makedirs(OUT, exist_ok=True)
wider_screen()
ears = Ears()
folder = os.path.abspath(sys.argv[1])
log = open(os.path.join(OUT, "window.txt"), "wb")
app = subprocess.Popen([os.path.join(folder, "patina.exe"), "--play", "first.song"], cwd=folder, stdout=log, stderr=log)
begun, w = time.time(), None
while not w and time.time() - begun < 60 and app.poll() is None:
    time.sleep(0.05)
    w = window_of(app.pid)
good = bool(w)
print("window after %.1f s" % (time.time() - begun) if w else "WRONG: no window")
if w:
    time.sleep(8)
    picture(w, "first-song")
    time.sleep(12)
    x = ears.levels(begun, time.time())
    loud = np.flatnonzero(x > 0.01)
    if ears.stream is None or not len(loud):
        print("WRONG: nothing heard (%s)" % ears.why)
        good = False
    else:
        music = x[loud[0]:loud[0] + 750]
        print("sound from %.1f s on, loudest %.3f, longest gap in the song's 7.5 s: %.2f s" % (loud[0] / 100, music.max(), quiet(music, 0.003)))
        good = music.max() < 1.0 and quiet(music, 0.003) < 0.5
    good = close(app, w) and good
ears.close()
finish(app, log, os.path.join(OUT, "window.txt"))
print("THE WINDOW PLAYS IT" if good else "WRONG")
sys.exit(not good)

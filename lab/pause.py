"""pause.py OUT PROGRAM: lab only. Two fresh starts: does the first key with Cmd make the window stand still, whichever it is? And do
Cmd-H and Cmd-Q still do what they do in every program for the Mac?"""
import os
import shutil
import subprocess
import sys
import time

from stage import Stage, Z, events

OUT, PROGRAM = sys.argv[1:3]
LAB = os.path.dirname(os.path.abspath(__file__))
K, H, Q = 40, 4, 12  # (Cmd-K does nothing in Patina)


def hide_and_quit(s):
    me = "(first process whose unix id is %d)" % s.app.pid
    menu = "name of every menu item of menu 1 of menu bar item 2 of menu bar 1 of " + me
    print("the program's menu: %s" % events("get " + menu), flush=True)
    s.hand("key", H, "cmd")
    s.hand.rest(1)
    print("Cmd-H: is the program visible? %s" % events("get visible of %s" % me), flush=True)
    events("set visible of %s to true" % me)
    events("set frontmost of %s to true" % me)
    s.hand.rest(1)
    print("shown again: visible %s, in front %s, the window %s" % tuple(
        events("get %s of %s" % (what, me)) for what in ("visible", "frontmost", "size of window 1")), flush=True)
    print("its menu now: %s" % events("get " + menu), flush=True)
    s.play_from(0)
    s.hand.rest(1)
    s.command("Cmd-K, after it was hidden", K)
    s.space()
    s.hand.rest(0.5)
    at = time.monotonic()
    s.hand("key", Q, "cmd")
    try:
        code = s.app.wait(5)
        print("Cmd-Q: the program has ended by itself after %.1f s, with %s" % (time.monotonic() - at, code), flush=True)
    except subprocess.TimeoutExpired:
        print("Cmd-Q: STILL RUNNING after 5 s", flush=True)


for name, keys in (("k-first", (("Cmd-K, the first", K), ("then Cmd-Z", Z))), ("z-first", (("Cmd-Z, the first", Z), ("Cmd-Z again", Z)))):
    out = os.path.join(OUT, name)
    os.makedirs(out)
    shutil.copy(os.path.join(OUT, "puppet"), out)
    song = os.path.join(out, "hold-still.song")
    shutil.copy(os.path.join(LAB, "hold-still.song"), song)
    print("-- a fresh start:", name, flush=True)
    s = Stage(out, PROGRAM, song)
    if s.eyes.until(lambda e: e.band("still"), 20, "the song in the window"):
        s.commands(*keys)
        hide_and_quit(s)
    if s.app.poll() is None:
        s.app.terminate()
        s.app.wait(10)

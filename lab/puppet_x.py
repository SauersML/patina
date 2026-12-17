#!/usr/bin/env python3
"""puppet_x.py: lab only. puppet.swift's hand for a Linux screen (XTest): the same commands, the same answers, the same ways."""
import ctypes
import math
import random
import sys
import time

X, T = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6")
P, I, U, L = ctypes.c_void_p, ctypes.c_int, ctypes.c_uint, ctypes.c_ulong
for lib, name, gives, takes in [
    (X, "XOpenDisplay", P, [ctypes.c_char_p]), (X, "XFlush", I, [P]), (X, "XKeysymToKeycode", ctypes.c_ubyte, [P, L]),
    (X, "XDisplayWidth", I, [P, I]), (X, "XDisplayHeight", I, [P, I]),
    (T, "XTestFakeMotionEvent", I, [P, I, I, I, L]), (T, "XTestFakeButtonEvent", I, [P, U, I, L]),
    (T, "XTestFakeKeyEvent", I, [P, U, I, L]),
]:
    f = getattr(lib, name)
    f.restype, f.argtypes = gives, takes
D = X.XOpenDisplay(None)
if not D:
    sys.exit("no screen")
# The Mac's key codes that the stage uses: space, z, Enter, Escape, plus and minus
KEYS = {49: 0x20, 6: ord("z"), 36: 0xFF0D, 53: 0xFF1B, 24: ord("="), 27: ord("-")}
CONTROL, SHIFT = 0xFFE3, 0xFFE1
at = [0.0, 0.0]
now = time.monotonic


def until(t):
    if t > now():
        time.sleep(t - now())


def place(x, y):
    at[:] = x, y
    T.XTestFakeMotionEvent(D, -1, round(x), round(y), 0)
    X.XFlush(D)


def glide(x, y, secs, bow):
    (ax, ay), begun = at, now()
    dx, dy = x - ax, y - ay
    steps = max(int(secs * 120), 1)
    for i in range(1, steps + 1):
        t = i / steps
        s = t * t * t * (10 - 15 * t + 6 * t * t)
        side = bow * math.sin(math.pi * s)
        until(begun + secs * t)
        place(ax + s * dx - side * dy, ay + s * dy + side * dx)


def go(x, y, secs):
    dx, dy = x - at[0], y - at[1]
    far = math.hypot(dx, dy)
    bow = random.uniform(0.03, 0.08) * random.choice((1, -1))
    if far <= 60:
        return glide(x, y, secs, bow)
    past, aside = min(0.035 * far, 12) * random.uniform(0.5, 1), min(0.02 * far, 7) * random.uniform(-1, 1)
    ux, uy = dx / far, dy / far
    glide(x + past * ux - aside * uy, y + past * uy + aside * ux, 0.78 * secs, bow)
    time.sleep(0.03)
    glide(x, y, 0.22 * secs, 0)


def button(which, down):
    T.XTestFakeButtonEvent(D, which, down, 0)
    X.XFlush(D)


def key(sym, down):
    T.XTestFakeKeyEvent(D, X.XKeysymToKeycode(D, sym), down, 0)
    X.XFlush(D)


def strike(sym, hold, *with_):
    for one in with_:
        key(one, 1)
    key(sym, 1)
    time.sleep(hold)
    key(sym, 0)
    for one in with_:
        key(one, 0)


for line in sys.stdin:
    what, *rest = line.split() or [""]
    n = []
    for word in rest:
        try:
            n.append(float(word))
        except ValueError:
            pass
    if what == "go":
        go(*n)
    elif what == "pull":
        glide(*n, random.uniform(-0.03, 0.03))
    elif what in ("down", "up"):
        button(1, what == "down")
    elif what == "wheel":
        # (the window hears each of these twice)
        count, begun = max(round(abs(n[0]) / 2), 1), now()
        for i in range(count):
            until(begun + n[1] * (0.5 + math.asin(2 * (i + 0.5) / count - 1) / math.pi))
            for down in (1, 0):
                button(5 if n[0] < 0 else 4, down)
        until(begun + n[1])
    elif what == "key":
        strike(KEYS[int(n[0])], 0.07, *[CONTROL] * ("cmd" in rest), *[SHIFT] * ("shift" in rest))
    elif what == "type":
        text = line.rstrip("\n").split(" ", 2)[2]
        for letter in text:
            strike(ord(letter), 0.04, *[SHIFT] * letter.isupper())
            time.sleep(max(n[0] / len(text) * random.uniform(0.5, 1.5) - 0.04, 0))
    elif what == "until":
        until(n[0])
    elif what == "rest":
        time.sleep(n[0])
    elif what == "where":
        print("at", *at)
    elif what == "screen":
        size = X.XDisplayWidth(D, 0), X.XDisplayHeight(D, 0)
        print("screen", *size, *size, 60)
    elif what == "mode":
        print("NO other modes here")
    else:
        print("WHAT?", line.strip())
    print("ok", now(), flush=True)

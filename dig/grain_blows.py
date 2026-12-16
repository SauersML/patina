"""grain_blows.py SONG EVENTS.json BEFORE.wav AFTER.wav LABEL [TRACK]     every blow on a plate from 3.5 to 104.5 s, before and after
grain_blows.py try                                                      the same on made-up sound whose answers are known
Per blow: the loudest 50 ms in the second after it (rms of both sides, in steps of 1 ms) and each octave from 63 Hz to 16 kHz over that second.
The bar (maestro, set before anybody looked, for 80 s on; golden-ears wants it from 3.5 s): every blow stays within 1 dB in both. An octave more than 60 dB under its own second is printed in
brackets and counted apart: there is nothing to hear in it. Exit code 0 if it was measured, whatever the verdict."""
import json
import math
import re
import sys

import numpy as np

RATE, FROM, TO, BAR, FLOOR = 48000, 3.5, 104.5, 1.0, 60.0
OCTAVES = [63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]


def db(power):
    return 10 * math.log10(max(float(power), 1e-30))


def wav(path):
    data = open(path, "rb").read()
    if data[:4] != b"RIFF" or data[8:12] != b"WAVE" or int.from_bytes(data[24:28], "little") != RATE or int.from_bytes(data[34:36], "little") != 32:
        sys.exit(f"DID NOT RUN: {path} isn't a 32-bit file at {RATE} Hz")
    x = np.frombuffer(data[44:], dtype="<f4").astype(np.float64).reshape(-1, 2)
    if not np.isfinite(x).all() or not x.any():
        sys.exit(f"DID NOT RUN: {path} is silent or broken")
    return x


def second(x, at):
    """The loudest 50 ms in dBFS and the octaves' levels in dBFS, over the second from `at`."""
    a = round(at * RATE)
    y = x[a:a + RATE]
    if len(y) < RATE:
        sys.exit(f"DID NOT RUN: no whole second after {at}")
    run = np.concatenate([[0.0], np.cumsum((y * y).mean(axis=1))])
    wide, step = RATE // 20, RATE // 1000
    loudest = ((run[wide:] - run[:-wide]) / wide)[::step].max()
    power = (np.abs(np.fft.rfft(y, axis=0)) ** 2).mean(axis=1) * 2 / RATE ** 2
    hz = np.fft.rfftfreq(RATE, 1 / RATE)
    return db(loudest), [db(power[(hz >= f / 2 ** 0.5) & (hz < f * 2 ** 0.5)].sum()) for f in OCTAVES]


def table(before, after, blows, label):
    if before.shape != after.shape:
        sys.exit(f"DID NOT RUN: {before.shape} and {after.shape} samples")
    apart = ((after - before) ** 2).mean(axis=1)
    run = np.concatenate([[0.0], np.cumsum(apart)])
    wide = (run[RATE // 20:] - run[:-RATE // 20]) / (RATE // 20)
    print(f"=== {label}: {len(blows)} blows. Sample against sample the loudest 50 ms of the difference lie at {wide.argmax() / RATE:.2f} s, "
          f"{db(wide.max()) - db((before ** 2).mean()):+.1f} dB against the whole file's rms")
    rows, faint = [], 0
    for t, track, note, vel in blows:
        (l0, o0), (l1, o1) = second(before, t), second(after, t)
        whole = max(db(sum(10 ** (v / 10) for v in o)) for o in (o0, o1))
        counts = [max(p, q) > whole - FLOOR for p, q in zip(o0, o1)]
        far = [abs(q - p) for p, q, c in zip(o0, o1, counts) if c]
        faint += any(abs(q - p) > BAR for p, q, c in zip(o0, o1, counts) if not c)
        cells = " ".join((f"{q - p:+.1f}" if c else f"({q - p:+.1f})") for p, q, c in zip(o0, o1, counts))
        rows.append((abs(l1 - l0) > BAR, max(far) > BAR, max(far + [abs(l1 - l0)]), t, ' '.join(f'{q:.1f}' for q in o1), ' '.join(f'{p:.1f}' for p in o0),
                     f"{t:8.3f} {track:8} note {note:3} vel {vel:.2f} | {l0:6.1f} -> {l1:6.1f} dB, {l1 - l0:+.1f} | {cells} | {' '.join(f'{p:.0f}' for p in o0)}"))
    loud, octave = sum(r[0] for r in rows), sum(r[1] for r in rows)
    print(f"    over {BAR:.0f} dB: {loud} blows in their loudest 50 ms, {octave} in an octave, {sum(r[0] or r[1] for r in rows)} in either; "
          f"furthest {max(r[2] for r in rows):.1f} dB; {faint} blows only or also in an octave with nothing to hear")
    late = [r for r in rows if r[3] >= 80]
    print(f"    from 80 s on: {sum(r[0] or r[1] for r in late)} of {len(late)} blows over it")
    print(f"    THE BAR IS {'MET' if not loud + octave else 'NOT MET'}")
    print(f"    time, track, note, velocity | loudest 50 ms before -> after | change in the octaves {' '.join(map(str, OCTAVES))} Hz, dB | the octaves before, dBFS")
    for r in rows:
        print("  " + ("* " if r[0] or r[1] else "  ") + r[-1])
        if r[0] or r[1]:
            print(f"        octaves before {r[5]}\n        octaves after  {r[4]}")
    return rows


def blows_of(song, events):
    text = open(song, encoding="utf-8").read()
    struck = {m[1] for m in re.finditer(r"^track (\S+) (.*)$", text, re.M) if re.search(r"\bplate\b", m[2]) and "plt_excite=" not in m[2]}
    score = json.load(open(events, encoding="utf-8"))
    name = {ch: n for n, ch in score["tracks"].items()}
    found = [(e["t"], name[e["ch"]], e["note"], e["vel"]) for e in score["events"]
             if e["type"] == "on" and name.get(e["ch"]) in struck and FROM <= e["t"] < TO]
    if not found:
        sys.exit(f"DID NOT RUN: no blows; plates {sorted(struck)}")
    return found


def attempt():
    global FROM, TO
    FROM, TO = 0.0, 4.0
    t = np.arange(6 * RATE) / RATE
    rng = np.random.default_rng(1)

    def sound(phases, louder):
        x = np.zeros((len(t), 2))
        for f, p in zip(OCTAVES, phases):
            gain = np.where(t >= 2.5, 1.25 if louder and f == 1000 else 1.0, 1.0)
            x[:, 0] += 0.02 * gain * np.sin(2 * np.pi * f * t + p)
        x[:, 1] = x[:, 0]
        return x

    blows = [(1.0, "a", 60, 0.5), (2.5, "b", 61, 0.5)]
    one = sound(rng.uniform(0, 6, 9), False)
    p = rng.uniform(0, 6, 9)
    checks = []
    same = table(one, one.copy(), blows, "try: the same")
    checks.append(("the same stays the same", all(r[2] == 0 for r in same)))
    shifted = table(one, sound(p, False), blows, "try: other phases")
    checks.append(("other phases alone meet the bar", not any(r[0] or r[1] for r in shifted)))
    louder = table(sound(p, False), sound(p, True), blows, "try: 1 kHz 1.94 dB louder from the second blow on")
    checks.append(("only the second blow, only by its octave", [r[:2] for r in louder] == [(False, False), (False, True)] and abs(louder[1][2] - 1.94) < 0.05))
    all_louder = table(one, one * 2 ** 0.5, blows, "try: everything 3 dB louder")
    checks.append(("3 dB show in both", all(r[0] and r[1] and abs(r[2] - 3.01) < 0.05 for r in all_louder)))
    level = second(one, 1.0)[1]
    checks.append(("a sine of 0.02 is at -37 dBFS", all(abs(v + 36.99) < 0.05 for v in level)))
    for what, good in checks:
        print("  try:", what, "yes" if good else "NO")
    if not all(good for _, good in checks):
        sys.exit("DID NOT RUN: the reader is wrong")


if sys.argv[1:] == ["try"]:
    attempt()
else:
    blows = blows_of(sys.argv[1], sys.argv[2])
    if len(sys.argv) > 6:
        blows = [b for b in blows if b[1] == sys.argv[6]]
    table(wav(sys.argv[3]), wav(sys.argv[4]), blows, sys.argv[5])

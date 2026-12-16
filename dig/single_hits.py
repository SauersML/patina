"""single_hits.py CPUS WORK BEFORE AFTER: every plate struck once, from rest, today and with the mallet's repair, and what plt_hard does to a whole track.
A plate that still stretches from the note before has no late start, so a second blow on the same key would hide what is to be heard: each
blow in the pair has a plate of its own, and the script stops with an error if the pair doesn't show what the notes alone show.
Writes WORK/pairs/single-1.wav and single-2.wav, both turned by the same amount so that their own loudness stays, with KEY.txt."""
import concurrent.futures as cf
import os
import random
import subprocess
import sys

import numpy as np

from highpass_bands import RATE, compare, load, look, loudness, write

cpus, work = int(sys.argv[1]), os.path.abspath(sys.argv[2])
builds = {"today": os.path.abspath(sys.argv[3]), "repaired": os.path.abspath(sys.argv[4])}
LOW = 0.25  # (well below anything the master would hold back)
HEAD = "bpm 60\ntail 2.5\nautomate reverb_wet\n0\n\n"
NOTES, VELS = ("A2", "C4", "A4", "A5"), (0.3, 0.8)
TURNS = {0.35: (0.35, 0.4, 0.45, 0.5, 0.6), 0.5: (0.5, 0.55, 0.6, 0.7, 0.8)}  # a track's hardness today: what to turn it to
BLOWS = [("A2", 0.35), ("C4", 0.35), ("A4", 0.35), ("A5", 0.5)]
EACH = 2.0  # seconds from blow to blow
db = lambda x: 20 * np.log10(max(float(x), 1e-9))


def bounce(build, name, text):
    out = f"{work}/hits/{name}-{build}.wav"
    if not os.path.exists(out):
        song = out[:-4] + ".song"
        open(song, "w").write(text)
        r = subprocess.run([builds[build], song, out[:-4] + ".part.wav", "--no-normalize", "--threads", "1"], capture_output=True, text=True, errors="replace")
        if r.returncode or not os.path.exists(out[:-4] + ".part.wav"):
            raise RuntimeError(f"{name} {build}: {(r.stderr.strip().splitlines() or ['no word'])[-1][:200]}")
        os.replace(out[:-4] + ".part.wav", out)
    x = np.array(load(out), float)
    if not np.isfinite(x).all() or np.abs(x).max() < 1e-5:
        raise RuntimeError(f"{name} {build}: silent or broken")
    return x


def hit(build, note, hard, vel):
    """One note: its peak in the first half second, and its spectrum."""
    x = bounce(build, f"{note}-{hard}-{vel}", f"{HEAD}track gong plate plt_hard={hard} gain={LOW}\n{note}:1.5@{vel}\n")
    return db(np.abs(x[:RATE // 2]).max()), look(x)


def against(a, b):
    """b against a: peak, loudness, and what differs in tone once equally loud."""
    c = compare(a[1], b[1])
    return b[0] - a[0], c["louder"], c["thirds"], c["most"]


def track(name, hard, blows):
    """A track whose blows fall on these places of the row, each on another key."""
    row = [f"{blows[i][0]}:1.5@{blows[i][1]} R:{EACH - 1.5}" if i in blows else f"R:{EACH}" for i in range(2 * len(BLOWS))]
    return f"track {name} plate plt_hard={hard} gain={LOW}\n{' '.join(row)}\n\n"


def main():
    for d in ("hits", "pairs"):
        os.makedirs(f"{work}/{d}", exist_ok=True)
    jobs = [("today", n, h, v) for n in NOTES for h in TURNS for v in (*VELS, 0.79)]
    jobs += [("repaired", n, h, v) for n in NOTES for h in sorted({t for ts in TURNS.values() for t in ts}) for v in VELS]
    with cf.ProcessPoolExecutor(cpus) as pool:
        got = dict(zip(jobs, pool.map(hit, *zip(*jobs))))
    say = lambda r: f"peak {r[0]:+.1f} dB, by ear {r[1]:+.1f} dB, tone {r[2]:.2f} / {r[3]:.1f} dB"
    for old, turns in TURNS.items():
        print(f"=== a track at plt_hard={old} today, repaired and turned: against today's own notes (tone: thirds of an octave once equally loud, average / largest twentieth)")
        for n in NOTES:
            print(f"{n}: today's own blow at velocity 0.79 against 0.8: {say(against(got['today', n, old, 0.8], got['today', n, old, 0.79]))}")
            for v in VELS:
                for t in turns:
                    print(f"  velocity {v}, plt_hard={t}: {say(against(got['today', n, old, v], got['repaired', n, t, v]))}")
    # the pair: soft then hard on each key, the soft and the hard ones on tracks of their own, so that every plate is at rest
    text = HEAD
    for name, hard, vel in [("gong", 0.35, 0), ("bell", 0.35, 1), ("dish", 0.5, 0), ("tray", 0.5, 1)]:
        text += track(name, hard, {2 * i + vel: (n, VELS[vel]) for i, (n, h) in enumerate(BLOWS) if h == hard})
    a, b = bounce("today", "pair", text), bounce("repaired", "pair", text)
    n = min(len(a), len(b), int((2 * len(BLOWS) * EACH + 0.5) * RATE))
    turn = 0.89 / max(np.abs(a).max(), np.abs(b).max())
    fade = np.minimum(1, np.arange(n)[::-1] / 4800)[:, None]
    order = [("today", a), ("repaired", b)]
    random.SystemRandom().shuffle(order)
    for i, (_, x) in enumerate(order, 1):
        write(f"{work}/pairs/single-{i}.wav", x[:n] * fade * turn)
    key = (f"single: 1 is {order[0][0]}, 2 is {order[1][0]}. Both turned by {db(turn):+.1f} dB, their own loudness is left as it is: today {loudness(look(a)[1]):.1f}, repaired {loudness(look(b)[1]):.1f} LUFS before.\n"
           f"Every {EACH:g} s a blow on a plate at rest, soft (velocity 0.3) then hard (0.8): A2, C4, A4 with the default mallet, A5 with plt_hard=0.5.\n")
    open(f"{work}/pairs/KEY.txt", "w").write(key)
    print("=== the pair\n" + key)
    bad = 0
    for i in range(2 * len(BLOWS)):
        (note, hard), vel = BLOWS[i // 2], VELS[i % 2]
        x, y = (np.abs(z[int(EACH * i * RATE):int((EACH * i + 0.5) * RATE)]).max() for z in (a, b))
        pair, alone = db(y) - db(x), got["repaired", note, hard, vel][0] - got["today", note, hard, vel][0]
        # (a soft blow may lie under the end of the hard one before it)
        off = i % 2 and abs(pair - alone) > 1.5
        bad += bool(off)
        print(f"  {note} {'hard' if i % 2 else 'soft'}: {pair:+.1f} dB of peak in the pair, {alone:+.1f} alone{'   NOT THE SAME' if off else ''}")
    if bad:
        sys.exit("the pair doesn't show what the notes alone show: it is not for a listener")


if __name__ == "__main__":
    main()

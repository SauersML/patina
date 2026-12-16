"""hits.py CPUS WORK BEFORE AFTER: single hits on a plate, today and with the mallet's repair, and which knob makes the default A4 loud again.
Writes WORK/pairs/hits-1.wav and hits-2.wav, both turned by the same amount so that their own loudness stays, with KEY.txt."""
import concurrent.futures as cf
import itertools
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
HARD, BLOOM, VEL = (0.2, 0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.6, 0.7), (0.5, 0.75, 1.0, 1.25, 1.5, 2.0), (0.8, 0.9, 1.0)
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


def hit(build, note, hard, bloom, vel):
    """One note: its peak in the first half second, and its spectrum."""
    x = bounce(build, f"{note}-{hard}-{bloom}-{vel}", f"{HEAD}track gong plate plt_hard={hard} plt_bloom={bloom} gain={LOW}\n{note}:1.5@{vel}\n")
    return db(np.abs(x[:RATE // 2]).max()), look(x)


def against(a, b):
    """What b needs to be as loud as a, by peak and by ear, and what then still differs in tone."""
    c = compare(a[1], b[1])
    return a[0] - b[0], -c["louder"], c["thirds"], c["most"]


def main():
    for d in ("hits", "pairs"):
        os.makedirs(f"{work}/{d}", exist_ok=True)
    notes = [(n, h, 1.0, v) for n in ("A2", "C4", "A4", "A5") for h in (0.35, 0.5) for v in (0.3, 0.8)]
    grid = [("A4", h, b, v) for h, b, v in itertools.product(HARD, BLOOM, VEL)]
    jobs = [("today", *n) for n in notes] + [("repaired", *n) for n in notes + grid] + [("today", "A4", 0.35, 1.0, 0.79)]
    jobs = list(dict.fromkeys(jobs))
    with cf.ProcessPoolExecutor(cpus) as pool:
        got = dict(zip(jobs, pool.map(hit, *zip(*jobs))))
    print("=== with only the fader: gain for the same peak, gain for the same loudness, and what then differs in tone (thirds of an octave, average / largest twentieth)")
    for n in notes:
        p, l, t, m = against(got["today", *n], got["repaired", *n])
        print(f"{n[0]} hardness {n[1]} velocity {n[3]}: {p:+.1f} dB (gain={10 ** (p / 20):.2f}), {l:+.1f} dB (gain={10 ** (l / 20):.2f}); tone {t:.2f} / {m:.1f} dB")
    aim = got["today", "A4", 0.35, 1.0, 0.8]
    y = against(aim, got["today", "A4", 0.35, 1.0, 0.79])
    print(f"a yardstick: today's A4 at velocity 0.79 against 0.8: {y[1]:+.1f} dB; tone {y[2]:.2f} / {y[3]:.1f} dB")
    print("=== the default A4 (0.35, velocity 0.8) with other knobs, the nearest in tone first; it can have 12 dB of gain")
    table = sorted((against(aim, got["repaired", *g]), g) for g in grid)
    table.sort(key=lambda r: r[0][2])
    reach = [r for r in table if max(r[0][:2]) <= 12]
    for title, pick in [("any knob", reach[:6]), ("hardness alone", [r for r in reach if r[1][2:] == (1.0, 0.8)][:3]), ("plt_bloom alone", [r for r in reach if r[1][1] == 0.35 and r[1][3] == 0.8][:3]),
                        ("no gain needed (within 1 dB by ear)", [r for r in reach if abs(r[0][1]) <= 1][:4]), ("nothing but gain", [r for r in table if r[1] == ("A4", 0.35, 1.0, 0.8)])]:
        print(f"{title}:" + ("" if pick else " none"))
        for (p, l, t, m), g in pick:
            print(f"  plt_hard={g[1]} plt_bloom={g[2]} velocity {g[3]}: gain {p:+.1f} dB by peak, {l:+.1f} dB by ear; tone {t:.2f} / {m:.1f} dB")
    # the pair: soft then hard on each, A5 with the harder mallet, where the change is largest
    text = HEAD + f"track gong plate gain={LOW}\nA2:1.8@0.3 A2:1.8@0.8 C4:1.8@0.3 C4:1.8@0.8 A4:1.8@0.3 A4:1.8@0.8 R:3.6\n" \
                  f"track bright plate plt_hard=0.5 gain={LOW}\nR:10.8 A5:1.8@0.3 A5:1.8@0.8\n"
    a, b = bounce("today", "pair", text), bounce("repaired", "pair", text)
    n = min(len(a), len(b), int(15.4 * RATE))
    turn = 0.89 / max(np.abs(a).max(), np.abs(b).max())
    fade = np.minimum(1, np.arange(n)[::-1] / 4800)[:, None]
    order = [("today", a), ("repaired", b)]
    random.SystemRandom().shuffle(order)
    for i, (_, x) in enumerate(order, 1):
        write(f"{work}/pairs/hits-{i}.wav", x[:n] * fade * turn)
    key = (f"hits: 1 is {order[0][0]}, 2 is {order[1][0]}. Both turned by {db(turn):+.1f} dB, their own loudness is left as it is: today {loudness(look(a)[1]):.1f}, repaired {loudness(look(b)[1]):.1f} LUFS before.\n"
           "Every 1.8 s a hit, soft (velocity 0.3) then hard (0.8): A2, C4, A4 with the default mallet, A5 with plt_hard=0.5.\n")
    open(f"{work}/pairs/KEY.txt", "w").write(key)
    print("=== the pair\n" + key)
    for i in range(8):
        x, y = (np.abs(z[int(1.8 * i * RATE):int((1.8 * i + 0.5) * RATE)]).max() for z in (a, b))
        print(f"  hit {i + 1}: {db(y) - db(x):+.1f} dB of peak")


if __name__ == "__main__":
    main()

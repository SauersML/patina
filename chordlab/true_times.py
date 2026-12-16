"""Is it the time of the strum that spoils the last 60 ms before it?   true_times.py OLD_MODE,NEW_MODE OLD_BOX NEW_BOX SET...
The takes of last_strums.py, but the Rust is told times of our choice. The two programs need different names, they may be the same program. Modes:
  heard    as it heard them
  both     every note's true start and true end; a note that rang on but was heard to begin anew is one note
  starts   every note's true start, the ends as heard: the most that a search for each note's stroke could repair
  first    all notes of a strum start at the true time of its first stroke, the ends as heard: a search for one time a strum"""
import sys

import numpy as np

MODES = sys.argv.pop(1).split(",")
import last_strums as S  # reads the two programs from sys.argv
from bench import SR, hz

assert len(MODES) == 2 and set(MODES) <= {"heard", "both", "starts", "first"} and S.OLD != S.NEW
MODE = dict(zip((S.OLD, S.NEW), MODES))
times = {}  # mode: {note as heard: note as told, or None if it is left out}
heard, edit = S.hear_take, S.edit_take
same = lambda e, m: abs(12 * np.log2(e[2] / hz(m))) < 0.6


def really(strums, n):
    """key, first and last sample of every note struck, laid down as in make_take; a stem's attack is at its sample 100"""
    out = []
    for i, (t, struck, _) in enumerate(strums):
        for j, m in enumerate(struck):
            on, off = int((t + S.MS[j] / 1000) * SR) + 100, n
            for t2, s2, sound in strums[i + 1 :]:
                if m in s2 or m not in sound:
                    off = int((t2 + (S.MS[s2.index(m)] / 1000 if m in s2 else 0)) * SR)
                    break
            out.append((m, on, off))
    return out


def hear_take(x, strums):
    ear, n = heard(x, strums), len(x)
    true = really(strums, n)
    first = lambda e: float(min((int(t * SR) + 100 for t, _, _ in strums), key=lambda t: abs(t - e[0])))
    both, starts = dict.fromkeys(ear), {e: (first(e), *e[1:]) for e in ear}
    for m, on, off in true:
        mine = [e for e in ear if same(e, m) and abs(e[0] - on) < 0.1 * SR]
        if not mine:
            print(f"    key {m} at {on / SR:.2f} s was not heard", flush=True)
            continue
        e = min(mine, key=lambda e: abs(e[0] - on))
        end = off
        if off == n:
            # it rang on, but may have been heard to end and begin anew at a later strum
            anew = [q for q in ear if same(q, m) and q[0] > e[0] and not any(k == m and abs(q[0] - o) < 0.1 * SR for k, o, _ in true)]
            end = max(q[1] for q in [e, *anew])
        both[e], starts[e] = (float(on), float(end), *e[2:]), (float(on), *e[1:])
    times.update(both=both, starts=starts, first={e: (first(e), *e[1:]) for e in ear}, heard={e: e for e in ear})
    return ear


def edit_take(box, x, ear, ks, cents, gain):
    told = times[MODE[box]]
    keep = [i for i, e in enumerate(ear) if told[e] is not None]
    assert all(k in keep for k in ks), "a changed note has no time"
    return edit(box, x, [told[ear[i]] for i in keep], [keep.index(k) for k in ks], cents, gain)


S.hear_take, S.edit_take = hear_take, edit_take
for inst in sys.argv[3:]:
    print(f"{inst + ', strums':<16}{'unchanged':>9}{'old':>8}{'new':>7}{'best':>7}{'m. old':>8}{'new':>7}{'aft. old':>9}{'new':>7}{'old: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}{'new: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}", flush=True)
    R = [S.one(inst, t) for t in S.TAKES]
    print(f"{'mean':<16}" + "".join(f"{v:{w}.2f}" for v, w in zip(np.mean(R, 0), (9, 8, 7, 7, 8, 7, 9, 7) + (10, 6, 7, 6) * 2)) + "\n", flush=True)

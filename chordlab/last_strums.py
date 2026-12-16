"""Takes with more than one strum, through the Rust, old and new; then the 16 single chords through the new one.   last_strums.py OLD_BOX NEW_BOX SET...
All from single notes, so the take with one note really different, or really without it, is known. A string struck again, or damped, stops in 8 ms.
  edited, best   mean dB from the take really played that way (dist), as in last_bench
  muted          the same for the take without the note(s)
  end, mid       what the mute leaves wrong in the last 60 ms before the next strum, and in 60 ms that lie 0.4 s earlier: the worst 20 ms, in dB
                 against the note itself, then against all that sounds. If end is no worse than mid, the border does no harm of its own
  after          how far the muted take is from the take without the note, in the 0.3 s after each later strum: dB under what sounds there"""
import os, sys, numpy as np
import last_bench as L
from bench import *
OLD, NEW = sys.argv[1:3] if len(sys.argv) > 2 else ("", ""); MS = [0, 10, 21, 30]
# strums: (second, notes struck, notes that sound), notes that ring on are not struck again; which note changes, in which strums, by how much
D = [50, 57, 62, 66]
TAKES = {
    "rings through":  ([(0.0, [50, 57, 66], [50, 57, 66]), (2.2, [69], [50, 57, 66, 69])], 66, [0], -1),
    "root through":   ([(0.0, [50, 57, 66], [50, 57, 66]), (2.2, [69], [50, 57, 66, 69])], 50, [0], +1),
    "next chord":     ([(0.0, D, D), (2.2, [52, 56, 59, 64], [52, 56, 59, 64])], 66, [0], -1),
    "next chord 1 s": ([(0.0, D, D), (1.1, [52, 56, 59, 64], [52, 56, 59, 64])], 66, [0], -1),
    "same again, 1":  ([(0.0, D, D), (1.1, D, D), (2.2, D, D)], 66, [1], -1),
    "same again, all": ([(0.0, D, D), (1.1, D, D), (2.2, D, D)], 66, [0, 1, 2], -1),
    "fast, all":      ([(0.5 * i, D, D) for i in range(6)], 66, list(range(6)), -1),
}
def make_take(inst, strums, key, which, semi):
    """stems of the notes that stay, of those that change, and those really played otherwise; and where each changed one begins"""
    n = int(SECS * SR); stay, old, new, on = np.zeros(n), [], [], []; drop = int(0.008 * SR)
    for i, (t, struck, _) in enumerate(strums):
        for j, m in enumerate(struck):
            a = int((t + MS[j] / 1000) * SR); end = n
            for t2, s2, sound in strums[i + 1:]:
                if m in s2 or m not in sound: end = int((t2 + (MS[s2.index(m)] / 1000 if m in s2 else 0)) * SR); break
            def lay(k):
                y = np.zeros(n); s = stem(inst, k)[:end - a]; y[a:a + len(s)] = s
                if end < n: y[end - drop:end] *= np.linspace(1, 0, drop)
                return y
            if m == key and i in which: old.append(lay(m)); new.append(lay(m + semi)); on.append(a + 100)
            else: stay += lay(m)
    return stay, old, new, on
def hear_take(x, strums):
    x.astype("<f4").tofile(L.T + "/x")
    return [tuple(map(float, l.split())) for l in L.call("hear", L.T + "/x", SR, *(f"{t + 0.2}:" + ",".join(map(str, sorted(sound))) for t, _, sound in strums)).splitlines()]
def edit_take(box, x, ear, ks, cents, gain):
    L.BOX = box; x.astype("<f4").tofile(L.T + "/x")
    L.call("change", L.T + "/x", SR, L.T + "/y", *(f"{int(a)} {int(b)} {f} {B} {cents if i in ks else 0} {gain if i in ks else 1}" for i, (a, b, f, B) in enumerate(ear)))
    return np.fromfile(L.T + "/y", "<f4").astype(float)
db = lambda p: 10 * np.log10(p + 1e-30)
def worst(y, want, gone, a, b, w=882): return max(db(np.sum((y - want)[t:t + w] ** 2) / np.sum(gone[t:t + w] ** 2)) for t in range(a, b - w + 1, 441))
def one(inst, name):
    strums, key, which, semi = TAKES[name]; stay, old, new, on = make_take(inst, strums, key, which, semi); x = stay + sum(old); true = stay + sum(new); L.BOX = NEW; ear = hear_take(x, strums)
    near = [i for i, e in enumerate(ear) if abs(12 * np.log2(e[2] / hz(key))) < 0.6]; ks = [min(near, key=lambda i: abs(ear[i][0] - o)) for o in on]; late = [(ear[k][0] - o) / SR * 1000 for k, o in zip(ks, on)]
    best = stay + sum(edit_take(NEW, s, [ear[k]], [0], 100 * semi, 1) for s, k in zip(old, ks)); row = [dist(x, true)]; said = {}
    for box in (OLD, NEW):
        y, m = edit_take(box, x, ear, ks, 100 * semi, 1), edit_take(box, x, ear, ks, 0, 0); before, after = [[], [], [], []], []
        for t, _, _ in strums[1:]:
            a = int(t * SR) + 100
            for s in old:                                                       # the changed note that sounds up to this strum, if any does
                if np.sum(s[a - 2646:a] ** 2) > 0: [b.append(worst(m, stay, r, a - 2646 - back, a - 100 - back)) for b, r, back in zip(before, (s, s, x, x), (0, 17640, 0, 17640))]
            if any(np.sum(s[a - 2646:] ** 2) > 0 for s in old): r = slice(a + 882, a + 882 + 13230); after.append(db(np.sum((m - stay)[r] ** 2) / np.sum(stay[r] ** 2)))
        said[box] = [dist(y, true), dist(m, stay), max(after), *map(max, before)]
    o, n = said[OLD], said[NEW]; row += [o[0], n[0], dist(best, true), o[1], n[1], o[2], n[2], *o[3:], *n[3:]]
    print(f"{name:<16}" + "".join(f"{v:{w}.2f}" for v, w in zip(row[:6], (9, 8, 7, 7, 8, 7))) + "".join(f"{v:{w}.1f}" for v, w in zip(row[6:], (9, 7) + (10, 6, 7, 6) * 2)) + f"   {len(ear)} notes heard, the changed ones " + " ".join(f"{v:+.0f}" for v in late) + f" ms; end - next strum " + " ".join(f"{(ear[k][1] - min([int(t * SR) + 100 for t, _, _ in strums if t * SR + 100 > ear[k][0] + 4410 and int(t * SR) - ear[k][1] > -3000] or [len(x)])) / SR * 1000:+.0f}" for k in ks), flush=True); return row
if __name__ == "__main__":
    for inst in sys.argv[3:]:
        print(f"{inst + ', strums':<16}{'unchanged':>9}{'old':>8}{'new':>7}{'best':>7}{'m. old':>8}{'new':>7}{'aft. old':>9}{'new':>7}{'old: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}{'new: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}", flush=True); R = [one(inst, t) for t in TAKES]
        print(f"{'mean':<16}" + "".join(f"{v:{w}.2f}" for v, w in zip(np.mean(R, 0), (9, 8, 7, 7, 8, 7, 9, 7) + (10, 6, 7, 6) * 2)) + "\n", flush=True)
    L.BOX = NEW
    for inst in sys.argv[3:] if os.environ.get("SINGLE") else []:
        R = []; print(f"{inst + ', single':<16}{'unchanged':>9}{'edited':>8}{'best':>7}{'muted':>7}{'others':>8}{'worst':>7}", flush=True)
        for c in CASES:
            v = L.chord(inst, c, old=False); r = [dist(v[q], v["true"]) for q in ("x", "new", "best")] + [dist(v["mute"], v["gone"]), *L.others(v)]; R.append(r); print(f"{c:<16}" + "".join(f"{q:{w}.2f}" for q, w in zip(r, (9, 8, 7, 7, 8, 7))), flush=True)
        print(f"{'mean':<16}" + "".join(f"{q:{w}.2f}" for q, w in zip(np.nanmean(R, 0), (9, 8, 7, 7, 8, 7))) + "\n", flush=True)

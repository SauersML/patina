"""The 28 takes with several strums, each program with the times it hears itself, and then the 16 single chords of the new one.   before_after.py OLD_BOX NEW_BOX SET...
last_strums.py gives both programs the ear of the new one; here the old one keeps its own. The two hear the same notes with the same pitch and end, only begun at other times."""
import sys

import last_bench as L
import last_strums as S

old_of = {}
heard, edit = S.hear_take, S.edit_take


def hear_take(x, strums):
    L.BOX = S.OLD
    old = heard(x, strums)
    L.BOX = S.NEW
    new = heard(x, strums)
    old_of.clear()
    old_of.update({e[1:]: e for e in old})
    assert len(old_of) == len(old) == len(new) and {e[1:] for e in new} == set(old_of), (old, new)
    return new


def edit_take(box, x, ear, ks, cents, gain):
    return edit(box, x, [old_of[e[1:]] for e in ear] if box == S.OLD else ear, ks, cents, gain)


assert S.OLD != S.NEW
S.hear_take, S.edit_take = hear_take, edit_take
for inst in sys.argv[3:]:
    print(f"{inst + ', strums':<16}{'unchanged':>9}{'old':>8}{'new':>7}{'best':>7}{'m. old':>8}{'new':>7}{'aft. old':>9}{'new':>7}{'old: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}{'new: end':>10}{'mid':>6}{'/all':>7}{'mid':>6}", flush=True)
    R = [S.one(inst, t) for t in S.TAKES]
    print(f"{'mean':<16}" + "".join(f"{v:{w}.2f}" for v, w in zip(S.np.mean(R, 0), (9, 8, 7, 7, 8, 7, 9, 7) + (10, 6, 7, 6) * 2)) + "\n", flush=True)
L.BOX = S.NEW
for inst in sys.argv[3:]:
    R = []
    print(f"{inst + ', single':<16}{'unchanged':>9}{'edited':>8}{'best':>7}{'muted':>7}{'others':>8}{'worst':>7}", flush=True)
    for c in L.CASES:
        v = L.chord(inst, c, old=False)
        r = [L.dist(v[q], v["true"]) for q in ("x", "new", "best")] + [L.dist(v["mute"], v["gone"]), *L.others(v)]
        R.append(r)
        print(f"{c:<16}" + "".join(f"{q:{w}.2f}" for q, w in zip(r, (9, 8, 7, 7, 8, 7))), flush=True)
    print(f"{'mean':<16}" + "".join(f"{q:{w}.2f}" for q, w in zip(S.np.nanmean(R, 0), (9, 8, 7, 7, 8, 7))) + "\n", flush=True)

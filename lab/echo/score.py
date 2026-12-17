"""How many of the true notes were found, and how many were made up."""
import json

import numpy as np
from scipy.optimize import linear_sum_assignment

import ear

NEAR = 0.05  # s, as everywhere in this field


def truth(events):
    """[(track, pitch, start, end)] of a song, as Patina played it."""
    e = json.load(open(events))
    names = {ch: n for n, ch in e["tracks"].items()}
    down, notes = {}, []
    for x in sorted(e["events"], key=lambda x: x["t"]):
        if x["type"] == "on":
            down.setdefault((x["ch"], x["note"]), []).append((x["t"], x["vel"]))
        elif x["type"] == "off" and down.get((x["ch"], x["note"])):
            t, vel = down[x["ch"], x["note"]].pop(0)
            notes.append((names.get(x["ch"], str(x["ch"])), x["note"], t, x["t"], vel))
    for (ch, note), left in down.items():
        notes += [(names.get(ch, str(ch)), note, t, t + 0.1, vel) for t, vel in left]
    return sorted(notes, key=lambda n: n[2])


def match(true, found, ends=False):
    """Pairs of the same pitch that start together. Each note is used once."""
    pairs = []
    for pitch in {n[1] for n in true} & {n[1] for n in found}:
        a = [i for i, n in enumerate(true) if n[1] == pitch]
        b = [i for i, n in enumerate(found) if n[1] == pitch]
        far = np.array([[abs(true[i][2] - found[j][2]) for j in b] for i in a])
        cost = np.where(far <= NEAR + 1e-6, far, 1e3)
        if ends:
            for x, i in enumerate(a):
                room = max(NEAR, 0.2 * (true[i][3] - true[i][2]))
                for y, j in enumerate(b):
                    if abs(true[i][3] - found[j][3]) > room:
                        cost[x, y] = 1e3
        for x, y in zip(*linear_sum_assignment(cost)):
            if cost[x, y] < 1e3:
                pairs.append((a[x], b[y]))
    return pairs


def f1(true, found, ends=False):
    hit = len(match(true, found, ends))
    return {"true": len(true), "found": len(found), "right": hit, "made_up": len(found) - hit, "missed": len(true) - hit,
            "f1": round(200 * hit / max(1, len(true) + len(found)), 1)}


def once(notes):
    """Two tracks on the same note at the same moment count as one, for who can't tell tracks apart."""
    out = []
    for n in sorted(notes, key=lambda n: (n[1], n[2])):
        if out and out[-1][1] == n[1] and n[2] - out[-1][2] < 0.03:
            continue
        out.append(n)
    return out


def report(true, found, drums="beat"):
    """Per track, over all pitched tracks together, and what the made-up notes are."""
    out = {}
    for t in sorted({n[0] for n in true}):
        out[t] = f1([n for n in true if n[0] == t], [n for n in found if n[0] == t])
        if t != drums:
            out[t]["with_ends"] = f1([n for n in true if n[0] == t], [n for n in found if n[0] == t], True)["f1"]
    pt, pf = once([n for n in true if n[0] != drums]), once([n for n in found if n[0] != drums])
    out["pitched, any track"] = f1(pt, pf)
    out["pitched, any track"]["with_ends"] = f1(pt, pf, True)["f1"]
    kinds = {}
    for t in {n[0] for n in true}:
        a, b = [n for n in true if n[0] == t], [n for n in found if n[0] == t]
        pairs = match(a, b)
        left = [n for j, n in enumerate(b) if j not in {y for _, y in pairs}]
        lost = [n for i, n in enumerate(a) if i not in {x for x, _ in pairs}]
        for n in left:
            kinds.setdefault("made up", {}).setdefault(why(n, true, lost), []).append(t)
        for n in lost:
            kinds.setdefault("missed", {}).setdefault(why(n, found, left), []).append(t)
    out["why"] = {k: {w: len(ts) for w, ts in sorted(v.items(), key=lambda x: -len(x[1]))} for k, v in kinds.items()}
    return out


def why(n, others, same_track_left):
    t, pitch, at = n[0], n[1], n[2]
    if t == "beat":
        if any(m[0] == t and m[1] != pitch and abs(m[2] - at) < NEAR for m in same_track_left):
            return "another drum"
        return "drum"
    if any(m[0] == t and m[1] == pitch and abs(m[2] - at) < 0.25 for m in same_track_left):
        return "same note, more than 50 ms off"
    if any(m[0] != t and m[1] == pitch and abs(m[2] - at) < NEAR for m in others):
        return "same note on another track"
    for d, name in ((12, "octave"), (24, "two octaves"), (19, "octave and a fifth"), (7, "fifth")):
        if any(abs(m[1] - pitch) == d and abs(m[2] - at) < NEAR and m[0] != "beat" for m in others):
            return name
    if any(abs(m[2] - at) < NEAR and m[0] == "beat" for m in others):
        return "with a drum"
    if any(m[1] == pitch and m[2] < at < m[3] + 0.5 and m[0] != "beat" for m in others):
        return "inside or behind a longer one"
    return "alone"


def far(y, z):
    """How different two recordings sound, in dB: the mean over all places anybody would hear."""
    n = min(y.shape[1], z.shape[1])
    y, z = y[:, :n].numpy(), z[:, :n].numpy()
    # one strength for both
    w = ear.WORTH[:, None]
    z = z * (y.mean() / z.mean())
    floor = 1e-5 * np.maximum(y, z).max(0, keepdims=True) + 1e-9
    there = np.maximum(y, z) > floor
    d = np.abs(10 * np.log10((y + floor) / (z + floor)))
    return float((d * w * there).sum() / (w * there).sum())

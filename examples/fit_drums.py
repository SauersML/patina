"""Where do people's mouth drums lie, and how far does one person's lie from another's?

Reads what `singing --sounds AVP_Dataset` prints. Every person is judged with numbers that
come from the others only.
"""
import sys

import numpy as np

rows = np.loadtxt(sys.argv[1], delimiter=",")
person, take, several, fixed, drum, at, level = (rows[:, i] for i in range(7))
person, take, drum = person.astype(int), take.astype(int), drum.astype(int)
X = rows[:, 7:]
K = 4
people = np.unique(person)
ok = drum >= 0
print(len(rows), "hits heard,", ok.sum(), "of them marked;", len(people), "people;", X.shape[1], "numbers each")


def groups(mask):
    """One row per person, way of doing it and drum: that is one sound."""
    out = []
    for p in people:
        for f in (0, 1):
            for k in range(K):
                m = mask & (person == p) & (fixed == f) & (drum == k)
                if m.sum() >= 3:
                    out.append((p, f, k, m))
    return out


def fit(mask, dims):
    g = groups(mask)
    n = X.shape[1]
    within = np.zeros((n, n))
    count = 0
    centers, kinds = [], []
    for p, f, k, m in g:
        c = X[m].mean(0)
        within += (X[m] - c).T @ (X[m] - c)
        count += m.sum() - 1
        centers.append(c)
        kinds.append(k)
    within = within / count + 0.5 * np.eye(n)
    centers, kinds = np.array(centers), np.array(kinds)
    means = np.array([centers[kinds == k].mean(0) for k in range(K)])
    between = sum((centers[kinds == k] - means[k]).T @ (centers[kinds == k] - means[k]) for k in range(K)) / (len(centers) - K)
    total = within + between
    # the directions in which drums differ more than people do
    w, v = np.linalg.eigh(total)
    white = v / np.sqrt(w)
    spread = white.T @ np.cov(means.T, bias=True) @ white
    w2, v2 = np.linalg.eigh(spread)
    W = white @ v2[:, ::-1][:, :dims]
    return W, means @ W, W.T @ within @ W, W.T @ between @ W


def gauss(x, m, S):
    d = x - m
    return -0.5 * np.einsum("ij,jk,ik->i", d, np.linalg.inv(S), d) - 0.5 * np.linalg.slogdet(S)[1]


def plain(Z, means, within, between, prior):
    return np.argmax(np.stack([gauss(Z, means[k], within + between) for k in range(K)], 1) + np.log(prior), 1)


def moved(Z, means, within, between, prior, rounds=15):
    """Each drum begins where most people's lies, and moves to where this mouth has it."""
    Wi, Bi = np.linalg.inv(within), np.linalg.inv(between)
    m, V = means.copy(), np.array([between] * K)
    for r in range(rounds):
        L = np.stack([gauss(Z, m[k], within + V[k]) for k in range(K)], 1) + np.log(prior)
        R = np.exp(L - L.max(1, keepdims=True))
        R /= R.sum(1, keepdims=True)
        for k in range(K):
            V[k] = np.linalg.inv(Bi + R[:, k].sum() * Wi)
            m[k] = V[k] @ (Bi @ means[k] + Wi @ (R[:, k] @ Z))
    return R.argmax(1)


def told(p, f, Z, W, means, within, between, prior):
    """The same person has shown each drum once before (the ceiling)."""
    Wi, Bi = np.linalg.inv(within), np.linalg.inv(between)
    L = []
    for k in range(K):
        m = ok & (person == p) & (fixed == f) & (drum == k) & (several == 0)
        S = np.linalg.inv(Bi + min(m.sum(), 8) * Wi)
        c = X[m][:8] @ W if m.any() else np.zeros((0, W.shape[1]))
        L.append(gauss(Z, S @ (Bi @ means[k] + Wi @ c.sum(0)), within + S))
    return np.argmax(np.stack(L, 1) + np.log(prior), 1)


def table(name, truth, guess):
    t = np.zeros((K, K), int)
    np.add.at(t, (truth, guess), 1)
    recall = np.diag(t) / t.sum(1)
    print(f"  {name:<34} right {100 * np.diag(t).sum() / t.sum():5.1f} %   of each drum {np.round(100 * recall, 1)}")
    return t


prior = np.bincount(drum[ok & (several == 1)], minlength=K) / (ok & (several == 1)).sum()
print("how common in mixed takes:", np.round(prior, 3))
for dims in (2, 3):
    print(f"\n{dims} directions, takes with several drums, each person judged by the others")
    for f in (None, 0, 1):
        out = {"most people's": [], "moved to this mouth": [], "shown before (ceiling)": []}
        truth = []
        hats = []
        for p in people:
            W, means, within, between = fit(ok & (person != p), dims)
            for t in np.unique(take[(person == p) & (several == 1)]):
                m = ok & (take == t)
                if f is not None and fixed[m][0] != f:
                    continue
                Z = X[m] @ W
                truth.append(drum[m])
                out["most people's"].append(plain(Z, means, within, between, prior))
                out["moved to this mouth"].append(moved(Z, means, within, between, prior))
                out["shown before (ceiling)"].append(told(p, fixed[m][0], Z, W, means, within, between, prior))
        truth = np.concatenate(truth)
        print({None: " all", 0: " their own sounds", 1: " sounds they were asked for"}[f], len(truth))
        for name, guess in out.items():
            guess = np.concatenate(guess)
            t = table(name, truth, guess)
            three = np.minimum(truth, 2) == np.minimum(guess, 2)
            print(f"      with one hat {100 * three.mean():.1f} %")
    print(t)


# Within + between is 1 in every direction, so one turn makes both diagonal
W, means, within, between = fit(ok, 3)
own, turn = np.linalg.eigh(within)
W, means = W @ turn, means @ turn


def rust(name, kind, rows):
    print(f"const {name}: {kind} = [")
    for row in np.atleast_2d(rows):
        print("    [" + ", ".join(f"{v:.4f}" for v in row) + "],")
    print("];")


print("\nfor src/sing/hits.rs")
rust("SEEN", "[Sound; PICTURE]", W)
rust("MOST", "[Sound; 4]", means)
rust("OWN", "Sound", own)
rust("COMMON", "[f64; 4]", prior)

# One sound or several? How far a take's hits lie from their middle, in people's own spreads
Z = X @ W / np.sqrt(own)
apart = {0: [], 1: []}
for t in np.unique(take):
    m = take == t
    if m.sum() >= 4:
        apart[int(several[m][0])].append(np.sqrt(((Z[m] - Z[m].mean(0)) ** 2).mean()))
print("\nhow far apart hits lie, tenths of the takes")
for kind, name in ((0, "one drum"), (1, "several")):
    print(f"  {name:<9}", np.round(np.percentile(apart[kind], range(10, 100, 10)), 2))
for edge in np.arange(0.6, 2.6, 0.1):
    print(f"  under {edge:.1f}: {np.mean(np.array(apart[0]) < edge):.2f} of one drum, {np.mean(np.array(apart[1]) < edge):.2f} of several")

# Hits that nobody marked: are they quieter, or closer after another?
quiet, since = np.zeros(len(rows)), np.full(len(rows), 9.0)
for t in np.unique(take):
    m = np.flatnonzero(take == t)
    quiet[m] = level[m] - np.percentile(level[m], 75)
    since[m[1:]] = np.diff(at[m])
print("\nmarked and unmarked hits: how loud against the take, and how long after the one before")
for name, m in (("marked", ok), ("unmarked", ~ok)):
    print(f"  {name:<9} dB {np.round(np.percentile(quiet[m], [10, 25, 50, 75, 90]), 1)}  s {np.round(np.percentile(since[m], [10, 25, 50, 75, 90]), 3)}")
for soft in (-40, -30, -25, -20, -15, -12, -10):
    for near in (0.0, 0.1, 0.15):
        gone = (quiet < soft) & ((since < near) if near else True)
        print(f"  quieter than {soft} dB{f' within {near} s' if near else '':<14} drops {100 * gone[ok].mean():5.1f} % of the marked, {100 * gone[~ok].mean():5.1f} % of the others")

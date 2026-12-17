"""Which notes make this recording? The search.

The picture of a recording is a sum: at every place (channel, frame) each sounding note brings its own
strength a_i, which the engine has told us, and an angle nobody knows. So the power there is on average
S = sum a_i^2, and it varies by S^2 - sum a_i^4 around it: not at all where one note is alone, as much as
noise where several meet. A gamma distribution with that mean and that spread says how likely a set of
notes is. It is strict where a note stands alone and lenient where notes cover each other, by itself.
Every note costs something, so a note is only there if the recording says so.
"""
import math

import numpy as np
import torch

import ear
from atoms import PRE

MISS = 0.35      # how far a sound of ours is from itself in the mix, as a share of its power
COST = 14.0      # what a note costs, in nats: one of about a million places
GAINS = 10 ** (torch.arange(-24, 8, 4.0) / 10)
CELLS = 96
STEP = 10 ** (1.5 / 10)
SPREAD = 5.0     # dB, how unequal the notes of one track are in strength
DRUMS = "beat"


def loglik(y, s, q, w):
    """y observed, s expected, q the squares of what comes from single notes. Up to what only depends on y."""
    k = s * s / (s * s * (1 + MISS**2) - q).clamp_min(1e-30)
    r = y / s
    return w * (k * torch.log(k) - torch.lgamma(k) + k * (torch.log(r) - r))


class Note:
    __slots__ = ("track", "pitch", "at", "held", "gain", "w", "sure")

    def __init__(self, track, pitch, at, held, gain, w=None, sure=None):
        self.track, self.pitch, self.at, self.held, self.gain, self.w, self.sure = track, pitch, at, held, gain, w, sure

    @property
    def end(self):
        return self.at + self.held * ear.FPS


class Vocabulary:
    def __init__(self, atoms):
        self.atoms = atoms
        self.by = {}
        for a in atoms:
            self.by.setdefault((a.track, a.pitch), {})[a.held] = a
        self.made = {}
        self.tracks = sorted({a.track for a in atoms})

    def has(self, track, pitch):
        return (track, pitch) in self.by

    def shape(self, track, pitch, held):
        """The picture of a note of any length, from the two played ones around it."""
        family = self.by[track, pitch]
        lengths = sorted(family)
        held = min(max(held, lengths[0]), lengths[-1])
        n = round(held * ear.FPS)
        key = track, pitch, n
        if key in self.made:
            return self.made[key]
        exact = [h for h in lengths if round(h * ear.FPS) == n]
        if exact:
            a = family[exact[0]]
            self.made[key] = a.w, a.sure
            return self.made[key]
        short = family[max(h for h in lengths if h * ear.FPS < n)]
        long = family[min(h for h in lengths if h * ear.FPS > n)]
        m = round(short.held * ear.FPS)
        cut, there = PRE + n - 6, PRE + m - 6  # the windows see the end coming, too
        if long.w.shape[1] <= cut:  # it has died away before the key comes up
            self.made[key] = long.w, long.sure
            return self.made[key]
        head = long.w[:, :cut]
        rest = short.w[:, there:]
        if rest.shape[1] == 0:
            self.made[key] = head, long.sure
            return self.made[key]
        ratio = (long.w[:, cut - 3:cut].mean(1) / short.w[:, max(there - 3, 0):there].mean(1).clamp_min(1e-20)).clamp(1e-3, 1e3)
        w = torch.cat([head, rest * ratio[:, None]], 1)
        self.made[key] = w, long.sure
        return self.made[key]


class Picture:
    """The recording, and what the notes so far explain of it."""

    def __init__(self, y, floor):
        self.T = y.shape[1]
        self.pad = 260
        self.y = torch.nn.functional.pad(y, (PRE, self.pad)).clamp_min(1e-12)
        self.w = torch.nn.functional.pad(torch.from_numpy(ear.WORTH)[:, None].expand(-1, self.T).clone(), (PRE, self.pad))
        # what nobody would hear: 55 dB under the loudest nearby
        near = torch.nn.functional.max_pool1d(self.y.amax(0)[None, None], 25, 1, 12)[0, 0]
        self.b = floor[:, None] + 3e-6 * near[None] + 1e-11
        self.y = torch.maximum(self.y, self.b * 0.1)
        self.s = self.b.clone()
        self.q = torch.zeros_like(self.s)
        self.notes = []

    def where(self, at, n):
        """Columns of a note that starts at frame `at`."""
        a = at  # (padded by PRE in front, and the note's picture begins PRE early)
        return a, min(a + n, self.y.shape[1])

    def put(self, note, sign=1):
        a, b = self.where(note.at, note.w.shape[1])
        p = note.gain * note.w[:, :b - a]
        self.s[:, a:b] += sign * p
        self.q[:, a:b] += sign * p * p * note.sure[:, None]
        if sign < 0:
            torch.maximum(self.s[:, a:b], self.b[:, a:b], out=self.s[:, a:b])
            self.q[:, a:b].clamp_min_(0)

    def add(self, note):
        self.notes.append(note)
        self.put(note)

    def drop(self, note):
        self.notes.remove(note)
        self.put(note, -1)

    def gain_of(self, w, sure, at, gains):
        """What each of these gains of one more note would be worth, over all its places."""
        a, b = self.where(at, w.shape[1])
        y, s, q, ww = self.y[:, a:b], self.s[:, a:b], self.q[:, a:b], self.w[:, a:b]
        w = w[:, :b - a]
        live = (w * float(gains.max()) > 0.02 * s)
        y, s, q, ww, sq = y[live], s[live], q[live], ww[live], sure[:, None].expand_as(w)[live]
        w = w[live]
        p = gains[:, None] * w[None]
        return (loglik(y, s + p, q + p * p * sq, ww) - loglik(y, s, q, ww)).sum(1)

    def total(self):
        return float(loglik(self.y, self.s, self.q, self.w).sum())


class Search:
    def __init__(self, picture, words, say=print):
        self.p, self.v, self.say = picture, words, say
        self.level = {t: None for t in words.tracks}  # dB, how strong each track's notes are
        self.table()

    def table(self):
        """For the wide look: of each atom only its most telling places."""
        f, lag, w, sure = [], [], [], []
        edges = [0, PRE + 2, PRE + 6, PRE + 14, PRE + 30, PRE + 60, PRE + 120, 400]
        worth = torch.from_numpy(ear.WORTH)
        for a in self.v.atoms:
            tell = a.w * worth[:, None]
            parts = [(l, h) for l, h in zip(edges, edges[1:]) if l < a.w.shape[1]]
            m, fs, ls = CELLS // len(parts), [], []
            for l, h in parts:
                part = tell[:, l:h]
                top = torch.topk(part.reshape(-1), min(m, part.numel())).indices
                fs.append(top // part.shape[1]), ls.append(top % part.shape[1] + l)
            fs, ls = torch.cat(fs), torch.cat(ls)
            short = CELLS - len(fs)
            fs, ls = torch.nn.functional.pad(fs, (0, short)), torch.nn.functional.pad(ls, (0, short))
            ws = a.w[fs, ls]
            if short:
                ws[-short:] = 0
            f.append(fs), lag.append(ls), w.append(ws), sure.append(a.sure[fs])
        self.f, self.lag, self.cw, self.csure = map(torch.stack, (f, lag, w, sure))

    def wide(self):
        """For every atom and every frame: about how much it would explain, and at which gain."""
        p, T = self.p, self.p.T
        t = torch.arange(T)
        best = torch.empty(len(self.v.atoms), T)
        which = torch.empty(len(self.v.atoms), T, dtype=torch.long)
        n = p.y.shape[1]
        flat = [x.reshape(-1) for x in (p.y, p.s, p.q, p.w)]
        for i in range(0, len(self.v.atoms), 24):
            f, lag, w, sq = self.f[i:i + 24], self.lag[i:i + 24], self.cw[i:i + 24], self.csure[i:i + 24]
            at = (f * n + lag)[:, :, None] + t[None, None]
            y, s, q, ww = (x[at] for x in flat)
            ww = ww * (w > 0)[:, :, None]
            old = loglik(y, s, q, ww)
            for g, gain in enumerate(GAINS):
                a = (gain * w)[:, :, None]
                d = (loglik(y, s + a, q + a * a * sq[:, :, None], ww) - old).sum(1)
                if g == 0:
                    best[i:i + 24], which[i:i + 24] = d, 0
                else:
                    more = d > best[i:i + 24]
                    best[i:i + 24] = torch.where(more, d, best[i:i + 24])
                    which[i:i + 24][more] = g
        return best, which

    def prior(self, track, gains):
        level = self.level[track]
        if level is None:
            return torch.zeros(len(gains))
        db = 10 * torch.log10(gains)
        return -((db - level) ** 2) / (2 * SPREAD**2)

    def fit(self, w, sure, at, track, around=None):
        """The best gain of one more note, and what it is worth."""
        gains = GAINS if around is None else around * STEP ** torch.arange(-2, 3.0)
        d = self.p.gain_of(w, sure, at, gains) + self.prior(track, gains)
        i = int(d.argmax())
        if around is None:
            gains = GAINS[i] * STEP ** torch.tensor([-1.0, -0.5, 0, 0.5, 1.0])
            d = self.p.gain_of(w, sure, at, gains) + self.prior(track, gains)
            i = int(d.argmax())
        return float(d[i]) - COST, float(gains[i])

    def clash(self, track, pitch, at, held, but=()):
        """A key can't be struck while it is down."""
        end = at + held * ear.FPS
        return [n for n in self.p.notes if n not in but and n.track == track and n.pitch == pitch
                and n.at < end - 1 and at < n.end - 1] if track != DRUMS else \
               [n for n in self.p.notes if n not in but and n.track == track and n.pitch == pitch and abs(n.at - at) < 3]

    def grow(self, most=80):
        best, which = self.wide()
        atoms = self.v.atoms
        # the best length for each track, pitch and frame; then peaks in time
        keys = {}
        for i, a in enumerate(atoms):
            keys.setdefault((a.track, a.pitch), []).append(i)
        picks = []
        for ids in keys.values():
            ids_t = torch.tensor(ids)
            v, j = best[ids_t].max(0)
            peak = torch.nn.functional.max_pool1d(v[None, None], 7, 1, 3)[0, 0] == v
            for t in torch.nonzero(peak & (v > COST * 0.4)).flatten().tolist():
                picks.append((float(v[t]), int(ids_t[j[t]]), t))
        picks.sort(reverse=True)
        looked, sure = [], 0
        for v, i, t in picks[:most * 4]:
            a = atoms[i]
            worth, gain = self.fit(a.w, a.sure, t, a.track)
            if worth > 0:
                looked.append((worth, i, t, gain))
        looked.sort(reverse=True)
        for worth, i, t, gain in looked:
            a = atoms[i]
            if self.clash(a.track, a.pitch, t, a.held):
                continue
            now, gain = self.fit(a.w, a.sure, t, a.track)
            if now > 0 and now > 0.5 * worth and now > 0.02 * looked[0][0]:
                self.p.add(Note(a.track, a.pitch, t, a.held, gain, a.w, a.sure))
                sure += 1
                if sure >= most:
                    break
        return sure

    def settle(self, rounds=1):
        """Every note's strength again, given the others. What is worth nothing goes."""
        gone = 0
        for _ in range(rounds):
            for n in sorted(self.p.notes, key=lambda n: n.gain * float(n.w.sum())):
                self.p.put(n, -1)
                worth, gain = self.fit(n.w, n.sure, n.at, n.track, n.gain)
                if worth <= 0:
                    self.p.notes.remove(n)
                    gone += 1
                else:
                    n.gain = gain
                    self.p.put(n)
        return gone

    def levels(self):
        for t in self.level:
            db = [10 * math.log10(n.gain) for n in self.p.notes if n.track == t]
            if len(db) >= 5:
                self.level[t] = float(np.median(db))

    def others(self, n):
        """What this note could be instead."""
        for d in (-2, -1, 1, 2):
            yield n.track, n.pitch, n.at + d, n.held
        if n.track == DRUMS:
            for pitch in {p for t, p in self.v.by if t == DRUMS} - {n.pitch}:
                yield n.track, pitch, n.at, n.held
            return
        for x in (0.7, 0.84, 1.19, 1.41, 2.0):
            yield n.track, n.pitch, n.at, n.held * x
        for d in (-24, -19, -12, -7, -5, -1, 1, 5, 7, 12, 19, 24):
            yield n.track, n.pitch + d, n.at, n.held
        for t in self.v.tracks:
            if t not in (n.track, DRUMS):
                for d in (0, -12, 12):
                    yield t, n.pitch + d, n.at, n.held

    def swap(self):
        """Each note, taken out: would another one stand better in its place?"""
        changed = {}
        for n in list(self.p.notes):
            self.p.put(n, -1)
            best = self.fit(n.w, n.sure, n.at, n.track, n.gain) + (n,)
            for track, pitch, at, held in self.others(n):
                if at < 0 or at >= self.p.T or not self.v.has(track, pitch) or self.clash(track, pitch, at, held, (n,)):
                    continue
                w, sure = self.v.shape(track, pitch, held)
                same = track == n.track and pitch == n.pitch
                worth, gain = self.fit(w, sure, at, track, n.gain if same else None)
                if worth > best[0] + 0.5:
                    best = worth, gain, Note(track, pitch, at, held, gain, w, sure)
            worth, gain, new = best
            self.p.notes.remove(n)
            if worth > 0:
                new.gain = gain
                self.p.add(new)
            if new is not n:
                kind = ("drum" if n.track == DRUMS else "track" if new.track != n.track else f"{new.pitch - n.pitch:+d}" if new.pitch != n.pitch
                        else "time" if new.at != n.at else "length")
                changed[kind] = changed.get(kind, 0) + 1
        return changed

    def run(self, rounds=14, sweeps=3):
        for r in range(rounds):
            new = self.grow()
            gone = self.settle()
            self.levels()
            self.say(f"round {r}: +{new} -{gone} = {len(self.p.notes)} notes, {self.p.total():.0f}")
            if new - gone <= 1:
                break
            if r in (2, 5):
                self.say(f"  swapped {self.swap()} -> {self.p.total():.0f}")
        for r in range(sweeps):
            changed = self.swap()
            new = self.grow()
            gone = self.settle()
            self.levels()
            self.say(f"sweep {r}: swapped {changed}, +{new} -{gone} = {len(self.p.notes)} notes, {self.p.total():.0f}")
            if not changed and not new:
                break
        return self.p.notes


def value(picture, search):
    """How good a set of notes is: what it explains, less what it costs."""
    prior = sum(float(search.prior(n.track, torch.tensor([n.gain]))[0]) for n in picture.notes)
    return picture.total() - COST * len(picture.notes) + prior

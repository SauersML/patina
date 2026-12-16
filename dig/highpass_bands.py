"""highpass_bands.py CPUS WORK: the songs of dig/highpass-songs.sh again, by what an ear compares: the level of each third of an octave,
two thirds of a second at a time, instead of sample against sample (every card hangs on one supply, so a tiny change of level moves all
phases, and two takes that sound alike differ in every sample). Needs WORK/result.txt, WORK/keep, WORK/before; writes WORK/bands/*.json,
one a song, and takes those that are there. Then five pairs for a listener into WORK/pairs, equally loud, in an order by chance."""
import concurrent.futures as cf
import json
import os
import random
import re
import sys
import wave

import numpy as np

N, HOP, RATE, SMOOTH, CUT = 8192, 4096, 48000, 8, 15.0
FREQ = np.fft.rfftfreq(N, 1 / RATE)
CENTRES = 1000 * 2.0 ** (np.arange(-16, 13) / 3)  # 25 Hz to 16 kHz
THIRDS = np.array([(FREQ >= c * 2 ** (-1 / 6)) & (FREQ < c * 2 ** (1 / 6)) for c in CENTRES], float)
GROUPS = [(20, 45), (45, 90), (90, 180), (180, 355), (355, 18000)]


def k_weight():
    """ITU-R BS.1770, for 48 kHz."""
    z = np.exp(-2j * np.pi * FREQ / RATE)
    h = 1
    for b, a in [((1.53512485958697, -2.69169618940638, 1.19839281085285), (1, -1.69065929318241, 0.73248077421585)),
                 ((1, -2, 1), (1, -1.99004745483398, 0.99007225036621))]:
        h = h * (b[0] + b[1] * z + b[2] * z * z) / (a[0] + a[1] * z + a[2] * z * z)
    return np.abs(h) ** 2


K = k_weight()


def load(path):
    return np.fromfile(path, "<f4", offset=44).reshape(-1, 2)


def look(x):
    """Per frame: the power in each third, and the K-weighted power."""
    w = np.hanning(N)
    scale = 2 / (N * (w ** 2).sum())
    count = max((len(x) - N) // HOP + 1, 1)
    if len(x) < N:
        x = np.pad(x, ((0, N - len(x)), (0, 0)))
    thirds, loud = np.empty((count, len(CENTRES))), np.empty(count)
    for i in range(count):
        p = (np.abs(np.fft.rfft(x[i * HOP:i * HOP + N] * w[:, None], axis=0)) ** 2).sum(axis=1) * scale
        thirds[i], loud[i] = THIRDS @ p, K @ p
    return thirds, loud


def loudness(loud):
    """LUFS with both gates, on blocks of four frames (0.43 s)."""
    b = np.convolve(loud, np.ones(4) / 4, "valid") if len(loud) >= 4 else loud
    b = b[b > 10 ** ((-70 + 0.691) / 10)]
    if not len(b):
        return -99.0
    b = b[b > b.mean() / 10]
    return -0.691 + 10 * np.log10(b.mean())


def smooth(p):
    c = np.cumsum(np.vstack([np.zeros(p.shape[1]), p]), axis=0)
    n = min(SMOOTH, len(p))
    return (c[n:] - c[:-n]) / n


def compare(a, b):
    """b against a: loudness, then the thirds once both are equally loud (average and the largest twentieth), and where most is different."""
    gain = loudness(b[1]) - loudness(a[1])
    x, y = smooth(a[0]), smooth(b[0]) * 10 ** (-gain / 10)
    n = min(len(x), len(y))
    x, y = x[:n], y[:n]
    top = np.maximum(x, y)
    whole = top.sum(axis=1)
    mean = x.sum(axis=1).mean() + 1e-30
    heard = (whole > mean / 100)[:, None] & (top > whole[:, None] / 300)
    d = np.abs(10 * np.log10((y + mean * 1e-6) / (x + mean * 1e-6))) * heard
    if not heard.any():
        return dict(louder=gain, thirds=0.0, most=0.0, at=0.0, there=0.0)
    row = d.sum(axis=1) / np.maximum(heard.sum(axis=1), 1)
    m = min(int(CUT * RATE / HOP), n)
    run = np.convolve(row, np.ones(m) / m, "valid")
    at = int(run.argmax())
    return dict(louder=gain, thirds=float(d[heard].mean()), most=float(np.percentile(d[heard], 95)), at=at * HOP / RATE, there=float(run[at]))


def low(a, b):
    """The whole song's level in five ranges, b against a, and how far each range lies under the whole in a."""
    out = []
    for lo, hi in GROUPS:
        pick = (CENTRES >= lo) & (CENTRES < hi)
        p, q, whole = a[0][:, pick].sum(), b[0][:, pick].sum(), a[0].sum()
        out.append((round(float(10 * np.log10((q + 1e-30) / (p + 1e-30))), 1), round(float(10 * np.log10((p + 1e-30) / whole)), 1)))
    return out


def song(work, name):
    path = f"{work}/bands/{name}.json"
    if os.path.exists(path):
        return name, json.load(open(path))
    fault, fixed = (look(load(f"{work}/keep/{name}-{s}.wav")) for s in ("fault", "fixed"))
    before = look(load(f"{work}/before/{name}.wav"))
    out = dict(now=compare(fault, fixed), back=compare(before, fixed), low=low(fault, fixed), was=low(before, fixed))
    with open(path + ".part", "w") as f:
        json.dump(out, f)
    os.replace(path + ".part", path)
    return name, out


def write(path, x):
    with wave.open(path, "wb") as f:
        f.setnchannels(2)
        f.setsampwidth(3)
        f.setframerate(RATE)
        i = np.clip(np.round(x * 8388607), -8388608, 8388607).astype("<i4")
        f.writeframes(i.reshape(-1, 1).view("u1").reshape(-1, 4)[:, :3].tobytes())


def pair(work, number, name, at, chance):
    """Fifteen seconds of both, equally loud, called 1 and 2 by chance."""
    a, b = (np.array(load(f"{work}/keep/{name}-{s}.wav")[int(at * RATE):int((at + CUT) * RATE)], float) for s in ("fault", "fixed"))
    la, lb = (loudness(look(x)[1]) for x in (a, b))
    aim = min(la, lb, -16.0)
    a, b = a * 10 ** ((aim - la) / 20), b * 10 ** ((aim - lb) / 20)
    down = 0.89 / max(np.abs(a).max(), np.abs(b).max(), 0.89)
    fade = np.minimum(1, np.minimum(np.arange(len(a)), np.arange(len(a))[::-1]) / 480)[:, None]
    order = [("as it is now", a), ("repaired", b)]
    chance.shuffle(order)
    for n, (_, x) in enumerate(order, 1):
        write(f"{work}/pairs/{number}-{name}-{n}.wav", x * fade * down)
    return f"{number}-{name}: 1 is {order[0][0]}, 2 is {order[1][0]} (from {at:.1f} s; {la:.1f} and {lb:.1f} LUFS before they were made equal)"


def main():
    cpus, work = int(sys.argv[1]), sys.argv[2]
    for d in ("bands", "pairs"):
        os.makedirs(f"{work}/{d}", exist_ok=True)
    group, groups, stand = 0, {}, set()
    for line in open(f"{work}/result.txt"):
        if line.startswith("=== GROUP"):
            group = int(line.split()[2].rstrip(":"))
        elif line.startswith("=== "):
            group = 0
        m = re.match(r"(\S+)\.song \(", line)
        if group and m:
            name = os.path.basename(m[1])
            groups[name] = group
            if "stand-ins" in line:
                stand.add(name)
    names = [n for n in groups if os.path.exists(f"{work}/keep/{n}-fixed.wav")]
    done, bad = {}, 0
    with cf.ProcessPoolExecutor(cpus) as pool:
        for job in [pool.submit(song, work, n) for n in names]:
            try:
                name, out = job.result()
                done[name] = out
            except Exception as e:  # (one song must not take the others with it)
                bad += 1
                print(f"DID NOT RUN: {e!r}")
    rank = lambda n: -done[n]["now"]["thirds"]
    for g in (1, 2):
        print(f"\n=== GROUP {g}: thirds of an octave once equally loud, average / largest twentieth in dB; then the repair against now, in ranges")
        for n in sorted((n for n in done if groups[n] == g), key=rank):
            o = done[n]
            ranges = "  ".join(f"{lo}-{hi}: {d:+.1f} ({r:.0f})" for (lo, hi), (d, r) in zip(GROUPS, o["low"]))
            print(f"{n}: against now {o['now']['thirds']:.2f} / {o['now']['most']:.1f}, {o['now']['louder']:+.1f} LU | against before 12 December "
                  f"{o['back']['thirds']:.2f} / {o['back']['most']:.1f}, {o['back']['louder']:+.1f} LU | {ranges}")
    print("\n=== DOESN'T GO BACK: more than 1 dB on average, or 0.5 LU, away from how it was")
    for n in sorted(done, key=lambda n: -done[n]["back"]["thirds"]):
        b = done[n]["back"]
        if b["thirds"] > 1.0 or abs(b["louder"]) > 0.5:
            print(f"{n}: {b['thirds']:.2f} / {b['most']:.1f} dB, {b['louder']:+.1f} LU; most at {b['at']:.1f} s ({b['there']:.2f} dB); ranges {done[n]['was']}")
    first = [n for n in sorted(done, key=rank) if groups[n] == 1 and n not in stand][:3]
    second = [n for n in sorted(done, key=rank) if groups[n] == 2]
    chance = random.SystemRandom()
    key = [pair(work, i, n, done[n]["now"]["at"], chance) for i, n in enumerate(first + second, 1)]
    with open(f"{work}/pairs/KEY.txt", "w") as f:
        f.write("\n".join(key) + "\n")
    print(f"\n{len(done)} songs compared, {len(key)} pairs written")
    sys.exit(1 if bad or not done or len(done) != len(names) else 0)


if __name__ == "__main__":
    main()

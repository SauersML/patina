"""wheel_over.py KEEP: for each NAME-before.wav and NAME-after.wav, the peak ahead of the output stage and the time over the limit.
The last thing the engine does is a tanh, so a sample y in the file was atanh(y) ahead of it, and 0 dB ahead of it is tanh(1), -2.37 dBFS.
Rule (golden-ears and maestro, set before anybody looked): a song passes if its true peak stays under that. Otherwise it passes if its
highest peak is squashed by at most 0.5 dB more than before AND the time over the limit grows by at most 10 ms per minute of song.
Not for songs with `limit` or `clip`, which bypass the tanh. Exit code 0 if everything was measured, whatever the verdicts."""
import array, glob, math, os, sys
RATE, LIMIT = 48000, math.tanh(1.0)
db = lambda v: 20 * math.log10(max(v, 1e-30))


def kaiser(x):
    s = t = 1.0
    for k in range(1, 40):
        t *= (x / 2 / k) ** 2
        s += t
    return s


# The points a quarter, a half and three quarters of the way between two samples, as in src/mastering.rs
TAPS = 24
BETWEEN = []
for q in range(1, 4):
    at = [k - (TAPS / 2 - 1) - q / 4 for k in range(TAPS)]
    taps = [math.sin(math.pi * x) / x * kaiser(6 * math.sqrt(max(0.0, 1 - (x / (TAPS / 2)) ** 2))) for x in at]
    BETWEEN.append([t / sum(taps) for t in taps])


def measure(x):
    """(true peak, its second, frames over the limit on either side, frames). A frame counts if its sample or one of the three points
    behind it is over. Only looked at where a sample comes within 6 dB of the limit, or of the highest sample if that is lower."""
    frames = len(x) // 2
    top = max(max(x), -min(x)) if x else 0.0
    near = min(LIMIT, top) / 2
    best, where, over = top, 0.0, bytearray(frames)
    if top == 0.0:
        return 0.0, 0.0, over
    pad = array.array("f", [0.0] * TAPS)
    for side in (0, 1):
        y = pad + x[side::2] + pad
        for i in range(TAPS, TAPS + frames):
            v = abs(y[i])
            if v < near and abs(y[i + 1]) < near:
                continue
            p = v
            around = y[i - TAPS // 2 + 1:i + TAPS // 2 + 1]
            for taps in BETWEEN:
                p = max(p, abs(sum(s * t for s, t in zip(around, taps))))
            if p > LIMIT:
                over[i - TAPS] = 1
            if p >= best:
                best, where = p, (i - TAPS) / RATE
    return best, where, over


def places(over):
    """The stretches over the limit, with less than 10 ms between them taken as one: (start s, ms over in it), the worst first."""
    found, last = [], -RATE
    at = over.find(1)
    while at >= 0:
        if at - last > RATE // 100:
            found.append([at / RATE, 0])
        found[-1][1] += 1
        last = at
        at = over.find(1, at + 1)
    return sorted(((s, n / RATE * 1000) for s, n in found), key=lambda p: -p[1])


def squash(y):
    y = min(y, 0.9999999)
    return db(math.atanh(y) / y) if y > 1e-6 else 0.0


def read(path):
    return array.array("f", open(path, "rb").read()[44:])


if __name__ == "__main__":
    keep = sys.argv[1]
    names = sorted(os.path.basename(f)[:-len("-after.wav")] for f in glob.glob(f"{keep}/*-after.wav"))
    bad = 0 if names else 1
    print(f"\n=== peaks by the rule: limit {db(LIMIT):.2f} dBFS in the file is 0 dB ahead of the tanh")
    for name in names:
        if not os.path.exists(f"{keep}/{name}-before.wav"):
            print(f"{name}: DID NOT RUN, no render from before")
            bad = 1
            continue
        got = {}
        for t in ("before", "after"):
            x = read(f"{keep}/{name}-{t}.wav")
            peak, where, over = measure(x)
            ms, minutes = sum(over) / RATE * 1000, len(over) / RATE / 60
            got[t] = (peak, squash(peak), ms, minutes)
            ahead = db(math.atanh(min(peak, 0.9999999)))
            worst = ", ".join(f"{s:.2f} s ({n:.1f} ms)" for s, n in places(over)[:4])
            print(f"{name} {t}: " + ("silent" if db(peak) < -60 else
                  f"true peak {db(peak):.2f} dBFS at {where:.2f} s, {ahead:+.2f} dB ahead of the tanh, squashed by {squash(peak):.2f} dB; "
                  f"{ms:.1f} ms over in {len(places(over))} places{', worst: ' + worst if worst else ''}"))
        (_, was, ms0, _), (peak, now, ms1, minutes) = got["before"], got["after"]
        more, grown = now - was, (ms1 - ms0) / minutes
        under = peak < LIMIT
        passes = under or (more <= 0.5 and grown <= 10)
        print(f"    {'PASSES' if passes else 'TOO LOUD'}: {'under' if under else 'over'} the limit; highest peak squashed by {more:+.2f} dB, "
              f"time over the limit {grown:+.1f} ms per minute")
    sys.exit(bad)

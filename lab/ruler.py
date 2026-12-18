"""ruler.py FILM.mov [--self]: faults a machine can put into the sound, measured in the raw recording, before it is packed.
HOLES     2 ms or more of nothing between the first and the last sound.
TWICE     the very same samples again within a second.
SHIFTED   the song goes round every 32 beats: each second is laid over the same second one round later. If a block was lost
          or came twice, everything after it lies too early or too late, and it shows for a whole round.
CLIPPED   samples at full scale.
--self plants such faults into a copy and says whether they are found."""
import subprocess, sys
import numpy as np
SR = 48000; ROUND = 32 * 60 / 112 * SR


def read(f):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-vn", "-ac", "2", "-ar", str(SR), "-f", "s16le", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.int16).reshape(-1, 2)


def runs(flag):
    e = np.flatnonzero(np.diff(np.r_[0, flag.astype(np.int8), 0])); return list(zip(e[::2], e[1::2]))


def holes(A):
    top = np.abs(A.astype(np.int32)).max(1); loud = np.flatnonzero(top > 33); end = loud[-1] - int(.3 * SR)        # (the last 0.3 s fade out)
    return [(a / SR, (b - a) / SR * 1000) for a, b in runs(top < 10) if b - a >= 96 and loud[0] < a < end]


def twice(A, w=48):
    """windows of w samples that are the same, sample for sample, at most a second apart"""
    x = (A[:, 0].astype(np.int64) * 65536 + A[:, 1]).astype(np.uint64); n = len(x) - w + 1
    k = np.random.default_rng(1).integers(1, 2 ** 63, w, dtype=np.uint64) | np.uint64(1)
    h = np.zeros(n, np.uint64)
    for i in range(w): h += x[i:i + n] * k[i]
    c = np.cumsum(np.r_[0, np.diff(x.astype(np.int64)) != 0]); alive = (c[w - 1:] - c[:n]) > w // 2                    # not silence, not a held value
    at = np.flatnonzero(alive); o = at[np.argsort(h[at], kind="stable")]; g = h[o]
    s = (g[1:] == g[:-1]) & (o[1:] - o[:-1] <= SR); a, b = o[:-1][s], o[1:][s]; q = np.argsort(b); a, b = a[q], b[q]
    out = []
    for i, j in zip(a, b):
        if out and j - out[-1][1] <= w and j - i == out[-1][2]: out[-1][1] = j
        else: out.append([j, j, j - i])
    return [(p / SR, int(l), int(q - p + w)) for p, q, l in out]


def shifted(A, step=.5, long=1.0, reach=6000):
    m = A.mean(1); m = np.diff(m, prepend=0.); N = int(long * SR); F = 1 << int(np.ceil(np.log2(N + 2 * reach))); win = np.hanning(N); D = []
    first = int(np.flatnonzero(np.abs(A).max(1) > 33)[0])
    for i in range(first, len(m) - int(ROUND) - N - reach, int(step * SR)):
        j = i + int(round(ROUND)); a = np.fft.rfft(m[i:i + N] * win, F); b = np.fft.rfft(m[j - reach:j + N + reach], F)
        c = b * np.conj(a); c = np.fft.irfft(c / (np.abs(c) + 1e-9 * np.abs(c).max() + 1e-12) ** .7, F)[:2 * reach + 1]
        k = int(c.argmax()); z = np.abs(c).copy(); z[max(0, k - 60):k + 61] = 0; D.append((i / SR, k - reach, c[k] / (z.max() + 1e-12)))
    D = np.array(D); sure = D[:, 2] > 1.3; mid = np.median(D[sure, 1]) if sure.any() else 0; D[:, 1] -= mid
    out = []
    for t, d, q in D[sure]:
        if abs(d) < 24: continue
        if out and abs(out[-1][2] - d) <= 3 and t - out[-1][1] <= 3: out[-1][1] = t; out[-1][3] += 1
        else: out.append([t, t, d, 1])
    return len(D), int(sure.sum()), int((np.abs(D[sure, 1]) < 24).sum()), [(round(a, 1), round(b, 1), int(d), n) for a, b, d, n in out if n >= 4]


def check(A, name):
    print(f"== {name}: {len(A) / SR:.2f} s")
    H = holes(A); print(f"  HOLES: {len(H)}, together {sum(h[1] for h in H):.0f} ms", " ".join(f"{t:.3f} s: {ms:.1f} ms |" for t, ms in H[:40]))
    T = twice(A); print(f"  TWICE: {len(T)}", " ".join(f"{t:.3f} s: {n} samples, the same as {l} before |" for t, l, n in T[:20]))
    n, sure, ok, S = shifted(A); print(f"  SHIFTED: {len(S)}; {n} places laid over the next round, {sure} clear, {ok} of them exactly on it", " ".join(f"| {a} to {b} s and a round later: {d:+d} samples ({c} places)" for a, b, d, c in S[:12]))
    p = np.abs(A.astype(np.int32)).max(1); print(f"  CLIPPED: {int((p >= 32767).sum())} samples; loudest {20 * np.log10(p.max() / 32768):.2f} dB at {p.argmax() / SR:.2f} s")
    return H, T, S


A = read(sys.argv[1]); check(A, "the recording")
if "--self" in sys.argv:
    s = lambda t: int(t * SR); near = lambda x, t, by=.05: any(abs(v[0] - t) < by for v in x); good = []
    H, T, S = check(np.r_[A[:s(50.3)], A[s(50.3) + 512:]], "planted: 512 samples lost at 50.3 s"); good.append(any(abs(d + 512) < 4 for _, _, d, _ in S))
    H, T, S = check(np.r_[A[:s(60.2) + 1024], A[s(60.2):]], "planted: 1024 samples twice at 60.2 s"); good.append(near(T, 60.2 + 1024 / SR) and any(abs(d - 1024) < 4 for _, _, d, _ in S))
    B = A.copy(); B[s(70.4):s(70.4) + 128] = 0; B[s(90.1):s(90.1) + 480] = B[s(90.1) - 480:s(90.1)]
    H, T, S = check(B, "planted: 128 silent at 70.4 s; at 90.1 s the last 480 again in place of the right ones"); good += [near(H, 70.4), near(T, 90.1)]
    print("SELF-TEST:", "all four found" if all(good) else f"NOT ALL FOUND {good}: don't trust this ruler")

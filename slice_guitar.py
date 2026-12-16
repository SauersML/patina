"""Cut the Iowa guitar scales into single notes and check each one's pitch."""
import glob, re, numpy as np
import scalpel as S
SR = 44100
hz = lambda m: 440 * 2 ** ((m - 69) / 12)
want = {("E",40):8,("E",48):12,("A",45):3,("A",48):12,("A",60):5,("D",50):10,("D",60):9,("G",55):5,("G",60):12,("B",59):1,("B",60):12,("B",72):7,("_E",64):8,("_E",72):12}
for (s, lo), n in want.items():
    x = np.load(f"real/guitar-raw-{s}-{lo}.npy").astype(float)
    h = 441; e = np.sqrt(np.mean(x[:len(x) // h * h].reshape(-1, h) ** 2, 1)) + 1e-7
    L = 20 * np.log10(e); rise = L[3:] - np.minimum.accumulate(L)[:-3] * 0 - np.array([L[max(0, i - 8):i + 1].max() for i in range(len(L) - 3)])
    on = []
    for i in np.argsort(-rise):
        if L[i + 3] < L.max() - 30 or rise[i] < 8: continue
        if all(abs(i - j) > 100 for j in on): on.append(i)
        if len(on) == n: break
    on = sorted(on); got = []
    for k, i in enumerate(on):
        a = max(0, i * h - 200); y = x[a:a + 6 * SR]; o = S.onset(y, 0, 5000); y = y[max(0, o - 441):]
        sp, df = S.spectrum(y, 4000, 44100)
        m = lo + k
        p = [S.peak(sp, df, q * hz(m), 0.03 * q * hz(m)) for q in (1, 2, 3)]
        c = [round(1200 * np.log2(v[0] / (q * hz(m)))) if v else None for q, v in zip((1, 2, 3), p)]
        got.append((m, c)); z = np.zeros(6 * SR, np.float32); z[:len(y)] = y[:len(z)]; np.save(f"real/guitar-{s}-{m}.npy", z)
    print(s, lo, "found", len(on), "of", n, got)

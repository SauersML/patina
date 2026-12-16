"""How sure should the fit be of its strings? Every setting on 16 chords of real piano, 16 of real guitar and two made ones.
    sweep_model.py PROCESSES     one line a setting: mean dB from the chord really played (after), from the chord without the
    note (muted), what the untouched partials moved (clear), and on the made chords the waveform error."""
import os
for v in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"): os.environ[v] = "1"
import sys, time, itertools, numpy as np
from multiprocessing import get_context
MADE = {"minor": ([52, 56, 59], 1, -100., 1.), "mute": ([50, 57, 62, 66], 3, 0., 0.)}
GRID = [(1, t, f, 1) for t in (0.5, 1) for f in (1e-4, 1e-3, 1e-2)] + [(2, t, f, g) for t in (0.06, 0.12, 0.25, 0.5) for f in (1e-4, 1e-3, 1e-2) for g in (1, 4)]
def one(job):
    how, inst, case = job; t = time.process_time()
    import operate as O, bench
    if how: 
        import scalpel2 as N; order, tau, floor, gain = how; N.ORDER, N.GAIN = order, gain; O.OPT.update(tau=tau, floor=floor)
    try:
        if inst == "made":
            import same_test as T; x, want, y, *_ = T.case(*MADE[case]); return job, dict(wave=T.apart(want, y), after=bench.dist(y, want)), time.process_time() - t
        r = bench.run(inst, case); return job, {k: r[k] for k in ("before", "after", "best", "muted", "ghost", "clear", "shared")}, time.process_time() - t
    except Exception as e: return job, dict(error=repr(e)[:80]), time.process_time() - t
if __name__ == "__main__":
    import bench
    hows = [None] + GRID
    jobs = [(h, i, c) for h in hows for i, cs in (("rp", bench.CASES), ("rg", bench.CASES), ("made", MADE)) for c in cs]
    got = {}
    # a fresh process a setting: the solver is chosen by import
    with get_context("spawn").Pool(int(sys.argv[1]), maxtasksperchild=1) as pool:
        for job, r, t in pool.imap_unordered(one, jobs): got[job] = r, t
    m = lambda h, i, k: np.nanmean([got[h, i, c][0].get(k, np.nan) for c in (bench.CASES if i != "made" else MADE)])
    print(f"{'order tau doubt gain':<24}|{'piano after':>12}{'best':>6}{'muted':>7}{'clear':>7} |{'guitar after':>13}{'best':>6}{'muted':>7}{'clear':>7} |{'made minor':>11}{'mute':>7} | cpu s")
    for h in sorted(hows, key=lambda h: m(h, "rp", "after") + m(h, "rg", "after")):
        bad = [r["error"] for (a, *_), (r, _) in got.items() if a == h and "error" in r]
        print(f"{str(h or 'as it was'):<24}|{m(h, 'rp', 'after'):12.2f}{m(h, 'rp', 'best'):6.2f}{m(h, 'rp', 'muted'):7.2f}{m(h, 'rp', 'clear'):7.2f} |{m(h, 'rg', 'after'):13.2f}{m(h, 'rg', 'best'):6.2f}{m(h, 'rg', 'muted'):7.2f}{m(h, 'rg', 'clear'):7.2f} |"
              + "".join(f"{got[h, 'made', c][0].get('wave', np.nan):{w}.1f}" for c, w in (("minor", 11), ("mute", 7))) + f" | {np.mean([t for (a, *_), (_, t) in got.items() if a == h]):.1f}", *bad[:1])
    print("\nevery chord, piano then guitar, before / as it was / the five best settings")
    top = sorted(GRID, key=lambda h: m(h, "rp", "after") + m(h, "rg", "after"))[:5]; print(top)
    for i in ("rp", "rg"):
        for c in bench.CASES: print(f"{i} {c:<12}", f"{got[None, i, c][0].get('before', np.nan):5.1f}", *(f"{got[h, i, c][0].get('after', np.nan):5.1f}" for h in [None] + top))

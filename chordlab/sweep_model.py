"""How sure should the fit be of its strings? Every setting on 16 chords of patina's grand piano, 16 of its steel guitar and two made ones.
Its nylon guitar and felt piano are not used here: they are the check afterwards.
    sweep_model.py PROCESSES [MINUTES]     every result at once as a line of JSON: setting, instrument, chord, numbers, cpu seconds, GB.
After MINUTES (90) it starts nothing more and makes its table from the chords that every setting has done. The chords come one after another,
all settings of each, so that a sweep cut short still compares like with like; the old solver, which needs the most memory, comes last.
The table: mean dB from the chord really played (after), from the chord without the note (muted), what the untouched partials moved (clear),
and on the made chords the waveform error."""
import os
for v in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"): os.environ[v] = "1"
import json, resource, sys, time, numpy as np
from multiprocessing import get_context, TimeoutError as Late
MADE = {"minor": ([52, 56, 59], 1, -100., 1.), "mute": ([50, 57, 62, 66], 3, 0., 0.)}
GRID = [(1, t, f, 1) for t in (0.5, 1) for f in (1e-4, 1e-3, 1e-2)] + [(2, t, f, g) for t in (0.06, 0.12, 0.25, 0.5) for f in (1e-4, 1e-3, 1e-2) for g in (1, 4)]
FIRST = "minor-strum seventh open4 third fifth-low quiet-third loud-third minor root fifth minor-room wide-room fifth-in-3 octave open4-oct octave-low".split()
def one(job):
    how, inst, case = job; t = time.process_time(); done = lambda r: (job, r, time.process_time() - t, resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1e9 if sys.platform == "darwin" else 1e6))
    try:
        import operate as O, bench
        if how:
            import scalpel2 as N; order, tau, floor, gain = how; N.ORDER, N.GAIN = order, gain; O.OPT.update(tau=tau, floor=floor)
        if inst == "made":
            import same_test as T; x, want, y, *_ = T.case(*MADE[case]); return done(dict(wave=T.apart(want, y), after=bench.dist(y, want)))
        r = bench.run(inst, case); return done({k: r[k] for k in ("before", "after", "best", "muted", "ghost", "clear", "shared")})
    except Exception as e: return done(dict(error=repr(e)[:80]))
def gather(work, jobs, processes, minutes):
    """The results that came in time. A process that the system kills loses its job, and nothing waits for it longer than that."""
    got, end = {}, time.time() + 60 * minutes
    with get_context("spawn").Pool(processes, maxtasksperchild=1) as pool:      # a fresh process a job: the solver is chosen by import
        it = pool.imap_unordered(work, jobs)
        while time.time() < end:
            try: job, r, cpu, gb = it.next(timeout=max(0.1, end - time.time()))
            except StopIteration: break
            except Late: break
            got[job] = r, cpu; print(json.dumps([job[0], *job[1:], {k: round(float(v), 3) if k != "error" else v for k, v in r.items()}, round(cpu, 1), round(gb, 2)]), flush=True)
    return got
def table(got, jobs, cases):
    lost = [j for j in jobs if j not in got]; print(f"\n{len(got)} of {len(jobs)} done;", "missing, the first ones: " + str(lost[:6]) if lost else "none missing")
    full = {i: [c for c in cs if all((h, i, c) in got for h in GRID)] for i, cs in (("pg", cases), ("ps", cases), ("made", MADE))}; print("chords that every setting has done:", {i: len(c) for i, c in full.items()})
    if not full["pg"] or not full["ps"]: return print("too few for a table")
    def m(h, i, k):
        v = [got.get((h, i, c), ({}, 0))[0].get(k, np.nan) for c in full[i]]; return np.mean(v) if v else np.nan      # one missing or failed: nan, seen at once
    order = sorted(GRID, key=lambda h: np.nan_to_num(m(h, "pg", "after") + m(h, "ps", "after"), nan=99))
    print(f"{'order tau doubt gain':<24}|{'piano after':>12}{'best':>6}{'muted':>7}{'clear':>7} |{'guitar after':>13}{'best':>6}{'muted':>7}{'clear':>7} |{'made minor':>11}{'mute':>7} | cpu s")
    for h in [None] + order:
        bad = [r["error"] for (a, *_), (r, _) in got.items() if a == h and "error" in r]; cpu = [t for (a, *_), (_, t) in got.items() if a == h]
        print(f"{str(h or 'as it was'):<24}|" + " |".join("".join(f"{m(h, i, k):{w}.2f}" for k, w in zip(("after", "best", "muted", "clear"), ws)) for i, ws in (("pg", (12, 6, 7, 7)), ("ps", (13, 6, 7, 7))))
              + " |" + "".join(f"{got.get((h, 'made', c), ({}, 0))[0].get('wave', np.nan):{w}.1f}" for c, w in (("minor", 11), ("mute", 7))) + f" | {np.mean(cpu) if cpu else np.nan:.1f}", *bad[:1])
    top = order[:5]; print("\nevery chord, before / as it was / the five best settings\n", top)
    for i in ("pg", "ps"):
        for c in full[i]: print(f"{i} {c:<12}", *(f"{got.get((h, i, c), ({}, 0))[0].get(k, np.nan):5.1f}" for h, k in [(top[0], "before"), (None, "after")] + [(h, "after") for h in top]))
if __name__ == "__main__":
    import bench
    assert sorted(FIRST) == sorted(bench.CASES)
    chords = [("made", c) for c in MADE] + [(i, c) for c in FIRST for i in ("pg", "ps")]; jobs = [(h, *c) for hs in (GRID, [None]) for c in chords for h in hs]
    print(len(jobs), "calculations,", sys.argv[1], "at a time", flush=True); table(gather(one, jobs, int(sys.argv[1]), float(sys.argv[2]) if len(sys.argv) > 2 else 90), jobs, FIRST)

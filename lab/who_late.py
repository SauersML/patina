"""who_late.py: lab only. Reads what late.c has written down and says for every hole in the film's sound who was late."""
import os

import numpy as np

from holes import RATE, holes


def who(out, began):
    b = np.loadtxt(os.path.join(out, "blocks.csv"), delimiter=",", ndmin=2)
    t = open(os.path.join(out, "ticks.csv")).read().split()
    ticks = np.array([list(map(float, x.split(","))) for x in t if x.count(",") == 1]).reshape(-1, 2)
    into, done, due, at, frames, _, worked, faults = b.T[:8]
    film = os.path.join(out, "film.mov")
    found = holes(film) if os.path.exists(film) else []
    long_ = frames / RATE
    took, ahead, left = done - into, due - into, due - done
    seen = into >= began
    ms = lambda x: 1000 * x
    print("BLOCKS: %d while filming, %d samples each; Patina takes %.1f ms for one (99 of 100 under %.1f, longest %.1f), that is %.0f %% of the time there is" % (
        seen.sum(), np.median(frames), ms(np.median(took[seen])), ms(np.percentile(took[seen], 99)), ms(took[seen].max()), 100 * np.median(took[seen] / long_[seen])))
    print("   the device asks %.1f ms ahead (at least %.1f); done %.1f ms before it is due (at least %.1f); too late: %d" % (
        ms(np.median(ahead[seen])), ms(ahead[seen].min()), ms(np.median(left[seen])), ms(left[seen].min()), (left[seen] < 0).sum()))
    jump = np.concatenate([[0], at[1:] - at[:-1] - frames[:-1]])
    print("   the device has left out %d times something, together %.0f ms" % ((jump[seen] > 0.5).sum(), jump[seen][jump[seen] > 0.5].sum() / RATE * 1000))
    slow = np.nonzero(seen & (took > 0.4 * long_))[0]
    print("SLOW BLOCKS (over 40 % of their time): " + str(len(slow)) + "; of their time Patina worked %.0f %%, the rest it waited" % (
        100 * worked[slow].sum() / max(took[slow].sum(), 1e-9)))
    for i in sorted(slow, key=lambda i: -took[i])[:12]:
        print("   %8.3f s: took %.1f ms, worked %.1f ms of it, %d new pages" % (into[i] - began, ms(took[i]), ms(worked[i]), faults[i]))
    if len(slow):
        rest = np.setdiff1d(np.nonzero(seen)[0], slow)
        print("   new pages in a slow block: %.0f in the middle, %.0f the most; in all others: %.0f in the middle, 99 of 100 under %.0f" % (
            np.median(faults[slow]), faults[slow].max(), np.median(faults[rest]), np.percentile(faults[rest], 99)))
    path = os.path.join(out, "pieces.csv")
    if os.path.exists(path) and os.path.getsize(path):
        p = np.loadtxt(path, delimiter=",", ndmin=2)
        p = p[p[:, 0] >= began]
        t, own = p[:, 1] - p[:, 0], p[:, 2]
        usual = np.median(t)
        print("ALWAYS THE SAME WORK beside it: %d times, %.2f ms in the middle, 99 of 100 under %.2f, the longest %.1f; over three times the usual: %d, over 5 ms: %d; of the long ones' time it counts as working: %.0f %%" % (
            len(t), ms(usual), ms(np.percentile(t, 99)), ms(t.max()), (t > 3 * usual).sum(), (t > 0.005).sum(),
            100 * own[t > 3 * usual].sum() / max(t[t > 3 * usual].sum(), 1e-9)))
        r = took / np.median(took[seen] / long_[seen]) / long_
        print("   Patina's blocks, for comparison: longest %.0f times the usual, over three times the usual: %d of %d; the same work: longest %.0f times" % (
            r[seen].max(), (r[seen] > 3).sum(), seen.sum(), t.max() / usual))
    here = ticks[ticks[:, 0] >= began] if len(ticks) else ticks
    late = here[:, 1] - here[:, 0]
    print("THE CLOCK BESIDE IT, every 5 ms: woken more than 2 ms late %d times, more than 10 ms %d times, the most %.0f ms" % (
        len(late), (late > 0.01).sum(), ms(late.max()) if len(late) else 0))
    own = np.fromfile(os.path.join(out, "samples.f32"), np.float32)
    own = own[: len(own) // 2 * 2].reshape(-1, 2)
    quiet = np.concatenate([[0], (np.abs(own).max(axis=1) < 1e-6).astype(np.int8), [0]])
    edge = np.diff(quiet)
    a, e, loud = np.nonzero(edge == 1)[0], np.nonzero(edge == -1)[0], np.nonzero(quiet[1:-1] == 0)[0]
    inner = [(x, y - x) for x, y in zip(a, e) if y - x >= 48 and len(loud) and x > loud[0] and y < loud[-1]]
    print("HOLES in what Patina itself gave: %d;  in the film: %d" % (len(inner), len(found)))
    words = []
    for a, n in found[:60]:
        when = began + a / RATE
        near = np.nonzero((due > when - 0.09) & (due < when + n / RATE + 0.06))[0]
        clock = here[(here[:, 1] > when - 0.09) & (here[:, 0] < when + n / RATE + 0.06)] if len(here) else here
        if not len(near):
            print("   %8.3f s %6.1f ms: no block near it" % (a / RATE, ms(n / RATE)))
            continue
        # (The device asks on the thread that makes the sound, so a block that takes too long makes the next request late as well: back to where it began.)
        late_ones = near[left[near] < 0.0005]
        if not len(late_ones):
            word = "RECORDER: all blocks were done at least %.1f ms before they were due" % ms(left[near].min())
        else:
            first = late_ones[0]
            while first > 0 and into[first] - done[first - 1] < 0.0005:
                first -= 1
            span = slice(first, late_ones[0] + 1)
            word = "%s: asked %.1f ms ahead, then %.1f ms of making, %d new pages" % (
                "DEVICE" if ahead[first] < 0.4 * np.median(ahead[seen]) else "PATINA", ms(ahead[first]), ms(took[span].sum()), faults[span].sum())
        words.append(word.split(":")[0])
        print("   " + word)
        print("   %8.3f s %6.1f ms: the slowest block near it took %.1f ms, was asked for %.1f ms ahead, done %+.1f ms before it was due; left out %.0f ms; the clock late by %s" % (
            a / RATE, ms(n / RATE), ms(took[near].max()), ms(ahead[near].min()), ms(left[near].min()), jump[near].clip(0).sum() / RATE * 1000,
            "%.0f ms" % ms((clock[:, 1] - clock[:, 0]).max()) if len(clock) else "nothing"))
    if words:
        print("WHO WAS LATE: " + ", ".join("%s %d" % (w, words.count(w)) for w in sorted(set(words))))
    return len(found)


if __name__ == "__main__":
    import json
    import sys
    with open(os.path.join(sys.argv[1], "marks.json")) as f:
        who(sys.argv[1], json.load(f)["began"])

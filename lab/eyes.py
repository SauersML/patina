"""What the trials on Windows, Linux and a Mac need: is it another page, and what does the program's log say?"""
import re
import time

from PIL import ImageChops

OTHER = 0.03


def middle(picture):
    """The panel's middle, small and grey. (Without the scope, the needle and the keys, which move by themselves.)"""
    w, _ = picture.size
    return picture.convert("L").crop((20, 110, w - 20, 600)).reduce(4)


def differ(a, b):
    """Which part of the picture is another one? Faint changes count too."""
    strong = ImageChops.difference(a, b).histogram()
    return sum(strong[13:]) / (a.size[0] * a.size[1])


def until_other(look, click, limit=30):
    """Click; seconds until something new is there, and until it's the very page that stands there two seconds later."""
    before = middle(look())
    time.sleep(0.5)
    itself = differ(before, middle(look()))
    before = middle(look())
    click()
    clicked, first, seen = time.time(), None, []
    while True:
        # (the time before the grab: it shows what was there by then at the earliest)
        at, now = time.time() - clicked, middle(look())
        seen.append((at, now))
        if first is None and differ(before, now) > OTHER:
            first = at
        if first is None and at > limit:
            return "NOT within %d s (%.1f %% is new)" % (limit, 100 * differ(before, now))
        if first is not None and at > first + 2:
            break
        time.sleep(0.01)
    last = seen[-1][1]
    whole = next(at for at, now in seen if differ(now, last) < 0.02)
    return "%.2f s, whole after %.2f s (%.0f %% is new; %.1f %% changes by itself; %d looks)" % (
        first, whole, 100 * differ(before, last), 100 * itself, len(seen))


def lines(path, begin=0, end=None):
    with open(path, "rb") as f:
        f.seek(begin)
        data = f.read() if end is None else f.read(end - begin)
    return data.decode("utf-8", "replace").splitlines()


def pictures(path, begin=0, end=None):
    begun, late, waited = [], [], []
    for line in lines(path, begin, end):
        m = re.match(r"LAB (\d+) frame \d+ waited (\d+)", line)
        if m:
            begun.append(int(m[1]))
            waited.append(int(m[2]))
        m = re.match(r"LAB \d+ done \d+ after (\d+)", line)
        if m:
            late.append(int(m[1]))
    if len(begun) < 3:
        return "%d pictures" % len(begun)
    late.sort()
    gaps = sorted(b - a for a, b in zip(begun, begun[1:]))
    return "%d pictures, one every %d ms in the middle, %d at worst; done after %s ms in the middle, %s at worst; waited %d at worst" % (
        len(begun), gaps[len(gaps) // 2], gaps[-1], late[len(late) // 2] if late else "?", late[-1] if late else "?", max(waited))


def sound(path, begin=0, end=None):
    """Between the first and the last picture there."""
    seen, form = [], r"LAB (\d+) sound (\d+) blocks, largest (\d+), empty (\d+), late (\d+), missing (\d+) us, slowest (\d+) us, lock (\d+) us, priority (-?\d+) then (-?\d+)"
    for line in lines(path, begin, end):
        m = re.match(form, line)
        if m:
            seen.append([int(x) for x in m.groups()])
    if len(seen) < 2 or seen[-1][1] == 0:
        return "no sound"
    a, b = seen[0], seen[-1]
    return ("SOUND: %d blocks in %.1f s; GAPS: %d blocks too late, %.0f ms missing in all, %d times found empty; slowest block %.1f ms, "
            "longest wait for the engine %.1f ms; priority %d, then %d") % (
        b[1] - a[1], (b[0] - a[0]) / 1000, b[4] - a[4], (b[5] - a[5]) / 1000, b[3] - a[3],
        max(x[6] for x in seen[1:]) / 1000, max(x[7] for x in seen[1:]) / 1000, b[8], b[9])


def rest(path):
    return "\n".join("   " + x[:200] for x in lines(path) if x.strip() and not x.startswith("LAB"))

"""mac_ear.py FOLDER: lab only. How loud ear.raw is before Space, while it plays and after the stop, if it was recorded at
all. (Silence means something only if Space was heard.)"""
import array
import sys
from pathlib import Path

folder = Path(sys.argv[1])
raw = folder / "ear.raw"
data = raw.read_bytes() if raw.exists() else b""
if len(data) < 48000 * 8:
    raise SystemExit(f"nothing was recorded ({len(data)} bytes)")
sound = array.array("f", data[: len(data) // 8 * 8])
rate = 2 * 48000
marks = {}
for line in (folder / "marks.txt").read_text().splitlines():
    at, what = line.split(" ", 1)
    marks[what] = float(at)
# (the recording has run until just before now: count from its end)
end = raw.stat().st_mtime


def part(a, b):
    first = len(sound) - int((end - a) * rate)
    return sound[max(first, 0) : max(first + int((b - a) * rate), 0)]


for name, a, b in [
    ("before Space", marks["start"], marks["Space"] - 0.3),
    ("while it plays", marks["Space"] + 1.0, marks["stop"]),
    ("after the stop", marks["stop"] + 1.0, marks["end"]),
]:
    these = part(a, b)
    loudest = max(map(abs, these), default=0.0)
    print(f"{name}: {len(these) / rate:.1f} s, loudest {loudest:.6f}, {sum(x != 0.0 for x in these)} samples not zero")

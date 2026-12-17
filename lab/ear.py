"""ear.py FOLDER: what was heard in ear.raw, note by note, between the marks of touch.sh. Lab only."""
import sys
from pathlib import Path

import numpy as np

folder = Path(sys.argv[1])
rate, wide, hop = 48000, 4096, 960
data = (folder / "ear.raw").read_bytes()
sound = np.frombuffer(data[: len(data) // 2 * 2], dtype=np.int16).astype(np.float64) / 32768
marks = []
for line in (folder / "marks.txt").read_text().splitlines():
    at, what = line.split(" ", 1)
    marks.append((float(at), what))
zero = marks[0][0]
names = "C C# D D# E F F# G G# A A# B".split()


def heard(i):
    """The note that is heard there, or None."""
    part = sound[i:i + wide]
    if 20 * np.log10(np.sqrt((part**2).mean()) + 1e-9) < -60:
        return None
    power = np.abs(np.fft.rfft(part * np.hanning(wide), 4 * wide))
    step = rate / (4 * wide)
    low, high = int(100 / step), int(1000 / step)
    # the lowest strong partial
    strong = power[low:high] > 0.3 * power[low:high].max()
    first = low + int(np.argmax(strong))
    while power[first + 1] > power[first]:
        first += 1
    key = 69 + 12 * np.log2(first * step / 440)
    return f"{names[round(key) % 12]}{round(key) // 12 - 1}"


events = [(at - zero, f"-- {what}") for at, what in marks]
now, since = "?", 0
for i in range(0, len(sound) - wide, hop):
    note = heard(i)
    # (a change counts when it is still there three looks later)
    if note != now and all(heard(j) == note for j in range(i, min(i + 3 * hop, len(sound) - wide), hop)):
        events.append(((i + wide / 2) / rate, f"   {note or 'silence'}"))
        now = note
print(f"{len(sound) / rate:.1f} s recorded, loudest {np.abs(sound).max():.3f}")
hand = [at - zero for at, what in marks if what.startswith("hand")]
if hand:
    before = data[: int((hand[0] - 0.1) * rate) * 2]
    print(f"before the first hand: {len(before) // 2} samples, {np.count_nonzero(np.frombuffer(before, dtype=np.int16))} of them not zero")
for at, what in sorted(events):
    print(f"{at:7.2f}  {what}")

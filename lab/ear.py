"""ear.py FOLDER: lab only. What the file said and what was heard in ear.raw, between the marks of touching.sh, and
whether that is right. Ends with 1 if something is wrong."""
import re
import sys
from pathlib import Path

folder = Path(sys.argv[1])
marks = {}
for line in (folder / "marks.txt").read_text().splitlines():
    at, what = line.split(" ", 1)
    what, _, says = what.partition(", the file says: ")
    marks[what] = (float(at), says)
wrong = 0


def check(what, right, seen=""):
    global wrong
    wrong += not right
    print(f"{'yes' if right else 'NO '}  {what}{': ' if seen else ''}{seen}")


def says(when):
    return marks[when][1]


pulled = [n for n in re.findall(r"[A-G]#?\d", says("after the pull")) if n != "A3"]
check("in the hand the file stays as it was", says("in the hand") == says("before the pull"), says("in the hand"))
check("let go, one note of the file is another", len(pulled) == 1, says("after the pull"))
check("taken back, the file is as it was", says("after the undo") == says("before the pull"), says("after the undo"))

raw = folder / "ear.raw"
data = raw.read_bytes() if raw.exists() else b""
if len(data) < 48000:
    print(f"nothing was recorded ({len(data)} bytes), so nobody has listened")
    sys.exit(wrong > 0)

import numpy as np

rate, wide, hop = 48000, 4096, 960
whole = np.frombuffer(data[: len(data) // 2 * 2], dtype=np.int16)
sound = whole.astype(np.float64) / 32768
# (a recording begins late and then runs: count from its end)
zero = marks["the recording ends"][0] - len(sound) / rate
names = "C C# D D# E F F# G G# A A# B".split()


def note_at(i):
    """The note that is heard there: its lowest strong partial; None in silence."""
    part = sound[i : i + wide]
    if 20 * np.log10(np.sqrt((part**2).mean()) + 1e-9) < -60:
        return None
    power = np.abs(np.fft.rfft(part * np.hanning(wide), 4 * wide))
    step = rate / (4 * wide)
    low, high = int(100 / step), int(1000 / step)
    first = low + int(np.argmax(power[low:high] > 0.3 * power[low:high].max()))
    while power[first + 1] > power[first]:
        first += 1
    key = round(69 + 12 * np.log2(first * step / 440))
    return f"{names[key % 12]}{key // 12 - 1}"


looks = [(zero + (i + wide / 2) / rate, note_at(i)) for i in range(0, len(sound) - wide, hop)]


def heard(a, b):
    """What is heard for three looks or more between two times, in its order."""
    these, notes = [n for at, n in looks if a <= at < b], []
    for i in range(len(these) - 2):
        n = these[i]
        if these[i + 1] == n and these[i + 2] == n and notes[-1:] != [n or "silence"]:
            notes.append(n or "silence")
    return notes


def after(what, seconds, late=0.0):
    at = marks[what][0]
    return heard(at + late, at + seconds)


start, hand = marks["start"][0], marks["hand: it holds the A3"][0]
early = whole[max(int((start - zero) * rate), 0) : int((hand - zero) * rate)]
check("not one sample before the first hand", len(early) > 5 * rate and not early.any(), f"{len(early) / rate:.1f} s")
check("the held note is heard", "A3" in after("hand: it holds the A3", 1.5), after("hand: it holds the A3", 3.5))
check("Space plays", "A3" in after("Space: from the pointer", 1.5), after("Space: from the pointer", 2.5))
new = after("Space: from the pulled note", 2.5)
tones = [n for n in new if n != "silence"]
in_turn = [n for i, n in enumerate(tones) if i == 0 or tones[i - 1] != n]
# (a note that is written once and repeated is another one in every round)
due = pulled + ["A3"] * ("A3" in says("after the pull"))
check(f"Space at the pulled note: {' and then '.join(due)} is heard", len(pulled) == 1 and in_turn == due, new)
new = after("somebody else writes C4 while it plays", 3.0)
check("what somebody else writes is heard", new[-1:] == ["C4"], new)
new = after("Space: stop", 2.4, 1.0)
check("Space stops it", new == ["silence"], new)
check("Space plays again", "C4" in after("Space: again", 2.4), after("Space: again", 2.4))

one, both = "Shift-Space: only the upper track", "Shift-Space: both again"
if one in marks:
    new = after(one, 2.9)
    check("Shift-Space plays only the upper track", set(new) - {"silence"} == {"E5"}, new)
    new = after(both, 2.9)
    check("and once more brings the lower one back", [n for n in new if n != "silence"][-1:] == ["A3"], new)

print(f"\n{len(sound) / rate:.1f} s recorded, loudest {np.abs(sound).max():.3f}; the seconds since the start:")
events = [(at - start, f"-- {what}") for what, (at, _) in marks.items()]
before = "?"
for i, (at, note) in enumerate(looks[:-2]):
    if note != before and looks[i + 1][1] == note and looks[i + 2][1] == note:
        events.append((at - start, f"   {note or 'silence'}"))
        before = note
for at, what in sorted(events):
    print(f"{at:7.2f}  {what}")
sys.exit(wrong > 0)

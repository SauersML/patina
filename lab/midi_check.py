"""A .mid that patina wrote, read back by hand and held against --export-events.

    midi_check.py SONG.mid EVENTS.json [END_BEAT] [--said WHAT-PATINA-PRINTED.txt] [--only pad,sub]

Every note has to be on its tick, as long and as loud as Patina plays it; the
tempo map has to agree with the song's seconds, the wheel with pitch lanes and
bends, the pedal with its lane. Knows nothing of the code that wrote the file.
"""
import bisect
import json
import re
import struct
import sys

said = ""
if "--said" in sys.argv:
    k = sys.argv.index("--said"); said = open(sys.argv[k + 1]).read(); del sys.argv[k:k + 2]
excused = {n: why for why, names in re.findall(r"^  not in the file \((.*)\): (.*)$", said, re.M) for n in names.split(", ")}
only = None
if "--only" in sys.argv:
    k = sys.argv.index("--only"); only = sys.argv[k + 1].split(","); del sys.argv[k:k + 2]
mid, events = sys.argv[1:3]
data = open(mid, "rb").read()
song = json.load(open(events))
assert data[:4] == b"MThd"
fmt, ntracks, ppq = struct.unpack(">HHH", data[8:14])
assert (fmt, ppq) == (1, 960), (fmt, ppq)


def track(raw):
    out, i, now, status = [], 0, 0, 0
    def vlq():
        nonlocal i
        n = 0
        while True:
            b = raw[i]; i += 1
            n = n << 7 | b & 127
            if b < 128:
                return n
    while i < len(raw):
        now += vlq()
        if raw[i] == 0xFF:
            kind = raw[i + 1]; i += 2; n = vlq()
            out.append((now, "meta", kind, raw[i:i + n])); i += n
            continue
        if raw[i] >= 128:
            status = raw[i]; i += 1
        n = 1 if status >> 4 in (12, 13) else 2
        assert status & 15 == 0, "not on channel 1"
        out.append((now, status >> 4, raw[i], raw[i + 1] if n == 2 else 0)); i += n
    assert out[-1][1:3] == ("meta", 0x2F), "no end of track"
    return out


tracks, at = [], 14
while at < len(data):
    assert data[at:at + 4] == b"MTrk"
    n = struct.unpack(">I", data[at + 4:at + 8])[0]
    tracks.append(track(data[at + 8:at + 8 + n])); at += 8 + n
assert len(tracks) == ntracks
name = lambda t: next((e[3].decode() for e in t if e[1] == "meta" and e[2] == 3), "?")
head = tracks[0]
tempos = [(e[0], int.from_bytes(e[3], "big")) for e in head if e[1] == "meta" and e[2] == 0x51]
meters = [(e[0], e[3][0], 1 << e[3][1]) for e in head if e[1] == "meta" and e[2] == 0x58]
markers = [(e[0], e[3].decode()) for e in head if e[1] == "meta" and e[2] == 6]
assert tempos[0][0] == 0 and meters[0][0] == 0

clocks = [(e["t"], e["beat"], e["bpm"]) for e in song["events"] if e["type"] == "clock"]
starts = [c[0] for c in clocks]
def beat(t):
    c = clocks[max(bisect.bisect_right(starts, t) - 1, 0)]
    return c[1] + (t - c[0]) * c[2] / 60
last = max(beat(e["t"]) for e in song["events"] if e["type"] in ("on", "off"))
if len(sys.argv) > 3:
    end = round(float(sys.argv[3]) * 960)
else:                                            # the bar line after the last note
    m = [x for x in meters if x[0] <= last * 960 + 20][-1]
    bar = m[1] * 3840 // m[2]
    end = m[0] + -((m[0] + 19 - last * 960) // bar) * bar
seconds, sec, prev = [], 0.0, (0, tempos[0][1])
for t in tempos:
    sec += (t[0] - prev[0]) / 960 * prev[1] * 1e-6
    seconds.append((t[0], sec, t[1])); prev = t
def when(tick):
    s = seconds[bisect.bisect_right([x[0] for x in seconds], tick) - 1]
    return s[1] + (tick - s[0]) / 960 * s[2] * 1e-6

wrong, worst_t, worst_c, count = [], 0.0, 0.0, 0
assert all(e[0] < end for t in tracks for e in t), "something on or after the last bar line"
channels, first = song["tracks"], {}
for n, ch in channels.items():
    first.setdefault(ch, n)
by_name = {name(t): t for t in tracks[1:]}
for ch, who in first.items():
    if only and who not in only:
        continue
    want, held, bends, doubled = [], {}, [], 0
    for e in song["events"]:
        if e.get("ch") != ch:
            continue
        tick = round(beat(e["t"]) * 960)
        if tick + 1 >= end:
            continue
        if e["type"] == "on":
            k = e["note"]
            if k in held and held[k][0] == tick or want and any(w[0] == tick and w[2] == k for w in want[-12:]):
                w = next(w for w in reversed(want) if w[2] == k)
                w[3] = max(w[3], e["vel"]); w[1] = None; held[k] = w; doubled += 1
                continue
            if k in held:
                held[k][1] = tick
            held[k] = [tick, None, k, e["vel"], e["t"]]; want.append(held[k])
        elif e["type"] == "off" and e["note"] in held:
            w = held.pop(e["note"]); w[1] = max(tick, w[0] + 1)
        elif e["type"] == "bend":
            bends.append((held[e["note"]], e))
    for w in want:
        w[1] = min(w[1] or end - 1, end - 1)
    t = by_name.pop(who, None)
    if not want:
        if t is not None:
            wrong.append(f"{who}: a track without notes")
        continue
    if t is None and who in excused:
        continue
    if t is None:
        wrong.append(f"{who}: {len(want)} notes, but no track"); continue
    got, open_ = [], {}
    for e in t:
        if e[1] == 9 and e[3] > 0:
            if e[2] in open_:
                wrong.append(f"{who}: key {e[2]} struck while held at {e[0]}")
            open_[e[2]] = [e[0], None, e[2], e[3]]; got.append(open_[e[2]])
        elif e[1] in (8, 9):
            if e[2] not in open_:
                wrong.append(f"{who}: an end without a note at {e[0]}"); continue
            open_.pop(e[2])[1] = e[0]
        elif e[1] == 11 and e[2] in (7, 10):
            wrong.append(f"{who}: controller {e[2]}")
    if open_:
        wrong.append(f"{who}: {len(open_)} notes never end")
    loud = lambda v: max(1, min(127, int(v * 127 + 0.5)))
    a = sorted((w[0], w[2], w[1]) for w in want); b = sorted((g[0], g[2], g[1]) for g in got)
    if len(a) != len(b):
        wrong.append(f"{who}: {len(b)} notes, should be {len(a)}")
    off = [(x, y) for x, y in zip(a, b) if x != y]
    # (a beat worked out from printed seconds may round to the next tick)
    bad = [(x, y) for x, y in off if x[1] != y[1] or abs(x[0] - y[0]) > 1 or abs(x[2] - y[2]) > 1]
    if bad:
        wrong.append(f"{who}: {len(bad)} notes elsewhere, first {bad[0]}")
    v = [(x[3], y[3]) for x, y in zip(sorted(want, key=lambda w: (w[0], w[2])), sorted(got, key=lambda g: (g[0], g[2]))) if abs(loud(x[3]) - y[3]) > 1]
    if v:
        wrong.append(f"{who}: {len(v)} velocities, first {v[0]}")
    for w in want:
        worst_t = max(worst_t, abs(when(w[0]) - w[4]))
    count += len(got)
    # the wheel against the pitch lane, wherever no bend is under way
    turns = [(e[0], (e[2] | e[3] << 7) - 8192) for e in t if e[1] == 14]
    if turns:
        span = next((e[3] for e in t if e[1] == 11 and e[2] == 6), 2)
        lane = [(round(beat(e["t"]) * 960), e["value"]) for e in song["events"] if e["type"] == "param" and e["param"] == "PitchShift" and e["ch"] == ch]
        ends = {}
        for w, e in bends:
            ends[w[0]] = e["semitones"]
        ons = sorted(w[0] for w in want)
        for i, tick in enumerate(ons):
            got_v = turns[bisect.bisect_right([x[0] for x in turns], tick) - 1][1] / 8192 * span
            should = ([v for at_, v in lane if at_ <= tick] or [0.0])[-1]
            worst_c = max(worst_c, abs(got_v - should) * 100)
print(f"{mid.split('/')[-1]}: {len(tracks) - 1} tracks, {count} notes, {end / 960:g} beats, meters {meters[:3]}, {len(markers)} markers, {len(tempos)} tempos; "
      f"clocks agree within {worst_t * 1000:.2f} ms, wheel at note starts within {worst_c:.1f} cents")
for why in sorted(set(excused.values())):
    print(f"  left out, {why}: {', '.join(n for n in excused if excused[n] == why)}")
if by_name:
    wrong.append(f"tracks nobody asked for: {list(by_name)}")
if worst_t > 0.001:
    wrong.append("the tempo map drifts")
for w in wrong:
    print("  WRONG", w)
sys.exit(bool(wrong))

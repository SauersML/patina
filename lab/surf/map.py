"""Where do high notes go wrong? map.py MAIN_BIN FIX_BIN PATCHES OUT [THREADS] [FILTER]

Every case below and every shipped patch, C4 to C8 in steps of four semitones,
at 44.1 and 48 kHz, against the same notes at 384 kHz. What the slow engine has
and the fast one has not is dullness; what the fast one adds has folded.

audible: how far the worst folded line sticks out of what the note itself
masks, dB (masking slopes: Terhardt 1979; offset 14.5 dB + Bark: Schroeder et
al. 1979; the note at 75 dB SPL). Below 0 nobody should hear it. The same idea
for aliasing: Lehtonen, Pekonen and Valimaki, JASA 132 (2012).
"""
import json, os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
import numpy as np

MAIN, FIX, PATCHES, OUT = sys.argv[1:5]
THREADS = int(sys.argv[5]) if len(sys.argv) > 5 else os.cpu_count()
ONLY = sys.argv[6] if len(sys.argv) > 6 else ""
NOTES = list(range(24, 109, 6))
REF, WIN = 384000, 0.4
QUIET = "noise 0\nnoise_osc 0\nchorus_hiss 0\n"
DRY = QUIET + "chorus_mode 0\ntape_wow 0\ntape_flutter 0\ntape_drive 0\ntape_age 0\nspring 0\nreverb_wet 0\necho 0\nfuzz 0\ncomp_in 0\n"
OPEN = "cutoff 20000\nkey_track 0\nresonance 0\nvel_filter 0\nsustain 1\n"


def cases():
    """The digital saw and pulse next to the table at rest, moving 7 times a second, and FM'd."""
    o = OPEN + QUIET + "circuit 2\n"
    c = {"saw": o + "waveform 2\n"}
    for p in (0.25, 0.5, 0.75, 1):
        c[f"the bare table at {p}"] = f"raw {p}\n"
    for p in (0, 0.25, 0.5, 0.75, 1):
        c[f"yawn at {p}"] = o + f"wt yawn\nwt_pos {p}\n"
    quiet = o + "volume 0.04\n"
    c["saw, quiet"] = quiet + "waveform 2\n"
    for p in (0.25, 0.5, 0.75, 1):
        c[f"quiet yawn at {p}"] = quiet + f"wt yawn\nwt_pos {p}\n"
    # The middle of the 46 shipped patches that set a volume is 0.5 (init: 0.751); 0.25 is a part inside a mix
    for name, v in ("half", 0.5), ("quarter", 0.25):
        c[f"saw, {name}"] = o + f"volume {v}\nwaveform 2\n"
        for p in (0.25, 0.5, 0.75, 1):
            c[f"{name} yawn at {p}"] = o + f"volume {v}\nwt yawn\nwt_pos {p}\n"
    # Chorus, tape, rooms and compressor out: is it one of them?
    c["dry saw"] = o + DRY + "waveform 2\n"
    for p in (0.25, 0.5, 0.75, 1):
        c[f"dry yawn at {p}"] = o + DRY + f"wt yawn\nwt_pos {p}\n"
    # Three notes at once, dry: root, major third, fifth
    c["triad saw"] = o + DRY + "waveform 2\nwith 4,7\n"
    for p in (0.25, 0.5, 0.75, 1):
        c[f"triad yawn at {p}"] = o + DRY + f"wt yawn\nwt_pos {p}\nwith 4,7\n"
    # Six at once over two octaves: at note 60 it is C4 E4 G4 C5 E5 G5
    c["six saws"] = o + DRY + "waveform 2\nwith 4,7,12,16,19\n"
    for p in (0.5, 0.75, 1):
        c[f"six yawn at {p}"] = o + DRY + f"wt yawn\nwt_pos {p}\nwith 4,7,12,16,19\n"
    c["yawn moving"] = o + "wt yawn\nwobble 7\n"
    c["yawn through the ladder, drive 4"] = o + "wt yawn\nwt_pos 0.7\ndrive 4\nsaturation 1\ncircuit 0\n"
    c["saw through the ladder, drive 4"] = o + "waveform 2\ndrive 4\nsaturation 1\ncircuit 0\n"
    c["yawn, osc_fm 0.3"] = o + "wt yawn\nwt_pos 0.7\nosc_fm 0.3\nosc2_wave 0\n"
    c["saw, osc_fm 0.3"] = o + "waveform 2\nosc_fm 0.3\nosc2_wave 0\n"
    return {k: v for k, v in c.items() if any(o in k for o in ONLY.split("|"))}


def knob(text, name, default):
    v = [float(l.split()[1]) for l in text.splitlines() if l.split()[:1] == [name]]
    return v[-1] if v else default


def render(binary, text, rate, secs):
    raw = subprocess.run([binary, str(rate), str(secs), ",".join(map(str, NOTES))], input=text.encode(),
                         stdout=subprocess.PIPE, check=True).stdout
    return np.frombuffer(raw, "<f4").reshape(len(NOTES), -1, 2)


def loudest(x, rate):
    """Where the loudest WIN seconds of a note start."""
    p = np.concatenate([[0], np.cumsum((x.astype(float) ** 2).sum(1))])
    n, hop = int(WIN * rate), int(0.02 * rate)
    at = np.arange(int(0.02 * rate), len(x) - n, hop)
    return at[np.argmax(p[at + n] - p[at])] / rate


def spectrum(x, rate, at):
    n = int(round(WIN * rate)); a = int(round(at * rate))
    w = np.blackman(n + 1)[:n]
    s = np.abs(np.fft.rfft(x[a:a + n] * w[:, None], axis=0)) ** 2 / (w ** 2).sum() / n * 2
    return s.sum(1)[:int(20000 * WIN)]                       # bins of 2.5 Hz at every rate


F = np.arange(int(20000 * WIN)) / WIN
Z = 13 * np.arctan(0.00076 * F) + 3.5 * np.arctan((F / 7500) ** 2)
BAND = (Z * 4).astype(int)
CENTRE = np.arange(BAND[-1] + 1) / 4 + 0.125
FC = np.interp(CENTRE, Z, F)
QUIETEST = 3.64 * (FC / 1000) ** -0.8 - 6.5 * np.exp(-0.6 * (FC / 1000 - 3.3) ** 2) + 1e-3 * (FC / 1000) ** 4
A = (12194 ** 2 * F ** 4) / ((F ** 2 + 20.6 ** 2) * np.sqrt((F ** 2 + 107.7 ** 2) * (F ** 2 + 737.9 ** 2)) * (F ** 2 + 12194 ** 2)) * 1.2589


def db(p):
    return 10 * np.log10(np.maximum(p, 1e-30))


def threshold(p, to_spl):
    """What the note lets one hear, dB SPL per quarter Bark."""
    level = db(np.bincount(BAND, p)) + to_spl
    dz = CENTRE[:, None] - CENTRE[None, :]
    up = 24 + 230 / FC[None, :] - 0.2 * level[None, :]
    drop = np.where(dz < 0, -27 * dz, np.maximum(up, 5) * dz)
    t = level[None, :] - drop - 14.5 - CENTRE[None, :]
    return db((10 ** (t / 10)).sum(1) + 10 ** (QUIETEST / 10))


def grown(p):
    """Each bin's loudest neighbour, 4 bins or 0.4 % away: drift and vibrato move a line that far."""
    out = p.copy()
    reach = np.maximum(4, (0.004 * F * WIN).astype(int))
    for r in range(1, reach.max() + 1):
        m = reach >= r
        up = np.concatenate([p[r:], np.zeros(r)]); dn = np.concatenate([np.zeros(r), p[:-r]])
        out[m] = np.maximum(out[m], np.maximum(up, dn)[m])
    return out


def judge(p, ref, g):
    new = np.where(p > 4 * g, p, 0.0); new[:12] = 0
    old = p - new
    to_spl = 75 - db(ref.sum())
    lines = db(np.bincount(BAND, new)) + to_spl - threshold(ref, to_spl)
    worst = int(np.argmax(lines))
    def dull(a, b):
        m = (F >= a) & (F < b)
        # only where the note has something to lose: within 60 dB of all of it
        return float(db(old[m].sum()) - db(ref[m].sum())) if ref[m].sum() > 1e-6 * ref.sum() else None
    return {"audible": float(max(lines[worst], -40)), "at": float(FC[worst]),
            "folded": float(db((new * A * A).sum()) - db((ref * A * A).sum())), "dull5": dull(5000, 10000), "dull10": dull(10000, 16000)}


def one(item):
    name, text = item
    secs = min(4.0, max(1.0, 0.7 + 1.5 * max(knob(text, "attack", 0), knob(text, "filter_attack", 0))))
    try:
        ref = render(FIX, text, REF, secs)
        got = {("fix", r): render(MAIN, text, r, secs) for r in (44100, 48000)}
        got |= {("main", r): x for (_, r), x in got.items()}
    except subprocess.CalledProcessError as e:
        print("FAILED", name, e, flush=True); return []
    rows = []
    for i, note in enumerate(NOTES):
        at = loudest(ref[i], REF); s8 = spectrum(ref[i], REF, at)
        if s8.sum() < 1e-12:
            print("SILENT", name, note, flush=True); continue
        g = grown(s8); row = {"case": name, "note": note}
        for (b, r), x in got.items():
            p = spectrum(x[i], r, at)
            row[f"{b} {r}"] = judge(p, s8, g) | {"level": float(db(p.sum()) - db(s8.sum())), "peak": float(np.abs(x[i]).max())}
        # for the voicing side: level, brightness, pitch, attack of main at 48 kHz
        x = got["main", 48000][i]; p = spectrum(x, 48000, at); f0 = 440 * 2 ** ((note - 69) / 12)
        near = np.where(np.abs(1200 * np.log2(np.maximum(F, 1) / f0)) < 60)[0]; k = near[np.argmax(p[near])]
        a, b, c = np.log(p[k - 1:k + 2] + 1e-30); peak = (k + 0.5 * (a - c) / (a - 2 * b + c)) / WIN
        e = np.sqrt(np.convolve((x ** 2).sum(1), np.ones(480) / 480)[480:]); top = e.max()
        row["note_"] = {"dbfs": float(db(p.sum())), "dba": float(db((p * A * A).sum())), "centroid": float((p * F).sum() / p.sum()),
                        "cents": float(1200 * np.log2(peak / f0)), "attack_ms": float((np.argmax(e > .9 * top) - np.argmax(e > .1 * top)) / 48)}
        rows.append(row)
    print("done", name, flush=True)
    return rows


if __name__ == "__main__":
    todo = cases()
    with ThreadPoolExecutor(THREADS) as pool:
        rows = [r for rs in pool.map(one, todo.items()) for r in rs]
    os.makedirs(OUT, exist_ok=True)
    json.dump(rows, open(f"{OUT}/map.json", "w"))
    print("worst line that is not the note's, dB over what the note masks (under 0: nobody hears it), 44.1 / 48 kHz; then level against 384 kHz")
    print(" " * 34 + "".join(str(n).rjust(12) for n in NOTES))
    for k in todo:
        r = [r for r in rows if r["case"] == k]
        for b, of in ("fix", ""),:
            print(k.ljust(34) + "".join(("%.0f/%.0f" % (x[f"{b} 44100"]["audible"], x[f"{b} 48000"]["audible"])).rjust(12) for x in r))
            print("   level".ljust(34) + "".join(("%.2f" % x[f"{b} 48000"]["level"]).rjust(12) for x in r))
            print("   peak".ljust(34) + "".join(("%.3f" % x[f"{b} 48000"]["peak"]).rjust(12) for x in r))
    print(len(todo), "cases,", len(rows), "notes ->", f"{OUT}/map.json")

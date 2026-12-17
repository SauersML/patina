# rule_job.sh: are 756c04bc (lands) and f36b80eb (cure) another take of the same sound as main 128f4601, or a new sound? Public code. CPUS=8.
# main2 is main itself, the engine started 1,000 samples earlier, lined up to the sample. SET BEFORE THE RUN; all of it has to hold against main:
#   a. no more places over 3 dB (third octaves, 0.25 s, as in moments_job.sh) than main2 has, and no longer stretch;
#   b. in every piece of 10 s, every third octave from 40 Hz to 12 kHz within 1 dB on average, or within main2's distance if that is more (bands more than 60 dB under the strongest left out);
#   c. loudness per half second: largest change no more than 1 dB or main2's; and no click that neither main nor main2 has there. A click: 1 ms above 8 kHz that stands 25 dB over
#      the median of the 50 ms around it. Counted for all versions, so the counts can be compared as well.
# And: every sampled or drum track of claude-drive and nevernotbecoming alone, the same to the last bit?
# Home: rule.txt, log.txt. No sound.
set +e +o pipefail; CPUS=${CPUS:-8}
export CARGO_TERM_COLOR=never
sccache --show-stats >/dev/null 2>&1 || { echo "no build cache, going without"; export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=; }
P=python3; python3 -c 'import numpy, scipy' 2>/dev/null || { uv venv -q ~/v && uv pip install -q --python ~/v/bin/python numpy scipy; P=~/v/bin/python; }
cat > /tmp/moments.py <<'P'
"""moments.py CPUS OLD=bounce NEW=bounce ... : does a song change its COLOUR anywhere, or only the phases of its overtones? Every new build against OLD.
Third octaves from 100 Hz to 8 kHz, windows of 0.25 s, half overlapped, both channels. A band counts where it lies within 20 dB of the strongest one of its
window, in the old or in the new sound. SET BEFORE THE RUN, on the largest change in the whole piece:
  under 1.5 dB: only phases, it may land.   over 3 dB on a held note: the piece needs a word for the old sound.   in between: a listening pair.
Windows more than 60 dB under the piece are left out (silence). Called with `test` it only checks itself on made-up sounds."""
import concurrent.futures as cf, os, subprocess, sys, tempfile
import numpy as np
SR, WIN = 48000, 12000; HANN = np.hanning(WIN); FFT = 16384; FREQ = np.fft.rfftfreq(FFT, 1 / SR); BANDS = [1000 * 2 ** (k / 3) for k in range(-10, 10)]
EDGE = [(np.searchsorted(FREQ, c * 2 ** (-1 / 6)), np.searchsorted(FREQ, c * 2 ** (1 / 6))) for c in BANDS]; db = lambda p: 10 * np.log10(np.maximum(p, 1e-20))
SONGS = ["songs/filament.song", "songs/twelvedoors.song", "songs/claude-drive.song", "songs/nevernotbecoming.song"]
def thirds(x):
    at = np.arange(0, len(x) - WIN + 1, WIN // 2); out = np.zeros((len(at), len(BANDS)))
    for i in range(0, len(at), 128):
        p = np.mean(np.abs(np.fft.rfft(np.stack([x[a:a + WIN] for a in at[i:i + 128]]).astype(np.float64) * HANN[None, :, None], FFT, axis=1)) ** 2, axis=2) * 2 / (FFT * np.sum(HANN ** 2))
        out[i:i + 128] = np.stack([p[:, a:b].sum(axis=1) for a, b in EDGE], axis=1)
    return db(out), at / SR
def judge(x, y):
    """Change per window and band, not a number where the band doesn't count."""
    (p, at), (q, _) = thirds(x), thirds(y); top = lambda m: m - m.max(axis=1, keepdims=True); total = db((10 ** (p / 10)).sum(axis=1)); loud = total > db(np.mean(10 ** (total / 10))) - 60
    counts = (np.maximum(top(p), top(q)) >= -20) & loud[:, None]; return np.where(counts, q - p, np.nan), p, at, total - db(np.mean(10 ** (total / 10)))
def runs(d, limit):
    """The longest stretches, in seconds, in which one band stays further off than `limit` on the same side."""
    out = []
    for b in range(d.shape[1]):
        for sign in (1, -1):
            start = None
            for i, v in enumerate(list(np.nan_to_num(d[:, b] * sign, nan=-99) > limit) + [False]):
                if v and start is None: start = i
                if not v and start is not None: out.append(((i - start - 1) * .125 + .25, start * .125, BANDS[b], float(np.nanmean(d[start:i, b])))); start = None
    return sorted(out, reverse=True)
def tell(name, x, y, say=print):
    d, p, at, level = judge(x, y); a = np.abs(d); n = np.isfinite(d).sum(); most = float(np.nanmax(a)); flat = np.argsort(np.nan_to_num(a, nan=-1).ravel())[::-1]
    say(f"{name}: LARGEST CHANGE {most:.2f} dB -> {'under 1.5: only phases' if most < 1.5 else 'between 1.5 and 3: a listening pair' if most <= 3 else 'over 3: a word for the old sound, if it is on a held note (see the stretches)'}")
    say(f"  {n} bands counted; over 1.5 dB {np.mean(a[np.isfinite(d)] > 1.5) * 100:.2f} %, over 3 dB {np.mean(a[np.isfinite(d)] > 3) * 100:.2f} %; half of them under {np.nanmedian(a):.2f}, 99 % under {np.nanpercentile(a, 99):.2f} dB")
    seen = []
    for k in flat:
        i, b = divmod(int(k), d.shape[1])
        if len(seen) == 8 or not np.isfinite(d[i, b]): break
        if any(abs(at[i] - t) < .5 and abs(b - c) < 2 for t, c in seen): continue
        seen.append((at[i], b)); say(f"  {at[i]:7.2f} s  {BANDS[b]:5.0f} Hz  {d[i, b]:+6.2f} dB, {p[i].max() - p[i, b]:4.1f} dB under the strongest band; the moment is {level[i]:+.1f} dB to the piece")
    for limit in (3, 1.5): say(f"  longest stretches over {limit} dB on one side: " + ("; ".join(f"{l:.2f} s at {s:.2f} s, {f:.0f} Hz, {m:+.1f} dB" for l, s, f, m in runs(d, limit)[:5]) or "none"))
    return most
def test():
    t = np.arange(SR * 6) / SR; rng = np.random.default_rng(1); two = lambda s: np.stack([s, s], axis=1)
    wave = lambda ph, g: sum(g[k] / (k + 1) * np.sin(2 * np.pi * 220 * (k + 1) * t + ph[k]) for k in range(30)); ones = np.ones(30); ph = rng.uniform(0, 6.28, (2, 30))
    a, b = two(.1 * wave(ph[0], ones)), two(.1 * wave(ph[1], ones)); g = ones.copy(); g[4] = 10 ** (4 / 20); c = a.copy(); c[SR * 2:SR * 4] = two(.1 * wave(ph[1], g))[SR * 2:SR * 4]
    one = tell("test: only other phases", a, b); two_ = tell("test: the fifth overtone 4 dB louder from 2 to 4 s", a, c); d, *_ = judge(a, c); assert one < .1 and 3.9 < two_, (one, two_)
    r = runs(d, 3)[0]; assert abs(r[2] - 1000) < 200 and 1.6 < r[0] < 2.6 and abs(r[1] - 2) < .3, r; print("self-test: fine")
def main():
    test(); cpus, sides = int(sys.argv[1]), dict(a.split("=", 1) for a in sys.argv[2:]); names = list(sides); OUT = os.environ["OUT"]; tmp = tempfile.mkdtemp(dir=os.path.expanduser("~"))
    def render(job):
        f, s = job; wav = f"{tmp}/{os.path.basename(f)}-{s}.wav"; r = subprocess.run([sides[s], f, wav, "--no-normalize", "--threads", "1"], capture_output=True, text=True)
        assert r.returncode == 0, (f, s, r.stderr[-300:]); return job, wav
    with cf.ThreadPoolExecutor(cpus) as pool: wavs = dict(pool.map(render, [(f, s) for f in SONGS for s in names]))
    read = lambda f, s: np.fromfile(wavs[f, s], dtype="<f4", offset=44).reshape(-1, 2)
    out = open(f"{OUT}/moments.txt", "w"); say = lambda l: (print(l), out.write(l + "\n"))
    for f in SONGS:
        x = read(f, names[0])
        for s in names[1:]: tell(f"{f}, {names[0]} -> {s}", x, read(f, s), say)
    from scipy.io import wavfile
    cuts = [("72s", 72.0, 82.0)] + [("coda", float(l.split("\t")[2]), float(l.split("\t")[3])) for l in open(f"{OUT}/sections.txt") if l.split("\t")[:2] == ["songs/filament.song", "CODA"]]
    for s in names:
        x = read(SONGS[0], s)
        for word, a, b in cuts: wavfile.write(f"{OUT}/filament-{word}-{s}.wav", SR, x[int(a * SR):int(min(b, a + 25) * SR)])
if __name__ == "__main__": test() if sys.argv[1:] == ["test"] else main()
P
$P /tmp/moments.py test || { echo "STOP: the measurement fails its own check"; exit 7; }
cat > /tmp/rule.py <<'P'
"""rule.py CPUS main=.. lands=.. cure=.. : see the top of rule_job.sh. `test` checks the click counter and the averages on made-up sounds."""
import concurrent.futures as cf, os, subprocess, sys, tempfile
sys.path.insert(0, "/tmp"); import numpy as np
from scipy.signal import butter, sosfilt
from moments import judge, runs
SR = 48000; N = 16384; HANN = np.hanning(N); FREQ = np.fft.rfftfreq(N, 1 / SR); THIRDS = [1000 * 2 ** (k / 3) for k in range(-14, 12)]; HIGH = butter(4, 8000, "highpass", fs=SR, output="sos"); db = lambda p: 10 * np.log10(np.maximum(p, 1e-20))
def averages(x):
    """Mean level of every third octave in every piece of 10 s."""
    out = []
    for s in range(0, len(x) - 5 * SR, 10 * SR):
        y = x[s:s + 10 * SR]; at = range(0, len(y) - N + 1, N // 2); p = np.mean([np.mean(np.abs(np.fft.rfft(y[a:a + N].astype(float) * HANN[:, None], axis=0)) ** 2, axis=1) for a in at], axis=0)
        out.append([p[(FREQ >= c * 2 ** (-1 / 6)) & (FREQ < c * 2 ** (1 / 6))].sum() for c in THIRDS])
    return db(np.array(out))
def halves(x): n = len(x) // 24000; return db(np.mean(x[:n * 24000].astype(float).reshape(n, -1) ** 2, axis=1))
def clicks(x):
    """Middle of every 1 ms that stands out above 8 kHz, in ms."""
    h = np.max(np.abs(sosfilt(HIGH, x.astype(float), axis=0)), axis=1); n = len(h) // 48; e = db(np.mean(h[:n * 48].reshape(n, 48) ** 2, axis=1)); pad = np.pad(e, 25, mode="edge")
    around = np.median(np.lib.stride_tricks.sliding_window_view(pad, 51), axis=1)[:n]; hit = np.where((e > around + 25) & (e > -90))[0]
    return [int(k) for i, k in enumerate(hit) if i == 0 or k - hit[i - 1] > 3]
def test():
    rng = np.random.default_rng(3); x = np.stack([.1 * np.sin(np.arange(SR * 20) * .05)] * 2, axis=1) + 1e-4 * rng.standard_normal((SR * 20, 2)); y = x.copy(); y[SR * 7] += .05; got = clicks(y)
    assert clicks(x) == [] and len(got) == 1 and abs(got[0] - 7000) < 3, (clicks(x)[:5], got[:5]); z = x * 10 ** (.5 / 20); assert np.allclose((averages(z) - averages(x)), .5, atol=.01) and np.allclose(halves(z) - halves(x), .5, atol=.01); print("self-test: fine")
def main():
    test(); cpus, sides = int(sys.argv[1]), dict(a.split("=", 1) for a in sys.argv[2:]); OUT = os.environ["OUT"]; tmp = tempfile.mkdtemp(dir=os.path.expanduser("~"))
    SONGS = {"filament": ("P2..", 643200, 13.52), "claude-drive": ("14s..", 648000, 14.0), "twelvedoors": ("14s..", 648000, 14.0), "nevernotbecoming": ("14s..", 648000, 14.0)}; PARTS = {"claude-drive": "bed kick snare hats", "nevernotbecoming": "voice choir third"}
    def render(job):
        n, s, early, solo = job; wav = f"{tmp}/{n}-{s}-{early}-{solo}.wav"; r = subprocess.run([sides[s], f"songs/{n}.song", wav, "--no-normalize", "--threads", "1"] + (["--solo", solo] if solo else ["--range", SONGS[n][0], "--preroll", repr((SONGS[n][1] + early) / 48000)]), capture_output=True, text=True)
        if r.returncode: print("BROKEN", job, " ".join(r.stderr.split())[-300:], flush=True)
        return job, None if r.returncode else wav
    jobs = [(n, s, e, None) for n in SONGS for s, e in (("main", 0), ("main", 1000), ("lands", 0), ("cure", 0))] + [(n, s, 0, k) for n in PARTS for k in PARTS[n].split() for s in sides]
    with cf.ThreadPoolExecutor(cpus) as pool: wavs = dict(pool.map(render, jobs))
    read = lambda j: np.fromfile(wavs[j], dtype="<f4", offset=44).reshape(-1, 2); out = open(f"{OUT}/rule.txt", "w"); say = lambda l: (print(l, flush=True), out.write(l + "\n"))
    for n in SONGS:
        js = {"main": (n, "main", 0, None), "main2": (n, "main", 1000, None), "lands": (n, "lands", 0, None), "cure": (n, "cure", 0, None)}; say(f"===== {n}, times from {SONGS[n][2]} s on")
        if not all(wavs[j] for j in js.values()): say("BROKEN, see log.txt"); continue
        x = {k: read(j) for k, j in js.items()}; m = min(map(len, x.values())); x = {k: v[:m] for k, v in x.items()}; avg, half, click = ({k: f(v) for k, v in x.items()} for f in (averages, halves, clicks)); a = {}
        for k in ("main2", "lands", "cure"):
            d = np.nan_to_num(judge(x["main"], x[k])[0]); long = runs(np.where(d == 0, np.nan, d), 3); a[k] = (int((np.abs(d) > 3).sum()), long[0][0] if long else 0.0)
        heard = avg["main"] > avg["main"].max(axis=1, keepdims=True) - 60; far = {k: np.where(heard, avg[k] - avg["main"], 0) for k in ("main2", "lands", "cure")}; loud = half["main"] > half["main"].max() - 50
        hdiff = {k: float(np.max(np.abs(half[k] - half["main"])[loud])) for k in ("main2", "lands", "cure")}; say(f"  main2: a {a['main2'][0]} places over 3 dB, longest {a['main2'][1]:.2f} s | b largest average change {np.abs(far['main2']).max():.2f} dB | c loudness {hdiff['main2']:.2f} dB | clicks: main {len(click['main'])}, main2 {len(click['main2'])}")
        for k in ("lands", "cure"):
            A = a[k][0] <= a["main2"][0] and a[k][1] <= a["main2"][1]; over = np.abs(far[k]) > np.maximum(1.0, np.abs(far["main2"])); fresh = [c for c in click[k] if all(abs(c - o) > 5 for o in click["main"] + click["main2"])]; C = hdiff[k] <= max(1.0, hdiff["main2"]) and not fresh
            say(f"  {k}: {'HOLDS' if A and not over.any() and C else 'FAILS'} | a {'yes' if A else 'NO'}: {a[k][0]} places, longest {a[k][1]:.2f} s | b {'yes' if not over.any() else 'NO'}: largest average change {np.abs(far[k]).max():.2f} dB, {int((np.abs(far[k]) > 1).sum())} of {int(heard.sum())} over 1 dB, {int(over.sum())} of them beyond main2's | c {'yes' if C else 'NO'}: loudness {hdiff[k]:.2f} dB; clicks {len(click[k])}, new ones {len(fresh)}")
            for i, b in sorted(zip(*np.where(np.abs(far[k]) > 1)), key=lambda q: -abs(far[k][q]))[:8]: say(f"      piece {i * 10}..{i * 10 + 10} s, {THIRDS[b]:.0f} Hz: {far[k][i, b]:+.2f} dB (main2 {far['main2'][i, b]:+.2f}), {avg['main'][i].max() - avg['main'][i, b]:.0f} dB under the strongest")
            if fresh: say("      new clicks at " + ", ".join(f"{c / 1000:.3f} s" for c in fresh[:12]))
    say("===== sampled and drum tracks alone, against main")
    for n in PARTS:
        for k in PARTS[n].split():
            if not all(wavs[n, s, 0, k] for s in sides): say(f"  {n}, {k}: BROKEN, see log.txt"); continue
            x = read((n, "main", 0, k)); say(f"  {n}, {k}: " + ("silent! " if not np.any(x) else "") + ", ".join(f"{s} {'the same to the last bit' if np.array_equal(x, read((n, s, 0, k))) else 'NOT the same'}" for s in ("lands", "cure")))
if __name__ == "__main__": test() if sys.argv[1:] == ["test"] else main()
P
$P /tmp/rule.py test || { echo "STOP: the rule's own check fails"; exit 7; }
git clone -q https://github.com/SauersML/patina ~/p; cd ~/p
n=0
for s in 128f460188e8d25fa26d908c6b8f062627a5fdae 756c04bc95e74d5982dd2f132503bbf70e36b984 f36b80eb839bca34a396bd373a6108c43f0c698e; do
  git cat-file -e "$s^{commit}" 2>/dev/null || git fetch -q origin "$s"
  git worktree add -q --detach ~/w$n $s
  [ "$(git -C ~/w$n rev-parse HEAD)" = "$s" ] || { echo "STOP: w$n is not at $s"; exit 8; }
  n=$((n + 1))
done
for n in 0 1 2; do
  EX="--no-default-features --example bounce"
  (cd ~/w$n; CARGO_TARGET_DIR=~/t$n cargo build --release $EX > $OUT/build-$n.txt 2>&1; echo "build $n: exit $?")
  [ -x ~/t$n/release/examples/bounce ] || { echo "STOP: build $n"; tail -20 $OUT/build-$n.txt; exit 9; }
done
export OUT; cd ~/w0
cat > /tmp/stand.py <<'P'
import array, glob, math, os, re, struct, subprocess, sys
files = ["songs/filament.song", "songs/twelvedoors.song", "songs/claude-drive.song", "songs/nevernotbecoming.song"]; old = sys.argv[1]
os.makedirs("renders", exist_ok=True)
subprocess.run([old, "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True)
SR = 48000; N = SR * 60
tone = array.array("f", [0.4 * math.sin(i * .0288) * (0.6 + 0.4 * math.sin(i * .0004)) + 0.15 * math.sin(i * .0863) for i in range(N)]).tobytes()
flat = array.array("f", [57.0] * N).tobytes(); stand = set()
for f in files:
    for k, p in re.findall(r"\b(\w+)=(\S+\.wav)", open(f).read()):
        places = [p, os.path.join(os.path.dirname(f), p)]
        if not any(map(os.path.exists, places)):
            stand.add(f); d = flat if k == "pitch" else tone
            head = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, SR, 4 * SR, 4, 32) + b"data" + struct.pack("<I", len(d))
            for q in places:
                os.makedirs(os.path.dirname(q), exist_ok=True); open(q, "wb").write(head + d)
print("stand-ins in:", sorted(stand))
P
$P /tmp/stand.py ~/t0/release/examples/bounce
$P /tmp/rule.py $CPUS main=$HOME/t0/release/examples/bounce lands=$HOME/t1/release/examples/bounce cure=$HOME/t2/release/examples/bounce > $OUT/log.txt 2>&1; X=$?
cat $OUT/log.txt; echo "rule: exit $X"; exit $X

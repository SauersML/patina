# cards_job.sh: do the shared voice cards carry a change in the lead of filament over to the bass? Public code. CPUS=4.
# A card that has played one track goes to the next as soon as it is idle, and its oscillators go on from wherever the last note left them. The power supply was not the way
# (supply_job.sh: 18 dB in the low bands with that link cut).
# main 128f4601 and 756c04bc (lands), each as it is and with one change only for this test, never to land: a card that changes tracks starts all three oscillators at 0.25 of a cycle.
# Same measure as moments_job.sh. SET BEFORE THE RUN, both on the whole of filament, main -> lands:
#   A. cards start afresh: no band up to 250 Hz changes by more than 0.5 dB -> the cards are the way (as it is, up to 13 dB).
#   B. as it is, but the lead muted: no band anywhere changes by more than 0.5 dB -> nothing else reaches the other tracks.
#   If either fails, this explanation is wrong too, or not all of it. Home: cards.txt, log.txt. No sound.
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
git clone -q https://github.com/SauersML/patina ~/p; cd ~/p
n=0
for s in 128f460188e8d25fa26d908c6b8f062627a5fdae 756c04bc95e74d5982dd2f132503bbf70e36b984 128f460188e8d25fa26d908c6b8f062627a5fdae 756c04bc95e74d5982dd2f132503bbf70e36b984; do
  git cat-file -e "$s^{commit}" 2>/dev/null || git fetch -q origin "$s"
  git worktree add -q --detach ~/w$n $s
  [ "$(git -C ~/w$n rev-parse HEAD)" = "$s" ] || { echo "STOP: w$n is not at $s"; exit 8; }
  n=$((n + 1))
done
cat > /tmp/cut.py <<'P'
import sys
p = sys.argv[1]; t = open(p).read(); i = t.index("    pub fn settle_for_new_patch(&mut self) {"); old = "        self.dc_y1 = 0.0;\n"; j = t.index(old, i); assert j < t.index("\n    }\n", i)
open(p, "w").write(t[:j] + old + "        for osc in &mut self.oscs {\n            osc.reset_phase(0.25);\n        }\n" + t[j + len(old):])
P
for n in 2 3; do python3 /tmp/cut.py ~/w$n/src/voice.rs && git -C ~/w$n diff | grep "^[-+]" || { echo "STOP: the place is not where it should be"; exit 6; }; done
for n in 0 1 2 3; do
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
cat > /tmp/cards.py <<'P'
"""cards.py CPUS main=.. lands=.. main-fresh=.. lands-fresh=.. : see the top of cards_job.sh."""
import concurrent.futures as cf, os, subprocess, sys, tempfile
sys.path.insert(0, "/tmp"); import numpy as np
from moments import tell, judge, BANDS
cpus, sides = int(sys.argv[1]), dict(a.split("=", 1) for a in sys.argv[2:]); OUT = os.environ["OUT"]; tmp = tempfile.mkdtemp(dir=os.path.expanduser("~")); F = "songs/filament.song"
def render(job):
    s, more = job; wav = f"{tmp}/{s}-{len(more)}.wav"; r = subprocess.run([sides[s], F, wav, "--no-normalize", "--threads", "1", *more], capture_output=True, text=True)
    assert r.returncode == 0, (job, r.stderr[-300:]); return job, np.fromfile(wav, dtype="<f4", offset=44).reshape(-1, 2)
MUTE = ("--mute", "lead"); jobs = [(s, ()) for s in sides] + [("main", MUTE), ("lands", MUTE)]
with cf.ThreadPoolExecutor(min(cpus, 3)) as pool: wavs = dict(pool.map(render, jobs))
out = open(f"{OUT}/cards.txt", "w"); say = lambda l: (print(l), out.write(l + "\n")); low = [i for i, c in enumerate(BANDS) if c < 260]
def pair(name, a, b):
    x, y = wavs[a], wavs[b]; n = min(len(x), len(y)); x, y = x[:n], y[:n]
    if np.array_equal(x, y): say(f"{name}: the same to the last bit"); return 0.0, 0.0
    d = 10 * np.log10(np.mean((x.astype(float) - y) ** 2) / np.mean(x.astype(float) ** 2)); say(f"--- {name}: the difference lies {d:+.1f} dB to the piece"); tell(name, x, y, say); e = np.abs(np.nan_to_num(judge(x, y)[0]))
    say(f"  LOW BANDS up to 250 Hz: largest change {e[:, low].max():.2f} dB; all bands {e.max():.2f} dB"); return float(e[:, low].max()), float(e.max())
is_, fresh, mute = pair("as it is, main -> lands", ("main", ()), ("lands", ())), pair("cards start afresh, main -> lands", ("main-fresh", ()), ("lands-fresh", ())), pair("lead muted, main -> lands", ("main", MUTE), ("lands", MUTE))
say(f"A. {'HOLDS' if fresh[0] <= .5 else 'FAILS'}: low bands {is_[0]:.2f} dB as it is, {fresh[0]:.2f} dB with fresh cards"); say(f"B. {'HOLDS' if mute[1] <= .5 else 'FAILS'}: all bands {is_[1]:.2f} dB as it is, {mute[1]:.2f} dB with the lead muted")
pair("for scale: main -> main with fresh cards", ("main", ()), ("main-fresh", ()))
P
$P /tmp/cards.py $CPUS main=$HOME/t0/release/examples/bounce lands=$HOME/t1/release/examples/bounce main-fresh=$HOME/t2/release/examples/bounce lands-fresh=$HOME/t3/release/examples/bounce > $OUT/log.txt 2>&1; X=$?
cat $OUT/log.txt; echo "cards: exit $X"; exit $X

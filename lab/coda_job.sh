# coda_job.sh: filament's CODA (108.169 to 114.930 s) from main 128f4601, 756c04bc (lands) and f36b80eb (cure), each with seven starts of the engine. Public code and song. CPUS=4.
# Starts: from zero, and 643,200 samples before section P2 plus 0, 1,000, 500, 1,500, 2,000, 3,000 (take 1 to 6; main 1 and 2 are the takes of takes_job.sh).
# THE RULE, fixed before these takes existed: the CODA passes if in every third octave from 40 Hz to 12 kHz the distance to main (both from zero) is at most 1 dB, or no larger than the
# largest distance between any two of main's own seven takes in that band. One band outside: filament needs a word for the old sound. The same for cure.
# BESIDE IT, no part of the rule: the mean of the six late starts per band, new against main. If 254 Hz only happened to be louder in one take, its mean moves by clearly less than the 1.5 dB
# of the single take; if it stays near 1.5, the band really is louder, and that has to be said even if the rule holds.
# Also: how far apart main and the new versions lie in time, for the whole sound and for its parts (72 to 82 s, from zero): do the drums lie on each other to the sample?
# Home: coda.txt, log.txt, filament-coda-main3 to -main6 (.wav, 2.6 MB each).
set +e +o pipefail; CPUS=${CPUS:-8}
export CARGO_TERM_COLOR=never
sccache --show-stats >/dev/null 2>&1 || { echo "no build cache, going without"; export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=; }
P=python3; python3 -c 'import numpy, scipy' 2>/dev/null || { uv venv -q ~/v && uv pip install -q --python ~/v/bin/python numpy scipy; P=~/v/bin/python; }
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
cat > /tmp/coda.py <<'P'
"""coda.py CPUS main=BOUNCE lands=BOUNCE cure=BOUNCE: see the top of coda_job.sh. `test` checks the levels and the lag on made-up sounds."""
import concurrent.futures as cf, os, subprocess, sys, tempfile
import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfiltfilt
SR = 48000; N = 32768; HANN = np.hanning(N); FREQ = np.fft.rfftfreq(N, 1 / SR); BANDS = [1000 * 2 ** (k / 3) for k in range(-14, 12)]; F = "songs/filament.song"; PRE = 643200; P2 = 649014
STARTS = [None, 0, 1000, 500, 1500, 2000, 3000]; CODA = (int(108.1690 * SR), int(114.9296 * SR)); db = lambda p: 10 * np.log10(np.maximum(p, 1e-20))
def thirds(x):
    at = range(0, len(x) - N + 1, N // 8); p = np.mean([np.mean(np.abs(np.fft.rfft(x[a:a + N].astype(float) * HANN[:, None], axis=0)) ** 2, axis=1) for a in at], axis=0)
    return db(np.array([p[(FREQ >= c * 2 ** (-1 / 6)) & (FREQ < c * 2 ** (1 / 6))].sum() for c in BANDS]))
def lag(x, y, lo, hi):
    """Samples by which y comes later than x, in one part of the spectrum."""
    f = butter(4, [lo, hi], "bandpass", fs=SR, output="sos"); a, b = (sosfiltfilt(f, v.astype(float).mean(axis=1)) for v in (x, y)); m = 2 ** int(np.ceil(np.log2(2 * len(a)))); c = np.fft.irfft(np.conj(np.fft.rfft(a, m)) * np.fft.rfft(b, m), m)
    near = np.concatenate([c[-200:], c[:201]]); k = int(np.argmax(near)); return k - 200, near[k] / np.sqrt(np.sum(a * a) * np.sum(b * b))
def test():
    rng = np.random.default_rng(5); x = rng.standard_normal((SR * 7, 2)) * .1; assert np.allclose(thirds(x * 10 ** (1.5 / 20)) - thirds(x), 1.5, atol=.01); got = [lag(x, np.roll(x, 7, axis=0), *b)[0] for b in ((40, 300), (6000, 16000))]; assert got == [7, 7], got; print("self-test: fine")
def main():
    test(); cpus, sides = int(sys.argv[1]), dict(a.split("=", 1) for a in sys.argv[2:]); OUT = os.environ["OUT"]; tmp = tempfile.mkdtemp(dir=os.path.expanduser("~")); names = list(sides)
    def render(job):
        s, i = job; wav = f"{tmp}/{s}-{i}.wav"; more = [] if STARTS[i] is None else ["--range", "P2..", "--preroll", repr((PRE + STARTS[i]) / SR)]
        r = subprocess.run([sides[s], F, wav, "--no-normalize", "--threads", "1", *more], capture_output=True, text=True); assert r.returncode == 0, (job, r.stderr[-300:])
        x = np.memmap(wav, dtype="<f4", mode="r", offset=44).reshape(-1, 2); o = 0 if STARTS[i] is None else P2; cut = np.array(x[CODA[0] - o:CODA[1] - o]); early = np.array(x[72 * SR:82 * SR]) if o == 0 else None; del x; os.remove(wav); return job, (cut, early)
    with cf.ThreadPoolExecutor(cpus) as pool: x = dict(pool.map(render, [(s, i) for s in names for i in range(len(STARTS))]))
    for i in range(3, 7): wavfile.write(f"{OUT}/filament-coda-main{i}.wav", SR, x["main", i][0])
    lev = {s: np.array([thirds(x[s, i][0]) for i in range(len(STARTS))]) for s in names}; m = lev["main"]; own = (m[:, None] - m[None]).__abs__().max(axis=(0, 1)); out = open(f"{OUT}/coda.txt", "w"); say = lambda l: (print(l, flush=True), out.write(l + "\n"))
    for s in names[1:]:
        d = lev[s][0] - m[0]; bad = np.abs(d) > np.maximum(1.0, own); say(f"{s}: THE RULE {'HOLDS' if not bad.any() else 'FAILS'}; bands outside: " + (", ".join(f"{BANDS[b]:.0f} Hz {d[b]:+.2f} (main's own takes up to {own[b]:.2f})" for b in np.where(bad)[0]) or "none"))
    say("\nband | main, dB under the strongest | largest distance between two of main's takes | from zero: " + ", ".join(names[1:]) + " | mean of six starts: " + ", ".join(f"{s} (+- standard error)" for s in names[1:]))
    for b, c in enumerate(BANDS):
        row = []
        for s in names[1:]: e = lev[s][1:, b], m[1:, b]; row.append(f"{e[0].mean() - e[1].mean():+5.2f} +- {np.sqrt(e[0].var(ddof=1) / 6 + e[1].var(ddof=1) / 6):.2f}")
        say(f"{c:6.0f} Hz | {m[0].max() - m[0, b]:4.1f} | {own[b]:4.2f} | " + ", ".join(f"{lev[s][0, b] - m[0, b]:+5.2f}" for s in names[1:]) + " | " + ", ".join(row))
    say("\nevery take, dB against main from zero, at 254 Hz: " + "; ".join(f"{s} " + " ".join(f"{v:+.2f}" for v in lev[s][:, BANDS.index(min(BANDS, key=lambda c: abs(c - 254)))] - m[0, BANDS.index(min(BANDS, key=lambda c: abs(c - 254)))]) for s in names))
    say("\n72 to 82 s, from zero: samples later than main (likeness)")
    for s in names[1:]: say(f"  {s}: " + ", ".join(f"{w} {k:+d} ({r:.4f})" for w, (k, r) in ((w, lag(x["main", 0][1], x[s, 0][1], *b)) for w, b in (("20 Hz to 20 kHz", (20, 20000)), ("40 to 300 Hz", (40, 300)), ("300 to 4000 Hz", (300, 4000)), ("above 6 kHz", (6000, 20000))))))
if __name__ == "__main__": test() if sys.argv[1:] == ["test"] else main()
P
$P /tmp/coda.py test || { echo "STOP: the measurement fails its own check"; exit 7; }
$P /tmp/coda.py $CPUS main=$HOME/t0/release/examples/bounce lands=$HOME/t1/release/examples/bounce cure=$HOME/t2/release/examples/bounce > $OUT/log.txt 2>&1; X=$?
cat $OUT/log.txt; echo "coda: exit $X"; exit $X

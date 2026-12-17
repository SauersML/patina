# takes_job.sh: filament on main 128f4601 twice, the engine started 1,000 samples apart, cut like the cuts of moments_job.sh. Public code and song. CPUS=4.
# main1 and main2 are the two takes that starts_job.sh compared (--preroll 643200 and 644200 samples before section P2). The cuts of moments_job.sh come from a render
# that starts at zero; takes.txt says whether these lie on them to the sample (measured on the drums alone).
# Home: takes.txt, log.txt and four cuts: filament-72s-main1, filament-72s-main2, filament-coda-main1, filament-coda-main2 (.wav, about 13 MB together).
set +e +o pipefail; CPUS=${CPUS:-8}
export CARGO_TERM_COLOR=never
sccache --show-stats >/dev/null 2>&1 || { echo "no build cache, going without"; export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=; }
P=python3; python3 -c 'import numpy, scipy' 2>/dev/null || { uv venv -q ~/v && uv pip install -q --python ~/v/bin/python numpy scipy; P=~/v/bin/python; }
git clone -q https://github.com/SauersML/patina ~/p; cd ~/p
n=0
for s in 128f460188e8d25fa26d908c6b8f062627a5fdae; do
  git cat-file -e "$s^{commit}" 2>/dev/null || git fetch -q origin "$s"
  git worktree add -q --detach ~/w$n $s
  [ "$(git -C ~/w$n rev-parse HEAD)" = "$s" ] || { echo "STOP: w$n is not at $s"; exit 8; }
  n=$((n + 1))
done
for n in 0; do
  EX="--no-default-features --example bounce"
  (cd ~/w$n; CARGO_TARGET_DIR=~/t$n cargo build --release $EX > $OUT/build-$n.txt 2>&1; echo "build $n: exit $?")
  [ -x ~/t$n/release/examples/bounce ] || { echo "STOP: build $n"; tail -20 $OUT/build-$n.txt; exit 9; }
done
export OUT; cd ~/w0
cat > /tmp/takes.py <<'P'
"""takes.py CPUS BOUNCE: see the top of takes_job.sh."""
import concurrent.futures as cf, os, subprocess, sys, tempfile
import numpy as np
from scipy.io import wavfile
cpus, exe = int(sys.argv[1]), sys.argv[2]; OUT = os.environ["OUT"]; tmp = tempfile.mkdtemp(dir=os.path.expanduser("~")); F = "songs/filament.song"; PRE = 643200; P2 = 649014
def render(job):
    name, more = job; wav = f"{tmp}/{name}.wav"; r = subprocess.run([exe, F, wav, "--no-normalize", "--threads", "1", *more], capture_output=True, text=True)
    assert r.returncode == 0, (name, r.stderr[-300:]); return name, np.fromfile(wav, dtype="<f4", offset=44).reshape(-1, 2)
late = lambda early: ["--range", "P2..", "--preroll", repr((PRE + early) / 48000)]; drums = ["--solo", "beat"]
jobs = [("main1", late(0)), ("main2", late(1000)), ("beat0", drums), ("beat1", late(0) + drums), ("beat2", late(1000) + drums)]
with cf.ThreadPoolExecutor(cpus) as pool: x = dict(pool.map(render, jobs))
out = open(f"{OUT}/takes.txt", "w"); say = lambda l: (print(l), out.write(l + "\n")); a, n = 48000 * 72, 48000 * 10
for k in ("beat1", "beat2"):
    ref = x["beat0"][a:a + n].astype(float); off = {lag: float(np.mean((x[k][a - P2 + lag:a - P2 + lag + n] - ref) ** 2)) for lag in range(-4, 5)}; best = min(off, key=off.get)
    say(f"{k}: lies {best:+d} samples off the render from zero; what is left of the drums there {10 * np.log10(max(off[best], 1e-20) / np.mean(ref ** 2)):.1f} dB")
for k in ("main1", "main2"):
    for word, s, e in (("72s", 72.0, 82.0), ("coda", 108.1690, 114.9296)):
        y = x[k][int(s * 48000) - P2:int(e * 48000) - P2]; wavfile.write(f"{OUT}/filament-{word}-{k}.wav", 48000, y); say(f"filament-{word}-{k}.wav: {len(y)} samples, {20 * np.log10(np.sqrt(np.mean(y.astype(float) ** 2))):.2f} dBFS")
P
$P /tmp/takes.py $CPUS $HOME/t0/release/examples/bounce > $OUT/log.txt 2>&1; X=$?
cat $OUT/log.txt; echo "takes: exit $X"; exit $X

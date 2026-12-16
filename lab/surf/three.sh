#!/usr/bin/env bash
# three.sh OUT [CPUS]: the wavetable on today's main: all tests, folding, cost, build time, and five short songs. Python needs numpy.
set +e +o pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); cpus=${2:-4}; here=$(git rev-parse --show-toplevel); cd "$here"
export CARGO_TERM_COLOR=never CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/t-surf}
echo "##### $(git rev-parse HEAD), the wavetable at $(git rev-parse HEAD~1)"

# The table's bits, worked out in Python with the same steps, go into the test that asks Rust for them
python3 lab/surf/bits.py | tee "$out/bits.txt"
sum=$(grep -oE '0x[0-9a-f]+' "$out/bits.txt"); grep -c 0x9664_76bf_81b1_f43a src/wavetable.rs
[ -n "$sum" ] && sed -i "s/0x9664_76bf_81b1_f43a/$sum/" src/wavetable.rs

sum_up() { grep -E '^test result|^error|FAILED|panicked' "$1" | sort | uniq -c | head -40; grep -A3 panicked "$1" | head -40; grep -A9 '^error' "$1" | head -80; }
cargo test --features editor --no-fail-fast > "$out/tests.txt" 2>&1; echo "all tests: exit $?"; sum_up "$out/tests.txt"
cargo test --no-default-features --features plugin,editor --lib -- plugin:: host_params:: editor:: > "$out/plugin.txt" 2>&1; echo "plugin tests: exit $?"; sum_up "$out/plugin.txt"

cp lab/surf/whistle.rs examples/; cp lab/surf/*.patch patches/
cargo build --release --no-default-features --example whistle --example performance --example bounce --example listen > "$out/build.txt" 2>&1
echo "build: exit $?"; grep -A9 '^error' "$out/build.txt" | head -60
x=$CARGO_TARGET_DIR/release/examples
for i in 1 2 3 4 5; do "$x/whistle" build | tr '\n' ' '; echo; done | tee "$out/build-time.txt"
for i in 1 2 3 4 5; do "$x/performance" init-8 table-8 digital-8 supersaw; done | tee "$out/cost.txt"
cp lab/surf/slow.song lab/surf/chord.song lab/surf/yawn.song "$out/"
for p in yawner yawner-saw; do sed "s/patch=yawner/patch=$p/" lab/surf/first-bass.song > "$out/$p.song"; done
for s in slow chord yawn yawner yawner-saw; do
  "$x/bounce" "$out/$s.song" "$out/$s.wav" --threads 1 > "$out/$s.txt" 2>&1; echo "$s: exit $?"; grep -E 'Levels|Normalized' "$out/$s.txt"
done
python3 lab/surf/sweep.py "$out"/*.wav | tee "$out/sweep.txt"
"$x/listen" lab/surf/yawn.song 2>&1 | tee "$out/listen.txt"
python3 lab/surf/map.py "$x/whistle" "$x/whistle" patches "$out" "$cpus"; echo "map: exit $?"

# The same notes with soft_limit, the engine's last stage, taken out of this copy. Whoever changes the copy last does it here.
python3 lab/surf/nostage.py && cargo build --release --no-default-features --example whistle > "$out/build-nostage.txt" 2>&1
code=$?; echo "without the last stage, build: exit $code"
if [ $code = 0 ]; then python3 lab/surf/map.py "$x/whistle" "$x/whistle" patches "$out/nostage" "$cpus" "saw|yawn at"; echo "map without it: exit $?"; fi
echo done

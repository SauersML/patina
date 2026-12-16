# Moving macros, after and before: the same sound to the bit? How many instructions a frame? Then every test.
set -u
mkdir -p out; bad=0
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
python3 lab/magpie_moving_cases.py > out/cases.txt || exit 9
build() { cargo build --release --no-default-features --example performance > out/build-$1.txt 2>&1 || { grep -E '^error' -A12 out/build-$1.txt | head -60; exit 10; }; cp target/release/examples/performance out/performance-$1; }
build after
grep -E "^warning" -A4 out/build-after.txt | grep -B1 -A3 -E "macros|voice" | head -20
git checkout -q HEAD~2 -- src || exit 8
build before
git checkout -q HEAD -- src
for b in before after; do out/performance-$b --runs 1 > out/sound-$b.txt 2> out/errors-$b.txt || { tail -20 out/errors-$b.txt; exit 11; }; done
echo "the sounds' fingerprints (case, before, after)"
paste <(awk 'NF>=4{print $1, $NF}' out/sound-before.txt) <(awk 'NF>=4{print $NF}' out/sound-after.txt) | tee out/prints.txt
awk '$2 != $3 {print "ANOTHER SOUND: " $1; bad=1} END {exit bad}' out/prints.txt || bad=1
python3 bench/live.py --count out/performance-after out/performance-before > out/count.md 2> out/count-errors.txt || bad=1
cat out/count.md; tail -5 out/count-errors.txt
python3 bench/live.py out/performance-after out/performance-before > out/time.md 2> out/time-errors.txt
cat out/time.md
git checkout -q HEAD -- examples
cargo test --features editor --no-fail-fast > out/tests.txt 2>&1 || bad=1
grep -E "^error|^test result|FAILED|panicked at" -A6 out/tests.txt | cut -c1-400 | head -100
mv out/performance-* /tmp/
exit $bad

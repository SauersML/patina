# The commit below this one (head) against its own parent (base): every case of the live engine, in instructions a frame.
# Two cases more than usual: a song with 84 lanes, and 48 lanes that all move.
set -u
top=$PWD; mkdir -p out; O=$top/out
head=$(git rev-parse HEAD~1); base=$(git rev-parse HEAD~2)
echo "head $head"; echo "base $base"
bad=0
for side in base head; do
  git worktree add -q --detach ../m-$side "${!side}" || exit 8
  python3 lab/magpie_cases.py ../m-$side/examples/performance.rs || exit 9
  (cd ../m-$side && CARGO_PROFILE_RELEASE_DEBUG=line-tables-only cargo build --release --no-default-features --example performance) > $O/build-$side.txt 2>&1 \
    || { grep -E '^error' -A8 $O/build-$side.txt | head -40; exit 10; }
done
H=$top/../m-head/target/release/examples/performance
B=$top/../m-base/target/release/examples/performance
cd ../m-head
valgrind --version
python3 bench/live.py --count $H $B > $O/count.md 2> $O/count-errors.txt || bad=1
cat $O/count.md; tail -5 $O/count-errors.txt
cp $top/lab/macro_jump.rs examples/
cargo build --release --no-default-features --features plugin --example macro_jump > $O/build-jump.txt 2>&1 \
  || { grep -E '^error' -A8 $O/build-jump.txt | head -40; bad=1; }
target/release/examples/macro_jump 4 > $O/macro_jump.tsv || bad=1
wc -l $O/macro_jump.tsv; grep -E "^patch" $O/macro_jump.tsv
exit $bad

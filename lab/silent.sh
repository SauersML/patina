# speed-hare: the silent oscillators on main 13c2fa7c, without the circuit fade: all library tests, a broken copy, every song
# Everything runs to its end; the colour at the end says whether something was wrong.
set +e +o pipefail
bad=0
lscpu | grep 'Model name'
git worktree add -q --detach ../main 13c2fa7c3d8a07cc42500be59f8dd976bc2dfc75 && git worktree add -q --detach ../silent d3e9a2105f8f72c6d6e607005fd924eb3e19b2f4 || { echo "STOP: a commit is missing"; exit 8; }
echo "##### all library tests"
cd ../silent
CARGO_TARGET_DIR=$PWD/../t-tests cargo test --release --no-default-features --lib --no-fail-fast > ../tests.txt 2>&1 || bad=1
grep -E '^test result|FAILED|panicked|a_silent_core|^error' ../tests.txt
echo "##### a broken copy, a muted sub stands still: a_silent_core_keeps_up has to fail"
grep -c 'if sub != Sub::Unused {' src/oscillator.rs
sed -i 's/if sub != Sub::Unused {/if sub == Sub::Heard {/' src/oscillator.rs
git diff --stat
CARGO_TARGET_DIR=$PWD/../t-tests cargo test --release --no-default-features --lib -- oscillator:: > ../broken.txt 2>&1 && { echo "NOT caught"; bad=1; }
grep -E '^test result|FAILED|panicked|the sub|^error' ../broken.txt | head -8
grep -q 'a_silent_core_keeps_up ... FAILED' ../broken.txt || { echo "NOT caught by its test"; bad=1; }
git checkout -q src/oscillator.rs
echo "##### twelve seconds of every song, main against the silent oscillators"
for b in main silent; do
  (cd ../$b && CARGO_TARGET_DIR=$PWD/../t-$b cargo build --release --no-default-features --example bounce 2>&1 | tail -1)
done
python3 bench/compare.py ../t-main/release/examples/bounce ../t-silent/release/examples/bounce > ../songs.md 2> ../songs-err.txt
r=$?; echo "compare: exit $r"; [ $r = 0 ] || { bad=1; tail -5 ../songs-err.txt; }
echo "bit-identical: $(grep -c 'bit-identical' ../songs.md)"
echo "all other lines:"; grep -v 'bit-identical' ../songs.md | head -40
exit $bad

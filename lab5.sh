# quick-quokka's lab run: tests, three places with and without a hidden part and repaired, every song through listen, --watch.
set +e +o pipefail
R=$PWD; O=$PWD/out; T=$PWD/target; mkdir -p $O/songs $O/wav $O/numbers
MAIN=$1; WATCH=$2
clock() { python3 -c "import time;print(round(time.time()-$1,1))"; }
red() { grep -A14 -E '^error' $1 | head -200; grep -E 'panicked|FAILED|^test result' -A4 $1 | head -80; }

echo "== --watch"
git fetch -q origin quokka/plays-on; git worktree add -q --detach ../watch $WATCH
(cd ../watch; CARGO_TARGET_DIR=$T cargo test --no-default-features --lib --no-fail-fast -- watch:: audition:: > $O/watch-test.txt 2>&1
 echo "watch tests: exit $?"; red $O/watch-test.txt)

cargo test --no-default-features --lib --no-fail-fast -- listen:: shelf:: pipeline:: limiter:: audition:: mastering:: bars:: > $O/test.txt 2>&1
echo "listen tests: exit $?"; red $O/test.txt
cargo build --release --no-default-features --example listen --example bounce > $O/build.txt 2>&1; echo "build: exit $?"
cp target/release/examples/listen target/release/examples/bounce ~/

echo "== pairs"
python3 lab5.py variants
one() { # SONG TRACK RANGE VARIANTS...
  s=$1; t=$2; r=$3; shift 3
  ~/listen songs/$s.song --range $r --json > $O/numbers/$s-with.json 2>/dev/null
  python3 lab5.py advised $s $t $O/numbers/$s-with.json; a=$( [ -f songs/qq-$s-advised.song ] && echo advised )
  loud="--range $r --lufs -20 --bits 16"
  ~/bounce songs/$s.song $O/wav/$s-1-with.wav $loud > $O/numbers/$s-render.txt 2>&1
  ~/bounce songs/$s.song $O/wav/$s-2-without.wav --mute $t $loud >> $O/numbers/$s-render.txt 2>&1
  ~/listen songs/$s.song --range $r --all > $O/numbers/$s-with.txt 2>&1
  for v in "$@" $a; do
    ~/bounce songs/qq-$s-$v.song $O/wav/$s-3-$v.wav $loud >> $O/numbers/$s-render.txt 2>&1
    ~/listen songs/qq-$s-$v.song --range $r --all > $O/numbers/$s-$v.txt 2>&1
  done
  echo "-- $s $t $r"; for f in $O/numbers/$s-*.txt; do echo "$(basename $f): $(grep -E "^$t " $f | head -1)"; done
}
one generative arp2 64..96 up1 up2
one the-next-chapter ost 48..72 up1 up2
one already-there pulse 40..56 cut6 cut12
echo "== single tracks, golden-ears' check"
git worktree add -q --detach ../strips $MAIN; python3 -m venv ~/v; ~/v/bin/pip -q install numpy scipy
strips() { # SONG DIR
  STRIPS_SONG=$R/songs/$1.song STRIPS_RANGE=64..96 STRIPS_DIR=$O/strips/$2 CARGO_TARGET_DIR=$T \
    cargo test --no-default-features --lib -- --nocapture strips_to_files > $O/strips-$2.txt 2>&1
  echo "strips $2: exit $?"; grep -A14 -E '^error|panicked' $O/strips-$2.txt | head -40; grep 'tracks,' $O/strips-$2.txt
}
cd ../strips; python3 $R/strips.py; strips generative before; strips qq-generative-up2 after; cd $R
~/v/bin/python quokka2.py $O/strips/before $O/strips/after 0 > $O/golden-ears.txt 2>&1; echo "golden-ears: exit $?"; cat $O/golden-ears.txt
python3 lab5.py clean

echo "== every song"
for s in songs/*.song; do
  n=$(basename "$s" .song); b=$(date +%s.%N)
  timeout 300 ~/listen "$s" --all > $O/songs/$n.txt 2> $O/songs/$n.err; e=$?
  echo "$n exit $e $(clock $b) s"
done > $O/times.txt
grep -vc 'exit 0' $O/times.txt

echo "== all tests"
cargo test --no-default-features --lib --no-fail-fast > $O/test-all.txt 2>&1; echo "all tests: exit $?"; red $O/test-all.txt
git worktree add -q --detach ../first $MAIN~1
(cd ../first; CARGO_TARGET_DIR=$T cargo check --no-default-features --lib --examples > $O/check-first.txt 2>&1; echo "the first commit alone: exit $?"; red $O/check-first.txt)

cd $R; cargo clippy --no-default-features --lib -- -A clippy::approx_constant > $O/clippy.txt 2>&1; echo "clippy: exit $?"; grep -A6 'src/listen\|src/shelf' $O/clippy.txt | head -60
grep -q 'test result: ok' $O/test.txt && grep -q 'test result: ok' $O/test-all.txt

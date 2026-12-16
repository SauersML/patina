# Same samples? old = before 15 December's pushes, base = just before the SIMD commit, simd = with it,
# pr45 = with it and #45. Every side has its own build folder and says its own name (lib.rs, SIDE).
set -u
W=$RUNNER_TEMP; L=$PWD/lab; wrong=0
git diff 41e31d6 HEAD~1 -- src > $W/pr45.diff
for s in old:f37764b base:f46ff15 simd:0cb3f0f pr45:0cb3f0f; do
  n=${s%%:*}; git worktree add -q --detach $W/$n ${s##*:} || exit 1; cp $L/pages.rs $W/$n/tests/
  printf '\n/// Which side of the comparison this is.\npub const SIDE: &str = "%s";\n' $n >> $W/$n/src/lib.rs
done
git -C $W/pr45 apply $W/pr45.diff || exit 1
# (the oldest side has no threaded render)
sed -i.bak 's/render_offline_threads(&song, 48000.0, None, engine)/render_offline(\&song, 48000.0)/' $W/old/tests/pages.rs
run() { # side out env...
  local n=$1 out=$2 t=$SECONDS; shift 2
  (cd $W/$n && env CARGO_TARGET_DIR=$W/target-$n OUT=$W/$out.txt "$@" cargo test --profile fast --no-default-features --test pages >$W/$out.log 2>&1) ||
    { echo "$out FAILED"; grep -E "^error|panicked" -A6 $W/$out.log | head -40; wrong=1; return; }
  [ "$(cat $W/$out.txt.side)" = $n ] || { echo "$out ran '$(cat $W/$out.txt.side)' and not $n"; wrong=1; }
  echo "$out: is $(cat $W/$out.txt.side), $((SECONDS-t)) s"
}
if [ "$RUNNER_OS" = Linux ]; then
  for n in old base simd pr45; do run $n $n SECS=25; done
  run pr45 pr45-4threads SECS=25 THREADS=1 ENGINE=4
  for p in "old base" "base simd" "base pr45" "pr45 pr45-4threads"; do set -- $p; python3 $L/same.py $W/$1.txt $W/$2.txt || wrong=1; done
  echo "== songs that could not load"; grep " ERR " $W/pr45.txt
else
  T="lanes::tests a_batch_is the_lanes_are parallel_cards threads_are"
  for n in simd pr45; do echo "== the repo's own bit tests, $n, on $(uname -m) macOS"
    (cd $W/$n && CARGO_TARGET_DIR=$W/target-$n cargo test --profile fast --no-default-features --lib -- $T 2>&1 | grep -E "^test |panicked|assert|left|right|vs|result|^error" -A1 | cut -c1-200 | head -60); done
  S="SECS=25 THREADS=3 ONLY=already-there,tidal-arp,the-carrying,the-next-chapter,polaris,first-rain"
  for n in base simd pr45; do mkdir -p $W/raw-$n $W/raw-$n-3; run $n $n $S RAW=$W/raw-$n; done
  for n in simd pr45; do run $n $n-3 $S THREADS=1 LANES=3 RAW=$W/raw-$n-3; done
  python3 -m venv $W/py && $W/py/bin/pip install -q numpy 2>/dev/null
  for p in "base simd" "base pr45" "simd simd-3" "pr45 pr45-3"; do set -- $p; echo "== $1 against $2"; $W/py/bin/python $L/compare.py $W/raw-$1 $W/raw-$2 || wrong=1; done
fi
exit $wrong

set -u
export CARGO_TARGET_DIR="$RUNNER_TEMP/target"
bad=0
while read -r name before after filters; do
  for side in before after; do
    git worktree add -q --force "$RUNNER_TEMP/$side-$name" "${!side}"
    cd "$RUNNER_TEMP/$side-$name"
    echo "=== $name $side ${!side}"
    timeout 900 cargo test --no-default-features --lib -- $filters > log.txt 2>&1
    grep -E '^error|^warning: unused|^  *-->|^test |panicked at|^assertion|^test result|^  *(left|right):' log.txt | head -60
    grep -A3 'panicked at' log.txt | head -60
    if grep -q '^error' log.txt && ! grep -q '^test result' log.txt; then grep -A12 '^error' log.txt | head -120; verdict="DID NOT BUILD"
    elif grep -q '^test result: FAILED' log.txt; then verdict=fails
    elif grep -q '^test result: ok. 0 passed' log.txt; then verdict="NO SUCH TEST"
    elif grep -q '^test result: ok' log.txt; then verdict=passes
    else tail -20 log.txt; verdict="DIED"; fi
    want=passes; [ $side = before ] && want=fails
    [ "$verdict" = $want ] || bad=1
    echo "$name | $side | $verdict" | tee -a "$RUNNER_TEMP/sum"
    cd "$GITHUB_WORKSPACE"
  done
done < dig/jobs.txt
echo "=== summary"; cat "$RUNNER_TEMP/sum"; exit $bad

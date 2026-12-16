set -u
export CARGO_TARGET_DIR="$RUNNER_TEMP/target"
bad=0
while IFS='|' read -r name sha filters want; do
  git worktree add -q --force "$RUNNER_TEMP/$name" "$sha"
  cd "$RUNNER_TEMP/$name"
  echo "=== $name $sha"
  timeout 1500 cargo test --no-default-features --lib -- $filters > log.txt 2>&1
  grep -E '^error|^  *-->|^test |^test result' log.txt | head -80
  grep -A4 'panicked at' log.txt | head -80
  grep -q '^test result' log.txt || { grep -A14 '^error' log.txt | head -150; tail -5 log.txt; }
  got=$(sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' log.txt | sed 's/.*:://' | sort | xargs)
  want=$(echo "$want" | xargs -n1 | sort | xargs)
  if ! grep -q '^test result' log.txt; then v="DID NOT RUN"; bad=1
  elif [ "$got" = "$want" ]; then v="as expected"; else v="NOT as expected (wanted: ${want:-none})"; bad=1; fi
  echo "$name | failing: ${got:-none} | $(grep '^test result' log.txt | cut -d. -f2) | $v" | tee -a "$RUNNER_TEMP/sum"
  cd "$GITHUB_WORKSPACE"
done < dig/jobs.txt
echo "=== summary"; cat "$RUNNER_TEMP/sum"; exit $bad

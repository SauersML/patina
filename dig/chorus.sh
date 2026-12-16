set -euo pipefail
W="$RUNNER_TEMP"
python3 -m venv "$W/py"; "$W/py/bin/pip" install -q numpy scipy
git worktree add -q "$W/src" origin/main
python3 dig/count.py "$W/src"
(cd "$W/src" && CARGO_TARGET_DIR="$W/target" cargo build --release --no-default-features --example bounce) 2>&1 | tail -5
echo "=== songs"
"$W/py/bin/python" dig/songs.py "$W/target/release/examples/bounce" "$W/src" "$PWD/out" $(cat dig/songs.txt) 2>&1 | tee out.txt
grep -q "^=== songs that hit" out.txt

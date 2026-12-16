# The macros on the lens: does it build, are the tests green, and does each new test notice its fault.
# (host_params' tests are run with the plug-in's features as well: `plug` below)
set -u
mkdir -p out; bad=0
git rev-parse HEAD~1
show() { grep -E "^error|^test result|FAILED|panicked at" -A6 "$1" | cut -c1-400 | head -${2:-60}; }
cargo test --features editor --no-fail-fast > out/tests.txt 2>&1 || bad=1
show out/tests.txt 160
grep -E "^warning" -A3 out/tests.txt | grep -B1 -A2 -E "macros|logic|shelf" | head -20
grep -qE "^error(\[|: could not compile)" out/tests.txt && exit 1
plug="--no-default-features --features plugin,editor --lib"
cargo test $plug --no-fail-fast > out/plugin.txt 2>&1 || bad=1
show out/plugin.txt 40
exit $bad

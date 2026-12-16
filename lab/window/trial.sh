#!/bin/bash
# One finished "Patina Test" on this runner: Apple's validator, pluginval with its window tests, and our own small host.
# usage: trial.sh NAME RUN SHA256
set -eo pipefail
C="$HOME/Library/Audio/Plug-Ins/Components"; D="$RUNNER_TEMP/$1"; ONE="$C/Patina Test.component"
mkdir -p "$C" "$D"
[ "$(uname -m)" = arm64 ] || { echo "STOP: not Apple Silicon"; exit 1; }
[ ! -e "$ONE" ] || { echo "STOP: there is one already"; exit 1; }
gh run download "$2" -R "$GITHUB_REPOSITORY" -n patina-test -D "$D"
ditto -x -k "$D/Patina-Test-AudioUnit-macos.zip" "$C"
trap 'mv "$ONE" "$D/"' EXIT
[ "$(shasum -a 256 "$ONE/Contents/MacOS/Patina" | cut -c1-64)" = "$3" ] || { echo "STOP: another program"; exit 1; }
echo "YES  the program is $3"
killall -9 AudioComponentRegistrar 2>/dev/null || true
for i in $(seq 30); do auval -a 2>/dev/null | grep -q "Ptst Saur" && break; sleep 2; done
auval -a 2>/dev/null | grep "Ptst Saur" || { echo "STOP: macOS doesn't list the plug-in after a minute"; exit 1; }
echo "     listed at look $i"
code=0
auval -v aumu Ptst Saur > "$D/auval.txt" 2>&1 || true
grep -E "AU VALIDATION|Global Scope Parameters|ERROR|FATAL" "$D/auval.txt" | sort | uniq -c || true
grep -q "AU VALIDATION SUCCEEDED" "$D/auval.txt" || code=1
echo "== the window, with the system's own calls"
"$RUNNER_TEMP/open_close" "$RUNNER_TEMP/window-$1.png" || { echo "ended with $?"; code=1; }
V="$RUNNER_TEMP/pluginval.app/Contents/MacOS/pluginval"
echo "== pluginval, level 5, three times over: this one counts"
"$V" --random-seed 909 --strictness-level 5 --repeat 3 --timeout-ms 120000 --validate "$ONE" > "$D/five.txt" 2>&1 || { echo "ended with $?"; code=1; }
grep -iE "editor|!!!|FAILED|SUCCESS|crash" "$D/five.txt" | sort | uniq -c || true
echo "== pluginval, level 10: to know, doesn't count"
"$V" --random-seed 909 --strictness-level 10 --timeout-ms 120000 --validate "$ONE" > "$D/ten.txt" 2>&1 || echo "ended with $?"
grep -iE "editor|!!!|FAILED|SUCCESS|crash" "$D/ten.txt" | sort | uniq -c || true
find "$HOME/Library/Logs/DiagnosticReports" -name '*.ips' -newer "$D/Patina-Test-AudioUnit-macos.zip" 2>/dev/null | sed 's/^/crash report: /' || true
[ $code = 0 ] && echo "PASSED $1" || { echo "NOT PASSED $1"; tail -60 "$D/five.txt"; }
exit $code

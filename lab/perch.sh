#!/usr/bin/env bash
# key-kestrel, for compute: Patina Guitar and Patina Piano on Linux, everything
# in one go. Needs what the app needs (ALSA headers); python3. Deletes nothing.
# The validators only run where there is xvfb-run.
set -u
cd "$(dirname "$0")/.."
results=()
step() {
    local name=$1
    shift
    echo "=== $name"
    if "$@"; then results+=("ok    $name"); else results+=("RED   $name"); fi
}
plugin="--no-default-features --features plugin"

tests() {
    cargo test $plugin,editor --lib --no-fail-fast -- \
        plugin:: host_params:: stage:: editor:: guitar:: keys:: physical:: voice_manager:: piano:: hammer::
}
timings() {
    lscpu | grep "Model name"
    uptime
    for i in 0 1 2; do target/release/examples/curtain $i || return 1; done
}
clicks() {
    for i in 1 2; do target/release/examples/leap $i || return 1; done
}
validators() {
    local dir bundled=$PWD/target/bundled failed=0
    cargo xtask bundle patina --release $plugin || return 1
    dir=$(mktemp -d)
    (
        cd "$dir" || exit 1
        curl -fsSLo clap-validator.zip https://github.com/free-audio/clap-validator/releases/download/0.4.1/clap-validator-0.4.1-127-g152b982-ubuntu-22.04.zip
        curl -fsSLo pluginval.zip https://github.com/Tracktion/pluginval/releases/download/v1.0.4/pluginval_Linux.zip
        sha256sum -c <<'EOF' || exit 1
49edadcfb407ea0dd946ce418300e853fbd2660fa4b0d00e4f19ff8eef24ad90  clap-validator.zip
c01c49d8063965c4c2dea8324468336768f5c9139e0b1caebde14c2400b55352  pluginval.zip
EOF
        unzip -p clap-validator.zip | tar xz && unzip -q pluginval.zip
        ./clap-validator validate "$bundled/Patina.clap" | tail -3
        [ "${PIPESTATUS[0]}" = 0 ] || failed=1
        xvfb-run -a ./pluginval --random-seed 909 --strictness-level 10 --skip-gui-tests --validate "$bundled/Patina.vst3" > vst3.txt 2>&1 || failed=1
        grep -n -i "testing plugin\|fail\|error\|warn\|success" vst3.txt | head -40
        exit $failed
    )
}

step "the plug-ins' tests" tests
step "nothing allocates on the audio thread" cargo test --test live_budget --no-fail-fast
step "the app and the examples compile" cargo check --features editor --bins --examples
step "the tests of the pedal, the short note, the chord let go and the low D are red without their fixes" python3 lab/without.py
step "release build of the measurements" cargo build --release $plugin --example curtain --example leap
step "time to open, memory, slowest block" timings
step "knobs that click under a ringing chord" clicks
if command -v xvfb-run > /dev/null; then
    step "clap-validator and pluginval" validators
else
    results+=("--    clap-validator and pluginval: no xvfb-run here")
fi


echo
echo "=== SUMMARY"
printf '%s\n' "${results[@]}"
! printf '%s\n' "${results[@]}" | grep -q "^RED"

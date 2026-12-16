#!/usr/bin/env bash
# rack-ranger's checks for a Linux machine (lab branches only, never merged).
#   lab/rack.sh OUT [pair] [au] [tests] [evidence]      all four if none is named
#   pair: sounds before and after #65, for listening, in OUT/pair. The quickest of the four
# From any clone of patina with this branch's history. Two builds at a time at most (JOBS=n limits cargo).
# Needs rustup; `pair` and `evidence` need numpy in ${PY:-python3}. Makes worktrees in OUT/work and leaves them there.
set -uo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); shift
what=" ${*:-pair au tests evidence} "
here=$(cd "$(dirname "$0")" && pwd)
export CARGO_BUILD_JOBS=${JOBS:-8} CARGO_TERM_COLOR=never
git -C "$here" fetch -q origin
mkdir -p "$out/work"
one=${ONE:-19fd8f5a83da7d7a2f5957fca393ca2806353bd9} # everything but 65
top=${TOP:-81e778965f75534004364db1150e56da32d8fb46} # with 65 on top
tree() { [ -d "$out/work/$1" ] || git -C "$here" worktree add -q --detach "$out/work/$1" "$2"; cd "$out/work/$1" || exit 1; }
say() { # name, log, exit code
    echo "== $1: exit $3"; grep -E "^error|^test result|FAILED|panicked|^warning: unused" "$2" | sort | uniq -c | head -20
}

if [[ $what == *" au "* ]]; then
    rustup target add aarch64-apple-darwin
    for at in "one $one" "top $top"; do
        set -- $at
        tree "au-$1" "$2"
        # (the build script compiles one Objective-C file, which a check does not need)
        echo 'fn main() {}' > build.rs
        CARGO_TARGET_DIR="$out/work/target-au" cargo check --lib --tests --target aarch64-apple-darwin \
            --no-default-features --features au > "$out/au-$1.txt" 2>&1
        say "Audio Unit code and its tests type-check, $1 ($2)" "$out/au-$1.txt" $?
    done
fi

if [[ $what == *" tests "* ]]; then
    for at in "one $one" "top $top"; do
        set -- $at
        tree "tests-$1" "$2"
        # (the panel's tests run only on a Mac in CI, though nothing in them needs one)
        CARGO_TARGET_DIR="$out/work/target-tests" cargo test --no-default-features --features plugin,editor --lib -- \
            plugin:: host_params:: editor:: panel:: tape:: voice_manager:: > "$out/tests-$1.txt" 2>&1
        say "plugin, table, panel, tape and engine tests, $1 ($2)" "$out/tests-$1.txt" $?
    done
fi

if [[ $what == *" evidence "* || $what == *" pair "* ]]; then
    for at in "base $one @head" "head $top @base"; do
        set -- $at
        tree "$1" "$2"
        grep -v "//$3" "$here/stairs.rs" > examples/stairs.rs
        CARGO_TARGET_DIR="$out/work/target-$1" cargo build --release --no-default-features --features plugin \
            --example stairs > "$out/build-$1.txt" 2>&1
        code=$?; say "renderer, $1 ($2)" "$out/build-$1.txt" $code; [ $code = 0 ] || exit 1
    done
    stairs() { "$out/work/target-$1/release/examples/stairs" "${@:2}"; }
fi

if [[ $what == *" pair "* ]]; then
    stairs base pair "$out/work/pair-base" && stairs head pair "$out/work/pair-head" || exit 1
    echo "== the pairs for listening (#65)"
    "${PY:-python3}" "$here/pair.py" "$out/work/pair-base" "$out/work/pair-head" "$out/pair" | tee "$out/pair.txt"
fi

if [[ $what == *" evidence "* ]]; then
    stairs base "$out/work/sweeps-base" & stairs head "$out/work/sweeps-head"; wait
    echo "== clicks (#65)"
    "${PY:-python3}" "$here/stairs.py" "$out/work/sweeps-base" "$out/work/sweeps-head" | tee "$out/clicks.txt"
    echo "== hiss after a note (#70)"
    stairs head hiss | tee "$out/hiss.txt"
    echo "== ns a frame: side, block, knobs, six rounds in both orders (#65)"
    for side in base head head base base head head base base head head base; do
        stairs $side time | sed "s/^/$side /"
    done | sort | awk '{k=$1" "$2" "$3; v[k]=v[k]" "$4} END {for (k in v) print k":"v[k]}' | sort -k2,2n -k3,3 -k1,1 | tee "$out/cost.txt"
fi

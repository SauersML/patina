#!/usr/bin/env bash
# key-kestrel, for compute, short: is the guitar's low string at D, and what rings
# along with it? The second test may be red; the first says whose fault that is.
set -u
cd "$(dirname "$0")/.."
echo "=== the low string by itself"
cargo test --no-default-features --features plugin,editor --lib -- the_low_string_alone a_chord_is_let_go a_chord_under_the_keys --nocapture --test-threads 1
string=$?
echo "=== the whole guitar"
cargo test --no-default-features --features plugin,editor --lib -- a_guitar_reaches_down_to_d the_open_g_string a_guitar_bends --nocapture --test-threads 1
whole=$?
echo "=== what sounds"
cargo run --release --no-default-features --features plugin --example low_d
heard=$?
echo "=== the slowest block of the guitars"
lscpu | grep "Model name"
cargo run --release --no-default-features --features plugin --example curtain 1
times=$?
echo "=== SUMMARY: string $string, whole guitar $whole, peaks $heard, times $times (0 is green)"
[ $string = 0 ] && [ $heard = 0 ] && [ $times = 0 ]

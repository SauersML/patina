# Growler's knob turned and measured, and its loudness beside the other basses.
set -u
mkdir -p out
cargo build --release --no-default-features --example bounce > out/build.txt 2>&1 || { grep -E '^error' -A8 out/build.txt | head -40; exit 10; }
python3 -m venv ~/ears && ~/ears/bin/pip install -q numpy scipy || exit 11
bad=0
for s in macro_turns basses; do
  ~/ears/bin/python lab/turns/$s.py target/release/examples/bounce . lab/turns out/turns || bad=1
done
exit $bad

"""Two more cases for examples/performance.rs: a real song with 84 lanes in four tracks, and eight tracks of chords with six moving lanes each."""
import sys

path = sys.argv[1]
text = open(path).read()
after = '    ("song", "songs/strobe-engine.song 174..184"),\n'
assert text.count(after) == 1
knobs = [("cutoff", "300 6000:4"), ("resonance", "0 2:4"), ("drive", "1 3:4"),
         ("decay", "0.2 2:4"), ("filter_env", "0 3:4"), ("detune", "0 20:4")]
worst = "".join(
    f"track t{t}\\n[C{2 + t % 4} G{2 + t % 4}]:0.125 " + "[C3 E3]:0.125 " * 30
    + "".join(f"\\nautomate t{t}.{k}\\n{v}" for k, v in knobs) + "\\n"
    for t in range(8))
more = f'    ("lanes", "songs/refrain.song 100..112"),\n    ("lanes-48", "{worst}"),\n'
open(path, "w").write(text.replace(after, after + more))

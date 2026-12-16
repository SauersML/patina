#!/usr/bin/env python3
"""A throwaway: how many oscillators of the awake cards are heard, song by song.
   heard.py patch            puts counters into src/oscillator.rs and examples/whole.rs
   heard.py count EXE        plays every ordinary song once and adds up"""
import concurrent.futures
import glob
import subprocess
import sys

NOT = {"singing-plate", "films/grain/grain", "films/bird/bird", "films/water/water", "first-rain", "guitar", "strings", "wire-and-bell"}


def patch(path, old, new):
    text = open(path).read()
    assert text.count(old) == 1, (path, text.count(old), old)
    open(path, "w").write(text.replace(old, new))


if sys.argv[1] == "patch":
    line = "        let frequency = f32::from_bits(self.frequency.load(Ordering::Relaxed));\n"
    patch("src/oscillator.rs", line, line + "        HEARD[wave as usize].fetch_add(1, Ordering::Relaxed);\n")
    patch("src/oscillator.rs", "pub struct Oscillator {\n",
          "pub static HEARD: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];\npub struct Oscillator {\n")
    patch("examples/whole.rs", '    println!("blocks {}", best.len());\n',
          '    println!("blocks {}", best.len());\n'
          '    let heard = &patina::oscillator::HEARD;\n'
          '    println!("cores {} {}", heard[0].load(std::sync::atomic::Ordering::Relaxed), heard[1].load(std::sync::atomic::Ordering::Relaxed));\n')
    sys.exit()


def play(song):
    run = subprocess.run([sys.argv[2], song, "1"], capture_output=True, text=True)
    rows = dict((k, v) for k, *v in (line.split() for line in run.stdout.splitlines() if line.strip()))
    return (song[:-5].removeprefix("songs/"), int(rows["cores"][0]), int(rows["cores"][1]), 64 * int(rows["blocks"][0])) if run.returncode == 0 else None


songs = [s for s in sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song")) if s[:-5].removeprefix("songs/") not in NOT]
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    rows = [r for r in pool.map(play, songs) if r]
silent, heard, frames = (sum(r[k] for r in rows) for k in (1, 2, 3))
print(f"{len(rows)} ordinary songs: {100 * silent / (silent + heard):.1f} % of the stepped oscillators are silent, "
      f"{(silent + heard) / 3 / frames:.2f} awake cards on average")
for name, s, h, n in sorted(rows, key=lambda r: -r[1] / max(r[1] + r[2], 1)):
    print(f"  {name:<30} silent {100 * s / max(s + h, 1):5.1f} %   awake cards {(s + h) / 3 / n:5.2f}")

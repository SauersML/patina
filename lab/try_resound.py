"""try_resound.py: lab only. resound.py with made-up takes of 12 s: one that is right, one with a block played twice, one with a block left out. None has silence."""
import json
import os
import subprocess
import sys
import tempfile

import numpy as np

LAB = os.path.dirname(os.path.abspath(__file__)) + "/"
rng = np.random.default_rng(3)
n = 48000 * 14
tone = sum(0.1 * np.sin(np.arange(n) * f + p) for f, p in ((0.031, 0), (0.0733, 1), (0.171, 2))) + 0.05 * np.convolve(rng.standard_normal(n), np.ones(8) / 8, "same")
own = np.stack([tone, 0.8 * tone], 1).astype(np.float32)
for name in ("right", "a block twice", "a block left out"):
    d = tempfile.mkdtemp()
    heard = own[48000: 48000 * 13]
    x = 48000 * 5 + 77
    if name == "a block twice":
        heard = np.concatenate([heard[:x], heard[x - 512: x], heard[x:]])
    if name == "a block left out":
        heard = np.concatenate([heard[:x], heard[x + 512:]])
    own.tofile(d + "/samples.f32")
    (np.round(heard * 32768) / 32768).astype(np.float32).tofile(d + "/film.f32")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i", d + "/film.f32", "-c:a", "pcm_s16le", d + "/film.mov"], check=True)
    began = 1000.0
    with open(d + "/blocks.csv", "w") as f:
        for i in range(n // 512):
            due = began - 1 + i * 512 / 48000
            f.write("%.6f,%.6f,%.6f,%d,512,512,0,0\n" % (due - 0.02, due - 0.019, due, i * 512))
    with open(d + "/marks.json", "w") as f:
        json.dump({"began": began, "late": 0.0}, f)
    said = subprocess.run([sys.executable, LAB + "resound.py", d], capture_output=True, text=True)
    print("==", name)
    print("\n".join(l[:230] for l in (said.stdout + said.stderr).split("\n") if l.startswith(("from one", "SAMPLE", "Trace", "NOTHING", "found again")) or "Error" in l))

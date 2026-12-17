"""Asks Patina itself how each track is heard among the others."""
import subprocess
from pathlib import Path

exe = next(p for p in Path("../app").rglob("*") if p.is_file() and p.name.lower() == "patina").resolve()
exe.chmod(0o755)
for a in (["--range", "GROOVE"], ["--range", "BIG"], []):
    r = subprocess.run([str(exe), "listen", "minor-note.song", *a], capture_output=True, text=True)
    print("==== ", *a)
    print(r.stdout[-9000:], r.stderr[-1500:])

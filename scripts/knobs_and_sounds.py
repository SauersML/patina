#!/usr/bin/env python3
"""Every knob and sound of a built Audio Unit, as patina.json (src/sounds.rs says how to read it).

    python3 -I scripts/knobs_and_sounds.py LIBRARY FILE

The library that goes into the bundle writes it itself, so the two always fit.
"""

import ctypes
import json
import pathlib
import subprocess
import sys


def commit():
    """The one this is built from. Nothing if git can't say, as in a source archive."""
    git = ["git", "describe", "--always", "--dirty", "--exclude=*"]
    try:
        return subprocess.run(git, capture_output=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return b""


library, file = map(pathlib.Path, sys.argv[1:])
ask = ctypes.CDLL(str(library.resolve())).patina_json
ask.argtypes, ask.restype = [ctypes.c_char_p], ctypes.c_char_p
said = ask(commit())
known = json.loads(said)

file.parent.mkdir(parents=True, exist_ok=True)
file.write_bytes(said)
build = known.get("build", "an unknown commit")
print(f"{file.name}: {len(known['knobs'])} knobs and {len(known['sounds'])} sounds of {build}")

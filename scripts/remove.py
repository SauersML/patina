#!/usr/bin/env python3
"""Deletes an old copy of the plugin, or borrow-voice.sh's temporary folder. Nothing else.

    python3 -I scripts/remove.py PATH ...

The scripts here call this where they had `rm -rf`, which takes whatever it is given. Every PATH has to be exactly one
of the places below. If one isn't, this stops before it deletes anything, and with it the script that called it.
A PATH that isn't there is fine.
"""
import os
import re
import shutil
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HOME = os.path.expanduser("~")
if not os.path.isabs(HOME) or os.path.abspath(HOME) == "/":
    sys.exit(f"remove.py: {HOME!r} can't be a home folder, nothing deleted")

PLUGINS = os.path.join(HOME, "Library/Audio/Plug-Ins")
PLACES = {
    os.path.abspath(p)
    for p in (
        # bundle-au.sh: what it builds and what it installs (PATINA_TEST=1 has a name of its own)
        os.path.join(REPO, "target/bundled/Patina.component"),
        os.path.join(REPO, "target/bundled/Patina Test.component"),
        os.path.join(PLUGINS, "Components/Patina.component"),
        os.path.join(PLUGINS, "Components/Patina Test.component"),
        # install-plugins.sh, on macOS and on Linux
        os.path.join(PLUGINS, "CLAP/Patina.clap"),
        os.path.join(PLUGINS, "VST3/Patina.vst3"),
        os.path.join(HOME, ".clap/Patina.clap"),
        os.path.join(HOME, ".vst3/Patina.vst3"),
    )
}
# borrow-voice.sh: mktemp's folder, with the script's own name in it
TEMPORARY = re.compile(re.escape(os.path.abspath(os.environ.get("TMPDIR") or "/tmp")) + r"/patina-voice\.[A-Za-z0-9]{6}")

paths = [os.path.abspath(p) for p in sys.argv[1:]]
if not paths:
    sys.exit(__doc__)
for p in paths:
    if p not in PLACES and not TEMPORARY.fullmatch(p):
        sys.exit(f"remove.py: {p} is not a place of the plugin's, nothing deleted")
    if p not in PLACES and os.path.isdir(p) and not os.path.islink(p):
        if any(f.is_dir(follow_symlinks=False) for f in os.scandir(p)):
            sys.exit(f"remove.py: {p} has a folder in it and should only have files, nothing deleted")

for p in paths:
    if os.path.islink(p) or os.path.isfile(p):  # (a link goes, what it points to stays; a CLAP on Linux is one file)
        os.unlink(p)
    elif os.path.isdir(p):
        shutil.rmtree(p)

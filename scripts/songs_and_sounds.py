#!/usr/bin/env python3
"""Patina-songs-and-sounds.zip: what a release carries for making music, besides the app and the plug-ins.

    python3 -I scripts/songs_and_sounds.py OUT.zip

Takes the files that git has in this checkout: the example songs (songs/), the file of every sound that comes with
Patina (patches/), the manual (docs/) and the README, with a "Start here.txt" (scripts/start-here.txt). They lie in one
folder, Patina-songs-and-sounds/, as in the repository, so the README's links to the manual and the songs work. Every
file has the time of the commit, so the same commit gives the same zip.
"""
import pathlib
import re
import subprocess
import sys
import time
import zipfile

TOP = "Patina-songs-and-sounds"
IN_IT = """
In this folder:
  songs/     the example songs, each with notes at its top: open one in Patina, or
             play it into a file with `patina SONG --render out.wav`
  patches/   the file of every sound that comes with Patina, for `patch=` in a song
             or to copy and change
  docs/      the manual: songs.md first, how a song is written
  README.md  a first song, and the first five minutes with the app
Some songs play a recording that isn't here. Patina says which.
"""


def main(out):
    root = pathlib.Path(__file__).resolve().parent.parent

    def git(*words):
        return subprocess.run(["git", "-C", str(root), *words], check=True, stdout=subprocess.PIPE).stdout.decode()

    version = re.search(r'^version = "(.*)"', (root / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    when = time.gmtime(int(git("log", "-1", "--format=%ct").strip()))[:6]
    files = sorted(f for f in git("ls-files", "-z", "songs", "patches", "docs", "README.md").split("\0") if f)
    about = (root / "scripts/start-here.txt").read_text(encoding="utf-8").replace("{version}", version) + IN_IT

    def put(zip, name, data):
        info = zipfile.ZipInfo(f"{TOP}/{name}", date_time=when)
        info.compress_type, info.external_attr = zipfile.ZIP_DEFLATED, 0o644 << 16
        zip.writestr(info, data)

    with zipfile.ZipFile(out, "w") as zip:
        put(zip, "Start here.txt", about.replace("\r\n", "\n").encode())
        for f in files:
            put(zip, f, (root / f).read_bytes())
    songs = sum(f.startswith("songs/") and f.endswith(".song") for f in files)
    patches = sum(f.startswith("patches/") and f.endswith(".patch") for f in files)
    print(f"{out}: Patina {version}, {songs} songs, {patches} patches, {len(files)} files")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])

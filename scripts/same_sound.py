#!/usr/bin/env python3
"""Does everything still sound as it did? To the last bit, for a change that nobody should hear.

    python3 scripts/same_sound.py COMMIT             this folder as it is now, against COMMIT
    python3 scripts/same_sound.py COMMIT anneal,flt  only what has one of these words in its name

It builds both and plays every song, every patch and every setting (tests/hash_songs.rs says how) twice, on this machine:
another one rounds differently. It ends with 1 and a list if something has changed. All of it takes a while; COMMIT's
sounds stay in target/before.txt.
"""
import os, pathlib, shutil, subprocess, sys

here = pathlib.Path(__file__).resolve().parent.parent
before, list_ = here / "target/before", here / "target/before.txt"


def git(*words):
    return subprocess.run(["git", *map(str, words)], cwd=here, check=True, capture_output=True, text=True).stdout.strip()


def play(folder, **names):
    test = ["cargo", "test", "--release", "--no-default-features", "--test", "hash_songs"]
    return subprocess.run([*test, "everything_sounds_as_before", "--", "--ignored", "--nocapture"], cwd=folder, env={**os.environ, **names}).returncode


if len(sys.argv) not in (2, 3) or sys.argv[1].startswith("-"):
    sys.exit(__doc__)
if len(sys.argv) == 3:
    os.environ["HASH_ONLY"] = sys.argv[2]
commit = git("rev-parse", "--verify", sys.argv[1] + "^{commit}")
if before.exists():
    git("-C", before, "checkout", "-q", "-f", "--detach", commit)
else:
    git("worktree", "add", "-q", "--detach", before, commit)
# (the older commit is asked the same questions)
shutil.copy(here / "tests/hash_songs.rs", before / "tests/hash_songs.rs")
list_.unlink(missing_ok=True)
sys.exit(play(before, HASH_OUT=str(list_)) or play(here, HASH_BEFORE=str(list_)))

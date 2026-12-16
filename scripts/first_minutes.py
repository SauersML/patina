#!/usr/bin/env python3
"""first_minutes.py README FOLDER: the README's first five minutes, word for word, for somebody with only the app.

FOLDER has the unpacked download and nothing else. The song, the line that plays it on this system and the commands
after it are taken out of README, so it can't promise more than the app does. Only where a line would open the window,
`--render` is added: the machines that run this have no sound card.
"""
import array
import os
import re
import subprocess
import sys

SYSTEM = {"darwin": "Mac", "win32": "Windows", "linux": "Linux"}[sys.platform]


def run(line):
    """In the shell that a terminal opens with."""
    print("\n$ " + line, flush=True)
    windows = ["powershell", "-NoProfile", "-Command", line + "; exit $LASTEXITCODE"]
    done = subprocess.run(windows if SYSTEM == "Windows" else ["sh", "-c", line], stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=300)
    said = done.stdout.decode("utf-8", "replace").splitlines()
    print("\n".join("  | " + x for x in said[:30]))
    assert done.returncode == 0, f"it ends with {done.returncode}"
    assert said, "it says nothing"


def loudest(path):
    """The loudest sample of each second of a stereo file at 48 kHz, 32-bit float."""
    with open(path, "rb") as f:
        x = f.read().split(b"data", 1)[1][4:]
    x = array.array("f", x[:len(x) // 4 * 4])
    seconds = [max(map(abs, x[i:i + 96_000])) for i in range(0, len(x) - 95_999, 96_000)]
    print(f"  {path}: " + " ".join(f"{s:.2f}" for s in seconds))
    return seconds


def main(readme, folder):
    with open(readme, encoding="utf-8") as f:
        page = f.read()
    song = re.search(r"^```song\n(.*?)^```", page, re.S | re.M)[1]
    program = re.search(rf"^\| {SYSTEM} \| `(.+) first\.song` \|$", page, re.M)[1]
    after = page[page.index("| Linux | `"):]
    more = [line.split(" #")[0].strip() for line in re.search(r"^```\n(.*?)^```", after, re.S | re.M)[1].splitlines()]
    assert len(more) > 3 and all(line.startswith("patina ") for line in more), more

    os.chdir(folder)
    print(f"{SYSTEM}: {sorted(os.listdir())}")
    # (as an editor on this system saves it: with Windows' line endings on Windows)
    with open("first.song", "w", encoding="utf-8") as f:
        f.write(song)
    for i, line in enumerate(["patina first.song", *more]):
        line = line.replace("patina", program, 1)
        opens = "first.song" in line and " listen " not in line and "--render" not in line
        run(line + f" --render {i}.wav" if opens else line)
        wav = re.search(r"--render (\S+)", line)
        if opens or wav:
            seconds = loudest(wav[1] if wav else f"{i}.wav")
            assert len(seconds) > 5 and min(seconds[:5]) > 0.03, "too short, or silent for a second"
    # At the level a sound card gets, and every track by itself
    for name in ["", *re.findall(r"^track (\w+)", song, re.M)]:
        run(f"{program} first.song --no-normalize --render plain.wav" + (f" --solo {name}" if name else ""))
        assert 0.03 < max(loudest("plain.wav")) < 1.0, f"{name or 'the song'} is silent or too loud"
    print("\nThe README's first five minutes work with only the app.")


main(*sys.argv[1:])

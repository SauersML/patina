"""Watch the branches lab/song-*, render each new commit, upload the result as an artifact at once.

A song's branch holds src/ and cloud.py and nothing else; whoever sent it deletes it when the result is there.
"""
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

IDLE, LONGEST = 45 * 60, 5.5 * 3600
HERE = Path(__file__).resolve().parent
WORK = HERE / "work"
WORK.mkdir(exist_ok=True)
QUIET = {k: v for k, v in os.environ.items() if not k.startswith("ACTIONS_") and "TOKEN" not in k}


def say(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def render(name, sha):
    start = time.time()
    d = WORK / sha
    d.mkdir()
    tar = subprocess.run(["git", "archive", sha], cwd=HERE, capture_output=True, check=True).stdout
    subprocess.run(["tar", "-x", "-C", str(d)], input=tar, check=True)
    (d / "app").symlink_to(HERE / "app")
    (d / "out").mkdir(exist_ok=True)
    try:
        r = subprocess.run([sys.executable, "cloud.py"], cwd=d, env=QUIET, capture_output=True, text=True, timeout=1500)
        text, code = r.stdout + r.stderr, r.returncode
    except subprocess.TimeoutExpired:
        text, code = "longer than 25 minutes", 124
    (d / "out" / "log.txt").write_text(f"exit {code}\n{text[-20000:]}")
    for i in range(4):
        u = subprocess.run(["node", str(HERE / "upload.mjs"), f"{name}-{sha[:12]}", str(d / "out")],
                           cwd=HERE, capture_output=True, text=True)
        if u.returncode == 0:
            break
        time.sleep(5 * (i + 1))
    say(name, sha[:12], "exit", code, "upload", "ok" if u.returncode == 0 else u.stderr[-400:], f"{time.time() - start:.0f} s")


def main():
    begin = last = time.time()
    seen, jobs = set(), []
    with ThreadPoolExecutor(3) as ex:
        while time.time() - begin < LONGEST:
            if any(not j.done() for j in jobs):
                last = time.time()
            if time.time() - last > IDLE:
                break
            r = subprocess.run(["git", "ls-remote", "origin", "refs/heads/lab/song-*"], cwd=HERE, capture_output=True, text=True)
            for line in r.stdout.splitlines():
                sha, ref = line.split()
                if sha in seen:
                    continue
                f = subprocess.run(["git", "fetch", "-q", "--depth", "1", "origin", sha], cwd=HERE, capture_output=True, text=True)
                if f.returncode:
                    say("fetch", ref, f.stderr[-200:])
                    continue
                seen.add(sha)
                jobs.append(ex.submit(render, ref.split("lab/song-", 1)[1], sha))
            for j in [j for j in jobs if j.done()]:
                if j.exception():
                    say("failed:", repr(j.exception()))
                jobs.remove(j)
            time.sleep(6)
    say("closed after", len(seen), "songs")


main()

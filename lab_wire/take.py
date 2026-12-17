#!/usr/bin/env python3
"""The second machine of the film: lark's and wren's end of the wire. One round: joins the song the window opens, carries both
files to where the two of them sit (carry.py), and ends when the window's side has ended it or stayed away for half a minute.
second.py starts the next one, with empty folders. Builds the Patina that the film's Mac builds, when it is a new one.
usage: take.py WORK ROUND      env: CARRY_REMOTE, UNTIL (seconds since 1970), PATINA_FROM, PATINA_BRANCH (or one commit), HEARD=1 for `patina listen`"""
import os
import re
import shutil
import subprocess
import sys
import time

HERE, WORK, ROUND = os.path.dirname(os.path.abspath(__file__)), os.path.abspath(sys.argv[1]), sys.argv[2]
FROM, BRANCH, UNTIL = os.environ["PATINA_FROM"], os.environ["PATINA_BRANCH"], float(os.environ["UNTIL"])
SOURCE, PATINA, BUILT = os.path.abspath("source"), os.path.abspath("patina-now"), os.path.abspath("built.txt")
NAMES, AWAY = ("lark", "wren"), 30


def say(*what):
    print(time.strftime("%H:%M:%S", time.gmtime()), *what, flush=True)


def newest():
    if re.fullmatch("[0-9a-f]{40}", BRANCH):
        return BRANCH
    r = subprocess.run(["git", "ls-remote", FROM, "refs/heads/" + BRANCH], capture_output=True, text=True)
    return r.stdout.split()[0] if r.returncode == 0 and r.stdout else ""


def built():
    return open(BUILT).read() if os.path.exists(BUILT) else ""


def build(commit):
    say("builds Patina", commit[:8])
    os.makedirs(SOURCE, exist_ok=True)
    git = ["git", "-C", SOURCE]
    subprocess.run([*git, "init", "-q"], check=True)
    ok = subprocess.run([*git, "fetch", "-q", "--depth", "1", FROM, commit]).returncode == 0 and \
        subprocess.run([*git, "checkout", "-q", "-f", "--detach", "FETCH_HEAD"]).returncode == 0
    target = os.path.abspath("target")
    r = subprocess.run(["cargo", "build", "--release", "--bin", "patina"], cwd=SOURCE, capture_output=True, text=True,
                       env={**os.environ, "CARGO_TARGET_DIR": target}) if ok else None
    if r and r.returncode == 0:
        shutil.copy(target + "/release/patina", PATINA + "~")
        os.replace(PATINA + "~", PATINA)
        say("Patina is ready")
    else:
        say("THIS ONE DOESN'T BUILD, the one before stays", r.stderr[-1500:] if r else "(can't fetch it)")
    with open(BUILT, "w") as f:
        f.write(commit)


def start(args, said):
    return subprocess.Popen(args, cwd=folder, stdin=subprocess.DEVNULL, stdout=open(os.path.join(folder, said), "ab"), stderr=subprocess.STDOUT)


def over(name, p):
    # It has ended, or the window has been away for so long that this is no break any more.
    log = os.path.join(folder, name, "wire.txt")
    last = (open(log).read().splitlines() or [""])[-1]
    return p.poll() is not None or not last.startswith("connected with") and time.time() - os.path.getmtime(log) > AWAY


new = newest()
if new and new != built():
    build(new)
if not os.path.exists(PATINA):
    time.sleep(30)
    sys.exit("there is no Patina yet")
# A take can start any time, and nobody wants to wait half a minute for lark then.
with open(WORK + "/islandmail.py") as f:
    client = f.read()
with open(WORK + "/islandmail.py", "w") as f:
    f.write(client.replace("30 if away < 86400", "2 if away < 86400"))
folder = os.path.abspath("round-" + ROUND)
for name in NAMES:
    os.makedirs(os.path.join(folder, name))
wires = {name: start([os.path.join(WORK, name, "islandmail"), "live", "join", "window/" + name, "--again", "--",
                      PATINA, "join", name + "/x.song", "--pipe"], name + "/wire.txt") for name in NAMES}
rest = []
try:
    say("round %s waits for the window" % ROUND)
    looked = time.time()
    while not all(os.path.exists(os.path.join(folder, name, "x.song")) for name in NAMES):
        time.sleep(0.5)
        if time.time() > UNTIL or any(p.poll() is not None for p in wires.values()):
            sys.exit("no window")
        if time.time() - looked > 30:
            looked, new = time.time(), newest()
            if new and new != built():
                sys.exit("there is a newer Patina")
    if os.environ.get("HEARD") == "1":
        os.environ["PATINA"] = PATINA  # (carry.py lets it listen after every save)
    for name in NAMES:
        rest.append(start([PATINA, "join", name + "/x.song", "--as", name], name + "/said.txt"))
        rest.append(start([sys.executable, HERE + "/carry.py", "there", name, "%s/x.%s.song" % (name, name), name + "/said.txt"], name + "/carry.txt"))
    say("lark and wren are in the song")
    while time.time() < UNTIL and not all(over(name, p) for name, p in wires.items()):
        time.sleep(1)
    for p in wires.values():  # at once: the next take may open any moment, and it must not find this round
        if p.poll() is None:
            p.terminate()
    time.sleep(8)  # the last words still go out
    say("round %s is over" % ROUND)
finally:
    for p in [*wires.values(), *rest]:
        if p.poll() is None:
            p.terminate()
    for name in NAMES if rest else ():
        for what in "said", "carry":
            with open(os.path.join(folder, name, what + ".txt")) as f:
                print("== %s, %s\n%s" % (name, what, f.read()[-6000:]))

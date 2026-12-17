"""shop.py ROUND: lab only. A Mac of GitHub's that stays for the night. It looks at the branch `lab/render-rocket-orders` once a
minute; what is new there it takes into this checkout (so that the build folder stays warm) and runs `lab/order.sh` in it.
What the order puts into $UP is this round's artifact. It ends by itself at 14:48 UTC on 17 December.
Orders are pushed by hand, to this repository, by those who may push here; nothing else is looked at."""
import base64
import datetime
import json
import os
import signal
import subprocess
import sys
import time

ROUND = sys.argv[1]
TEMP = os.environ["RUNNER_TEMP"]
UNTIL = datetime.datetime(2026, 12, 17, 14, 48, tzinfo=datetime.timezone.utc).timestamp()
FROM, BRANCH = "https://github.com/SauersML/patina", "refs/heads/lab/render-rocket-orders"
TOOLS, OUT, UP = (os.path.join(TEMP, *p) for p in (("tools",), ("out", ROUND), ("up", ROUND)))
LAST = os.path.join(TOOLS, "last-order")
for folder in (TOOLS, OUT, UP):
    os.makedirs(folder, exist_ok=True)


def git(*what):
    try:
        done = subprocess.run(["git", *what], capture_output=True, text=True, timeout=120)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return 1, "too long"


def keep_the_key_here():
    """Whatever of $UP has the wire's key in it, or a part of it, is not put up."""
    try:
        with open(os.path.join(TEMP, "wire", "key")) as f:
            key = f.read().strip()
        side = json.loads(base64.b64decode(key))
        secrets = [key, side["seed"], side["network"]] + [agent["seed"] for agent in side["agents"]]
    except (OSError, ValueError, KeyError):
        return
    for folder, _, names in os.walk(UP):
        for name in names:
            path = os.path.join(folder, name)
            with open(path, "rb") as f:
                data = f.read()
            if any(secret.encode() in data for secret in secrets):
                os.unlink(path)
                print("NOT PUT UP, there was something of the key in it:", name, flush=True)


def clock():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%H:%M:%S UTC")


before = open(LAST).read() if os.path.exists(LAST) else ""
print(clock(), "waits for an order", flush=True)
while True:
    if time.time() > UNTIL - 300:
        print(clock(), "the night is over")
        sys.exit(0)
    code, said = git("ls-remote", FROM, BRANCH)
    new = said.split()[0] if code == 0 and said else ""
    if new and new != before:
        code, said = git("fetch", "-q", "--depth", "1", FROM, BRANCH)
        if code == 0:
            break
        print(clock(), "can't fetch it:", said[-300:], flush=True)
    time.sleep(60)

code, said = git("checkout", "-q", "-f", "--detach", "FETCH_HEAD")
_, new = git("rev-parse", "HEAD")
with open(LAST, "w") as f:
    f.write(new)
_, title = git("log", "-1", "--format=%s")
print(clock(), "order", new[:8], title, said, flush=True)
env = {**os.environ, "TOOLS": TOOLS, "OUT": OUT, "UP": UP}
# (an order may say how many minutes it takes at most)
try:
    with open("lab/minutes") as f:
        minutes = min(max(int(f.read()), 1), 90)
except (OSError, ValueError):
    minutes = 35
with open(os.path.join(UP, "log.txt"), "w", buffering=1) as log:
    log.write("%s order %s: %s\n" % (clock(), new[:8], title))
    p = subprocess.Popen(["bash", "lab/order.sh"], stdout=log, stderr=subprocess.STDOUT, env=env, start_new_session=True)
    try:
        code = p.wait(min(minutes * 60, max(UNTIL - time.time(), 60)))
    except subprocess.TimeoutExpired:
        code = "TOO LONG"
    # (whatever it has started and forgotten)
    try:
        os.killpg(p.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    log.write("%s ends: %s\n" % (clock(), code))
keep_the_key_here()
if os.path.exists(os.path.join(UP, "log.txt")):
    print(open(os.path.join(UP, "log.txt")).read())

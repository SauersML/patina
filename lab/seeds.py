"""seeds.py UP PROGRAM UNTIL: lab only. The trial with real programs (tests/live_processes.rs), one seed after another, until this
time (HH:MM UTC): one worker with the ordinary 120 steps, one with 600. What fails is put up with all it has said; it goes on."""
import datetime
import os
import re
import signal
import subprocess
import sys
import threading
import time

UP, PROGRAM, UNTIL = sys.argv[1:4]
now = datetime.datetime.now(datetime.timezone.utc)
until = now.replace(hour=int(UNTIL[:2]), minute=int(UNTIL[3:]), second=0).timestamp()
lock, counts = threading.Lock(), {}


def worker(steps, seed, longest):
    while time.time() < until:
        began = time.monotonic()
        p = subprocess.Popen([PROGRAM, "--nocapture"], env=dict(os.environ, LIVE_STEPS=str(steps), LIVE_SEED=str(seed)), text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            said, how = p.communicate(timeout=longest)[0], None
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            said, how = p.communicate()[0], "NOT DONE after %d s" % longest
        how = how or ("fine" if p.returncode == 0 else "FAILED")
        took = time.monotonic() - began
        with lock:
            one = counts.setdefault(steps, {"fine": 0, "not": [], "secs": 0.0})
            one["secs"] += took
            if how == "fine":
                one["fine"] += 1
            else:
                one["not"].append(seed)
                with open(os.path.join(UP, "steps-%d-seed-%d.txt" % (steps, seed)), "w", encoding="utf-8") as f:
                    f.write(said)
                why = re.findall(r"(?m)^test (\S+) \.\.\. FAILED|(panicked at .*(?:\n.*)?)", said)
                print("steps %d, seed %d: %s after %.0f s  %s" % (steps, seed, how, took, [a or b for a, b in why][:4]), flush=True)
            total = one["fine"] + len(one["not"])
            if total % 25 == 0:
                print("steps %d: %d seeds, %d not fine, %.1f s each" % (steps, total, len(one["not"]), one["secs"] / total), flush=True)
        seed += 1


both = [threading.Thread(target=worker, args=a) for a in ((120, 1000, 240), (600, 5000, 600))]
for t in both:
    t.start()
for t in both:
    t.join()
for steps, one in sorted(counts.items()):
    print("IN ALL, steps %d: %d seeds, %d fine, not fine: %s; %.1f s each" % (
        steps, one["fine"] + len(one["not"]), one["fine"], one["not"] or "none", one["secs"] / (one["fine"] + len(one["not"]))), flush=True)

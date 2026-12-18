#!/usr/bin/env python3
"""The rounds of the night, until $END. night.sh calls this one; it would end at 8:25 by itself, and the takes may go on longer.
Before each round it takes the scripts anew from $SCRIPTS_BRANCH, so that they can be mended while it runs.
usage: second.py WORK ROUND"""
import os
import subprocess
import sys
import time

END = float(os.environ.get("END", 1797519600))  # 17 December, 15:00 UTC
FROM, BRANCH = "https://github.com/" + os.environ["GITHUB_REPOSITORY"], os.environ["SCRIPTS_BRANCH"]
n = 0
while time.time() < END:
    n += 1
    if subprocess.run(["git", "fetch", "-q", "--depth", "1", FROM, BRANCH], stderr=subprocess.DEVNULL).returncode == 0:
        subprocess.run(["git", "checkout", "-q", "FETCH_HEAD", "--", "lab_wire"])
    subprocess.run([sys.executable, "-u", "lab_wire/take.py", sys.argv[1], "%s-%d" % (sys.argv[2], n)], env={**os.environ, "UNTIL": str(END)})
    time.sleep(2)

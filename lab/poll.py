"""poll.py FILE open|list: look at a file's time every 40 ms, by opening it (as Patina does) or in its folder's list."""
import os
import sys
import time

path, how = sys.argv[1:]
print("looking", flush=True)
while True:
    try:
        if how == "open":
            os.stat(path)
        else:
            with os.scandir(os.path.dirname(path)) as folder:
                for entry in folder:
                    if entry.name == os.path.basename(path):
                        entry.stat()
    except OSError:
        pass
    time.sleep(0.04)

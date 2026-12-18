"""nokey.py KEY FOLDER: lab only, before a folder is put up: whatever in it holds something of the wire's key, or a part of it, stays here.
It looks into the files as they are and, if they are packed (.gz), at what is in them. Prints names only. Ends with 1 if it can't read the key."""
import base64
import gzip
import json
import os
import sys

with open(sys.argv[1]) as f:
    key = f.read().strip()
side = json.loads(base64.b64decode(key))
secrets = [s.encode() for s in [key, side["seed"], side["network"]] + [agent["seed"] for agent in side["agents"]]]
looked = 0
for folder, _, names in os.walk(sys.argv[2]):
    for name in names:
        path = os.path.join(folder, name)
        with open(path, "rb") as f:
            data = f.read()
        if name.endswith(".gz"):
            data += gzip.decompress(data)
        looked += 1
        if any(secret in data for secret in secrets):
            os.unlink(path)
            print("NOT PUT UP, there was something of the key in it:", name, flush=True)
print("looked for the key in %d files" % looked)

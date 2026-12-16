"""Forty held notes from VocalSet (CC BY 4.0, Zenodo 1442513): held.py OUT. Only those files are read from the archive."""
import os, re, struct, sys, time, urllib.request, zlib
url = "https://zenodo.org/api/records/1442513/files/VocalSet11.zip/content"
def part(a, b):
    for k in range(8):
        try:
            q = urllib.request.Request(url, headers={"Range": f"bytes={a}-{b}", "User-Agent": "audio-study/1.0"})
            return urllib.request.urlopen(q, timeout=60).read()
        except Exception as e: err = e; time.sleep(3)
    raise SystemExit(f"gave up: {err}")
os.makedirs(sys.argv[1], exist_ok=True)
for line in open(os.path.join(os.path.dirname(__file__), "held.txt")):
    name, method, size, at = line.rstrip("\n").split("\t"); f = name.split("/")[-1].replace(" ", "")[:-4]
    if not re.search(r"long_(messa|forte)_a", f): continue
    d = part(int(at), int(at) + int(size) + 400); a, b = struct.unpack("<HH", d[26:30]); raw = d[30+a+b:30+a+b+int(size)]
    open(f"{sys.argv[1]}/{f}.wav", "wb").write(zlib.decompressobj(-15).decompress(raw) if method == "8" else raw)
    for kind in ("f0", "notes"): open(f"{sys.argv[1]}/{f}.{kind}.csv", "w").close()

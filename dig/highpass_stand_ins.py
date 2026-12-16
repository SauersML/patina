"""highpass_stand_ins.py BOUNCE: in a checkout, the recordings that aren't in the repo, exactly as dig/highpass_songs.py makes them."""
import array, glob, math, os, re, struct, subprocess, sys
files = sorted(glob.glob("songs/*.song") + glob.glob("films/*/*.song") + glob.glob("bench/*.song"))
os.makedirs("renders", exist_ok=True)
subprocess.run([sys.argv[1], "bench/take.song", "renders/bench-take.wav", "--no-normalize"], capture_output=True)

# Recordings that aren't in the repo get stand-ins (as in whole_songs.sh): they show whether a song moves, not how it sounds
N = 48000 * 60
tone = array.array("f", [0.4 * math.sin(i * .0288) * (0.6 + 0.4 * math.sin(i * .0004)) + 0.15 * math.sin(i * .0863) for i in range(N)]).tobytes()
flat = array.array("f", [57.0] * N).tobytes()
stand = set()
for f in files:
    for k, p in re.findall(r"\b(\w+)=(\S+\.wav)", open(f).read()):
        here = os.path.join(os.path.dirname(f), p)
        if not os.path.exists(p) and not os.path.exists(here):
            stand.add(f)
            d = flat if k == "pitch" else tone
            head = b"RIFF" + struct.pack("<I", 36 + len(d)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 3, 1, 48000, 192000, 4, 32) + b"data" + struct.pack("<I", len(d))
            for q in {p, here}:
                os.makedirs(os.path.dirname(q) or ".", exist_ok=True)
                open(q, "wb").write(head + d)
print(f"stand-ins for {len(stand)} songs: {' '.join(sorted(stand))}")

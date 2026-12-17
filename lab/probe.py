"""probe.py OUT PATINA SONG: lab only. Which camera works on GitHub's Mac, how many pictures a second it gets while the song
plays and the hand moves, whether the sound is in it, and what it costs. Each way for eight seconds."""
import os
import re
import subprocess
import sys
import threading
import time

OUT, PATINA, SONG = sys.argv[1:4]
LAB = os.path.dirname(os.path.abspath(__file__))
os.makedirs(OUT, exist_ok=True)


def limit(secs, *what, **how):
    try:
        done = subprocess.run(what, capture_output=True, text=True, timeout=secs, **how)
        return (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return "TOO LONG: %s" % " ".join(what)[:80]


class Hand:
    def __init__(self):
        self.p = subprocess.Popen([os.path.join(OUT, "puppet")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)

    def __call__(self, *what):
        self.p.stdin.write(" ".join(map(str, what)) + "\n")
        said = []
        while True:
            line = self.p.stdout.readline().strip()
            if line.startswith("ok ") or not line:
                return "\n".join(said)
            said.append(line)


def events(what):
    return limit(15, "osascript", "-e", 'tell application "System Events" to ' + what)


def loads(pids):
    said = limit(10, "ps", "-axo", "pid,%cpu,comm")
    rows = [line.split(None, 2) for line in said.splitlines()[1:]]
    rows = sorted(((float(r[1]), os.path.basename(r[2])) for r in rows if len(r) == 3), reverse=True)
    return ", ".join("%s %.0f" % (name[:22], load) for load, name in rows[:6])


hand = Hand()
print(limit(10, "sw_vers", "-productVersion"), limit(10, "sysctl", "-n", "machdep.cpu.brand_string", "hw.ncpu").replace("\n", ", "))
print(hand("screen"))
print(hand("modes"))
for mode in [(1920, 1080, 3840), (1600, 900, 3200), (1920, 1080, 1920), (1600, 900, 1600)]:
    said = hand("mode", *mode)
    print(mode, said)
    if "NO" not in said:
        break
time.sleep(3)
print(hand("screen"))

app = subprocess.Popen([PATINA, SONG, "--surface"], stdout=open(os.path.join(OUT, "app.txt"), "w"), stderr=subprocess.STDOUT)
me = "(first process whose unix id is %d)" % app.pid
for _ in range(40):
    if re.search(r"\d", events("tell %s to get size of window 1" % me)):
        break
    time.sleep(0.5)
print("frontmost:", events("set frontmost of %s to true" % me))
high = int(hand("screen").split()[2])
wide = int(hand("screen").split()[1])
w, h = (1600, 900) if wide >= 1600 and high >= 940 else (wide, (high - 40) // 2 * 2)
events("tell %s to set position of window 1 to {%d, 34}" % (me, (wide - w) // 2))
events("tell %s to set size of window 1 to {%d, %d}" % (me, w, h))
time.sleep(1)
said = events("tell %s to get {position, size} of window 1" % me)
print("the window:", said)
x, y, w, h = map(int, re.findall(r"-?\d+", said)[:4])
screen = hand("screen").split()
k = int(screen[3]) / int(screen[1])
pw, ph = int(w * k) // 2 * 2, int(h * k) // 2 * 2
hand("go", x + w * 0.2, y + h * 0.5, 0.5)
hand("key", 49)
time.sleep(2)


def dance():
    for a, b in [(0.7, 0.4), (0.3, 0.7), (0.8, 0.6), (0.4, 0.3)]:
        hand("go", x + a * w, y + b * h, 1.1)
        hand("rest", 0.4)


def take(name, start, stop):
    print("== %s" % name, flush=True)
    start_at = time.time()
    p = start()
    time.sleep(1.5)
    t = threading.Thread(target=dance)
    t.start()
    time.sleep(4)
    print("   ", loads([]))
    t.join()
    said = stop(p)
    print("   " + said.replace("\n", "\n   ")[-1500:], "(%.1f s)" % (time.time() - start_at), flush=True)


def camera(codec, fps):
    def start():
        cmd = [os.path.join(OUT, "camera"), os.path.join(OUT, "sck-%s-%d.mov" % (codec, fps)), app.pid, fps, codec, x, y, w, h, pw, ph]
        return subprocess.Popen(list(map(str, cmd)), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    def stop(p):
        try:
            return p.communicate("\n", timeout=30)[0]
        except subprocess.TimeoutExpired:
            p.kill()
            return "TOO LONG " + str(p.communicate()[0])
    take("ScreenCaptureKit, %s, %d" % (codec, fps), start, stop)


camera("h264", 60)
camera("prores", 60)
camera("hevc", 30)
camera("jpeg", 60)


def ff():
    log = open(os.path.join(OUT, "ffmpeg.txt"), "w")
    return subprocess.Popen(["ffmpeg", "-hide_banner", "-y", "-f", "avfoundation", "-capture_cursor", "1", "-framerate", "60",
                             "-i", "Capture screen 0:BlackHole 2ch", "-t", "8", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "14",
                             "-c:a", "pcm_s16le", os.path.join(OUT, "ffmpeg.mov")], stdin=subprocess.DEVNULL, stdout=log, stderr=log)


def ff_ends(p):
    try:
        p.wait(20)
    except subprocess.TimeoutExpired:
        p.kill()
        return "TOO LONG"
    return "\n".join(open(os.path.join(OUT, "ffmpeg.txt")).read().replace("\r", "\n").splitlines()[-6:])


take("ffmpeg, the whole screen", ff, ff_ends)
app.terminate()
print(open(os.path.join(OUT, "app.txt")).read()[-900:])
for name in sorted(os.listdir(OUT)):
    if name.endswith(".mov"):
        path = os.path.join(OUT, name)
        print("==", name, os.path.getsize(path) // 1000, "kB")
        print("  ", limit(60, "ffprobe", "-v", "error", "-count_packets", "-show_entries",
                          "stream=codec_name,width,height,nb_read_packets,duration,avg_frame_rate,start_time", "-of", "csv=p=0", path).replace("\n", "\n   "))
        said = limit(60, "ffmpeg", "-hide_banner", "-i", path, "-vn", "-af", "volumedetect,silencedetect=n=-60dB:d=0.05", "-f", "null", "-")
        print("  ", "; ".join(re.findall(r"(?:mean|max)_volume: \S+ dB|silence_\w+: \S+", said)))
        limit(60, "ffmpeg", "-v", "error", "-y", "-ss", "3", "-i", path, "-frames:v", "1", path[:-4] + ".png")
        small = path[:-4] + ".mp4"
        limit(120, "ffmpeg", "-v", "error", "-y", "-i", path, "-c:v", "libx264", "-crf", "23", "-pix_fmt", "yuv420p", "-c:a", "aac", small)

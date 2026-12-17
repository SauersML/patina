# sounds.py: lab only, on GitHub's Mac with BlackHole as the output, which has inputs too. Each app opened with a song, Space:
# does it sound, though macOS may keep the inputs from it? Before any answer, and if macOS asks, after a no.
#   sounds.py OUT LAB NAME=APP...
import os, plistlib, signal, struct, subprocess, sys, time
from pathlib import Path
out, lab = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
sys.path.insert(0, str(lab))
from clear_away import answer, clear, events, run, whose


def loud():
    raw = out / "now.raw"
    listens = subprocess.Popen(["sox", "-D", "-t", "coreaudio", "BlackHole 2ch", "-t", "raw", "-e", "signed", "-b", "16", "-c", "1", "-r", "48000", raw], stderr=subprocess.DEVNULL)
    time.sleep(3)
    listens.send_signal(signal.SIGINT)
    listens.wait()
    data = raw.read_bytes()
    raw.unlink()
    return max(map(abs, struct.unpack(f"<{len(data) // 2}h", data[: len(data) // 2 * 2])), default=None)


print("the output now:", run("SwitchAudioSource", "-c", "-t", "output")[1], "| loudest with nobody there:", loud())
for name, app in (each.split("=", 1) for each in sys.argv[3:]):
    app = Path(app).resolve()
    if app.suffix != ".app" or not app.exists():
        print(f"NOT TRIED: {name}")
        continue
    about = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    pids = lambda: [int(p) for p in run("pgrep", "-f", app / "Contents/MacOS/")[1].split()]
    clear(out / "hand")
    run("tccutil", "reset", "Microphone", about["CFBundleIdentifier"])
    song = out / f"{name}-sounds.song"
    song.write_text("bpm 120\ntrack a additive release=0.05\n(A3:4)x64\n")
    run("open", app, "--args", song)
    time.sleep(6)
    there = pids()
    if there:
        events(f"set frontmost of (first process whose unix id is {there[0]}) to true")
        time.sleep(0.5)
        run(out / "hand", "key", 49)
    before, asked = loud(), whose()
    run("screencapture", "-x", out / f"{name}-sounds.png")
    print(f"RESULT {name}: sentence {'NSMicrophoneUsageDescription' in about}, running {bool(there)}, loudest {before}, macOS asks for: {asked}", flush=True)
    if asked:
        print("   ", answer(True, out / "hand"))
        time.sleep(1)
        after = loud()
        if after == 0 and pids():
            run(out / "hand", "key", 49)
            after = loud()
        print(f"RESULT {name}: loudest after a no: {after}", flush=True)
    for pid in pids():
        os.kill(pid, signal.SIGKILL)
    time.sleep(1.5)
clear(out / "hand")

# asked.py: lab only, on GitHub's Mac, with an output that has inputs too (BlackHole). The app opened with `open`, and the
# question for the microphone, if it comes: does the window wait for it, does the song play whatever the answer is?
#   asked.py APP OUT LAB        LAB has hand.swift, gone.swift, owners.swift
import os, shutil, signal, struct, subprocess, sys, time
from pathlib import Path

app, out, lab = (Path(a).resolve() for a in sys.argv[1:4])
SONG = "bpm 120\ntrack a additive release=0.05\n(A3:4)x64\n"
out.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(lab))
from clear_away import answer, clear, question, whose


def run(*words, limit=20):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


def events(what):
    return run("osascript", "-e", f'tell application "System Events" to {what}', limit=12)[1]


for name in ("hand", "gone", "owners"):
    done, why = run("swiftc", "-O", lab / f"{name}.swift", "-o", out / name, limit=300)
    if done != 0:
        raise SystemExit(f"NOT TRIED: {name}.swift: {why}")


def pids():
    return [int(p) for p in run("pgrep", "-f", app / "Contents/MacOS/")[1].split()]


def is_asked():
    return whose() == "Patina"


def picture(name):
    run("screencapture", "-x", out / f"{name}.png")


def tell(pid, what):
    return events(what.replace("@", f"(first process whose unix id is {pid})"))


def loud(name, secs=3):
    """The loudest sample of the next seconds on the output, where it can be recorded."""
    if not shutil.which("sox"):
        time.sleep(secs)
        return "not measured"
    raw = out / f"{name}.raw"
    listens = subprocess.Popen(["sox", "-D", "-t", "coreaudio", "BlackHole 2ch", "-t", "raw", "-e", "signed", "-b", "16", "-c", "1", "-r", "48000", raw], stderr=subprocess.DEVNULL)
    time.sleep(secs)
    listens.send_signal(signal.SIGINT)
    try:
        listens.wait(5)
    except subprocess.TimeoutExpired:
        # (while macOS' question stands there, nobody else gets at the output either)
        listens.kill()
        listens.wait()
        return "can't be recorded now"
    data = raw.read_bytes() if raw.exists() else b""
    raw.unlink(missing_ok=True)
    return max(map(abs, struct.unpack(f"<{len(data) // 2}h", data[: len(data) // 2 * 2])), default=None)


def end():
    for pid in pids():
        os.kill(pid, signal.SIGKILL)
    time.sleep(1.5)
    left = clear(out / "hand")
    if left:
        print("  cleared away:", left)


def opened(name):
    song = out / f"{name}.song"
    song.write_text(SONG)
    then = time.time()
    print("  open:", run("open", "--stdout", out / f"{name}.said.txt", "--stderr", out / f"{name}.said.txt", app, "--args", song, "--surface")[1])
    came = None
    while time.time() - then < 20 and came is None:
        came = time.time() - then if any(run(out / "gone", "there", p)[1] for p in pids()) else None
        time.sleep(0.02)
    print(f"RESULT {name}: a window after {came and round(came, 2)} s")
    return pids()[0] if pids() else None


def keys(pid, *codes):
    tell(pid, "set frontmost of @ to true")
    time.sleep(0.5)
    for code in codes:
        run(out / "hand", "key", code)


def answers(button):
    """macOS' question. (1: says no)"""
    print("  the question:", question())
    print("  ", answer(button == 1, out / "hand"), flush=True)
    time.sleep(1)


SPACE, TAB, Q = 49, 48, 12
run("tccutil", "reset", "Microphone", "com.sauers.patina")
for name, button in (("no", 1), ("yes", 2)):
    print(f"== {name}", flush=True)
    run("tccutil", "reset", "Microphone", "com.sauers.patina")
    pid = opened(name)
    if pid is None:
        continue
    time.sleep(4)
    print(f"RESULT {name}: asked at the start: {is_asked()}")
    picture(f"{name}-1-opened")
    begin = time.time()
    print("  its window answers:", tell(pid, "get position of window 1 of @"), f"after {time.time() - begin:.1f} s")
    keys(pid, SPACE)
    print(f"RESULT {name}: loudest while nobody has answered: {loud(name)}, asked: {is_asked()}")
    picture(f"{name}-2-space")
    if is_asked():
        answers(button)
        time.sleep(1)
        print(f"RESULT {name}: loudest after the answer: {loud(name)}, asked: {is_asked()}")
        picture(f"{name}-3-answered")
    keys(pid, TAB)
    time.sleep(3)
    print(f"RESULT {name}: Tab, and it asks: {is_asked()}")
    picture(f"{name}-4-tab")
    if is_asked():
        print(f"RESULT {name}: loudest while the question for Tab stands there: {loud(name)}")
        answers(button)
        print(f"RESULT {name}: loudest after that answer: {loud(name)}")
        picture(f"{name}-4-tab-answered")
    keys(pid, TAB)
    time.sleep(3)
    picture(f"{name}-5-sung")
    print(f"RESULT {name}: loudest at the end: {loud(name)}", flush=True)
    end()

print("== nobody ever answers, and it is closed", flush=True)
run("tccutil", "reset", "Microphone", "com.sauers.patina")
pid = opened("never")
if pid:
    time.sleep(3)
    print("  asked:", is_asked())
    tell(pid, "set frontmost of @ to true")
    time.sleep(0.5)
    then = time.time()
    run(out / "hand", "key", Q, "cmd")
    while pids() and time.time() - then < 15:
        time.sleep(0.02)
    print(f"RESULT never: Cmd-Q, and the program is gone after {time.time() - then:.1f} s; still there: {pids()}")
    picture("never-closed")
    end()
end()

print("== closed right after a change", flush=True)
run("tccutil", "reset", "Microphone", "com.sauers.patina")
for how in ("Cmd-Q", "button"):
    pid = opened("change-" + how)
    if pid is None:
        continue
    if is_asked():
        answers(1)
    song = out / f"change-{how}.song"
    tell(pid, "set frontmost of @ to true")
    time.sleep(1)
    # (somebody else's save, so that the song is one that has just been changed)
    song.write_text(SONG + "# editor\n")
    time.sleep(0.4)
    seen = subprocess.Popen([str(out / "gone"), "watch", str(pid)], stdout=subprocess.PIPE, text=True)
    time.sleep(0.3)
    then = time.time()
    if how == "Cmd-Q":
        run(out / "hand", "key", Q, "cmd")
    else:
        print("  button:", tell(pid, "click button 1 of window 1 of @"))
    asking = time.time() - then
    time.sleep(0.7)
    front = events("get name of first process whose frontmost is true")
    try:
        gone = {what: round(1000 * (float(at) - then)) for what, at in (line.split() for line in seen.communicate(timeout=15)[0].splitlines())}
    except subprocess.TimeoutExpired:
        seen.kill()
        gone = "still there after 15 s"
    print(f"RESULT closed by {how} right after a change: ms until gone {gone}, asking took {1000 * asking:.0f} ms, in front then: {front}", flush=True)
    end()

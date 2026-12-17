# opened.py: lab only, on GitHub's Mac. Several builds of the app, each opened many times the way Finder does it. Does a
# window come? If not after 20 seconds: where does it hang, what is on the screen, and what does the system say about it?
#   opened.py OUT LAB ROUND NAME=APP...      LAB has hand.swift and gone.swift, ROUND is a word for the file names
import os, plistlib, signal, subprocess, sys, time
from pathlib import Path

out, lab, word = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3]
apps = {name: Path(app).resolve() for name, app in (each.split("=", 1) for each in sys.argv[4:])}
SONG = "bpm 120\ntrack a additive release=0.05\n(A3:4)x16\n"
TIMES, ENOUGH, PATIENCE, ROUND = int(os.environ.get("TIMES", 2)), int(os.environ.get("ENOUGH", 1)), float(os.environ.get("PATIENCE", 20)), float(os.environ.get("ROUND", 240))
sys.path.insert(0, str(lab))
from clear_away import clear, question, whose
began, looked = time.time(), set()
out.mkdir(parents=True, exist_ok=True)


def run(*words, limit=30):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


for name in ("hand", "gone"):
    if not (out / name).exists():
        done, why = run("swiftc", "-O", lab / f"{name}.swift", "-o", out / name, limit=300)
        if done != 0:
            raise SystemExit(f"NOT TRIED: {name}.swift: {why}")


def about(app):
    return plistlib.loads((app / "Contents/Info.plist").read_bytes())


def pids(app):
    return [int(p) for p in run("pgrep", "-f", app / "Contents/MacOS/")[1].split()]


def windows(pid):
    return run(out / "gone", "there", pid)[1].split()


def end(app):
    """Only what this script has opened, and by its number."""
    for pid in pids(app):
        os.kill(pid, signal.SIGKILL)
    since = time.time()
    while pids(app) and time.time() - since < 10:
        time.sleep(0.1)
    time.sleep(1)


def look(app, name):
    """It hangs: everything that can say where."""
    for pid in pids(app):
        run("sample", pid, 2, "-file", out / f"{name}-{pid}.sample.txt", limit=60)
        about = f'process == "tccd" OR process == "Patina" OR processID == {pid} OR eventMessage CONTAINS "Patina"'
        said = run("log", "show", "--last", "30s", "--style", "compact", "--predicate", about, limit=40)[1]
        (out / f"{name}-{pid}.system.txt").write_text(said[-400_000:])
        text = (out / f"{name}-{pid}.sample.txt").read_text() if (out / f"{name}-{pid}.sample.txt").exists() else "no sample"
        begin = text.find("Call graph")
        print("\n".join("      " + line[:200] for line in text[max(begin, 0):].splitlines()[:45]))
    run("screencapture", "-x", out / f"{name}.png")
    # (whatever asks something is a window of another program)
    print("    on the screen:", run("osascript", "-e", 'tell application "System Events" to get name of every process whose visible is true')[1])


def opened(name, app, how, words):
    times, hangs = [], 0
    for n in range(TIMES):
        if time.time() - began > ROUND:
            print("    NOT TRIED any further: this round's time is up", flush=True)
            break
        song = out / f"{word}-{name}-{how}-{n}.song"
        song.write_text(SONG)
        run("tccutil", "reset", "Microphone", about(app)["CFBundleIdentifier"])
        left = clear(out / "hand")
        if left:
            print("    cleared away before:", left, flush=True)
        then = time.time()
        said = run("open", *(["-a", app, song] if how == "double-clicked" else [app, *[song if w == "SONG" else w for w in words]]))
        came, was = None, False
        while time.time() - then < PATIENCE and came is None:
            there = pids(app)
            if was and not there:
                break
            was = was or bool(there)
            came = time.time() - then if any(windows(p) for p in there) else None
            time.sleep(0.05)
        if came is not None:
            times.append(came)
        elif not pids(app):
            print(f"    {n}: it ended by itself, or never began; open said {said}", flush=True)
            hangs += 1
        else:
            print(f"    {n}: NO WINDOW after {PATIENCE:.0f} s, running {pids(app)}; open said {said}", flush=True)
            if name not in looked:
                looked.add(name)
                look(app, f"{word}-{name}-{how}-{n}")
            hangs += 1
        time.sleep(1.5)
        asked = whose()
        print(f"    {n}: {'a window after %.2f s' % came if came is not None else 'no window'}, macOS asks for: {asked}", flush=True)
        if n == 0:
            run("screencapture", "-x", out / f"{word}-{name}-{how}-asks.png")
        if asked is not None and came is None and pids(app):
            print("    answered with no:", clear(out / "hand"))
            time.sleep(2)
            print("    a window after that:", any(windows(p) for p in pids(app)), flush=True)
        if came is not None and n == TIMES - 1 and how == "with-song":
            closes(app)
        end(app)
        if hangs == ENOUGH:
            break
    took = f"{min(times):.1f} to {max(times):.1f} s" if times else "-"
    print(f"RESULT {word} | {name} | {how} | a window {len(times)} of {len(times) + hangs} times | {took}", flush=True)


def closes(app):
    """Cmd-Q, and nobody has changed anything: when is the window gone, and when the program?"""
    pid = next(p for p in pids(app) if windows(p))
    time.sleep(2)
    run("osascript", "-e", f'tell application "System Events" to set frontmost of (first process whose unix id is {pid}) to true')
    time.sleep(0.5)
    seen = subprocess.Popen([str(out / "gone"), "watch", str(pid)], stdout=subprocess.PIPE, text=True)
    time.sleep(0.2)
    then = time.time()
    run(out / "hand", "key", 12, "cmd")
    try:
        said = dict(line.split() for line in seen.communicate(timeout=15)[0].splitlines())
        gone = {what: f"{1000 * (float(at) - then):.0f} ms" for what, at in said.items()}
        print(f"    Cmd-Q: window gone after {gone.get('window')}, program after {gone.get('program')}")
    except subprocess.TimeoutExpired:
        seen.kill()
        print("    Cmd-Q: still there after 15 s")


for how, words in {"alone": [], "with-song": ["--args", "SONG"], "double-clicked": []}.items():
    for name, app in apps.items():
        print(f"== {word}: {name}, {how}", flush=True)
        if app.suffix != ".app" or not app.exists():
            print(f"NOT TRIED: that build wasn't kept ({app.name})")
            continue
        print("    it has the microphone sentence:", "NSMicrophoneUsageDescription" in about(app))
        opened(name, app, how, words)

# clicked.py: lab only, on GitHub's Mac. A song is double-clicked while Patina is still leaving another one (three seconds,
# built in for this). Does macOS start a new Patina, or is the click kept, or lost?
#   clicked.py APP OUT      OUT has gone and hand (closing.py made them)
import os, signal, subprocess, sys, time
from pathlib import Path

app, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
program = app / "Contents/MacOS/Patina"
register = ("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
said = Path("/tmp/patina-clicked.txt")
SONG = "bpm 120\ntrack a additive release=0.05\n(A3:4)x16\n"


def run(*words, limit=20):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


def pids():
    return [int(p) for p in run("pgrep", "-f", program)[1].split()]


def windows(pid):
    return run(out / "gone", "there", pid)[1].split()


def lines():
    return [line.split(" ", 2) for line in said.read_text().splitlines()] if said.exists() else []


def until(ask, limit=60.0):
    since = time.time()
    while time.time() - since < limit:
        if ask():
            return True
        time.sleep(0.05)
    return False


def click(name, other, way, wait):
    """A song is open, it's closed (or not), and after so many seconds a song is double-clicked."""
    print(f"== {name}: {way or 'left open'}, and {wait} s later a double-click on {'another' if other else 'the same'} song", flush=True)
    folder = out / name
    folder.mkdir()
    first, second = folder / "first.song", folder / ("second.song" if other else "first.song")
    for file in {first, second}:
        file.write_text(SONG)
    said.write_text("")
    print("  open:", run("open", "-a", app, first))
    if not until(lambda: any(what.startswith("turns to") for _, _, what in lines()) and any(windows(p) for p in pids())):
        run("screencapture", "-x", out / f"{name}-never-open.png")
        print("  NOT TRIED: the first song never opened;", lines(), "running:", pids())
        return None
    one = next(p for p in pids() if windows(p))
    time.sleep(3)
    print("  comes forward:", run("osascript", "-e", 'tell application "System Events" to set frontmost of '
                                  f"(first process whose unix id is {one}) to true"))
    time.sleep(0.5)
    then = time.time()
    if way == "Cmd-Q":
        run(out / "hand", "key", 12, "cmd")
    elif way == "button":
        print("  the button:", run("osascript", "-e", 'tell application "System Events" to click (first button of window 1 of '
                                   f'(first process whose unix id is {one}) whose subrole is "AXCloseButton")'))
    time.sleep(max(0, then + wait - time.time()))
    is_there, clicked = one in pids(), time.time()
    done = run("open", "-a", app, second)
    print(f"  the first Patina is still there: {is_there}; open took {time.time() - clicked:.1f} s and said {done}")
    is_open = until(lambda: any(float(at) > then and what == f"turns to {second}" for at, _, what in lines()), 20)
    if way is None and not other:
        is_open = True
    time.sleep(1)
    with_window = [p for p in pids() if windows(p)]
    for at, pid, what in lines():
        print(f"  {float(at) - then:7.2f} s  {'the first' if int(pid) == one else 'a new one'} {what}")
    new = [p for p in with_window if p != one]
    print(f"  THE CLICKED SONG {'IS OPEN' if is_open and with_window else 'NEVER OPENED'}; "
          f"windows: {'the first' if one in with_window else ''} {'a new one' if new else ''}", flush=True)
    run("screencapture", "-x", out / f"{name}.png")
    for pid in pids():
        os.kill(pid, signal.SIGKILL)
    until(lambda: not pids(), 10)
    time.sleep(2)
    return bool(is_open and with_window)


print("registered:", run(register, "-f", app))
good = {name: click(name, *how) for name, how in {
    "open-other": (True, None, 0.5),
    "quit-other": (True, "Cmd-Q", 0.5),
    "quit-same": (False, "Cmd-Q", 0.5),
    "quit-other-late": (True, "Cmd-Q", 2.5),
    "button-other": (True, "button", 0.5),
}.items()}
print("RESULT", good)
sys.exit(not all(good.values()))

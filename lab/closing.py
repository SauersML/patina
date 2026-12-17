# closing.py: lab only. A real window is closed right after a change, on Linux, Windows and a Mac: when is the sound off,
# when is the window gone, when is the program, and is a save heard that comes a second later?
#   closing.py PATINA OUT [LAB]     LAB has hand.swift and gone.swift (Mac). PATINA may be an app's folder on a Mac.
import os, re, signal, struct, subprocess, sys, time
from pathlib import Path

MAC, WIN = sys.platform == "darwin", sys.platform == "win32"
what, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
program = what / "Contents/MacOS/Patina" if what.suffix == ".app" else what
SONG = "bpm 120\nautomate chorus_mix\n0.3\ntrack a additive release=0.05\n(A3:4)x64\n"
out.mkdir(parents=True, exist_ok=True)


def run(*words, limit=20):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


def until(ask, what, limit=20.0, every=0.02):
    since = time.time()
    while time.time() - since < limit:
        if ask():
            return time.time()
        time.sleep(every)
    raise SystemExit(f"NOT TRIED: {what} never came")


if WIN:
    import ctypes
    from ctypes import wintypes
    user = ctypes.windll.user32
    Each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def windows(pid):
        found = []

        def each(window, _):
            owner = wintypes.DWORD()
            user.GetWindowThreadProcessId(window, ctypes.byref(owner))
            size = wintypes.RECT()
            user.GetWindowRect(window, ctypes.byref(size))
            if owner.value == pid and user.IsWindowVisible(window) and size.right - size.left > 300:
                found.append(window)
            return True

        user.EnumWindows(Each(each), 0)
        return found

    def key(*codes):
        for code in codes:
            user.keybd_event(code, 0, 0, 0)
        for code in reversed(codes):
            user.keybd_event(code, 0, 2, 0)

    def front(pid):
        # (Windows lets a program come forward only after a key)
        key(0x12)
        user.SetForegroundWindow(windows(pid)[0])

    def space(pid):
        key(0x20)

    def close(pid, way):
        if way == "button":
            user.PostMessageW(windows(pid)[0], 0x0112, 0xF060, 0)
        else:
            key(0x12, 0x73)

elif MAC:
    lab = Path(sys.argv[3]).resolve()
    for name in ("hand", "gone"):
        done, why = run("swiftc", "-O", lab / f"{name}.swift", "-o", out / name, limit=300)
        if done != 0:
            raise SystemExit(f"NOT TRIED: {name}.swift: {why}")

    def windows(pid):
        return run(out / "gone", "there", pid)[1].split()

    def asks(pid, what):
        whose = f"(first process whose unix id is {pid})"
        return run("osascript", "-e", f'tell application "System Events" to {what.replace("@", whose)}')

    def front(pid):
        print("  comes forward:", asks(pid, "set frontmost of @ to true"))

    def space(pid):
        run(out / "hand", "key", 49)

    def close(pid, way):
        if way == "button":
            print("  the button:", asks(pid, 'click (first button of window 1 of @ whose subrole is "AXCloseButton")'))
        else:
            run(out / "hand", "key", 12, "cmd")

else:

    def windows(pid):
        return run("xdotool", "search", "--onlyvisible", "--pid", pid)[1].split()

    def front(pid):
        run("xdotool", "windowactivate", "--sync", windows(pid)[-1])

    def space(pid):
        run("xdotool", "key", "space")

    def close(pid, way):
        run(*(["wmctrl", "-i", "-c", windows(pid)[-1]] if way == "button" else ["xdotool", "key", "alt+F4"]))


def ear(file):
    """What records the sound, or None where nothing can."""
    if WIN:
        return None
    raw = ["-t", "raw", "-e", "signed", "-b", "16", "-c", "1", "-r", "48000", str(file)]
    if MAC:
        return subprocess.Popen(["sox", "-D", "-t", "coreaudio", "BlackHole 2ch", *raw], stderr=subprocess.DEVNULL)
    words = "parec -d ear.monitor --raw --format=s16le --rate=48000 --channels=1 --latency-msec=20"
    return subprocess.Popen(words.split(), stdout=open(file, "wb"))


def silent_since(file, ended):
    """When the last sound was, if the recording ended then."""
    data = file.read_bytes()
    all = struct.unpack(f"<{len(data) // 2}h", data[: len(data) // 2 * 2])
    loud = [i for i in range(0, len(all), 48) if max(map(abs, all[i : i + 48])) > 60]
    return (ended - (len(all) - loud[-1] - 48) / 48000, len(loud)) if loud else (None, 0)


def start(song, *more):
    log = open(out / f"{song.parent.name}.txt", "ab")
    return subprocess.Popen([str(program), str(song), "--surface", *more], stdout=log, stderr=log)


def after(then, when):
    return "never" if when is None else f"{1000 * (when - then):.0f} ms"


class Editor:
    """Somebody who has the song open and saves later. On Windows nobody can put a new file in the place of one that Python
    has open, so there it only keeps the old text, as an editor does, and opens the file when it saves."""

    def __init__(self, song):
        self.song, self.file = song, None if WIN else open(song, "r+b")

    def save(self, text):
        if not WIN:
            self.file.write(text.encode())
            return self.file.close()
        for _ in range(100):
            try:
                return self.song.write_text(text, newline="\n")
            except PermissionError:
                time.sleep(0.01)
        raise SystemExit("NOT TRIED: the editor can't save, somebody has the song for themselves")


def one(name, way):
    print(f"== {name}: closed by {way}, right after a change", flush=True)
    folder = out / name
    folder.mkdir()
    song, own = folder / "x.song", folder / "x.lark.song"
    song.write_text(SONG, newline="\n")
    listens = ear(folder / "ear.raw")
    time.sleep(1)
    patina = start(song)
    until(lambda: patina.poll() is not None or windows(patina.pid), "the window of the first start", 60, 0.2)
    if patina.poll() is not None:
        raise SystemExit("NOT TRIED: it ended at once: " + (out / f"{name}.txt").read_text()[-800:])
    time.sleep(2)
    front(patina.pid)
    time.sleep(0.5)
    space(patina.pid)
    time.sleep(3)
    # Somebody else changes something, so a new file comes into the old one's place, and is gone at once
    lark = subprocess.Popen([str(program), "join", str(song), "--as", "lark"], stdout=subprocess.DEVNULL)
    until(lambda: own.exists() and own.read_text() == SONG, "lark's file")
    time.sleep(1)
    editor = Editor(song)
    own.write_text(SONG + "# lark\n", newline="\n")
    until(lambda: "# lark" in song.read_text(), "lark's line in the song")
    lark.kill()
    time.sleep(0.3)
    seen = None
    if MAC:
        seen = subprocess.Popen([str(out / "gone"), "watch", str(patina.pid)], stdout=subprocess.PIPE, text=True)
        time.sleep(0.2)
    then = time.time()
    close(patina.pid, way)
    did = time.time()
    window = ended = None
    late = False
    while time.time() - then < 12 and ended is None:
        now = time.time()
        if not late and now - then >= 1:
            editor.save(SONG + "# editor\n")
            late = True
        if not MAC and window is None and not windows(patina.pid):
            window = time.time()
        if patina.poll() is not None:
            ended = time.time()
        time.sleep(0.005)
    if not late:
        time.sleep(max(0, then + 1 - time.time()))
        editor.save(SONG + "# editor\n")
    if seen:
        time.sleep(0.1)
        seen.kill()
        said = dict(line.split() for line in seen.stdout.read().splitlines())
        window = float(said["window"]) if "window" in said else None
    time.sleep(1)
    quiet = None
    if listens:
        listens.send_signal(signal.SIGINT if MAC else signal.SIGTERM)
        listens.wait()
        quiet, much = silent_since(folder / "ear.raw", time.time())
        print(f"  heard before that: {much} ms of sound")
    if patina.poll() is None:
        patina.kill()
    says = song.read_text()
    print(f"  asking to close took {after(then, did)}")
    print(f"  SOUND OFF {after(then, quiet) if listens else 'not measured here'}, WINDOW GONE {after(then, window)}, "
          f"PROGRAM GONE {after(then, ended)}")
    lines = [line for line in ("# lark", "# editor") if line in says]
    files = sorted(f.name for f in folder.iterdir() if f.suffix != ".raw")
    print(f"  the song has {lines}, beside it: {files}", flush=True)
    good = window is not None and window - then < 0.5 and ended is not None and len(lines) == 2
    return good and (not listens or quiet is not None and quiet - then < 0.5)


def again(name, other):
    """Mac: the app is opened again half a second after Cmd-Q, while it's still leaving the song."""
    print(f"== {name}: Cmd-Q, and the app is opened again half a second later", flush=True)
    folder = out / name
    folder.mkdir()
    song, own = folder / "x.song", folder / "x.lark.song"
    next = folder / "y.song" if other else song
    for file in {song, next}:
        file.write_text(SONG)

    def pids(file):
        return [int(p) for p in run("pgrep", "-f", f"{program} {file} --surface")[1].split()]

    print("  open:", run("open", what, "--args", song, "--surface"))
    until(lambda: pids(song) and windows(pids(song)[0]), "the window of the app opened with open", 60, 0.2)
    first = pids(song)[0]
    time.sleep(2)
    front(first)
    lark = subprocess.Popen([str(program), "join", str(song), "--as", "lark"], stdout=subprocess.DEVNULL)
    until(lambda: own.exists() and own.read_text() == SONG, "lark's file")
    time.sleep(1)
    own.write_text(SONG + "# lark\n")
    until(lambda: "# lark" in song.read_text(), "lark's line in the song")
    lark.kill()
    time.sleep(0.3)
    then = time.time()
    close(first, "Cmd-Q")
    time.sleep(0.5)
    print(f"  the first one is still there: {first in pids(song)}, its windows: {windows(first)}")
    print("  open:", run("open", what, "--args", next, "--surface"))
    came = None
    while time.time() - then < 25 and came is None:
        news = [p for p in pids(next) if p != first and windows(p)]
        came = time.time() if news else None
        time.sleep(0.05)
    print(f"  THE SONG IS OPEN AGAIN {after(then, came)} after Cmd-Q; the first one is still there: {first in pids(song)}")
    run("screencapture", "-x", out / f"{name}.png")
    for pid in pids(next) + pids(song):
        os.kill(pid, signal.SIGKILL)
    return came is not None


good = [one("button", "button"), one("key", "Cmd-Q" if MAC else "Alt-F4")]
if MAC and what.suffix == ".app":
    good += [again("same", False), again("other", True)]
print("GOOD" if all(good) else f"NOT GOOD: {good}")
sys.exit(not all(good))

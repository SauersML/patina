"""Does a save arrive if Patina has put a new file in the song's place while an editor had it open?

    try.py NAME=PATINA,NAME=PATINA OUT EDITOR...
                                       editors: vim nano emacs code textedit notepad

Real editors, driven by their keys. For each: how it saves (the steps on the file, in order),
and then every way through this: the editor opens x.song; somebody types a line there, before or
after lark changes a note in the same song; ten seconds pass; Patina stays, or leaves, or leaves
and is started again by wren; the editor saves. If the editor asks something, every answer is tried.
"""
import json, os, re, shutil, signal, subprocess, sys, threading, time
from pathlib import Path

# (more than one version of the program, to compare them)
VERSIONS = {name: os.path.abspath(path) for name, path in (v.split("=") for v in sys.argv[1].split(","))}
OUT, EDITORS = Path(sys.argv[2]).absolute(), sys.argv[3:]
HERE = Path(__file__).parent
SYSTEM = {"linux": "Linux", "darwin": "Mac", "win32": "Windows"}[sys.platform]
# (not in /tmp: there vim and Emacs save in another way, without a copy of the old file)
ROOT = Path.home() / "ed"
SONG = "# drums by hand\nbpm 120\ntrack bass\nC2:1 D2\ntrack lead\nC4:1 D4\n"
# What lark does: a note that leaves the file as long as it was, one that doesn't, and a line of its own
NOTES = {"same length": ("C4:1 D4", "C4:1 E4"), "longer": ("C4:1 D4", "C4:1 E4:1.5"), "new line": ("C4:1 D4\n", "C4:1 D4\nG4:1 A4\n")}
HERE_OR_NOT = {"stays": "Patina stays", "left": "Patina has left", "back": "Patina has left and wren has started it again", "soon": "Patina stays and the editor saves at once"}
CASES = [
    (typed, note, who)
    for typed, note in (("after", "same length"), ("before", "same length"), ("before", "longer"), ("before", "new line"))
    for who in ("stays", "left", "back")
] + [("before", note, "soon") for note in ("same length", "new line")]
PAUSE = 10


def run(*argv, **more):
    return subprocess.run(argv, capture_output=True, text=True, timeout=60, **more)


def until(what, seconds, every=0.05):
    end = time.time() + seconds
    while time.time() < end:
        got = what()
        if got:
            return got
        time.sleep(every)
    return what()


def read(path):
    for _ in range(50):
        try:
            return Path(path).read_text(encoding="utf-8")
        except (PermissionError, UnicodeDecodeError):
            time.sleep(0.02)
        except FileNotFoundError:
            return ""
    return ""


class Lines:
    """What a program says, a line at a time, with the moment it came."""

    def __init__(self, argv, tty=False, **more):
        self.all = []
        if tty:
            # (some programs keep their lines back unless a terminal reads them)
            import pty

            ours, theirs = pty.openpty()
            self.child = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=theirs, stderr=theirs, **more)
            os.close(theirs)
            self.from_child = os.fdopen(ours, encoding="utf-8", errors="replace")
        else:
            self.child = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace", **more)
            self.from_child = self.child.stdout
        threading.Thread(target=self.hear, daemon=True).start()

    def hear(self):
        try:
            for line in self.from_child:
                self.all.append((time.time(), line.rstrip()))
        except OSError:
            pass  # (a terminal ends this way)

    def said(self, since=0.0):
        return [line for at, line in list(self.all) if at >= since]


class Patina(Lines):
    def __init__(self, version, song, name):
        apart = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if SYSTEM == "Windows" else {}
        super().__init__([VERSIONS[version], "join", str(song), "--as", name], **apart)
        self.file = song.with_name(f"x.{name}.song")
        if not until(lambda: any("You are" in line for line in self.said()), 60):
            raise RuntimeError(f"patina join did not begin: {self.said()}")

    def leave(self):
        """Ctrl-C (on Windows Ctrl-Break, which can be sent to one program alone)."""
        self.child.send_signal(signal.CTRL_BREAK_EVENT if SYSTEM == "Windows" else signal.SIGINT)
        try:
            self.child.wait(15)
        except subprocess.TimeoutExpired:
            self.child.kill()
            return "had to be killed"
        return "left"


# ---- the editors -----------------------------------------------------------------------------


class Editor:
    """`edit` and `save` give back what was asked on the way: (question, answer)."""

    trace = None
    # What the answers mean, for the table
    yes, no, reload = "go on", "don't", None

    def ask(self, answer, seconds=2.5):
        asked = []
        while True:
            question = until(self.question, seconds, 0.1)
            if not question or asked and question == asked[-1][0]:
                return asked
            asked.append((question, answer))
            self.answer(question, answer)
            time.sleep(0.6)
            if len(asked) > 4:
                return asked


class Terminal(Editor):
    """In a terminal of its own (tmux), whose screen can be read."""

    def tmux(self, *what):
        return run("tmux", "-L", f"ed-{os.getpid()}", *what).stdout

    def open(self, song, trace=None):
        argv = [*self.argv, song.name]
        if trace:
            calls = "openat,open,creat,rename,renameat,renameat2,link,linkat,unlink,unlinkat,truncate,ftruncate,write,pwrite64,close,fsync,fdatasync"
            argv = ["strace", "-f", "-ttt", "-y", "-s", "24", "-e", f"trace={calls}", "-o", str(trace), *argv]
        self.tmux("new-session", "-d", "-s", "e", "-x", "150", "-y", "30", "-c", str(song.parent), " ".join(argv))
        until(lambda: "bpm 120" in self.screen(), 20)
        time.sleep(0.5)

    def screen(self):
        return "\n".join(line.rstrip() for line in self.tmux("capture-pane", "-p", "-t", "e").splitlines() if line.strip(" ~"))

    def keys(self, *keys):
        self.tmux("send-keys", "-t", "e", *keys)
        time.sleep(0.15)

    def type(self, text):
        self.tmux("send-keys", "-t", "e", "-l", text)
        time.sleep(0.3)

    def question(self):
        found = [line.strip() for line in self.screen().splitlines() if re.search(self.asks, line)]
        return " / ".join(found)

    def quit(self):
        self.tmux("kill-server")
        time.sleep(0.3)


class Vim(Terminal):
    argv, asks = ["vim"], r"\(y/n\)\??$|\(L\)oad File"

    def version(self):
        return run("vim", "--version").stdout.splitlines()[0]

    def edit(self, text, answer):
        self.keys("Escape")
        self.type("gg")
        self.type("A" + text)
        self.keys("Escape")
        return self.ask(answer)

    def save(self, answer):
        self.type(":w")
        self.keys("Enter")
        asked = self.ask(answer)
        if "Press ENTER" in self.screen():
            self.keys("Enter")
        return asked

    def answer(self, question, answer):
        if "(L)oad" in question:
            return self.type("l" if answer == "reload" else "o")
        self.type("y" if answer == "yes" else "n")


class Nano(Terminal):
    argv, asks = ["nano"], r"[Cc]ontinue saving|changed.*\?|[Ss]ave anyway"

    def version(self):
        return run("nano", "--version").stdout.splitlines()[0]

    def edit(self, text, answer):
        self.keys("C-e")
        self.type(text)
        return self.ask(answer)

    def save(self, answer):
        self.keys("C-o")
        self.keys("Enter")
        return self.ask(answer)

    def answer(self, question, answer):
        self.type("y" if answer == "yes" else "n")


class Emacs(Terminal):
    argv, asks = ["emacs", "-nw"], r"really edit the buffer|Save anyway|\(yes or no\)|\(y or n\)"
    reload = "read it again"

    def version(self):
        return run("emacs", "--version").stdout.splitlines()[0]

    def edit(self, text, answer):
        # (it may ask at the first key, and then the others would be answers)
        self.keys("M-<")
        self.keys("C-e")
        self.type(text[:1])
        asked = self.ask(answer, 1.5)
        if asked and answer == "no":
            return asked
        if asked:
            # whether the key itself got through depends on the answer
            self.keys("M-<")
            self.keys("C-e")
        self.type(text[1:] if not asked or answer == "yes" else text)
        return asked + self.ask(answer, 1)

    def save(self, answer):
        self.keys("C-x")
        self.keys("C-s")
        return self.ask(answer)

    def answer(self, question, answer):
        if "really edit" in question:
            return self.type({"yes": "y", "no": "n", "reload": "r"}[answer])
        long = "yes or no" in question
        self.type(("yes" if long else "y") if answer == "yes" else ("no" if long else "n"))
        if long:
            self.keys("Enter")


class Code(Editor):
    """VS Code, through its own debugging port (code.mjs)."""

    yes, no = "Overwrite", "leave it"

    def version(self):
        return "VS Code " + getattr(self, "is_version", "")

    def open(self, song, trace=None):
        self.talk = subprocess.Popen(["node", str(HERE / "code.mjs"), str(song)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
        self.is_version = self.tell("wait")
        time.sleep(3)

    def tell(self, what, text=""):
        self.talk.stdin.write(json.dumps({"do": what, "text": text}) + "\n")
        self.talk.stdin.flush()
        line = self.talk.stdout.readline()
        if not line:
            raise RuntimeError("code.mjs has ended")
        said = json.loads(line)
        if said.get("error"):
            raise RuntimeError(said["error"])
        return said.get("text", "")

    def screen(self):
        return self.tell("screen")

    def question(self):
        return self.tell("question")

    def edit(self, text, answer):
        self.tell("type", text)
        return self.ask(answer)

    def save(self, answer):
        self.tell("save")
        return self.ask(answer, 4)

    def answer(self, question, answer):
        self.tell("overwrite" if answer == "yes" else "dismiss")

    def quit(self):
        try:
            self.tell("quit")
        except Exception:
            pass
        self.talk.kill()
        time.sleep(1)


class TextEdit(Editor):
    yes, no = "Save Anyway", "Revert, or the other button"

    def osa(self, script):
        done = run("osascript", "-e", script)
        if done.returncode:
            raise RuntimeError(done.stderr.strip())
        return done.stdout.strip()

    def version(self):
        return "TextEdit " + self.osa('version of application "TextEdit"') + ", macOS " + run("sw_vers", "-productVersion").stdout.strip()

    def keystroke(self, what):
        self.osa(f'tell application "System Events" to {what}')
        time.sleep(0.4)

    def open(self, song, trace=None):
        run("open", "-F", "-a", "TextEdit", str(song))
        until(lambda: "bpm 120" in self.screen(), 30, 0.5)
        self.osa('tell application "TextEdit" to activate')
        time.sleep(1)

    def screen(self):
        try:
            return self.osa('tell application "TextEdit" to get text of document 1')
        except RuntimeError as e:
            return f"({e})"

    def question(self):
        """A sheet or a panel, with its text and its buttons."""
        parts = []
        for of in ("sheet 1 of window 1", '(first window whose subrole is "AXDialog")'):
            for what in ("value of static texts", "name of buttons"):
                try:
                    got = self.osa(f'tell application "System Events" to tell process "TextEdit" to get {what} of {of}')
                except RuntimeError:
                    continue
                if got.strip(", "):
                    parts.append(got)
        return " | ".join(parts)

    def edit(self, text, answer):
        self.osa('tell application "TextEdit" to activate')
        self.keystroke("key code 126 using command down")
        self.keystroke("key code 124 using command down")
        self.keystroke(f'keystroke "{text}"')
        return self.ask(answer)

    def save(self, answer):
        self.osa('tell application "TextEdit" to activate')
        self.keystroke('keystroke "s" using command down')
        return self.ask(answer, 4)

    def answer(self, question, answer):
        buttons = [b.strip() for b in question.split("|")[-1].split(",")]
        keep = [b for b in buttons if re.search("anyway|keep|overwrite", b, re.I)]
        rest = [b for b in buttons if b and b not in keep and b != "missing value"]
        button = (keep if answer == "yes" else rest or keep or buttons)[:1] or buttons[:1]
        self.keystroke(f'tell process "TextEdit" to click button "{button[0]}" of sheet 1 of window 1')

    def quit(self):
        for pid in run("pgrep", "-x", "TextEdit").stdout.split():
            os.kill(int(pid), signal.SIGKILL)
        time.sleep(1)


class Notepad(Editor):
    def version(self):
        return "Notepad, Windows " + ".".join(str(n) for n in sys.getwindowsversion()[:3])

    def open(self, song, trace=None):
        from pywinauto import Application

        self.app = Application(backend="win32").start(f'notepad.exe "{song}"')
        self.window = self.app.window(class_name="Notepad")
        self.window.wait("ready", 30)
        time.sleep(1)

    def screen(self):
        return self.window.child_window(class_name_re="Edit|RichEdit.*").window_text().replace("\r\n", "\n")

    def question(self):
        boxes = [w for w in self.app.windows() if w.class_name() == "#32770"]
        return " / ".join(" ".join([w.window_text(), *(c.window_text() for c in w.children())]) for w in boxes)

    def edit(self, text, answer):
        self.window.set_focus()
        self.window.type_keys("^{HOME}{END}" + text, with_spaces=True)
        return self.ask(answer)

    def save(self, answer):
        self.window.type_keys("^s")
        return self.ask(answer)

    def answer(self, question, answer):
        self.app.window(class_name="#32770").type_keys("%y" if answer == "yes" else "%n")

    def quit(self):
        self.app.kill()
        time.sleep(0.5)


# ---- who touches the file, and how -----------------------------------------------------------


def watcher(folder):
    """Everything that happens in the folder, in order."""
    if SYSTEM == "Linux":
        told = Lines(["inotifywait", "-m", "-q", "--format", "%e %f", str(folder)])
    elif SYSTEM == "Mac":
        told = Lines(["sudo", "-n", "fs_usage", "-w", "-f", "filesys"], tty=True)
        time.sleep(1)
    else:
        told = Lines([sys.executable, "-u", str(HERE / "watch_windows.py"), str(folder)])
    time.sleep(1.5)
    return told


def steps(told, since, folder):
    lines = told.said(since)
    if SYSTEM == "Mac":
        lines = [re.sub(r"\s+", " ", line) for line in lines if "x.song" in line or f"ed/{folder.name}" in line]
        lines = [line for line in lines if not re.search(r" (python|Python|mds|mdworker|fseventsd|lsof|patina)\S*$", line) and not re.search(r" (stat64|lstat64|getattrlist|access|fstatat64|getxattr|listxattr|statfs64|readlink) ", line)]
    once = []
    for line in lines:
        if once and once[-1][0] == line:
            once[-1][1] += 1
        else:
            once.append([line, 1])
    return [line if n == 1 else f"{line} (x{n})" for line, n in once][:60]


def holders(song):
    """Who has the file, or anything beside it, open right now."""
    if SYSTEM == "Linux":
        found = []
        for link in Path("/proc").glob("[0-9]*/fd/*"):
            try:
                to = os.readlink(link)
            except OSError:
                continue
            if to.startswith(str(song.parent) + "/"):
                try:
                    who = (link.parent.parent / "comm").read_text().strip()
                except OSError:
                    continue
                found.append(f"{who} has {to.rsplit('/', 1)[1]}")
        return found
    if SYSTEM == "Mac":
        lines = run("lsof", "-w", "+d", str(song.parent)).stdout.splitlines()[1:]
        return [" ".join([line.split()[0], *line.split()[3:5], line.rsplit("/", 1)[-1]]) for line in lines if "x.song" in line]
    import psutil

    found = []
    for p in psutil.process_iter(["name"]):
        if p.info["name"].lower() in ("notepad.exe", "code.exe"):
            try:
                found += [f"{p.info['name']} has {Path(f.path).name}" for f in p.open_files() if Path(f.path).parent == song.parent]
            except psutil.Error:
                pass
    return found


def number(song):
    return song.stat().st_ino


def fresh(name):
    folder = ROOT / name
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    song = folder / "x.song"
    song.write_bytes(SONG.encode())
    return song


def picture(name):
    if SYSTEM == "Mac":
        run("screencapture", "-x", str(OUT / f"{name}.png"))


def alone(name, make):
    """How it saves: twice, because the first time may be another way than the second."""
    song = fresh(f"{name}-alone")
    editor, trace = make(), OUT / f"{name}.strace"
    told = watcher(song.parent)
    ours = lambda call: str(song.parent) in call or "x.song" in call or '"4913"' in call
    row = {"editor": name, "system": SYSTEM, "case": "alone"}
    try:
        row["version"] = editor.version()
        editor.open(song, trace if SYSTEM == "Linux" and isinstance(editor, Terminal) else None)
        row["open_while_looking"] = holders(song)
        for n in (1, 2):
            before, since = number(song), time.time()
            at = trace.stat().st_size if trace.exists() else 0
            row[f"asked_{n}"] = editor.edit(f" loud{n}", "yes") + editor.save("yes")
            until(lambda: f"loud{n}" in read(song), 10)
            time.sleep(2)
            row[f"saved_{n}"] = f"loud{n}" in read(song)
            row[f"same_file_{n}"] = number(song) == before
            row[f"open_after_{n}"] = holders(song)
            row[f"steps_{n}"] = steps(told, since, song.parent)
            if trace.exists():
                calls = [re.sub(r"^\d+ +\d+\.\d+ ", "", c) for c in trace.read_text(errors="replace")[at:].splitlines()]
                row[f"calls_{n}"] = [c for c in calls if ours(c) and ".swp" not in c][:40]
        row["version"] = editor.version()
        row["left_behind"] = sorted(f.name for f in song.parent.iterdir())
    except Exception as e:
        row["failed"] = f"{type(e).__name__}: {e}"[:600]
        picture(f"{name}-alone")
    finally:
        try:
            row["screen"] = editor.screen()[-600:]
            editor.quit()
        except Exception:
            pass
        run("sudo", "-n", "kill", str(told.child.pid)) if SYSTEM == "Mac" else told.child.kill()
    if trace.exists():
        trace.write_text("\n".join(c for c in trace.read_text(errors="replace").splitlines() if ours(c)))
    return row


def together(version, name, make, typed, who, note, answer):
    LARKS = NOTES[note]
    case = f"typed {typed} lark's change ({note}), {HERE_OR_NOT[who]}"
    song = fresh(f"{name}-{version}-{typed}-{who}-{note[:4].strip()}-{answer}")
    editor, lark, wren = make(), None, None
    row = {"editor": name, "system": SYSTEM, "patina": version, "case": case, "answer": answer, "asked": []}
    try:
        editor.open(song)
        if typed == "before":
            row["asked"] += editor.edit(" loud1", answer)
        lark = Patina(version, song, "lark")
        old = number(song)
        lark.file.write_text(read(lark.file).replace(*LARKS), encoding="utf-8", newline="\n")
        if not until(lambda: LARKS[1] in read(song), 15):
            raise RuntimeError(f"lark's change never came into x.song: {lark.said()}")
        row["patina_put_a_new_file"] = number(song) != old
        row["mine_in_song_before_i_saved"] = "loud1" in read(song)
        came = time.time()
        if who != "soon":
            time.sleep(PAUSE)
            row["editor_shows_larks_change"] = LARKS[1] in editor.screen()
        if who in ("left", "back"):
            row["lark"] = lark.leave()
        if who == "back":
            wren = Patina(version, song, "wren")
            time.sleep(3)
            row["wren_found_larks"] = LARKS[1] in read(wren.file)
            row["said_when_it_came"] = wren.said()
        since = time.time()
        if typed == "after":
            row["asked"] += editor.edit(" loud1", answer)
        row["saving_began_after"] = round(time.time() - came, 2)
        row["asked"] += editor.save(answer)
        picture(song.parent.name)
        time.sleep(10)
        if who == "left":
            wren = Patina(version, song, "wren")
            time.sleep(3)
        here = wren or lark
        text, theirs = read(song), read(here.file)
        row["mine_in_song"], row["larks_in_song"] = "loud1" in text, LARKS[1] in text
        row["mine_at_theirs"], row["larks_at_theirs"] = "loud1" in theirs, LARKS[1] in theirs
        row["said"] = here.said(since)
        row["song"], row["screen"] = text, editor.screen()[-600:]
        row["files"] = sorted(f.name for f in song.parent.iterdir())
        row["larks_beside_the_song"] = [f.name for f in song.parent.iterdir() if f.name != "x.song" and f.is_file() and LARKS[1].encode() in f.read_bytes()]
    except Exception as e:
        row["failed"] = f"{type(e).__name__}: {e}"[:600]
        picture(song.parent.name)
    finally:
        for guest in (lark, wren):
            if guest and guest.child.poll() is None:
                guest.leave()
        try:
            editor.quit()
        except Exception:
            pass
    return row


MAKE = {"vim": Vim, "nano": Nano, "emacs": Emacs, "code": Code, "textedit": TextEdit, "notepad": Notepad}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    rows = []

    def keep(row):
        rows.append(row)
        print("ROW " + json.dumps(row), flush=True)
        (OUT / f"{SYSTEM}-{'-'.join(EDITORS)}.json").write_text(json.dumps(rows, indent=1))

    for name in EDITORS:
        make = MAKE[name]
        first = alone(name, make)
        keep(first)
        if not first.get("saved_1"):
            print(f"{name} can't be driven here: not tried", flush=True)
            continue
        for version, (typed, note, who) in ((v, c) for v in VERSIONS for c in CASES):
            row = together(version, name, make, typed, who, note, "yes")
            keep(row)
            if row["asked"]:
                keep(together(version, name, make, typed, who, note, "no"))
            if make.reload and any("really edit" in q for q, _ in row["asked"]):
                keep(together(version, name, make, typed, who, note, "reload"))
    say = lambda x: "failed" if x is None else "yes" if x else "NO"
    table = ["| editor | patina | case | asked | answer | my line in the song | lark's still there | said |", "|---|---|---|---|---|---|---|---|"]
    for r in rows:
        if r["case"] == "alone":
            continue
        asked = "; ".join(q for q, _ in r["asked"]).replace("|", "/")[:160] or "nothing"
        said = "; ".join(r.get("said", [])).replace("|", "/")[:600] or "nothing"
        table.append(f"| {r['editor']} ({SYSTEM}) | {r['patina']} | {r['case']} | {asked} | {r['answer'] if r['asked'] else ''} | {say(r.get('mine_in_song'))} | {say(r.get('larks_in_song'))} | {r.get('failed') or said} |")
    text = "\n".join(table)
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text + "\n")


main()

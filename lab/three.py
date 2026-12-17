"""three.py APP LAB OUT SONG_A SONG_B KEPT: lab only, on GitHub's Mac. Three scenes with a real pointer: the very first start by a double-click
on a song, with the app as it was and as it is now; a drop on its picture in the Dock, with another app as a control; and a second song right
after a note was pulled. (What it defines is the same as in cases.py.)"""
import os, shutil, signal, struct, subprocess, sys, time
from pathlib import Path

app, lab, out, song_a, song_b = (Path(a).resolve() for a in sys.argv[1:6])
out.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(lab))
from clear_away import answer, clear, question, whose

DESK, SPACE, ENDS = Path.home() / "Desktop", 49, time.time() + 32 * 60
NAMES = {"A": "the-long-way-home.song", "B": "grid-runner.song"}
PATCHES = Path.home() / "Music/Patina/patches"
models, results = {}, []


def run(*words, limit=20):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


def say(*words):
    print(*words, flush=True)


def tell(whom, what):
    return run("osascript", "-e", f'tell application "{whom}" to {what}', limit=12)[1]


def numbers(said):
    try:
        return [int(float(n)) for n in said.split(",")]
    except ValueError:
        return []


for name in ("hand", "gone"):
    code, why = run("swiftc", "-O", lab / f"{name}.swift", "-o", out / name, limit=300)
    if code != 0:
        sys.exit(f"NOT TRIED: {name}.swift: {why}")


def hand(*words):
    return run(out / "hand", *words)[1]


def pids():
    return [int(p) for p in run("pgrep", "-x", "Patina")[1].split()]


def window():
    """(program, window) of Patina, or None."""
    for pid in pids():
        for number in run(out / "gone", "there", pid)[1].split():
            return pid, number
    return None


def process(pid):
    return f"(first process whose unix id is {pid})"


bounds = numbers(tell("Finder", "get bounds of window of desktop"))
WIDE, HIGH = bounds[2:] if len(bounds) == 4 else (int(hand("screen")), 768)
SIZE = (max(1000, min(1200, WIDE - 170)), max(624, min(700, HIGH - 150)))
CORNER = (min(0, WIDE - 170 - SIZE[0]), 30)


def put(pid):
    """The window goes where the songs on the desktop stay free, always at the same size, so that pictures can be compared."""
    who = f"window 1 of {process(pid)}"
    tell("System Events", f"set position of {who} to {{{CORNER[0]}, {CORNER[1]}}}")
    tell("System Events", f"set size of {who} to {{{SIZE[0]}, {SIZE[1]}}}")
    return numbers(tell("System Events", f"get {{position, size}} of {who}"))


def shot(name):
    run("screencapture", "-x", out / f"{name}.png")


def small(name):
    """The window's picture, 100 by 60, as numbers. (Only its own: what lies over it isn't in it.)"""
    there = window()
    if not there:
        return None
    picture, bmp = out / f"{name}.png", out / "small.bmp"
    run("screencapture", "-x", "-o", "-l", there[1], picture)
    if run("sips", "-s", "format", "bmp", "-z", 60, 100, picture, "--out", bmp)[0] != 0:
        return None
    data = bmp.read_bytes()
    at, wide, high, bits = (struct.unpack_from(k, data, o)[0] for k, o in (("<I", 10), ("<i", 18), ("<i", 22), ("<H", 28)))
    deep, line = bits // 8, (wide * bits + 31) // 32 * 4
    rows = (data[at + r * line : at + r * line + wide * deep] for r in range(abs(high)))
    return b"".join(bytes(b for i, b in enumerate(row) if i % deep < 3) for row in rows)


def far(a, b):
    return sum(abs(x - y) for x, y in zip(a, b)) / len(a) if a and b and len(a) == len(b) else 255.0


def which(name):
    """What stands in the window: "A", "B", "panel", or "?" if that isn't clear."""
    now = small(name)
    if now is None:
        return "no window", {}
    away = sorted((round(far(now, model), 1), what) for what, model in models.items())
    return (away[0][1] if away[0][0] < 0.5 * away[1][0] else "?"), dict((what, d) for d, what in away)


def end():
    for pid in pids():
        os.kill(pid, signal.SIGKILL)
    for _ in range(50):
        if not pids():
            break
        time.sleep(0.1)
    time.sleep(1)
    left = clear(out / "hand")
    if left:
        say("   a question was cleared away:", left)


def comes(secs=15):
    """Waits for a window and puts it in its place. If macOS asks for the microphone, it's told no."""
    then = time.time()
    while time.time() - then < secs:
        there = window()
        if there:
            time.sleep(1)
            if question():
                say("   macOS asks for", whose(), "->", answer(True, out / "hand"))
            put(there[0])
            time.sleep(1)
            return there[0]
        time.sleep(0.1)
    return None


def opens(*words):
    """Opened by name, the way that is known to work."""
    run("open", app, *(("--args", *words) if words else ()))
    return comes()


def lies(name):
    return numbers(tell("Finder", f'get desktop position of item "{name}" of desktop'))


def onto_the_desk(source, name, row):
    shutil.copy(source, DESK / name)
    for _ in range(20):
        time.sleep(0.5)
        if len(lies(name)) == 2:
            break
    tell("Finder", f'set desktop position of item "{name}" of desktop to {{{WIDE - 80}, {110 + 110 * row}}}')
    time.sleep(1)
    return lies(name)


def double(name):
    at = lies(name)
    if len(at) != 2:
        return f"{name} isn't on the desktop: {at}"
    hand("move", *at)
    time.sleep(0.3)
    hand("double", *at)


def drag(name, to):
    at = lies(name)
    if len(at) != 2 or not to:
        return f"no way from {at} to {to}"
    half = (at[0] + to[0]) // 2, (at[1] + to[1]) // 2
    hand("move", *at)
    time.sleep(0.4)
    hand("down", *at)
    time.sleep(0.5)
    hand("drag", *at, *half)
    hand("drag", *half, *to)
    time.sleep(1)
    hand("drag", *to, to[0] + 3, to[1])
    time.sleep(0.7)
    hand("up", to[0] + 3, to[1])


def in_the_dock():
    at = numbers(tell("System Events", 'get {position, size} of UI element "Patina" of list 1 of process "Dock"'))
    return [at[0] + at[2] // 2, at[1] + at[3] // 2] if len(at) == 4 else None


def stands(target, name, secs=12):
    """After how many seconds the window shows this, or None. (One that has just come is put in its place first.)"""
    then, placed, seen, away = time.time(), None, "nothing", {}
    while time.time() - then < secs:
        there = window()
        if there and there[0] != placed:
            time.sleep(0.5)
            took = time.time() - then
            put(there[0])
            placed = there[0]
            time.sleep(0.5)
        if there:
            seen, away = which(name)
            if seen == target:
                return time.time() - then, away
        time.sleep(0.3)
    shot(name + "-NOT")
    return None, (seen, away)


def case(word, times, ready, act, target, check=lambda n: None):
    """`ready`, `act` and `check` say what is wrong, or None. What isn't ready isn't counted."""
    say(f"\n== {word}")
    good = tried = front = 0
    for n in range(times):
        name = f"{len(results):02}-{n}"
        if time.time() > ENDS:
            say("   NOT TRIED any further: the time is up")
            break
        try:
            wrong = ready(n) or act(n)
        except Exception as e:
            wrong = f"{type(e).__name__}: {e}"
        if wrong:
            say(f"   {n}: NOT TRIED: {wrong}")
            shot(name + "-not-tried")
            continue
        tried += 1
        took, away = stands(target(n), name)
        wrong = check(n) if took is not None else None
        many = len(pids())
        ahead = "Patina" in tell("System Events", "get name of first process whose frontmost is true")
        front += ahead
        good += took is not None and wrong is None and many == 1
        say(f"   {n}: {target(n)} {'stands there after %.1f s' % took if took is not None else 'DOES NOT STAND THERE'}; {away}; "
            f"{many} Patina, in front: {ahead}{'; WRONG: ' + wrong if wrong else ''}")
    results.append(f"RESULT {word}: {good} of {tried}" + (f" ({times - tried} not tried)" if tried < times else "") + f", in front {front} of {tried}")
    say(results[-1])


say("the screen:", WIDE, HIGH, "| the window:", SIZE, "at", CORNER, "| macOS", run("sw_vers", "-productVersion")[1], run("uname", "-m")[1])
register = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
run(register, "-f", app)
run("tccutil", "reset", "Microphone", "com.sauers.patina")
# (its picture stands in the Dock, open or not)
tile = ("<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key>"
        f"<string>file://{app}/</string><key>_CFURLStringType</key><integer>15</integer></dict></dict>"
        "<key>tile-type</key><string>file-tile</string></dict>")
run("defaults", "write", "com.apple.dock", "persistent-apps", "-array-add", tile)
run("killall", "Dock")
time.sleep(5)
say("in the Dock it lies at", in_the_dock())
say("on the desktop:", onto_the_desk(song_a, NAMES["A"], 0), onto_the_desk(song_b, NAMES["B"], 1))
shot("start")


# From here on: the three scenes that were still open. KEPT has the app three times, without the ending .app: "old" and "new"
# with the sentence about the microphone, "plain" is the new one without it, as the next download will be.
KEPT = Path(sys.argv[6]).resolve()


def install(word):
    """This one of the two is Patina now, at the same place."""
    end()
    if app.exists():
        app.rename(KEPT / f"was-{int(time.time() * 1000)}")
    code, why = run("ditto", KEPT / word, app, limit=60)
    run(register, "-f", app)
    time.sleep(1)
    return None if code == 0 else why


def later(name):
    """The window goes to its place, and its picture is kept until there are models."""
    there = window()
    if not there:
        return None
    put(there[0])
    time.sleep(1.5)
    return small(name)


def first_start(word, n, song, no):
    """The very first start: nobody has said yet whether Patina may listen."""
    name = f"first-{word}-{'song' if song else 'alone'}-{n}-{'no' if no else 'yes'}"
    wrong = install(word)
    if wrong:
        return say(f"   {name}: NOT TRIED: {wrong}")
    run("tccutil", "reset", "Microphone", "com.sauers.patina")
    time.sleep(1)
    if song:
        wrong = double(NAMES["A"])
        if wrong:
            return say(f"   {name}: NOT TRIED: {wrong}")
    else:
        run("open", app)
    then, came, asked = time.time(), None, None
    while time.time() - then < 20:
        passed = time.time() - then
        if came is None and window():
            came = passed
        if asked is None and question():
            asked = passed
        # (six seconds with the question: long enough for a window that comes at all)
        if asked is not None and passed > asked + 6:
            break
        # (and nobody asks: eight seconds with the window are enough to be sure)
        if asked is None and came is not None and passed > came + 8:
            break
        time.sleep(0.2)
    shot(name)
    for pid in pids():
        say(f"   {name}: it runs from", run("ps", "-o", "comm=", "-p", pid)[1].replace(str(Path.home()), "~"))
        run("sample", pid, 1, "-mayDie", "-file", out / f"{name}-sample.txt", limit=40)
    asks = later(name + "-asks")
    said = answer(no, out / "hand") if question() else None
    answered, after = time.time(), None
    while time.time() - answered < 10:
        if window():
            after = time.time() - answered
            break
        time.sleep(0.2)
    time.sleep(1)
    answered_picture, plays = later(name + "-answered"), None
    shot(name + "-answered-screen")
    if song and answered_picture:
        # (the line where it plays must be somewhere else a second later, which one picture alone can't say)
        tell("System Events", f"set frontmost of {process(pids()[0])} to true")
        time.sleep(0.5)
        hand("key", SPACE)
        time.sleep(1.5)
        one = small(name + "-plays-1")
        time.sleep(2)
        plays = round(far(one, small(name + "-plays-2")), 2)
    # Somebody holds Tab over a track, to sing: what does the window say, and does macOS ask?
    tab = None
    if song and word == "plain" and window():
        x, y, wide, high = put(pids()[0])
        hand("key", SPACE)
        hand("move", x + wide // 2, y + high * 2 // 3)
        time.sleep(0.5)
        holds = subprocess.Popen([str(out / "hand"), "hold", "48", "2500"])
        time.sleep(1.2)
        shot(name + "-tab")
        holds.wait(timeout=20)
        time.sleep(1)
        shot(name + "-tab-let-go")
        tab = question()
    firsts.append((name, came, asked, asks, said, after, answered_picture, plays, tab))
    end()


firsts = []
say("\n== the very first start, macOS asks for the microphone")
for n in range(2):
    first_start("old", n, True, n == 0)
for n in range(4):
    first_start("new", n, True, n % 2 == 0)
first_start("old", 0, False, True)
first_start("new", 0, False, False)
for n in range(4):
    first_start("plain", n, n != 3, True)

wrong = install("plain")
if wrong:
    sys.exit(f"NOT TRIED: the plain one: {wrong}")
run("killall", "Dock")
time.sleep(5)

say("\n== the models")
for what, words in (("panel", ()), ("A", (DESK / NAMES["A"],)), ("B", (DESK / NAMES["B"],))):
    pid = opens(*words)
    time.sleep(3)
    models[what] = small(f"model-{what}")
    say(f"   {what}: {'there' if models[what] else 'NO PICTURE'}, the window {put(pid) if pid else None}")
    end()
if not all(models.values()):
    sys.exit("NOT TRIED: without models nothing can be told")
say("   how far apart:", {a + b: round(far(models[a], models[b]), 1) for a, b in (("panel", "A"), ("panel", "B"), ("A", "B"))})


def nearest(picture):
    if picture is None:
        return "no window"
    away = sorted((round(far(picture, model), 1), what) for what, model in models.items())
    return f"{away[0][1] if away[0][0] < 0.5 * away[1][0] else '?'} {away}"


say("\n== the very first start: what came of it")
for name, came, asked, asks, said, after, answered, plays, tab in firsts:
    say(f"   {name}: a window after {came and round(came, 1)} s, the question after {asked and round(asked, 1)} s; while it stands there: {nearest(asks)}")
    say(f"      {said}; then a window after {after and round(after, 1)} s: {nearest(answered)}; after Space two pictures differ by {plays}")
for word in ("old", "new"):
    mine = [f for f in firsts if f[0].startswith(f"first-{word}-song") and f[2] is not None]
    good = [f for f in mine if f[1] is not None and nearest(f[3]).startswith("A ")]
    results.append(f"RESULT first start by double-click, {word}: the song stands there beside the question {len(good)} of {len(mine)} ({2 if word == 'old' else 4} planned)")
    say(results[-1])
plain = [f for f in firsts if "-plain-" in f[0]]
songs = [f for f in plain if "-song-" in f[0]]
good = [f for f in songs if f[1] is not None and nearest(f[3]).startswith("A ")]
results.append(f"RESULT first start by double-click, without the sentence: the song stands there {len(good)} of {len(songs)} (3 planned)")
say(results[-1])
at_tab = [f[0] for f in plain if f[8] is not None]
results.append(f"RESULT macOS asked when somebody held Tab: {len(at_tab)} of {len(songs)} (0 is right, this app can't listen)")
say(results[-1])
asked_early = [f[0] for f in plain if f[2] is not None] + at_tab
results.append(f"RESULT macOS asked for the microphone before anybody sang: {sum(f[2] is not None for f in plain)} of {len(plain)} first starts without the sentence (0 is right)")
say(results[-1])


turn = lambda n: "AB"[n % 2]
other = lambda n: "BA"[n % 2]


def closed(n):
    end()


def with_song(n, plays=False):
    """Patina is open with the song that isn't wanted."""
    if not window() or which("before")[0] != other(n):
        end()
        if not opens(DESK / NAMES[other(n)]):
            return "no window with the first song"
        time.sleep(2)
        if which("before")[0] != other(n):
            return f"the first song doesn't stand there: {which('before')}"
    if plays:
        tell("System Events", f"set frontmost of {process(pids()[0])} to true")
        time.sleep(0.5)
        hand("key", SPACE)
        time.sleep(2)


def empty(n):
    end()
    return None if opens() else "no window"


def quick(name, to, picture):
    """Onto the Dock and let go there after a third of a second, as a hand does. (After a longer rest macOS shows all windows of that app, and the
    first trial ended there.) What the screen shows just before is kept."""
    at = lies(name)
    if len(at) != 2 or not to:
        return f"no way from {at} to {to}"
    half = (at[0] + to[0]) // 2, (at[1] + to[1]) // 2 - 60
    hand("move", *at)
    time.sleep(0.4)
    hand("down", *at)
    time.sleep(0.5)
    hand("drag", *at, *half)
    looks = subprocess.Popen(["screencapture", "-x", "-C", str(out / f"{picture}-on-its-way.png")])
    time.sleep(0.6)
    hand("drag", *half, *to)
    hand("drag", *to, to[0] + 2, to[1])
    time.sleep(0.15)
    hand("up", to[0] + 2, to[1])
    looks.wait(timeout=20)
    time.sleep(0.4)
    shot(f"{picture}-let-go")
    say(f"   {picture}: from {at} to {to}")


def in_the_dock_as(name):
    at = numbers(tell("System Events", f'get {{position, size}} of UI element "{name}" of list 1 of process "Dock"'))
    return [at[0] + at[2] // 2, at[1] + at[3] // 2] if len(at) == 4 else None


# The control: another app that surely takes a file which is dropped on its picture
end()
note = Path.home() / "a-note.txt"
note.write_text("a note\n")
tile = tile.replace(f"file://{app}/", "file:///System/Applications/TextEdit.app/")
run("defaults", "write", "com.apple.dock", "persistent-apps", "-array-add", tile)
run("killall", "Dock")
time.sleep(5)
say("\n== the control: a text dropped on TextEdit's picture in the Dock; the note lies at", onto_the_desk(note, "a-little-note.txt", 2))
took = tried = 0
for n in range(2):
    wrong = quick("a-little-note.txt", in_the_dock_as("TextEdit"), f"control-{n}")
    if wrong:
        say("   NOT TRIED:", wrong)
        continue
    tried += 1
    time.sleep(4)
    names = tell("System Events", 'get name of every window of process "TextEdit"')
    took += "a-little-note" in names
    say(f"   {n}: TextEdit's windows: {names}")
    run("killall", "TextEdit")
    time.sleep(2)
results.append(f"RESULT the control, TextEdit in the Dock: {took} of {tried}")
say(results[-1])

case("a drop on the picture in the Dock, Patina is closed", 4, closed, lambda n: quick(NAMES[turn(n)], in_the_dock(), f"dock-closed-{n}"), turn)
case("a drop on the picture in the Dock, another song is open", 4, with_song, lambda n: quick(NAMES[turn(n)], in_the_dock(), f"dock-open-{n}"), turn)

ONE, pulled = "bpm 120\ntrack a additive release=0.05\n(A3:4)x16\n", {}


def pull(n):
    """A note of the first song is pulled, and at once the second one is double-clicked."""
    end()
    mine = Path.home() / f"pulled-{n}.song"
    mine.write_text(ONE)
    pid = opens(mine)
    if not pid:
        return "no window"
    x, y, wide, high = put(pid)
    tell("System Events", f"set frontmost of {process(pid)} to true")
    # (the beat 9 of 64, in the third note; close up, so that there is only one at that place)
    px, py = x + 92 + 9 * (wide - 132) // 64, y + (92 + high - 36) // 2
    hand("wheel", px, py, 10)
    time.sleep(1.5)
    shot(f"pull-{n}-close")
    code, at = run(sys.executable, "-I", lab / "aim.py", out / f"pull-{n}-close.png", px, py, WIDE)
    if code != 0:
        return f"no note to pull: {at}"
    hand("down", px, at)
    hand("drag", px, at, px, int(at) - 60)
    hand("up", px, int(at) - 60)
    wrong = double(NAMES["B"])
    pulled[n] = mine
    return wrong


def is_kept(n):
    line = pulled[n].read_text().splitlines()[2]
    say("   the pulled song says:", line)
    return None if line != ONE.splitlines()[2] else "the pulled note isn't in its file"

def click(n):
    """The same, but nothing is pulled: the pointer only clicks into the empty part of the window."""
    end()
    mine = Path.home() / f"clicked-{n}.song"
    mine.write_text(ONE)
    pid = opens(mine)
    if not pid:
        return "no window"
    x, y, wide, high = put(pid)
    tell("System Events", f"set frontmost of {process(pid)} to true")
    time.sleep(1.5)
    px, py = x + wide // 2, y + high - 90
    hand("down", px, py)
    hand("up", px, py)
    wrong = double(NAMES["B"])
    pulled[n] = mine
    return wrong


def is_untouched(n):
    line = pulled[n].read_text().splitlines()[2]
    say("   the clicked song says:", line)
    return None if line == ONE.splitlines()[2] else "a click has changed the song"


def again(n):
    """It missed: what does the pulled song say, and does a second double-click open the other one?"""
    try:
        say("   in front:", tell("System Events", "get name of first process whose frontmost is true"))
        is_kept(n)
        double(NAMES["B"])
        took, away = stands("B", f"again-{n}", 8)
        say(f"   a second double-click: {'B stands there after %.1f s' % took if took is not None else 'NOT EITHER'}; {away}")
    except Exception as e:
        say(f"   {type(e).__name__}: {e}")


K = 0


def missed(n):
    return (out / f"{K:02}-{n}-NOT.png").exists()


def watched(act):
    def both(n):
        if n and missed(n - 1):
            again(n - 1)
        return act(n)
    return both


for word, act, check in (("right after a note was pulled", pull, is_kept), ("right after a mere click into the window", click, is_untouched)):
    K = len(results)
    case(f"double-click on a second song {word}", 10, lambda n: None, watched(act), lambda n: "B", check)
    if missed(9):
        again(9)
end()
say("\n" + "\n".join(results))
sys.exit(1 if asked_early else 0)

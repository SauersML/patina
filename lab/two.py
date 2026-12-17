"""two.py LAB OUT HAND: lab only, on GitHub's Mac. A big app without a sentence about the microphone plays; inside it lies a small one that has it.
Does macOS ask only when the big one opens the small one, and under the name Patina? Does the sound arrive, how late? Does the big one play on after
a no, and when the small one is killed? Is nobody asked a second time? Does the small one go when the big one goes?
Five rounds: the big one starts the small one so that it answers for itself, yes and no; it's opened through macOS, yes, with what macOS wrote
about it; and both ways once more with an app that came as a download does: the zip marked by a browser, unpacked by Finder's own unpacker,
refused by macOS, and then allowed in System Settings as a person does it."""
import plistlib, subprocess, sys, time, uuid
from pathlib import Path

lab, out, hand = (Path(a).resolve() for a in sys.argv[1:4])
sys.path.insert(0, str(lab))
from clear_away import answer, clear, question, run, whose


def make(app, name, ident, more):
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/MacOS/two").write_bytes((out / "two").read_bytes())
    (app / "Contents/MacOS/two").chmod(0o755)
    says = {"CFBundleExecutable": "two", "CFBundleIdentifier": ident, "CFBundleName": name, "CFBundleDisplayName": name, "CFBundlePackageType": "APPL"}
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(says | more))


def shot(name):
    subprocess.run(["screencapture", "-x", str(out / f"{name}.png")])


def played(log):
    """How many blocks the big one has played, as it last said."""
    return ([0] + [int(line.split(": ")[1].split()[0]) for line in log.read_text().splitlines() if line.endswith(" blocks played")])[-1]


def press(word, programs, secs):
    """Presses the button with this word in a window of one of these programs."""
    script = f"""on seek(p)
  tell application "System Events" to tell process p
    repeat with w in windows
      repeat with x in (entire contents of w)
        try
          if class of x is button and (name of x is "{word}" or description of x is "{word}") then
            click x
            return "pressed"
          end if
        end try
      end repeat
    end repeat
  end tell
  return "not there"
end seek
seek("PROGRAM")"""
    then = time.time()
    while time.time() - then < secs:
        for program in programs:
            if run("osascript", "-e", script.replace("PROGRAM", program), limit=45)[1] == "pressed":
                return f"{word}: pressed in {program}"
        time.sleep(1)
    return f"{word}: NOBODY HAS THIS BUTTON"


def marks(app, when):
    for what in (app, app / "Contents/Helpers/Listener.app", app / "Contents/Helpers/Listener.app/Contents/MacOS/two"):
        print(f"   {when}, the mark on {what.name}: {run('xattr', '-p', 'com.apple.quarantine', what)[1][:60]}")


def fetched(app, n):
    """The app as somebody has it who has downloaded it and allowed it. Says where it lies."""
    place = app.parent / f"download-{n}"
    place.mkdir()
    zipped = place / f"Player{n}.zip"
    run("ditto", "-c", "-k", "--norsrc", "--noextattr", "--keepParent", app, zipped)
    app.rename(app.parent / f"kept-{n}")
    run("xattr", "-w", "com.apple.quarantine", f"0083;{int(time.time()):x};Safari;{str(uuid.uuid4()).upper()}", zipped)
    print("   unpack:", run("open", "-b", "com.apple.archiveutility", zipped))
    app = place / f"Player{n}.app"
    for _ in range(40):
        if (app / "Contents/Helpers/Listener.app/Contents/MacOS/two").exists():
            break
        time.sleep(0.5)
    time.sleep(3)
    marks(app, "unpacked")
    print("   open:", run("open", app, limit=20))
    time.sleep(4)
    shot(f"two-{n}-1-refused")
    print("  ", press("Done", ["CoreServicesUIAgent"], 8))
    run("open", "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security")
    time.sleep(7)
    print("  ", press("Open Anyway", ["System Settings"], 60))
    time.sleep(3)
    shot(f"two-{n}-2-settings")
    print("  ", press("Open Anyway", ["CoreServicesUIAgent", "UserNotificationCenter", "System Settings"], 15))
    time.sleep(3)
    shot(f"two-{n}-3-password")
    for key in (0, 11, 8, 0, 11, 8, 36):
        run(hand, "key", key)
    then = time.time()
    while time.time() - then < 12 and not run("pgrep", "-f", f"Player{n}.app/Contents/MacOS")[1]:
        time.sleep(0.5)
    if run("pgrep", "-f", f"Player{n}.app/Contents/MacOS")[1]:
        print("   ALLOWED AS A PERSON DOES IT, and it runs")
    else:
        shot(f"two-{n}-4-not-allowed")
        was = run("xattr", "-p", "com.apple.quarantine", app)[1].split(";", 1)
        print("   NOT ALLOWED AS A PERSON DOES IT; the mark on the big one is set by hand instead:", run("xattr", "-w", "com.apple.quarantine", f"01c3;{was[-1]}", app),
              run("open", app, limit=20))
    marks(app, "allowed")
    run("killall", "System Settings")
    return app


# (a password for this throwaway machine of GitHub's, so that System Settings can be told one)
print("password:", run("sudo", "-n", "dscl", ".", "-passwd", Path.home(), "abcabc"))
code, why = run("swiftc", "-O", lab / "two.swift", "-o", out / "two", limit=300)
if code != 0:
    sys.exit(f"NOT TRIED: two.swift: {why}")
print("before:", clear(hand), "| Gatekeeper:", run("spctl", "--status")[1])
for n, (no, how, downloaded) in enumerate(((False, "alone", False), (True, "alone", False), (False, "open", False), (False, "open", True), (False, "alone", True))):
    app, log = Path.home() / f"two/Player{n}.app", out / f"two-{n}.txt"
    log.write_text("")
    same = {"LabLog": str(log), "LabSock": str(Path.home() / f"two/line-{n}"), "LabHow": how}
    make(app, f"Player{n}", f"lab.two.player{n}", same | {"LabRole": "big"})
    inner = app / "Contents/Helpers/Listener.app"
    make(inner, "Patina", f"lab.two.player{n}.listener", same | {"LabRole": "small", "NSMicrophoneUsageDescription": "Only a trial.", "LSUIElement": True})
    for it in (inner, app):
        run("codesign", "--force", "-s", "-", it)
    if downloaded:
        app = fetched(app, n)
        opened = early = "not looked at"
    else:
        opened = run("open", app)
        time.sleep(5)
        early = whose()
    shot(f"two-{n}-plays")
    late, then = None, time.time()
    while late is None and time.time() - then < 12:
        time.sleep(0.3)
        late = whose()
    shot(f"two-{n}-asks")
    print("   the question:", (question() or "none").replace("\n", " ")[:200])
    print("   runs from:", run("pgrep", "-fl", f"Player{n}.app")[1].replace(str(Path.home()), "~").replace("\n", " | "))
    before = played(log)
    said = answer(no, hand) if question() else None
    time.sleep(6)
    after = played(log)
    small, big = f"Player{n}.app/Contents/Helpers", f"Player{n}.app/Contents/MacOS"
    alive = bool(run("pgrep", "-f", small)[1])
    run("pkill", "-9", "-f", small)
    time.sleep(9)
    again, later = whose(), played(log)
    shot(f"two-{n}-after")
    alone = None
    if run("pgrep", "-f", small)[1]:
        run("pkill", "-9", "-f", big)
        time.sleep(2)
        alone = bool(run("pgrep", "-f", small)[1])
    print(f"RESULT round {n} ({how}{', downloaded' if downloaded else ''}, the answer is {'no' if no else 'yes'}): asked while only the big one plays: {early}; "
          f"asked once the small one is opened: {late}; {said}; the small one runs after that: {alive}; blocks before the answer {before}, after it {after}, "
          f"after the small one was killed {later}; asked a second time: {again}; the small one stays when the big one is gone: {alone}")
    print("   open said", opened)
    print("\n".join("   " + line for line in log.read_text().splitlines() if not line.endswith(" blocks played")))
    code, wrote = run("log", "show", "--last", "2m", "--style", "compact", "--predicate", 'process == "tccd" OR process == "two" OR process == "syspolicyd"', limit=110)
    lines = [line for line in wrote.splitlines() if f"player{n}" in line.lower() or "usage" in line.lower() or "listener" in line.lower() or " two[" in line][:4000]
    (out / f"two-{n}-system.txt").write_text("\n".join(lines))
    told = [line for line in lines if any(word in line.lower() for word in ("usage", "attribution", "responsible", "refus", "denied", "prompt", "violat"))]
    print("\n".join("   macOS wrote: " + line[:360] for line in (told or lines)[:14]))
    for what in (big, small):
        run("pkill", "-9", "-f", what)
    time.sleep(1)
    left = clear(hand)
    if left:
        print("   cleared away:", left)
    if downloaded:
        print("  ", press("Done", ["CoreServicesUIAgent"], 4))
    sys.stdout.flush()
time.sleep(5)
for report in sorted((Path.home() / "Library/Logs/DiagnosticReports").glob("two*")):
    text = report.read_text(errors="replace")
    (out / f"crash-{report.name}.txt").write_text(text)
    print("CRASH", report.name, "|", " ".join(text[a : a + 420].replace("\n", " ") for a in [text.find('"termination"')] if a >= 0))

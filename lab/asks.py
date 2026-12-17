# asks.py: lab only, on GitHub's Mac. Which ways to play on an output that has inputs too make macOS ask for the microphone,
# whose question is it, does the call wait for the answer, and does it play after a no?
import plistlib, subprocess, sys, time
from pathlib import Path
here, binary, hand = (Path(a).resolve() for a in sys.argv[1:4])
sys.path.insert(0, str(here))
from clear_away import answer, clear, question, run, whose
WAYS = [("unit", True), ("unit", False), ("mute-unit-blind", True), ("aggregate-late-blind", True), ("queue-blind", True), ("engine-blind", True),
        ("hal-off-late-blind", True), ("proc-off-blind", True), ("look", True), ("nothing", True)]
if len(sys.argv) > 4: WAYS = [(way, True) for way in sys.argv[4:]]
print("before:", question(), clear(hand))
for n, (way, sentence) in enumerate(WAYS):
    app = here / f"Ask{n}.app"; log = here / f"ask{n}.txt"; log.write_text("")
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/MacOS/ask").write_bytes(binary.read_bytes()); (app / "Contents/MacOS/ask").chmod(0o755)
    says = {"CFBundleExecutable": "ask", "CFBundleIdentifier": f"lab.patina.ask{n}", "CFBundleName": f"Ask{n}", "CFBundlePackageType": "APPL",
            "PatinaWay": way, "PatinaLog": str(log)}
    if sentence: says["NSMicrophoneUsageDescription"] = "Only a trial."
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(says))
    run("codesign", "--force", "-s", "-", app)
    opened = run("open", app)[1]
    time.sleep(3)
    asker = whose()
    before = log.read_text().splitlines()
    if n < 5: run("screencapture", "-x", here / f"ask{n}.png")
    pid = run("pgrep", "-f", f"{app}/Contents/MacOS/ask")[1].split()
    how = answer(not way.endswith('yes'), hand) if asker else None
    if asker: time.sleep(2)
    after = log.read_text().splitlines()[len(before):]
    alive = bool(run("pgrep", "-f", f"{app}/Contents/MacOS/ask")[1].split())
    fair = asker in (None, f"Ask{n}")
    print(f"RESULT {way:20} sentence={sentence} asks={asker == f'Ask{n}'}{'' if fair else ' NOT FAIR: ' + str(asker)} alive={bool(pid)}/{alive} {opened}")
    print("   before the answer: " + " | ".join(before))
    if asker: print(f"   {how}, then: " + " | ".join(after))
    for p in pid: run("kill", "-9", p)
    time.sleep(0.5)
    left = clear(hand)
    if left: print("   cleared away:", left)
    sys.stdout.flush()

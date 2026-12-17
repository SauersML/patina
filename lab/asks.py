import plistlib, subprocess, sys, time
from pathlib import Path
here, binary = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
def run(*w): return subprocess.run([str(x) for x in w], capture_output=True, text=True)
WAYS = [("unit", True), ("unit", False), ("unit-own", True), ("unit-late", True), ("unit-off-late", True), ("hal-late", True), ("hal-off-late", True), ("proc", True), ("proc-off", True)]
for n, (way, sentence) in enumerate(WAYS):
    app = here / f"Ask{n}.app"; log = here / f"ask{n}.txt"; log.write_text("")
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/MacOS/ask").write_bytes(binary.read_bytes()); (app / "Contents/MacOS/ask").chmod(0o755)
    says = {"CFBundleExecutable": "ask", "CFBundleIdentifier": f"lab.patina.ask{n}", "CFBundleName": f"Ask{n}", "CFBundlePackageType": "APPL",
            "PatinaWay": way, "PatinaLog": str(log)}
    if sentence: says["NSMicrophoneUsageDescription"] = "Only a trial."
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(says))
    run("codesign", "--force", "-s", "-", app)
    opened = run("open", app)
    time.sleep(5)
    owners = run(here / "owners").stdout.split("\n")
    pid = run("pgrep", "-f", f"{app}/Contents/MacOS/ask").stdout.split()
    if n < 3: run("screencapture", "-x", here / f"ask{n}.png")
    asked = [o for o in owners if "UserNotification" in o or "universalAccess" in o or "tccd" in o or "CoreServicesUIAgent" in o]
    print(f"RESULT {way:14} sentence={sentence} asked={asked} alive={bool(pid)} {opened.stderr.strip()}")
    print("   " + " | ".join(log.read_text().splitlines()), flush=True)
    for p in pid: run("kill", "-9", p)
    time.sleep(1.5)
print("other windows:", [o for o in owners if o])

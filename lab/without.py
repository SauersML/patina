"""Takes one half of the pedal's fix out at a time: its test has to fail."""
import re, subprocess, sys
P = "src/voice_manager.rs"
good = open(P).read()
ok = True
for old, new in [("        self.hands.play_on(channel);\n        self.tread();\n", "        self.hands.play_on(channel);\n"),
                 ("at.min(self.foot)", "at")]:
    assert good.count(old) == 1, old
    open(P, "w").write(good.replace(old, new))
    run = subprocess.run("cargo test --no-default-features --features plugin,editor --lib -- the_foot_comes_along",
                         shell=True, capture_output=True, text=True)
    out = run.stdout + run.stderr
    print("without", repr(old.strip().splitlines()[-1]) + ":")
    print("\n".join(re.findall(r"^(?:error.*|.*under the pedal.*|.*foot down.*|test result.*)$", out, re.M)[:12]))
    ok &= "test result: FAILED" in out
open(P, "w").write(good)
sys.exit(not ok)

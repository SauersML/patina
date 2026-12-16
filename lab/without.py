"""Takes one fix out at a time: its test has to fail."""
import re
import subprocess
import sys

VOICES, GUITAR, HANDS = "src/voice_manager.rs", "src/guitar/instrument.rs", "src/guitar/hands.rs"
FIXES = [
    (VOICES, "the_foot_comes_along",
     "        self.hands.play_on(channel);\n        self.tread();\n",
     "        self.hands.play_on(channel);\n"),
    (VOICES, "the_foot_comes_along", "at.min(self.foot)", "at"),
    # (the lift of a note whose pluck is still under way waits for it)
    (GUITAR, "a_chord_under_the_keys_is_rolled",
     "            at if at > self.clock => self.queue.push((at, Action::Lift { s })),\n",
     ""),
    # (a new finger takes the lift away that still waits for its string)
    (GUITAR, "a_chord_is_let_go_string_by_string",
     "        // (a note that was still to end doesn't take the new one's finger away)\n        self.stay(s);\n", ""),
    # (the low string is let down for D; without it the key sounds E)
    (HANDS, "a_guitar_reaches_down_to_d", "(self.bend - self.down_on(s), self.vibrato)", "(self.bend, self.vibrato)"),
]
SAID = r"^(?:error.*|.*under the pedal.*|.*foot down.*|.*without a key.*|.*semitones off.*|.*of the new chord.*|test result.*)$"

ok = True
for path, test, old, new in FIXES:
    good = open(path).read()
    assert good.count(old) == 1, old
    open(path, "w").write(good.replace(old, new))
    try:
        run = subprocess.run(
            f"cargo test --no-default-features --features plugin,editor --lib -- {test}",
            shell=True, capture_output=True, text=True)
    finally:
        open(path, "w").write(good)
    out = run.stdout + run.stderr
    print("without", repr(old.strip().splitlines()[-1]) + ":")
    print("\n".join(re.findall(SAID, out, re.M)[:12]))
    ok &= "test result: FAILED" in out
sys.exit(not ok)

"""cases.py GROUP FILE...: put the group's cases into copies of examples/performance.rs"""
import re
import sys
CHORD, HIGH = "[C2 G2 C3 E3 G3 B3 D4 G4]:4", "[C6 E6 G6 C7]:4"
sync = [("idle", "track t|C3:0.1"), ("init-1", "track t|C3:4"), ("init-8", f"track t|{CHORD}"),
        ("arp-8", f"track t|{CHORD}|automate t.circuit|1"), ("digital-8", f"track t|{CHORD}|automate t.circuit|2")]
for p in ("hollowpad", "aurora"):
    sync += [(f"{p}-1", f"track t patch={p}|C3:4"), (f"{p}-8", f"track t patch={p}|{CHORD}")]
for p in ("syncscream", "storylead", "heliograph", "tears"):
    sync += [(f"sync-{p}-1", f"track t patch={p}|C3:4"), (f"sync-{p}-8", f"track t patch={p}|{CHORD}")]
sync += [("sync-high-4", f"track t patch=syncscream|{HIGH}"),
         ("sync-silent-8", f"track t patch=syncscream|{CHORD}|automate t.osc2_level|0"),
         ("fm4-8", f"track m gain=0|C4:4|track t patch=hollowpad fm_from=m fm=0.5|{CHORD}"),
         ("sync-fm4-8", f"track m gain=0|C4:4|track t patch=syncscream fm_from=m fm=0.5|{CHORD}")]
TONE, TAKE = "sample=renders/tone.wav root=C3", "sample=renders/take.wav root=A3"
deck = [("idle", "track t|C3:0.1"), ("init-8", f"track t|{CHORD}"), ("guitar", "track t guitar=steel|C:4=d.du.udu"),
        ("head-1", f"track t {TONE}|D3:4"), ("head-8", f"track t {TONE}|{CHORD}"),
        ("loop-8", f"track t {TONE} loop=1:2 xfade=0.2|{CHORD}"), ("reverse-4", f"track t {TONE} reverse|[C3 E3 G3 B3]:4"),
        ("chops", f"track t {TONE} chop=8 root=C4 mono|(C4:0.25 D4:0.25 F4:0.25 G4:0.25)x4"),
        ("sp1200-4", f"track t {TONE} bits=12 rate=26040|[C3 E3 G3 B3]:4"),
        ("psola-1", f"track t {TAKE} psola|C4:4"), ("formant-1", f"track t {TAKE} formant|C4:4"),
        ("vocal", "track lead vocal=renders/take.wav at=0 scale=A:minor"),
        ("vocal-band", f"track lead vocal=renders/take.wav at=0 scale=A:minor|track t|{CHORD}")]
desk = [("idle", "track t|C3:0.1"), ("init-8", f"track t|{CHORD}"), ("strad", "track t violin=strad|A4:4")]
desk += [(f"violins-{n}", f"track t violin players={n}|A4:4") for n in (1, 2, 8, 10, 12, 16)]
desk += [("solo-chord", "track t violin players=1|[D4 A4]:4"), ("violas-8", "track t viola players=8|D4:4"),
         ("cellos-10", "track t cello players=10|D3:4"), ("basses-6", "track t contrabass players=6|D2:4")]

body = []
CHORD, TOP = "[C2 G2 C3 E3 G3 B3 D4 G4]:4", "[C7 D7 E7 F7 G7 A7 B7 C8]:4"
edge = [("idle", "track t|C3:0.1")]
for wave, w in (("triangle", 3), ("sine", 0), ("saw", 2), ("pulse", 1)):
    edge += [(f"{wave}-{name}", f"track t|{note}|automate t.waveform|{w}") for name, note in (("low-8", CHORD), ("top-8", TOP), ("C8", "C8:4"))]
for name, note in (("low-8", CHORD), ("top-8", TOP)):
    edge += [(f"arp-triangle-{name}", f"track t|{note}|automate t.waveform|3|automate t.circuit|1"), (f"sync-triangle-{name}", f"track t patch=syncscream|{note}|automate t.waveform|3"),
             (f"mix-{name}", f"track t|{note}|automate t.mix_saw|0.4|automate t.mix_pulse|0.4|automate t.mix_tri|0.4"), (f"sync-{name}", f"track t patch=syncscream|{note}")]
for name, note in (("low-8", CHORD), ("top-8", TOP)):
    edge += [(f"pulse-and-sine-{name}", f"track t|{note}|automate t.mix_pulse|0.4|automate t.mix_sine|0.4"), (f"sync-sine-{name}", f"track t patch=syncscream|{note}|automate t.waveform|0")]
    edge += [(f"pulse-pwm-{name}", f"track t|{note}|automate t.waveform|1|automate t.lfo_pwm|0.3"), (f"mix-pwm-{name}", f"track t|{note}|automate t.mix_saw|0.4|automate t.mix_pulse|0.4|automate t.lfo_pwm|0.3"),
             (f"saw-sub-{name}", f"track t|{note}|automate t.waveform|2|automate t.sub|0.5"), (f"four-waves-{name}", f"track t|{note}|automate t.mix_saw|0.3|automate t.mix_pulse|0.3|automate t.mix_tri|0.3|automate t.mix_sine|0.3"),
             (f"digital-triangle-{name}", f"track t|{note}|automate t.waveform|3|automate t.circuit|2")]
edge += [("aurora-low-8", f"track t patch=aurora|{CHORD}")]
table = {"body": body, "edge": edge}[sys.argv[1]]
q = lambda s: '"' + s.replace("|", "\\n") + '"'
text = "const CASES: &[(&str, &str)] = &[\n" + "".join(f"    ({q(n)}, {q(s)}),\n" for n, s in table) + "];\n"
for path in sys.argv[2:]:
    new, hits = re.subn(r"const CASES: &\[\(&str, &str\)\] = &\[\n.*?^\];\n", lambda m: text, open(path).read(), flags=re.S | re.M)
    assert hits == 1, path
    open(path, "w").write(new)
print(sys.argv[1], len(table), "cases")

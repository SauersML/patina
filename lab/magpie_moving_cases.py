"""The cases of examples/performance.rs replaced by one chord of eight notes on one track, whose 24 knobs are moved five ways.
plain: none moves. still: they hang on eight macros, none turned. one: one macro with three of them moves. eight: all eight move.
lanes: no macro, the same 24 knobs over the same ranges on 24 lanes of their own."""
import re

PATH = "examples/performance.rs"
AT = 0.375  # where the macros start: the middle of what is measured (the second from beat 1 to beat 2 of a turn of 4 beats)
LOG = {"cutoff", "hpf"}
MACROS = {
    "ant": {"cutoff": (200, 4000), "resonance": (0.2, 2), "drive": (1, 2.5)},
    "bee": {"detune": (2, 18), "pulse_width": (0.3, 0.7), "sub": (0.2, 0.6)},
    "cat": {"osc1_level": (0.4, 0.9), "osc2_level": (0.3, 0.8), "osc3_level": (0.3, 0.8)},
    "dog": {"osc2_pitch": (0, 12), "osc3_pitch": (-12, 0), "osc_fm": (0.02, 0.2)},
    "elk": {"hpf": (20, 200), "key_track": (0.1, 0.9), "ring": (0.1, 0.5)},
    "fox": {"filter_env": (0.2, 2), "vel_filter": (0.2, 1), "shaper": (2, 14)},
    "gnu": {"saturation": (0.2, 1), "noise_osc": (0.05, 0.3), "gain": (0.5, 1)},
    "hen": {"pan": (-0.5, 0.5), "reverb_send": (0.1, 0.5), "spring_send": (0.1, 0.4)},
}
assert len(MACROS) == 8 and sum(len(k) for k in MACROS.values()) == 24


def middle(knob, ends):
    lo, hi = ends
    return round(lo * (hi / lo) ** AT if knob in LOG else lo + (hi - lo) * AT, 5)


def stands(names):
    return "".join(f"automate t.{k}\n{middle(k, ends)}\n" for n in names for k, ends in MACROS[n].items())


def wired(names):
    return "".join(f"macro t.{n}={AT} " + " ".join(f"{k}={lo}..{hi}" for k, (lo, hi) in MACROS[n].items()) + "\n" for n in names)


def turned(names):
    return "".join(f"automate t.{n}\n0 1:4\n" for n in names)


chord = "track t\n[C2 G2 C3 E3 G3 B3 D4 G4]:4\n"
every, first, others = list(MACROS), ["ant"], list(MACROS)[1:]
lanes = "".join(f"automate t.{k}\n{lo} {hi}:4\n" for n in every for k, (lo, hi) in MACROS[n].items())
cases = {
    "plain": chord + stands(every),
    "still": chord + wired(every),
    "one": chord + stands(others) + wired(first) + turned(first),
    "eight": chord + wired(every) + turned(every),
    "lanes": chord + lanes,
    "growler": "track t patch=growler\n[C2 G2 C3 E3]:4\n" + "automate t.growl\n0 1:4\n",
    "everyone": chord + "macro open=0.4 cutoff=300..4000 detune=2..18 osc2_pitch=0..7 release=0.05..2 reverb_wet=0..0.5\nautomate open\n0 1:4\n",
}
table = "".join('    ("%s", "%s"),\n' % (name, text.rstrip().replace("\n", "\\n")) for name, text in cases.items())
source = open(PATH).read()
new, times = re.subn(r"(const CASES: &\[\(&str, &str\)\] = &\[\n).*?(\n?\];\n)", lambda m: m[1] + table + "];\n", source, count=1, flags=re.S)
assert times == 1
open(PATH, "w").write(new)
for name, text in cases.items():
    print(f"=== {name}\n{text}")

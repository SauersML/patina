"""Takes the summing amp's slew limiter out of this checkout, for one measurement. Fails if it is not where it was."""
P = "src/substrate.rs"
s = open(P).read()
was = "max_step: 500_000.0 / sample_rate,"
assert s.count(was) == 1, s.count(was)
open(P, "w").write(s.replace(was, "max_step: 1e30 / sample_rate,"))
print("the slew limiter lets everything through now")

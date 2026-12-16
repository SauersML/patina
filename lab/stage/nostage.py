"""Takes the tanh at the end of the engine out of this checkout, for one measurement. Fails if it is not where it was."""
P = "src/voice_manager.rs"
s = open(P).read()
was = "fn soft_limit(x: f32) -> f32 {\n    x.tanh()\n}"
assert s.count(was) == 1, s.count(was)
open(P, "w").write(s.replace(was, "fn soft_limit(x: f32) -> f32 {\n    x\n}"))
print("soft_limit is a wire now")

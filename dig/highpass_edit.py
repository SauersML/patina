"""highpass_edit.py TREE before|log|nudge: three changed copies of the engine, for dig/highpass-songs.sh only.
before: the high-pass isn't put on the new patch's cutoff at a hand-over, it glides there, as until 12 December.
nudge: every high-pass 0.01 % higher, which nobody hears: what chance does to a song.
log: says for every note which cutoff the card's high-pass really has and which one it should have. Changes no sound."""
import os, sys
tree, what = sys.argv[1:3]


def swap(name, old, new):
    path = os.path.join(tree, name)
    text = open(path).read()
    if text.count(old) != 1:
        sys.exit(f"{name}: found {text.count(old)} times: {old!r}")
    open(path, "w").write(text.replace(old, new))


if what == "before":
    swap("src/voice.rs", "        self.hpf.settle();\n", "")
elif what == "log":
    swap("src/hpf.rs", "    #[inline]\n    pub fn process(&mut self, input: f32) -> f32 {\n",
         "    /// The cutoff its coefficient belongs to, the one it says, and whether that one has arrived.\n"
         "    pub fn belongs(&self) -> (f32, f32, bool) {\n"
         "        let g = self.integrator_a / (1.0 - self.integrator_a);\n"
         "        (g.atan() * self.sample_rate / PI, self.cutoff, self.cutoff == self.target_cutoff)\n"
         "    }\n\n"
         "    #[inline]\n    pub fn process(&mut self, input: f32) -> f32 {\n")
    end = "        self.on_pedal = false;\n    }\n\n    /// A hard note's filter envelope"
    swap("src/voice.rs", end,
         "        self.on_pedal = false;\n"
         "        let (is, says, arrived) = self.hpf.belongs();\n"
         "        eprintln!(\"HPFNOTE {} {is:.1} {says:.1} {}\", self.channel, arrived as u8);\n"
         "    }\n\n    /// A hard note's filter envelope")
    head = "pub(crate) fn register_part(vm: &mut VoiceManager, song: &Song, part: Part) {\n"
    swap("src/song.rs", head, head +
         "    for (name, channel) in &song.tracks {\n"
         "        eprintln!(\"HPFTRACK {channel} {name}\");\n"
         "    }\n")
elif what == "nudge":
    swap("src/hpf.rs", "        self.target_cutoff = cutoff.clamp(16.0, ceiling);\n",
         "        let cutoff = if cutoff > 16.0 { cutoff * 1.0001 } else { cutoff };\n"
         "        self.target_cutoff = cutoff.clamp(16.0, ceiling);\n")
else:
    sys.exit("before, log or nudge")
print(f"{tree}: {what}")

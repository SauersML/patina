"""notes_tell.py TREE: the engine prints every synth note it starts and ends. No sound changes. Fails if a place isn't there exactly once.

ON sample channel note cents start glide mono     start: semitones from A440 its slide begins at, -99 for none; glide: seconds per octave
OFF sample channel note"""
import sys

path = f"{sys.argv[1]}/src/voice_manager.rs"
s = open(path, encoding="utf-8").read()
for old, new in [
    (
        "        // Unison: a note may claim several voice CARDS at once.",
        """        eprintln!(
            "ON {} {channel} {note} {cents} {} {} {}",
            self.samples_rendered,
            glide_from.map_or(-99.0, |c| c * 12.0),
            chan_params.as_ref().map_or(self.params.glide, |p| p.glide),
            self.is_mono(channel) as u8
        );
""",
    ),
    (
        "    pub fn note_off_channel(&mut self, note: u8, channel: u16) {\n",
        '        eprintln!("OFF {} {channel} {note}", self.samples_rendered);\n',
    ),
]:
    if s.count(old) != 1:
        sys.exit(f"its place is there {s.count(old)} times: {old.strip()[:50]}")
    s = s.replace(old, new + old if old.lstrip().startswith("//") else old + new)
open(path, "w", encoding="utf-8").write(s)

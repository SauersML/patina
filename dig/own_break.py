"""own_break.py WHAT TREE: one change to TREE's voice_manager.rs. Fails if a place isn't there exactly once.

pitch, clock, ids: a track's own note. everyone, onecard: a chord's first note. deaf, lands: glide_from=any. All broken copies.
 tell: prints notes and slides, changes no sound:
ON sample channel note cents start glide mono     start: semitones from A440 its slide begins at, -99 for none; glide: seconds per octave
OFF sample channel note
GLIDE sample channel note start                   the same start, only where the glide is on
LAND sample channel note                          the note struck then stops sliding: a chord came"""
import sys

what, tree = sys.argv[1:]
path = f"{tree}/src/voice_manager.rs"
s = open(path, encoding="utf-8").read()
CARDS = "for voice in self.voices.iter_mut().filter(|v| !from_any && v.age() == last.age) {"
LANDS = "                    voice.end_glide();\n"
UNISON = "        // Unison: a note may claim several voice CARDS at once."
OFF = "    pub fn note_off_channel(&mut self, note: u8, channel: u16) {\n"
HAND = "    if is_osc_channel(channel) { OSC_CHANNEL_BASE } else { channel }\n"
WINDOW = "Some(last) if self.samples_rendered.wrapping_sub(last.at) < chord_window => {"
if what == "everyone":
    edits = [(CARDS, "for voice in self.voices.iter_mut().filter(|_| !from_any) {")]
elif what == "pitch":
    edits = [(HAND, "    if is_osc_channel(channel) { OSC_CHANNEL_BASE } else { 0 }\n")]
elif what == "ids":
    edits = [(HAND, "    channel\n")]
elif what == "clock":
    edits = [(WINDOW, WINDOW.replace("self.samples_rendered.wrapping_sub(last.at) < chord_window", "anyones.is_some_and(|a| self.samples_rendered.wrapping_sub(a.at) < chord_window)"))]
elif what == "deaf":
    edits = [("let from_any = self.glide_from_any.contains(&channel);", "let from_any = false && self.glide_from_any.contains(&channel);")]
elif what == "lands":
    edits = [(CARDS, CARDS.replace("!from_any && ", ""))]
elif what == "onecard":
    edits = [(CARDS, CARDS.replace(" {", ".take(1) {"))]
elif what == "tell":
    edits = [
        (
            UNISON,
            """        let (from, glide) = (glide_from.map_or(-99.0, |c| c * 12.0), chan_params.as_ref().map_or(self.params.glide, |p| p.glide));
        eprintln!("ON {} {channel} {note} {cents} {from} {glide} {}", self.samples_rendered, self.is_mono(channel) as u8);
        if glide >= 1e-3 {
            eprintln!("GLIDE {} {channel} {note} {from}", self.samples_rendered);
        }
"""
            + UNISON,
        ),
        (OFF, OFF + '        eprintln!("OFF {} {channel} {note}", self.samples_rendered);\n'),
    ]
    if "end_glide" in s:
        edits.append((LANDS, '                    eprintln!("LAND {} {} {}", last.at, voice.channel(), voice.note.unwrap_or(0));\n' + LANDS))
else:
    sys.exit(f"no such change: {what}")
for old, new in edits:
    if s.count(old) != 1:
        sys.exit(f"{what}: its place is there {s.count(old)} times: {old.strip()[:50]}")
    s = s.replace(old, new)
open(path, "w", encoding="utf-8").write(s)

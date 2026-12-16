"""glide_break.py WHAT TREE: one change to TREE's voice_manager.rs. Fails if the place isn't there exactly once.

pitch, clock, ids: broken copies of the repair. tell: prints where each glide starts, changes no sound."""
import sys

what, tree = sys.argv[1:]
path = f"{tree}/src/voice_manager.rs"
s = open(path, encoding="utf-8").read()
WINDOW = ".filter(|last| self.samples_rendered.wrapping_sub(last.at) >= chord_window)"
HAND = "    if is_osc_channel(channel) { OSC_CHANNEL_BASE } else { channel }\n"
if what == "pitch":
    old, new = HAND, "    if is_osc_channel(channel) { OSC_CHANNEL_BASE } else { 0 }\n"
elif what == "ids":
    old, new = HAND, "    channel\n"
elif what == "clock":
    old = WINDOW
    new = WINDOW + """
            .filter(|_| {
                let others = self.last_notes.iter().filter(|(c, _)| **c != glide_hand(channel));
                others.into_iter().all(|(_, last)| self.samples_rendered.wrapping_sub(last.at) >= chord_window)
            })"""
elif what == "tell":
    old = "        // Unison: a note may claim several voice CARDS at once."
    new = """        if chan_params.as_ref().map_or(self.params.glide, |p| p.glide) >= 1e-3 {
            eprintln!("GLIDE {} {channel} {note} {}", self.samples_rendered, glide_from.map_or(-99.0, |c| c * 12.0));
        }
""" + old
else:
    sys.exit(f"no such change: {what}")
if s.count(old) != 1:
    sys.exit(f"{what}: its place is there {s.count(old)} times")
open(path, "w", encoding="utf-8").write(s.replace(old, new))

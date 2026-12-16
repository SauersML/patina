"""anywhere_break.py WHAT TREE: one broken copy. Fails if the place isn't there exactly once.

yours-first: the start folder's patch before the song's own. comment: a # in quotes starts a comment."""
import sys

what, tree = sys.argv[1:]
path, old, new = {
    "yours-first": (
        "src/patch.rs",
        "beside.chain([dir.to_path_buf()]).map(",
        "[dir.to_path_buf()].into_iter().chain(beside).map(",
    ),
    "comment": (
        "src/song.rs",
        "if !quoted(c) && c == '#' && before",
        "if (!quoted(c) || true) && c == '#' && before",
    ),
}[what]
s = open(f"{tree}/{path}", encoding="utf-8").read()
if s.count(old) != 1:
    sys.exit(f"{what}: its place is there {s.count(old)} times")
open(f"{tree}/{path}", "w", encoding="utf-8").write(s.replace(old, new))

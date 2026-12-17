"""live_break.py WHAT TREE: one rule less in TREE. Fails if a place isn't there exactly once."""
import sys

what, tree = sys.argv[1:]
RULE = "        let (Some(first), Some(last)) = (runs.first(), runs.last()) else { return Ok(()) };\n"
SIZE = "            size -= runs.iter().map(|k| self.runs[*k].len()).sum::<usize>();\n"
PLACE = "let place = |e: &Edit| (e.count, e.who.clone(), e.n);"
LESS = "place(&self.edits[*i]) < place(&edit)"
MAKE = "        self.keep(edit, long)?;\n        self.send();\n"
LETTER = "let is_letter = |c: Option<char>| c.is_some_and(letter);"
CLOSEST = "near.min_by_key(|(_, text)| differs(text)).cloned()"
TRUTH = "Some(there) if there == says =>"
LATE = "if at < self.early.0 {"
CLEAR = "            self.past.clear();\n"
edits = {
    "fits": [
        ("page", RULE, "        if !runs.is_empty() {\n            return Ok(());\n        }\n" + RULE),
        ("page", SIZE, "            size = size.saturating_sub(runs.iter().map(|k| self.runs[*k].len()).sum::<usize>());\n"),
    ],
    "order": [("", PLACE, "let place = |e: &Edit| e.count == LATER;"), ("", LESS, LESS.replace("<", "<="))],
    "count": [
        (
            "",
            MAKE,
            "        let edit = Edit { count: self.highest + 1, ..edit };\n        let line = self.line(&edit);\n"
            "        self.keep(edit, long)?;\n        self.tell(&line, 0);\n",
        )
    ],
    "words": [("words", LETTER, LETTER.replace("c.is_some_and(letter)", "c.is_some_and(|c| letter(c) && c == '\\0')"))],
    "closest": [("", CLOSEST, "near.min_by_key(|(_, text)| differs(text)).and(self.past.back()).cloned()")],
    "ties": [("", CLOSEST, "near.min_by_key(|(_, text)| differs(text).min(0)).cloned()")],
    "since": [("", CLEAR, "")],
    "truth": [("lines", TRUTH, "Some(there) if there.len() == says.len() =>")],
    "late": [("", LATE, "if at + 1_000_000 < self.early.0 {")],
}
for name, old, new in edits[what]:
    path = f"{tree}/src/live/{name}.rs" if name else f"{tree}/src/live.rs"
    s = open(path, encoding="utf-8").read()
    if s.count(old) != 1:
        sys.exit(f"{what}: its place is there {s.count(old)} times: {old.strip()[:60]}")
    open(path, "w", encoding="utf-8").write(s.replace(old, new))

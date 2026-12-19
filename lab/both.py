"""both.py: what the two ends share. A song travels as a git commit without a checkout and without a parent.

  lab/hand-lark   song   the file as lark has saved it
                  base   the sign of the text it began with
  lab/eyes-lark   song   the file as `patina join` has it now
                  said   every line that join has printed
                  took   the newest commit of lab/hand-lark that is in it
"""
import difflib
import hashlib
import subprocess
import tempfile
from pathlib import Path


class Store:
    def __init__(self, where, remote="origin"):
        self.where, self.remote = str(where), remote

    def git(self, *args, data=None, ok=(0,)):
        r = subprocess.run(["git", "-C", self.where, "-c", "gc.auto=0", "-c", "maintenance.auto=false", *args], input=data, capture_output=True, timeout=40)
        if r.returncode not in ok:
            raise RuntimeError(f"git {args[0]}: {r.stderr.decode(errors='replace').strip()[-300:]}")
        return r.stdout.decode(errors="replace")

    def send(self, branch, files):
        """These files, and nothing else, as the branch's only commit."""
        rows = ""
        for name, text in sorted(files.items()):
            blob = self.git("hash-object", "-w", "--stdin", data=text.encode()).strip()
            rows += f"100644 blob {blob}\t{name}\n"
        tree = self.git("mktree", data=rows.encode()).strip()
        who = ["-c", "user.name=SauersML", "-c", "user.email=123714540+SauersML@users.noreply.github.com"]
        commit = self.git(*who, "commit-tree", tree, "-m", branch.split("/")[-1]).strip()
        self.git("push", "-q", "-f", self.remote, f"{commit}:refs/heads/{branch}")
        return commit

    def newest(self, *branches):
        rows = self.git("ls-remote", self.remote, *(f"refs/heads/{b}" for b in branches)).split("\n")
        return {r.split("\t")[1].removeprefix("refs/heads/"): r.split("\t")[0] for r in rows if "\t" in r}

    def fetch(self, commit, *names):
        self.git("fetch", "-q", "--no-write-fetch-head", "--no-tags", self.remote, f"+{commit}:refs/seen/newest")
        there = self.git("ls-tree", "--name-only", commit).split("\n")
        return {n: self.git("show", f"{commit}:{n}") if n in there else "" for n in names}


def sign(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def merge(mine, was, theirs):
    """Both changes in one text; where they meet, theirs. Also what of mine had to go: (line, mine, theirs)."""
    if mine in (was, theirs):
        return theirs, []
    if theirs == was:
        return mine, []
    with tempfile.TemporaryDirectory() as d:
        paths = [Path(d) / n for n in ("mine", "was", "theirs")]
        for p, text in zip(paths, (mine, was, theirs)):
            p.write_text(text)
        r = subprocess.run(["git", "merge-file", "-p", *map(str, paths)], capture_output=True, text=True)
    out, lost, part, here, at = [], [], None, [], 0
    for line in r.stdout.splitlines(keepends=True):
        if line.startswith("<<<<<<< "):
            part, here = "mine", []
        elif line.startswith("||||||| ") and part == "mine":
            part = "was"
        elif line.startswith("=======") and part in ("mine", "was"):
            part, at = "theirs", len(out) + 1
        elif line.startswith(">>>>>>> ") and part == "theirs":
            lost.append((at, "".join(here).strip(), "".join(out[at - 1:]).strip()))
            part = None
        elif part == "mine":
            here.append(line)
        elif part != "was":
            out.append(line)
    return "".join(out), lost


def apart(text):
    """The lines without the wishes, and each wish with the number of the line it stands above."""
    lines, wishes = [], []
    for l in text.splitlines(keepends=True):
        if l.lstrip().startswith("#?"):
            wishes.append((l.rstrip("\n") + "\n", len(lines)))
        else:
            lines.append(l)
    return lines, wishes


def is_notes(lines, i):
    l = lines[i].strip()
    return bool(l) and not l.startswith(("#", "automate ", "track ", "section ")) and not (i and lines[i - 1].startswith("automate "))


def moved(i, old, new):
    """Where line I of OLD is in NEW. Rewritten: at the same place in the new block, and above notes if it was above notes."""
    for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(None, old, new, autojunk=False).get_opcodes():
        if i1 <= i < i2:
            if tag == "equal":
                return j1 + i - i1
            j = min(j1 + i - i1, max(j2 - 1, j1))
            if is_notes(old, i):
                near = [k for k in range(j1, j2) if is_notes(new, k)]
                return min(near, key=lambda k: abs(k - j)) if near else j
            return j
    return len(new)


def together(mine, was, theirs):
    """Both changes in one text; where they meet, theirs. A wish is no note and meets with nothing."""
    if mine in (was, theirs):
        return theirs, []
    if theirs == was:
        return mine, []
    (m, my), (w, old), (t, now) = map(apart, (mine, was, theirs))
    text, lost = merge("".join(m), "".join(w), "".join(t))
    if not (my or old or now):
        return text, lost
    out = text.splitlines(keepends=True)
    had, have, there = ({x for x, _ in ws} for ws in (old, my, now))
    put = []
    for wish, i in now:
        j = moved(i, t, out)
        done = wish in had and wish not in have
        # (what I did for it was set aside: then it isn't done)
        if done and not any(at - 1 <= j < at - 1 + max(1, len(theirs_.splitlines())) for at, _, theirs_ in lost):
            continue
        put.append((j, wish))
    put += [(moved(i, m, out), wish) for wish, i in my if wish not in had and wish not in there]
    for j, wish in sorted(put, key=lambda x: -x[0]):
        out.insert(j, wish)
    lost = [(at + sum(j < at for j, _ in put), a, b) for at, a, b in lost]
    return "".join(out), lost


def aside(line, mine, theirs):
    mine, theirs = (" / ".join(t.split("\n")) for t in (mine, theirs))
    return (f"set aside, line {line}: somebody was first. It says  {theirs or '(nothing)'}  now, and you wrote  "
            f"{mine or '(nothing)'}. If you still want yours, write it again")

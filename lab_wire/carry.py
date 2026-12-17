#!/usr/bin/env python3
"""Carries one text file between an agent here and a machine at GitHub, by way of two small branches.

On that machine, one for each agent, for as long as it is wanted:
  carry.py there lark FILE SAID     FILE: the song file that `patina join --as lark` keeps; SAID: where its output goes
                                    (with PATINA in the environment: after every save also what `patina listen` measures)

For the agent (DIR is its own folder; the song is DIR/song):
  carry.py look DIR lark            what the others did, and what was said; brings DIR/song up to date
  carry.py save DIR lark            sends what you changed in DIR/song, waits for it to arrive, then looks
  carry.py next DIR lark            waits until there is something new (100 seconds at most), then looks

A save names the state it was made from. The machine puts it together with what others did meanwhile, line by line; if
both changed the same lines, nothing is written and the save says which.
"""
import os
import subprocess
import sys
import tempfile
import time

REMOTE = os.environ.get("CARRY_REMOTE", "https://github.com/SauersML/patina")
# Nobody's name is in these commits.
os.environ.update({"GIT_%s_%s" % (who, what): value for who in ("AUTHOR", "COMMITTER")
                   for what, value in (("NAME", "carry"), ("EMAIL", "noreply@github.com"))})


class Repo:
    def __init__(self, folder):
        self.dir = folder
        if not os.path.exists(os.path.join(folder, "HEAD")):
            subprocess.run(["git", "init", "-q", "--bare", folder], check=True)

    def git(self, *args, given=None, ok=False):
        r = subprocess.run(["git", "--git-dir", self.dir, *args], input=given, capture_output=True)
        if r.returncode and not ok:
            raise OSError("git %s: %s" % (args[0], r.stderr.decode()[-300:].strip()))
        return None if r.returncode else r.stdout

    def fetch(self, branch):
        # The newest commit of BRANCH there, or None.
        if self.git("fetch", "-q", "--depth=50", REMOTE, "+refs/heads/lab/%s:refs/carry/%s" % (branch, branch), ok=True) is None:
            return None
        return self.git("rev-parse", "refs/carry/" + branch).decode().strip()

    def file(self, commit, name):
        return self.git("cat-file", "blob", "%s:%s" % (commit, name), ok=True) or b""

    def push(self, branch, files, parent):
        tree = b"".join(b"100644 blob %s\t%s\n" % (self.git("hash-object", "-w", "--stdin", given=data).strip(), name.encode())
                        for name, data in sorted(files.items()))
        tree = self.git("mktree", given=tree).decode().strip()
        commit = self.git("commit-tree", tree, *(["-p", parent] if parent else []), "-m", branch).decode().strip()
        self.git("push", "-q", "-f", REMOTE, "%s:refs/heads/lab/%s" % (commit, branch))
        return commit


def read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except FileNotFoundError:
        return b""


def write(path, data):
    with open(path + ".new", "wb") as f:
        f.write(data)
    os.replace(path + ".new", path)


def together(now, base, mine):
    # NOW with what turned BASE into MINE, or the lines where the two clash.
    with tempfile.TemporaryDirectory() as t:
        paths = [os.path.join(t, n) for n in ("now", "base", "mine")]
        for path, data in zip(paths, (now, base, mine)):
            write(path, data)
        r = subprocess.run(["git", "merge-file", "-p", "-L", "there now", "-L", "before", "-L", "yours", *paths], capture_output=True)
    return (r.stdout, None) if r.returncode == 0 else (None, r.stdout)


class Ear:
    """What `patina listen` says about the song after the last save. Nobody waits for it."""

    def __init__(self, path):
        self.path, self.out, self.p, self.heard = path, path + ".heard", None, None

    def listen(self):
        self.stop()
        if "PATINA" in os.environ:
            with open(self.out, "wb") as f:
                self.p = subprocess.Popen(["nice", "-n", "15", os.environ["PATINA"], "listen", self.path], stdin=subprocess.DEVNULL,
                                          stdout=f, stderr=subprocess.DEVNULL)
            self.until = time.time() + 20

    def stop(self):
        if self.p:
            self.p.kill()
            self.p.wait()
            self.p = None

    def now(self):
        if self.p and self.p.poll() == 0:
            self.heard = read(self.out)[:40_000]
        if self.p and (self.p.poll() is not None or time.time() > self.until):
            self.stop()
        return {"heard": self.heard} if self.heard else {}


def there(name, path, said):
    repo, parent, sent, anew = Repo(os.path.abspath(".carry-" + name)), None, None, str(time.time()).encode()
    answer = b"not taken: the song has been opened anew since your last look"
    while not os.path.exists(path):
        time.sleep(0.2)
    done = repo.fetch("hand-" + name)  # meant for the song before this one
    ear = Ear(path)
    while True:
        try:
            new = repo.fetch("hand-" + name)
            if new and new != done:
                mine, seen = repo.file(new, "song"), repo.file(new, "seen").decode().strip()
                now = None
                while now != read(path):  # somebody may write it while this is put together
                    now = read(path)
                    merged, clash = together(now, repo.file(seen, "song"), mine)
                if repo.file(seen, "anew") != anew:
                    answer = b"not taken: the song has been opened anew since your last look"
                elif clash is None:
                    write(path, merged)
                    answer = b"taken"
                    ear.listen()
                else:
                    answer = b"not taken: others changed the same lines.\n" + clash
                done = new
                time.sleep(0.5)  # Patina reads the file and says something about it
            state = {"song": read(path), "said": read(said)[-20_000:], "done": (done or "").encode(), "answer": answer, "anew": anew,
                     **ear.now()}
            if state != sent:
                parent, sent = repo.push("eyes-" + name, state, parent), state
        except OSError as e:
            print("carry:", str(e).replace(REMOTE, "the repository"), flush=True)
        time.sleep(1)


class Here:
    def __init__(self, folder, name):
        self.name, self.song, self.state = name, os.path.join(folder, "song"), os.path.join(folder, ".state")
        os.makedirs(folder, exist_ok=True)
        self.repo = Repo(os.path.join(folder, ".carry"))
        self.seen = read(self.state).decode()

    def look(self, eyes):
        base, now, mine = self.repo.file(self.seen, "song") if self.seen else b"", self.repo.file(eyes, "song"), read(self.song)
        if not self.seen or self.repo.file(self.seen, "anew") != self.repo.file(eyes, "anew"):
            print("this is a song that has just been opened")
            write(self.song, now)
        elif mine == base:
            write(self.song, now)
        elif now != base:
            merged, clash = together(now, base, mine)
            if clash is None:
                write(self.song, merged)
            else:
                write(self.song + ".others", now)
                print("You and somebody else changed the same lines. Theirs is in %s.others; yours is untouched." % self.song)
        said = self.repo.file(eyes, "said").decode(errors="replace").splitlines()
        before = self.repo.file(self.seen, "said").decode(errors="replace").splitlines() if self.seen else []
        fresh = said[len(before):] if said[:len(before)] == before else said[-20:]
        print("\n".join(fresh) if fresh else "nothing new was said")
        if now != mine:
            print("others have changed the song: read %s" % self.song)
        write(self.state, eyes.encode())
        self.seen = eyes

    def next(self):
        end = time.time() + 100
        while time.time() < end:
            eyes = self.repo.fetch("eyes-" + self.name)
            if eyes and any(self.repo.file(eyes, what) != self.repo.file(self.seen, what) for what in ("anew", "song", "said")):
                return self.look(eyes)
            time.sleep(3)
        print("nothing new for 100 seconds")

    def save(self):
        mine = read(self.song)
        if not self.seen:
            sys.exit("look first")
        if mine == self.repo.file(self.seen, "song"):
            sys.exit("you have changed nothing since your last look")
        sent = self.repo.push("hand-" + self.name, {"song": mine, "seen": self.seen.encode()}, None)
        end = time.time() + 60
        while time.time() < end:
            time.sleep(2)
            eyes = self.repo.fetch("eyes-" + self.name)
            if eyes and self.repo.file(eyes, "done").decode() == sent:
                answer = self.repo.file(eyes, "answer").decode(errors="replace")
                print(answer.strip())
                return self.look(eyes)
        sys.exit("it did not arrive within a minute; your file is as you left it, save again")


if __name__ == "__main__":
    what, *rest = sys.argv[1:] or [""]
    if what == "there":
        there(*rest)
    elif what in ("look", "save", "next"):
        here = Here(*rest)
        if what != "look":
            getattr(here, what)()
        else:
            here.look(here.repo.fetch("eyes-" + here.name) or sys.exit("the machine is not there yet"))
    else:
        sys.exit(__doc__)

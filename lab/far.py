#!/usr/bin/env python3
"""far.py SONG.song lark wren [--patina PROGRAM] [--store FOLDER]: the end where Patina runs, on the second machine.

For each player it starts `patina join SONG.song --as NAME`, puts what comes on lab/hand-NAME into the player's file, and sends
the file and all that join has printed to lab/eyes-NAME. A player whose folder NAME exists has the song in there, NAME/SONG.song
(so that they meet over the wire and not in one file); otherwise it is SONG.song for all. The song may come later. FOLDER is a clone that may push (in a workflow: the checkout, with
`permissions: contents: write`). Ends with its last join. Needs nothing but Python and git."""
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from both import Store, aside, sign, together  # noqa: E402

args = sys.argv[1:]


def option(flag, other):
    if flag not in args:
        return other
    i = args.index(flag)
    value = args[i + 1]
    del args[i:i + 2]
    return value


patina, store = option("--patina", "patina"), Store(option("--store", "."))
song, names = Path(args[0]).absolute(), args[1:]


def song_of(name):
    folder = song.parent / name
    return folder / song.name if folder.is_dir() else song


class Player:
    def __init__(self, name):
        song = song_of(name)
        self.name, self.own = name, song.with_name(f"{song.stem}.{name}{song.suffix}")
        self.said, self.lock, self.seen, self.took, self.sent = "", threading.Lock(), "", "", None
        self.texts, self.last, self.anew = {}, None, f"{time.time():.0f}\n"
        self.join = subprocess.Popen([patina, "join", str(song), "--as", name], cwd=song.parent, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
        threading.Thread(target=self.hear, daemon=True).start()

    def hear(self):
        for line in self.join.stdout:
            self.say(line.rstrip("\n"))

    def say(self, line):
        # (the name of a folder on this machine is nobody's business)
        line = line.replace(str(self.own), self.own.name).replace(str(self.own.parent) + "/", "")
        print(f"{time.strftime('%H:%M:%S')} {self.name}: {line}", flush=True)
        with self.lock:
            self.said += line + "\n"

    def read(self):
        try:
            return self.own.read_text()
        except (FileNotFoundError, UnicodeDecodeError):
            return None

    def put(self, commit):
        """What the player has saved, on top of what the file says by now."""
        new = store.fetch(commit, "song", "base")
        now = self.read()
        was = self.texts.get(new["base"].strip())
        if was is None or now is None:
            self.say("this save began with a text I don't know: look, and save again")
        else:
            both, lost = together(new["song"], was, now)
            if both != now:
                part = self.own.with_name(self.own.name + ".far")
                part.write_text(both)
                part.replace(self.own)
            elif not lost:
                # (join sees no change, and would say nothing)
                self.say("yours: all of it is there already, somebody else has done the same")
            for place in lost:
                self.say(aside(*place))
        self.seen = self.took = commit

    def show(self):
        # (join takes its file away when it ends: the last lines are still told, with the text as it was)
        text = self.last = self.read() or self.last
        if text is None:
            return
        self.texts[sign(text)] = text
        with self.lock:
            now = (text, self.said, self.took)
        if now != self.sent:
            store.send(f"lab/eyes-{self.name}", {"song": now[0], "said": now[1], "took": now[2] + "\n", "anew": self.anew})
            self.sent = now


def main():
    end = time.time() + 20 * 60
    while missing := [n for n in names if not song_of(n).exists()]:
        if time.time() > end:
            sys.exit(f"no song after 20 minutes for {', '.join(missing)}")
        time.sleep(0.5)
    players = {f"lab/hand-{n}": Player(n) for n in names}
    # (told to stop, it ends the joins, and still sends the last they said)
    signal.signal(signal.SIGTERM, lambda *_: [p.join.terminate() for p in players.values()])
    # (what was saved before this began belongs to another song)
    for branch, commit in store.newest(*players).items():
        players[branch].seen = commit
    while any(p.join.poll() is None for p in players.values()):
        try:
            for branch, commit in store.newest(*players).items():
                if commit != players[branch].seen:
                    players[branch].put(commit)
            for p in players.values():
                p.show()
        except (RuntimeError, subprocess.TimeoutExpired) as e:
            print(f"(no connection just now: {e})", flush=True)
            time.sleep(2)
        time.sleep(0.5)
    for p in players.values():
        p.say(f"the song is over ({p.join.wait()})")
        p.show()
        if p.last:
            p.own.with_name(f"last.{p.name}.song").write_text(p.last)


main()

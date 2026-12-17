#!/usr/bin/env python3
"""One real player among three made-up ones, in real time (band.py has the rules).

    solo.py NAME                 wait until it's your turn, then say what is heard
    solo.py NAME "D3:1 C3"       play, then listen again

The three live in this program: whenever it is called it plays what they have done
since. So one program writes, one at a time, and it needn't look again and again: it
knows when the next turn is, and sleeps until then.
"""
import json, os, random, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import band

STEP = 0.25                         # beats
SLOW = (6, 12)                      # how long the made-up ones think, in seconds
WAIT = 100


class Room:
    def __init__(self, name, clock=time.time, sleep=time.sleep):
        self.name, self.clock, self.sleep = name, clock, sleep
        try:
            with open("solo.json") as f:
                self.all = json.load(f)
        except FileNotFoundError:
            self.all = {"start": None, "at": None, "claims": {}, "passed": {}, "busy": {}, "n": 0, "acts": [],
                        "seed": random.randrange(10 ** 6), "asked": None}
        try:
            self.text = band.text_of("band.song")
        except FileNotFoundError:
            self.text = band.HEAD

    def keep(self):
        for path, text in (("band.song", self.text), ("solo.json", json.dumps(self.all))):
            with open(path + ".new", "w") as f:
                f.write(text)
            os.replace(path + ".new", path)

    def now(self):
        return None if self.all["start"] is None else (self.clock() - self.all["start"]) / band.BEAT

    def rng(self):
        self.all["n"] += 1
        return random.Random(f"{self.all['seed']} {self.all['n']}")

    def begin(self):
        self.all["start"], self.all["at"] = self.clock() + 3, -3 / band.BEAT

    def others(self, at):
        """What the three do at this moment."""
        claims, busy = self.all["claims"], self.all["busy"]
        for who in band.PLAYERS:
            if who == self.name:
                continue
            if who in claims and (at is None or at >= busy[who]):
                job = claims.pop(who)
                try:
                    body = band.make_up(who, job, band.read(self.text), at, self.rng())
                    self.text, _, _ = band.play(who, body, job, self.text, at)
                except ValueError as why:
                    if not str(why).startswith("too late"):
                        raise
                if job[0] == "first":
                    self.begin()
                    return
            elif who not in claims:
                job = band.turn(who, band.read(self.text), at, claims, self.all["passed"])
                if job:
                    claims[who] = job
                    busy[who] = (at or 0) + self.rng().uniform(*SLOW) / band.BEAT

    def advance(self, until):
        """On to this beat, or to the player's turn if that comes first."""
        claims = self.all["claims"]
        while True:
            at = self.all["at"]
            if self.name not in claims:
                job = band.turn(self.name, band.read(self.text), at, claims, self.all["passed"])
                if job:
                    claims[self.name] = job
                    return True
            if at is not None and at >= until:
                return False
            self.others(at)
            if self.all["at"] is not None and at is not None:
                self.all["at"] = at + STEP

    def listen(self):
        over = band.beat(band.BARS + 1)
        mine = self.name in self.all["claims"] or self.advance(over)
        self.keep()
        at = self.all["at"]
        wait = 0 if at is None else max(0, self.all["start"] + at * band.BEAT - self.clock())
        if wait > WAIT:
            self.sleep(WAIT)
            return "Not your turn yet. Listen again."
        self.sleep(wait)
        if not mine:
            return band.tell(self.name, None, band.read(self.text), self.now())
        self.all["asked"] = self.all["asked"] or self.clock()
        self.keep()
        return band.tell(self.name, self.all["claims"][self.name], band.read(self.text), self.now())

    def play(self, body):
        job = self.all["claims"].get(self.name)
        if not job or not self.all["asked"]:
            return "It isn't your turn. Listen first."
        now = self.now()
        if now is not None:
            self.advance(now)
        act = {"job": job, "played": body, "at": now, "thought": round(self.clock() - self.all["asked"], 1)}
        self.all["acts"].append(act)
        if not body.strip():
            self.all["passed"][self.name] = band.bar_at(now or 0)
            did = "You left it."
        else:
            try:
                self.text, _, done = band.play(self.name, body, job, self.text, now)
                did = f"Played, {done}."
            except ValueError as why:
                act["not"], did = str(why), f"Not played: {why}."
                if not did.startswith("Not played: too late"):
                    self.keep()
                    return did
        del self.all["claims"][self.name]
        self.all["asked"] = None
        if job[0] == "first" and "not" not in act and body.strip():
            self.begin()
        self.keep()
        return did + "\n" + self.listen()


if __name__ == "__main__":
    if not 2 <= len(sys.argv) <= 3 or sys.argv[1] not in band.PLAYERS:
        sys.exit(__doc__)
    room = Room(sys.argv[1])
    print(room.play(sys.argv[2]) if len(sys.argv) == 3 else room.listen())

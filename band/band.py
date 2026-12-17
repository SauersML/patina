#!/usr/bin/env python3
"""A band: four players, three minutes, one song file (PLAYERS.md).

    band.py new                     an empty band.song in this folder
    band.py listen NAME             wait until it's your turn, then say what is heard
    band.py play NAME "D3:1 C3"     play, then listen again
    band.py play NAME ""            leave it to somebody else
    band.py pretend NAME [SEED]     a made-up player, in real time
    band.py rehearse [HOW MANY]     whole bands of made-up players, in no time

Nothing is ever written into a bar that has begun, so the file at the end is the
take. The clock starts with the first sentence. A player who has `patina join
band.song --as NAME` running writes in band.NAME.song, and else in band.song.
"""
import fcntl, functools, json, os, random, re, sys, time
from types import SimpleNamespace as Thing

BPM, BARS, ROUND, TIMES = 64, 48, 4, 4
BEAT = 60 / BPM
THINK, MARGIN = 12, 1.0             # seconds (the first real player took 6 to 11)
BACK, LAST = 45, 48                 # the first sentence comes back, and all finish it
LAST_ASK = 37                       # no sentence begins later
# The last chord grows: each is asked once the one before has given a note, or in this bar at the latest
LAST_NOTE = {"low": 37, "bow": 41, "keys": 43, "wood": 44}
FIRST_B = 25                        # until then nobody plays B or B flat
PLAYERS = {                         # from, to
    "keys": ("A1", "C7"),
    "bow": ("C2", "A5"),
    "wood": ("A3", "C7"),
    "low": ("C1", "D3"),
}
HEAD = """\
bpm 64
meter 4/4
tail 6
set reverb_wet=0

track keys piano=felt vel=0.5 gain=1.8 reverb_send=0.25

track bow cello vel=0.6 gain=0.8 reverb_send=0.25

track wood modal=bar vel=0.35 reverb_send=0.2

track low patch=sunbass vel=0.7 gain=2.2
"""
PITCH = r"[A-G][#b]?-?\d"
TOKEN = re.compile(rf"(\[[^\]]*\]|{PITCH}(?:>{PITCH})?|R|\.)(?::(\d+\.?\d*|\.\d+))?(@(?:0?\.\d+|1))?$")


# ---- the song as text

def beat(bar):
    return (bar - 1) * 4


def bar_at(b):
    return int(b // 4) + 1


def events(body, at):
    """[start, beats, note, the rest] of each note, and where they end."""
    while "(" in body:
        new = re.sub(r"\(([^()]*)\)x(\d+)", lambda m: " ".join([m[1]] * int(m[2])), body)
        if new == body:
            raise ValueError("a bracket is open")
        body = new
    out = []
    for word in re.findall(r"\[[^\]]*\]\S*|\S+", body):
        if word == "|":
            continue
        m = TOKEN.match(word)
        if not m:
            raise ValueError(f"{word} is no note. One looks like this: E5:0.5@0.4")
        beats = float(m[2] or 1)
        if m[1] not in ("R", "."):
            out.append([at, beats, m[1], m[3] or ""])
        at += beats
    return out, at


def written(evs, at):
    out = []
    for start, beats, note, rest in evs:
        if start > at:
            out.append(f"R:{start - at:g}")
        out.append(f"{note}:{beats:g}{rest}")
        at = start + beats
    return " ".join(out)


@functools.lru_cache(maxsize=8)
def read(text):
    """The lines of notes, each with its track, bar and what it's for."""
    lines, track = [], None
    for n, raw in enumerate(text.splitlines()):
        if raw.startswith("track "):
            track = raw.split()[1]
        m = re.match(r">m(\d+)\s+([^#]*(?:#(?=\d)[^#]*)*?)\s+# (asks|again|last|for (\w+))\s*$", raw)
        if m and track:
            bar = int(m[1])
            lines.append(Thing(n=n, who=track, bar=bar, body=m[2], tag=m[3], whom=m[4],
                               events=events(m[2], beat(bar))[0]))
    return sorted(lines, key=lambda l: (l.bar, l.n))


def sentences(lines):
    found = []
    for l in (l for l in lines if l.tag == "asks"):
        own = [s for s in found if s.who == l.who]
        if own and own[-1].body == l.body and own[-1].rounds[-1] + ROUND == l.bar:
            own[-1].rounds.append(l.bar)
        else:
            found.append(Thing(who=l.who, body=l.body, rounds=[l.bar], events=l.events, answer=None))
    for l in (l for l in lines if l.whom):
        for s in found:
            if s.who == l.whom and s.rounds[0] < l.bar == s.rounds[-1] + 3:
                s.answer = l
    return found


# ---- whose turn

def gap_for(s, now, wait):
    """The first empty bar of a sentence after so many seconds, not its very first."""
    gaps = [r + 3 for r in s.rounds[1:]]
    return next((g for g in gaps if beat(g) >= now + wait / BEAT), None)


def start_for(now, wait):
    bar = 1
    while beat(bar) < now + wait / BEAT:
        bar += ROUND
    return bar


def turn(name, lines, now, claims, passed):
    """What this player is to do, or None. `claims`: what others are thinking about."""
    if now is None:
        return ["first"] if name == "keys" else None
    said = sentences(lines)
    # Written is not heard: a sentence goes on until its ending sounds
    going = [s for s in said if (beat(s.answer.bar) > now if s.answer else gap_for(s, now, MARGIN))]
    # Who asked last when, and who finished: each does both in turn
    since = {what: {p: i - 9 for i, p in enumerate(["bow", "wood", "low", "keys"])} for what in ("ask", "finish")}
    for s in said:
        since["ask"][s.who] = s.rounds[0]
    for l in lines:
        if l.whom:
            since["finish"][l.who] = l.bar
    for p, bar in passed.items():
        for what in since:
            since[what][p] = max(since[what][p], bar)
    free = [p for p in PLAYERS if p not in claims and p not in {s.who for s in going}]
    floor = {l.who for l in lines if l.whom and l.events[-1][0] + l.events[-1][1] > beat(start_for(now, THINK))}
    taken = list(claims.values())
    jobs = [["finish", s.who, s.rounds[0]] for s in going
            if not s.answer and now >= beat(s.rounds[0] + 3) and gap_for(s, now, THINK)]
    jobs = [j for j in jobs if j not in taken]
    aim = start_for(now, THINK)
    then = [s for s in going if (s.answer.bar if s.answer else s.rounds[-1] + 3) > aim]
    asks = [j[1] for j in taken if j[0] == "ask"]
    # (one at a time: two that begin together also end together, and then nothing happens for long)
    if len(then) + len(asks) < 2 and now >= beat(3) and aim <= LAST_ASK:
        if aim not in asks + [s.rounds[0] for s in going]:
            jobs.append(["ask", aim])
    for j in jobs:
        # (whoever holds the floor doesn't ask: that would be two things at once)
        able = [p for p in free if j[0] == "finish" or p not in floor]
        if able:
            p = min(able, key=since[j[0]].get)
            if p == name:
                return j
            free.remove(p)
    given = {l.who for l in lines if l.tag == "last"}
    order = list(LAST_NOTE)
    done = name in given
    late = now >= beat(LAST_NOTE[name]) or (now >= beat(LAST_NOTE["low"]) and given >= set(order[:order.index(name)]))
    return ["last"] if late and not done and name not in claims and now < beat(LAST) - 2 else None


def begin_on(name, lines, now):
    """The note somebody gave this player, and who: or where the last sentence stops. As far as heard."""
    said = [s for s in sentences(lines) if now is not None and beat(s.rounds[0] + 2) <= now]
    own = [s for s in said if s.who == name and s.answer and beat(s.answer.bar) <= now]
    if own:
        return own[-1].answer.events[-1][2], own[-1].answer.who, True
    return (said[-1].events[-1][2], said[-1].who, False) if said else ("D4", None, False)


# ---- playing

def tidy(name, body):
    """As Patina writes it, and playable on this instrument."""
    body = re.sub(r"([:@])\.(\d)", r"\g<1>0.\2", " ".join(body.replace("|", " | ").split()))
    low, high = PLAYERS[name]
    for _, _, note, _ in events(body, 0)[0]:
        if note[0] == "[" and name in ("bow", "low"):
            raise ValueError("this instrument plays one note at a time")
        for one in re.findall(PITCH, note):
            if not midi(low) <= midi(one) <= midi(high):
                raise ValueError(f"{one} is out of reach, you have {low} to {high}")
    return body


def held(name, start, note, rest, until):
    """A last note, held in this instrument's way."""
    step = {"keys": 4, "wood": 0.5}.get(name)
    if not step:
        return [[start, until - start, note, rest]]
    soft = {"keys": "@0.3", "wood": "@0.2"}[name]
    first = min(4 - start % 4 if name == "keys" else step, until - start)
    out, at = [[start, first, note, rest]], start + first
    while at < until:
        out.append([at, min(step, until - at), note, soft])
        at += step
    return out


def holds_from(line):
    """Where the last note of an ending begins, however often it is struck again."""
    *before, (at, _, note, _) = line.events
    for start, beats, other, _ in reversed(before):
        if other != note or start + beats != at:
            break
        at = start
    return at


def cut(evs, at):
    return [[s, min(b, at - s), *more] for s, b, *more in evs if s < at]


def the_b(lines, now=None):
    """'B' or 'Bb', once somebody has played it (by now, or at all)."""
    for l in lines:
        b = re.search(r"Bb?(?=-?\d)", l.body)
        if b and (now is None or beat(l.bar) <= now):
            return b[0]


def check_b(new, lines):
    """The open note stays open until bar FIRST_B, and then it's the same one for all."""
    for row in new:
        b = re.search(r"Bb?(?=-?\d)", row)
        if b and int(re.match(r">m(\d+)", row)[1]) < FIRST_B:
            raise ValueError(f"B and B flat wait until bar {FIRST_B}")
        if b and the_b(lines) not in (None, b[0]):
            raise ValueError(f"somebody has decided for {'B flat' if the_b(lines) == 'Bb' else 'B'} already")


def play(name, body, job, text, now):
    """The new text, and what was done. ValueError: why not."""
    body = tidy(name, body)
    rows, lines, said = text.splitlines(), read(text), sentences(read(text))
    new, kind = [], job[0]
    if kind == "finish":
        s = next((s for s in said if [s.who, s.rounds[0]] == job[1:]), None)
        gap = s and not s.answer and gap_for(s, now, MARGIN)
        if not gap:
            raise ValueError("too late, that sentence has gone")
        at = beat(gap)
        evs, end = events(body, at)
        if not 1 <= len(evs) <= 3:
            raise ValueError("an ending has one to three notes")
        *way, (start, _, note, rest) = evs
        if start >= at + 4:
            raise ValueError("the last note has to begin inside the empty bar")
        # (two endings in one bar are both held, until the next one)
        later = [holds_from(l) for l in lines if l.whom and l.bar > gap]
        until = min([start + 4 * ROUND * TIMES, beat(BACK)] + later)
        for l in lines:
            if l.who == s.who and l.tag == "asks" and l.bar > gap - 3 and l.body == s.body:
                rows[l.n] = None
            if l.whom and l.bar < gap and l.events[-1][0] + l.events[-1][1] > start:
                rows[l.n] = f">m{l.bar} {written(cut(l.events, start), beat(l.bar))}  # {l.tag}"
        new.append(f">m{gap} {written(way + held(name, start, note, rest, until), at)}  # for {s.who}")
        did = f"heard in bar {gap}"
    elif kind in ("ask", "first"):
        bar = 1 if kind == "first" else max(job[1], start_for(now, MARGIN))
        evs, end = events(body, 0)
        if not evs or end > 12 or evs[-1][0] < 8:
            raise ValueError("a sentence is three bars with notes, twelve beats, and the fourth stays empty")
        if bar > LAST_ASK:
            raise ValueError("too late for a new sentence")
        for l in lines:
            if l.whom and l.who == name and l.events[-1][0] + l.events[-1][1] > beat(bar):
                rows[l.n] = f">m{l.bar} {written(cut(l.events, beat(bar)), beat(l.bar))}  # {l.tag}"
        new += [f">m{b} {body}  # asks" for b in range(bar, bar + ROUND * TIMES, ROUND) if b < BACK]
        if kind == "first":
            new.append(f">m{BACK} {body}  # again")
        did = f"heard from bar {bar} on"
    else:
        evs, _ = events(body, beat(LAST))
        if len(evs) != 1 or evs[0][0] != beat(LAST):
            raise ValueError("one note, or one chord, on the first beat")
        if now + MARGIN / BEAT > beat(LAST):
            raise ValueError("too late")
        new.append(f">m{LAST} {evs[0][2]}:4{evs[0][3]}  # last")
        did = f"heard in bar {LAST}"
    check_b(new, lines)
    own = next(i for i, row in enumerate(rows) if row and row.split()[:2] == ["track", name])
    while own + 1 < len(rows) and (rows[own + 1] is None or rows[own + 1].startswith(">m")):
        own += 1
    rows[own + 1:own + 1] = new
    return "\n".join(row for row in rows if row is not None) + "\n", new, did


# ---- what is heard

def tell(name, job, lines, now):
    """A page of words and notes: the last eight bars, and what is asked of you."""
    me = lambda who: "you" if who == name else who
    out = []
    if now is None:
        out.append("Nobody has played yet. The clock starts with your sentence.")
    else:
        sec = max(0, now * BEAT)
        out.append(f"{int(sec // 60)}:{int(sec % 60):02}, bar {max(1, bar_at(now))} of {BARS}. You are {name}. You hear:")
        said = [s for s in sentences(lines) if beat(s.rounds[0]) <= now]
        own = [s for s in said if s.who == name][-1:]
        for s in said:
            # (how one's own last sentence ended is told however long ago it was)
            if s.rounds[-1] + 3 < bar_at(now) - 8 and s not in own:
                continue
            empty = sum(beat(r + 3) <= now for r in s.rounds)
            a = s.answer if s.answer and beat(s.answer.bar) <= now else None
            so_far = s.body
            if now < beat(s.rounds[0] + 2):
                so_far = written([e for e in s.events if e[0] <= now], beat(s.rounds[0])) + " ..."
            what = "asked" if a else "asks"
            out.append(f"  {me(s.who)} {what} (bar {s.rounds[0]}, heard empty {empty} times):  {so_far}")
            if a:
                note = a.events[-1][2]
                way = written([e for e in a.events if e[0] < beat(a.bar + 1)][:3], beat(a.bar))
                still = a.events[-1][0] + a.events[-1][1] > now >= a.events[0][0]
                out.append(f"    {me(a.who)} finished it in bar {a.bar}:  {way}" + (f"  and holds {note}" if still else ""))
        b = the_b(lines, now)
        out.append(f"B is decided: {'B flat' if b == 'Bb' else 'B'}." if b else
                   f"B is still open, and waits until bar {FIRST_B}." if bar_at(now) < FIRST_B - 4 else "B is still open.")
        ends = [f"{me(l.who)} {l.body}" for l in lines if l.tag == "last"]
        if ends:
            out.append(("The last chord: " if now > beat(LAST) else "The last chord so far: ") + ", ".join(ends))
    if not job:
        out.append("It's over. Thank you.")
    elif job[0] == "finish":
        out.append(f"YOUR TURN: finish {job[1]}'s sentence, one to three notes. The last one stays.")
    elif job[0] == "ask":
        note, who, given = begin_on(name, lines, now)
        why = f"{me(who)} gave it to you" if given else f"{me(who)} stops there"
        out.append(f"YOUR TURN: ask. Three bars, begin on {re.sub(r'-?[0-9]', '', note)} ({why}).")
    elif job[0] == "first":
        out.append("YOUR TURN: the first sentence. Three bars. It comes back at the end, and all four finish it.")
    else:
        out.append("YOUR TURN: your one note for the last chord, bar 48. It finishes the very first sentence:  "
                   + next(l.body for l in lines if l.tag == "again"))
    return "\n".join(out)


# ---- in real time

class Folder:
    """The song, the clock, and what each is thinking about."""

    def __enter__(self):
        self.lock = open("band.lock", "w")
        fcntl.flock(self.lock, fcntl.LOCK_EX)
        try:
            with open("band.json") as f:
                self.all = json.load(f)
        except FileNotFoundError:
            self.all = {"start": None, "claims": {}, "passed": {}}
        return self

    def __exit__(self, *_):
        with open("band.new", "w") as f:
            json.dump(self.all, f)
        os.replace("band.new", "band.json")
        self.lock.close()

    def now(self):
        return self.all["start"] and (time.time() - self.all["start"]) / BEAT

    @staticmethod
    def path(name):
        own = f"band.{name}.song"
        return own if os.path.exists(own) else "band.song"


def text_of(path):
    with open(path) as f:
        return f.read()


def listen(name, wait=100):
    """Until it's this player's turn: (job, what to say). (None, why) if not."""
    since = time.time()
    while time.time() - since < wait:
        with Folder() as f:
            now, claims = f.now(), f.all["claims"]
            if now and now > beat(BARS + 1):
                return None, tell(name, None, read(text_of("band.song")), now)
            lines = read(text_of("band.song"))
            here = f.all.setdefault("here", [])
            if name not in here:
                here.append(name)
            job = claims.get(name) or turn(name, lines, now, claims, f.all["passed"])
            if job and len(here) == len(PLAYERS):
                if name not in claims:
                    f.all.setdefault("asked", {})[name] = time.time()
                claims[name] = job
                return job, tell(name, job, lines, now)
        time.sleep(1)
    return None, "Not your turn yet. Listen again."


def save(name, body):
    """Play it, and see that everybody has it."""
    with Folder() as f:
        job = f.all["claims"].pop(name, None)
        if not job:
            return "It isn't your turn."
        if not body.strip():
            f.all["passed"][name] = bar_at(f.now() or 0)
            return "You left it."
        tally = f.all.setdefault("saves", {"arrived": 0, "late": 0, "again": 0, "never": 0, "changed": 0})
        act = {"who": name, "job": job, "played": body, "at": f.now(), "saved": time.strftime("%H:%M:%S"),
               "thought": round(time.time() - f.all.get("asked", {}).get(name, time.time()), 1)}
        # (nobody else writes, so the song says what it said after the last save)
        if f.all.get("said") not in (None, text_of("band.song")):
            tally["changed"] += 1
            act["before"], act["found"] = f.all["said"], text_of("band.song")
        f.all.setdefault("acts", []).append(act)
        for go in range(3):
            path = f.path(name)
            try:
                text, new, did = play(name, body, job, text_of(path), f.now())
            except ValueError as why:
                tally["never"] += go > 0
                if not str(why).startswith("too late"):
                    f.all["claims"][name] = job
                act["not"] = str(why)
                return f"Not played: {why}."
            gone = [line for line in text_of(path).splitlines() if line.startswith(">m") and line not in text]
            with open(f"band.{name}.new", "w") as out:
                out.write(text)
            os.replace(f"band.{name}.new", path)
            tally["again"] += go > 0
            since = seen = time.time()
            # Late is not lost: only what is in neither file for two seconds is written again
            while time.time() - seen < 2 and time.time() - since < 8:
                song = text_of("band.song")
                if all(line in song for line in new) and not any(line in song.splitlines() for line in gone):
                    tally["arrived"] += 1
                    tally["late"] += time.time() - since > 2
                    act["arrived"], f.all["said"] = round(time.time() - since, 2), song
                    if job[0] == "first":
                        f.all["start"] = time.time() + 3
                    return f"Played, {did}."
                if all(line in text_of(path) for line in new):
                    seen = time.time()
                time.sleep(0.1)
            if time.time() - seen < 2:
                break
        tally["never"] += 1
        act["not"] = "never arrived"
        return "Not played: it never arrived in band.song. Is `patina join` running?"


# ---- made-up players

SCALE = ["D", "E", "F", "G", "A", "C"]
STEP = dict(zip("CDEFGAB", (0, 2, 4, 5, 7, 9, 11)))
REACH = {"keys": (60, 81), "bow": (41, 65), "wood": (69, 86), "low": (29, 48)}


def midi(note):
    m = re.search(r"([A-G])([#b]?)(-?\d)", note)
    return 12 * (int(m[3]) + 1) + STEP[m[1]] + {"#": 1, "b": -1, "": 0}[m[2]]


def steps(name):
    """All notes of the scale that this player reaches, from low to high."""
    low, high = REACH[name]
    every = [f"{n}{o}" for o in range(0, 8) for n in "CDEFGA" if n in SCALE]
    return [n for n in every if low <= midi(n) <= high]


def into(name, note):
    """The same note in this player's range, near its middle."""
    mine = [n for n in steps(name) if midi(n) % 12 == midi(note) % 12]
    middle = sum(REACH[name]) / 2
    return min(mine or steps(name), key=lambda n: abs(midi(n) - middle))


def make_up(name, job, lines, now, rng):
    """Something to play: one start, three times, that reaches elsewhere each time."""
    mine = steps(name)
    if job[0] == "finish":
        s = next(s for s in sentences(lines) if [s.who, s.rounds[0]] == job[1:])
        first = [e for e in s.events if e[0] < s.events[0][0] // 4 * 4 + 4]
        way = first[:-1][:2]
        at = first[0][0] % 4
        i = mine.index(into(name, (way or first)[0][2]))
        goal = mine[max(0, min(len(mine) - 1, i + rng.choice([-1, -1, 1, 2, -2, -3])))]
        return (f"R:{at:g} " if at else "") + " ".join([f"{mine[i]}:{e[1]:g}" for e in way] + [goal])
    if job[0] == "last":
        return into(name, {"low": "D2", "bow": "A3", "keys": "F4", "wood": "D5"}[name])
    i = mine.index(into(name, begin_on(name, lines, now)[0]))
    late, way = rng.choice([(0, [1]), (0, [1.5, 0.5]), (2, [0.5, 0.5]), (1, [1]), (0, [0.5, 0.5])])
    out = []
    for reach in rng.choice([(2, 3, 4), (1, 3, 2), (3, 2, 4), (-1, 1, 2), (2, -1, 3), (-1, -2, -3)]):
        goal = mine[max(0, min(len(mine) - 1, i + reach))]
        bar = [f"R:{late}"] * bool(late) + [f"{mine[i]}:{b:g}" for b in way] + [f"{goal}:{4 - late - sum(way):g}"]
        out.append(" ".join(bar))
    return " | ".join(out)


def pretend(name, seed):
    rng = random.Random(f"{seed} {name}")
    while True:
        job, said = listen(name)
        print(said, flush=True)
        if job:
            time.sleep(0 if job[0] == "first" else rng.uniform(5, 15))
            with Folder() as f:
                now = f.now()
            body = make_up(name, job, read(text_of("band.song")), now, rng)
            print(f"> {body}\n{save(name, body)}", flush=True)
        elif "It's over" in said:
            return


def rehearse(seed, slow):
    """A whole band without waiting. The text, and what went wrong."""
    rng, text, now = random.Random(seed), HEAD, None
    claims, passed, busy, late = {}, {}, {}, 0
    while now is None or now < beat(BARS + 1):
        for name in PLAYERS:
            if name in claims and (now is None or now >= busy[name]):
                job = claims.pop(name)
                try:
                    text, _, _ = play(name, make_up(name, job, read(text), now, rng), job, text, now)
                except ValueError as why:
                    if not str(why).startswith("too late"):
                        raise
                    late += 1
                if job[0] == "first":
                    now = -3 / BEAT
            elif name not in claims:
                job = turn(name, read(text), now, claims, passed)
                if job:
                    claims[name] = job
                    tell(name, job, read(text), now)
                    busy[name] = (now or 0) + rng.uniform(*slow) / BEAT
        now = now if now is None else now + 0.25
    return text, late


def quotes(ending, sentence):
    """Does it begin like one of the sentence's bars: the same place in the bar, the same note?"""
    first = lambda evs: (evs[0][0] % 4, midi(evs[0][2]) % 12)
    bars = {}
    for e in sentence.events:
        bars.setdefault(e[0] // 4, []).append(e)
    return first(ending.events) in [first(evs) for evs in bars.values()]


def account(text):
    """What can be counted in a take."""
    lines = read(text)
    said = sentences(lines)
    done = [s for s in said if s.answer]
    begins, given = 0, 0
    for name in PLAYERS:
        own = [s for s in said if s.who == name]
        for a, b in zip(own, own[1:]):
            if a.answer:
                given += 1
                begins += midi(a.answer.events[-1][2]) % 12 == midi(b.events[0][2]) % 12
    # An ending beside its own sentence, and beside all the others of the same take
    own = [quotes(s.answer, s) for s in done]
    other = [quotes(s.answer, o) for s in done for o in said if o is not s]
    full = {bar_at(b / 4) for l in lines for e in l.events for b in range(int(4 * e[0]), int(4 * (e[0] + e[1])))}
    quiet = longest = 0
    for bar in range(1, BARS + 1):
        quiet = 0 if bar in full else quiet + 1
        longest = max(longest, quiet)
    changes = sorted([s.rounds[0] for s in said] + [s.answer.bar for s in done])
    still = max(b - a for a, b in zip([1] + changes, changes + [BACK]))
    rounds = sum(len(s.rounds) for s in done) / max(1, len(done))
    return Thing(sentences=len(said), finished=len(done), quotes=sum(own) / max(1, len(own)),
                 by_chance=sum(other) / max(1, len(other)), rounds=rounds, begins=begins, given=given,
                 silent=longest, still=still, last=sum(l.tag == "last" for l in lines),
                 floors=len({s.answer.who for s in done}))


def main():
    what, *rest = sys.argv[1:] or [""]
    if what == "new":
        with open("band.song", "x") as f:
            f.write(HEAD)
    elif what == "listen" and rest:
        print(listen(rest[0])[1])
    elif what == "play" and len(rest) == 2:
        done = save(*rest)
        print(done)
        if not done.startswith("Not played") or "too late" in done:
            print(listen(rest[0])[1])
    elif what == "pretend" and rest:
        pretend(rest[0], rest[1] if len(rest) > 1 else "1")
    elif what == "account" and rest:
        print(vars(account(text_of(rest[0]))))
        if os.path.exists("band.json"):
            all_ = json.loads(text_of("band.json"))
            print("saves:", all_.get("saves"), "as it was left:", all_.get("said") == text_of(rest[0]))
            for act in all_.get("acts", []):
                print(f"{(act['at'] or 0) * BEAT:6.1f} s  {act['who']:4} thought {act['thought']:5.1f} s  "
                      f"{' '.join(map(str, act['job']))}:  {act['played']}  {act.get('not', '')}")
    elif what == "rehearse":
        many = int(rest[0]) if rest else 1
        for how, slow in (("5 to 12 s", (5, 12)), ("10 to 25 s", (10, 25)), ("25 to 45 s", (25, 45))):
            all_, late = [], 0
            for seed in range(many):
                text, missed = rehearse(seed, slow)
                late += missed
                all_.append(account(text))
                if how.startswith("5"):
                    with open(f"take{seed}.song", "w") as f:
                        f.write(text)
            mean = lambda key: sum(getattr(a, key) for a in all_) / many
            print(f"thinking {how}: sentences {mean('sentences'):.1f}, finished {mean('finished'):.1f}, "
                  f"after {mean('rounds'):.1f} times, endings that quote their sentence {mean('quotes'):.0%} "
                  f"(another one: {mean('by_chance'):.0%}), begun on the given note {sum(a.begins for a in all_)} of "
                  f"{sum(a.given for a in all_)}, who holds the floor {mean('floors'):.1f}, longest without anything "
                  f"new {max(a.still for a in all_)} bars, longest silence {max(a.silent for a in all_)} bars, "
                  f"last chord {mean('last'):.1f}, too late {late}")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()

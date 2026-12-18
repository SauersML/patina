import collections
import random
import re
import sys

MARKS = ':@>'

NOT = set('()[]{}<>|:=,@')

MOST = 400

def letter(c):
    return bool(c) and (not c.isspace()) and (c not in NOT)

def part(c):
    return bool(c) and (not c.isspace()) and (c not in '(){},')

def around(text, i, j=None):
    j = i if j is None else j
    while i and part(text[i - 1]):
        i -= 1
    while j < len(text) and part(text[j]):
        j += 1
    return (i, j)

def once(word):
    late = -1 < word.find('@') < word.find(':') or re.search('>[Rr.]([:@]|$)|[:@>][:@>]', word)
    return all((word.count(c) < 2 for c in MARKS)) and (not late) and (word[-1:] not in tuple(MARKS))

def whole(before, word):
    word = word.split('=')[0]
    if before == ')':
        word = re.sub('^x\\d+', '', word)
        if word[:1] in tuple(MARKS):
            return False
    if not word or word == '|':
        return True
    if '|' in word:
        return False
    rest = re.split('[:@>]', word.strip('[]'))[0] in ('R', 'r', '.')
    if '[' in word or ']' in word:
        note, close, end = word.partition(']')
        if '[' in note[1:] or '[' in end or ']' in end:
            return False
        note = note.lstrip('[')
        return not (':' in note or '@' in note or rest or note[:2] in ('>+', '>-')) and once(note) and (not end or (end[0] in MARKS and once(end)))
    if before == '}':
        return once(word)
    if word[0] in ':@':
        return False
    if word[0] == '>' and re.search('[:@]|^>[+-]', word):
        return False
    return once(word) and (not (rest and '>' in word))

def odd_chord(text, i, j):
    top, end = (text.rfind('\n', 0, i) + 1, text.find('\n', j))
    end = len(text) if end < 0 else end
    o = text.find('[', top, end)
    while 0 <= o < j:
        c = o + 1
        while c < end and text[c] not in '[]':
            c += 1
        if c < end and text[c] == ']':
            to = around(text, c)[1]
            inner, end_ = (text[o + 1:c], text[c + 1:to])
            jumps = '>' in inner and not notes(inner)
            if i < to and ('>' in inner and (jumps or '>' in end_) or (not inner.strip() and end_[:1] in tuple(MARKS))):
                return (o, to)
        o = text.find('[', o + 1, end)
    return None

def broken(text, at):
    i, j = around(text, at)
    word = text[i:j]
    if not word:
        return odd_chord(text, i, j)
    before = text[i - 1:i] if i else ''
    lean = 1 if before and (before in ')}' or word[0] in MARKS) else 0
    behind = 1 if j < len(text) and word[-1] in MARKS else 0
    meet = letter(text[at - 1:at] if at else '') and letter(text[at:at + 1]) and (not steps(text, at, at, ''))
    if meet or not whole(before, word):
        return (i - lean, j + behind)
    return odd_chord(text, i, j)

def words(s):
    out, i = ([], 0)
    while i < len(s):
        j = i + 1
        jump = s[i] == '>' and (i == 0 or not part(s[i - 1]))
        if letter(s[i]) or jump:
            while j < len(s) and letter(s[j]):
                j += 1
        out.append(s[i:j])
        i = j
    return out

def compare(a, b):
    top = 0
    while top < min(len(a), len(b)) and a[top] == b[top]:
        top += 1
    tail = 0
    while tail < min(len(a), len(b)) - top and a[-1 - tail] == b[-1 - tail]:
        tail += 1
    ae, be = (len(a) - tail, len(b) - tail)
    if top == ae or top == be:
        return [] if ae == be else [((top, ae), (top, be))]
    A, B = (a[top:ae], b[top:be])
    n, m = (len(A), len(B))
    far, rounds, found = ({}, [], False)
    get = lambda f, k: f.get(k, 0)
    down = lambda f, d, k: k == -d or (k != d and get(f, k - 1) < get(f, k + 1))
    for d in range(MOST + 1):
        rounds.append(dict(far))
        for k in range(-d, d + 1, 2):
            x = get(far, k + 1) if down(far, d, k) else get(far, k - 1) + 1
            while x < n and x - k < m and (A[x] == B[x - k]):
                x += 1
            far[k] = x
            if x >= n and x - k >= m:
                found = True
                break
        if found:
            break
    if not found:
        return [((top, ae), (top, be))]
    out, x, y = ([], n, m)
    for d in range(len(rounds) - 1, 0, -1):
        f, k = (rounds[d], x - y)
        new = down(f, d, k)
        x = get(f, k + 1) if new else get(f, k - 1)
        y = x - k - 1 if new else x - k + 1
        fa, fb = (top + x, top + y)
        ta, tb = (fa + (not new), fb + new)
        if out and (out[-1][0][0], out[-1][1][0]) == (ta, tb):
            out[-1] = ((fa, out[-1][0][1]), (fb, out[-1][1][1]))
        else:
            out.append(((fa, ta), (fb, tb)))
    return out[::-1]

def trimmed(at, old, new):
    t = 0
    while t < min(len(old), len(new)) and old[t] == new[t]:
        t += 1
    old, new = (old[t:], new[t:])
    e = 0
    while e < min(len(old), len(new)) and old[-1 - e] == new[-1 - e]:
        e += 1
    return (at + t, at + t + len(old) - e, new[:len(new) - e])

def lines(s):
    return s.splitlines(True)

def size(c):
    return c[1] - c[0] + len(c[2])

def steps(text, s, e, new):
    i, j = (s, e)
    while i and letter(text[i - 1]):
        i -= 1
    while j < len(text) and letter(text[j]):
        j += 1
    row = text[i:j]
    return e - s == len(new) and i > 0 and (text[i - 1] == '=') and (any((c in 'xXoO' for c in row)) or '..' in row) and all((c in "xXoO.'123456789" for c in row + new))

def by_words(at, old, new):
    a, b = (words(old), words(new))
    found = []
    for x, y in compare(a, b):
        start = sum(map(len, a[:x[0]]))
        was, now = (''.join(a[x[0]:x[1]]), ''.join(b[y[0]:y[1]]))
        if steps(old, start, start + len(was), now):
            found += [(at + start + i, at + start + i + 1, q) for i, (p, q) in enumerate(zip(was, now)) if p != q]
        else:
            found.append(trimmed(at + start, was, now))
    return found

def in_a_line(at, old, new):
    found = by_words(at, old, new)
    if 2 * sum(map(size, found)) > len(old) + len(new):
        found = [trimmed(at, old, new)]
    return found

def in_order(line):
    return sorted((w for w in words(line) if letter(w[0])))

def paired(a, b):
    if len(a) == len(b):
        return [(i, i) for i in range(len(a))]
    p, q = ([in_order(s) for s in a], [in_order(s) for s in b])

    def alike(i, j):
        i, j, n, both = (p[i], q[j], 0, len(p[i]) + len(q[j]))
        x = y = 0
        while x < len(i) and y < len(j):
            if i[x] < j[y]:
                x += 1
            elif i[x] > j[y]:
                y += 1
            else:
                x, y, n = (x + 1, y + 1, n + 1)
        return 2000 * n // both if n and 6 * n >= both else 0
    most = [[0] * (len(b) + 1) for _ in range(len(a) + 1)]
    for i in reversed(range(len(a))):
        for j in reversed(range(len(b))):
            here = alike(i, j)
            most[i][j] = max(here + most[i + 1][j + 1] if here else 0, most[i + 1][j], most[i][j + 1])
    i = j = 0
    out = []
    while i < len(a) and j < len(b):
        here = alike(i, j)
        if here and most[i][j] == here + most[i + 1][j + 1]:
            out.append((i, j))
            i, j = (i + 1, j + 1)
        elif most[i][j] == most[i + 1][j]:
            i += 1
        else:
            j += 1
    return out

def differences(old, new):
    a, b = (lines(old), lines(new))
    out, at, line = ([], 0, 0)
    for x, y in compare(a, b):
        at += sum(map(len, a[line:x[0]]))
        line = x[1]
        i, j = (x[0], y[0])
        for p, q, both in [(x[0] + p, y[0] + q, True) for p, q in paired(a[x[0]:x[1]], b[y[0]:y[1]])] + [(x[1], y[1], False)]:
            if i < p or j < q:
                gone = ''.join(a[i:p])
                out.append(trimmed(at, gone, ''.join(b[j:q])))
                at += len(gone)
            if both:
                out += in_a_line(at, a[p], b[q])
                at += len(a[p])
            i, j = (p + 1, q + 1)
    return out

def whole_lines(s, before, after):
    br = lambda c: c is None or c == '\n'
    return br(before) and s.endswith('\n') or (br(after) and s.startswith('\n')) or (before is None and after is None)

def growth(text, s, e, new):
    before, old, after = (text[:s], text[s:e], text[e:])
    if steps(text, s, e, new):
        return (0, 0)
    first = lambda q: (q or after)[:1]
    last = lambda q: (q or before)[-1:]
    left = right = 0
    if letter(last('')) and (letter(first(old)) or letter(first(new))):
        i = len(before)
        while i and letter(before[i - 1]):
            i -= 1
        left = len(before) - i
    if letter(first('')) and (letter(last(old)) or letter(last(new))):
        while right < len(after) and letter(after[right]):
            right += 1
    if new[:1] in tuple(MARKS) and part(before[-1:]) and (left == 0):
        if not old and right == 0:
            return (0, 0)
        if old[:1] not in tuple(MARKS):
            return (len(before) - around(text, s)[0], right)
    if left + right or (old and new) or whole_lines(old or new, before[-1:] or None, after[:1] or None):
        return (left, right)
    l, f = (before[-1:], after[:1])
    blank = lambda c: c in (' ', '\t')
    if blank(l) and (not blank(f)):
        return (1, 0)
    if f and (not letter(f)):
        return (0, 1)
    if l and (not letter(l)):
        return (1, 0)
    return (0, 1) if f else (1, 0) if l else (0, 0)

def opens(s, a='[', b=']'):
    return s.count(a) - s.count(b)

def put(text, al):
    out, at = ('', 0)
    for s, e, n in al:
        out += text[at:s] + n
        at = e
    return out + text[at:]

def overhang(then, s, e):
    over = under = 0
    for at in (s, e):
        w = broken(then, at)
        if w and w[0] < e and (s < w[1]):
            over, under = (max(over, s - w[0]), max(under, w[1] - e))
    return (over, under)

def changes(text, splices):
    al = []
    for at, old, new in splices:
        assert text[at:at + len(old)] == old
        al += [(at + s, at + e, n) for s, e, n in differences(old, new)]
    then = put(text, al)
    i = 0
    while i < len(al):
        s, e, new = al[i]
        left, right = growth(text, s, e, new)
        a, b = (s - left, e + right)
        last = al[i - 1][1] if i else 0
        nxt = al[i + 1][0] if i + 1 < len(al) else len(text)
        if a >= last and b <= nxt and (not broken(text, a)) and (not broken(text, b)):
            start = s + sum((len(n) - (q - p) for p, q, n in al[:i])) - left
            over, under = overhang(then, start, start + left + len(new) + right)
            a -= min(over, a - last)
            b += min(max(under, glide(text, a, s, e, b, new)), nxt - b)

        def meet(at, other):
            return not text[:at].endswith('\n') or other[0] == other[1] or a == b
        if i and (a < last or (a == last and meet(last, al[i - 1]))):
            i -= 1
        elif i + 1 < len(al) and (b > nxt or (b == nxt and meet(nxt, al[i + 1])) or (opens(new) != opens(text[s:e]) and '\n' not in text[e:nxt])):
            pass
        elif (a, b) != (s, e):
            al[i] = (a, b, text[a:s] + new + text[e:b])
            continue
        else:
            i += 1
            continue
        p, q = (al[i], al.pop(i + 1))
        al[i] = (p[0], q[1], p[2] + text[p[1]:q[0]] + q[2])
    return [c for c in al if text[c[0]:c[1]] != c[2]]

def glide(text, a, s, e, b, new):
    old, new, rest = (text[a:b], text[a:s] + new + text[e:b], text[b:])
    if old.endswith('>') != new.endswith('>') and letter(rest[:1]):
        return next((k for k, c in enumerate(rest) if not letter(c)), len(rest))
    before = lambda x: x[-1:] or text[a - 1:a]
    if rest[:1] == '>' and part(before(old)) != part(before(new)):
        return around(text, b)[1] - b
    return 0

def became(old, new, at, own=False):
    a, b = (lines(old), lines(new))
    i = old[:at].count('\n')
    ln = lambda w: sum(map(len, w))
    j = None
    for x, y in compare(a, b):
        if i < x[1]:
            if i < x[0]:
                j = y[0] - (x[0] - i)
                break
            hit = next(((p, q) for p, q in paired(a[x[0]:x[1]], b[y[0]:y[1]]) if x[0] + p >= i), None)
            if hit is None:
                return (ln(b[:y[1]]), ln(b[:y[1]]), False)
            if x[0] + hit[0] > i:
                return (ln(b[:y[0] + hit[1]]), ln(b[:y[0] + hit[1]]), False)
            j = y[0] + hit[1]
            break
    if j is None:
        j = len(b) - (len(a) - i)
    start = ln(b[:j])
    s, e, sure = word_became(a[i], b[j], at - ln(a[:i]), own)
    return (start + s, start + e, sure)

def alike(a, i, b, j):
    role = lambda w, k: w[k - 1] if k and w[k - 1] in ':@>)' else ''
    return a[i] == b[j] or (letter(a[i][0]) and letter(b[j][0]) and (role(a, i) == role(b, j)))

def word_became(old, new, at, own):
    a, b = (words(old), words(new))
    ln = lambda w: sum(map(len, w))
    i = start = 0
    while start + len(a[i]) <= at:
        start += len(a[i])
        i += 1
    j = None
    for x, y in compare(a, b):
        if i < x[1]:
            if i < x[0]:
                j = y[0] - (x[0] - i)
            elif x[1] - x[0] == y[1] - y[0] and alike(a, i, b, y[0] + i - x[0]):
                j = y[0] + i - x[0]
            else:
                return note_became(old, new, start) or (ln(b[:y[0]]), ln(b[:y[1]]), False)
            break
    if j is None:
        j = len(b) - (len(a) - i)
    frm = ln(b[:j])
    if opens(''.join(b[:j])) > opens(''.join(a[:i])):
        o = max((k for k in range(j) if b[k] == '['), default=j)
        c = next((k for k in range(j, len(b)) if b[k] == ']'), j)
        came = [y for _, y in compare(a, b)]
        stayed = lambda k: k != j and letter(b[k][0]) and (not any((p <= k < q for p, q in came)))
        if not own or (c != j and (not any(map(stayed, range(o, c))))):
            return (ln(b[:o]), ln(b[:c + 1]), letter(a[i][0]))
    if steps(old, start, start + len(a[i]), a[i]):
        step = frm + at - start
        return (step, step + 1, True) if steps(old, start, start + len(a[i]), b[j]) else (frm, frm + len(b[j]), False)
    return (frm, frm + len(b[j]), True)

def parts(line):
    out, i = ([], 0)
    while i < len(line):
        j = max(around(line, i)[1], i + 1)
        if part(line[i]) and (not line[:i].endswith(')')):
            out.append((i, j))
        i = j
    return out

def ends(word):
    out, i = ({}, next((i for i, c in enumerate(word) if c in MARKS), len(word)))
    head = i
    while i < len(word):
        j = next((k for k in range(i + 1, len(word)) if word[k] in MARKS), len(word))
        out[word[i]] = (i, j)
        i = j
    return (head, out)

def ends_behind(word):
    start = word.rfind(']') + 1
    head, own = ends(word[start:])
    return (start + head, {c: (p + start, q + start) for c, (p, q) in own.items()})

def is_note(word):
    return (letter(word[0]) or word[0] in '[]') and '=' not in word and whole('', word)

def note_became(old, new, at):
    a, b = (parts(old), parts(new))
    t = next((k for k, (i, j) in enumerate(a) if i <= at < j), None)
    if t is None:
        return None
    say = lambda s, w: [s[i:j] for i, j in w]
    for x, y in compare(say(old, a), say(new, b)):
        if x[0] <= t < x[1] and x[1] - x[0] == y[1] - y[0]:
            (i, j), (k, l) = (a[t], b[y[0] + t - x[0]])
            if not is_note(old[i:j]) or not is_note(new[k:l]):
                return None
            head, was = ends(old[i:j])
            to, now = ends(new[k:l])
            if at - i < head:
                return (k, k + to, True)
            mark = next((c for c, (p, q) in was.items() if p <= at - i < q))
            if mark not in now:
                return (l, l, False)
            p, q = now[mark]
            return (k + p, k + p + 1, True) if old[at] == mark else (k + p + 1, k + q, True)
    return None

def notes(s):
    return any((is_note(s[i:j]) for i, j in parts(s)))

def core(old, new):
    a, b = (words(old), words(new))
    t = 0
    while t < min(len(a), len(b)) and a[t] == b[t]:
        t += 1
    e = 0
    while e < min(len(a), len(b)) - t and a[-1 - e] == b[-1 - e]:
        e += 1
    if e and letter(a[-e][0]) and ((a[:len(a) - e][-1:] == ['>']) != (b[:len(b) - e][-1:] == ['>'])):
        e -= 1
    s = sum(map(len, a[:t]))
    return (s, s + sum(map(len, a[t:len(a) - e])), ''.join(b[t:len(b) - e]))

def new_ends(text, e, old, new):
    i, j = around(text, e)
    now = text[i:j]
    if not (now and is_note(now)):
        return None
    head, have = ends_behind(now)
    was, want = (ends_behind(old)[1], ends_behind(new)[1])
    out = []
    for c in '>:@':
        mine = new[slice(*want[c])] if c in want else ''
        if mine == (old[slice(*was[c])] if c in was else ''):
            continue
        if c in have:
            p, q = have[c]
        else:
            p = q = {'>': head, ':': have['@'][0] if '@' in have else len(now), '@': len(now)}[c]
        out.append((i + p, i + q, mine))
    out.sort(key=lambda x: x[:2])
    word = put(now, [(p - i, q - i, n) for p, q, n in out])
    return (out, j) if is_note(word) else None

def on_lines(text, at, new):
    places = [at]
    for i in range(at, len(text)):
        if text[i] == '\n':
            places += [i, i + 1]
    for k in places + [len(text)]:
        if whole_lines(new, text[k - 1] if k else None, text[k] if k < len(text) else None):
            return (k, new)
    return (len(text), '\n' + new.removesuffix('\n'))

def beside(text, s, e, new, glides=False):
    tight = lambda c: part(c) and c not in '[]|'
    then = lambda: text[:s] + new + text[e:]
    if s == e and s and tight(text[s - 1]) and tight(text[s:s + 1]) and (not all(map(part, new))):
        return None
    if not new and text[s:e].endswith('>') and (text[e:e + 1] in ('+', '-')):
        return None
    jump = text[e:e + 1] == '>' and (not part(text[e - 1:e] if e else ''))
    if new[:1] == '>' and glides:
        if not s or not part(text[s - 1]):
            return None
    elif new[:1] == '>' and s and part(text[s - 1]) and (text[s:e][:1] not in tuple(MARKS)):
        new = ' ' + new
    elif new and s and part(text[s - 1]) and part(new[0]) and broken(then(), s) and (text[s - 1] == ']' or not broken(text, s)):
        if new[0] in MARKS:
            return None
        new = ' ' + new
    if jump:
        if part((text[:s] + new)[-1:]):
            new += ' '
    elif s < e and part(text[e - 1]) and (text[e:e + 1] in tuple(MARKS)) and (not part(new[-1:])):
        e = around(text, e)[1]
    elif part(text[e:e + 1]) and broken(then(), s + len(new)) and (text[e] == '[' or not broken(text, e)):
        if text[e] in MARKS:
            e = around(text, e)[1]
        elif new and new[-1] in MARKS:
            return None
        elif new:
            new += ' '
    return (s, e, new)

def closes(line):
    open_, bent, before, pairs, pitches, stays = ([], False, ' ', True, True, True)
    for i, c in enumerate(line):
        chord = ']' in open_
        rest = re.match('[Rr.](?![^\\s()\\[\\]{}<>|:=,@])', line[i:]) and (before.isspace() or before in '()[]{}<>|:=,@')
        if chord and (c in ':@|' or rest):
            pitches = False
        if chord and c == '>' and (before in ' [('):
            stays = False
        if c in '([':
            pairs &= not (c == '[' and chord)
            open_.append(')]'['(['.index(c)])
            bent &= chord
        elif c in ')]':
            if c == ']' and bent and ('>' in line[i:around(line, i)[1]]):
                pitches = False
            if not open_ or open_.pop() != c:
                pairs = False
        bent |= chord and c == '>'
        before = c
    return (pairs and (not open_), pitches, stays)

def fits(text, splices, closed=True):
    new = put(text, splices)
    if closed and any((sum((opens(n, *p) - opens(text[s:e], *p) for s, e, n in splices)) for p in ('()', '[]'))):
        return False
    shift = 0
    for s, e, n in splices:
        a, b = (s + shift, s + shift + len(n))
        if not (broken(text, s) or broken(text, e)):
            for at in (a, b):
                w = broken(new, at)
                if w and (w[0] < a or w[1] > b):
                    return False
        line = lambda t, p, q: t[t.rfind('\n', 0, p) + 1:t.find('\n', q) + 1 or len(t)]
        if closed and any((p and (not q) for p, q in zip(closes(line(text, s, e)), closes(line(new, a, b))))):
            return False
        shift += len(n) - (e - s)
    return True

def jumps_at(s, i):
    return not (i and part(s[i - 1]))

def target(s, i):
    j = i + 1
    while j < len(s) and letter(s[j]):
        j += 1
    return s[i:j]

def keeps(text, out, own):
    new, shift, done = put(text, out), 0, 0
    for s, e, n in out + [(len(text), len(text), '')]:
        if any(text[i] == '>' and jumps_at(text, i) != jumps_at(new, i + shift) for i in range(done, s)):
            return False
        at = range(s + shift, s + shift + len(n))
        if any(new[i] == '>' and jumps_at(new, i) and target(new, i) not in own for i in at):
            return False
        shift += len(n) - (e - s)
        done = e
    return True

class Edit:

    def __init__(self, by, pieces):
        self.by, self.pieces = (by, pieces)

class Page:

    def __init__(self, text):
        self.all = [[c, 0, i, None] for i, c in enumerate(text)]
        self.edits = {0: None}
        self.stands = {}
        self.brings = {0: text}
        self.spans = {0: [(0, len(text))]}

    def text(self):
        return ''.join((c[0] for c in self.all if c[3] is None))

    def edit(self, by, changes_):
        now = [c for c in self.all if c[3] is None]
        pieces = []
        for s, e, new in changes_:
            if s < e:
                old = ('these', [(c[1], c[2]) for c in now[s:e]])
            else:
                old = ('between', (now[s - 1][1], now[s - 1][2]) if s else None, (now[s][1], now[s][2]) if s < len(now) else None)
            pieces.append((old, new))
        return Edit(by, pieces)

    def find(self, i):
        return next((k for k, c in enumerate(self.all) if (c[1], c[2]) == i))

    def word(self, k):
        near = []
        for c in reversed(self.all[:k]):
            if c[3] is None:
                near.append(c)
                if c[0] == '\n':
                    break
        near.reverse()
        at = len(near)
        for c in self.all[k:]:
            if c[3] is None:
                near.append(c)
                if c[0] == '\n':
                    break
        w = broken(''.join((c[0] for c in near)), at)
        return [c[1] for c in near[w[0]:w[1]]] if w else None

    def apply(self, edit):
        by, plan, brought = (edit.by, [], 0)
        self.edits[by] = edit
        self.brings[by] = ''.join((new for _, new in edit.pieces))
        self.spans[by] = []
        for old, new in edit.pieces:
            self.spans[by].append((brought, brought + len(new)))
            brought += len(new)
        for p, (old, new) in enumerate(edit.pieces):
            if old[0] == 'these':
                at = [self.find(i) for i in old[1]]
                own = set(at)
                for k in range(at[0], at[-1] + 1):
                    if k in own and self.all[k][3] is not None:
                        return (p, 'changed')
                    if k not in own and self.all[k][3] is None:
                        return (p, 'split')
                plan.append((at, at[-1] + 1, at[0]))
            else:
                for i, behind in ((old[1], True), (old[2], False)):
                    k = None if i is None else self.find(i)
                    if k is not None and self.all[k][3] is not None:
                        continue
                    point = (0 if k is None else k + 1) if behind else len(self.all) if k is None else k
                    left = next((c[0] for c in reversed(self.all[:point]) if c[3] is None), None)
                    right = next((c[0] for c in self.all[point:] if c[3] is None), None)
                    if self.is_behind(old, new) or whole_lines(new, left, right):
                        break
                else:
                    return (p, 'between')
                plan.append(([], point, point))
        was = [(self.word(first) or self.loose(first), self.word(point) or self.loose(point)) for _, point, first in plan]
        before = [list(c) for c in self.all]
        out, done, ends = ([], 0, [])
        for (at, point, _), (_, new), (a, b) in zip(plan, edit.pieces, self.spans[by]):
            for k in at:
                self.all[k][3] = by
            out += self.all[done:point]
            start = len(out)
            out += [[c, by, a + i, None] for i, c in enumerate(new)]
            ends.append((start, len(out)))
            done = point
        self.all = out + self.all[done:]
        for p, (pair, old) in enumerate(zip(ends, was)):
            for k, was_broken in zip(pair, old):
                makers = self.word(k)
                if makers and len(set(makers)) > 1 and any((m != by for m in makers)) and (was_broken is None):
                    self.all = before
                    return (p, 'torn')
                loose = self.loose(k)
                if loose and any((m != by for m in loose)) and (was_broken is None):
                    self.all = before
                    return (p, 'loose')
        self.stands[by] = True
        return None

    def glued(self, i):
        by, k = i
        for j, (p, q) in enumerate(self.spans[by]):
            if p < k < q:
                return (by, k - 1)
            if p == k < q and by:
                old, new = self.edits[by].pieces[j]
                if old[0] == 'these':
                    return self.glued(old[1][0]) if self.say(old[1][:1]) in MARKS else None
                return old[1] if self.is_behind(old, new) else None
        return None

    def is_behind(self, old, new):
        return old[0] == 'between' and new[:1] in tuple(MARKS) and (old[1] is not None) and part(self.say([old[1]]))

    def loose(self, k):
        right = next((c for c in self.all[k:] if c[3] is None), None)
        left = next((c for c in reversed(self.all[:k]) if c[3] is None), None)
        if not right or right[0] != '>':
            return None
        note = self.glued((right[1], right[2]))
        note = note if note is not None and part(self.say([note])) else None
        if (note is not None) == bool(left and part(left[0])):
            return None
        gone = self.all[self.find(note)][3] if note is not None else None
        return (right[1], gone if gone is not None else left[1] if left else right[1])

    def replaced(self, i):
        c = self.all[self.find(i)]
        if c[3] is None:
            return None
        for (old, new), (a, b) in zip(self.edits[c[3]].pieces, self.spans[c[3]]):
            if old[0] == 'these' and i in old[1]:
                return (old[1], [(c[3], k) for k in range(a, b)])

    def say(self, ids):
        return ''.join((self.brings[by][k] for by, k in ids))

    def edge(self, i, end, own=False):
        sure = True
        while True:
            k = self.find(i)
            before = sum((c[3] is None for c in self.all[:k]))
            both = self.replaced(i)
            if both is None:
                return (before + end, sure)
            was, now = both
            if not now:
                return (before, False)
            s, e, ok = became(self.say(was), self.say(now), was.index(i), own)
            sure &= ok
            to = max(e - 1, 0) if end else s
            if s == e:
                end = s == len(now)
                to = s - end
            i = now[to]

    def place(self, ids, own=False):
        ids = list(ids)
        while True:
            s, a = self.edge(ids[0], False, own)
            e, b = self.edge(ids[-1], True, own)
            both = self.replaced(ids[0])
            if a and b or both is None or both[0] != ids or (not both[1]) or (notes(self.say(ids)) > notes(self.say(both[1]))):
                return (s, max(s, e), a and b)
            ids = both[1]

    def next(self, i, way):
        by, k = i
        return (by, k + way) if any((p <= k < q and p <= k + way < q for p, q in self.spans[by])) else None

    def between(self, first, last):
        text = self.text()
        (by, k), (by2, k2) = (first, last)
        left, right = (self.next(first, -1), self.next(last, 1))
        if not left or not right:
            return (0, 0, False)
        s, a = self.edge(left, True)
        e, b = self.edge(right, False)
        if part(text[s - 1:s]):
            s = around(text, s)[1]
        if not (a and b and (s <= e)) or '\n' in text[s:e]:
            return (0, 0, False)
        if not self.brings[by][k].isspace():
            s = e - len(text[s:e].lstrip())
        if not self.brings[by2][k2].isspace():
            e = s + len(text[s:e].rstrip())
        return (s, e, True)

    def note(self, ids, a, b, new):
        by, k = ids[0]
        low = next((p for p, q in self.spans[by] if p <= k < q))
        left = around(self.brings[by][low:k + 1], k - low)[0] + low if part(self.brings[by][k]) or a == 0 else k
        by2, k2 = ids[-1]
        high = next((q for p, q in self.spans[by2] if p <= k2 < q))
        right = around(self.brings[by2][:high], k2 + 1)[1]
        all_ = [(by, i) for i in range(left, k)] + ids + [(by2, i) for i in range(k2 + 1, right)]
        old = self.say(all_)
        a, b = (a + k - left, b + k - left)
        then = old[:a] + new + old[b:]
        i, j = around(old, a)
        l = around(then, a)[1]
        if i == a or (b > j and l > a + len(new)) or old[i:j] == then[i:l] or (not (is_note(old[i:j]) and is_note(then[i:l]))) or (ends_behind(old[i:j])[0] > a - i):
            return None
        if old[i:i + ends_behind(old[i:j])[0]] != then[i:i + ends_behind(then[i:l])[0]]:
            return None
        more = then[l:max(l, a + len(new))]
        return (all_[i], old[i:j], then[i:l], all_[j:max(b, j)], more)

    def says(self, old, new):
        text = self.text()
        if old[0] == 'these':
            s, e, _ = self.place(old[1])
            return (s, e) if text[s:e] == new else None
        a = self.place([old[1]])[1] if old[1] else 0
        b = self.place([old[2]])[0] if old[2] else len(text)
        there = text[a:b] if a <= b else ''
        k = there.find(new)
        while k >= 0:
            if there == new or (new.endswith('\n') and (k == 0 or there[k - 1] == '\n')):
                return (a + k, a + k + len(new))
            k = there.find(new, k + 1)
        return None

    def puts(self, edit):
        text = self.text()
        there = [self.says(old, new) for old, new in edit.pieces]
        turn = [tuple((opens(new, *p) - opens(self.say(old[1]) if old[0] == 'these' else '', *p) for p in ('()', '[]'))) for old, new in edit.pieces]
        if any((sum((t[k] for t, h in zip(turn, there) if h)) for k in (0, 1))):
            there = [None if t != (0, 0) else h for t, h in zip(turn, there)]
        out = []
        for (old, new), h in zip(edit.pieces, there):
            if self.is_behind(old, new) and (not h):
                old, new = (('these', [old[1]]), self.say([old[1]]) + new)
            ids = old[1]
            if old[0] == 'these':
                a, b, mine = core(self.say(ids), new)
                note = self.note(ids, a, b, mine)
                if note:
                    first, was, now, ids, new = note
                    _, e, sure = self.place([first], True)
                    found = new_ends(text, e, was, now) if sure else None
                    if not found:
                        return None
                    out += found[0]
                    if not ids:
                        if new:
                            out.append(beside(text, found[1], found[1], new))
                            if out[-1] is None:
                                return None
                        continue
                    a, b, mine = core(self.say(ids), new)
                    h = None
                    if a == b and (not mine):
                        continue
            if h:
                out.append((h[0], h[1], new))
                continue
            if old[0] == 'between':
                s = self.place([old[1]])[1] if old[1] else self.place([old[2]])[0] if old[2] else 0
                s, new = on_lines(text, s, new)
                out.append(beside(text, s, s, new))
                if out[-1] is None:
                    return None
                continue
            new = mine
            if a < b:
                s, e, sure = self.place(ids[a:b], True)
                if opens(text[s:e]) != opens(self.say(ids[a:b])):
                    s, e, sure = self.place(ids[a:b])
                if not sure:
                    s, e, sure = self.between(ids[a], ids[b - 1])
                    if sure and (not notes(text[s:e])):
                        if new:
                            return None
                        continue
            else:
                left = ids[a - 1] if a else None
                right = ids[a] if a < len(ids) else None
                for near, end in ((left, True), (right, False), (left or self.next(ids[0], -1), True), (right or self.next(ids[-1], 1), False)):
                    s, sure = self.edge(near, end) if near else (0, False)
                    if sure:
                        break
                if sure and near not in ids and end:
                    s = around(text, s)[1] if part(text[s - 1:s]) else s
                e = s
            if not sure:
                return None
            near = ids[a - 1] if a else self.next(ids[0], -1)
            mark = lambda c: c in tuple(MARKS)
            before = self.say([near]) if near else ''
            if mark(before) and (not mark(text[s - 1:s])) or (s < e and mark(text[s - 1:s]) and (not mark(before))):
                return None
            out.append(beside(text, s, e, new, part(before)))
            if out[-1] is None:
                return None
        if any((p[1] > q[0] for p, q in zip(out, out[1:]))):
            return None
        if not fits(text, out, all((sum((t[k] for t in turn)) == 0 for k in (0, 1)))):
            return None
        own = {target(self.brings[edit.by][:q], k) for p, q in self.spans_of(edit) for k in range(p, q)
               if self.brings[edit.by][k] == '>' and self.is_jump((edit.by, k))}
        return out if keeps(text, out, own) else None

    def spans_of(self, edit):
        at, out = 0, []
        for _, new in edit.pieces:
            out.append((at, at + len(new)))
            at += len(new)
        return out

    def is_jump(self, i):
        note = self.glued(i)
        return note is None or not part(self.say([note]))

def two(text, a, b):
    page = Page(text)
    ea = page.edit(1, changes(text, [(0, text, a)]))
    eb = page.edit(2, changes(text, [(0, text, b)]))
    assert page.apply(ea) is None and page.text() == a, (text, a, page.text())
    alone = Page(text)
    assert alone.apply(alone.edit(2, changes(text, [(0, text, b)]))) is None and alone.text() == b, (text, b, alone.text())
    return (page, page.apply(eb), eb)

def again(page, edit):
    out = page.puts(edit)
    if out is None:
        return None
    text = page.text()
    changed = changes(text, [(s, text[s:e], n) for s, e, n in out])
    assert put(text, changed) == put(text, out)
    made = page.edit(3, changed)
    why = page.apply(made)
    assert why is None, (text, out, why)
    return page.text()

NUM = '-?\\d+(\\.\\d+)?'

P = '([A-Ga-g][#b]?-?\\d|\\d+)'

def groups(s):
    n = 0
    while '(' in s:
        o = s.rfind('(')
        n += 1
        c = s.find(')', o)
        if c < 0 or n > 64:
            return None
        rest, times = (s[c + 1:], 1)
        if rest.startswith('x'):
            d = re.match('\\d*', rest[1:])[0]
            if not d or not 0 < int(d) <= 256:
                return None
            times, rest = (int(d), rest[1 + len(d):])
        s = s[:o] + (' ' + s[o + 1:c].strip()) * times + ' ' + rest
    return s

def token(t):
    if t == '|':
        return True
    if t[0] == '>':
        return re.fullmatch('\\d+(\\.\\d+)?', t[1:]) is not None
    m = re.fullmatch(f'(?P<head>.*?)(?P<ends>([:@>][^:@>\\]]*)*)', t) if t[0] != '[' else re.fullmatch('(?P<head>\\[[^\\]\\[]*\\])(?P<ends>.*)', t)
    if not m:
        return False
    ends = re.findall('[:@>][^:@>]*', m['ends'])
    if ''.join(ends) != m['ends']:
        return False
    kinds = ''.join((e[0] for e in ends))
    if kinds not in ('', ':', '@', ':@', '>', '>:', '>@', '>:@', ':>', '@>', ':@>', ':>@'):
        return False
    for e in ends:
        if e[0] in ':@' and (not re.fullmatch(NUM, e[1:])):
            return False
        if e[0] == '>' and (not re.fullmatch(f'{P}|[+-]\\d+(\\.\\d+)?', e[1:])):
            return False
        if e[0] == ':' and float(e[1:]) <= 0:
            return False
    head = m['head']
    if head in ('R', 'r', '.'):
        return '>' not in kinds
    if head[:1] == '[':
        notes = head[1:-1].split()
        if not [n for n in notes if n[0] != '>'] and (kinds or notes):
            return False
        bent = [n for n in notes if '>' in n]
        return all((re.fullmatch(f'(?:{P}(?!$)|{P}$|(?=>))(>({P}|[+-]\\d+(\\.\\d+)?))?', n) for n in notes)) and (not (bent and '>' in kinds))
    return re.fullmatch(P, head) is not None

def reads(line):
    s = groups(line)
    if s is None:
        return False
    out, now, depth = ([], '', 0)
    for c in s:
        if c.isspace() and depth == 0:
            out += [now] if now else []
            now = ''
            continue
        now += c
        depth += (c == '[') - (c == ']')
        if depth < 0:
            return False
    return depth == 0 and all(map(token, out + ([now] if now else [])))

WAYS = ['E2:1', 'C2:2', 'C2', 'C2:1@0.6', 'E2:0.5@0.6', 'R:1', 'R', '[C2 E2]:1', 'C2>G2:1', 'C2:1 D2:1', 'D2:1 C2:1', '(C2:1)x2', '|', '>8', '']

PITCH = ['E2', 'A2', 'G2', 'C4', 'F#3']

END = ['', '', '', ':0.5', ':1', ':2', '@0.6', ':0.5@0.6']

def item(r):
    p, q, e = (r.choice(PITCH), r.choice(PITCH), r.choice(END))
    k = r.randrange(12)
    if k == 0:
        return f'[{p} {q}]{e}'
    if k == 1:
        return f"{p}>{r.choice([q, '-12', '7'])}{e}"
    return {2: '|', 3: r.choice(['>8', '>4']), 4: r.choice(['R', 'R:1', 'R:0.5'])}.get(k, p + e)

def pairs(n, seed):
    r = random.Random(seed)
    for _ in range(n):
        words = []
        for _ in range(1 + r.randrange(8)):
            words.append(item(r))
            words += [''] if r.randrange(5) == 0 else []
        made = []
        for n in (0, 1, 1):
            w = list(words)
            for _ in range(n * (1 + r.randrange(3))):
                i, j = sorted((r.randrange(len(w)), r.randrange(len(w))))
                k = r.randrange(11)
                if k < 2:
                    w[i] = item(r)
                elif k == 2:
                    if len(w) > 1:
                        del w[i]
                elif k == 3:
                    w.insert(i, item(r))
                elif k == 4:
                    w.insert(i + 1, item(r))
                elif k < 7:
                    w[i] = '(['[k - 5] + w[i]
                    w[j] += [')x2', ']'][k - 5]
                elif k == 7:
                    w[i] = re.split('[:@]', w[i])[0]
                elif k == 8:
                    w[i] += r.choice(END)
                elif k == 9:
                    w.insert(i, '')
                else:
                    w[i] = w[i].replace(r.choice(PITCH), r.choice(PITCH), 1)
            made.append(' '.join(w) + '\n')
        if made[0] not in made[1:] and all(map(reads, made)):
            yield made

def arrows(line):
    return {(bool(m[1]), m[2]) for m in re.finditer('([^\\s(){},])?(>[^\\s(){},:@>\\]]*)', line)}

def lost(text, a, b, end):
    was, mine, want, got = [collections.Counter((bool(m[1]), m[2]) for m in re.finditer('([^\\s(){},])?(>[^\\s(){},:@>\\]]*)', s)) for s in (text, a, b, end)]
    return any(got[k] < want[k] - was[k] or mine[k] == was[k] and got[k] != want[k] for k in {**was, **want, **got})

HEAD = "bpm 120\ntrack lead\nC5\ntrack bass\n"


usual = item

def hard(r):
    k = r.randrange(6)
    if k == 0:
        return r.choice(['>8', '>4'])
    if k > 1:
        return usual(r)
    a = [r.choice(PITCH + ['>4', '>8', 'C4>G2', 'E2>7']) for _ in range(1 + r.randrange(3))]
    return '[' + r.choice(['', '', ' ']) + ' '.join(a) + r.choice(['', '', ' ']) + ']' + r.choice(END + ['>G2'])

def make(path, n, seed):
    global item
    item = usual if seed % 2 else hard
    with open(path, "w") as out:
        for made in pairs(n, seed):
            out.write("\t".join(x[:-1] for x in made) + "\n")


def against(path):
    count, wrong, odd = collections.Counter(), [], []
    with open(path) as given, open(path.replace(".pairs", ".made")) as made:
        given, made = given.read().split("\n")[:-1], made.read().split("\n")[:-1]
    if len(given) != len(made):
        sys.exit("DID NOT RUN: %d pairs, %d answers" % (len(given), len(made)))
    for line, got in zip(given, made):
        text, a, b = [HEAD + x + "\n" for x in line.split("\t")]
        page, why, edit = two(text, a, b)
        now = page.text()
        then = again(page, edit) if why else HEAD + "\n"
        mine = ["0" if why else "1", now[len(HEAD):-1], "NOWHERE" if then is None else then[len(HEAD):-1]]
        count["pairs"] += 1
        for what, text_ in (("now", now), ("again", then)):
            if text_ is not None and (why or what == "now") and not reads(text_[len(HEAD):]):
                count["unreadable in the model"] += 1
                odd.append((line, "UNREADABLE " + what, text_[len(HEAD):-1]))
            if text_ is not None and not arrows(text_) <= arrows(text) | arrows(a) | arrows(b):
                count["astray"] += 1
                odd.append((line, "ASTRAY " + what, text_[len(HEAD):-1]))
        end = then if why else now
        if end is not None and lost(text, a, b, end):
            count["lost"] += 1
        if mine != got.split("\t"):
            count["different"] += 1
            wrong.append((line, mine, got.split("\t")))
    print(path.split("/")[-1], dict(count))
    for line, mine, got in sorted(wrong, key=lambda x: len(x[0]))[:9]:
        print("DIFFERENT", *map(repr, line.split("\t")), "\n  model  ", mine, "\n  program", got)
    for line, what, now in sorted(odd, key=lambda x: (x[1][0] == "A", len(x[0])))[:9]:
        print(what, *map(repr, line.split("\t")), "\n  both   ", repr(now))
    return bool(wrong or odd) or count["pairs"] < 10000


if sys.argv[1] == "make":
    make(sys.argv[2], int(sys.argv[3]), int(sys.argv[4]))
else:
    sys.exit(against(sys.argv[2]))

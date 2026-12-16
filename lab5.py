# lab5.py variants | advised SONG TRACK JSON | clean: songs with a repair, for a test of listen's advice.
import glob, json, os, re, sys


def song(n):
    return open(f'songs/{n}.song').read()


def save(n, v, t):
    open(f'songs/qq-{n}-{v}.song', 'w').write(t)


def once(t, old, new):
    assert t.count(old) == 1, (t.count(old), old[:80])
    return t.replace(old, new)


def variants():
    up = lambda tok, o: re.sub(r'\b([A-G]#?)(\d):', lambda m: f'{m[1]}{int(m[2]) + o}:', tok)
    g = song('generative')
    fall = next(l for l in g.split('track arp2')[1].split('\n') if l.startswith('>FALL'))
    for o in (1, 2):
        save('generative', f'up{o}', once(g, fall + '\ntrack arp3', up(fall, o) + '\ntrack arp3'))
    n = song('the-next-chapter')
    ost = n.split('track ost')[1].split('\ntrack ')[0]
    last = ost.split('R:24\n')[1].split('\nR:10')[0]
    for o in (1, 2):
        save('the-next-chapter', f'up{o}', once(n, last, re.sub(r'\b(\d+)@', lambda m: f'{int(m[1]) + 12 * o}@', last)))
    a = song('already-there')
    line = 'track canon patch=quartz vel=0.45 gain=0.8 pan=-0.25'
    for d in (6, 12):
        save('already-there', f'cut{d}', once(a, line, line + f' eq_mid=-{d} eq_mid_freq=2400'))


def advised(name, track, report):
    """The song with what listen says to try for this track, if it says something."""
    found = [f for f in json.load(open(report))['findings'] if f['kind'] in ('hidden', 'attacks') and track in f['tracks'][:-1]]
    for f in found:
        print(f'{name} {track}: {f["text"]}\n   try: {f["try"]}\n   tried: {f["tried"]}')
    line = next((f['try'] for f in found if f['try']), None)
    if not line or 'every value of' in line:
        return print(f'{name} {track}: nothing to apply')
    text = song(name)
    done = []
    for who, gain in re.findall(r'(\S+) gain=([\d.]+)', line):
        head = re.search(rf'^track {re.escape(who)}( .*)?$', text, re.M)[0]
        new = re.sub(r'\bgain=\S+', f'gain={gain}', head) if ' gain=' in head else f'{head} gain={gain}'
        text = once(text, head + '\n', new + '\n')
        done.append(new)
    for who, knobs in re.findall(r'(\S+) with (eq_\S+ eq_\S+)', line):
        head = re.search(rf'^track {re.escape(who)}( .*)?$', text, re.M)[0]
        text = once(text, head + '\n', f'{head} {knobs}\n')
        done.append(f'{head} {knobs}')
    print('applied:', done)
    if done:
        save(name, 'advised', text)


def clean():
    for f in glob.glob('songs/qq-*.song'):
        os.remove(f)


globals()[sys.argv[1]](*sys.argv[2:])

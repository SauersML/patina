"""show.py FOLDER   one table of all rows.json below the folder; means over takes, differences take by take"""
import json
import sys
from pathlib import Path

import numpy as np

SHIFTS = (20, 50, 100, 200)
KEYS = ('landing', 'throat', 'air', 'rough', 'shimmer', 'trip', 'seam')
rows = [r for f in sorted(Path(sys.argv[1]).rglob('rows.json')) for r in json.loads(f.read_text())]
names = sorted({r['take'] for r in rows})
print(f'\n{len(names)} takes\n{"":24s}' + ''.join(f'{q:>10s}' for q in KEYS))
mean = lambda e, c, q: [np.nanmean(v) for n in names if (v := [r[q] for r in rows if r['engine'] == e and r['size'] == c and r['take'] == n]) and not np.all(np.isnan(v))]
for c in SHIFTS:
    for e in ('copy', 'patina', 'vocoder', 'below7k'):
        v = [mean(e, c, q) for q in KEYS]
        if any(v):
            print(f'{c:4d} cents {e:12s}  ' + ''.join(f'{np.mean(q):10.2f}' if q else '         -' for q in v))
    for e in ('vocoder', 'below7k'):
        t = []
        for q in KEYS:
            a, b = mean(e, c, q), mean('patina', c, q)
            if len(a) != len(b) or len(a) < 3:
                t.append('         -')
                continue
            d = np.array(a) - np.array(b)
            z = 2 * d.std(ddof=1) / np.sqrt(len(d))
            t.append(f'{d.mean():+7.2f}' + ('  * ' if abs(d.mean()) > z else '    ')[:3])
        print(f'     {e} minus patina  ' + ''.join(t))
print('lower is better in every column (air, shimmer, seam: nearer to 0); * = more than two standard errors between takes')

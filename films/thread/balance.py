#!/usr/bin/env python3
"""balance.py [track ..] - play each voice alone over its bars and set its fader so it sits where mix.TARGET says."""
import sys,json,solo,mix,gen
G=dict(mix.GAIN)
for t in sys.argv[1:] or mix.TARGET:
    a,b,want=mix.TARGET[t]; r=solo.render(a,b,[t],'solo')
    if r is None: continue
    L=solo.loud(*r); g=G[t]*10**((want-L)/20); G[t]=round(min(4,g),5); print(f'{t:8s} {L:6.1f} -> {want}  gain {G[t]:.3f}'+(' (at the stop)' if g>4 else ''),flush=True)
json.dump(G,open(mix._g,'w'),indent=0)

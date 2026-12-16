# the camera and the light. Times come from the music (T[...]), in seconds.
cx,cy=c; Z=lambda x,y:(x,y,0)
LOW=dict(upz=1,relief=1,spp=8)
# 1  a sky with trees. It is not a sky.
shot(0,'mirror',(1.12,-1.02,.45),(1.62,-.92,.43),(1.10,.66,0),(1.60,.66,0),tf=.245,apt=.004,foc=1.9,**LOW)
# 2  the whole pool: the tune as a figure
shot(T['A']-.4,'plan',(cx,cy,3.1),(cx,cy,2.70),Z(cx,cy),Z(cx,cy),tf=.285)
# 3  one ring front, crossing the stones
x,y=E5; shot(T['A4b']-.6,'front',(x+.24,y-.30,.34),(x+.20,y-.22,.33),Z(x+.13,y+.02),Z(x+.13,y+.05),tf=.30,apt=.006,foc=.42,relief=1,spp=8)
# 4  from below
x,y=B5; shot(T['A8b']-.1,'under',(x-.30,y+.10,-.235),(x-.36,y+.16,-.235),(x-.26,y+.10,0),(x-.32,y+.17,0),tf=.92,apt=.002,foc=.235,under=1,spp=6)
# 5  low over the water, the rain begins
shot(T['A12b']-.1,'low',(1.02,-.50,.27),(1.22,-.44,.25),(1.00,.40,0),(1.20,.42,0),tf=.26,apt=.005,foc=1.0,**LOW)
# 6  straight down, and down: the storm
shot(T['S2b'],'descend',(cx,cy,2.9),(cx+.25,cy-.05,1.25),Z(cx,cy),Z(cx+.25,cy-.05),tf=.285)
# 7  the wave stands up
shot(T['S7b'],'storm',(1.75,-.30,.20),(1.60,-.20,.17),(1.55,.46,0),(1.55,.42,0),tf=.235,apt=.0022,foc=.80,upz=1,relief=1,spp=8)
# 8  after
shot(T['C']-.03,'after',(cx,cy,2.75),(cx,cy,2.75),Z(cx,cy),Z(cx,cy),tf=.285)
# 9  the discs
gx,gy=Gs; shot(T['G4b']-.3,'gold',(gx+.22,gy-.42,.52),(gx+.10,gy-.34,.46),Z(gx+.14,gy-.08),Z(gx+.05,gy-.03),tf=.30,apt=.008,foc=.60,relief=1,spp=8)
# 10  the mirror again
shot(T['CO']+5.6,'last',(1.52,-.92,.43),(1.46,-1.02,.45),(1.52,.66,0),(1.46,.62,0),tf=.245,apt=.004,foc=1.9,**LOW)
d=np.array([-.20,-.66,-.60]); d/=np.linalg.norm(d)
s0,pk,br,go,la=T['S'],T['PK'],T['C'],T['G'],T['CO']+5.6
def K(a,b,p,q,g,z=None):
    """still mirror, veiled sun, storm, just after it, gold, last light"""
    return [(0,a),(T['A']-.5,a),(T['A']-.4,b),(T['A12b']-3,b),(T['S7b'],p),(br+2,p),(go-1.2,q),(go+3.6,g),(la-7,g),(la+2,g if z is None else z),(SEC,g if z is None else z)]
LIGHT=dict(sdx=[(0,d[0]),(1,d[0])],sdy=[(0,d[1]),(1,d[1])],sdz=[(0,d[2]),(1,d[2])],
 sunr=K(.05,1.60,.34,.10,5.6,.55),sung=K(.05,1.62,.37,.09,3.65,.33),sunb=K(.05,1.60,.42,.07,1.62,.12),
 ambr=K(.075,.26,.075,.10,.13,.08),ambg=K(.088,.295,.086,.13,.18,.095),ambb=K(.092,.33,.110,.16,.30,.14),
 seam=K(.85,.35,0,.3,0),storm=K(0,0,1,.85,0),gold=K(0,0,0,.2,1),skyg=K(1,1.0,1.15,.8,1.1,1.5),drift=[(0,0),(SEC,260)],glint=K(0,0,0,0,420,200),glw=[(0,1500),(1,1500)],
 shine=[(0,1.8),(1,1.8)],turb=K(.6,.5,.8,.7,.45),dapple=K(0,.55,0,.5,.88),soft=K(2,1,2,2,1),damp=[(0,.06),(s0,.06),(br,.0),(br+1,.35),(go,.35),(go+3,.05),(SEC,.05)],
 dropgain=[(0,2.6),(s0-2,2.6),(s0+10,1.8),(pk,2.3),(br+2,2.6),(SEC,2.6)],dropl=K(4.,2.2,5.0,2.4,1.5),
 expo=K(1.25,1.15,1.6,1.5,.98,1.6),bloom=K(.05,.05,.06,.05,.09,.13),contr=K(1.22,1.42,1.48,1.32,1.38,1.42),satu=K(1.22,1.2,1.15,1.15,1.16,1.40),
 fade=[(0,0),(.3,0),(3.2,1),(T['END']-1,1),(T['END']+4.6,0),(SEC,0)])

# one flash, at the break: the whole pattern of the storm on the floor, seen once
def flash(t):
    y=np.zeros_like(t)
    for a,v,dc in ((br-.02,.80,.11),(br+.36,.55,.38)): y=np.maximum(y,np.where(t>=a,v*np.exp(-np.maximum(t-a,0)/dc),0))
    return y
FLASH=dict(sunr=5.6,sung=6.6,sunb=8.2,skyg=2.2,ambr=.10,ambg=.12,ambb=.17)

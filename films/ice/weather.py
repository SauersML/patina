"""weather.py - the only thing the crystal ever hears: 9 numbers a frame, made from the notes.
steps rho beta alpha theta kappa mu gamma tip  (Gravner & Griffeath 2008, plus `tip`: how much harder a bare corner is than a facet)"""
import json,os,sys,numpy as np
D=os.path.dirname(os.path.abspath(__file__)); FPS=30; NF=146*FPS+30
PLATE=np.array([.50,2.1,.05,.01,.02,.02,.0001,1.7]); SECT=np.array([.80,2.6,.006,.005,.05,.015,.0001,1.])
BROAD=np.array([.50,1.4,.10,.005,.001,.08,.00006,1.]); FERN=np.array([.62,1.35,.08,.025,.003,.07,.00005,1.])
def mix(a,b,u): return np.exp(np.log(a)*(1-u)+np.log(b)*u)
def weather(ev):
    t=np.arange(NF)/FPS; W=np.zeros((NF,9),'<f4'); on=sorted({round(e[0],3) for e in ev if e[7]==0})
    vo=np.zeros(NF); reg=np.zeros(NF)                                 # voices sounding, mean height (octaves over B4)
    for b,d,r,v,j,ph,k,kind in ev:
        if kind==0: m=(t>=b)&(t<b+d); vo+=m*v; reg+=m*v*np.log2(r)
    reg/=np.maximum(vo,.3); g=np.exp(-.5*(np.arange(-90,91)/30)**2); g/=g.sum(); vs=np.convolve(vo,g,'same')
    for i in range(NF):
        x=t[i]; past=[o for o in on if o<=x]; dt=x-past[-1] if past else 99.; nx=[o for o in on if o>x]; gap=(nx[0]-past[-1]) if past and nx else 9.
        full=np.clip((vs[i]-2.1)/1.1,0,1)                             # one to three voices: still air, a plate. more: ridged sectors
        if x<48: w=mix(PLATE,SECT,full); n=26+16*full-(8 if x<8 else 0)
        elif x<80:                                                    # all six: every onset is a gust that every tip answers at once
            up=np.clip((x-48)/7,0,1); q=np.clip((x-52)/22,0,1); lo=mix(SECT,BROAD,up); hold=gap*(.22+.42*q)
            a=np.clip(dt/.06,0,1)*np.clip(1-(dt-hold)/.22,0,1); a*=.6+.4*up; w=mix(lo,FERN,a); n=(30*(1-up)+34*up)*(1-a)+(17+8*q)*a
        elif x<84: w=BROAD.copy(); n=9*np.clip(1-(x-80)/2.6,0,1)      # the music stops, and so does the air
        else: w=mix(BROAD,SECT,.5); n=36*np.clip((x-84)/.6,0,1)*np.clip(1-(x-90)/6,0,1)
        if x<3: n=0
        W[i,0]=n; W[i,1:]=w
    return W
if __name__=='__main__':
    ev=json.load(open(f'{D}/build/ev.json')); W=weather(ev); W.tofile('/tmp/ice/full.w'); print('steps',W[:,0].sum())

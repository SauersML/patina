# Real takes: shifted, and there and back again
import sys,numpy as np
from choir import FS
import psola,measure,cycle3,ear
def song(which):
    p,a,b={'twinkle':('takes/m_twinkle.wav',*((1.4,7.2) if len(sys.argv)<5 else (float(sys.argv[3]),float(sys.argv[4])))),'cit':('takes/m_cit.wav',0,None)}[which]; x=ear.load(p,a,b); f,tt=ear.f0(x); R=[]
    for i,j in ear.runs(f,tt):
        g=ear.line(f,tt,i,j,len(x)); R.append((tt[i],tt[j-1],g))
    return x,R
def apply(x,R,r,how,**kw):
    y=x.copy(); M=[]
    for a,b,g in R:
        g=g*kw.get('was',1); ms=psola.marks(x,g,a,b)
        if how=='psola': s=psola.render(x,ms,lambda p:r); e=slice(int(ms[0]),int(ms[-1])); y[e]=s[e]
        else: s=cycle3.render(x,ms,lambda p:r,again=int(how[-1])); y+=s-x
        M.append(ms)
    return y
if __name__=='__main__':
    x,R=song(sys.argv[1]); print(sys.argv[1],len(R),'runs')
    def stats(y,r):
        t=[measure.tremble(y,g*r,a/FS+.04,b/FS-.04) for a,b,g in R if (b-a)/FS>.18]; return 'tremble %5.2f turn %.3f hnr %5.1f'%tuple(np.mean([q[k] for q in t]) for k in ('trem','turn','hnr'))
    def env(y,r):
        # harmonic levels against the take's, read on a straight line between its harmonics
        E=[]
        for a,b,g in R:
            if (b-a)/FS<=.18: continue
            t0=measure.tremble(x,g,a/FS+.04,b/FS-.04); t1=measure.tremble(y,g*r,a/FS+.04,b/FS-.04); k=np.arange(1,len(t0['lev'])+1); j=np.arange(1,len(t1['lev'])+1)*r; m=j<=len(k); d=t1['lev'][m]-np.interp(j[m],k,t0['lev']); E.append(np.mean((d-np.median(d))**2))
        return np.sqrt(np.mean(E))
    print('  take                    ',stats(x,1),'repeats %+.2f'%np.mean([measure.buzz(x,g,a/FS+.04,b/FS-.04)[0] for a,b,g in R if (b-a)/FS>.18]))
    for c in [int(s) for s in sys.argv[2].split(',')]:
        r=2**(c/1200)
        for how in ('psola','cycle2'):
            y=apply(x,R,r,how); z=apply(y,R,1/r,how,was=r); d=[measure.bands(z,x,a/FS+.03,b/FS-.03) for a,b,g in R if (b-a)/FS>.18]
            print('  %-6s %5d              '%(how,c),stats(y,r),'to log-line %.2f dB'%env(y,r),'ghost %.1f'%np.mean([measure.ghost(y,g*r,g,a/FS+.04,b/FS-.04) for a,b,g in R if (b-a)/FS>.18]),'repeats %+.2f'%np.mean([measure.buzz(y,g*r,a/FS+.04,b/FS-.04)[0] for a,b,g in R if (b-a)/FS>.18]),'| back: bands off by %.2f dB,'%np.mean(d),stats(z,1))

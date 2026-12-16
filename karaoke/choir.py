# The choir of synthetic throats: each can sing a line and the same line moved,
# so the ideal answer to any pitch shift can be rendered directly.
import numpy as np
from scipy.signal import lfilter
FS=44100
def lf_period(n=4096, oq=0.6, sq=2.5, ta=0.03):
    # a Rosenberg-like flow with a leaky closure, differentiated: open part, abrupt closure
    t=np.arange(n)/n
    tp=oq*sq/(1+sq); g=np.zeros(n)
    a=t<tp; g[a]=0.5*(1-np.cos(np.pi*t[a]/tp))
    b=(t>=tp)&(t<oq); g[b]=np.cos(np.pi/2*(t[b]-tp)/(oq-tp))
    d=np.gradient(g)*n
    e=d[np.searchsorted(t,oq)-2]
    c=t>=oq; d[c]=e*np.exp(-(t[c]-oq)/ta)
    d-=d.mean()
    d=np.roll(d,-int(oq*n)) # closure at phase 0
    return np.fft.rfft(d)/n*2
VOW={ # formant Hz, bandwidth
 'male_a':([650,1100,2600,3400,4300,5500,6600,7700,9000,10500,12500],[80,90,120,160,220,300,350,400,500,600,700]),
 'male_i':([280,2200,2900,3500,4400,5500,6600,7700,9000,10500,12500],[60,100,130,170,220,300,350,400,500,600,700]),
 'fem_a':([850,1250,2850,3900,4900,6100,7300,8500,10000,11500,13000],[90,100,140,200,250,320,380,420,500,600,700]),
 'fem_e':([500,2300,3000,4000,5000,6100,7300,8500,10000,11500,13000],[80,110,150,200,250,320,380,420,500,600,700]),
}
def tract(x,vow):
    # cascade of unit-DC-gain resonators (Klatt's cascade branch)
    for f,b in zip(*VOW[vow]):
        r=np.exp(-np.pi*b/FS); c=2*r*np.cos(2*np.pi*f/FS)
        x=lfilter([1-c+r*r],[1,-c,r*r],x)
    return x
def smooth_noise(rng,n,hz):
    k=int(n/FS*hz)+4; v=rng.standard_normal(k)
    return np.interp(np.arange(n)/FS*hz, np.arange(k), v)
class Voice:
    def __init__(s,name,line,secs,vow,breath=0.02,jitter=0.003,shimmer=0.2,sub=0.0,oq=0.6,seed=1,amp=None):
        s.name=name; s.line=line; s.n=int(secs*FS); s.vow=vow; s.breath=breath; s.jit=jitter; s.shim=shimmer; s.sub=sub; s.oq=oq; s.seed=seed; s.amp=amp
    def f0(s): return s.line(np.arange(s.n)/FS)
    def sing(s,cents=0.0,parts=False):
        """cents: scalar or per-sample array added to the line"""
        rng=np.random.default_rng(s.seed); n=s.n
        base=s.f0(); f=base*2**(np.broadcast_to(cents,(n,))/1200)
        jn=smooth_noise(rng,n,base.mean()); sn=smooth_noise(rng,n,base.mean())
        fj=f*(1+s.jit*jn); th=np.cumsum(fj)/FS
        C=lf_period(oq=s.oq); K=int(FS*0.48/f.min()); y=np.zeros(n)
        for k in range(1,K+1):
            m=(k*f<FS*0.48); y+=m*np.real(C[k]*np.exp(2j*np.pi*((k*th)%1)))
        g=10**(s.shim*sn/20)
        if s.sub: g=g*(1+s.sub*np.cos(np.pi*th)) # every other cycle weaker
        y*=g
        w=rng.standard_normal(n); w=lfilter([1,-0.7],[1],w)
        mod=0.35+0.65*0.5*(1+np.cos(2*np.pi*(th-0.85))) # air rushes while the glottis is open
        rms=np.sqrt(np.mean(y**2))
        nz=w*mod*s.breath*rms*2
        env=np.minimum(1,np.minimum(np.arange(n)/(0.03*FS),np.arange(n)[::-1]/(0.03*FS)))
        if s.amp is not None: env=env*s.amp(np.arange(n)/FS)
        h=tract(y*env,s.vow); z=tract(nz*env,s.vow)
        if s.name in('__',): pass
        sc=0.2/max(np.sqrt(np.mean(tract_ref(s)**2)),1e-9)
        if parts: return h*sc,z*sc,th
        return (h+z)*sc
def tract_ref(s):
    if not hasattr(s,'_r'):
        s._r=np.array([1.0]); r=s.sing(0.0,parts=True); s._r=r[0]
    return s._r
vib=lambda hz,c,r=5.5: (lambda t: hz*2**(c*np.sin(2*np.pi*r*t)/1200))
flat=lambda hz:(lambda t: np.full_like(t,hz))
def choir():
    return [
     Voice('low_a',vib(110,15),1.2,'male_a'),
     Voice('low_i',vib(98,15),1.2,'male_i'),
     Voice('mid_a',vib(220,30),1.2,'fem_a'),
     Voice('mid_vib',vib(262,70,5.8),1.2,'fem_e'),
     Voice('high_a',vib(520,40),1.2,'fem_a'),
     Voice('sopr',vib(880,60),1.2,'fem_a'),
     Voice('breathy',vib(200,20),1.2,'fem_a',breath=0.35,oq=0.8),
     Voice('raspy',vib(150,15),1.2,'male_a',breath=0.12,jitter=0.02,shimmer=1.2,sub=0.12),
    ]

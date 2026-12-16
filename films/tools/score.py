"""score.py - what the music tells the picture. A film's own score.py imports this and writes build/score.bin.

  from score import *
  ev = events('grain/grain.song')              # every note: dict(track, t, dur, note, vel, ...) in seconds
  L = Lanes(seconds)                           # per-frame control curves at 30 fps
  L.add('kick', pulse(ev_on('beat'), decay=.2))
  L.add('swell', envelope('grain/build/stem_pad.wav'))
  save('grain/build/score.bin', L, events=rows, titles=[title('grain', ...)])
prints the lane numbers as an .inc file (build/lanes.inc: %define L_kick 0 ...) so the asm never hard-codes them.
"""
import json,os,struct,subprocess,sys,numpy as np
R=os.path.dirname(os.path.dirname(os.path.abspath(__file__))); FPS=30
PATINA=os.environ.get('PATINA',os.path.join(os.path.dirname(R),'target/release/examples/bounce'))   # patina's headless renderer
def events(song,out='/tmp/ev.json'):
    subprocess.run([PATINA,song,'--export-events',out],check=True,stdout=subprocess.DEVNULL); return json.load(open(out))
class Lanes:
    def __init__(s,seconds): s.n=int(np.ceil(seconds*FPS)); s.t=np.arange(s.n)/FPS; s.names=[]; s.d=[]
    def add(s,name,v): v=np.broadcast_to(np.asarray(v,np.float32),(s.n,)); s.names.append(name); s.d.append(v.copy()); return v
def pulse(t,times,amps=1.,decay=.2,attack=.0):
    """sum of exponential hits at `times` (s): what an eye expects from a drum"""
    y=np.zeros_like(t); 
    for a,v in zip(times,np.broadcast_to(amps,(len(times),))): d=t-a; y+=np.where(d>=0,v*np.exp(-np.maximum(d,0)/decay),0)
    return y
def smooth(v,sec):
    """zero-phase gaussian smoothing by `sec` seconds"""
    if sec<=0: return v
    k=np.arange(-int(4*sec*FPS)-1,int(4*sec*FPS)+2)/FPS; g=np.exp(-.5*(k/sec)**2); g/=g.sum(); return np.convolve(np.pad(v,len(k)//2,'edge'),g,'valid')
def keys(t,*kv):
    """smoothstep between (time, value) keys"""
    x=[k for k,_ in kv]; y=[v for _,v in kv]; i=np.clip(np.searchsorted(x,t,'right')-1,0,len(x)-2); x=np.array(x,float); y=np.array(y,float)
    u=np.clip((t-x[i])/(x[i+1]-x[i]),0,1); u=u*u*(3-2*u); return y[i]+(y[i+1]-y[i])*u
def wav(path):
    from scipy.io import wavfile
    sr,x=wavfile.read(path); x=x.astype(np.float32)/(32768. if x.dtype==np.int16 else 1.); return sr,(x if x.ndim>1 else x[:,None])
def envelope(path,n,lo=20,hi=20000):
    """RMS per video frame of a stem, band-limited"""
    from scipy import signal
    sr,x=wav(path); x=x.mean(1)
    if lo>20 or hi<20000: x=signal.sosfilt(signal.butter(4,[lo,min(hi,sr*.49)],'band',fs=sr,output='sos'),x)
    h=sr//FPS; x=np.pad(x,(0,max(0,n*h-len(x))))[:n*h]; return np.sqrt((x.reshape(n,h)**2).mean(1))
def title(text,x=None,y=None,size=44,t_in=1.0,t_out=5.5,level=.5,font=None,spacing=0.18,align='center'):
    from PIL import Image,ImageDraw,ImageFont; import glob
    # Cardo Italic (David Perry, SIL Open Font License): put it at tools/title.ttf, or have it installed
    font=font or next(iter(glob.glob(R+'/tools/title.ttf')+glob.glob('/usr/share/fonts/**/Cardo-Italic.ttf',recursive=True)),None)
    if not font: sys.exit('titles need Cardo-Italic.ttf in films/tools/title.ttf')
    f=ImageFont.truetype(font,size); sp=size*spacing; w=int(sum(f.getlength(c)+sp for c in text)-sp)+8; a,d=f.getmetrics(); h=a+d+4
    im=Image.new('L',(w,h)); dr=ImageDraw.Draw(im); px=4.
    for c in text: dr.text((px,0),c,fill=255,font=f); px+=f.getlength(c)+sp
    x=960 if x is None else x; y=540 if y is None else y
    if align=='center': x-=w/2
    return dict(m=np.asarray(im,np.uint8),x=int(x),y=int(y-h/2),t_in=t_in,t_out=t_out,level=level)
def save(path,L,events=(),titles=()):
    """events: rows (t, dur, pitch, vel, track:int, a, b, c), sorted here by t"""
    os.makedirs(os.path.dirname(path),exist_ok=True); lan=np.stack(L.d,1).astype('<f4') if L.d else np.zeros((L.n,1),'<f4')
    ev=sorted(events,key=lambda e:e[0]); eb=b''.join(struct.pack('<4fi3f',*map(float,e[:4]),int(e[4]),*map(float,e[5:8])) for e in ev)
    o1=64; o2=o1+lan.nbytes; o3=o2+len(eb); tb=b''; pos=o3+4+32*len(titles)
    for t in titles: h,w=t['m'].shape; tb+=struct.pack('<5i3f',pos,w,h,t['x'],t['y'],t['t_in'],t['t_out'],t['level']); pos+=w*h+4
    with open(path+'.tmp','wb') as f:
        f.write(struct.pack('<8I',0x4b544f4e,FPS,L.n,lan.shape[1],len(ev),o1,o2,o3 if titles else 0).ljust(64,b'\0')); f.write(lan.tobytes()); f.write(eb); f.write(struct.pack('<i',len(titles))+tb)
        for t in titles: f.write(t['m'].tobytes()+b'\0'*4)
    os.replace(path+'.tmp',path)                      # a renderer may have the old one mapped
    open(os.path.join(os.path.dirname(path),'lanes.inc'),'w').write(''.join(f'%define L_{n} {i}\n' for i,n in enumerate(L.names)))
    print(f'{path}: {L.n} frames, {len(L.names)} lanes ({", ".join(L.names)}), {len(ev)} events, {len(titles)} titles')

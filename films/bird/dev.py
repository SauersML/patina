#!/usr/bin/env python3
"""dev.py - look at the film without waiting for it: state files every STEP frames, then any frame starts from the nearest one.
  dev.py sim [A B]          (re)make the state files      dev.py still F.. [--size WxH] [--out x.png]    dev.py strip F N K    N frames, K apart"""
import subprocess,sys,os,struct,numpy as np
from PIL import Image
D=os.path.dirname(os.path.abspath(__file__)); R=os.path.dirname(D); B=D+'/build'; STEP=150
a=sys.argv[1:]; size='960x540'; out=B+'/still.png'
if '--size' in a: i=a.index('--size'); size=a[i+1]; del a[i:i+2]
if '--out' in a: i=a.index('--out'); out=a[i+1]; del a[i:i+2]
w,h=map(int,size.split('x'))
def build(w,h):
    e=f'{B}/dev_{w}x{h}'; subprocess.run(['nasm','-w-reloc-rel-dword','-w-reloc-abs-dword','-f','elf64','-g','-F','dwarf','-DDEV',f'-DW={w}',f'-DH={h}','-I',R+'/','bird/bird.asm','-o',e+'.o'],check=True,cwd=R); subprocess.run(['ld','-z','noexecstack','-o',e,e+'.o'],check=True); return e
def nf(): return struct.unpack('<8I',open(B+'/score.bin','rb').read(32))[2]
def snap(f): return f'{B}/snap_{f:05d}'
def run(e,f0,f1,k,save=None,draw=True):
    s=(f0//STEP)*STEP
    while s>0 and not os.path.exists(snap(s)): s-=STEP
    c=['nice','-n',os.environ.get('NICE','10'),e,B+'/score.bin',str(f0),str(f1),str(k),'2',snap(s) if s>0 else '-']+([save] if save else [])
    r=subprocess.run(c,stdout=subprocess.PIPE); 
    if r.returncode: sys.exit(f'renderer died {r.returncode}: {" ".join(c)}')
    return np.frombuffer(r.stdout,np.uint8).reshape(-1,h,w,4)[...,2::-1]
def sheet(ims,out,cols=3,tw=640):
    if len(ims)==1: Image.fromarray(ims[0].copy()).save(out); return
    th=tw*h//w; sh=Image.new('RGB',(cols*tw,-(-len(ims)//cols)*th))
    for i,im in enumerate(ims): sh.paste(Image.fromarray(im.copy()).resize((tw,th),Image.LANCZOS),(i%cols*tw,i//cols*th))
    sh.save(out)
if __name__=='__main__':
    if a[0]=='sim':
        e=build(320,180); A,Z=(int(a[1]),int(a[2])) if len(a)>2 else (0,nf()); import time; t=time.time(); cf=B+'/cen.f32'; old=np.fromfile(cf,np.float32).reshape(-1,4) if os.path.exists(cf) else np.zeros((0,4),np.float32); cen=np.zeros((nf(),4),np.float32); cen[:len(old)]=old[:nf()]
        for s in range(A//STEP*STEP,Z,STEP):
            c=['nice','-n',os.environ.get('NICE','5'),e,B+'/score.bin','999999',str(s+STEP),'1','2',snap(s) if s else '-',snap(s+STEP)]; r=subprocess.run(c,stdout=subprocess.PIPE); q=np.frombuffer(r.stdout,np.float32).reshape(-1,4)[:nf()-s].copy(); q[:,3]=q[:,3].view(np.int32); q=np.nan_to_num(q); cen[s:s+len(q)]=q
            if r.returncode: sys.exit(f'died at {s}: {r.returncode}')
        cen.tofile(cf); np.save(D+'/watched.npy',cen[::3].astype(np.float32))
        print(f'{(time.time()-t)*1000/(Z-A):.1f} ms/frame')
    else:
        e=build(w,h); ims=[]
        if a[0]=='strip': f,n,k=map(int,a[1:4]); ims=list(run(e,f,f+(n-1)*k+1,k))
        else:
            for f in map(int,a[1:]): ims+=list(run(e,f,f+1,1))
        sheet(ims,out)

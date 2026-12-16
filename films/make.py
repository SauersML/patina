#!/usr/bin/env python3
"""Build and run the films.

  make.py still  FILM FRAME [FRAME..] [--size 1920x1080] [--out pic.png]   one PNG (several frames: a contact sheet)
  make.py clip   FILM FIRST LAST [--size WxH] [--wav a.wav] [--out x.mp4]  a stretch, with sound if given
  make.py film   FILM [--wav a.wav] [--out x.mp4]                          the whole thing
  make.py time   FILM FRAME [N]                                            ms per frame

FILM is a folder name: FILM/FILM.asm, and FILM/build/score.bin made by FILM/score.py (run it first).
The renderer writes raw bgr0 frames to a pipe. ffmpeg is only the envelope they are posted in.
Simulation films must step through every earlier frame, so late stills cost what the stepping costs."""
import argparse,subprocess,sys,os,time,struct
R=os.path.dirname(os.path.abspath(__file__))
def build(film,w,h):
    b=f'{R}/{film}/build' if film!='test' else f'{R}/lib/build'; os.makedirs(b,exist_ok=True)
    src=f'{film}/{film}.asm' if film!='test' else 'lib/test.asm'; e=f'{b}/{film}_{w}x{h}'
    subprocess.run(['nasm','-w-reloc-rel-dword','-w-reloc-abs-dword','-f','elf64','-g','-F','dwarf',f'-DW={w}',f'-DH={h}','-I',R+'/',src,'-o',e+'.o'],check=True,cwd=R)
    subprocess.run(['ld','-z','noexecstack','-o',e,e+'.o'],check=True)
    s=f'{b}/score.bin'
    if film=='test' and not os.path.exists(s): open(s,'wb').write(struct.pack('<8I',0x4b544f4e,30,1,1,0,32,36,0)+b'\0'*4)
    return e,s
def nf(s): return struct.unpack('<8I',open(s,'rb').read(32))[2]
COL=['-vf','scale=out_color_matrix=bt709:out_range=tv,format=yuv420p','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709','-color_range','tv']
def encode(e,s,a,b,w,h,wav,out,crf,preset,t0):
    tmp=out[:-4]+'.part.mp4'
    cmd=['ffmpeg','-v','error','-y','-f','rawvideo','-pix_fmt','bgr0','-s',f'{w}x{h}','-r','30','-i','-']
    if wav: cmd+=['-ss',str(t0),'-i',wav,'-map','0:v','-map','1:a','-c:a','aac','-b:a','320k','-shortest']
    cmd+=COL+['-c:v','libx264','-preset',preset,'-crf',str(crf),'-movflags','+faststart',tmp]
    t=time.time(); p=subprocess.Popen([e,s,str(a),str(b),'1'],stdout=subprocess.PIPE); f=subprocess.run(cmd,stdin=p.stdout); p.stdout.close(); r=p.wait()
    if r or f.returncode: sys.exit(f'failed: renderer {r}, ffmpeg {f.returncode}')
    os.replace(tmp,out); print(f'{out}: {b-a} frames in {time.time()-t:.0f}s ({(time.time()-t)*1000/(b-a):.0f} ms/frame)')
p=argparse.ArgumentParser(); p.add_argument('cmd'); p.add_argument('film'); p.add_argument('n',nargs='*',type=int)
p.add_argument('--size'); p.add_argument('--wav'); p.add_argument('--out'); p.add_argument('--crf',type=float); p.add_argument('--preset')
o=p.parse_args(); w,h=map(int,(o.size or ('960x540' if o.cmd=='clip' else '1920x1080')).split('x')); e,s=build(o.film,w,h)
B=os.path.dirname(e)
if o.cmd=='still':
    ims=[]
    import numpy as np; from PIL import Image
    fr=sorted(o.n)
    # one pass: ask for each frame as its own run only when frames are not evenly spaced
    step=fr[1]-fr[0] if len(fr)>1 else 1
    runs=[(fr[0],fr[-1]+1,step)] if len(fr)>1 and all(b-a==step for a,b in zip(fr,fr[1:])) else [(f,f+1,1) for f in fr]
    for a,b,k in runs:
        r=subprocess.run([e,s,str(a),str(b),str(k)],stdout=subprocess.PIPE)
        if r.returncode: sys.exit(f'renderer died: {r.returncode}')
        q=np.frombuffer(r.stdout,np.uint8).reshape(-1,h,w,4)[...,2::-1]; ims+=[Image.fromarray(x.copy()) for x in q]
    out=o.out or f'{B}/still.png'
    if len(ims)>1:
        c=2 if len(ims)<=4 else 3; tw=960 if c==2 else 640; th=tw*h//w; sh=Image.new('RGB',(c*tw,-(-len(ims)//c)*th))
        for i,im in enumerate(ims): sh.paste(im.resize((tw,th),Image.LANCZOS),(i%c*tw,i//c*th))
        sh.save(out)
    else: ims[0].save(out)
    print(out)
elif o.cmd=='time':
    n=o.n[1] if len(o.n)>1 else 20; t=time.time(); subprocess.run([e,s,'0',str(o.n[0]),'1000000'],stdout=subprocess.DEVNULL); t1=time.time()
    subprocess.run([e,s,str(o.n[0]),str(o.n[0]+n),'1'],stdout=subprocess.DEVNULL); print(f'{((time.time()-t1)-(t1-t))*1000/n:.1f} ms/frame at {w}x{h}')
else:
    a,b=o.n if o.cmd=='clip' else (0,nf(s)); out=o.out or f'{B}/{o.film}_{o.cmd}.mp4'
    encode(e,s,a,b,w,h,o.wav,out,o.crf or (20 if o.cmd=='clip' else 16),o.preset or ('veryfast' if o.cmd=='clip' else 'medium'),a/30)

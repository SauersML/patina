# shots.py - the camera and the light (run inside score.py). Each shot: start time, function of local frames -> eye, target, focal (px at 1920), roll
SA=-.13
eye=np.zeros((n,3)); tar=np.zeros((n,3)); foc=np.zeros(n); rol=np.zeros(n); shot=np.zeros(n)
sc=cen.copy()                                                                # the operator follows the spine ... and, once a simulation has been watched, the birds (watched.npy, from dev.py sim)
if os.path.exists(D+'/watched.npy'):
    w=np.load(D+'/watched.npy'); ok=(w[:,3]>200)&(np.arange(len(w))*3/30<POUR+3); x=np.arange(len(w))[ok]*3/30
    for c in range(3): sc[:,c]=np.interp(t,x,w[ok,c])
sc=np.stack([smooth(sc[:,c],.75) for c in range(3)],1)
cam=np.array([0.,2.2,0.])
def mix3(a,b,w): return a*(1-w)[:,None]+b*w[:,None]
def horizon(y,f): return -y/f                                               # pitch that puts the horizon y px (1080 scale) below the middle
CUT=[0,g0+9.0,g1-.6,J['wave'][4][0]-.4,STR-4.6,S['inside']+.2,a0+.1,a0+15.6,POUR-.7,S['empty']+1.6]
def rng_(i): b=CUT[i+1] if i+1<len(CUT) else 1e9; return (t>=CUT[i])&(t<b)
def put(i,e,yaw,pitch,f,r=0):
    m=rng_(i); e=np.broadcast_to(e,(n,3)); yaw=np.broadcast_to(yaw,n); pitch=np.broadcast_to(pitch,n); d=np.stack([np.sin(yaw)*np.cos(pitch),np.sin(pitch),np.cos(yaw)*np.cos(pitch)],1)
    eye[m]=e[m]; tar[m]=d[m]; foc[m]=np.broadcast_to(f,n)[m]; rol[m]=np.broadcast_to(r,n)[m]; shot[m]=i
yw=np.arctan2(sc[:,0]-cam[0],sc[:,2]-cam[2]); pt=np.arctan2(sc[:,1]-cam[1],np.hypot(sc[:,0]-cam[0],sc[:,2]-cam[2]))
put(0,cam,.0,K((0,-.112),(5.2,-.110),(17.5,.108),(T_END,.108)),2500)                 # the water first, then what it was holding                                     # wide, still
put(1,cam,yw*.7,K((0,.088),(T_END,.088)),3300)
put(2,cam,yw*.8,.02+pt*.62,3700)
put(3,cam,yw*.25,.118,1750)                                                  # the wide with its reflection
put(4,cam+np.array([0,0,60.]),np.arctan2(sc[:,0],sc[:,2]-60)*.9,np.arctan2(sc[:,1],sc[:,2]-60)*.9,4100)
ins=np.stack([smooth(np.mean([c[::SUB][:n,k] for c in C[2:6]],0),.35) for k in range(3)],1)
vv=np.gradient(ins,axis=0); hd_=np.arctan2(smooth(vv[:,0],.5),smooth(vv[:,2],.5)); hd_=smooth(np.unwrap(hd_),.7)
put(5,ins+np.array([3.,-5.,-21.]),SA+.32*np.sin((t-CUT[5])*.33-.6),.12,1000,smooth(-np.gradient(hd_)*FPS*.35,.4))
put(6,cam,yw*.85,.02+pt*.66,3300)
put(7,cam+np.array([0,0,250.]),np.arctan2(sc[:,0],sc[:,2]-250)*.7,np.arctan2(sc[:,1],sc[:,2]-250)*.74,1450)
put(8,cam,yw*.0+.03,.075,3300)
put(9,cam,.0,K((0,.030),(S['empty'],.034),(FS+3,.0),(T_END,.0)),2500)
f=tar; r=np.cross(np.array([0,1.,0]),f); r/=np.linalg.norm(r,axis=1)[:,None]; u_=np.cross(f,r)
cr,sr=np.cos(rol)[:,None],np.sin(rol)[:,None]; r2=r*cr+u_*sr; u2=u_*cr-r*sr
for nm_,A in (('EX',eye),('RX',r2),('VX',u2),('WX',f)):
    for c in range(3): L.add(nm_+str(c),A[:,c])
L.add('foc',foc); L.add('shot',shot); L.add('cut',np.concatenate([[1],np.diff(shot)!=0]).astype(float))
L.add('dark',np.where(shot==5,1.1,3.0)); L.add('haze',np.where(shot==5,1/34.,1/4000.)); L.add('fdist',np.where(shot==5,14.,300.)); L.add('aper',np.where(shot==5,.035,.0))
# ------------------------------------------------------------------ the light: the sun has just gone; the ember sinks, blue comes up
L.add('sunS',np.sin(SA)); L.add('sunC',np.cos(SA))
em=K((0,1.15),(g1,1.),(STR,.74),(a1,.46),(POUR,.34),(S['empty'],.20),(T_END,.12)); ro=K((0,1.05),(g1,1.),(STR,.80),(a1,.50),(POUR,.38),(S['empty'],.20),(T_END,.11)); bl=K((0,1.),(STR,.95),(a1,.85),(T_END,.62))
def col(name,rgb,k): 
    for c in range(3): L.add(f'{name}{c}',rgb[c]*k)
col('cZ',(.014,.026,.062),bl); col('cS',(.060,.082,.150),bl); col('cR',(.33,.108,.128),ro); col('cE',(1.45,.27,.030),em); col('cG',(1.2,.50,.10),em)
col('cC',(.95,.25,.20),ro); col('cV',(.085,.075,.110),bl); col('cB',(.085,.052,.075),ro); col('cL',(.030,.026,.036),bl); col('cN',(.0050,.0045,.0060),bl)
col('cK',(.0045,.0042,.0055),bl); col('cW',(.0060,.0085,.0130),bl); col('cD',(.0075,.0065,.0070),bl)
L.add('cloud',.02); L.add('bars',.04); L.add('paw',-.05); L.add('rip',.022); L.add('dry',-.10); L.add('lhaz',.42)
L.add('fade',K((0,0),(.4,0),(5.2,1),(S['empty'],1),(T_END-10.,.70),(T_END-1.4,0),(T_END,0)))
L.add('fvis',(t>STR-4.2)&(t<STR+4.5))
# ------------------------------------------------------------------ the first star: nobody sees it until the note
SAZ,SEL=.0,.088; L.add('stx_',0); L.add('stx',np.sin(SAZ)*np.cos(SEL)); L.add('sty_',np.sin(SEL)); L.add('stz',np.cos(SAZ)*np.cos(SEL))
L.add('star',K((0,0),(FS-.02,0),(FS+2.6,1),(T_END-2.6,1),(T_END-.6,0),(T_END+1,0))*(1+.10*np.sin(t*5.1)*np.sin(t*3.3+1)+.05*np.sin(t*11.)))

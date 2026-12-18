import sys,os; H=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,H+'/../tools')
from score import *
OPEN,END=8.5,19.0; L=Lanes(OPEN+END); L.add('x',0.); a=OPEN
t=lambda s,y,i,o,z=34,l=.42,sp=.14: title(s,y=y,size=z,t_in=i,t_out=o,level=l,spacing=sp)
save(H+'/build/score.bin',L,titles=[
 t('none of them knows',520,1.0,7.6,66,.55,.20), t('five films about many small things',606,2.4,7.4,28,.30),
 t('none of them knows',400,a+1.0,a+17.0,54,.5,.20),
 t('music: patina, a synthesizer written in rust',520,a+3.0,a+17.0,28,.34), t('pictures: x86-64 assembly',566,a+4.0,a+17.0,28,.34),
 t('no samples, no footage: only arithmetic',640,a+5.6,a+17.0,28,.34), t('december 2026',714,a+7.2,a+17.0,24,.26)])

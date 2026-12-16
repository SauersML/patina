"""shots.py - camera marks. key: (bar, x, dy, ln dist, elev, azim, roll, fov, focus shift, aperture px, light az, light el, light power, spot radius)
dist in threads; the target is x across, dy past the fell; azim 0 looks up the warp. Cuts fall on the form's joints."""
from math import log as l
TITLE=dict(x=1390,y=300,size=46,t_in=1.4,t_out=6.0,level=.45)
SHOTS=[
 # I one thread. The loom starts by hand. Bar 0 lasts eight seconds
 dict(a=0,keys=[(0,18.5,3.2,l(25),23,-16,-2,34,-.02,30,-4,22,1.5,15),(1,22.,2.6,l(29),27,-11,-1,34,0,28,-10,24,2.0,18)]),
 # II along the fell: fives, sevens, twelves arrive
 dict(a=1,reed=0.32,keys=[(1,-14.,.5,l(44),34,14,0,34,0,18,22,28,2.0,28),(5,6.,0.,l(60),40,6,0,34,0,14,8,28,2.1,34),(9,24.,-1,l(74),44,-6,0,34,0,10,-8,28,2.2,42)],linear=1),
 # III the bass: straight down on the page, readable
 dict(a=9,reed=0.14,keys=[(9,-34.,-10.,l(58),72,0,0,34,0,5,18,38,2.2,36),(17,-20.,-11,l(74),68,0,0,34,0,5,-14,36,2.2,44)],linear=1),
 # IV low across the hills of the cloth
 dict(a=17,reed=0.3,keys=[(17,330.,-8.,l(40),17,58,0,36,.05,30,52,20,1.5,26),(21,350,-7,l(48),20,46,0,36,.05,26,44,21,1.6,30),(25,372.,-6.,l(60),25,34,0,36,.04,22,36,22,1.8,38)],linear=1),
 # V out: first sight that the floats are birds
 dict(a=25,reed=0.14,keys=[(25,-30.,-12.,l(80),52,-8,0,34,0,10,-10,32,2.1,60),(29,-60,-30,l(170),56,-6,0,34,0,5,-8,34,2.1,130),(33,-90.,-52.,l(290),58,-3,0,34,0,3,4,36,2.1,230)]),
 # VI the threads come off
 dict(a=33,reed=0.3,keys=[(33,8.,3.,l(62),38,-10,0,34,0,14,-14,28,1.8,40),(37,6,7,l(46),30,-7,0,34,0,20,-10,26,1.5,34),(39,2.5,13,l(38),26,-4,0,32,0,26,-6,24,1.3,30)],linear=1),
 # VII two threads
 dict(a=39,reed=0.4,upl=1.6,keys=[(39,2.,5.,l(27),21,-20,0,32,-.12,36,-20,24,1.7,26),(43,2.,7,l(24),25,14,0,32,-.10,36,14,24,1.7,26)],linear=1),
 # VIII the far edge of the cloth: birds come in from the selvedge
 dict(a=43,reed=0.2,keys=[(43,770.,-10.,l(70),34,-38,0,34,0,16,-46,24,1.6,50),(47,730,-14,l(120),36,-28,0,34,0,10,-34,26,1.8,90),(54.5,560.,-40.,l(330),44,-12,0,34,0,4,-12,30,2.1,260)],spline=1),
 # IX the tune
 dict(a=55,reed=0.16,keys=[(55,96.,-6.,l(56),40,10,0,34,0,14,14,28,2.4,40),(59,150,-14,l(110),46,4,0,34,0,8,8,30,2.4,90)]),
 dict(a=59,upl=.8,reed=0.12,keys=[(59,420.,-34.,l(210),38,-24,0,34,0,6,-24,28,2.3,190),(63,330.,-50,l(300),44,-14,0,34,0,4,-14,30,2.3,260)],linear=1),
 dict(a=63,upl=.75,reed=0.1,keys=[(63,-470.,-40.,l(250),40,22,0,34,0,5,20,28,2.4,230),(67,-300.,-52.,l(330),48,10,0,34,0,4,8,32,2.4,300),(71,-40.,-78.,l(430),58,0,0,34,0,2,2,36,2.3,380)],spline=1),
 # X the cloth. The lamp swings: first the warps answer it and the ground is all there is; then the wefts do
 dict(a=71,hold=608,reed=0,spline=1,keys=[(71,0.,330.,l(1150),70,0,0,34,0,0,-52,22,2.4,1100),(72.6,0.,190.,l(1400),68,0,0,34,0,0,-76,30,2.6,1100),(75.2,0,10,l(1820),71,0,0,34,0,0,-160,60,4.2,1000),(76,0,-8,l(1890),72,0,0,34,0,0,-181,62,5.0,1000),(80,0,-34,l(2020),74,0,0,34,0,0,-182,62,5.0,1000)],wide=1,spp=4),
]

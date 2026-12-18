#!/usr/bin/env python3
"""cost.py frames... : CPU ms per frame at 1080p (user time, so other jobs on the box only inflate it by contention)"""
import resource,subprocess,sys,os
B=os.path.dirname(os.path.abspath(__file__))+'/build/'
def u(a,b):
    r=resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime; subprocess.run([B+'water_1920x1080',B+'score.bin',str(a),str(b),'1'],stdout=subprocess.DEVNULL); return resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime-r
for f in map(int,sys.argv[1:]): print(f,round((u(f,f+9)-u(f,f+1))/8*1000),'ms cpu')

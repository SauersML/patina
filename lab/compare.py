import sys, os, numpy as np
a, b = sys.argv[1:3]
for f in sorted(os.listdir(a)):
    x, y = (np.fromfile(f"{d}/{f}", "<f4").astype(float) for d in (a, b))
    d = np.abs(x - y); p = np.abs(x).max()
    print(f"{f[:-4]:<34}", "identical" if not d.any() else
          f"{np.count_nonzero(d)*100/len(d):5.1f} % of samples differ, largest {20*np.log10(d.max()/p):6.1f} dB, rms {20*np.log10(np.sqrt((d*d).mean())/p):6.1f} dB under the peak, first at {np.flatnonzero(d)[0]/96000:.2f} s")

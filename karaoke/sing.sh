#!/usr/bin/env bash
# sing.sh: from the repository's root, runs karaoke/jobs.txt (small numpy studies, one core each) and writes karaoke/out/all.txt
# Needs python3 with venv, PyPI and commons.wikimedia.org. JOBS says how many at once (default 4). A few minutes, under 1 GB each.
set -euo pipefail
python3 -m venv throat && throat/bin/pip install -q numpy scipy soundfile
mkdir -p karaoke/takes karaoke/out && cd karaoke
ua="patina-ci/1.0 (https://github.com/SauersML/patina)"; w="https://commons.wikimedia.org/wiki/Special:FilePath"
curl -sSfL --retry 3 -A "$ua" -o takes/cit.wav "$w/Citation_sound_effect_-_the_English_word_citation_sung_by_a_soprano_singer.wav" || echo "no citation"
curl -sSfL --retry 3 -A "$ua" -o takes/twinkle.ogg "$w/Twinkle_Twinkle_Little_Star_-_sung_with_full_lyrics.ogg" || echo "no twinkle"
../throat/bin/python - <<'P'
import soundfile as sf, os
from scipy.signal import resample_poly
for f in ('cit.wav','twinkle.ogg'):
    if not os.path.exists('takes/'+f): continue
    x,r=sf.read('takes/'+f,always_2d=True); x=x.mean(1)
    if r!=44100: x=resample_poly(x,44100,r)
    sf.write('takes/m_'+f.split('.')[0]+'.wav',x,44100,subtype='PCM_16')
P
export OPENBLAS_NUM_THREADS=1
awk '{printf "%03d %s\n",NR,$0}' jobs.txt | xargs -P "${JOBS:-4}" -L 1 sh -c 'n=$0; ../throat/bin/python "$@" > out/$n.txt 2>&1 || echo "FAILED" >> out/$n.txt'
n=0; while read -r l; do n=$((n+1)); echo "== $l"; cut -c1-220 out/$(printf %03d $n).txt | head -90; done < jobs.txt > out/all.txt
grep -c FAILED out/all.txt && echo "some failed" || echo "all sang"

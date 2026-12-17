"""get.py FOLDER   public things for the test, each in its own folder: vocadito (Zenodo 5578807, CC BY 4.0) and BigVGAN v2 44.1 kHz (NVIDIA, MIT) at one fixed commit"""
import hashlib
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

D = Path(sys.argv[1])
B = 'https://huggingface.co/nvidia/bigvgan_v2_44khz_128band_512x/resolve/95a9d1dcb12906c03edd938d77b9333d6ded7dfb/'


def get(url, to, want=None):
    if to.exists():
        return
    to.parent.mkdir(parents=True, exist_ok=True)
    for k in range(12):
        try:
            h, part = hashlib.sha256(), to.with_name(to.name + '.part')
            with urllib.request.urlopen(urllib.request.Request(url, headers={'User-Agent': 'python'}), timeout=60) as r, part.open('wb') as f:
                while q := r.read(1 << 20):
                    f.write(q)
                    h.update(q)
            if want and not h.hexdigest().startswith(want):
                raise OSError('not the expected file: ' + h.hexdigest()[:16])
            part.rename(to)
            print(to.name, to.stat().st_size, h.hexdigest()[:16], flush=True)
            return
        except OSError as e:
            print('again:', to.name, repr(e)[:120], flush=True)
            time.sleep(min(60, 5 * 2 ** k))
    sys.exit(f'{to.name} did not come')


for n in ('LICENSE', 'config.json', 'bigvgan.py', 'activations.py', 'env.py', 'utils.py', 'meldataset.py', 'alias_free_activation/torch/__init__.py', 'alias_free_activation/torch/act.py', 'alias_free_activation/torch/filter.py', 'alias_free_activation/torch/resample.py'):
    get(B + n, D / 'bigvgan' / n)
get(B + 'bigvgan_generator.pt', D / 'bigvgan' / 'bigvgan_generator.pt', 'd9fe7ec6bd0b44ed')
get('https://zenodo.org/api/records/5578807/files/vocadito.zip/content', D / 'vocadito.zip', 'e0d6b99d3f9c594a')
with zipfile.ZipFile(D / 'vocadito.zip') as z:
    z.extractall(D / 'vocadito')
print('takes:', len(list((D / 'vocadito').rglob('*.wav'))))

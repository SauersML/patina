"""steps.py BUILD.YML: the release job's own packing lines into zip.sh, and what it uploads into globs.txt.
steps.py --song README.MD FILE: the README's first song into FILE.
steps.py --sums FOLDER: one sum for each archive, over the names, rights and contents of what is in it."""
import hashlib
import os
import re
import sys
import tarfile
import zipfile

if sys.argv[1] == "--song":
    with open(sys.argv[2], encoding="utf-8") as f, open(sys.argv[3], "w") as g:
        g.write(re.search(r"```song\n(.*?)```", f.read(), re.S)[1])
    sys.exit()
if sys.argv[1] == "--sums":
    for name in sorted(os.listdir(sys.argv[2])):
        path, all_of_it = os.path.join(sys.argv[2], name), []
        if name.endswith(".zip"):
            with zipfile.ZipFile(path) as z:
                for i in z.infolist():
                    if not i.is_dir():
                        all_of_it.append((i.filename, i.external_attr >> 16 & 0o777, hashlib.sha256(z.read(i)).hexdigest()))
        else:
            with tarfile.open(path) as t:
                all_of_it = [(i.name, i.mode, hashlib.sha256(t.extractfile(i).read()).hexdigest()) for i in t if i.isfile()]
        print("%s  %3d files  %s" % (hashlib.sha256(repr(sorted(all_of_it)).encode()).hexdigest()[:24], len(all_of_it), name))
    sys.exit()

import yaml  # (only here: a Mac may not have it)

with open(sys.argv[1], encoding="utf-8") as f:
    steps = yaml.safe_load(f)["jobs"]["release"]["steps"]
with open("zip.sh", "w") as f:
    f.write(next(x["run"] for x in steps if x.get("name") == "Zip per platform"))
with open("globs.txt", "w") as f:
    f.write(next(x["with"]["files"] for x in steps if "files" in x.get("with", {})))

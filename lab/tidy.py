"""tidy.py FOLDER LINKS: takes away the two folders that cluster.sh has made for itself, and nothing else."""
import os
import re
import shutil
import sys

folder, links = sys.argv[1:3]
if re.fullmatch(r"/tmp/film\.\w{6}", folder) and os.path.isdir(folder) and not os.path.islink(folder):
    shutil.rmtree(folder, ignore_errors=True)
if re.fullmatch(r"/tmp/xk\d", links) and os.listdir(links) == ["xkbcomp"]:
    os.unlink(os.path.join(links, "xkbcomp"))
    os.rmdir(links)

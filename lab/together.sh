# together.sh: the release job's own lines pack the build's files into `release`. Each machine does it for itself, so none
# waits for another; the sums say whether they all have the same.
set -e
python3 -c 'import yaml' 2> /dev/null || python3 -m pip install --quiet --break-system-packages pyyaml
python3 repo/lab/steps.py repo/.github/workflows/build.yml
cat zip.sh globs.txt
bash -e zip.sh > /dev/null
mkdir release
while read -r glob; do
  echo "== $glob"
  ls -l $glob
  cp $glob release/
done < globs.txt
echo "== the files of the draft: what is in them, names, rights and contents"
python3 repo/lab/steps.py --sums release

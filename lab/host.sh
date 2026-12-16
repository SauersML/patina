# host.sh ZIP: a release's plug-ins, unpacked as somebody who downloads them would, and loaded by two testers that are
# hosts. If one of them fails, the programs get the right to be executed and it is tried again: was it that?
set -u
zip=$1 failed=0
here=$(pwd)
mkdir -p "$here/tools" "$here/unpacked"
get() { curl -fsSL --retry 3 -o "$here/tools/$1" "$2"; }
clap=https://github.com/free-audio/clap-validator/releases/download/0.4.1/clap-validator-0.4.1-127-g152b982
vst=https://github.com/Tracktion/pluginval/releases/download/v1.0.4
if [ "$(uname -s)" = Darwin ]; then
  ditto -x -k "$zip" "$here/unpacked"
  get c.zip $clap-macos-universal.zip
  get p.zip $vst/pluginval_macOS.zip
  echo "bbec8cd7d18274e549d5d8c12ece3cec54be966129388dd2e742b9957f2ba9f1  $here/tools/c.zip" | shasum -a 256 -c || exit 1
  shasum -a 256 "$here/tools/p.zip"
  programs="unpacked/Patina.clap/Contents/MacOS/Patina unpacked/Patina.vst3/Contents/MacOS/Patina"
  start=""
else
  unzip -q "$zip" -d "$here/unpacked"
  get c.zip $clap-ubuntu-22.04.zip
  get p.zip $vst/pluginval_Linux.zip
  echo "49edadcfb407ea0dd946ce418300e853fbd2660fa4b0d00e4f19ff8eef24ad90  $here/tools/c.zip" | sha256sum -c || exit 1
  echo "c01c49d8063965c4c2dea8324468336768f5c9139e0b1caebde14c2400b55352  $here/tools/p.zip" | sha256sum -c || exit 1
  programs="unpacked/Patina.clap unpacked/Patina.vst3/Contents/x86_64-linux/Patina.so"
  start="xvfb-run -a"
fi
(cd tools && unzip -q -o c.zip && unzip -q -o p.zip; for t in *.tar.gz *.tgz; do test -f "$t" && tar -xzf "$t"; done; true)
validator=$(find "$here/tools" -type f -name clap-validator | head -1)
pluginval=$(find "$here/tools" -type f -name pluginval | head -1)
echo "testers: $validator, $pluginval"
chmod +x "$validator" "$pluginval"
echo "== the rights as unpacked"
ls -l $programs
try() {
  echo "== CLAP, $1"
  "$validator" validate "$here/unpacked/Patina.clap" --only-failed > clap.txt 2>&1; c=$?
  tail -6 clap.txt
  echo "== VST3, $1"
  $start "$pluginval" --random-seed 909 --strictness-level 5 --skip-gui-tests --validate "$here/unpacked/Patina.vst3" > vst3.txt 2>&1; v=$?
  tail -4 vst3.txt
  echo "$1: clap-validator ended with $c, pluginval with $v"
  test $c = 0 && test $v = 0
}
if try "as unpacked"; then
  echo "BOTH LOAD IT AS IT IS"
else
  failed=1
  head -60 clap.txt vst3.txt
  chmod +x $programs
  try "with the right to be executed" && echo "IT WAS THE MISSING RIGHT"
fi
exit $failed

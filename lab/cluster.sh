#!/bin/bash
# cluster.sh OUT: lab only. The choreography where nobody is root: the packages of a screen and a sound output are unpacked
# into a folder instead of installed. Run in the checkout. Small things go to OUT.
OUT=$1; mkdir -p "$OUT"
R=$(mktemp -d /tmp/film.XXXXXX); A=$R/root; L=$A/usr/lib/x86_64-linux-gnu
mkdir -p "$R"/{lists/partial,cache/archives/partial,run,out} "$A"
chmod 700 "$R/run"
step() { echo "$(date -u +%H:%M:%S) == $*"; }
step "who and where: $(id -un), $(nproc) processors"; df -h /tmp | tail -1

PACKAGES="xvfb x11-xkb-utils xkb-data xdotool ffmpeg pulseaudio pulseaudio-utils libasound2-plugins libasound2t64 libasound2-dev
  mesa-vulkan-drivers libvulkan1 libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libxtst6 libegl1 libgl1 libgl1-mesa-dri"
apt() {
  apt-get -q -y -o Debug::NoLocking=1 -o Dir::State::Lists="$R/lists" -o Dir::Cache="$R/cache" -o Dir::Log="$R" \
    -o APT::Sandbox::User="$(id -un)" "$@"
}
apt update > "$R/apt.txt" 2>&1; step "the lists: $?"
apt install --download-only --no-install-recommends $PACKAGES >> "$R/apt.txt" 2>&1; step "the packages: $?"
n=0
for deb in "$R"/cache/archives/*.deb; do [ -f "$deb" ] && dpkg -x "$deb" "$A" && n=$((n + 1)); done
step "$n packages unpacked"
[ $n -gt 0 ] || { tail -30 "$R/apt.txt"; echo "NO PACKAGES"; exit 1; }

export PATH="$A/usr/bin:$PATH"
M=$(ls -d "$A"/usr/lib/pulse-*/modules "$L"/pulse-*/modules 2>/dev/null | head -1)
export LD_LIBRARY_PATH="$L:$L/pulseaudio:$M:$L/blas:$L/lapack${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export XDG_RUNTIME_DIR="$R/run" XKB_CONFIG_ROOT="$A/usr/share/X11/xkb"
ls "$A"/usr/share/vulkan/icd.d/ "$L"/libvulkan_lvp.so
sed "s|\"library_path\": *\"[^\"]*\"|\"library_path\": \"$L/libvulkan_lvp.so\"|" \
  "$(ls "$A"/usr/share/vulkan/icd.d/lvp_icd*.json | head -1)" > "$R/lvp.json"
cat "$R/lvp.json"
export VK_ICD_FILENAMES="$R/lvp.json" VK_DRIVER_FILES="$R/lvp.json" WGPU_BACKEND=vulkan
export PKG_CONFIG_PATH="$L/pkgconfig" PKG_CONFIG_SYSROOT_DIR="$A"

step "builds Patina"
python3 -I lab/eyes.py
sccache --show-stats > /dev/null 2>&1 || export RUSTC_WRAPPER= CARGO_BUILD_RUSTC_WRAPPER=
if pkg-config --exists alsa; then echo "alsa's headers are there"; else unset PKG_CONFIG_PATH PKG_CONFIG_SYSROOT_DIR; fi
RUSTFLAGS="${RUSTFLAGS:-} -L $L" cargo build --profile fast --bin patina > "$OUT/build.txt" 2>&1; step "the build: $?"
export PROGRAM="${CARGO_TARGET_DIR:-target}/fast/patina"
[ -x "$PROGRAM" ] || { tail -30 "$OUT/build.txt"; echo "NO PATINA"; exit 1; }

# (Xvfb asks for /usr/bin/xkbcomp, which isn't there: a folder with a name as long)
python3 -I - "$A/usr/bin/Xvfb" "$R/Xvfb" "/tmp/xk$(printf %02d $(($$ % 100)))" > "$R/xk" <<'EOF'
import os, sys
old, new, folder = sys.argv[1:4]
folder = folder[:8]
data = open(old, "rb").read()
open(new, "wb").write(data.replace(b"/usr/bin", folder.encode()))
os.chmod(new, 0o755)
os.makedirs(folder, exist_ok=True)
link = os.path.join(folder, "xkbcomp")
if not os.path.lexists(link):
    os.symlink(os.path.join(os.path.dirname(old), "xkbcomp"), link)
print(folder, data.count(b"/usr/bin"))
EOF
echo "xkbcomp by way of: $(cat "$R/xk")"
export DISPLAY=:$((40 + $$ % 50))
"$R/Xvfb" $DISPLAY -screen 0 1920x1080x24 -nolisten tcp -xkbdir "$XKB_CONFIG_ROOT" > "$R/xvfb.txt" 2>&1 &
SCREEN=$!
sleep 3
kill -0 $SCREEN 2>/dev/null && step "the screen $DISPLAY is there" || { cat "$R/xvfb.txt"; echo "NO SCREEN"; exit 1; }

cat > "$R/asound.conf" <<EOF
pcm_type.pulse { lib "$L/alsa-lib/libasound_module_pcm_pulse.so" }
ctl_type.pulse { lib "$L/alsa-lib/libasound_module_ctl_pulse.so" }
pcm.default { type pulse }
ctl.default { type pulse }
EOF
export ALSA_CONFIG_PATH="$R/asound.conf"
pulseaudio -n --daemonize=yes --exit-idle-time=-1 --use-pid-file=no --log-target="file:$R/pulse.txt" \
  -p "$M" \
  -L "module-native-protocol-unix" -L "module-null-sink sink_name=stage rate=48000" 2>&1 | grep -v "system bus"
sleep 1
pactl set-default-sink stage; pactl list short sinks || cat "$R/pulse.txt"

(uv venv -q "$R/py" && uv pip install -q --python "$R/py/bin/python" numpy pillow) && export PY="$R/py/bin/python"
bash lab/linux.sh "$R/out"
cp -r "$R"/out/{stills,log.txt,app.txt,marks.json,sheet-*.jpg,*.song} "$OUT/" 2>/dev/null
step "done"
kill $SCREEN; pulseaudio --kill
sleep 1
python3 -I lab/tidy.py "$R" "$(cut -d' ' -f1 "$R/xk")"
exit 0

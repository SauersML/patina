#!/bin/bash
# try_build.sh OUT: lab only, on GitHub's Mac, in a checkout that first_try.py has changed: the app with its own name and
# its song beside it, zipped in OUT.
set -euo pipefail
O=$1; name="Patina second try"
rustup target add aarch64-apple-darwin
date -u; cargo build --release --bin patina --target aarch64-apple-darwin; date -u
box="$O/$name"; app="$box/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/aarch64-apple-darwin/release/patina "$app/Contents/MacOS/$name"
cp songs/the-long-way-home.song "$app/Contents/Resources/The Long Way Home.song"
printf 'APPL????' > "$app/Contents/PkgInfo"
python3 -I scripts/thank_you_notes.py app "$app/Contents/Resources/licenses" aarch64-apple-darwin
p() { plutil -insert "$1" "-$2" "$3" "$app/Contents/Info.plist"; }
plutil -create xml1 "$app/Contents/Info.plist"
p CFBundleDevelopmentRegion string English
p CFBundleExecutable string "$name"
p CFBundleIdentifier string com.sauers.patina.second-try
p CFBundleName string "$name"
p CFBundleInfoDictionaryVersion string 6.0
p CFBundlePackageType string APPL
p CFBundleShortVersionString string 0.0.1
p CFBundleVersion string 0.0.1
p LSApplicationCategoryType string public.app-category.music
p LSMinimumSystemVersion string 11.0
p NSHighResolutionCapable bool true
# (as scripts/bundle-app.sh signs the released one)
codesign --force --sign - "$app"
codesign --verify --strict "$app"
{ codesign -dv "$app" 2>&1; lipo -archs "$app/Contents/MacOS/$name"; } | tee "$O/signed.txt"
cp songs/the-long-way-home.song "$box/The Long Way Home.song"
ditto -c -k --norsrc --noextattr --keepParent "$box" "$O/patina-second-try.zip"
ls -l "$O/patina-second-try.zip"

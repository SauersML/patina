#!/bin/bash
# app.sh OUT PROGRAM: lab only: the program as Patina.app, zipped in OUT (as in scripts/bundle-app.sh)
set -euo pipefail
O=$1; app="$O/Patina.app"
mkdir -p "$app/Contents/MacOS"
cp "$2" "$app/Contents/MacOS/Patina"
printf 'APPL????' > "$app/Contents/PkgInfo"
plutil -create xml1 "$app/Contents/Info.plist"
p() { plutil -insert "$1" "-$2" "$3" "$app/Contents/Info.plist"; }
p CFBundleExecutable string Patina
p CFBundleIdentifier string com.sauers.patina.film
p CFBundleName string Patina
p CFBundleInfoDictionaryVersion string 6.0
p CFBundlePackageType string APPL
p CFBundleShortVersionString string 0.0.1
p CFBundleVersion string 0.0.1
p LSMinimumSystemVersion string 11.0
p NSHighResolutionCapable bool true
codesign --force --sign - "$app"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$O/film-app.zip"
ls -l "$O/film-app.zip"

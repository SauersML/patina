#!/usr/bin/env bash
# Patina as a Mac app, for Apple Silicon and Intel: target/bundled/Patina.app,
# and the zip of it that a release carries.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --bin patina --target aarch64-apple-darwin --target x86_64-apple-darwin

app="target/bundled/Patina.app"
mkdir -p "$app/Contents/MacOS"
lipo -create -output "$app/Contents/MacOS/Patina" \
    target/aarch64-apple-darwin/release/patina target/x86_64-apple-darwin/release/patina
printf 'APPL????' > "$app/Contents/PkgInfo"
python3 -I scripts/thank_you_notes.py app "$app/Contents/Resources/licenses" aarch64-apple-darwin x86_64-apple-darwin
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleExecutable</key>
	<string>Patina</string>
	<key>CFBundleIdentifier</key>
	<string>com.sauers.patina</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Patina</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.music</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>
PLIST

# Not a developer's signature: it only says that nothing has changed since.
# Without it, macOS can call a downloaded app damaged
codesign --force --sign - "$app"

# Extended attributes would become ._ files, and those break the signature for
# whoever unpacks with unzip
ditto -c -k --norsrc --noextattr --keepParent "$app" target/bundled/Patina-app-macos.zip
echo "$app and target/bundled/Patina-app-macos.zip, version $version"

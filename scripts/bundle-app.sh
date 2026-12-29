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
# The app's icon and that of a song, in the sizes Finder and the Dock ask for
for icon in Patina:icon-mac Song:icon-song; do
    name=${icon%:*} picture=assets/${icon#*:}.png
    icons="$(mktemp -d)/$name.iconset"
    mkdir "$icons"
    for size in 16 32 128 256; do
        sips -z $size $size "$picture" --out "$icons/icon_${size}x$size.png" > /dev/null
        sips -z $((size * 2)) $((size * 2)) "$picture" --out "$icons/icon_${size}x$size@2x.png" > /dev/null
    done
    sips -z 512 512 "$picture" --out "$icons/icon_512x512.png" > /dev/null
    iconutil --convert icns --output "$app/Contents/Resources/$name.icns" "$icons"
done
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeIconFile</key>
			<string>Song</string>
			<key>CFBundleTypeName</key>
			<string>Patina song</string>
			<key>CFBundleTypeRole</key>
			<string>Editor</string>
			<key>LSHandlerRank</key>
			<string>Owner</string>
			<key>LSItemContentTypes</key>
			<array>
				<string>com.sauers.patina.song</string>
			</array>
		</dict>
		<dict>
			<key>CFBundleTypeName</key>
			<string>MIDI file</string>
			<key>CFBundleTypeRole</key>
			<string>Viewer</string>
			<key>LSHandlerRank</key>
			<string>Alternate</string>
			<key>LSItemContentTypes</key>
			<array>
				<string>public.midi-audio</string>
			</array>
		</dict>
	</array>
	<key>CFBundleExecutable</key>
	<string>Patina</string>
	<key>CFBundleIconFile</key>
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
	<key>UTExportedTypeDeclarations</key>
	<array>
		<dict>
			<key>UTTypeConformsTo</key>
			<array>
				<string>public.plain-text</string>
			</array>
			<key>UTTypeDescription</key>
			<string>Patina song</string>
			<key>UTTypeIconFile</key>
			<string>Song</string>
			<key>UTTypeIdentifier</key>
			<string>com.sauers.patina.song</string>
			<key>UTTypeTagSpecification</key>
			<dict>
				<key>public.filename-extension</key>
				<array>
					<string>song</string>
				</array>
			</dict>
		</dict>
	</array>
</dict>
</plist>
PLIST

# Not a developer's signature: it only says that nothing has changed since.
# Without it, macOS can call a downloaded app damaged
codesign --force --sign - "$app"

# Extended attributes would become ._ files, and those break the signature for
# whoever unpacks with unzip
ditto -c -k --norsrc --noextattr --keepParent "$app" target/bundled/Patina-app-macos.zip
# Beside the app, for whoever is given only the zip: which Patina it is, where it comes from, and where its
# songs, sounds and manual are
about=$(mktemp -d)
sed "s/{version}/$version/" scripts/start-here.txt > "$about/Start here.txt"
printf '\nThe licenses of everything built into Patina are in Patina.app/Contents/Resources/licenses.\n' >> "$about/Start here.txt"
zipped="$PWD/target/bundled/Patina-app-macos.zip"
(cd "$about" && zip -q -X "$zipped" "Start here.txt")
echo "$app and target/bundled/Patina-app-macos.zip, version $version"

#!/usr/bin/env bash
# Build the native AUv2 Audio Unit, wrap it in Patina.component, install it
# where Logic Pro / GarageBand scan, and (with --validate) run auval against
# it. Wired into install-plugins.sh so the AU always matches the code.
#
# --ship makes the zip a release carries, for Apple Silicon and Intel, and
# installs and validates the plugin unpacked from that zip.
#
# PATINA_TEST=1 in front builds "Patina Test" instead, a plugin of its own that
# leaves an installed Patina alone.
set -euo pipefail
cd "$(dirname "$0")/.."

ship=false validate=false
case "${1:-}" in
    "") ;;
    --validate) validate=true ;;
    --ship) ship=true validate=true ;;
    *) echo "usage: scripts/bundle-au.sh [--validate | --ship]" >&2; exit 2 ;;
esac

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "Audio Units are macOS-only; skipping."
    exit 0
fi

# Component identity: one bundle, a component for each plug-in. The codes and
# names must match src/stage.rs, type and manufacturer src/au/mod.rs.
AU_TYPE="aumu"
AU_MANU="Saur"
synth="Ptna" guitar="PtGt" piano="PtPn"
name="Patina" id="com.sauers.patina.component" view_factory="PatinaAUViewFactory"
if [[ -n "${PATINA_TEST:-}" ]]; then
    synth="Ptst" guitar="TsGt" piano="TsPn"
    name="Patina Test" id="com.sauers.patina-test.component" view_factory="PatinaTestAUViewFactory"
fi

# 0.1.0 -> 0x000100 -> 256, the integer AudioComponents version format
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r vmaj vmin vpat <<<"$version"
version_int=$(( (vmaj << 16) | (vmin << 8) | vpat ))

echo "[$(date '+%Y-%m-%d %H:%M:%S')] building Audio Unit $name v$version ($version_int)"
profile="${PROFILE:-release}" # CI validates a `dev` build
out="${profile/#dev/debug}"
build() { CARGO_INCREMENTAL=0 cargo build --profile "$profile" --no-default-features --features au "$@"; }
if $ship; then
    build --target aarch64-apple-darwin --target x86_64-apple-darwin
else
    build
fi

bundle="target/bundled/$name.component"
python3 -I scripts/remove.py "$bundle"
mkdir -p "$bundle/Contents/MacOS"
if $ship; then
    lipo -create -output "$bundle/Contents/MacOS/Patina" \
        "target/aarch64-apple-darwin/$out/libpatina.dylib" "target/x86_64-apple-darwin/$out/libpatina.dylib"
    python3 -I scripts/thank_you_notes.py au "$bundle/Contents/Resources/licenses" aarch64-apple-darwin x86_64-apple-darwin
else
    cp "target/$out/libpatina.dylib" "$bundle/Contents/MacOS/Patina"
fi
printf 'BNDL????' > "$bundle/Contents/PkgInfo"

# component SUBTYPE NAME DESCRIPTION
component() {
    cat <<COMPONENT
		<dict>
			<key>description</key>
			<string>$3</string>
			<key>factoryFunction</key>
			<string>PatinaAUFactory</string>
			<key>manufacturer</key>
			<string>$AU_MANU</string>
			<key>name</key>
			<string>Sauers: $2</string>
			<key>sandboxSafe</key>
			<true/>
			<key>subtype</key>
			<string>$1</string>
			<key>tags</key>
			<array>
				<string>Synthesizer</string>
			</array>
			<key>type</key>
			<string>$AU_TYPE</string>
			<key>version</key>
			<integer>$version_int</integer>
		</dict>
COMPONENT
}

cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleDisplayName</key>
	<string>$name</string>
	<key>CFBundleExecutable</key>
	<string>Patina</string>
	<key>CFBundleIdentifier</key>
	<string>$id</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>$name</string>
	<key>CFBundlePackageType</key>
	<string>BNDL</string>
	<!-- The AU view bridge resolves our Cocoa view factory through the
	     bundle; naming it here is how working AUv2 plugins expose it. -->
	<key>NSPrincipalClass</key>
	<string>$view_factory</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>AudioComponents</key>
	<array>
$(component "$synth" "$name" "Circuit-modeled polyphonic synthesizer with tape, spring, and germanium fuzz")
$(component "$guitar" "$name Guitar" "Steel-string and nylon-string guitar, from the pick to the room")
$(component "$piano" "$name Piano" "Felt piano and concert grand, from the hammers to the room")
	</array>
</dict>
</plist>
PLIST

codesign --force --sign - "$bundle"

components_dir="$HOME/Library/Audio/Plug-Ins/Components"
mkdir -p "$components_dir"
python3 -I scripts/remove.py "$components_dir/$name.component"
if $ship; then
    zip="target/bundled/${name// /-}-AudioUnit-macos.zip"
    # Extended attributes would become ._ files, and those break the signature
    # for whoever unpacks with unzip. So unzip it is here, too.
    ditto -c -k --norsrc --noextattr --keepParent "$bundle" "$zip"
    unzip -q "$zip" -d "$components_dir"
    codesign --verify --strict "$components_dir/$name.component"
else
    cp -R "$bundle" "$components_dir/"
fi
echo "[$(date '+%Y-%m-%d %H:%M:%S')] installed $name.component -> $components_dir"

# Nudge the component registrar so hosts see the new build immediately
killall -9 AudioComponentRegistrar 2>/dev/null || true

for subtype in "$synth" "$guitar" "$piano"; do
    if $validate; then
        auval -v "$AU_TYPE" "$subtype" "$AU_MANU"
    fi
    if $ship; then
        echo "And the Intel half, through Rosetta:"
        arch -x86_64 auval -v "$AU_TYPE" "$subtype" "$AU_MANU"
    fi
done

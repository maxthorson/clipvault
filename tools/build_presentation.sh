#!/bin/bash
# Build the owner-Mac demo from an existing locked runtime without network access.
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}
export PYTHONDONTWRITEBYTECODE=1 HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1
unset PYTHONPATH CLIPVAULT_FAKE_PROVIDERS
P="$PWD/build/Presentation"
bundle=com.clipvault.presentation
target=Clipvault.app
if [[ ${1:-} == --context ]]; then
  P="$PWD/build/Highlights"
  bundle=com.clipvault.context
  target=Clipvault-Context.app
elif [[ ${1:-} == --games ]]; then
  P="$PWD/build/Highlights"
  bundle=com.clipvault.games
  target=Clipvault-Games.app
elif [[ ${1:-} == --highlights ]]; then
  P="$PWD/build/Highlights"
  bundle=com.clipvault.highlights
fi
T="$PWD/build/verification"
base="$PWD/build/macos/Clipvault.app"
test -x "$base/Contents/Resources/backend/bin/python"
mkdir -p "$P"/{Library,Clips,Import} "$T"
export CLANG_MODULE_CACHE_PATH="$T/clang" SWIFTPM_MODULECACHE_OVERRIDE="$T/mod"
swift build --package-path native --scratch-path "$T/swift" -c release --disable-sandbox -debug-info-format none
stage=$(mktemp -d "$T/package.XXXXXX")
app="$stage/Clipvault.app"
ditto "$base" "$app"
backend="$app/Contents/Resources/backend"
cp "$T/swift/release/Clipvault" "$app/Contents/MacOS/Clipvault"
cp native/Resources/Info.plist "$app/Contents/Info.plist"
cp native/Resources/Clipvault.icns "$app/Contents/Resources/Clipvault.icns"
plutil -replace CFBundleIdentifier -string "$bundle" "$app/Contents/Info.plist"
plutil -insert ClipvaultPresentation -bool YES "$app/Contents/Info.plist"
pkg="$backend/lib/python3.12/site-packages/clipvault"
rsync -a --delete --exclude __pycache__ src/clipvault/ "$pkg/"
find "$pkg" -name '*.pyc' -delete
for wrapper in "$backend/bin/clipvault" "$backend/bin/clipvault-engine"; do
  sed -i '' 's|bin/python" -m|bin/python" -B -m|;s|BIN_DIR/python" -m|BIN_DIR/python" -B -m|' "$wrapper"
done
codesign --force --deep --sign - "$app"
if [[ ! -e "$P/Library/models" && ! -L "$P/Library/models" ]]; then
  ln -s "$HOME/Library/Application Support/ClipVault/models" "$P/Library/models"
fi
if [[ ${1:-} != --games && ${1:-} != --context ]]; then
  "$backend/bin/clipvault" --data-dir "$P/Library" configure "$P/Clips"
  "$backend/bin/clipvault" --data-dir "$P/Library" models status
fi
codesign --verify --deep --strict "$app"
if [[ -d "$P/$target" ]]; then mv "$P/$target" "$stage/prior.app"; fi
mv "$app" "$P/$target"
echo "Ready in $P"

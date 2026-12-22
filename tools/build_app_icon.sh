#!/bin/bash
# Draw native/Resources/Clipvault.icns from the FilmSafe view used in the app.
# Run this after changing the mark, then commit the icon.
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode-beta.app/Contents/Developer}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
src=native/Sources/ClipVaultApp
xcrun swiftc -swift-version 5 -target arm64-apple-macos15.0 -o "$work/draw" \
  tools/app_icon/main.swift "$src/VaultMark.swift" "$src/DesignSystem.swift" "$src/Models.swift"
"$work/draw" "$work/Clipvault.iconset"
iconutil -c icns "$work/Clipvault.iconset" -o native/Resources/Clipvault.icns
echo "Wrote native/Resources/Clipvault.icns"

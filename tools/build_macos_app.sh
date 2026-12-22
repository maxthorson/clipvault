#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BUILD_ROOT=${CLIPVAULT_BUILD_DIR:-"$ROOT/build/macos"}
APP="$BUILD_ROOT/Clipvault.app"
CONTENTS="$APP/Contents"
BACKEND="$CONTENTS/Resources/backend"
FFMPEG_PREFIX=${CLIPVAULT_FFMPEG_PREFIX:-"$ROOT/build/ffmpeg-macos-arm64"}
UV_CACHE_DIR=${UV_CACHE_DIR:-"/private/tmp/clipvault-uv-cache"}
DEVELOPER_DIR=${DEVELOPER_DIR:-"/Applications/Xcode-beta.app/Contents/Developer"}
export UV_CACHE_DIR DEVELOPER_DIR
export CLANG_MODULE_CACHE_PATH=${CLANG_MODULE_CACHE_PATH:-"/private/tmp/clipvault-clang-cache"}
export SWIFTPM_MODULECACHE_OVERRIDE=${SWIFTPM_MODULECACHE_OVERRIDE:-"/private/tmp/clipvault-swift-cache"}

case "$BUILD_ROOT" in
    "$ROOT"/build/*|/private/tmp/*) ;;
    *) echo "Refusing unsafe app build directory: $BUILD_ROOT" >&2; exit 2 ;;
esac
for executable in ffmpeg ffprobe; do
    if [ ! -x "$FFMPEG_PREFIX/bin/$executable" ]; then
        echo "Missing bundled $executable. Run tools/build_ffmpeg_macos.sh first." >&2
        exit 3
    fi
done
if [ ! -f "$ROOT/requirements-macos.lock" ]; then
    echo "Missing requirements-macos.lock" >&2
    exit 4
fi

mkdir -p "$BUILD_ROOT"
rm -rf "$APP"
swift build --package-path "$ROOT/native" -c release --disable-sandbox
SWIFT_BIN=$(swift build --package-path "$ROOT/native" -c release --disable-sandbox --show-bin-path)

uv python install 3.12 --managed-python
PYTHON_BIN=$(uv python find 3.12 --managed-python --resolve-links)
PYTHON_ROOT=$(CDPATH= cd -- "$(dirname -- "$PYTHON_BIN")/.." && pwd)

mkdir -p "$CONTENTS/MacOS" "$CONTENTS/Resources"
cp "$SWIFT_BIN/Clipvault" "$CONTENTS/MacOS/Clipvault"
strip -S "$CONTENTS/MacOS/Clipvault"
cp "$ROOT/native/Resources/Info.plist" "$CONTENTS/Info.plist"
cp "$ROOT/native/Resources/Clipvault.icns" "$CONTENTS/Resources/Clipvault.icns"
ditto "$PYTHON_ROOT" "$BACKEND"
ln -sf python3.12 "$BACKEND/bin/python"
# This is a private, disposable copy of python-build-standalone owned by the app.
# Remove its host-installation guard so locked packages can be installed into the copy.
rm "$BACKEND/lib/python3.12/EXTERNALLY-MANAGED"
uv pip install \
    --python "$BACKEND/bin/python" \
    --system \
    --requirement "$ROOT/requirements-macos.lock"
uv pip install \
    --python "$BACKEND/bin/python" \
    --system \
    --no-deps \
    "$ROOT"
for script in "$BACKEND"/bin/*; do
    if [ -f "$script" ] && [ "$(head -c 2 "$script")" = "#!" ]; then
        rm "$script"
    fi
done
cat >"$BACKEND/bin/clipvault" <<'EOF'
#!/bin/sh
BIN_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$BIN_DIR/python" -B -m clipvault.cli "$@"
EOF
cat >"$BACKEND/bin/clipvault-engine" <<'EOF'
#!/bin/sh
BIN_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$BIN_DIR/python" -B -m clipvault "$@"
EOF
chmod +x "$BACKEND/bin/clipvault" "$BACKEND/bin/clipvault-engine"
find "$BACKEND/lib/python3.12/site-packages" -name direct_url.json -delete
cp "$FFMPEG_PREFIX/bin/ffmpeg" "$FFMPEG_PREFIX/bin/ffprobe" "$BACKEND/bin/"
ditto "$FFMPEG_PREFIX/licenses" "$CONTENTS/Resources/licenses"

PATH="$BACKEND/bin:/usr/bin:/bin" "$BACKEND/bin/python" -c \
    'import clipvault, mlx, mlx_vlm, mlx_whisper, mlx_embedding_models'
PATH="$BACKEND/bin:/usr/bin:/bin" "$BACKEND/bin/python" -m clipvault.cli \
    --data-dir "$BUILD_ROOT/smoke-data" --json status >/dev/null
PATH="$BACKEND/bin:/usr/bin:/bin" "$BACKEND/bin/ffmpeg" -version >/dev/null
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"
echo "Built $APP"

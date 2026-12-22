#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=9.0.2
ARCHIVE="ffmpeg-${VERSION}.tar.xz"
URL="https://ffmpeg.org/releases/${ARCHIVE}"
SHA256=8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e
BUILD_ROOT=${CLIPVAULT_FFMPEG_BUILD_DIR:-"$ROOT/build/ffmpeg-build"}
PREFIX=${CLIPVAULT_FFMPEG_PREFIX:-"$ROOT/build/ffmpeg-macos-arm64"}
ARCHIVE_PATH="$BUILD_ROOT/$ARCHIVE"
SOURCE="$BUILD_ROOT/ffmpeg-${VERSION}"
STAGE="$BUILD_ROOT/stage"
INSTALL_PREFIX=/clipvault-ffmpeg

case "$BUILD_ROOT" in
    "$ROOT"/build/*|/private/tmp/*) ;;
    *) echo "Refusing unsafe FFmpeg build directory: $BUILD_ROOT" >&2; exit 2 ;;
esac
case "$PREFIX" in
    "$ROOT"/build/*|/private/tmp/*) ;;
    *) echo "Refusing unsafe FFmpeg prefix: $PREFIX" >&2; exit 2 ;;
esac

mkdir -p "$BUILD_ROOT"
if [ ! -f "$ARCHIVE_PATH" ]; then
    curl -L --fail --show-error "$URL" -o "$ARCHIVE_PATH"
fi
ACTUAL=$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')
if [ "$ACTUAL" != "$SHA256" ]; then
    echo "FFmpeg checksum mismatch: expected $SHA256, got $ACTUAL" >&2
    exit 3
fi

rm -rf "$SOURCE" "$STAGE" "$PREFIX"
tar -xf "$ARCHIVE_PATH" -C "$BUILD_ROOT"
cd "$SOURCE"
./configure \
    --prefix="$INSTALL_PREFIX" \
    --arch=arm64 \
    --target-os=darwin \
    --cc=clang \
    --disable-autodetect \
    --disable-debug \
    --disable-doc \
    --disable-network \
    --disable-ffplay \
    --enable-videotoolbox \
    --disable-gpl \
    --disable-nonfree \
    --disable-shared \
    --enable-static \
    --enable-pic \
    --enable-ffmpeg \
    --enable-ffprobe
make -j"$(sysctl -n hw.logicalcpu)"
make install DESTDIR="$STAGE"
ditto "$STAGE$INSTALL_PREFIX" "$PREFIX"

mkdir -p "$PREFIX/licenses/ffmpeg"
cp COPYING.LGPLv2.1 LICENSE.md "$PREFIX/licenses/ffmpeg/"
for executable in ffmpeg ffprobe; do
    if otool -L "$PREFIX/bin/$executable" | grep -E '/opt/homebrew|/usr/local' >/dev/null; then
        echo "$executable has a non-system dynamic dependency" >&2
        otool -L "$PREFIX/bin/$executable" >&2
        exit 4
    fi
done
if "$PREFIX/bin/ffmpeg" -buildconf 2>&1 | grep -E -- '--enable-(gpl|nonfree)' >/dev/null; then
    echo "FFmpeg build unexpectedly enables GPL or nonfree components" >&2
    exit 5
fi
echo "Built LGPL-only FFmpeg at $PREFIX"

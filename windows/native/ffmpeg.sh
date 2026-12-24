#!/bin/bash
# ffmpeg.sh mac|win|linux: the FFmpeg libraries and programs Clipvault ships.
#
# LGPL 2.1 or later only: no GPL part, no nonfree part, no encoder but the plain
# ones. dav1d (BSD) is linked in, because FFmpeg's own AV1 decoder needs a
# graphics card. Everything is a shared library, so anyone can replace it.
#
# The two source archives are downloaded once and must match sources.sha256. To
# build without a network, put them in the sources folder first.
#
#   CLIPVAULT_NATIVE   where to build and install, instead of this folder
#   CLIPVAULT_JOBS     how many compilers at once, 6 unless set
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
target=${1:-}
case $target in mac|win|linux) ;; *) echo "usage: ffmpeg.sh mac|win|linux" >&2; exit 2 ;; esac
root=${CLIPVAULT_NATIVE:-$here}
jobs=${CLIPVAULT_JOBS:-6}
sources=$root/build/sources work=$root/build/$target out=$root/out/$target/ffmpeg
ffmpeg=ffmpeg-9.0.2 dav1d=dav1d-1.5.5

need() { for tool in "$@"; do command -v "$tool" >/dev/null || { echo "$tool is missing" >&2; exit 1; }; done; }
need meson ninja nasm pkg-config make shasum tar
if [ "$target" = win ]; then need x86_64-w64-mingw32-gcc; elif [ "$target" = mac ]; then need clang; else need gcc; fi

mkdir -p "$sources"
fetch() { [ -f "$sources/$1" ] || { curl --fail --location --proto '=https' --output "$sources/$1.part" "$2" && mv "$sources/$1.part" "$sources/$1"; }; }
fetch $ffmpeg.tar.xz "https://ffmpeg.org/releases/$ffmpeg.tar.xz"
fetch $dav1d.tar.bz2 "https://code.videolan.org/videolan/dav1d/-/archive/1.5.5/$dav1d.tar.bz2"
(cd "$sources" && shasum -a 256 --check --strict "$here/sources.sha256")

rm -rf "$work" "$out"
mkdir -p "$work/build" "$out"
tar -xf "$sources/$ffmpeg.tar.xz" -C "$work"
tar -xf "$sources/$dav1d.tar.bz2" -C "$work"

cross=()
[ "$target" = win ] && cross=(--cross-file "$here/mingw.cross")
(cd "$work" && meson setup dav1d "$dav1d" ${cross[@]+"${cross[@]}"} --prefix "$work/deps" --libdir lib --buildtype release \
    --default-library static -Denable_tools=false -Denable_tests=false -Dxxhash_muxer=disabled -Dlogging=false > dav1d.log \
    && ninja -C dav1d -j "$jobs" install >> dav1d.log)

options=(
    --disable-autodetect --disable-gpl --disable-nonfree --disable-debug --disable-doc --disable-network
    --enable-shared --disable-static --disable-avdevice --disable-ffplay --enable-ffmpeg --enable-ffprobe
    --enable-libdav1d --pkg-config=pkg-config --pkg-config-flags=--static
    --disable-encoders --enable-encoder=mjpeg,pcm_s16le,pcm_f32le,rawvideo,wrapped_avframe
    --disable-muxers --enable-muxer=image2,image2pipe,mjpeg,mp4,mov,matroska,wav,null,rawvideo,pcm_s16le,pcm_f32le
)
# FFmpeg writes these options into its libraries. The Windows ones are given
# away, so nothing in them may name this folder.
if [ "$target" = win ]; then
    prefix=/clipvault
    options+=(--arch=x86_64 --target-os=mingw32 --enable-cross-compile --cross-prefix=x86_64-w64-mingw32-
        --enable-d3d11va --enable-dxva2 --enable-w32threads "--extra-ldflags=-static -Wl,--no-insert-timestamp")
elif [ "$target" = linux ]; then
    # For development and tests in a Linux container. Nothing for Linux is released.
    prefix=$out
    options+=(--cc=gcc --enable-pic)
else
    prefix=$out
    options+=(--cc=clang --enable-videotoolbox --enable-audiotoolbox "--install-name-dir=$out/lib")
fi
cd "$work/build"
PKG_CONFIG_LIBDIR=$work/deps/lib/pkgconfig "../$ffmpeg/configure" "--prefix=$prefix" "${options[@]}" > configure.log 2>&1 || { tail -20 configure.log >&2; exit 1; }
grep '^License: LGPL version 2.1 or later$' configure.log
make -j "$jobs" > make.log 2>&1 || { tail -20 make.log >&2; exit 1; }
if [ "$target" = win ]; then
    make install "DESTDIR=$work/stage" > install.log 2>&1
    cp -R "$work/stage/clipvault/." "$out"
    # Direct3D 12 is not built in, and mingw-w64 11 lacks a header this one needs.
    rm "$out/include/libavutil/hwcontext_d3d12va.h"
else
    make install > install.log 2>&1
fi
mkdir -p "$out/licenses"
cp "../$ffmpeg/COPYING.LGPLv2.1" "$out/licenses/ffmpeg.txt"
cp "../$dav1d/COPYING" "$out/licenses/dav1d.txt"

if [ "$target" = win ]; then
    for file in "$out"/bin/*.dll "$out"/bin/*.exe; do
        if LC_ALL=C grep -aqF -e "$HOME" -e "$root" "$file"; then echo "A personal path is in $(basename "$file")" >&2; exit 1; fi
        # Windows has these. Anything else would have to be shipped too.
        odd=$(x86_64-w64-mingw32-objdump -p "$file" | sed -n 's/.*DLL Name: //p' | tr 'A-Z' 'a-z' | grep -vE '^(av|sw)[a-z]+-[0-9]+\.dll$|^(kernel32|msvcrt|user32|ole32|oleaut32|bcrypt|shell32|psapi|shlwapi|gdi32|advapi32|ws2_32|secur32)\.dll$|^api-ms-win-crt-' || true)
        [ -z "$odd" ] || { echo "$(basename "$file") also needs: $odd" >&2; exit 1; }
    done
fi
echo "Done: $out"

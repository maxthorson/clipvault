# . windows/native/env.sh mac|win|linux    Points cargo at the FFmpeg that ffmpeg.sh built.
_native=${CLIPVAULT_NATIVE:-$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd -P)}
export FFMPEG_DIR=$_native/out/$1/ffmpeg
if [ "$1" = win ]; then
    # clang reads FFmpeg's headers for the bindings, with mingw's own headers. Its
    # x86 intrinsics clash with mingw's, and FFmpeg's headers do not use them.
    _mingw=$(x86_64-w64-mingw32-gcc -print-sysroot)
    for _dir in "$_mingw/x86_64-w64-mingw32/include" "$_mingw/include" "$(dirname "$(x86_64-w64-mingw32-gcc -print-file-name=libkernel32.a)")/../include"; do
        [ -f "$_dir/windows.h" ] && break
    done
    export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--target=x86_64-w64-mingw32 -I$_dir -D_X86INTRIN_H_INCLUDED -D__X86INTRIN_H -D__IMMINTRIN_H -D__AMXINTRIN_H -D__AMXCOMPLEXINTRIN_H"
    export CARGO_BUILD_TARGET=x86_64-pc-windows-gnu
    unset _mingw _dir
fi
unset _native
[ -f "$FFMPEG_DIR/include/libavcodec/avcodec.h" ] || echo "Run windows/native/ffmpeg.sh $1 first" >&2

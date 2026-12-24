#!/bin/bash
# programs.sh tesseract|llama|whisper: the other Windows programs Clipvault ships.
#
# Builds the exact commits below and refuses others. Each result is a folder that
# ../installer/package.sh takes: the program, the libraries it needs, its licences.
#
#   CLIPVAULT_NATIVE   where to build and install, instead of this folder
#   CLIPVAULT_JOBS     how many compilers at once, 6 unless set
#   CLIPVAULT_ENG      tesseract: the eng.traineddata to ship, checked against the hash below
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
part=${1:-}
case $part in tesseract|llama|whisper) ;; *) echo "usage: programs.sh tesseract|llama|whisper" >&2; exit 2 ;; esac
root=${CLIPVAULT_NATIVE:-$here}
jobs=${CLIPVAULT_JOBS:-6}
sources=$root/build/sources work=$root/build/win-$part
# From tessdata_fast 4.1.0. Another version reads differently.
eng=7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2
need() { for tool in "$@"; do command -v "$tool" >/dev/null || { echo "$tool is missing" >&2; exit 1; }; done; }
need git cmake ninja patch shasum x86_64-w64-mingw32-g++

# fetch FOLDER ADDRESS TAG COMMIT
fetch() {
    [ -d "$sources/$1" ] || git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$3" "$2" "$sources/$1"
    [ "$(git -C "$sources/$1" rev-parse HEAD)" = "$4" ] || { echo "$1 is not the commit this was written for" >&2; exit 1; }
    [ -z "$(git -C "$sources/$1" status --porcelain)" ] || { echo "$sources/$1 has changes" >&2; exit 1; }
}
# Runs a step, and shows the end of its log if it fails.
step() { local log=$work/$1.log; shift; "$@" > "$log" 2>&1 || { tail -30 "$log" >&2; exit 1; }; }

mkdir -p "$sources"
rm -rf "$work"
mkdir -p "$work"
cd "$work"
# The compiler writes source paths into programs. These are given away, so none may name this folder.
map="-ffile-prefix-map=$root=/clipvault"
common=(-G Ninja "-DCMAKE_TOOLCHAIN_FILE=$here/mingw.cmake" -DCMAKE_BUILD_TYPE=Release)

if [ $part = tesseract ]; then
    name=tesseract
    out=$root/out/win/$name
    fetch leptonica https://github.com/DanBloomberg/leptonica 1.87.0 13275a278eb55b5746e33f95fbf5a2c8f604b3ab
    fetch tesseract https://github.com/tesseract-ocr/tesseract 5.5.5 4292f6890aa86ef64eba32090358f40f69dd6d28
    [ "$(shasum -a 256 "${CLIPVAULT_ENG:?name the eng.traineddata to ship}" | cut -d' ' -f1)" = $eng ] || { echo "another eng.traineddata than the one tested" >&2; exit 1; }
    common+=("-DCMAKE_C_FLAGS=$map" "-DCMAKE_CXX_FLAGS=$map" -DBUILD_SHARED_LIBS=OFF)
    # No image formats beyond BMP and PNM: Clipvault writes nothing else.
    step leptonica cmake "${common[@]}" -S "$sources/leptonica" -B leptonica "-DCMAKE_INSTALL_PREFIX=$work/deps" -DBUILD_PROG=OFF -DSW_BUILD=OFF \
        -DENABLE_ZLIB=OFF -DENABLE_PNG=OFF -DENABLE_GIF=OFF -DENABLE_JPEG=OFF -DENABLE_TIFF=OFF -DENABLE_WEBP=OFF -DENABLE_OPENJPEG=OFF
    step leptonica-build ninja -C leptonica -j "$jobs" install
    # The manifest makes Windows treat paths as UTF-8.
    printf '1 24 "%s/utf8.manifest"\n' "$here" > manifest.rc
    x86_64-w64-mingw32-windres manifest.rc -O coff -o manifest.o
    # Tesseract asks for Ws2_32, and only Windows and the Mac ignore the capital.
    mkdir libraries
    cp "$(x86_64-w64-mingw32-gcc -print-file-name=libws2_32.a)" libraries/libWs2_32.a
    step tesseract cmake "${common[@]}" -S "$sources/tesseract" -B tesseract "-DCMAKE_INSTALL_PREFIX=/clipvault" \
        "-DLeptonica_DIR=$work/deps/lib/cmake/leptonica" -DLEPT_TIFF_RESULT=1 -DBUILD_TRAINING_TOOLS=OFF -DDISABLE_ARCHIVE=ON \
        -DDISABLE_CURL=ON -DDISABLE_TIFF=ON -DENABLE_NATIVE=OFF -DOPENMP_BUILD=OFF -DGRAPHICS_DISABLED=ON -DENABLE_CCACHE=OFF \
        "-DCMAKE_EXE_LINKER_FLAGS=-static -s $work/manifest.o -L$work/libraries"
    step tesseract-build ninja -C tesseract -j "$jobs" tesseract
    rm -rf "$out"; mkdir -p "$out/tessdata" "$out/licenses"
    cp "$(find tesseract -name tesseract.exe | head -1)" "$out/"
    cp "$CLIPVAULT_ENG" "$out/tessdata/eng.traineddata"
    cp "$sources/tesseract/LICENSE" "$out/licenses/tesseract.txt"
    cp "$sources/leptonica/leptonica-license.txt" "$out/licenses/leptonica.txt"
else
    need glslc
    fetch vulkan-headers https://github.com/KhronosGroup/Vulkan-Headers vulkan-sdk-1.4.370.0 ca4ece43971296ea761ab4d80425b2bdc142db71
    fetch spirv-headers https://github.com/KhronosGroup/SPIRV-Headers vulkan-sdk-1.4.370.0 fb1379425b16e58dcbdda7be0f8604a7f5cdce78
    vulkan=$sources/vulkan-headers/include
    step spirv cmake -G Ninja -S "$sources/spirv-headers" -B spirv "-DCMAKE_INSTALL_PREFIX=$work/deps"
    step spirv-install ninja -C spirv install
    # No Vulkan SDK: the import library is made from the headers.
    { echo "LIBRARY vulkan-1.dll"; echo EXPORTS
      grep -oE "VKAPI_CALL vk[A-Za-z0-9]+\(" "$vulkan/vulkan/vulkan_core.h" | sed 's/VKAPI_CALL //;s/(//' \
        | grep -vE "(KHR|EXT|NV|AMD|INTEL|GOOGLE|QCOM|ARM|FUCHSIA|HUAWEI|NVX|VALVE|SEC|MESA|IMG|LUNARG|OHOS|QNX)$" | sort -u; } > vulkan-1.def
    x86_64-w64-mingw32-dlltool -d vulkan-1.def -l libvulkan-1.a
    # mingw-w64 11, which Ubuntu 24.04 has, does not know this part of Windows 10 yet. The values are Microsoft's.
    printf '#include <windows.h>\nTHREAD_POWER_THROTTLING_STATE known;\n' > known.c
    : > missing.h
    x86_64-w64-mingw32-gcc -D_WIN32_WINNT=0x0A00 -c known.c -o known.o 2> /dev/null || cat > missing.h <<'H'
#define THREAD_POWER_THROTTLING_CURRENT_VERSION 1
#define THREAD_POWER_THROTTLING_EXECUTION_SPEED 1
typedef struct { unsigned long Version, ControlMask, StateMask; } THREAD_POWER_THROTTLING_STATE;
H
    # Not -static: that fails with "multiple definition of _Unwind_Resume".
    # Windows 10 is the oldest Clipvault runs on.
    common+=(-DBUILD_SHARED_LIBS=ON -DGGML_BACKEND_DL=ON -DGGML_NATIVE=OFF -DGGML_CPU_ALL_VARIANTS=ON -DGGML_OPENMP=OFF -DGGML_CCACHE=OFF
        -DGGML_VULKAN=ON "-DVulkan_INCLUDE_DIR=$vulkan" "-DVulkan_LIBRARY=$work/libvulkan-1.a" "-DVulkan_GLSLC_EXECUTABLE=$(command -v glslc)"
        "-DSPIRV-Headers_DIR=$work/deps/share/cmake/SPIRV-Headers" "-DCMAKE_C_FLAGS=$map -D_WIN32_WINNT=0x0A00 -include $work/missing.h"
        "-DCMAKE_CXX_FLAGS=$map -D_WIN32_WINNT=0x0A00 -include $work/missing.h -isystem$work/deps/include")
    if [ $part = llama ]; then
        name=llama-server
        fetch llama https://github.com/ggml-org/llama.cpp v1.2.0 7b923e60af99239b876f33c192b736623ab573cf
        options=(-DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_UI=OFF)
        license=llama.cpp
        source=$sources/llama
    else
        name=whisper-cli
        fetch whisper https://github.com/ggml-org/whisper.cpp v1.9.6 96ec4d9823e9d0211944172da35f9f29134af990
        # Its answers do not say how likely it was that nobody spoke. The engine needs that.
        cp -R "$sources/whisper" whisper
        step patch patch -d whisper -p1 --forward --input "$here/whisper.patch"
        source=$work/whisper
        options=(-DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_EXAMPLES=ON)
        license=whisper.cpp
    fi
    out=$root/out/win/$name
    step configure cmake "${common[@]}" "${options[@]}" -S "$source" -B build
    # All of ggml's processor variants are loaded at run time, so the program does not pull them in.
    step build cmake --build build -j "$jobs"
    rm -rf "$out"; mkdir -p "$out/licenses"
    cp "$(find build -name $name.exe | head -1)" "$out/"
    find build -name 'ggml*.dll' -exec cp {} "$out/" \;
    cp "$source/LICENSE" "$out/licenses/$license.txt"
    # The rest of what these name, over and over until nothing new turns up.
    while :; do
        added=
        for file in "$out"/*.exe "$out"/*.dll; do
            for library in $(x86_64-w64-mingw32-objdump -p "$file" | sed -n 's/.*DLL Name: //p'); do
                [ -e "$out/$library" ] && continue
                found=$(find build -name "$library" | head -1)
                [ -n "$found" ] || { found=$(x86_64-w64-mingw32-g++ -print-file-name="$library"); [ -f "$found" ] || continue; }
                cp "$found" "$out/"; added=1
            done
        done
        [ -n "$added" ] || break
    done
    x86_64-w64-mingw32-strip "$out"/*.exe "$out"/*.dll
fi

find "$out" -name '*.exe' -o -name '*.dll' | while read -r file; do
    if LC_ALL=C grep -aqF -e "$HOME/" -e "$root" "$file"; then echo "A personal path is in $(basename "$file")" >&2; exit 1; fi
done
echo "Done: $out"

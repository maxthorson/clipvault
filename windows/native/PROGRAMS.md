# Tesseract, llama.cpp and whisper.cpp for Windows

Commands that worked on the owner's Mac on December 23, 2026, with Homebrew's mingw-w64 14.
They were run one at a time, not as a script, and the programs have never run on Windows.
Turn them into scripts like `ffmpeg.sh`, with source checksums, before a release. `$N` is this folder
and `$OUT` a folder outside git. Record the exact source archives and their hashes at that point.

## Tesseract 5.5.5 with Leptonica 1.87.0

Static, no image formats beyond BMP and PNM, so ClipVault writes PPM or BMP crops.
The manifest makes Windows treat paths as UTF-8.

```sh
cmake -G Ninja -S leptonica-1.87.0 -B lept -DCMAKE_TOOLCHAIN_FILE=$N/mingw.cmake -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=$OUT/deps -DBUILD_SHARED_LIBS=OFF -DBUILD_PROG=OFF -DSW_BUILD=OFF -DENABLE_ZLIB=OFF \
  -DENABLE_PNG=OFF -DENABLE_GIF=OFF -DENABLE_JPEG=OFF -DENABLE_TIFF=OFF -DENABLE_WEBP=OFF -DENABLE_OPENJPEG=OFF
ninja -C lept install
printf '1 24 "%s/utf8.manifest"\n' "$N" > tess.rc && x86_64-w64-mingw32-windres tess.rc -O coff -o tess-manifest.o
cmake -G Ninja -S tesseract-5.5.5 -B tess -DCMAKE_TOOLCHAIN_FILE=$N/mingw.cmake -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=$OUT/tess -DLeptonica_DIR=$OUT/deps/lib/cmake/leptonica -DLEPT_TIFF_RESULT=1 \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_TRAINING_TOOLS=OFF -DDISABLE_ARCHIVE=ON -DDISABLE_CURL=ON -DDISABLE_TIFF=ON \
  -DENABLE_NATIVE=OFF -DOPENMP_BUILD=OFF -DGRAPHICS_DISABLED=ON -DENABLE_CCACHE=OFF \
  "-DCMAKE_EXE_LINKER_FLAGS=-static -s $PWD/tess-manifest.o"
ninja -C tess install
```

Ship the same `eng.traineddata` as the Mac app. Another version reads differently.

## llama.cpp v1.2.0 (b13368) and whisper.cpp 1.9.6

They need the Vulkan and SPIR-V headers and `glslc`, but no Vulkan SDK: the import library is made from
the headers. Keep the two in separate folders, because their ggml versions differ.

```sh
VH=<folder that holds vulkan/vulkan_core.h>
(echo "LIBRARY vulkan-1.dll"; echo EXPORTS
 grep -oE "VKAPI_CALL vk[A-Za-z0-9]+\(" $VH/vulkan/vulkan_core.h | sed 's/VKAPI_CALL //;s/(//' \
 | grep -vE "(KHR|EXT|NV|AMD|INTEL|GOOGLE|QCOM|ARM|FUCHSIA|HUAWEI|NVX|VALVE|SEC|MESA|IMG|LUNARG|OHOS|QNX)$" | sort -u) > vulkan-1.def
x86_64-w64-mingw32-dlltool -d vulkan-1.def -l libvulkan-1.a
C="-G Ninja -DCMAKE_TOOLCHAIN_FILE=$N/mingw.cmake -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON
  -DGGML_BACKEND_DL=ON -DGGML_NATIVE=OFF -DGGML_CPU_ALL_VARIANTS=ON -DGGML_OPENMP=OFF -DGGML_VULKAN=ON
  -DVulkan_INCLUDE_DIR=$VH -DVulkan_LIBRARY=$PWD/libvulkan-1.a -DVulkan_GLSLC_EXECUTABLE=$(command -v glslc)
  -DSPIRV-Headers_DIR=<folder of SPIRV-HeadersConfig.cmake>
  -DCMAKE_CXX_FLAGS=-isystem<include folder of the SPIR-V headers>"
cmake -S whisper.cpp-1.9.6 -B whisper $C -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_EXAMPLES=ON
cmake --build whisper --target whisper-cli ggml-vulkan
cmake -S llama.cpp -B llama $C -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_UI=OFF
cmake --build llama --target llama-server ggml-vulkan
```

- The spike's toolchain file for these two also had `add_compile_definitions(_WIN32_WINNT=0x0A00)`.
- Do not link with `-static`: it fails with "multiple definition of `_Unwind_Resume`". Ship `libstdc++-6.dll`,
  `libgcc_s_seh-1.dll` and `libwinpthread-1.dll` beside the programs.
- Check that the built `llama-server.exe` accepts pictures (`--mmproj`) before relying on it.

## Installer

`../installer/package.sh` makes `ClipVault-Setup.exe` from the programs `../build-release.sh` built and a folder that
holds `ffmpeg` (what `ffmpeg.sh` makes), `tesseract` (with `tessdata`), `llama-server` and `whisper-cli`. Each has its
program, the libraries it needs and a `licenses` folder. It stops if a file, a licence or a library is missing.

On December 24, 2026 it was tried with other FFmpeg and Tesseract builds, and with stand-ins for llama.cpp and
whisper.cpp. A 64-bit copy of the installer installed, updated and uninstalled under Wine. The real one is a 32-bit
program, which that Wine could not start.

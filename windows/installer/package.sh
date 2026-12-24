#!/bin/bash
# package.sh: puts ClipVault-Setup.exe together from programs that are already built.
#
#   CLIPVAULT_PROGRAMS  a folder with ffmpeg, tesseract, llama-server and whisper-cli, each holding what its program
#                       needs and a licenses folder. See ../native/PROGRAMS.md
#   CARGO_TARGET_DIR    where build-release.sh built, instead of ../target
#
# Stops if a part is missing: an installer without one would only fail on the tester's computer.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
programs=${CLIPVAULT_PROGRAMS:?name the folder of the Windows programs}
output=${CARGO_TARGET_DIR:-$here/../target}
built=$output/x86_64-pc-windows-gnu/release
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$here/../Cargo.toml" "$here/../crates/cv-app/Cargo.toml" | head -1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
command -v makensis >/dev/null || { echo "makensis is missing" >&2; exit 1; }

package=$output/installer
rm -rf "$package"
mkdir -p "$package/app/licenses"
cp "$here/setup.nsi" "$here/clipvault.ico" "$package/"
cd "$package"
need() { for file in "$@"; do [ -s "$file" ] || { echo "$file is missing" >&2; exit 1; }; done; }

need "$built/clipvault.exe" "$built/clipvault-engine.exe"
cp "$built/clipvault.exe" app/ClipVault.exe
cp "$built/clipvault-engine.exe" app/
x86_64-w64-mingw32-objdump -h app/ClipVault.exe | grep -q '\.rsrc' || { echo "ClipVault.exe has no icon" >&2; exit 1; }
# FFmpeg's libraries are loaded by the app too, and Tesseract looks for tessdata beside itself.
cp "$programs"/ffmpeg/bin/*.dll "$programs"/ffmpeg/bin/ffmpeg.exe "$programs"/ffmpeg/bin/ffprobe.exe app/
cp -R "$programs/tesseract/tesseract.exe" "$programs/tesseract/tessdata" app/
# These two carry different versions of the same libraries, so each has a folder.
cp -R "$programs/llama-server" "$programs/whisper-cli" app/
need app/avcodec-*.dll app/ffmpeg.exe app/ffprobe.exe app/tesseract.exe app/tessdata/eng.traineddata \
    app/llama-server/llama-server.exe app/llama-server/ggml-vulkan.dll \
    app/whisper-cli/whisper-cli.exe app/whisper-cli/ggml-vulkan.dll
rm -rf app/llama-server/licenses app/whisper-cli/licenses
for part in ffmpeg tesseract llama-server whisper-cli; do
    need "$programs/$part/licenses/"*
    cp "$programs/$part/licenses/"* app/licenses/
done
cp "$here/../../LICENSE" app/licenses/clipvault.txt

# Every library a program names has to be in the package or be part of Windows.
windows='^(advapi32|bcrypt|bcryptprimitives|cfgmgr32|combase|comctl32|comdlg32|crypt32|d3d11|d3d12|d3dcompiler_47|dwmapi|dxgi|gdi32|imm32|iphlpapi|kernel32|mmdevapi|msimg32|msvcrt|ntdll|ole32|oleaut32|opengl32|powrprof|propsys|psapi|rpcrt4|secur32|setupapi|shell32|shlwapi|uiautomationcore|user32|userenv|uxtheme|version|winmm|ws2_32)\.dll$|^api-ms-win-(core|crt)-'
wrong=0
while read -r file; do
    for library in $(x86_64-w64-mingw32-objdump -p "$file" | sed -n 's/.*DLL Name: //p' | tr 'A-Z' 'a-z' | sort -u); do
        [ -n "$(find "$(dirname "$file")" -maxdepth 1 -iname "$library")" ] && continue
        # The graphics driver brings Vulkan. Without it, llama.cpp and whisper.cpp leave this file out and use the processor.
        [ "$library" = vulkan-1.dll ] && [ "$(basename "$file")" = ggml-vulkan.dll ] && continue
        echo "$library" | grep -qE "$windows" || { echo "$file also needs $library" >&2; wrong=1; }
    done
    if LC_ALL=C grep -aqF -e "$HOME/" "$file"; then echo "A personal path is in $file" >&2; wrong=1; fi
done < <(find app -name '*.exe' -o -name '*.dll')
[ $wrong = 0 ] || exit 1

makensis -V2 "-DVERSION=$version" setup.nsi
echo "Done: $package/ClipVault-Setup.exe, $(wc -c < ClipVault-Setup.exe | tr -d ' ') bytes"

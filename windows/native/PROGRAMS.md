# Tesseract, llama.cpp and whisper.cpp for Windows

`programs.sh tesseract`, `programs.sh llama` and `programs.sh whisper` build them from fixed commits, for `package.sh`.

- **Tesseract 5.5.5 with Leptonica 1.87.0** is one static program. It reads only BMP and PNM, so ClipVault writes PPM
  or BMP crops. Name the language data with `CLIPVAULT_ENG`. The script accepts only `eng.traineddata` of tessdata_fast
  4.1.0, which Ubuntu's `tesseract-ocr-eng` holds. Compare it with the Mac's before a release: another version reads
  differently.
- **llama.cpp v1.2.0 (b13368) and whisper.cpp 1.9.6** use the graphics card through Vulkan and the processor without
  it. They need `glslc`, but no Vulkan SDK. Each has its own folder, because their ggml versions differ.
- Do not link those two with `-static`: it fails with "multiple definition of `_Unwind_Resume`".
- Check that the built `llama-server.exe` accepts pictures (`--mmproj`) before relying on it.

## Installer

`../installer/package.sh` makes `ClipVault-Setup.exe` from the programs `../build-release.sh` built and a folder that
holds `ffmpeg` (what `ffmpeg.sh` makes), `tesseract` (with `tessdata`), `llama-server` and `whisper-cli`. Each has its
program, the libraries it needs and a `licenses` folder. It stops if a file, a licence or a library is missing.

On December 24, 2026 it was tried with other FFmpeg and Tesseract builds, and with stand-ins for llama.cpp and
whisper.cpp. A 64-bit copy of the installer installed, updated and uninstalled under Wine. The real one is a 32-bit
program, which that Wine could not start.

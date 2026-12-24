# Tesseract, llama.cpp and whisper.cpp for Windows

`programs.sh tesseract`, `programs.sh llama` and `programs.sh whisper` build them from fixed commits, for `package.sh`.

- **Tesseract 5.5.5 with Leptonica 1.87.0** is one static program. It reads only BMP and PNM, so ClipVault writes PPM
  or BMP crops. Name the language data with `CLIPVAULT_ENG`. The script accepts only `eng.traineddata` of tessdata_fast
  4.1.0, which Ubuntu's `tesseract-ocr-eng` holds. Compare it with the Mac's before a release: another version reads
  differently.
- **llama.cpp v1.2.0 (b13368) and whisper.cpp 1.9.6** use the graphics card through Vulkan and the processor without
  it. They need `glslc`, but no Vulkan SDK. Each has its own folder, because their ggml versions differ.
- `whisper.patch` adds `no_speech_prob` and `avg_logprob` to each part of whisper.cpp's JSON. The engine leaves out
  "Thank you." and the like where the model doubted that anyone spoke. An unpatched program works, but keeps them.
- Do not link those two with `-static`: it fails with "multiple definition of `_Unwind_Resume`".
- `llama-server.exe` accepts `--mmproj` and every other option the engine uses. Under Wine it does not close after
  `--version` or `--help`. The engine uses neither, and it does close when a model cannot be loaded.
- whisper.cpp ran its own tiny test model under Wine, on the processor. Neither has used a graphics card.

## Installer

`../installer/package.sh` makes `ClipVault-Setup.exe` from the programs `../build-release.sh` built and a folder that
holds `ffmpeg` (what `ffmpeg.sh` makes), `tesseract` (with `tessdata`), `llama-server` and `whisper-cli`. Each has its
program, the libraries it needs and a `licenses` folder. It stops if a file, a licence or a library is missing.

On December 24, 2026 the real programs, built in an Ubuntu 24.04 container, made a 41 MB installer. A 64-bit copy of it
installed and uninstalled under Wine, and the installed app ran. The real installer is a 32-bit program, which that Wine
could not start. It installed silently on a Windows 11 laptop the same day, and the app and every program in it ran there.

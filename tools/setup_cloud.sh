#!/bin/bash
# setup_cloud.sh: prepares a Linux machine, such as a Claude cloud session, to work
# on Clipvault. Run it once from the repository root.
#
# It installs what the Python tests and the Windows build need. Nothing here can run
# the Mac app or the MLX models. It downloads no model files and touches no library.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname)" = Linux ] || { echo "This is for Linux. On a Mac or a PC, follow docs/CLOUD_SESSION.md." >&2; exit 1; }
sudo=; [ "$(id -u)" = 0 ] || sudo=sudo

$sudo apt-get update -q
$sudo env DEBIAN_FRONTEND=noninteractive apt-get install -qy ffmpeg tesseract-ocr tesseract-ocr-eng build-essential \
    clang libclang-dev cmake ninja-build meson nasm pkg-config mingw-w64 nsis curl xz-utils bzip2 \
    libasound2-dev libgl1 libxkbcommon-dev libwayland-dev mesa-vulkan-drivers
# C++ threads need the posix variant of mingw.
for tool in gcc g++; do
    $sudo update-alternatives --set x86_64-w64-mingw32-$tool /usr/bin/x86_64-w64-mingw32-$tool-posix || true
done

command -v uv >/dev/null || curl -LsSf https://astral.sh/uv/install.sh | sh
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
uv sync --locked --python 3.12 --extra dev --extra watch
# The picture libraries normally come with the "mlx" extra, which is for Apple computers.
uv pip install numpy Pillow opencv-python-headless huggingface-hub

command -v rustup >/dev/null || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
if [ -f windows/rust-toolchain.toml ]; then (cd windows && rustup toolchain install); fi

echo
echo "Ready. Python tests:"
echo "  CLIPVAULT_DATA_DIR=\$(mktemp -d) .venv/bin/python -m pytest -q"
echo "Windows work is on the windows-rust branch. Read docs/CLOUD_SESSION.md."

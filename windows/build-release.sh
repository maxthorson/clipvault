#!/bin/sh
# Builds the release programs for Windows, or for another target given as the first argument.
#
# The compiler writes source paths into programs. This replaces the ones that name the
# person who builds, then checks that none is left.
set -eu
windows=$(cd "$(dirname "$0")" && pwd -P)
target=${1:-x86_64-pc-windows-gnu}
output=${CARGO_TARGET_DIR:-$windows/target}
cargo_home=${CARGO_HOME:-$HOME/.cargo}
case $output in /*) ;; *) output=$PWD/$output ;; esac

# The last match wins, so the longer paths come last.
flags=
c_flags=
for pair in "$HOME=~" "$output=/target" "$cargo_home=/cargo" "$(dirname "$windows")=/clipvault"; do
    flags="$flags${flags:+$(printf '\037')}--remap-path-prefix=$pair"
    c_flags="$c_flags -ffile-prefix-map=$pair"
done
export CARGO_ENCODED_RUSTFLAGS="$flags"
export "CFLAGS_$(echo "$target" | tr - _)=$c_flags"
export CARGO_TARGET_DIR="$output"

cd "$windows"
cargo build --release --locked --target "$target" --bins -j "${CLIPVAULT_JOBS:-6}"

found=0
for program in "$output/$target/release"/*.exe "$output/$target/release/clipvault-engine"; do
    [ -f "$program" ] || continue
    if LC_ALL=C grep -aqF -e "$HOME" -e "$(dirname "$windows")" "$program"; then
        echo "A personal path is still in $(basename "$program")" >&2
        found=1
    else
        echo "$(basename "$program"): $(wc -c < "$program" | tr -d ' ') bytes, no personal paths"
    fi
done
exit $found

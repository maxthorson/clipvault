#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
APP=${CLIPVAULT_APP_PATH:-"$ROOT/build/macos/Clipvault.app"}
BACKEND="$APP/Contents/Resources/backend"
MODELS_ROOT=${CLIPVAULT_MODELS_ROOT:-"$HOME/Library/Application Support/Clipvault/models"}
DATA_DIR=${CLIPVAULT_SOAK_DATA_DIR:-"$ROOT/evaluation/baseline_runs/packaged_soak100_data"}
RESULTS=${CLIPVAULT_SOAK_RESULTS:-"$ROOT/evaluation/baseline_runs/packaged_soak100_results.jsonl"}

if [ ! -x "$BACKEND/bin/python" ] || [ ! -x "$BACKEND/bin/ffmpeg" ]; then
    echo "Missing packaged runtime at $APP; run tools/build_macos_app.sh first." >&2
    exit 2
fi
if [ ! -d "$MODELS_ROOT" ]; then
    echo "Missing local model cache: $MODELS_ROOT" >&2
    exit 3
fi

export CLIPVAULT_USE_INSTALLED=1
export HF_HUB_OFFLINE=1
export TRANSFORMERS_OFFLINE=1
export PATH="$BACKEND/bin:/usr/bin:/bin"

exec /usr/bin/time -l "$BACKEND/bin/python" "$ROOT/tools/run_mlx_baseline.py" \
    --selection "$ROOT/evaluation/control_selection.csv" \
    --data-dir "$DATA_DIR" \
    --results "$RESULTS" \
    --models-root "$MODELS_ROOT" \
    "$@"

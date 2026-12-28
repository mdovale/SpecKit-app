#!/bin/sh
# Build the Web prototype into a scratch directory. Nothing generated is
# written back into this source tree.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
SCRATCH=${SPECKIT_WEB_SCRATCH:-/tmp/speckit-webhost}
PYODIDE_SRC=${SPECKIT_PYODIDE_DIR:-}
WHEEL=${SPECKIT_WHEEL:-}
ENGINE=${SPECKIT_ENGINE:-"$ROOT/../engine/spike_engine.py"}
FIXTURE=${SPECKIT_FIXTURE:-}
LAYOUT=${SPECKIT_LAYOUT:-}
FONT=${SPECKIT_FONT:-}
NATIVE_PYTHON=${SPECKIT_NATIVE_PYTHON:-}
PYTHON_LIB=${SPECKIT_PYTHON_LIB:-}
PYTHON_SPIKE=${SPECKIT_PYTHON_SPIKE:-"$ROOT/../python"}
WASM_BINDGEN=${WASM_BINDGEN:-wasm-bindgen}
TARGET_DIR=${CARGO_TARGET_DIR:-"$SCRATCH/target"}

if [ -z "$PYODIDE_SRC" ] || [ -z "$WHEEL" ] || [ -z "$FIXTURE" ] || [ -z "$LAYOUT" ] || [ -z "$FONT" ] || [ -z "$NATIVE_PYTHON" ] || [ -z "$PYTHON_LIB" ]; then
  echo "set SPECKIT_PYODIDE_DIR, SPECKIT_WHEEL, SPECKIT_FIXTURE, SPECKIT_LAYOUT, SPECKIT_FONT, SPECKIT_NATIVE_PYTHON and SPECKIT_PYTHON_LIB" >&2
  exit 2
fi

export CARGO_TARGET_DIR="$TARGET_DIR"
WWW="$SCRATCH/www"
NATIVE="$WWW/native"
mkdir -p "$WWW/pkg" "$NATIVE" "$SCRATCH/exchange"

cd "$ROOT"
cargo build --target wasm32-unknown-unknown --release
"$WASM_BINDGEN" --target web --out-dir "$WWW/pkg" \
  "$TARGET_DIR/wasm32-unknown-unknown/release/spike_web.wasm"

cp "$ROOT/www/index.html" "$ROOT/www/app.js" "$ROOT/www/worker.mjs" "$ROOT/www/check.js" "$WWW/"
cp "$ENGINE" "$WWW/spike_engine.py"
cp "$WHEEL" "$WWW/speckit-1.1.0-py3-none-any.whl"
cp "$FIXTURE" "$WWW/fixture.npy"
cp "$LAYOUT" "$WWW/layout.json"
cp "$FONT" "$WWW/DejaVuSans.ttf"

if [ ! -e "$WWW/pyodide" ]; then
  ln -s "$PYODIDE_SRC" "$WWW/pyodide"
fi

"$NATIVE_PYTHON" "$ROOT/write_native.py" \
  --engine "$ENGINE" \
  --fixture "$FIXTURE" \
  --layout "$LAYOUT" \
  --font "$FONT" \
  --out "$NATIVE" \
  --render-crate "$ROOT/../render"

PYTHONPATH="$PYTHON_LIB:$PYTHON_SPIKE:$ROOT/../engine" \
  "$NATIVE_PYTHON" "$ROOT/generate_sessions.py" \
  --out "$WWW" \
  --fixture "$FIXTURE" \
  --layout "$LAYOUT" \
  --wheel "$WHEEL" \
  --python-lib "$PYTHON_LIB" \
  --python-spike "$PYTHON_SPIKE" \
  --engine "$ROOT/../engine"

python3 - "$WWW/unsupported-schema.speckitsession" <<'PY'
import sys, zipfile
path = sys.argv[1]
with zipfile.ZipFile(path, "w") as archive:
    archive.writestr("session.json", '{"schema":"speckit-session-spike/unsupported"}')
PY

echo "built $WWW"

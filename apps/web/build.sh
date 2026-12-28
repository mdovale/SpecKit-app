#!/bin/sh
# Assemble the static Web site. Generated files stay in the output directory.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
APP=$(CDPATH= cd -- "$ROOT/../.." && pwd)

OUT=${SPECKIT_WEB_OUT:-}
PYODIDE_SRC=${SPECKIT_PYODIDE_DIR:-}
WHEEL=${SPECKIT_WHEEL:-}
WASM_BINDGEN=${WASM_BINDGEN:-}
TARGET_DIR=${CARGO_TARGET_DIR:-}
CHECK=0
FIXTURE=${SPECKIT_FIXTURE:-}
REFERENCE=${SPECKIT_REFERENCE:-}

usage() {
  echo "usage: build.sh --out DIR --pyodide DIR --wheel FILE --wasm-bindgen FILE [--target-dir DIR] [--check --fixture FILE --reference FILE]" >&2
}

while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT=$2; shift 2 ;;
    --pyodide) PYODIDE_SRC=$2; shift 2 ;;
    --wheel) WHEEL=$2; shift 2 ;;
    --wasm-bindgen) WASM_BINDGEN=$2; shift 2 ;;
    --target-dir) TARGET_DIR=$2; shift 2 ;;
    --check) CHECK=1; shift ;;
    --fixture) FIXTURE=$2; shift 2 ;;
    --reference) REFERENCE=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument $1" >&2; usage; exit 2 ;;
  esac
done

need() {
  name=$1
  value=$2
  if [ -z "$value" ]; then
    echo "$name is missing" >&2
    exit 2
  fi
}

need "the output folder" "$OUT"
need "the Pyodide folder" "$PYODIDE_SRC"
need "the SpecKit wheel" "$WHEEL"
need "wasm-bindgen" "$WASM_BINDGEN"
if [ "$CHECK" -eq 1 ]; then
  need "the check fixture" "$FIXTURE"
  need "the check reference" "$REFERENCE"
fi
if [ -z "$TARGET_DIR" ]; then
  TARGET_DIR="$OUT/target"
fi

EXPECTED_WHEEL=c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a
EXPECTED_FIXTURE=8067d1f523e897f6a25b60c561b63b0ae3c05345732ebc52839b1aa61a154378

sha256() {
  shasum -a 256 "$1" | awk '{print $1}'
}

need_hash() {
  path=$1
  expected=$2
  actual=$(sha256 "$path")
  if [ "$actual" != "$expected" ]; then
    echo "$path SHA-256 is $actual, expected $expected" >&2
    exit 1
  fi
}

if [ ! -x "$WASM_BINDGEN" ]; then
  echo "wasm-bindgen is missing at $WASM_BINDGEN" >&2
  exit 2
fi
if [ "$("$WASM_BINDGEN" --version)" != "wasm-bindgen 0.2.131" ]; then
  echo "wasm-bindgen must be 0.2.131" >&2
  exit 2
fi
if [ ! -f "$WHEEL" ]; then
  echo "the SpecKit wheel is missing at $WHEEL" >&2
  exit 2
fi
if [ ! -d "$PYODIDE_SRC" ]; then
  echo "the Pyodide folder is missing at $PYODIDE_SRC" >&2
  exit 2
fi

need_hash "$WHEEL" "$EXPECTED_WHEEL"
if [ "$CHECK" -eq 1 ]; then
  need_hash "$FIXTURE" "$EXPECTED_FIXTURE"
fi

python3 - "$PYODIDE_SRC" <<'PY'
import hashlib, json, sys
from pathlib import Path
root = Path(sys.argv[1])
lock_path = root / "pyodide-lock.json"
lock = json.loads(lock_path.read_text())
if lock.get("info", {}).get("python") != "3.14.2":
    raise SystemExit("Pyodide lock is not Python 3.14.2")
runtime = {
    "pyodide.mjs": "1bb8cc14f9405aaa7cd4e00c12edd0a8539de9cc026618d6ee5a9663f367dc70",
    "pyodide.asm.mjs": "22514b8be6980e28a02c8b1d6387ce8dfe666fc4edf8d547cff5dce29ff4d972",
    "pyodide.asm.wasm": "e14d49ceca9b4a0e274ea918f3a898de2d3880b6e5573a6cfe1a2267ecc70329",
    "python_stdlib.zip": "2bd3394a145bfbbe5bbc9d9d6ab9136abbb986c6fef6c142b3a2962227aa5c28",
    "pyodide-lock.json": "5dc2fc119108bc148c7457dc86e7675b5c87e1cafd420b9c34c1eaef7b36c010",
}
for name, expected in runtime.items():
    digest = hashlib.sha256((root / name).read_bytes()).hexdigest()
    if digest != expected:
        raise SystemExit(f"{name} SHA-256 is {digest}, expected {expected}")
for package in ("numpy", "scipy", "micropip", "packaging"):
    rec = lock["packages"][package]
    digest = hashlib.sha256((root / rec["file_name"]).read_bytes()).hexdigest()
    if digest != rec["sha256"]:
        raise SystemExit(f"{rec['file_name']} SHA-256 is {digest}, expected {rec['sha256']}")
print("Pyodide hashes match the published lock and runtime files")
PY

export PATH="${HOME}/.cargo/bin:${PATH}"
export CARGO_TARGET_DIR="$TARGET_DIR"
WWW="$OUT/www"
rm -rf "$WWW"
mkdir -p "$WWW/pkg" "$WWW/pyodide" "$OUT/exchange"

cargo build --manifest-path "$APP/crates/web/Cargo.toml" --target wasm32-unknown-unknown --release
"$WASM_BINDGEN" --target web --out-dir "$WWW/pkg" \
  "$TARGET_DIR/wasm32-unknown-unknown/release/speckit_web.wasm"

cp "$ROOT/www/index.html" "$ROOT/www/app.css" \
  "$ROOT/www/app.js" "$ROOT/www/runtime.js" "$ROOT/www/host.worker.mjs" \
  "$ROOT/www/worker.mjs" "$ROOT/www/sw.js" "$WWW/"
cp "$APP/engine/speckit_engine.py" "$WWW/speckit_engine.py"
cp "$WHEEL" "$WWW/speckit-1.1.0-py3-none-any.whl"

for name in pyodide.mjs pyodide.asm.mjs pyodide.asm.wasm python_stdlib.zip pyodide-lock.json \
  numpy-2.4.6-cp314-cp314-pyemscripten_2026_0_wasm32.whl \
  scipy-1.18.0-cp314-cp314-pyemscripten_2026_0_wasm32.whl \
  micropip-0.11.1-py3-none-any.whl \
  packaging-26.1-py3-none-any.whl
do
  cp "$PYODIDE_SRC/$name" "$WWW/pyodide/$name"
done

if [ "$CHECK" -eq 1 ]; then
  mkdir -p "$WWW/check"
  cp "$ROOT/check/check.html" "$ROOT/check/check.js" "$ROOT/check/fresh.js" "$ROOT/check/measure.html" "$ROOT/check/measure.js" "$WWW/check/"
  cp "$FIXTURE" "$WWW/check/fixture.npy"
  cp "$REFERENCE" "$WWW/check/reference.json"
fi

python3 - "$WWW" <<'PY'
import hashlib, json, os, sys
from pathlib import Path
root = Path(sys.argv[1])
skip_prefixes = ("check/",)
files = []
for dirpath, _, filenames in os.walk(root):
    for name in filenames:
        path = Path(dirpath) / name
        rel = str(path.relative_to(root)).replace(os.sep, "/")
        if rel == "sw.js" or rel == "sw-manifest.json" or rel.startswith(skip_prefixes):
            continue
        files.append("./" + rel)
files.sort()
digest = hashlib.sha256()
for rel in files:
    digest.update(rel.encode())
    digest.update((root / rel[2:]).read_bytes())
cache = "speckit-web-" + digest.hexdigest()[:16]
sw = (root / "sw.js").read_text()
if "__SPECKIT_WEB_CACHE__" not in sw:
    raise SystemExit("sw.js is missing the cache name placeholder")
(root / "sw.js").write_text(sw.replace("__SPECKIT_WEB_CACHE__", cache))
files.append("./sw.js")
files.append("./sw-manifest.json")
manifest = {"cache": cache, "files": files}
(root / "sw-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
print(f"site files {len(files)} cache {cache}")
PY

echo "built $WWW"

#!/bin/sh
# Prepare the cached CPython engine tree used by the Xcode build.
# Usage: apps/macos/build-engine.sh /path/to/speckit-1.1.0-py3-none-any.whl
#
# Downloads the pinned standalone CPython 3.14.2, checks hashes, installs the
# pinned packages with hashes, copies licenses, and signs every compiled file.

set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO=$(CDPATH= cd -- "$ROOT/../.." && pwd)
WHEEL=${1:-${SPECKIT_WHEEL:-}}
if [ -z "$WHEEL" ]; then
  echo "usage: apps/macos/build-engine.sh /path/to/speckit-1.1.0-py3-none-any.whl" >&2
  exit 2
fi

SCRATCH=${SPECKIT_MACOS_SCRATCH:-$ROOT/build/scratch}
CACHE="$ROOT/build/engine"
DOWNLOADS="$SCRATCH/downloads"
IDENTITY=${SPECKIT_CODESIGN_IDENTITY:--}
WHEEL_SHA=c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a
PY_URL="https://github.com/astral-sh/python-build-standalone/releases/download/20260127/cpython-3.14.2%2B20260127-aarch64-apple-darwin-install_only.tar.gz"
PY_SHA=e8891a012ad178d7afc0db4dcad611d6156e6402947578fc91acbbdf1930eebd
PY_TGZ="$DOWNLOADS/cpython-3.14.2+20260127-aarch64-apple-darwin-install_only.tar.gz"

if [ "${SPECKIT_CODESIGN_TIMESTAMP:-0}" = 1 ]; then
  TIMESTAMP=--timestamp
else
  TIMESTAMP=--timestamp=none
fi

echo "$WHEEL_SHA  $WHEEL" | shasum -a 256 -c -

mkdir -p "$DOWNLOADS" "$SCRATCH"
if [ ! -f "$PY_TGZ" ]; then
  echo "downloading CPython 3.14.2"
  curl -fL --retry 3 -o "$PY_TGZ" "$PY_URL"
fi
echo "$PY_SHA  $PY_TGZ" | shasum -a 256 -c -

rm -rf "$CACHE"
mkdir -p "$CACHE"
tar -xzf "$PY_TGZ" -C "$CACHE"
# The archive unpacks to python/.
if [ ! -x "$CACHE/python/bin/python3.14" ]; then
  echo "the standalone archive did not contain python/bin/python3.14" >&2
  exit 1
fi

# Keep the downloaded tree relocatable.
install_name_tool -id @rpath/libpython3.14.dylib "$CACHE/python/lib/libpython3.14.dylib"

PY="$CACHE/python/bin/python3.14"
"$PY" -m pip install --disable-pip-version-check --require-hashes \
  -r "$ROOT/requirements-hashed.txt"
"$PY" -m pip install --disable-pip-version-check --no-deps "$WHEEL"

cp "$REPO/engine/speckit_engine.py" "$CACHE/speckit_engine.py"
cp "$ROOT/Engine/engine_runtime.py" "$CACHE/engine_runtime.py"
"$PY" "$ROOT/Scripts/collect_licenses.py" "$CACHE/python" "$CACHE/licenses"

# Precompile so a later run does not write __pycache__ into the signed bundle.
PYTHONDONTWRITEBYTECODE= "$PY" -m compileall -q -f "$CACHE/python/lib/python3.14" "$CACHE" || true

sign_one() {
  target=$1
  codesign --force --sign "$IDENTITY" --options runtime "$TIMESTAMP" "$target"
}

echo "signing Mach-O files in the engine cache"
find "$CACHE" -type f | while IFS= read -r file; do
  if file "$file" | grep -q 'Mach-O'; then
    sign_one "$file" >/dev/null
  fi
done

{
  echo "python_url=$PY_URL"
  echo "python_sha256=$PY_SHA"
  echo "wheel_sha256=$WHEEL_SHA"
  echo "identity=$IDENTITY"
} > "$CACHE/build.txt"

echo "engine cache ready at $CACHE"

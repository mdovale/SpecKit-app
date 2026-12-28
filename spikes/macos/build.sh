#!/bin/sh
# Build the macOS packaging prototype into a scratch directory.
# README.md lists the variables. Signing works offline unless
# SPECKIT_CODESIGN_TIMESTAMP=1 asks Apple's server to date each signature.

set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO=$(CDPATH= cd -- "$ROOT/../.." && pwd)
SCRATCH=${SPECKIT_MACOS_SCRATCH:?set SPECKIT_MACOS_SCRATCH to a scratch directory}
OUT="$SCRATCH/out"
APP="$OUT/SpecKitSpike.app"
WHEEL=${SPECKIT_WHEEL:?set SPECKIT_WHEEL to the SpecKit wheel}
IDENTITY=${SPECKIT_CODESIGN_IDENTITY:?set SPECKIT_CODESIGN_IDENTITY to a signing identity}
WHEEL_SHA=49aa83a0a29228cf58baed403f34a57fb25227e957bd6eba22b89949f754201d
PYTHON_SRC=${SPECKIT_PYTHON_ROOT:-}

if [ -z "$PYTHON_SRC" ]; then
  PYBIN=$(uv python find 3.14.2)
  PYTHON_SRC=$(CDPATH= cd -- "$(dirname "$PYBIN")/.." && pwd)
fi

if [ "${SPECKIT_CODESIGN_TIMESTAMP:-0}" = 1 ]; then
  TIMESTAMP=--timestamp
else
  TIMESTAMP=--timestamp=none
fi

echo "$WHEEL_SHA  $WHEEL" | shasum -a 256 -c -

rm -rf "$OUT"
mkdir -p "$OUT" "$SCRATCH/cache"

ENGINE_APP="$APP/Contents/XPCServices/Engine.xpc"
RES="$ENGINE_APP/Contents/Resources"
mkdir -p "$APP/Contents/MacOS" "$ENGINE_APP/Contents/MacOS" "$RES"

echo "copying CPython from $PYTHON_SRC"
ditto "$PYTHON_SRC" "$RES/python"
# Keep uv's tree unchanged. Rewrite the copy's libpython install name.
install_name_tool -id @rpath/libpython3.14.dylib "$RES/python/lib/libpython3.14.dylib"

PY="$RES/python/bin/python3.14"
"$PY" -m pip install --break-system-packages --disable-pip-version-check \
  -r "$REPO/spikes/engine/requirements-desktop.txt"
"$PY" -m pip install --break-system-packages --disable-pip-version-check "$WHEEL"

cp "$ROOT/plists/host-Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/plists/engine-Info.plist" "$ENGINE_APP/Contents/Info.plist"
cp "$REPO/spikes/engine/spike_engine.py" "$RES/spike_engine.py"
cp "$ROOT/src/engine_runtime.py" "$RES/engine_runtime.py"

clang -O2 -o "$APP/Contents/MacOS/SpecKitSpike" "$ROOT/src/host.c"
clang -O2 -o "$ENGINE_APP/Contents/MacOS/Engine" "$ROOT/src/engine.c" \
  -I "$RES/python/include/python3.14" \
  -L "$RES/python/lib" -lpython3.14 \
  -Wl,-rpath,@executable_path/../Resources/python/lib

# Record the interpreter that was copied, then drop pip caches from the bundle.
{
  echo "python_src=$PYTHON_SRC"
  echo "python_build=$(cat "$PYTHON_SRC/BUILD")"
  echo "python_version=$("$PYTHON_SRC/bin/python3.14" -c 'import sys; print(sys.version.split()[0])')"
  shasum -a 256 "$PYTHON_SRC/bin/python3.14" "$PYTHON_SRC/lib/libpython3.14.dylib"
  echo "wheel_sha256=$WHEEL_SHA"
} > "$OUT/python-build.txt"

"$PY" "$ROOT/src/collect_licenses.py" "$RES/python" "$APP/Contents/Resources/licenses"
# Also keep a copy next to the engine resources for the inventory check.
mkdir -p "$RES/licenses"
cp -R "$APP/Contents/Resources/licenses/." "$RES/licenses/"

# Precompile so a later run does not write __pycache__ into the signed bundle.
PYTHONDONTWRITEBYTECODE= "$PY" -m compileall -q -f -s "$RES" -p Resources \
  "$RES/python/lib/python3.14" "$RES" || true

sign_one() {
  target=$1
  entitlements=${2:-}
  if [ -n "$entitlements" ]; then
    codesign --force --sign "$IDENTITY" --options runtime "$TIMESTAMP" \
      --entitlements "$entitlements" "$target"
  else
    codesign --force --sign "$IDENTITY" --options runtime "$TIMESTAMP" \
      "$target"
  fi
}

echo "signing Mach-O files"
find "$APP" -type f | while IFS= read -r file; do
  if file "$file" | grep -q 'Mach-O'; then
    case "$file" in
      "$APP/Contents/MacOS/SpecKitSpike") ;;
      "$ENGINE_APP/Contents/MacOS/Engine") ;;
      *) sign_one "$file" >/dev/null ;;
    esac
  fi
done

ENTITLEMENTS=${SPECKIT_ENGINE_ENTITLEMENTS:-$ROOT/entitlements/engine.plist}
# Sign the XPC bundle with the same entitlements. codesign re-signs the
# service executable when the bundle is signed, and would otherwise drop them.
sign_one "$ENGINE_APP/Contents/MacOS/Engine" "$ENTITLEMENTS"
sign_one "$ENGINE_APP" "$ENTITLEMENTS"
sign_one "$APP/Contents/MacOS/SpecKitSpike"
sign_one "$APP"

echo "built $APP"
du -sh "$APP"

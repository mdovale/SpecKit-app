#!/bin/sh
# Copy the cached interpreter and engine modules into Engine.xpc.
set -eu

CACHE="${SRCROOT}/build/engine"
DEST="${TARGET_BUILD_DIR}/${CONTENTS_FOLDER_PATH}/Resources"
if [ ! -x "$CACHE/python/bin/python3.14" ]; then
  echo "error: The engine bundle is missing. Run apps/macos/build-engine.sh with the SpecKit wheel path." >&2
  exit 1
fi
mkdir -p "$DEST"
rm -rf "$DEST/python" "$DEST/licenses"
ditto "$CACHE/python" "$DEST/python"
ditto "$CACHE/licenses" "$DEST/licenses"
cp "$CACHE/speckit_engine.py" "$DEST/speckit_engine.py"
cp "${SRCROOT}/Engine/engine_runtime.py" "$DEST/engine_runtime.py"

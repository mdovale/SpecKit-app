#!/bin/sh
# Copy the cached engine XPC service into the app bundle.
set -eu

SRC="${SRCROOT}/build/engine/Engine.xpc"
DEST="${TARGET_BUILD_DIR}/${CONTENTS_FOLDER_PATH}/XPCServices"
if [ ! -d "$SRC" ]; then
  echo "error: The engine bundle is missing. Run apps/macos/build-engine.sh with the SpecKit wheel path." >&2
  exit 1
fi
mkdir -p "$DEST"
rm -rf "$DEST/Engine.xpc"
ditto "$SRC" "$DEST/Engine.xpc"

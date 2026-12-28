#!/bin/sh
# Copy the Debug check tool into Contents/MacOS so it can reach the XPC service.
set -eu

if [ "${CONFIGURATION}" != "Debug" ]; then
  exit 0
fi
SRC="${BUILT_PRODUCTS_DIR}/speckit-check"
DEST="${TARGET_BUILD_DIR}/${CONTENTS_FOLDER_PATH}/MacOS"
if [ ! -x "$SRC" ]; then
  echo "error: speckit-check is missing" >&2
  exit 1
fi
mkdir -p "$DEST"
cp "$SRC" "$DEST/speckit-check"
rm -rf "${TARGET_BUILD_DIR}/${CONTENTS_FOLDER_PATH}/Helpers"

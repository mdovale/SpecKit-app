#!/bin/sh
# Fail the Xcode build when the cached engine tree is missing.
set -eu

CACHE="${SRCROOT}/build/engine"
if [ ! -x "$CACHE/python/bin/python3.14" ]; then
  echo "error: The engine bundle is missing. Run apps/macos/build-engine.sh with the SpecKit wheel path." >&2
  exit 1
fi

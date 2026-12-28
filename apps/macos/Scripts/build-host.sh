#!/bin/sh
# Build the shared host static library into the Cargo target directory.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")/../../.." && pwd)
MACOS=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
export PATH="${HOME}/.cargo/bin:${PATH}"
export CARGO_TARGET_DIR="${SPECKIT_CARGO_TARGET_DIR:-$MACOS/build/cargo-target}"

PROFILE_FLAG=""
PROFILE=debug
if [ "${CONFIGURATION:-Debug}" = "Release" ]; then
  PROFILE_FLAG="--release"
  PROFILE=release
fi

cd "$ROOT"
# shellcheck disable=SC2086
cargo build -p speckit-capi $PROFILE_FLAG
test -f "$CARGO_TARGET_DIR/$PROFILE/libspeckit_host_c.a"

#!/bin/sh
# Reproduce the development-host checks that do not need a new entitlement
# search: fixture parity, signature, loaded libraries, cache writes,
# NumPy fallback, and cancellation.

set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
SCRATCH=${SPECKIT_MACOS_SCRATCH:?set SPECKIT_MACOS_SCRATCH to a scratch directory}
IDENTITY=${SPECKIT_CODESIGN_IDENTITY:?set SPECKIT_CODESIGN_IDENTITY to a signing identity}
OUT="$SCRATCH/out"
APP="$OUT/SpecKitSpike.app"
HOST="$APP/Contents/MacOS/SpecKitSpike"
ENGINE_APP="$APP/Contents/XPCServices/Engine.xpc"
PIN=${SPECKIT_PIN314:?set SPECKIT_PIN314 to the pinned Python with Numba}
WORKDIR="$SCRATCH/check"
DIGEST=8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885

if [ ! -x "$HOST" ]; then
  echo "check.sh: $HOST is missing; run spikes/macos/build.sh first" >&2
  exit 1
fi

rm -rf "$WORKDIR"
mkdir -p "$WORKDIR/ref" "$WORKDIR/app" "$WORKDIR/fallback" "$WORKDIR/broken"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS: $*"
}

echo "== fixture and pin314 reference =="
"$PIN" - "$WORKDIR" << 'PY'
import json
import sys
from pathlib import Path

import numpy as np
from speckit import SpectrumAnalyzer

work = Path(sys.argv[1])
x = np.random.default_rng(0).standard_normal(8000)
x.astype("<f8").tofile(work / "fixture.f64")
settings = dict(
    Jdes=40, Kdes=10, win="kaiser", psll=200, order=0, olap=0.5,
    scheduler="vectorized_ltf",
)
analyzer = SpectrumAnalyzer(x, fs=20.0, **settings)
digest = analyzer.spectral_plan().digest()
result = analyzer.compute()
# One interior bin: use the plan frequency nearest 1 Hz and that bin's length.
f = result.f
i = int(np.argmin(np.abs(f - 1.0)))
single = analyzer.compute_single_bin(float(f[i]), L=int(result.L[i]))
ref = work / "ref"
np.save(ref / "f.npy", result.f)
np.save(ref / "nu.npy", result.nu)
np.save(ref / "asd.npy", result.asd)
np.save(ref / "asd_dev.npy", result.asd_dev)
np.save(ref / "asd_emp_dev.npy", result.asd_emp_dev)
np.save(ref / "single_f.npy", np.atleast_1d(single.f))
np.save(ref / "single_asd.npy", np.atleast_1d(single.asd))
(ref / "meta.json").write_text(json.dumps({
    "digest": digest,
    "single_frequency_hz": float(f[i]),
    "single_index": i,
    "single_L": int(result.L[i]),
}))
print(digest)
print("single", float(f[i]), "L", int(result.L[i]))
PY

FREQ=$("$PIN" -c "import json; print(json.load(open('$WORKDIR/ref/meta.json'))['single_frequency_hz'])")
SEGL=$("$PIN" -c "import json; print(json.load(open('$WORKDIR/ref/meta.json'))['single_L'])")

echo "== check 1: fixture parity =="
"$HOST" describe --out "$WORKDIR/app/describe" > "$WORKDIR/app/describe.json"
"$HOST" compute --samples "$WORKDIR/fixture.f64" --out "$WORKDIR/app/compute" \
  > "$WORKDIR/app/compute.json"
"$HOST" single-bin --samples "$WORKDIR/fixture.f64" --frequency "$FREQ" --segment "$SEGL" \
  --out "$WORKDIR/app/single" > "$WORKDIR/app/single.json"

"$PIN" - "$WORKDIR" "$DIGEST" << 'PY'
import json
import sys
from pathlib import Path
import numpy as np

work = Path(sys.argv[1])
digest = sys.argv[2]
header = json.loads((work / "app" / "compute.json").read_text())
if header.get("plan_digest") != digest:
    raise SystemExit(f"digest {header.get('plan_digest')} != {digest}")
engine = header["engine"]
if engine["backend"] != "numba":
    raise SystemExit(f"backend {engine['backend']!r}, expected 'numba'")
arrays = header["arrays"]
loaded = {}
for i, (name, count) in enumerate(arrays):
    loaded[name] = np.fromfile(work / "app" / "compute" / f"array-{i}.f64", dtype="<f8")
    if loaded[name].size != count:
        raise SystemExit(f"{name} length {loaded[name].size} != {count}")

atol, rtol = 1e-11, 1e-9
for name in ("f", "nu", "asd", "asd_dev", "asd_emp_dev"):
    ref = np.load(work / "ref" / f"{name}.npy")
    got = loaded[name]
    if name == "asd_emp_dev":
        if not np.array_equal(np.isnan(got), np.isnan(ref)):
            raise SystemExit("asd_emp_dev NaN mask differs")
        mask = ~np.isnan(ref)
        err = np.abs(got[mask] - ref[mask])
        limit = atol + rtol * np.abs(ref[mask])
    else:
        err = np.abs(got - ref)
        limit = atol + rtol * np.abs(ref)
    if np.any(err > limit):
        i = int(np.argmax(err / limit))
        raise SystemExit(
            f"{name}: max |error| {float(err.max()):.6e} exceeds "
            f"1e-11 + 1e-9*|reference|"
        )
    print(f"{name}: max |error| {float(np.nanmax(err)):.6e}")

single = json.loads((work / "app" / "single.json").read_text())
s_arrays = {}
for i, (name, count) in enumerate(single["arrays"]):
    s_arrays[name] = np.fromfile(work / "app" / "single" / f"array-{i}.f64", dtype="<f8")
ref_asd = np.load(work / "ref" / "single_asd.npy")
got_asd = s_arrays["asd"]
err = np.abs(got_asd - ref_asd)
limit = atol + rtol * np.abs(ref_asd)
if np.any(err > limit):
    raise SystemExit(f"single bin ASD |error| {float(err.max()):.6e}")
print(f"single asd: max |error| {float(err.max()):.6e}")
print("digest", header["plan_digest"])
print("backend", engine["backend"])
PY
pass "check 1 fixture parity"

echo "== check 3: codesign and spctl =="
codesign --verify --deep --strict --verbose=2 "$APP"
python3 - "$APP" << 'PY'
import os, subprocess, sys
app = sys.argv[1]
unsigned = []
no_runtime = []
count = 0
for root, dirs, files in os.walk(app):
    for name in files:
        path = os.path.join(root, name)
        kind = subprocess.check_output(["file", path], text=True)
        if "Mach-O" not in kind:
            continue
        count += 1
        info = subprocess.run(
            ["codesign", "-dv", "--verbose=2", path],
            capture_output=True, text=True,
        )
        text = info.stderr + info.stdout
        if info.returncode != 0 or "Authority=" not in text:
            unsigned.append(path)
            continue
        if "runtime" not in text:
            no_runtime.append(path)
print(f"Mach-O files: {count}")
if unsigned:
    print("unsigned:")
    print("\n".join(unsigned[:20]))
    raise SystemExit(1)
if no_runtime:
    print("missing runtime flag:")
    print("\n".join(no_runtime[:20]))
    raise SystemExit(1)
print("every Mach-O file is signed with the runtime flag")
PY
echo "spctl (rejection is expected, because the app is not notarized):"
spctl -a -vv "$APP" || true
pass "check 3 signature listing"

echo "== check 4: cleared environment and loaded images =="
env -i "$HOST" describe > "$WORKDIR/env-i.json"
python3 -c "import json,sys; h=json.load(open('$WORKDIR/env-i.json'));
assert h['ok'] is True, h; print('env -i backend', h['engine']['backend'])"

# A long record keeps the engine alive while vmmap lists loaded images.
"$PIN" -c "import numpy as np; np.random.default_rng(1).standard_normal(8_000_000).astype('<f8').tofile('$WORKDIR/long-vmmap.f64')"
"$HOST" compute --samples "$WORKDIR/long-vmmap.f64" > "$WORKDIR/app/images.json" &
HOSTPID=$!
LIVE=""
i=0
while [ "$i" -lt 40 ]; do
  LIVE=$(pgrep -n -f "Engine.xpc/Contents/MacOS/Engine" || true)
  if [ -n "$LIVE" ]; then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done
if [ -z "$LIVE" ]; then
  fail "could not find a live engine process for the image listing"
fi
# Wait until Numba's compiler library is mapped. An earlier listing would
# miss the packages that Python loads later.
i=0
while [ "$i" -lt 100 ]; do
  vmmap "$LIVE" > "$WORKDIR/vmmap.txt" 2>/dev/null || true
  if grep -q libllvmlite.dylib "$WORKDIR/vmmap.txt"; then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done
grep -q libllvmlite.dylib "$WORKDIR/vmmap.txt" || fail "the listing missed libllvmlite.dylib"
python3 - "$APP" "$WORKDIR/vmmap.txt" << 'PY'
import os
import sys
from pathlib import Path

app = os.path.realpath(sys.argv[1])
text = Path(sys.argv[2]).read_text(errors="replace")
bad = []
seen = []
for line in text.splitlines():
    path = None
    for token in line.split():
        if token.startswith("/"):
            path = token
    if not path:
        continue
    # vmmap may redact a path component as '*'. Keep the original token too.
    real = path if "*" in path else os.path.realpath(path)
    if real in seen:
        continue
    seen.append(real)
    if not (real.endswith(".dylib") or real.endswith(".so") or real.endswith("/Engine") or real.endswith("/SpecKitSpike")):
        continue
    in_bundle = real.startswith(app + os.sep) or "SpecKitSpike.app/" in real
    if not (in_bundle or real.startswith("/usr/lib") or real.startswith("/System")):
        bad.append(real)
print(f"mapped library paths: {len(seen)}")
if bad:
    print("outside the bundle, /usr/lib and /System:")
    print("\n".join(bad))
    raise SystemExit(1)
print("no mapped library outside the bundle, /usr/lib and /System")
PY
wait "$HOSTPID" || true
pass "check 4 cleared environment and image listing"
echo "This does not prove a clean Mac: the development host still has Xcode, uv and a user library cache."

echo "== check 5: Numba cache outside the bundle =="
CACHE_HOME=$(python3 -c "import pwd,os; print(pwd.getpwuid(os.getuid()).pw_dir)")
CACHE="$CACHE_HOME/Library/Caches/org.speckit.spike.macos/numba"
echo "NUMBA_CACHE_DIR default $CACHE"
# Confirm installed kernels request a cache.
grep -n "cache=True" "$ENGINE_APP/Contents/Resources/python/lib/python3.14/site-packages/speckit/core.py" | head
BEFORE=$(mktemp)
find "$APP" -type f -print | sort > "$BEFORE"
"$HOST" compute --samples "$WORKDIR/fixture.f64" > /dev/null
AFTER=$(mktemp)
find "$APP" -type f -print | sort > "$AFTER"
if ! cmp -s "$BEFORE" "$AFTER"; then
  echo "bundle file list changed:"
  diff "$BEFORE" "$AFTER" || true
  fail "running wrote files into the signed bundle"
fi
codesign --verify --deep --strict "$APP"
if [ -d "$CACHE" ]; then
  echo "cache entries: $(find "$CACHE" -type f | wc -l | tr -d ' ')"
else
  fail "Numba cache directory was not created at $CACHE"
fi
pass "check 5 cache outside the bundle and signature still valid"

echo "== check 6: requests from several connections, then times =="
# Numba's workqueue layer aborts when two threads calculate at once.
"$HOST" compute --samples "$WORKDIR/fixture.f64" --clients 8 --repeat 3 \
  --out "$WORKDIR/app/clients" > /dev/null
for file in "$WORKDIR"/app/compute/array-*.f64; do
  cmp "$file" "$WORKDIR/app/clients/$(basename "$file")"
done
# launchd starts the engine, so it does not inherit this shell's variables.
# Clear the prototype's own cache folder to time the first compilation.
rm -rf "$CACHE"
echo "empty Numba cache:"
"$HOST" compute --samples "$WORKDIR/fixture.f64" --repeat 2 > /dev/null
pass "check 6 concurrent requests"

echo "== check 7: Numba missing and Numba unloadable =="
copy_and_resign() {
  src=$1
  dest=$2
  rm -rf "$dest"
  ditto "$src" "$dest"
}

resign_app() {
  app=$1
  engine="$app/Contents/XPCServices/Engine.xpc"
  find "$app" -type f | while IFS= read -r file; do
    if file "$file" | grep -q 'Mach-O'; then
      case "$file" in
        "$app/Contents/MacOS/SpecKitSpike"|"$engine/Contents/MacOS/Engine") ;;
        *) codesign --force --sign "$IDENTITY" --options runtime --timestamp=none "$file" >/dev/null ;;
      esac
    fi
  done
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/engine.plist" "$engine/Contents/MacOS/Engine"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/engine.plist" "$engine"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    "$app/Contents/MacOS/SpecKitSpike"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none "$app"
}

MISSING="$WORKDIR/missing/SpecKitSpike.app"
copy_and_resign "$APP" "$MISSING"
rm -rf "$MISSING/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/numba"
rm -rf "$MISSING/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/numba-"*.dist-info
resign_app "$MISSING"
"$MISSING/Contents/MacOS/SpecKitSpike" describe > "$WORKDIR/missing.json"
python3 -c "import json; h=json.load(open('$WORKDIR/missing.json'));
e=h['engine'];
assert e['backend']=='numpy_fallback', e;
assert e['fallback_reason'], e;
print('missing numba:', e['backend'], e['fallback_reason'])"

BROKEN="$WORKDIR/broken/SpecKitSpike.app"
copy_and_resign "$APP" "$BROKEN"
# Break llvmlite's native library in the copy, then re-sign.
LLVM=$(find "$BROKEN/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/llvmlite" -name 'libllvmlite.dylib' | head -1)
if [ -z "$LLVM" ]; then
  fail "libllvmlite.dylib not found in the copied bundle"
fi
echo "broken" > "$LLVM"
resign_app "$BROKEN"
"$BROKEN/Contents/MacOS/SpecKitSpike" describe > "$WORKDIR/broken.json"
python3 -c "import json; h=json.load(open('$WORKDIR/broken.json'));
e=h['engine'];
assert e['backend']=='numpy_fallback', e;
assert e['fallback_reason'], e;
print('unloadable numba:', e['backend'], e['fallback_reason'])"
pass "check 7 fallback reasons"

echo "== check 8: cancel, restart, fixture identical =="
# A long record keeps the engine busy long enough to kill it.
"$PIN" -c "import numpy as np; np.random.default_rng(1).standard_normal(8_000_000).astype('<f8').tofile('$WORKDIR/long.f64')"
"$HOST" compute --samples "$WORKDIR/long.f64" > "$WORKDIR/long.json" &
LONGPID=$!
LIVE=""
i=0
while [ "$i" -lt 40 ]; do
  LIVE=$(pgrep -n -f "Engine.xpc/Contents/MacOS/Engine" || true)
  if [ -n "$LIVE" ]; then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done
if [ -z "$LIVE" ]; then
  fail "engine was not running for the cancellation check"
fi
# Give the compute a moment to enter SpecKit before killing the service.
sleep 0.4
kill -9 "$LIVE"
wait "$LONGPID" || true
# Host must still run.
START=$(python3 -c "import time; print(time.time())")
"$HOST" compute --samples "$WORKDIR/fixture.f64" --out "$WORKDIR/app/restart" \
  > "$WORKDIR/app/restart.json"
END=$(python3 -c "import time; print(time.time())")
"$PIN" - "$WORKDIR" "$DIGEST" "$START" "$END" << 'PY'
import json, sys
from pathlib import Path
import numpy as np
work = Path(sys.argv[1])
digest = sys.argv[2]
restart = float(sys.argv[4]) - float(sys.argv[3])
first = json.loads((work / "app" / "compute.json").read_text())
second = json.loads((work / "app" / "restart.json").read_text())
if second.get("plan_digest") != digest:
    raise SystemExit("restart digest mismatch")
for i, (name, count) in enumerate(first["arrays"]):
    a = np.fromfile(work / "app" / "compute" / f"array-{i}.f64", dtype="<f8")
    b = np.fromfile(work / "app" / "restart" / f"array-{i}.f64", dtype="<f8")
    if not np.array_equal(a, b, equal_nan=True):
        raise SystemExit(f"restart array {name} differs")
print(f"restart_s {restart:.3f}")
print("fixture arrays identical after engine restart")
PY
pass "check 8 cancellation and restart"

echo "all reproduced checks passed"

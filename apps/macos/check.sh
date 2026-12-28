#!/bin/sh
# Run the Debug check tool through the same host and engine as the interface.
# Usage: apps/macos/check.sh
# SPECKIT_APP may point at SpecKit.app. Scratch files go under
# apps/macos/build/scratch/check unless SPECKIT_MACOS_SCRATCH is set.
#
# Required:
#   SPECKIT_PIN314          Python that can import numpy
#   SPECKIT_PYTHONPATH      directory that contains speckit_host
#   SPECKIT_FIXTURE         8000-sample .npy for the reference case
#   SPECKIT_ASD_REFERENCE   JSON reference arrays
#   SPECKIT_E2E             directory with record.npy, .npz, .csv, .tsv, .wav

set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
APP=${SPECKIT_APP:-$ROOT/build/DerivedData/Build/Products/Debug/SpecKit.app}
CHECK="$APP/Contents/MacOS/speckit-check"
WORKDIR=${SPECKIT_MACOS_SCRATCH:-$ROOT/build/scratch}/check
DIGEST=8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885
IDENTITY=${SPECKIT_CODESIGN_IDENTITY:--}

need() {
  name=$1
  eval "value=\${$name:-}"
  if [ -z "$value" ]; then
    echo "check.sh: set $name" >&2
    exit 2
  fi
}

need SPECKIT_PIN314
need SPECKIT_PYTHONPATH
need SPECKIT_FIXTURE
need SPECKIT_ASD_REFERENCE
need SPECKIT_E2E
PIN=$SPECKIT_PIN314
PYHOST=$SPECKIT_PYTHONPATH
FIXTURE=$SPECKIT_FIXTURE
REFJSON=$SPECKIT_ASD_REFERENCE
E2E=$SPECKIT_E2E

if [ ! -x "$CHECK" ]; then
  echo "check.sh: $CHECK is missing; build the Debug app first" >&2
  exit 1
fi

rm -rf "$WORKDIR"
mkdir -p "$WORKDIR"

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*"; }

SETTINGS="--sample-rate-hz 20 --unit V --jdes 40 --kdes 10 --win kaiser --psll 200 --order 0 --olap 0.5 --scheduler vectorized_ltf"

echo "== reference case =="
"$CHECK" create "$FIXTURE" --out "$WORKDIR/reference.speckitsession" --storage embedded $SETTINGS \
  > "$WORKDIR/reference-create.json"
"$PIN" - "$WORKDIR" "$REFJSON" "$DIGEST" << 'PY'
import json, math, sys
from pathlib import Path
work, refjson, digest = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
created = json.loads((work / "reference-create.json").read_text())
if created.get("plan_digest") != digest:
    raise SystemExit(f"digest {created.get('plan_digest')} != {digest}")
if created.get("bins") != 33:
    raise SystemExit(f"bins {created.get('bins')} != 33")
print("digest", created["plan_digest"])
print("bins", created["bins"])
print("engine", created.get("engine_label"))
PY

# Replay prints comparison; also export arrays by opening through replay JSON.
"$CHECK" replay "$WORKDIR/reference.speckitsession" > "$WORKDIR/reference-replay.json"
"$PIN" - "$WORKDIR" "$REFJSON" << 'PY'
import json, math, sys
from pathlib import Path
work, refjson = Path(sys.argv[1]), Path(sys.argv[2])
replay = json.loads((work / "reference-replay.json").read_text())
if replay.get("status") != "verified":
    raise SystemExit(replay)
ref = json.loads(refjson.read_text())
# comparison is against saved arrays, which came from this engine.
largest = 0.0
for row in replay.get("comparison") or []:
    err = abs(row.get("absolute_error") or 0.0)
    if err > largest:
        largest = err
print("replay", replay["status"], "largest_abs", largest)
print("bins", replay.get("bins"), "digest", replay.get("plan_digest"))
PY

# Compare exported table values against the JSON reference through a small helper
# that asks the check tool to export, then reads the session with Python.
PYTHONPATH="$PYHOST:$ROOT/../../python:$ROOT/../../engine" "$PIN" - "$WORKDIR" "$REFJSON" "$FIXTURE" << 'PY'
import json, sys
from pathlib import Path
import numpy as np
import speckit_host
from speckit_session import replay_session, export_session

work, refjson, fixture = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
ref = json.loads(refjson.read_text())
document = speckit_host.Document()
# Use the app-created session. Python replay uses the in-process engine.
result = replay_session(document, work / "reference.speckitsession", wheel_sha256="c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a")
if result["status"] != "verified":
    raise SystemExit(result)
reply, _ = document.call('{"op":"table"}', b"")
table = json.loads(reply)
cols = {c["name"]: c["values"] for c in table["columns"]}
atol, rtol = 1e-11, 1e-9
worst = 0.0
worst_name = ""
for name in ("f", "asd", "asd_dev", "asd_emp_dev", "nu"):
    hexes = ref[name] if name in ref else ref["arrays"][name]
    got = np.array([np.nan if v is None else v for v in cols[name]], dtype=float)
    expected = np.array([float.fromhex(h) for h in hexes], dtype=float)
    if name == "asd_emp_dev":
        mask = ~np.isnan(expected)
        err = np.abs(got[mask] - expected[mask])
        limit = atol + rtol * np.abs(expected[mask])
    else:
        err = np.abs(got - expected)
        limit = atol + rtol * np.abs(expected)
    if np.any(err > limit):
        i = int(np.argmax(err / np.maximum(limit, 1e-30)))
        raise SystemExit(f"{name} exceeds limit at {i}: {err[i]} > {limit[i]}")
    frac = float(np.max(err / np.maximum(limit, 1e-30))) if err.size else 0.0
    if frac > worst:
        worst = frac
        worst_name = name
    print(f"{name}: max |error| {float(np.nanmax(err)):.6e}, max fraction of limit {frac:.6e}")
print(f"largest fraction of limit {worst:.6e} in {worst_name}")
PY
pass "reference case"

echo "== formats, storage, calibration, time column =="
for fmt in npy npz csv tsv wav; do
  src="$E2E/record.$fmt"
  extra=""
  case "$fmt" in
    npz) extra="--channel x" ;;
    csv) extra="--csv-header absent" ;;
    tsv) extra="--channel x --csv-header present" ;;
  esac
  for storage in embedded linked; do
    out="$WORKDIR/${fmt}-${storage}.speckitsession"
    # WAV already has a rate from the file.
    # These e2e records contain one NaN, so create records a repair.
    if [ "$fmt" = wav ]; then
      "$CHECK" create "$src" --out "$out" --storage "$storage" --unit V $extra >/dev/null
    else
      "$CHECK" create "$src" --out "$out" --storage "$storage" --unit V --sample-rate-hz 20 \
        --repair interpolate_nonfinite $extra >/dev/null
    fi
    if [ "$storage" = linked ]; then
      "$CHECK" replay "$out" --source "$src" >/dev/null
    else
      "$CHECK" replay "$out" >/dev/null
    fi
    if [ "$storage" = linked ]; then
      "$CHECK" export "$out" --source "$src" --format png --out "$WORKDIR/${fmt}-${storage}.png"
      "$CHECK" export "$out" --source "$src" --format svg --out "$WORKDIR/${fmt}-${storage}.svg"
      "$CHECK" export "$out" --source "$src" --format pdf --out "$WORKDIR/${fmt}-${storage}.pdf"
      "$CHECK" export "$out" --source "$src" --format script --out "$WORKDIR/${fmt}-${storage}.py"
    else
      "$CHECK" export "$out" --format png --out "$WORKDIR/${fmt}-${storage}.png"
      "$CHECK" export "$out" --format svg --out "$WORKDIR/${fmt}-${storage}.svg"
      "$CHECK" export "$out" --format pdf --out "$WORKDIR/${fmt}-${storage}.pdf"
      "$CHECK" export "$out" --format script --out "$WORKDIR/${fmt}-${storage}.py"
    fi
  done
done
pass "formats embedded and linked"

# Calibration with a range and a NaN repair.
"$PIN" - "$WORKDIR" << 'PY'
import sys
import numpy as np
from pathlib import Path
work = Path(sys.argv[1])
x = np.random.default_rng(1).standard_normal(4000)
x[1000] = np.nan
np.save(work / "nan.npy", x)
PY
"$CHECK" create "$WORKDIR/nan.npy" --out "$WORKDIR/repair.speckitsession" --storage embedded \
  --sample-rate-hz 20 --unit V --gain 2 --offset 0.25 --repair interpolate_nonfinite \
  --start 8 --stop 3900 --jdes 40 --kdes 10 --win kaiser --psll 200 --order 0 --olap 0.5 \
  --scheduler vectorized_ltf >/dev/null
"$CHECK" replay "$WORKDIR/repair.speckitsession" >/dev/null
pass "calibration, range, NaN repair"

# Time column.
"$PIN" - "$WORKDIR" << 'PY'
import sys
import numpy as np
from pathlib import Path
work = Path(sys.argv[1])
x = np.random.default_rng(2).standard_normal(512)
t = np.arange(x.size) / 20.0
lines = ["t,x"] + [f"{ti},{xi}" for ti, xi in zip(t, x)]
(work / "time.csv").write_text("\n".join(lines) + "\n")
PY
"$CHECK" create "$WORKDIR/time.csv" --out "$WORKDIR/time.speckitsession" --storage embedded \
  --channel x --time-column t --csv-header present --unit V >/dev/null
"$CHECK" replay "$WORKDIR/time.speckitsession" >/dev/null
pass "time column"

echo "== linked source changes =="
cp "$FIXTURE" "$WORKDIR/linked.npy"
"$CHECK" create "$WORKDIR/linked.npy" --out "$WORKDIR/linked.speckitsession" --storage linked $SETTINGS >/dev/null
"$PIN" - "$WORKDIR" << 'PY'
import sys
from pathlib import Path
p = Path(sys.argv[1]) / "linked.npy"
data = bytearray(p.read_bytes())
data[-1] ^= 1
p.write_bytes(data)
PY
if "$CHECK" replay "$WORKDIR/linked.speckitsession" --source "$WORKDIR/linked.npy" > "$WORKDIR/changed.json" 2>"$WORKDIR/changed.err"; then
  fail "changed linked source should not verify"
fi
pass "changed linked source refused"

if "$CHECK" replay "$WORKDIR/linked.speckitsession" > "$WORKDIR/missing.json" 2>"$WORKDIR/missing.err"; then
  fail "missing link should not verify"
fi
pass "missing link reported"

echo "== altered digest, pin, spike schema =="
PYTHONPATH="$PYHOST" "$PIN" - "$WORKDIR" << 'PY'
import json, sys, zipfile
from io import BytesIO
from pathlib import Path

work = Path(sys.argv[1])
src = work / "reference.speckitsession"

def rewrite(member_edit):
    buf = BytesIO()
    with zipfile.ZipFile(src) as zin, zipfile.ZipFile(buf, "w") as zout:
        for info in zin.infolist():
            data = zin.read(info.filename)
            if info.filename == "session.json":
                obj = json.loads(data)
                member_edit(obj)
                data = json.dumps(obj).encode()
            zout.writestr(info, data)
    return buf.getvalue()

def digest(obj):
    obj["analyses"][-1]["plan_digest"] = "0" * 64
(work / "bad-digest.speckitsession").write_bytes(rewrite(digest))

def pin(obj):
    obj["analyses"][-1]["engine"]["versions"]["numpy"] = "0.0.0"
(work / "bad-pin.speckitsession").write_bytes(rewrite(pin))

def spike(obj):
    obj["schema"] = "speckit-session-spike/1"
(work / "spike.speckitsession").write_bytes(rewrite(spike))
PY
if "$CHECK" replay "$WORKDIR/bad-digest.speckitsession" > "$WORKDIR/bad-digest.json"; then
  fail "altered digest should mismatch"
fi
"$PIN" -c "import json; r=json.load(open('$WORKDIR/bad-digest.json')); assert r['status']=='mismatch', r; print(r['status'], r['reasons'])"
if "$CHECK" replay "$WORKDIR/bad-pin.speckitsession" > "$WORKDIR/bad-pin.json"; then
  fail "altered pin should mismatch"
fi
"$PIN" -c "import json; r=json.load(open('$WORKDIR/bad-pin.json')); assert r['status']=='mismatch', r; print(r['status'], r['reasons'])"
if "$CHECK" replay "$WORKDIR/spike.speckitsession" > "$WORKDIR/spike.json" 2>"$WORKDIR/spike.err"; then
  fail "spike schema should be refused"
fi
pass "digest, pin, and spike schema"

echo "== Python exchange =="
PYTHONPATH="$PYHOST:$ROOT/../../python:$ROOT/../../engine" "$PIN" - "$WORKDIR" "$FIXTURE" << 'PY'
import sys
from pathlib import Path
import speckit_host
from speckit_session import create_session, replay_session
work, fixture = Path(sys.argv[1]), Path(sys.argv[2])
settings = dict(Jdes=40, Kdes=10, win="kaiser", psll=200, order=0, olap=0.5, scheduler="vectorized_ltf")
create_session(
    speckit_host.Document(), fixture, work / "python.speckitsession",
    storage="embedded",
    wheel_sha256="c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a",
    sample_rate_hz=20.0, unit="V", settings=settings,
)
print("python created", work / "python.speckitsession")
PY
"$CHECK" replay "$WORKDIR/python.speckitsession" > "$WORKDIR/python-app-replay.json"
"$PIN" -c "import json; r=json.load(open('$WORKDIR/python-app-replay.json')); assert r['status']=='verified', r; print('app replayed python session')"
PYTHONPATH="$PYHOST:$ROOT/../../python:$ROOT/../../engine" "$PIN" - "$WORKDIR" << 'PY'
import sys
from pathlib import Path
import speckit_host
from speckit_session import replay_session
work = Path(sys.argv[1])
result = replay_session(
    speckit_host.Document(), work / "reference.speckitsession",
    wheel_sha256="c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a",
)
assert result["status"] == "verified", result
print("python replayed app session", result["status"])
PY
pass "Python exchange"

echo "== Numba missing and unloadable =="
copy_app() {
  rm -rf "$2"
  ditto "$1" "$2"
}
resign() {
  app=$1
  engine="$app/Contents/XPCServices/Engine.xpc"
  find "$app" -type f | while IFS= read -r file; do
    if file "$file" | grep -q 'Mach-O'; then
      codesign --force --sign "$IDENTITY" --options runtime --timestamp=none "$file" >/dev/null 2>&1 || true
    fi
  done
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/Engine.entitlements" "$engine/Contents/MacOS/Engine"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/Engine.entitlements" "$engine"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/SpecKit.entitlements" "$app/Contents/MacOS/SpecKit"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none "$app/Contents/MacOS/speckit-check"
  codesign --force --sign "$IDENTITY" --options runtime --timestamp=none \
    --entitlements "$ROOT/entitlements/SpecKit.entitlements" "$app"
}

MISSING="$WORKDIR/missing/SpecKit.app"
copy_app "$APP" "$MISSING"
rm -rf "$MISSING/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/numba"
rm -rf "$MISSING/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/numba-"*.dist-info
resign "$MISSING"
"$MISSING/Contents/MacOS/speckit-check" describe > "$WORKDIR/missing.json"
"$PIN" -c "import json; e=json.load(open('$WORKDIR/missing.json'))['engine'];
assert e['backend']=='numpy_fallback', e; assert e['fallback_reason'], e;
print('missing', e['backend'], e['fallback_reason'])"

BROKEN="$WORKDIR/broken/SpecKit.app"
copy_app "$APP" "$BROKEN"
LLVM=$(find "$BROKEN/Contents/XPCServices/Engine.xpc/Contents/Resources/python/lib/python3.14/site-packages/llvmlite" -name 'libllvmlite.dylib' | head -1)
echo broken > "$LLVM"
resign "$BROKEN"
"$BROKEN/Contents/MacOS/speckit-check" describe > "$WORKDIR/broken.json"
"$PIN" -c "import json; e=json.load(open('$WORKDIR/broken.json'))['engine'];
assert e['backend']=='numpy_fallback', e; assert e['fallback_reason'], e;
print('unloadable', e['backend'], e['fallback_reason'])"
pass "NumPy fallback reasons"

echo "== first launch times =="
CACHE="$HOME/Library/Containers/org.speckit.macos.engine/Data/Library/Caches/org.speckit.macos"
# Also clear the unsandboxed cache the check tool's engine may use.
rm -rf "$HOME/Library/Caches/org.speckit.macos" "$CACHE"
"$CHECK" warm-up > "$WORKDIR/warmup-empty.json"
"$CHECK" warm-up > "$WORKDIR/warmup-filled.json"
"$PIN" -c "import json; a=json.load(open('$WORKDIR/warmup-empty.json')); b=json.load(open('$WORKDIR/warmup-filled.json'));
print('empty', a['total_seconds']);
print('filled', b['total_seconds']);
[print(s['id'], s['seconds']) for s in a['steps']]"
pass "warm-up times"

echo "== kill engine during and between calculations =="
"$PIN" -c "import numpy as np; np.random.default_rng(1).standard_normal(8_000_000).astype('<f8').tofile('$WORKDIR/long.f64')"
# Drive a long compute through create on a large npy, then kill.
"$PIN" - "$WORKDIR" << 'PY'
import sys
import numpy as np
from pathlib import Path
work = Path(sys.argv[1])
np.save(work / "long.npy", np.random.default_rng(1).standard_normal(8_000_000))
PY
"$CHECK" create "$WORKDIR/long.npy" --out "$WORKDIR/long.speckitsession" --storage embedded \
  --sample-rate-hz 20 --unit V --jdes 40 --kdes 10 --win kaiser --psll 200 --order 0 --olap 0.5 \
  --scheduler vectorized_ltf > "$WORKDIR/long-create.json" &
LONGPID=$!
LIVE=""
i=0
while [ "$i" -lt 50 ]; do
  LIVE=$(pgrep -n -f "Engine.xpc/Contents/MacOS/Engine" || true)
  if [ -n "$LIVE" ]; then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done
[ -n "$LIVE" ] || fail "engine was not running for the kill-during check"
sleep 0.4
kill -9 "$LIVE" || true
wait "$LONGPID" || true
"$CHECK" create "$FIXTURE" --out "$WORKDIR/after-kill.speckitsession" --storage embedded $SETTINGS \
  > "$WORKDIR/after-kill.json"
"$CHECK" replay "$WORKDIR/reference.speckitsession" > "$WORKDIR/after-kill-replay.json"
PYTHONPATH="$PYHOST:$ROOT/../../python:$ROOT/../../engine" "$PIN" - "$WORKDIR" << 'PY'
import json, sys
from pathlib import Path
import numpy as np
import speckit_host
from speckit_session import replay_session

work = Path(sys.argv[1])
first = json.loads((work / "reference-create.json").read_text())
second = json.loads((work / "after-kill.json").read_text())
if first["plan_digest"] != second["plan_digest"]:
    raise SystemExit("digest changed after engine kill")
print("after kill digest", second["plan_digest"], "bins", second["bins"])

def arrays(path):
    document = speckit_host.Document()
    result = replay_session(
        document, path,
        wheel_sha256="c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a",
    )
    if result["status"] != "verified":
        raise SystemExit(result)
    reply, _ = document.call('{"op":"table"}', b"")
    table = json.loads(reply)
    return {c["name"]: c["values"] for c in table["columns"]}

left = arrays(work / "reference.speckitsession")
right = arrays(work / "after-kill.speckitsession")
for name in left:
    a = np.array([np.nan if v is None else v for v in left[name]], dtype=float)
    b = np.array([np.nan if v is None else v for v in right[name]], dtype=float)
    if a.shape != b.shape or not np.array_equal(a, b, equal_nan=True):
        raise SystemExit(f"{name} changed after engine kill")
print("after kill arrays identical")
PY
# Kill between calculations: describe starts the engine, kill it, describe again.
"$CHECK" describe >/dev/null
LIVE=$(pgrep -n -f "Engine.xpc/Contents/MacOS/Engine" || true)
if [ -n "$LIVE" ]; then
  kill -9 "$LIVE" || true
fi
"$CHECK" describe > "$WORKDIR/after-between.json"
pass "engine kill during and between calculations"

echo "== signature and size =="
codesign --verify --strict --deep "$APP"
du -sh "$APP"
pass "codesign"

echo "all checks finished"

# Web host prototype

This directory is a prototype, not a product. The page loads the shared Rust
host and renderer as WebAssembly. SpecKit runs in a disposable Pyodide Worker
and uses the NumPy fallback.

The proposed Web limit is 8,388,608 decoded float64 values, counting timestamp
columns.

## Variables

| Variable | Meaning |
|---|---|
| `SPECKIT_TOOLS` | prefix that holds `wasm-bindgen` 0.2.131 |
| `SPECKIT_WEB_SCRATCH` | scratch directory for the built page and reports |
| `SPECKIT_PYODIDE_DIR` | directory with the Pyodide runtime |
| `SPECKIT_WHEEL` | SpecKit wheel loaded by the Worker |
| `SPECKIT_FIXTURE` | `fixture.npy` used by the check |
| `SPECKIT_LAYOUT` | default figure layout JSON |
| `SPECKIT_FONT` | DejaVu Sans TrueType file |
| `SPECKIT_NATIVE_PYTHON` | pinned Python that writes the native reference |
| `SPECKIT_PYTHON_LIB` | directory with the built Python binding |
| `SPECKIT_PYTHON_SPIKE` | directory with `spike_session.py` |
| `SPECKIT_WEB_SESSION` | path that receives the fixture `.speckitsession` |
| `SPECKIT_WEB_CALIBRATED_SESSION` | path that receives the gain 0.5 replay |
| `SPECKIT_NATIVE_SESSION` | optional native NumPy session for replay |
| `CARGO_TARGET_DIR` | Cargo output directory for the wasm build |
| `WASM_BINDGEN` | path to the `wasm-bindgen` binary |

## Build

Rust 1.101.0 and the `wasm32-unknown-unknown` target are required. Install
`wasm-bindgen-cli` at the version in `Cargo.lock` into a scratch prefix. Do not
install it globally.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo install wasm-bindgen-cli --version 0.2.131 --root "$SPECKIT_TOOLS" --locked
export WASM_BINDGEN="$SPECKIT_TOOLS/bin/wasm-bindgen"
./build.sh
```

`build.sh` writes the page, the generated WebAssembly files, the wheel, the
fixture, the native reference and the native replay sessions under
`$SPECKIT_WEB_SCRATCH/www`. Pyodide is linked from `$SPECKIT_PYODIDE_DIR`.

## Serve and check

```sh
python3 serve.py \
  --root "$SPECKIT_WEB_SCRATCH/www" \
  --report "$SPECKIT_WEB_SCRATCH/report.json" \
  --session "$SPECKIT_WEB_SESSION" \
  --calibrated-session "$SPECKIT_WEB_CALIBRATED_SESSION" \
  --native-session "$SPECKIT_NATIVE_SESSION" \
  --port 8765
```

Open `http://127.0.0.1:8765/?check=1`. The page writes one JSON report to the
`--report` path, the fixture archive to the `--session` path, and the gain 0.5
replay to the `--calibrated-session` path. Those paths stay on the local
scratch disk. The server listens on 127.0.0.1 only.

`--native-session` is optional. If that file is absent, the check skips it.

## What the check measures

The scripted check runs each case on its own and names every failed case. The
overall outcome is `failed` if any case fails.

It imports the fixture through the WebAssembly decoder, asks SpecKit for the
plan digest, the full arrays and one single bin, and compares the unrounded
arrays with the native NumPy reference using
`|error| <= 1e-11 + 1e-9*|reference|`. It then saves a `.speckitsession`,
reopens it, and replays it. Native sessions with gain 0.5 and offset 0.25,
selection `[1000, 7000)`, `Jdes` 60, and empirical uncertainty with sigma 3
are replayed from the opened manifest and compared with the saved arrays
under the same limit. A session with a recorded repair is refused.

A second import must refuse Save until a new full result is accepted. A CSV
with a time column and a named channel is saved, reopened and replayed. The
opened session already stores the time column, so the page does not ask for
it again. An `.npy` record with a sample interval and a start time is saved
and reopened with both values preserved. The saved unit and rate come from
the accepted result, even if the form fields change afterwards.

The sample-rate field holds only a rate the user typed. A rate derived from
timestamps, a WAV header, or a sample interval is shown beside the field and
is not written back as a user rate. Changing the channel after a timestamped
CSV import keeps `rate_origin` `timestamps`. A malformed calendar start time
is refused at import and on edit. A time column and a start time cannot both
be set. An invalid edit leaves the draft and the accepted result unchanged.
A WAV import drops a leftover sample interval and time column, keeps a start
time, and can then be saved and reopened. An `.npy` import after a CSV with a
time column drops that leftover column.

PNG comparison requires identical dimensions and identical inflated pixels.
The report still says whether the file bytes match. SVG and PDF must be
byte-identical. Cancel uses a real Worker reply after `Ledger.cancel`, then a
second compute that is terminated. The fixture heap is measured before any
large record. The largest accepted record is 8,388,608 seeded random values,
run through import, compute, render, save, reopen and replay.

Four cases cover changes of input. Replay is refused after a new import, even
when the new record has the same length and therefore the same plan digest.
Saved arrays stay visible, marked historical, when a version pin differs. A
reply to work that started before another session was opened is dropped. A new
file clears the old selection, and a blank sample rate is refused.

## Open questions

- Only Chromium inside Electron was tested. Safari, Firefox and a release
  build of Chrome were not.
- The largest accepted record needs about 1.28 GB in the Python heap and about
  0.34 GB in the Rust heap. The limit of 8,388,608 values is still a proposal.
- Linked sources and recorded repairs are refused.

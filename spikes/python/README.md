# Python session prototype

This directory is a prototype. It is not a product and it is not ready to
install. Python writes a `.speckitsession`, replays it, and generates a
standalone `.py` that rebuilds the arrays and the default figure with no
app running.

SpecKit computes every spectral array, both uncertainty widths and the
plan digest. The file `spike_engine.py` in `../engine` applies the
calibration and names the backend. The Rust crates in `../format`, `../host` and
`../render` store the archive and draw the page. The binding in this
directory only converts JSON, bytes and errors.

The schema is `speckit-session-spike/0`. Later versions do not promise to
read these files.

## Build the binding

Rust 1.101.0 is required. `maturin` is not used. From this directory:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/speckit-python-target}"
export PYO3_PYTHON="${PYO3_PYTHON:-python3}"
cargo build
mkdir -p "${SPIKE_PYTHON_LIB:-/tmp/speckit-python-lib}"
EXT="$("$PYO3_PYTHON" -c "import sysconfig; print(sysconfig.get_config_var('EXT_SUFFIX'))")"
cp "$CARGO_TARGET_DIR/debug/libspike_python.dylib" \
  "${SPIKE_PYTHON_LIB:-/tmp/speckit-python-lib}/spike_python${EXT}"
```

On macOS the crate config passes `-undefined dynamic_lookup`. Copy the
`.dylib` to the extension suffix of the interpreter that will import it.
On Linux the built file is `libspike_python.so`.

On Windows the MSVC toolchain is required. The built file is
`spike_python.dll`; copy it to `spike_python.pyd`. `PYO3_PYTHON` can name the
`python.exe` of the folder that `../windows` builds. That Python ignores
`PYTHONPATH` and does not search the script's folder, so an exported script
finds the renderer only when `spike_python.pyd` is in the bundle's `engine`
folder.

## Run the checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --no-default-features
```

`cargo test` needs `--no-default-features` so the test binary can link
libpython. The cdylib build keeps the default `extension-module` feature.

Point `PYTHONPATH` at the binding directory, this directory and
`../engine`, then:

```sh
python -m pytest . -q
ruff check .
ruff format --check .
```

Run the Python tests once with Numba and once without. They need five
paths, given as environment variables:

| Variable | Path |
|---|---|
| `SPIKE_PYTHON_LIB` | the directory with the built binding |
| `SPIKE_EXCHANGE` | the directory with `fixture.npy` and `layout.json` |
| `SPECKIT_WHEEL` | the SpecKit wheel |
| `SPECKIT_PIN314` | the pinned Python with Numba |
| `SPECKIT_PIN314NP` | the pinned Python without Numba |

## Public functions

Binding (`spike_python`): `inspect`, `decode_channel`, `write_session`,
`read_session`, `verify_linked`, `compare_pins`, `render_png`,
`render_svg`, `render_pdf`.

Session (`spike_session`): `write_session`, `replay_session`,
`export_script`, `render_arrays`.

Replay reads the archive, checks each source checksum, compares version
pins, rebuilds the plan digest, and only then recomputes. A mismatch
marks the saved arrays as historical and stops. Recomputing then needs
`recompute_after_mismatch=True` and a new output path. It adds an analysis
with a new identifier, and it is refused when the original source bytes
are missing or changed.

The exported script loads the original `.npy` file, checks the checksum,
pins and digest, calls `SpectrumAnalyzer`, and writes `.npz` arrays. Other
source formats are refused at export. The page names the backend that ran,
even when the saved analysis used another one. The script checks the
SpecKit wheel only when `--wheel` is given, and says so otherwise. If the
renderer binding is missing it still writes the arrays, prints that no
figure was written, and exits with a nonzero status.

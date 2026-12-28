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

The schema is `speckit-session-spike/1`. Later versions do not promise to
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

`write_session` takes the time fields `sample_rate_hz`, `sample_interval_s`,
`time_column` and `start_time`. A WAV file needs none of them: the host
reads the rate from the file. An `.npy` or `.npz` file needs a sample rate
or a sample interval. A CSV or TSV file needs one of those, or a time
column of timestamps in seconds. The rate stored in the session is the
rate the host inspection returns. When the table has a header, the time
column and the channel are stored as names, so they cannot name the same
column twice. `start_time` is either `{"kind": "seconds", "value": ...}`
or `{"kind": "timestamp", "value": "..."}`. A calendar time keeps its
RFC 3339 text. Replay inspects the source again with the stored fields
and refuses the session if that rate differs from the stored rate.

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

The exported script checks the original file's SHA-256 against the
session, then loads the `.npy`, `.npz`, `.csv`, `.tsv` or `.wav` file,
checks the pins and digest, calls `SpectrumAnalyzer`, and writes `.npz`
arrays. A changed file stops at the checksum. The loaders live in
`spike_loaders.py`. Each one takes the file bytes and the stored channel
and returns float64 samples. An `.npy` file is `np.load` with
`allow_pickle=False`. An `.npz` lookup first tries the full channel
name as a member. If that member is missing, the name splits at the last
`/`, and the last part is the column.
CSV and TSV use the `csv` module after a UTF-8 decode that strips a
byte-order mark. WAV walks the RIFF chunks and unpacks the samples with
NumPy. The exporter copies the source of the one loader the session
needs into the script, so the script needs neither that module nor a
running app. Channel names match the host: `None` for a 1-D `.npy` or a
mono WAV, a column index as text for a 2-D `.npy` or a multichannel WAV,
`stem` or `stem/column` for `.npz`, and a column name or index for CSV
or TSV. WAV integers keep their stored values. A 24-bit sample of
`-8388608` is `-8388608.0`. HDF5 is refused. The script records the
stored sample rate, interval, time column and start time, uses that rate
as float64, and names those values in its final message. The page names
the backend that ran, even when the saved analysis used another one. The
script checks the SpecKit wheel only when `--wheel` is given, and says
so otherwise. If the renderer binding is missing it still writes the
arrays, prints that no figure was written, and exits with a nonzero
status.

The default figure has no legend. Axis titles, the ±1σ band, and the
one-average marks are read from the axes and the page text. The renderer
still draws a legend when the layout supplies one. Legends, extra text
labels and similar items will be added by explicit plotting commands in
a later milestone.

# SpecKit Web app

This directory holds the static Web app. The page opens a record, shows the
one-sided amplitude spectral density with its uncertainty band, saves and
replays `.speckitsession` files, and exports the figure and the Python
script. SpecKit computes every spectral array. The Rust host decodes files,
checks replies, draws the page and writes the script.

The decoded-value cap is 8,388,608 float64 values, counting time columns.

## Build

Rust 1.101.0, the `wasm32-unknown-unknown` target, and `wasm-bindgen`
0.2.131 are required. Pass the output folder, the Pyodide folder, the
SpecKit wheel and `wasm-bindgen`. The build refuses a file whose SHA-256
does not match.

The Pyodide files are the official Pyodide 314.0.8 release: `pyodide.mjs`,
`pyodide.asm.mjs`, `pyodide.asm.wasm`, `python_stdlib.zip`,
`pyodide-lock.json`, and the NumPy, SciPy, micropip and packaging wheels
named in that lock file.

```sh
./apps/web/build.sh \
  --out "$SPECKIT_WEB_OUT" \
  --pyodide "$SPECKIT_PYODIDE_DIR" \
  --wheel "$SPECKIT_WHEEL" \
  --wasm-bindgen "$WASM_BINDGEN"
```

Add `--check --fixture FILE --reference FILE` to also write the check
folder. The published site does not hold `check.html`, `check.js`,
`fixture.npy` or `reference.json`.

## Serve and check

```sh
python3 apps/web/serve.py --root "$SPECKIT_WEB_OUT/www" --port 8765
```

Open `http://127.0.0.1:8765/` for the app. POST is refused unless the
server is started with `--check --scratch DIR`. Then open
`http://127.0.0.1:8765/check/check.html` for the named checks. The check
page writes `report.json` in the scratch directory.

Create, replay and export are also available on the check page as
`speckitCreate`, `speckitReplay` and `speckitExport`.

## What is measured

The check records the reference digest, 33 bins, the largest difference as
a fraction of `|error| <= 1e-11 + 1e-9*|reference|`, import and replay of
the claimed formats, the value cap, Worker restart, download size and cold
start. Chromium in this environment is the browser under test. Safari,
Firefox and a release build of Chrome are **[verify]**.

A CSV with a time column and one signal column always has an even decoded
count, so 8,388,607 and 8,388,609 are tested on `.npy` and compressed
`.npz`. The CSV cases use 8,388,606, 8,388,608 and 8,388,610 values.

Each timing below is from a fresh visible page. Compute time is the
spectrum calculation only. Native NumPy on the same 8,388,608-value
record took 2.12 s with Jdes 40 and Kdes 10, and 23.4 s with the
defaults.

| Record | Settings | Compute | Engine peak |
|---|---|---|---|
| 8,388,608 values | Jdes 40, Kdes 10, olap 0.5 | 5.37 s | 1.27 GB |
| 1,000,000 values | defaults, Jdes 500, Kdes 100, olap default | 7.93 s | 0.41 GB |
| 2,000,000 values | defaults | 16.0 s | 0.69 GB |
| 4,000,000 values | defaults | 33.3 s | 1.20 GB |
| 8,388,608 values | defaults | 113 s | 2.32 GB |

The cap record computed with the defaults. These times come from an idle
Mac. With other builds running, the first row took 17.7 s.

The check also stops the Python Worker during a calculation and sends it a
message it refuses. In both cases the record stays open and the next
spectrum equals the earlier one.

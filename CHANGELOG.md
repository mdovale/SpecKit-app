# Changelog

Notable changes to SpecKit-app. No product release exists yet.

## Unreleased

### Added

- Apps for macOS, Windows, and the Web that open one signal, show its
  one-sided amplitude spectral density with an uncertainty band, save and
  replay `.speckitsession` files, and export the figure and a Python
  script. They import CSV, TSV, `.npy`, `.npz`, and WAV.
- The shared Rust host in `crates/`, with bindings for C, WebAssembly, and
  Python. `docs/reference/host-contract.md` describes its commands.
- Session schema `speckit-session/1`. The apps refuse prototype files.
- A first-launch view on macOS and Windows that names each Numba compile
  step and shows elapsed time.
- A question at the first save: embed the record or link to it. There is
  no default.
- Bootstrap documentation: the README, this changelog, and the planned
  architecture note in `docs/reference/architecture.md`.
- Prototype Rust workspace in `spikes/`, with shared types for the session
  file and the figure page. It is a test bed, not a product build.

### Changed

- The public notes now use the store names SpecKit for macOS and SpecKit
  for Windows. The executables are `SpecKit.app` and `SpecKit.exe`.
- Milestone 1 import is CSV, TSV, `.npy`, `.npz`, and WAV. HDF5 is planned
  for milestone 3. An exported script must load every format the app
  claims.
- A session records how time is known, including `sample_rate_hz`,
  `rate_origin`, and the optional `time_column`, `sample_interval_s`, and
  `start_time` fields.
- Desktop Numba compiles at first launch as a visible foreground step
  with named steps and elapsed time.
- The legend is off by default. PDF and SVG text stays as outlines until
  the figure editor in milestone 4.
- Clean-machine checks are a release requirement. They do not block
  milestone 1 development. Notarization waits until there is a real app
  to share.
- The SpecKit source used by the prototypes now lets `import speckit`
  work without Matplotlib. `speckit.numba_status()` reports whether Numba
  runs and why not.
- Prototype sessions now use schema `speckit-session-spike/1` with the
  time fields. A timestamp-derived sample rate is stored exactly,
  including its rounding.
- Exported prototype scripts load `.npy`, `.npz`, CSV, TSV, and WAV, and
  they check the source SHA-256 before loading.
- The default page has no legend. Plotting commands and the figure editor
  remain planned, not built.
- On macOS the host decodes the file and passes the samples to the
  sandboxed engine in shared memory.
- Whether to leave Matplotlib out of the app bundles is open.

# Changelog

Notable changes to SpecKit-app. This repository is a pre-implementation
record. No product release exists yet.

## Unreleased

### Added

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
  with named steps and elapsed time. That visible step is planned, not
  built.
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
- The default prototype page has no legend. Visible first launch,
  plotting commands, and the figure editor remain planned, not built.
- Whether a new session embeds or links source data by default remains
  open. How a sandboxed Mac engine receives samples also remains open.
  Whether to leave Matplotlib out of the app bundles is also open.

# Prototypes

These prototypes answer packaging and portability questions before product
work starts. They are not the app, and nothing here is ready to install.
Files they write use the schema `speckit-session-spike/1`, which later
versions do not promise to read. Readers reject `speckit-session-spike/0`.

| Directory | Question it answers |
|---|---|
| `format/` | Can one set of types describe the session and the figure page? |
| `host/` | Can one Rust library check imports, write sessions and reject stale replies on native targets and WebAssembly? |
| `render/` | Can one CPU renderer draw the same page to PNG, SVG and PDF? |
| `engine/` | Can one Python adapter serve SpecKit's arrays to every platform and name the backend that ran? |
| `python/` | Can Python replay a session, and can a standalone script reproduce its arrays and figure? |
| `macos/` | Can a signed macOS app run SpecKit with Numba in a separate engine process? |
| `windows/` | Can Windows run SpecKit from one folder without an installed Python? |
| `web/` | Can a page run the Rust host as WebAssembly and SpecKit in a Worker, and exchange sessions with Python? |

The [SpecKit Python library](https://github.com/mdovale/SpecKit) computes
every spectral array, the uncertainty and the plan digest. The Rust code
stores and draws those arrays.

## Run the checks

Rust 1.101.0 is pinned in `rust-toolchain.toml`. From this directory:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --target wasm32-unknown-unknown
```

The engine tests need Python 3.14.2, `pytest`, a SpecKit wheel that has
`SpectrumResult.asd_dev`, and one of the two requirements files. Run them
once with Numba and once without:

```sh
python -m pytest engine/tests -q
```

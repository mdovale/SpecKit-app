# Prototypes

These prototypes answer packaging and portability questions before product
work starts. They are not the app, and nothing here is ready to install.
Files they write use the schema `speckit-session-spike/0`, which later
versions do not promise to read.

| Directory | Question it answers |
|---|---|
| `format/` | Can one set of types describe the session and the figure page? |
| `host/` | Can one Rust library check imports, write sessions and reject stale replies on native targets and WebAssembly? |
| `render/` | Can one CPU renderer draw the same page to PNG, SVG and PDF? |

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

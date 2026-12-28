# macOS packaging prototype

This directory builds a `.app` that runs a bundled CPython and SpecKit in a
separate engine process. The two processes talk through XPC, the macOS
service mechanism. The results below come from one development Mac. They are
not a notarized download and not a clean-machine result.

## What it shows

- `build.sh` copies CPython 3.14.2, installs the pinned packages and the
  SpecKit wheel, and signs all 201 compiled files with the hardened runtime.
- The host passes the samples to the engine through shared memory. The
  8,000-sample fixture gives the same arrays, bit for bit, as the pinned
  Python environment.
- No mapped library comes from outside the bundle, `/usr/lib` and `/System`.
- Without Numba, or with a broken `libllvmlite.dylib`, the engine reports the
  NumPy fallback and the reason.
- After the engine is killed during a calculation, the host keeps running and
  a new engine returns identical arrays.

Only the engine is signed with
`com.apple.security.cs.allow-unsigned-executable-memory`. Numba writes
machine code while it runs, and the hardened runtime stops the process
without that entitlement. `allow-jit` alone was not enough.

The engine handles one request at a time. SpecKit selects Numba's
`workqueue` threading layer, which aborts the process when two threads
calculate at once.

## Measured times

| Step, 8,000-sample fixture | Time |
|---|---|
| New engine and first calculation, empty Numba cache | 5.4 s |
| New engine and first calculation, filled cache | 0.55 s |
| Next calculation in the same engine | 0.002 s |
| New engine after the old one was killed | 0.56 s |

The app takes 443 MB.

## What it does not show

- Notarization, or Gatekeeper accepting a downloaded copy.
- A launch on a Mac without developer tools.
- App Sandbox support. In a separate trial the sandboxed engine started and
  used Numba, and shared memory worked. The engine could not open a file path
  that the host passed to it.

## How to run

| Variable | Meaning |
|---|---|
| `SPECKIT_MACOS_SCRATCH` | scratch directory for the app and the check files |
| `SPECKIT_WHEEL` | the SpecKit wheel |
| `SPECKIT_CODESIGN_IDENTITY` | a name from `security find-identity -v -p codesigning` |
| `SPECKIT_PIN314` | the pinned Python with Numba, for `check.sh` |
| `SPECKIT_PYTHON_ROOT` | optional CPython 3.14.2 to copy; `uv` finds one otherwise |
| `SPECKIT_CODESIGN_TIMESTAMP` | optional; `1` asks Apple's server to date each signature |

Signing needs no network by default. A notarized build needs the timestamps.
Then, from the repository root:

```sh
spikes/macos/build.sh
spikes/macos/check.sh
```

`check.sh` deletes and refills the prototype's own Numba cache in
`~/Library/Caches/org.speckit.spike.macos`.

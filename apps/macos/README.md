# SpecKit for macOS

This directory builds SpecKit.app. The app opens a record, asks the shared
Rust host to decode it, and asks a bundled Python engine for the one-sided
amplitude spectral density and its uncertainty band. It saves and replays
`.speckitsession` files, and it exports the figure and the Python script.

The host is the static library `speckit_host_c`. The engine is an XPC
service that embeds CPython. SpecKit itself is the wheel whose SHA-256 is
`c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a`.

## Build

Rust 1.101.0 is expected on `PATH` or in `~/.cargo/bin`. Xcode 27.3 is
expected. The deployment target is macOS 26 on Apple silicon.

Prepare the engine cache once. Pass the wheel path:

```sh
apps/macos/build-engine.sh /path/to/speckit-1.1.0-py3-none-any.whl
```

That script downloads the pinned standalone CPython 3.14.2, checks its
SHA-256, installs the packages in `requirements-hashed.txt`, copies
`engine/speckit_engine.py` from the repository, writes licenses, and signs
every compiled file. Downloads and other scratch files go under
`apps/macos/build/scratch` unless `SPECKIT_MACOS_SCRATCH` is set. A later
Xcode build reuses `apps/macos/build/engine`. If that folder is missing,
the Xcode build stops and names `apps/macos/build-engine.sh`.

Then build the app. Cargo writes under `apps/macos/build/cargo-target`.
Derived data can go under `apps/macos/build/DerivedData`:

```sh
xcodebuild -project apps/macos/SpecKit.xcodeproj -scheme SpecKit \
  -configuration Debug -derivedDataPath apps/macos/build/DerivedData \
  build
xcodebuild -project apps/macos/SpecKit.xcodeproj -scheme SpecKit \
  -configuration Debug -derivedDataPath apps/macos/build/DerivedData \
  test
```

Use `-configuration Release` for the Release build and tests. The signing
identity is the build setting `SPECKIT_CODESIGN_IDENTITY`. The default is
ad hoc (`-`). Override it in the environment, on the `xcodebuild` command
line, or in the optional gitignored file `apps/macos/Config/Local.xcconfig`.
Signatures are not timestamped unless `SPECKIT_CODESIGN_TIMESTAMP=1`. The
app is not notarized.

The Debug build copies `speckit-check` into `Contents/MacOS`. That tool
uses the same host, engine client and session flow as the window. It is
not sandboxed, so it can read the paths given on the command line. A
sandboxed helper could not. The Release app does not include the tool.

```sh
SPECKIT_PIN314=/path/to/python \
SPECKIT_PYTHONPATH=/path/to/python-lib \
SPECKIT_FIXTURE=/path/to/fixture.npy \
SPECKIT_ASD_REFERENCE=/path/to/asd_reference.json \
SPECKIT_E2E=/path/to/e2e-records \
SPECKIT_APP=apps/macos/build/DerivedData/Build/Products/Debug/SpecKit.app \
  apps/macos/check.sh
```

`check.sh` stops with a message if one of those variables is missing.
Scratch files go under `apps/macos/build/scratch/check`.

## What the window does

Open a `.npy`, `.npz`, `.csv`, `.tsv` or `.wav` record, or a
`.speckitsession`. Confirm the import in the sheet. The host never fills
in a missing sample rate. After confirm, the engine computes the spectrum
and the host draws the page.

Save asks for embedded or linked storage the first time. Linked storage
keeps the path and checksum. After `open`, the host state includes
`signal.path_hint`. The app tries a security-scoped bookmark for that
record, then the path, then asks for the file. The bookmark stays in the
app preferences, keyed by the record SHA-256. It is not written into the
session file.

More than one session can be open. Autosave in place is off. Closing the
last window leaves the app running. The first save needs the embedded or
linked answer.

## Window checklist

One person can do this in about ten minutes.

1. Launch SpecKit. If the warm-up window appears, the clock runs and the
   current compile step is marked running.
2. Open a `.npy` record from an empty window. The empty window is reused.
   The import sheet asks for a sample rate.
3. Type `20` in Sample rate and `V` in Unit. Click Confirm without
   pressing Return. The spectrum appears.
4. Type a gain that is not a number. The sheet shows a message at Gain
   and Confirm stays disabled.
5. Save the session as embedded. Close the window. The app stays open.
6. Open the saved `.speckitsession`. The banner says the plan digest
   matched, and names the array, the bin and the largest difference.
7. Save a second session as linked. Quit, launch again, and open that
   session. The spectrum returns, or the banner asks for the original
   file and keeps a button after Cancel.
8. Export PNG, SVG, PDF and the Python script from the File menu.
9. Resize the window. The page stays sharp.
10. Open a record by dropping it on the window. The table lists the bins.

## Measured

The numbers below come from one Apple silicon Mac running macOS 27.3.1
and Xcode 27.3, with the Debug app unless a line says otherwise.

| Check | Result |
|---|---|
| Reference digest | `8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885` |
| Reference bins | 33 |
| Engine label | Numba |
| Largest array difference as a fraction of `1e-11 + 1e-9\|reference\|` | 0 |
| Replay of the saved reference session | verified, largest absolute difference 0 |
| `.npy`, `.npz`, `.csv`, `.tsv`, `.wav`, embedded and linked | create, replay, PNG, SVG, PDF and script |
| Calibration, range and NaN repair | verified |
| Time column | verified |
| One changed sample in a linked file | replay refused |
| Missing linked file | replay asked for the source |
| Altered digest or NumPy pin | mismatch, with saved and current values |
| Schema `speckit-session-spike/1` | refused |
| Session written by `python/speckit_session.py` | replayed in the app |
| Session written by the app | replayed by `python/speckit_session.py` |
| Numba removed from a copy of the bundle | NumPy fallback, `ModuleNotFoundError: No module named 'numba'` |
| `libllvmlite.dylib` overwritten | NumPy fallback, `OSError` loading that library |
| Warm-up, empty cache | 14.82 s total; Kaiser plan 5.06 s |
| Warm-up, filled cache | 1.98 s total; the four compile steps together 0.18 s |
| Engine killed during a calculation | next 8,000-sample spectrum matched the saved arrays |
| Engine killed between calculations | `describe` succeeded on a new process |
| `codesign --verify --strict --deep` | valid for Debug and Release |
| Debug app size | 487 MB |
| Release app size | 452 MB |
| Debug tests, signed with a Developer ID and ad hoc | 33 tests passed each time; 38 pass now with a Developer ID |
| Hardened-runtime engine with ad hoc signing | did not load: dyld refused `libpython3.14.dylib` because the process and the library have different Team IDs |

The format-check records contain one NaN, so those checks record
`interpolate_nonfinite`.

Debug entitlements of SpecKit.app: App Sandbox, user-selected read and
write, app-scope bookmarks, and `get-task-allow`. Debug entitlements of
Engine.xpc: App Sandbox, unsigned executable memory, and `get-task-allow`.
The Debug check tool has no App Sandbox. Release entitlements of
SpecKit.app: App Sandbox, user-selected read and write, and app-scope
bookmarks. Release entitlements of Engine.xpc: App Sandbox and unsigned
executable memory.

Release tests need `get-task-allow` so the test runner can attach. That
flag is injected only for the test run. The Release product built after
the tests does not include it.

## Checked in the running window

These steps ran against the open Debug app through the accessibility
interface, without a screenshot.

| Step | Result |
|---|---|
| Open a `.npy` and a `.wav` record from Finder | the import form opened, and each control had its own name |
| Type the unit and a gain that is not a number | "Gain must be a number." appeared and Confirm was disabled |
| Correct the gain and click Confirm | 180 bins in m/√Hz with the typed gain |
| Open a session saved by the Web app | the plan digest matched, and the banner reported the change from NumPy to Numba |
| Open the Values table | columns carry the unit |
| Press Command-S | the save panel opened |

## What is not tested

- A screenshot of the running window. Screen Recording permission was not
  granted, so the views were rendered to images from a Debug test.
- Pressing Return to confirm the import. It did nothing while the app was
  in the background; clicking Confirm worked. **[verify]**
- Text that an assistive tool writes into a field without key presses. In
  one trial the form showed the text but the import did not use it.
  **[verify]**
- Saving through the panel, choosing linked or embedded, and dropping a
  file on the window.
- VoiceOver with a person listening, Reduce Motion, and increased
  contrast, beyond the system controls and accessibility labels.
- Notarization, Gatekeeper on a downloaded copy, and a Mac without
  developer tools.
- An audio graph of the table values. **[verify]**
- Loading the hardened-runtime engine after every nested library is
  signed ad hoc. The Team ID check failed on this machine.

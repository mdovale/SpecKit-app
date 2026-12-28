# SpecKit for Windows

This folder holds the Windows app. `SpecKit.exe` opens a record, shows the
one-sided amplitude spectral density with its uncertainty band, saves and
replays `.speckitsession` files, and exports the figure and the Python
script.

The measurements below are from one Windows development host. They are not
a clean-machine result. The checks made in the open window, and those
still marked **[verify]**, are listed at the end.

## Build

From a SpecKit-app tree, with the SpecKit wheel whose SHA-256 is
`c01b6d41f127c5d953419dd6075bcd0a79fa6789168c26df1db0cf7f1dc0d42a`:

```text
py -3.13 apps\windows\build.py --scratch <scratch> --speckit-wheel <wheel> --redist-dir <redist-x64>
```

`<redist-x64>` is the `x64` folder of the Visual C++ redistributable files,
`VC\Redist\MSVC\<version>\x64`. The script builds `speckit_host_c.dll` with
Rust 1.101.0 MSVC, unpacks the pinned CPython 3.14.2 engine, and publishes
an unpackaged self-contained folder. The executable is `SpecKit.exe`.
`SpecKit.Check.exe` in the same folder runs create, replay and export
without the window.

Release build and tests:

```text
dotnet build apps\windows\SpecKit.slnx -c Release
dotnet test apps\windows\tests\SpecKit.Core.Tests\SpecKit.Core.Tests.csproj -c Release
```

The controller tests need `SPECKIT_RUNTIME` and `SPECKIT_HOST_DLL`, the
published `runtime` folder and `speckit_host_c.dll`. They run the
workflow behind the window with the real host and the real engine. A
scripted screen answers the questions, and one thread stands in for the
interface thread.

On the development host the build has 0 warnings and all 47 tests pass in
about 3 minutes. The first test compiles the kernels.

## Check

```text
<scratch>\publish\runtime\python.exe -I -B apps\windows\check.py --scratch <scratch> --fixture <fixture.npy> --reference <asd_parity.json>
```

The fixture is `numpy.random.default_rng(0).standard_normal(8000)` saved as
`.npy`. The plan digest is
`8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885`.
The limit is `|error| <= 1e-11 + 1e-9*|reference|`.

A `.speckitsession` path on the command line opens that file.

## Measured results

Published folder size: 608,861,349 bytes.

| Check | Result |
|---|---|
| Reference case, Numba, Python 3.14.2, NumPy 2.4.6 | digest matched, 33 bins, largest difference 1.79e-5 of the limit |
| Same arrays, NumPy fallback | verified, largest difference 3.38e-3 of the limit |
| `.npy` `.npz` `.csv` `.tsv` `.wav`, embedded and linked | create, replay and export passed |
| Gain 2, offset 0.25, range `[8, 3900)`, NaN repair | verified |
| Time column | verified |
| Changed linked source, one sample, same length | refused: checksum does not match |
| Missing link | `needs_source` |
| Altered digest | `mismatch`, `plan_digest` |
| Altered NumPy pin | `mismatch`, `versions.numpy` |
| Schema `speckit-session-spike/1` | refused: unsupported schema |
| Path with spaces and non-ASCII letters | verified |
| Numba missing | NumPy fallback, `ModuleNotFoundError: No module named 'numba'` |
| `llvmlite.dll` missing | NumPy fallback, the engine reason names `llvmlite.dll` |
| Empty cache, four warm-up steps | total 19.93 s |
| Next start, same cache | total 0.59 s |
| Engine killed between calculations | session survived, sample file removed, tables identical |
| Engine killed during a calculation | next calculation verified, sample file removed |
| App process killed | engine process ended |
| Session from this app, replayed on macOS | verified |
| Session from macOS, replayed here | verified |
| PNG, SVG and PDF of the same session | equal bytes on both machines |

During a calculation on 4,000,000 samples the published folder did not
change. Every module loaded by the app and by the engine came from that
folder, the app's data folder or Windows. The one exception was
`MpOav.dll`, which Windows Defender loads into processes it scans.

A linked session stores `signal.path_hint`. The app tries that path when
the file is present and the checksum matches. After a person accepts the
NumPy fallback, the engine command `use_numpy` switches that process, and
an engine that has to be started again during the same run.

If the window stops with an unexpected error, the reason is in
`%LOCALAPPDATA%\SpecKit\last-error.txt`.

## Not in this build

- An installer
- MSIX packaging
- Code signing
- A file association in the registry

## Checked in the open window

These steps ran on the development host in a signed-in session, on
December 28, 2026. A script pressed the controls through Windows UI
Automation and took pictures of the window. No person used the app.

| Step | Result |
|---|---|
| Start with an empty cache | "Preparing the engine" names five steps, from "Start the engine" on, and its clock runs. The app is ready after about 25 s |
| Start with a filled cache | ready after about 3 s |
| Open `fixture.npy` and type the sample rate | the import form accepts it |
| Type a word in Gain | "Gain must be a number." appears and Confirm is disabled |
| Confirm | 180 bins with the ±1 sigma band |
| Set Jdes 40, Kdes 10, olap 0.5 and apply | 33 bins |
| Set Jdes to -4 | SpecKit's error is shown, the old page is dimmed and export is disabled |
| Save embedded, save linked | Save stays disabled until one is chosen; both files are written |
| Save an embedded session as linked | the app asks for the original record, then writes the file |
| Reopen both sessions | the digest matched, largest difference 0 |
| Open a session from the macOS app | verified, largest difference 1.04e-14 |
| Open a linked session whose record moved | the saved page stays, the app asks for the record, and replay is then verified |
| Start with a path that does not exist | the error names the path |
| Export PNG, SVG, PDF and the Python script | four files written |
| Resize to 1700 by 1000 and to 960 by 640 | the page and table follow |
| Close the window | closed within 1 s, no engine process left |

## Not checked yet **[verify]**

- Dropping a file on the window
- Changing a setting while a calculation runs, in the window. The
  controller tests cover this with a scripted screen
- Choosing a time column in the form. `SpecKit.Check.exe` covers the import
- The Save, Discard and Cancel question when the window closes with
  unsaved changes
- Another display scale
- Narrator, and reaching every control with Tab
- A new user going from file to spectrum in under one minute
- A Windows PC without Python or developer tools

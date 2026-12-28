# SpecKit for Windows

This folder holds the Windows app. `SpecKit.exe` opens a record, shows the
one-sided amplitude spectral density with its uncertainty band, saves and
replays `.speckitsession` files, and exports the figure and the Python
script.

The measurements below are from one Windows development host. They are not
a clean-machine result. Window checks that need a person at the console
are listed at the end and marked **[verify]**.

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

On the development host the build has 0 warnings and all 44 tests pass in
about 2.5 minutes. The first test compiles the kernels.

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

Published folder size: 606,488,657 bytes.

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

## Window checks **[verify]**

Nobody has opened this window yet. A session without a visible desktop
cannot create a WinUI window, so these steps need a person at the screen.
They take about ten minutes.

1. Start `SpecKit.exe` with no `%LOCALAPPDATA%\SpecKit` folder. After half
   a second the view "Preparing the engine" lists four steps and its clock
   runs. Then the window shows the command bar, page area, table,
   inspector and Python bar, and cannot be made smaller than 960 by 640.
2. Drop `fixture.npy`. The form asks for the sample rate. Type 20.
   Confirm becomes available about a third of a second later. Clear Gain:
   the form says that gain must be a number. Type 1 and confirm. The page
   shows the ASD with its sigma band.
3. Type 40 in Jdes and press Enter. Start another change while it
   computes. The old page stays dimmed, and the last settings are the ones
   computed. Clear Start sample and press Apply: the app refuses it.
4. Open a CSV with a time column. Choose that column. The sample rate
   follows from it, and the choice stays after other fields change.
5. Save. The button stays disabled until embedded or linked is chosen.
   Change a setting and close the window: the app offers Save, Discard and
   Cancel.
6. Open the saved session. The saved page appears first with
   `Saved result, not recomputed`, then the replay result. Click into a
   setting and out again: the replay result stays. Export PNG, SVG, PDF
   and the Python script.
7. Move the record of a linked session and open the session. The app asks
   for the record. Cancel. `Choose the original record` stays available.
8. Resize the window and change the display scale. The page is sharp after
   a moment. The table columns stay under their headers and scroll
   sideways.
9. Start Narrator. It reads each table row with its column names, and the
   banner when the replay ends. Tab reaches every control.
10. Start a calculation on a large record and close the window. It closes
    at once, and Task Manager shows no `python.exe` left from the app.

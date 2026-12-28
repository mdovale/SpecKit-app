# Windows engine bundle

This prototype builds a relocatable Windows engine folder. The folder holds
the python.org embeddable CPython 3.14.2, SpecKit, NumPy, SciPy, Matplotlib
and Numba. The engine starts from that folder with no system Python and no
`PATH` change.

The measurements below are development-host evidence. They are not a
clean-machine result.

## What it proves

On the machine that ran `build.ps1` and `check.ps1`:

- The framed `spike_engine.py` protocol returns the fixture digest
  `8d2f75b3afe7c9f90e032e53cf8a4fa5abb659cb717def1325837126e8a93885`.
- `f`, `nu`, `asd`, `asd_dev`, `asd_emp_dev` and one single bin match a
  native reference within `|error| <= 1e-11 + 1e-9*|reference|`.
- The backend label is `numba` when Numba loads, and `numpy_fallback` with
  a reason when Numba or `llvmlite.dll` is missing from a copy.
- A copied folder whose path contains a space and a non-ASCII character
  still runs with `SystemRoot`, `TEMP` and a `PATH` of `System32` only.
- The Visual C++ runtime files `vcruntime140.dll`, `vcruntime140_1.dll`
  and `msvcp140.dll`, and the OpenMP file `vcomp140.dll`, load from the
  bundle after those files are placed next to `python.exe`.
- A read-only bundle writes the Numba cache outside the bundle and leaves
  the bundle file hashes unchanged.
- During a long compute the engine holds the memory-mapped sample file, so
  a rename fails. Terminating the process releases the file. Closing stdin
  ends the process and releases the file.

The engine process must be started with `MPLCONFIGDIR` pointing at the
app's own cache folder, because importing SpecKit loads Matplotlib when it
is installed.

`hashes.json` records the hash of the CPython package, every wheel and the
Visual C++ files.

## Measured times

One development host, for the 8,000-sample fixture:

| Step | Numba | NumPy fallback |
|---|---|---|
| Start a new process with an empty cache | 4.20 s | 11.54 s |
| First calculation, empty Numba cache | 17.59 s | 0.026 s |
| Second calculation, same process | 0.003 s | 0.021 s |
| Start a new process again | 4.02 s | 3.39 s |
| First calculation in that new process | 0.465 s | 0.022 s |

Numba compiles its kernels during the first calculation and stores them in
the cache folder. A later process reads that cache, so the 17.59 s wait
happens once for each cache folder. The bundle takes 360.5 MB unpacked.

## What it does not prove

- A clean Windows machine without Python, without the Visual C++
  redistributable, and without developer tools.
- The WinUI 3 window, the installer, signing, or SmartScreen.
- Windows on Arm64.
- That every loaded module is part of a fresh Windows install. The
  isolation run on this host loaded only bundle files and Windows
  directory files.
- That a later code path never opens a socket. The offline check only
  looks for sockets owned by the engine process. It does not disable the
  adapter or edit the firewall.

## How to run

Use a tool Python 3.13 or later for the build. Do not put that interpreter
on the bundle `PATH`. Pass every path as a parameter.

Write a native reference with the same pins:

```text
python write_reference.py --output reference.npz
```

Build, then check:

```text
powershell -File build.ps1 -ScratchDir <scratch> -EngineDir <engine-dir> -SpeckitWheel <speckit-wheel> -RedistDir <redist-x64>
powershell -File check.ps1 -ScratchDir <scratch> -Reference <reference.npz>
```

`build.ps1` downloads the embeddable CPython zip and any missing pinned
wheels into `<scratch>\cache` unless `-CacheDir` already holds them.
`-RedistDir` is the `x64` folder of the Visual C++ redistributable files in
a Visual Studio installation, `VC\Redist\MSVC\<version>\x64`. The script
copies five runtime files from there and checks each against `hashes.json`.
It writes `<scratch>\runtime` and `<scratch>\engine-bundle.zip`.

`check.ps1` runs the nine checks. Check 9 deletes the extracted runtime
and cache folders and leaves the zip. It fails if a Matplotlib profile
folder is new or if any file in one of those folders was added, removed
or changed since the snapshot taken before check 1. An unchanged folder
that was already present is listed as `matplotlib_present_before`. If
check 9 runs alone and no snapshot exists, any such folder fails it.

To repeat only the relocatable-path, cache, fallback and cancellation
checks from an empty scratch folder, build first, then:

```text
powershell -File check.ps1 -ScratchDir <scratch> -Reference <reference.npz> -Checks 1,2,4,6,7
```

# Planned architecture

This is the design for version 1, not a description of a working build.
Linux, CUDA, a Rust port of the kernels, live acquisition, plugins, and
in-app scripting are outside its scope.

The store names are SpecKit for macOS and SpecKit for Windows. The
executables are `SpecKit.app` and `SpecKit.exe`. Price and license remain
open.

## Who computes what

**[SpecKit Python](https://github.com/mdovale/SpecKit)** forms the
frequency grid and computes every preview, final estimate, single
bin, derived spectrum, and uncertainty. The apps must keep the float64
estimator, the one-sided spectral densities, and the cross-spectrum
convention `Pxy = X * conj(Y)`. If a view needs a missing quantity, that
quantity is resolved in SpecKit before the view ships.

Desktop engines use Numba by default. If Numba cannot load,
the engine reports the reason and uses SpecKit's NumPy fallback. Kernel
errors stay visible. The Web engine requires that same fallback.

The SpecKit source used by the prototypes now lets `import speckit` work
without Matplotlib. `speckit.numba_status()` returns whether Numba runs
and, if it does not, the reason. With Matplotlib installed, import
behavior is unchanged. SpecKit still lists Matplotlib as a required
dependency. Whether the app bundles leave Matplotlib out is still open.

**One Rust host** manages document I/O, import checks, request identifiers,
cancellation, and figure export on native targets and WebAssembly. It
rejects stale replies so a late preview cannot replace a final result.
It never schedules frequency bins, estimates a spectrum, or computes error bars.

**Front ends** collect input and draw returned values. During pan, zoom,
or live selection, the front end may draw a temporary view with Metal,
Direct3D, WebGPU, or Canvas 2D. This can also help when navigating long
time series **[verify]**. Display buffers, decimated samples, and rounded
readouts never go back to the estimator.

## Platforms

| Platform | Interface and interactive drawing | Python engine |
|---|---|---|
| macOS 26 or later, Apple silicon | SwiftUI, Liquid Glass, AppKit where needed, Metal | Bundled CPython in a separate service |
| Windows | WinUI 3, Fluent, Mica, Direct3D | Bundled CPython in a separate process |
| Web | Semantic HTML, WebGPU or Canvas 2D | CPython compiled to WebAssembly in a Web Worker |

Desktop apps run offline. The browser loads its runtime and processes files
locally. Browser Numba is optional and requires a prototype that compiles
the actual kernels and matches direct Python results **[verify]**. Label
each result that used **NumPy fallback** or **Serial Numba**.

On desktop, Numba compiles at first launch as a visible foreground step.
The step names what is happening and shows elapsed time. It does not run
in the background. That visible step is planned, not built. The compiled
cache is written before the first analysis. If compilation fails, the app
shows the reason and offers the NumPy fallback. Numba keys its cache on
the kernel source, the Numba version, the Python version, and the CPU, so
the step repeats when an update replaces SpecKit, Numba, or Python, and
also on a different processor.

The proposed Web cap is 8,388,608 decoded float64 values across all loaded
channels and time columns (64 MiB) **[verify]**. Long multi-channel records
belong on the desktop apps.
The Web app must refuse work that exceeds the tested memory budget. It
must not truncate, downsample, or reduce precision to make an analysis fit.

Clean-machine checks are a release requirement. A Mac and a Windows PC
without Python must pass those checks before any release. Development
hosts can carry the work until then. Results from a development host are
not clean-machine evidence.

The Mac App Store requires the App Sandbox. A direct download does not.
How a sandboxed Mac engine receives sample data is still open. In a
sandbox trial the engine started and ran Numba, and shared memory worked.
The engine could not open a file path given by the app. The options are
that the host decodes the file and passes samples in shared memory, that
the host passes an already open file descriptor, or that the app passes a
security-scoped bookmark. None of those options is chosen.

Notarization waits until there is a real app to share.

## Import and time

Milestone 1 imports CSV, TSV, NumPy (`.npy`, `.npz`), and WAV. HDF5 is
planned for milestone 3. The exported Python script must load every
format the app claims.

A session records how time is known. On each signal, `sample_rate_hz` is
the only rate the engine uses. `rate_origin` is `user`, `file`,
`timestamps`, or `interval`. Three fields are optional. `time_column`
names a CSV or TSV column. `sample_interval_s` is the interval the
instrument reported, and the rate is exactly `1 / sample_interval_s`.
`start_time` is the time of sample 0, either seconds on an instrument
clock or an RFC 3339 calendar time as text. Some instruments report only
a start time and a sample interval, so a file may have no time column. A
time column and a separate start time are not combined. A rate derived
from timestamps carries rounding. Steps of 0.05 s over 8000 samples give
19.999999999999996 Hz, not 20 Hz. That plan has another digest than a
plan with a rate of 20 Hz. The session stores the derived value exactly.

## Reproducible documents

The apps and Python share one versioned document format. It records
source checksums, signals, selections, resolved settings, snapshots, figures,
engine versions, and the digest of the frequency plan. SpecKit supplies
the digest through `analyzer.spectral_plan().digest()`. Each signal also
records the time fields above.

A source may be embedded in the session or linked to the original file.
Whether a new session embeds or links by default is still open. An
embedded session replays anywhere and is larger. A record at the Web cap
of 8,388,608 values gave a 43.7 MB session. A linked session is small.
Replay then needs the original file and a matching checksum.

On reopen, check the schema, locate missing references,
and verify source checksums. Compare pinned SpecKit, NumPy, and
Python versions, then ask SpecKit to rebuild and check the plan digest
before replay. A mismatched run is labeled historical. A snapshot is never
silently overwritten.

## Edit and export the same figure

Version 1 requires WYSIWYG (what you see is what you get) on macOS,
Windows, and the Web. **The document's figure layout is the single source
for the editor, the settled canvas, and export.** The legend is off by
default. Later milestones add plotting commands such as add legend and
add text label. Those commands are planned, not built. Editing an axis
title, changing a label size or font, adding or moving a legend, or
placing a text block updates that layout directly once the figure editor
in milestone 4 exists. That editor is planned, not built.

The Rust host passes the layout and full-resolution SpecKit result to one
shared CPU renderer. It draws the editable page when the view settles and
produces PDF, SVG, and PNG from the same page. The standalone Python script
uses the same layout and exporter without a running app. No export uses
a screenshot of the GPU surface.

PDF and SVG text stays as outlines until the figure editor in milestone 4.

Choose a single-column or double-column preset, or set a custom page width
and height. Window size and PNG resolution change the display scale or
pixel count, never the page geometry. Use the figure's fonts, text metrics,
colors, and line styles on the page. System fonts are for toolbars,
inspectors, and other controls.

When movement ends, replace the temporary view with the CPU render for
the latest figure edit and full result. Never export or snapshot a preview.
The crosshair, live selection, editing handles, computing dimmer, and
preview label appear only on screen.

**Acceptance check [verify].** Compare the settled figure on each platform
with all three exported formats and the same files produced by Python.
Check page bounds, axis and legend positions, text baselines and wrapping,
font faces, colors, and strokes at a common scale. Confirm that overlays
are absent. Measure how quickly the CPU page appears after a gesture,
separately from the 60 fps interaction target **[verify]**.

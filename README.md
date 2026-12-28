# SpecKit for macOS, Windows and Web

**See what your noise is doing.** This repository holds the apps for
exploring measured signals on macOS, Windows, and the Web. The store
names are SpecKit for macOS and SpecKit for Windows. The executables are
`SpecKit.app` and `SpecKit.exe`. The aim is to show how a spectrum
changes, how uncertain each estimate is, and how to reproduce it in
Python.

**Status:** early development. There is no release to download yet. You
can build all three apps from this repository, and each one opens a single
signal. The [SpecKit Python library](https://github.com/mdovale/SpecKit) is available
separately and computes every spectral result.

## What works now

Each app does the same job on one signal:

1. Open a CSV, TSV, `.npy`, `.npz`, or WAV record. The app asks for the
   sample rate when the file does not give one.
2. See the one-sided amplitude spectral density with a ±1, ±2, or ±3 sigma
   band, and read the same values in a table.
3. Save a `.speckitsession` file. You choose whether it holds a copy of the
   record or a link to it.
4. Reopen that file on any of the three platforms or in Python. The app
   recomputes the spectrum and reports the largest difference.
5. Export the figure as PDF, SVG, or PNG, and a Python script that
   reproduces it with no app running.

Build steps and measured results are in the notes for
[macOS](apps/macos/README.md), [Windows](apps/windows/README.md), and the
[Web](apps/web/README.md). Every measurement so far comes from a
development machine. A Mac and a Windows PC without Python have not been
tested **[verify]**.

The [host contract](docs/reference/host-contract.md) lists the commands the
apps and Python share. The [prototypes](spikes/README.md) that came first
are kept for reference.

## Planned product

The apps will help experimental physicists and engineers:

1. Load a record and see its spectrum without writing code.
2. Find when and at what frequency something changed.
3. Determine which channels explain a feature.
4. Compare runs before and after a change.
5. Export a figure and the Python that made it.

The desktop apps will work offline and handle long multi-channel records.
The Web app will process smaller records locally without uploading them.
One Rust host manages imports, requests, documents, and figure export.
The three interfaces draw results and collect input.

HDF5 import is planned for a later milestone. A session records how time
is known, including cases where an instrument reports only a start time
and a sample interval.
A rate derived from timestamps is stored exactly, including its rounding.

## Edit the figure you export

Version 1 requires WYSIWYG (what you see is what you get) on all three
platforms. The legend is off by default. Later milestones add plotting
commands such as add legend and add text label. Those commands are
planned, not built. The figure editor in milestone 4 will let you edit an
axis title, resize labels, choose fonts, move a legend, or add a text
block directly on the page. That editor is planned, not built. Choose a
single-column, double-column, or custom page size.

The settled canvas and the PDF, SVG, and PNG files use the same figure
layout and CPU renderer. PDF and SVG text stays as outlines until
that editor exists. The goal is to preserve page geometry, text
placement, colors, and line styles, including when you export from the
standalone Python script **[verify]**. A temporary view during pan
or zoom is never the export source.

See the [architecture](docs/reference/architecture.md) for the platform
design and replay checks, and the [changelog](CHANGELOG.md) for progress.

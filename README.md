# SpecKit-app

**See what your noise is doing.** SpecKit-app is a project for exploring
measured signals on macOS, Windows, and the Web. The aim is to show how a
spectrum changes, how uncertain each estimate is, and how to reproduce it
in Python.

**Status:** design stage. There is no app to install or build yet.
Early [prototypes](spikes/README.md) test packaging and file portability.
The [SpecKit Python library](https://github.com/mdovale/SpecKit) is available
separately and computes every spectral result.

## Planned product

The apps will help experimental physicists and engineers:

1. Load a record and see its spectrum without writing code.
2. Find when and at what frequency something changed.
3. Determine which channels explain a feature.
4. Compare runs before and after a change.
5. Export a figure and the Python that made it.

The desktop apps will work offline and handle long multi-channel records.
The Web app will process smaller records locally without uploading them.
One Rust host will manage imports, requests, documents, and figure export.
The three interfaces will draw results and collect input.

## Edit the figure you export

Version 1 requires WYSIWYG (what you see is what you get) on all three
platforms. Edit an axis title, resize labels, choose fonts, move a legend,
or add a text block directly on the page. Choose a single-column,
double-column, or custom page size.

The settled canvas and the PDF, SVG, and PNG files will use the same
figure layout and CPU renderer. The goal is to preserve page geometry,
text placement, colors, and line styles, including when you export from
the standalone Python script **[verify]**. A temporary view during pan
or zoom is never the export source.

See the [architecture](docs/reference/architecture.md) for the platform
design and replay checks, and the [changelog](CHANGELOG.md) for progress.

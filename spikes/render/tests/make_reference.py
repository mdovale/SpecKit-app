"""Write the reference figure inputs for spike-render.

The arrays come from SpecKit. The renderer only draws them.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys

import numpy as np
from matplotlib import font_manager
from speckit.analysis import SpectrumAnalyzer


def write_f64(path: str, values: np.ndarray) -> None:
    np.asarray(values, dtype="<f8").tofile(path)


def layout(width: float, height: float, plot: dict, font_sha: str) -> dict:
    ink = [20, 20, 20, 255]
    return {
        "renderer_version": "spike-render/0",
        "width_pt": width,
        "height_pt": height,
        "background": [255, 255, 255, 255],
        "fonts": [
            {
                "id": "body",
                "family": "DejaVu Sans",
                "sha256": font_sha,
            }
        ],
        "plot": plot,
        "x": {
            "scale": "log",
            "min": 0.002,
            "max": 10.0,
            "title": "Frequency (Hz)",
            "title_style": {"font_id": "body", "size_pt": 8.0, "color": ink},
            "tick_style": {"font_id": "body", "size_pt": 7.0, "color": ink},
        },
        "y": {
            "scale": "linear",
            "min": 0.15,
            "max": 0.70,
            "title": "ASD (V/\u221aHz)",
            "title_style": {"font_id": "body", "size_pt": 8.0, "color": ink},
            "tick_style": {"font_id": "body", "size_pt": 7.0, "color": ink},
        },
        "frame_width_pt": 0.7,
        "grid": {"color": [210, 210, 210, 255], "width_pt": 0.4, "dash_pt": []},
        "series": [
            {
                "label": "ASD",
                "x": "f",
                "y": "asd",
                "line": {"color": [0, 90, 160, 255], "width_pt": 0.9, "dash_pt": []},
                "band": {
                    "label": "\u00b11\u03c3",
                    "lower": "band_lower",
                    "upper": "band_upper",
                    "fill": [0, 90, 160, 50],
                },
                "mark": {
                    "label": "one average",
                    "mask": "one_average",
                    "radius_pt": 2.2,
                    "stroke": {
                        "color": [180, 60, 20, 255],
                        "width_pt": 0.7,
                        "dash_pt": [],
                    },
                },
            }
        ],
        "legend": None,
        "texts": [
            {
                "x": plot["x"],
                "y": height - 16.0,
                "line_height_pt": 8.0,
                "text": (
                    "Reference spectrum from 8000 samples.\n"
                    "Band: asd \u2212/+ asd_dev. Circles: one average."
                ),
                "style": {"font_id": "body", "size_pt": 6.0, "color": ink},
            }
        ],
    }


def write_arrays(arrays_dir: str, result, scale: float, sigma: float) -> None:
    os.makedirs(arrays_dir, exist_ok=True)
    asd = result.asd * scale
    asd_dev = result.asd_dev * scale
    write_f64(os.path.join(arrays_dir, "f.f64"), result.f)
    write_f64(os.path.join(arrays_dir, "asd.f64"), asd)
    write_f64(os.path.join(arrays_dir, "asd_dev.f64"), asd_dev)
    write_f64(os.path.join(arrays_dir, "band_lower.f64"), asd - sigma * asd_dev)
    write_f64(os.path.join(arrays_dir, "band_upper.f64"), asd + sigma * asd_dev)
    write_f64(
        os.path.join(arrays_dir, "one_average.f64"),
        (result.K == 1).astype(np.float64),
    )
    write_f64(os.path.join(arrays_dir, "K.f64"), result.K)


def write_json(path: str, payload: dict) -> None:
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=2)
        handle.write("\n")


def main() -> None:
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "."
    os.makedirs(out_dir, exist_ok=True)
    arrays_dir = os.path.join(out_dir, "arrays")

    x = np.random.default_rng(0).standard_normal(8000)
    result = SpectrumAnalyzer(
        x,
        fs=20.0,
        Jdes=40,
        Kdes=10,
        win="kaiser",
        psll=200,
        order=0,
        olap=0.5,
        scheduler="vectorized_ltf",
    ).compute()

    write_arrays(arrays_dir, result, 1.0, 1.0)

    font_path = font_manager.findfont("DejaVu Sans")
    with open(font_path, "rb") as handle:
        font_sha = hashlib.sha256(handle.read()).hexdigest()

    small_plot = {"x": 50.0, "y": 12.0, "width": 186.0, "height": 112.0}
    small = layout(246.0, 180.0, small_plot, font_sha)
    custom = layout(
        510.0,
        260.0,
        {"x": 62.0, "y": 16.0, "width": 430.0, "height": 180.0},
        font_sha,
    )
    # Keep the two-line note above the lower margin on the larger page.
    custom["texts"][0]["y"] = 240.0
    # One explicit variant keeps a legend so legend drawing stays covered.
    with_legend = layout(246.0, 180.0, small_plot, font_sha)
    with_legend["legend"] = {
        "x": small_plot["x"] + small_plot["width"] - 78.0,
        "y": small_plot["y"] + 4.0,
        "style": {"font_id": "body", "size_pt": 7.0, "color": [20, 20, 20, 255]},
        "background": [255, 255, 255, 230],
    }

    write_json(os.path.join(out_dir, "layout.json"), small)
    write_json(os.path.join(out_dir, "layout_custom.json"), custom)
    write_json(os.path.join(out_dir, "layout_legend.json"), with_legend)

    # Product default: log-log axes and a ±3σ band. Bin 0 lower edge is negative.
    loglog_dir = os.path.join(out_dir, "loglog_3sigma")
    write_arrays(os.path.join(loglog_dir, "arrays"), result, 1.0, 3.0)
    loglog = layout(246.0, 180.0, small_plot, font_sha)
    loglog["y"]["scale"] = "log"
    loglog["y"]["min"] = 0.01
    loglog["y"]["max"] = 2.0
    loglog["series"][0]["band"]["label"] = "\u00b13\u03c3"
    loglog["texts"][0]["text"] = (
        "Reference spectrum from 8000 samples.\n"
        "Band: asd \u2212/+ 3 asd_dev. Circles: one average."
    )
    write_json(os.path.join(loglog_dir, "layout.json"), loglog)

    nano = result.asd * 1.0e-9
    nano_dev = result.asd_dev * 1.0e-9
    nano_lo = float(np.min(nano - 3.0 * nano_dev))
    nano_hi = float(np.max(nano + 3.0 * nano_dev))

    nano_linear_dir = os.path.join(out_dir, "nano_linear")
    write_arrays(os.path.join(nano_linear_dir, "arrays"), result, 1.0e-9, 3.0)
    nano_linear = layout(246.0, 180.0, small_plot, font_sha)
    nano_linear["y"]["scale"] = "linear"
    nano_linear["y"]["min"] = min(0.0, nano_lo)
    nano_linear["y"]["max"] = nano_hi * 1.05
    nano_linear["series"][0]["band"]["label"] = "\u00b13\u03c3"
    nano_linear["texts"][0]["text"] = (
        "Record scaled by 1e-9.\nBand: asd \u2212/+ 3 asd_dev. Circles: one average."
    )
    write_json(os.path.join(nano_linear_dir, "layout.json"), nano_linear)

    nano_log_dir = os.path.join(out_dir, "nano_log")
    write_arrays(os.path.join(nano_log_dir, "arrays"), result, 1.0e-9, 3.0)
    nano_log = layout(246.0, 180.0, small_plot, font_sha)
    nano_log["y"]["scale"] = "log"
    nano_log["y"]["min"] = 1.0e-10
    nano_log["y"]["max"] = 2.0e-9
    nano_log["series"][0]["band"]["label"] = "\u00b13\u03c3"
    nano_log["texts"][0]["text"] = (
        "Record scaled by 1e-9.\nBand: asd \u2212/+ 3 asd_dev. Circles: one average."
    )
    write_json(os.path.join(nano_log_dir, "layout.json"), nano_log)

    with open(os.path.join(out_dir, "font_path.txt"), "w", encoding="utf-8") as handle:
        handle.write(font_path + "\n")
    print(font_path)
    print(font_sha)
    print("bin0 loglog lower", float(result.asd[0] - 3.0 * result.asd_dev[0]))
    print("nano linear range", nano_linear["y"]["min"], nano_linear["y"]["max"])


if __name__ == "__main__":
    main()

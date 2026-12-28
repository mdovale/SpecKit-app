#!/usr/bin/env python3
"""Write native NumPy arrays and renderer output for the Web check."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}


def write_f64(path: Path, values: np.ndarray) -> None:
    np.asarray(values, dtype="<f8").tofile(path)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", required=True, type=Path)
    parser.add_argument("--fixture", required=True, type=Path)
    parser.add_argument("--layout", required=True, type=Path)
    parser.add_argument("--font", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--render-crate", required=True, type=Path)
    args = parser.parse_args()

    sys.path.insert(0, str(args.engine.parent))
    import spike_engine

    samples = np.load(args.fixture)
    request = {
        "start": 0,
        "stop": int(samples.size),
        "gain": 1.0,
        "offset": 0.0,
        "sample_rate_hz": 20.0,
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "repairs": [],
    }
    digest, arrays = spike_engine.compute(samples, request)
    plan = spike_engine._analyzer(samples, request).spectral_plan()
    mid = int(arrays["f"].size // 2)
    single = spike_engine.single_bin(
        samples,
        {
            **request,
            "frequency_hz": float(arrays["f"][mid]),
            "segment_length": int(plan.L[mid]),
        },
    )

    args.out.mkdir(parents=True, exist_ok=True)
    for name, values in arrays.items():
        write_f64(args.out / f"{name}.f64", values)
    for name, values in single.items():
        write_f64(args.out / f"single_{name}.f64", values)

    arrays_dir = args.out / "arrays"
    arrays_dir.mkdir(exist_ok=True)
    for name, values in arrays.items():
        write_f64(arrays_dir / f"{name}.f64", values)

    meta = {
        "plan_digest": digest,
        "bins": int(arrays["f"].size),
        "single_frequency_hz": float(arrays["f"][mid]),
        "single_segment_length": int(plan.L[mid]),
        "engine": spike_engine.describe(
            "49aa83a0a29228cf58baed403f34a57fb25227e957bd6eba22b89949f754201d"
        ),
    }
    (args.out / "native.json").write_text(json.dumps(meta, indent=2) + "\n")

    env = dict(**{k: v for k, v in dict(**__import__("os").environ).items()})
    env["CARGO_TARGET_DIR"] = str(args.out / "render-target")
    subprocess.run(
        [
            "cargo",
            "run",
            "--quiet",
            "--example",
            "render_figure",
            "--manifest-path",
            str(args.render_crate / "Cargo.toml"),
            "--",
            str(args.layout),
            str(arrays_dir),
            str(args.font),
            str(args.out / "render-scale2"),
            "2",
        ],
        check=True,
        env=env,
    )
    render_dir = args.out / "render-scale2"
    (args.out / "figure-scale2.png").write_bytes(
        (render_dir / "figure.png").read_bytes()
    )
    (args.out / "figure.svg").write_bytes((render_dir / "figure.svg").read_bytes())
    (args.out / "figure.pdf").write_bytes((render_dir / "figure.pdf").read_bytes())


if __name__ == "__main__":
    main()

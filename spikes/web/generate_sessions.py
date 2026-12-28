#!/usr/bin/env python3
"""Write native sessions used by the Web replay checks."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

SETTINGS = {
    "Jdes": 40,
    "Kdes": 10,
    "win": "kaiser",
    "psll": 200,
    "order": 0,
    "olap": 0.5,
    "scheduler": "vectorized_ltf",
}
WHEEL_SHA256 = "49aa83a0a29228cf58baed403f34a57fb25227e957bd6eba22b89949f754201d"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--fixture", required=True, type=Path)
    parser.add_argument("--layout", required=True, type=Path)
    parser.add_argument("--wheel", required=True, type=Path)
    parser.add_argument("--python-lib", required=True, type=Path)
    parser.add_argument("--python-spike", required=True, type=Path)
    parser.add_argument("--engine", required=True, type=Path)
    args = parser.parse_args()

    for path in (args.python_lib, args.python_spike, args.engine):
        sys.path.insert(0, str(path))

    from spike_session import write_session

    layout = json.loads(args.layout.read_text(encoding="utf-8"))
    args.out.mkdir(parents=True, exist_ok=True)
    common = {
        "sample_rate_hz": 20.0,
        "unit": "V",
        "channel": None,
        "settings": SETTINGS,
        "uncertainty": {"kind": "analytic", "sigma": 1},
        "layout": layout,
        "storage": "embedded",
        "wheel_path": args.wheel,
        "wheel_sha256": WHEEL_SHA256,
        "repairs": [],
    }

    cases = {
        "native-gain.speckitsession": {"gain": 0.5, "offset": 0.25},
        "native-selection.speckitsession": {"start": 1000, "stop": 7000},
        "native-jdes60.speckitsession": {
            "settings": {**SETTINGS, "Jdes": 60},
        },
        "native-empirical.speckitsession": {
            "uncertainty": {"kind": "empirical", "sigma": 3},
        },
    }
    written = {}
    for name, changes in cases.items():
        request = dict(common)
        request.update(changes)
        result = write_session(args.out / name, args.fixture, **request)
        written[name] = {
            "plan_digest": result["plan_digest"],
            "analysis_id": result["analysis_id"],
        }

    repairs_src = args.out / "native-gain.speckitsession"
    write_repairs_session(repairs_src, args.out / "native-repairs.speckitsession")
    (args.out / "native-sessions.json").write_text(
        json.dumps(written, indent=2) + "\n", encoding="utf-8"
    )


def write_repairs_session(source: Path, dest: Path) -> None:
    """Copy a session and record a repair the prototype cannot replay."""
    import spike_python

    archive = source.read_bytes()
    manifest_json, sources, arrays = spike_python.read_session(
        archive, 512 * 1024 * 1024, 1024 * 1024 * 1024
    )
    manifest = json.loads(manifest_json)
    manifest["signals"][0]["repairs"] = [{"kind": "interpolate"}]
    dest.write_bytes(spike_python.write_session(json.dumps(manifest), sources, arrays))


if __name__ == "__main__":
    main()

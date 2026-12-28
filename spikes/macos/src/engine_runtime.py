"""XPC engine runtime: map the shared sample array and call spike_engine.

The C service owns the XPC connection. This module receives a request
dictionary and an optional float64 sample buffer, then returns the same
header fields and arrays as spikes/engine/spike_engine.py.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import numpy as np

_ENGINE_DIR = Path(__file__).resolve().parent
if str(_ENGINE_DIR) not in sys.path:
    sys.path.insert(0, str(_ENGINE_DIR))

import spike_engine


def handle(request_json: str, samples, wheel_sha256: str) -> tuple[str, list]:
    """Run one engine operation and return JSON plus float64 arrays.

    Parameters
    ----
    request_json : str
        Request object with ``op`` and the spike_engine fields.
    samples : ndarray or None
        1-D float64 samples from the host shared-memory region. ``describe``
        ignores this value. Other operations require it.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel installed in this bundle.

    Returns
    ----
    header_json : str
        Reply header, including ``ok``, ``engine`` and ``arrays``.
    arrays : list of ndarray
        Little-endian float64 arrays named in header order.
    """
    request = json.loads(request_json)
    header = {
        "id": request.get("id"),
        "schema_version": spike_engine.SCHEMA_VERSION,
        "pid": os.getpid(),
    }
    arrays: dict[str, np.ndarray] = {}
    try:
        if request.get("schema_version") != spike_engine.SCHEMA_VERSION:
            raise ValueError(f"unsupported schema {request.get('schema_version')}")
        operation = request["op"]
        header["engine"] = spike_engine.describe(wheel_sha256)
        if operation == "describe":
            pass
        elif operation == "read_file":
            path = request["samples_path"]
            mapped = np.memmap(path, dtype="<f8", mode="r")
            header["nsamples"] = int(mapped.size)
            header["first"] = float(mapped[0]) if mapped.size else None
            del mapped
        else:
            if samples is None:
                raise ValueError("this operation needs the sample array")
            x = np.asarray(samples, dtype=np.float64)
            if operation == "plan":
                header["plan_digest"] = spike_engine.plan_digest(x, request)
            elif operation == "compute":
                header["plan_digest"], arrays = spike_engine.compute(x, request)
            elif operation == "single_bin":
                arrays = spike_engine.single_bin(x, request)
            else:
                raise ValueError(f"unknown operation {operation!r}")
        header["ok"] = True
    except Exception as error:  # noqa: BLE001
        arrays = {}
        header.update(ok=False, error=f"{type(error).__name__}: {error}")
    packed = []
    header["arrays"] = []
    for name, value in arrays.items():
        array = np.ascontiguousarray(value, dtype="<f8")
        header["arrays"].append([name, int(array.size)])
        packed.append(array)
    return json.dumps(header, allow_nan=False), packed

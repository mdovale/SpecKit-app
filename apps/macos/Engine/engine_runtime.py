"""XPC engine runtime: call speckit_engine.handle and pack the arrays.

The C service owns the XPC connection. This module receives a request JSON
string and an optional float64 sample buffer, then returns the header JSON
and the arrays named in that header.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np

_ENGINE_DIR = Path(__file__).resolve().parent
if str(_ENGINE_DIR) not in sys.path:
    sys.path.insert(0, str(_ENGINE_DIR))

import speckit_engine


def handle(request_json: str, samples, wheel_sha256: str) -> tuple[str, list]:
    """Run one engine operation and return JSON plus float64 arrays.

    Parameters
    ----------
    request_json : str
        Request object with ``schema`` ``speckit-request/1`` and ``op``.
    samples : ndarray or None
        1-D float64 samples from the host shared-memory region. ``describe``,
        ``warm_up_steps`` and ``warm_up`` ignore this value.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel installed in this bundle.

    Returns
    -------
    header_json : str
        Reply header, including ``ok``, ``engine`` and ``arrays``.
    arrays : list of ndarray
        Little-endian float64 arrays named in header order.
    """
    request = json.loads(request_json)
    array = None if samples is None else np.asarray(samples)
    header, packed = speckit_engine.handle(request, array, wheel_sha256)
    ordered = []
    for name, _count in header.get("arrays") or []:
        ordered.append(np.ascontiguousarray(packed[name], dtype="<f8"))
    return json.dumps(header, allow_nan=False), ordered

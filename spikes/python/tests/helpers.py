"""Helpers that compare arrays and rewrite a session archive in tests."""

from __future__ import annotations

import io
import json
import zipfile
from pathlib import Path

import numpy as np
from conftest import ARRAY_NAMES, PARITY_ATOL, PARITY_RTOL


def array_map(arrays: dict) -> dict[str, np.ndarray]:
    return {name: np.asarray(arrays[name], dtype="<f8") for name in ARRAY_NAMES}


def assert_exact_arrays(actual: dict, expected: dict) -> None:
    left = array_map(actual)
    right = array_map(expected)
    for name in ARRAY_NAMES:
        if left[name].tobytes() != right[name].tobytes():
            report_worst(name, left[name], right[name], exact=True)


def assert_parity_arrays(actual: dict, expected: dict) -> dict:
    """Compare with the SpecKit ASD parity limit. Return the worst bin."""
    left = array_map(actual)
    right = array_map(expected)
    worst = {
        "name": None,
        "bin": None,
        "abs": 0.0,
        "rel": 0.0,
        "frequency_hz": None,
    }
    for name in ARRAY_NAMES:
        a = left[name]
        b = right[name]
        if a.shape != b.shape:
            raise AssertionError(f"{name} shape {a.shape} != {b.shape}")
        nan_a = np.isnan(a)
        nan_b = np.isnan(b)
        if not np.array_equal(nan_a, nan_b):
            raise AssertionError(f"{name} NaN positions differ")
        finite = ~nan_a
        if not finite.any():
            continue
        error = np.abs(a[finite] - b[finite])
        limit = PARITY_ATOL + PARITY_RTOL * np.abs(b[finite])
        scale = np.where(limit == 0.0, np.inf, error / limit)
        local = int(np.argmax(scale))
        index = int(np.flatnonzero(finite)[local])
        abs_err = float(error[local])
        ref = float(b[index])
        rel = abs_err / abs(ref) if ref else (0.0 if abs_err == 0.0 else float("inf"))
        if worst["name"] is None or abs_err > worst["abs"]:
            freq = float(left["f"][index]) if index < left["f"].size else None
            worst = {
                "name": name,
                "bin": index,
                "abs": abs_err,
                "rel": rel,
                "frequency_hz": freq,
            }
        if abs_err > float(limit[local]):
            raise AssertionError(
                f"{name}: bin {index} abs {abs_err:.6e} rel {rel:.6e} "
                f"limit {float(limit[local]):.6e}"
            )
    return worst


def report_worst(
    name: str, actual: np.ndarray, expected: np.ndarray, exact: bool
) -> None:
    nan_mismatch = np.isnan(actual) != np.isnan(expected)
    if nan_mismatch.any():
        index = int(np.flatnonzero(nan_mismatch)[0])
        raise AssertionError(
            f"{name}: NaN mismatch at bin {index}: {actual[index]} vs {expected[index]}"
        )
    finite = ~np.isnan(expected)
    if not finite.any():
        raise AssertionError(f"{name}: arrays differ and every value is NaN")
    error = np.abs(actual[finite] - expected[finite])
    local = int(np.argmax(error))
    index = int(np.flatnonzero(finite)[local])
    abs_err = float(error[local])
    ref = float(expected[index])
    rel = abs_err / abs(ref) if ref else (0.0 if abs_err == 0.0 else float("inf"))
    kind = "exact" if exact else "parity"
    raise AssertionError(
        f"{name} {kind} mismatch: worst bin {index} abs {abs_err:.6e} rel {rel:.6e}"
    )


def rewrite_manifest(path: Path, mutate) -> None:
    with zipfile.ZipFile(path) as archive:
        members = {name: archive.read(name) for name in archive.namelist()}
    manifest = json.loads(members["session.json"])
    mutate(manifest)
    members["session.json"] = json.dumps(manifest).encode()
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in members.items():
            archive.writestr(name, data)
    path.write_bytes(buffer.getvalue())

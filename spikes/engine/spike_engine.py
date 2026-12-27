"""Prototype engine adapter: call SpecKit and return its float64 arrays.

The desktop services, the Web Worker and the exported script share this file.
SpecKit computes the plan, the spectrum, both widths and the plan digest.
This file applies the recorded calibration, selects samples and names the
backend that ran.
"""

from __future__ import annotations

import importlib.metadata
import json
import platform
import struct
import sys

import numpy as np

SCHEMA_VERSION = 0


def _numba_problem() -> str | None:
    """Return why Numba cannot be imported, or None when it can."""
    try:
        import numba  # noqa: F401
    # A broken native library may raise any type.
    except Exception as error:  # noqa: BLE001
        return f"{type(error).__name__}: {error}"
    return None


def describe(speckit_wheel_sha256: str) -> dict:
    """Return the backend, exact versions and any fallback reason."""
    problem = _numba_problem()
    from speckit import core

    enabled = bool(core._NUMBA_ENABLED)
    versions = {
        name: importlib.metadata.version(name) for name in ("numpy", "scipy", "speckit")
    }
    versions["python"] = platform.python_version()
    if enabled:
        versions["numba"] = importlib.metadata.version("numba")
        backend = "serial_numba" if sys.platform == "emscripten" else "numba"
        reason = None
    else:
        backend = "numpy_fallback"
        reason = problem or "SpecKit did not enable the installed Numba"
    return {
        "backend": backend,
        "fallback_reason": reason,
        "platform": f"{sys.platform}-{platform.machine()}",
        "versions": versions,
        "speckit_wheel_sha256": speckit_wheel_sha256,
    }


def _analyzer(samples, request: dict):
    from speckit import SpectrumAnalyzer

    x = np.asarray(samples)
    if x.dtype != np.float64 or x.ndim != 1:
        raise TypeError(f"expected 1-D float64 samples, got {x.ndim}-D {x.dtype}")
    if request.get("repairs"):
        raise NotImplementedError("this prototype cannot replay a repair")
    start, stop = request["start"], request["stop"]
    if not 0 <= start < stop <= x.size:
        raise ValueError(f"selection [{start}, {stop}) is outside {x.size} samples")
    x = request["gain"] * x[start:stop] + request["offset"]
    return SpectrumAnalyzer(x, fs=request["sample_rate_hz"], **request["settings"])


def _arrays(result, uncertainty: dict) -> dict[str, np.ndarray]:
    sigma = uncertainty["sigma"]
    if sigma not in (1, 2, 3):
        raise ValueError(f"sigma must be 1, 2 or 3, got {sigma}")
    names = {"analytic": "asd_dev", "empirical": "asd_emp_dev"}
    width = getattr(result, names[uncertainty["kind"]])
    segments = np.asarray(result.K)
    arrays = {
        "f": result.f,
        "asd": result.asd,
        "asd_dev": result.asd_dev,
        "asd_emp_dev": result.asd_emp_dev,
        "nu": result.nu,
        "K": segments,
        # The same expression as SpectrumResult.plot(errors=True).
        "band_lower": result.asd - sigma * width,
        "band_upper": result.asd + sigma * width,
        "one_average": segments == 1,
    }
    return {name: np.array(value, dtype="<f8") for name, value in arrays.items()}


def plan_digest(samples, request: dict) -> str:
    """Return SpecKit's digest of the frequency plan. It ignores the samples."""
    return _analyzer(samples, request).spectral_plan().digest()


def compute(samples, request: dict) -> tuple[str, dict[str, np.ndarray]]:
    """Return the plan digest and the full-resolution arrays."""
    analyzer = _analyzer(samples, request)
    digest = analyzer.spectral_plan().digest()
    return digest, _arrays(analyzer.compute(), request["uncertainty"])


def single_bin(samples, request: dict) -> dict[str, np.ndarray]:
    """Return the same arrays for one frequency and segment length."""
    result = _analyzer(samples, request).compute_single_bin(
        request["frequency_hz"], L=request["segment_length"]
    )
    return _arrays(result, request["uncertainty"])


def _read_exact(stream, size: int) -> bytes:
    data = stream.read(size)
    if len(data) != size:
        raise EOFError(f"expected {size} bytes, got {len(data)}")
    return data


def _write(stream, header: dict, arrays: dict[str, np.ndarray]) -> None:
    header["arrays"] = [[name, value.size] for name, value in arrays.items()]
    text = json.dumps(header, allow_nan=False).encode()
    stream.write(struct.pack("<I", len(text)) + text)
    for value in arrays.values():
        stream.write(value.tobytes())
    stream.flush()


def serve(source, sink, speckit_wheel_sha256: str) -> None:
    """Answer framed requests until the input closes.

    A frame is a little-endian uint32 length and that many bytes of JSON.
    A reply frame is followed by its raw '<f8' arrays, in header order.
    ``samples_path`` names a raw '<f8' file, which is mapped read-only.
    Every reply echoes the request ID and schema version.
    """
    engine = describe(speckit_wheel_sha256)
    while prefix := source.read(4):
        size = struct.unpack("<I", prefix)[0]
        request = json.loads(_read_exact(source, size))
        reply = {"id": request["id"], "schema_version": SCHEMA_VERSION}
        arrays: dict[str, np.ndarray] = {}
        try:
            if request["schema_version"] != SCHEMA_VERSION:
                raise ValueError(f"unsupported schema {request['schema_version']}")
            operation = request["op"]
            reply["engine"] = engine
            if operation != "describe":
                samples = np.memmap(request["samples_path"], dtype="<f8", mode="r")
                if operation == "plan":
                    reply["plan_digest"] = plan_digest(samples, request)
                elif operation == "compute":
                    reply["plan_digest"], arrays = compute(samples, request)
                elif operation == "single_bin":
                    arrays = single_bin(samples, request)
                else:
                    raise ValueError(f"unknown operation {operation!r}")
                del samples
            reply["ok"] = True
        # Report every error. Never retry on another backend.
        except Exception as error:  # noqa: BLE001
            arrays = {}
            reply.update(ok=False, error=f"{type(error).__name__}: {error}")
        _write(sink, reply, arrays)


if __name__ == "__main__":
    # Libraries may print. Keep that text out of the framed output.
    output = sys.stdout.buffer
    sys.stdout = sys.stderr
    serve(sys.stdin.buffer, output, sys.argv[1])

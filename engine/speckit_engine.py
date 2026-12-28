"""Call SpecKit and return the float64 arrays named by the host contract.

The XPC service, the Windows process and the Pyodide Worker share this
file. SpecKit computes the plan, the spectrum, both widths and the plan
digest. This file applies calibration, repairs and the sample range, then
names the backend that ran.
"""

from __future__ import annotations

import importlib.metadata
import json
import platform
import struct
import sys

import numpy as np

SCHEMA = "speckit-request/1"
ARRAY_NAMES = (
    "f",
    "asd",
    "asd_dev",
    "asd_emp_dev",
    "nu",
    "K",
    "band_lower",
    "band_upper",
    "one_average",
)
_SAMPLE_OPS = frozenset({"plan", "compute", "single_bin"})
_WARM_UP = (
    (
        "kaiser_plan",
        "Compile the Kaiser plan kernel for detrend orders -1, 0, 1 and 2",
        "kaiser",
        0,
    ),
    (
        "per_bin_order_m1",
        "Compile the per-bin kernel for detrend order -1",
        "hann",
        -1,
    ),
    (
        "per_bin_order_0",
        "Compile the per-bin kernel for detrend order 0",
        "hann",
        0,
    ),
    (
        "per_bin_poly",
        "Compile the per-bin kernel for detrend orders 1 and 2",
        "hann",
        1,
    ),
)


def describe(speckit_wheel_sha256: str) -> dict:
    """Return the backend, exact versions and any fallback reason.

    Parameters
    ----------
    speckit_wheel_sha256 : str
        SHA-256 of the SpecKit wheel installed for this engine.

    Returns
    -------
    dict
        ``backend``, ``fallback_reason``, ``platform``, ``versions`` and
        ``speckit_wheel_sha256``. Desktop Numba is ``numba``. Numba on
        Emscripten is ``serial_numba``. Otherwise the backend is
        ``numpy_fallback`` and ``fallback_reason`` is
        ``speckit.numba_status().reason``.
    """
    import speckit

    status = speckit.numba_status()
    versions = {
        name: importlib.metadata.version(name) for name in ("numpy", "scipy", "speckit")
    }
    versions["python"] = platform.python_version()
    if status.enabled:
        versions["numba"] = importlib.metadata.version("numba")
        backend = "serial_numba" if sys.platform == "emscripten" else "numba"
        reason = None
    else:
        backend = "numpy_fallback"
        reason = status.reason
    return {
        "backend": backend,
        "fallback_reason": reason,
        "platform": f"{sys.platform}-{platform.machine()}",
        "versions": versions,
        "speckit_wheel_sha256": speckit_wheel_sha256,
    }


def handle(request: dict, samples, wheel_sha256: str) -> tuple[dict, dict]:
    """Run one engine operation and return the reply header and arrays.

    Parameters
    ----------
    request : dict
        Request object with ``schema`` ``speckit-request/1`` and ``op``.
        Compute fields follow ``docs/reference/host-contract.md``.
    samples : ndarray or None
        1-D float64 samples. ``describe``, ``warm_up_steps`` and
        ``warm_up`` ignore this value. Other operations require it, or
        the ``samples_path`` fields that ``serve`` describes.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel installed for this engine.

    Returns
    -------
    header : dict
        Reply header. It echoes ``schema``, ``id``, ``op``, ``revision``,
        ``destination`` and ``kind``, then adds ``ok``, ``engine`` and
        ``arrays``. A digest mismatch sets ``digest_mismatch`` and leaves
        ``arrays`` empty. A failure sets ``ok`` false and ``error`` to the
        exception type and text.
    arrays : dict of ndarray
        Little-endian float64 arrays named in header order. Empty on
        failure or on a digest mismatch.
    """
    header = _echo(request)
    arrays: dict[str, np.ndarray] = {}
    try:
        if request.get("schema") != SCHEMA:
            raise ValueError(f"unsupported schema {request.get('schema')!r}")
        operation = request["op"]
        if operation == "use_numpy":
            _use_numpy()
        header["engine"] = describe(wheel_sha256)
        if operation in ("describe", "use_numpy"):
            pass
        elif operation == "warm_up_steps":
            header["steps"] = warm_up_steps()
        elif operation == "warm_up":
            warm_up(request["step"])
        elif operation in _SAMPLE_OPS:
            if samples is None and "samples_path" in request:
                samples = _map_samples(request)
            prepared = _prepare(samples, request)
            # Nothing below reads the mapping, so the caller can delete the file.
            samples = None
            analyzer = _analyzer(prepared, request)
            digest = analyzer.spectral_plan().digest()
            header["plan_digest"] = digest
            expected = request.get("expected_plan_digest")
            if expected is not None and digest != expected:
                header["digest_mismatch"] = True
            elif operation == "plan":
                pass
            elif operation == "compute":
                arrays = _arrays(analyzer.compute(), request["uncertainty"])
            else:
                result = analyzer.compute_single_bin(
                    request["frequency_hz"], L=request["segment_length"]
                )
                arrays = _arrays(result, request["uncertainty"])
        else:
            raise ValueError(f"unknown operation {operation!r}")
        header["ok"] = True
    except Exception as error:  # noqa: BLE001
        # Report every error. Never retry on another backend.
        arrays = {}
        header.update(
            ok=False,
            error=f"{type(error).__name__}: {error}",
        )
        header.pop("digest_mismatch", None)
        header.pop("plan_digest", None)
    packed = {}
    header["arrays"] = []
    for name in ARRAY_NAMES:
        if name not in arrays:
            continue
        array = np.ascontiguousarray(arrays[name], dtype="<f8")
        header["arrays"].append([name, int(array.size)])
        packed[name] = array
    return header, packed


def warm_up_steps() -> list[dict]:
    """Return the named compile steps the app settings can reach.

    Returns
    -------
    list of dict
        ``{"id", "title"}`` for the Kaiser plan kernel and for the
        per-bin kernels of orders -1, 0 and 1. Order 2 uses the same
        polynomial kernel as order 1. The list is empty without Numba.
    """
    import speckit

    if not speckit.numba_status().enabled:
        return []
    return [{"id": step_id, "title": title} for step_id, title, _, _ in _WARM_UP]


def warm_up(step: str) -> None:
    """Compile one kernel group on a small synthetic record.

    Parameters
    ----------
    step : str
        Identifier from ``warm_up_steps``.

    Raises
    ------
    ValueError
        If ``step`` is not one of the named steps.
    Exception
        Any error SpecKit raises while compiling or running the step.
    """
    chosen = None
    for step_id, _title, window, order in _WARM_UP:
        if step_id == step:
            chosen = (window, order)
            break
    if chosen is None:
        raise ValueError(f"unknown warm-up step {step!r}")
    window, order = chosen
    samples = np.random.default_rng(1).standard_normal(512)
    from speckit import SpectrumAnalyzer

    settings = {
        "Jdes": 20,
        "Kdes": 8,
        "win": window,
        "olap": 0.5,
        "order": order,
        "scheduler": "vectorized_ltf",
    }
    if window == "kaiser":
        settings["psll"] = 200
    SpectrumAnalyzer(samples, fs=20.0, **settings).compute()


def _use_numpy() -> None:
    """Switch this process to the NumPy fallback until it ends.

    A person chooses this after a kernel fails to compile.
    ``speckit.numba_status()`` then gives the reason.
    """
    import speckit.core

    speckit.core._NUMBA_ENABLED = False


def serve(source, sink, wheel_sha256: str) -> None:
    """Answer framed requests until the input closes.

    A frame is a little-endian uint32 length and that many bytes of JSON.
    A reply frame is followed by its raw ``<f8`` arrays, in header order.
    ``samples_path`` names a raw ``<f8`` file. ``samples_offset`` and
    ``samples_count`` select a slice in samples. The file is mapped
    read-only and closed before the reply. A file that cannot be mapped
    gives an error reply. JSON must not contain NaN.

    Parameters
    ----------
    source : binary file
        Framed request stream.
    sink : binary file
        Framed reply stream.
    wheel_sha256 : str
        SHA-256 of the SpecKit wheel installed for this engine.
    """
    while prefix := source.read(4):
        size = struct.unpack("<I", prefix)[0]
        request = _loads(_read_exact(source, size))
        header, arrays = handle(request, None, wheel_sha256)
        _write(sink, header, arrays)


def _echo(request: dict) -> dict:
    return {
        "schema": request.get("schema", SCHEMA),
        "id": request.get("id"),
        "op": request.get("op"),
        "revision": request.get("revision"),
        "destination": request.get("destination"),
        "kind": request.get("kind"),
    }


def _prepare(samples, request: dict) -> np.ndarray:
    x = np.asarray(samples)
    if x.dtype != np.float64 or x.ndim != 1:
        raise TypeError(f"expected 1-D float64 samples, got {x.ndim}-D {x.dtype}")
    calibrated = request["gain"] * x + request["offset"]
    repaired = _apply_repairs(calibrated, request.get("repairs") or [])
    start, stop = request["start"], request["stop"]
    if not 0 <= start < stop <= repaired.size:
        raise ValueError(
            f"selection [{start}, {stop}) is outside {repaired.size} samples"
        )
    return np.ascontiguousarray(repaired[start:stop], dtype=np.float64)


def _apply_repairs(samples: np.ndarray, repairs: list) -> np.ndarray:
    repaired = samples
    for repair in repairs:
        kind = repair.get("kind") if isinstance(repair, dict) else None
        if kind != "interpolate_nonfinite":
            raise ValueError(f"unknown repair {repair!r}")
        repaired = _interpolate_nonfinite(repaired)
    return repaired


def _interpolate_nonfinite(samples: np.ndarray) -> np.ndarray:
    """Fill interior non-finite samples by linear interpolation on index time.

    ``speckit.dsp.resample_series`` interpolates from the finite samples.
    A sample is filled only when a finite sample exists on both sides.
    Leading and trailing non-finite samples stay in place.
    """
    from speckit.dsp import resample_series

    finite = np.isfinite(samples)
    if bool(finite.all()) or not bool(finite.any()):
        return samples
    index = np.arange(samples.size, dtype=np.float64)
    filled = resample_series(index[finite], samples[finite], index)
    has_left = np.zeros(samples.size, dtype=bool)
    has_right = np.zeros(samples.size, dtype=bool)
    has_left[1:] = np.logical_or.accumulate(finite[:-1])
    has_right[:-1] = np.logical_or.accumulate(finite[::-1])[:-1][::-1]
    interior = (~finite) & has_left & has_right
    out = np.array(samples, dtype=np.float64, copy=True)
    out[interior] = filled[interior]
    return out


def _analyzer(samples: np.ndarray, request: dict):
    from speckit import SpectrumAnalyzer

    return SpectrumAnalyzer(
        samples, fs=request["sample_rate_hz"], **request["settings"]
    )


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


def _map_samples(request: dict) -> np.memmap:
    path = request["samples_path"]
    offset = int(request["samples_offset"])
    count = int(request["samples_count"])
    if offset < 0 or count < 0:
        raise ValueError("samples_offset and samples_count must be non-negative")
    return np.memmap(path, dtype="<f8", mode="r", offset=offset * 8, shape=(count,))


def _read_exact(stream, size: int) -> bytes:
    data = stream.read(size)
    if len(data) != size:
        raise EOFError(f"expected {size} bytes, got {len(data)}")
    return data


def _reject_nan(value: str):
    raise ValueError(f"JSON must not contain {value}")


def _loads(data: bytes) -> dict:
    return json.loads(data.decode("utf-8"), parse_constant=_reject_nan)


def _write(stream, header: dict, arrays: dict[str, np.ndarray]) -> None:
    text = json.dumps(header, allow_nan=False).encode()
    stream.write(struct.pack("<I", len(text)) + text)
    for name, _count in header["arrays"]:
        stream.write(arrays[name].tobytes())
    stream.flush()


if __name__ == "__main__":
    # Libraries may print. Keep that text out of the framed output.
    output = sys.stdout.buffer
    sys.stdout = sys.stderr
    serve(sys.stdin.buffer, output, sys.argv[1])

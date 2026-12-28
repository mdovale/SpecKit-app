"""Prototype session write, replay and export for the Python spike.

This module is not a product. SpecKit computes every spectral array, both
widths and the plan digest. The Rust host stores the archive. The renderer
draws the page. Band edges use the same expression as the engine adapter:
``asd ± sigma * width``.
"""

from __future__ import annotations

import hashlib
import json
import sys
import uuid
from pathlib import Path

import numpy as np
import spike_python

from spike_loaders import export_imports, exported_loader_source

SCHEMA = "speckit-session-spike/1"
MAX_DECODED_VALUES = 8_388_608
# A source file holds more bytes than its decoded values: a header, or text.
MAX_MEMBER_BYTES = 512 * 1024 * 1024
MAX_TOTAL_INFLATED_BYTES = 1024 * 1024 * 1024
PNG_SCALE = 4.0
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
ENGINE_DIR = Path(__file__).resolve().parent.parent / "engine"
if str(ENGINE_DIR) not in sys.path:
    sys.path.insert(0, str(ENGINE_DIR))


def sha256_bytes(data: bytes) -> str:
    """Return the lowercase SHA-256 hex digest of ``data``."""
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    """Return the lowercase SHA-256 hex digest of the file at ``path``."""
    return sha256_bytes(Path(path).read_bytes())


def default_font_path() -> Path:
    """Return Matplotlib's bundled DejaVu Sans file."""
    import matplotlib

    return Path(matplotlib.get_data_path()) / "fonts" / "ttf" / "DejaVuSans.ttf"


def figure_metadata(analysis: dict) -> list[tuple[str, str]]:
    """Return the metadata written on every exported page.

    ``analysis["engine"]`` must describe the engine that computed the arrays.
    """
    return [
        ("Title", "SpecKit ASD"),
        ("backend", analysis["engine"]["backend"]),
        ("plan_digest", analysis["plan_digest"]),
        ("schema", SCHEMA),
    ]


def _new_id(prefix: str) -> str:
    return f"{prefix}-{uuid.uuid4().hex}"


def _format_from_name(name: str) -> str:
    suffix = Path(name).suffix.lower()
    mapping = {
        ".npy": "npy",
        ".npz": "npz",
        ".csv": "csv",
        ".tsv": "tsv",
        ".wav": "wav",
    }
    if suffix not in mapping:
        raise ValueError(f"unsupported source suffix '{suffix}'")
    return mapping[suffix]


def _engine():
    import spike_engine

    return spike_engine


def _engine_record(wheel_sha256: str) -> dict:
    return _engine().describe(wheel_sha256)


def _request(signal: dict, selection: dict, analysis: dict) -> dict:
    """Return the engine request for one saved analysis."""
    return {
        "sample_rate_hz": signal["sample_rate_hz"],
        "start": selection["start"],
        "stop": selection["stop"],
        "gain": signal["gain"],
        "offset": signal["offset"],
        "repairs": signal["repairs"],
        "settings": analysis["settings"],
        "uncertainty": analysis["uncertainty"],
    }


def _cached_placeholders(analysis_id: str, arrays: dict) -> dict:
    cached = {}
    for name in arrays:
        cached[name] = {
            "member": f"results/{analysis_id}/{name}.npy",
            "len": 0,
            "sha256": "0" * 64,
        }
    return cached


def _arrays_to_bytes(arrays: dict) -> dict[str, bytes]:
    out = {}
    for name, values in arrays.items():
        array = np.asarray(values, dtype="<f8")
        if array.ndim != 1:
            raise ValueError(f"array '{name}' must be 1-D")
        out[name] = array.tobytes()
    return out


def _arrays_from_bytes(payload: dict) -> dict[str, np.ndarray]:
    return {
        name: np.frombuffer(data, dtype="<f8").copy() for name, data in payload.items()
    }


def _mismatch(kind: str, **fields) -> dict:
    item = {"kind": kind}
    item.update(fields)
    return item


def _pack(manifest: dict, embedded: dict, arrays: dict) -> bytes:
    """Return archive bytes that this module can reopen."""
    archive = spike_python.write_session(
        json.dumps(manifest),
        embedded,
        {name: _arrays_to_bytes(named) for name, named in arrays.items()},
    )
    # A file that cannot be reopened must fail here, before it is saved.
    spike_python.read_session(archive, MAX_MEMBER_BYTES, MAX_TOTAL_INFLATED_BYTES)
    return archive


def _inspect_kwargs(
    source_format: str,
    sample_rate_hz: float | None,
    sample_interval_s: float | None,
    time_column: str | None,
) -> dict:
    """Return inspect/decode options. WAV uses the rate stored in the file."""
    if source_format == "wav":
        return {}
    options = {}
    if sample_rate_hz is not None:
        options["sample_rate_hz"] = sample_rate_hz
    if sample_interval_s is not None:
        options["sample_interval_s"] = sample_interval_s
    if time_column is not None:
        options["time_column"] = time_column
    return options


def _column_name(inspection: dict, token: str | None) -> str | None:
    """Return the inspect name. Allow a column index or an .npz .npy suffix."""
    if token is None:
        return None
    names = [item["name"] for item in inspection["channels"]]
    candidates = [token]
    if token.endswith(".npy"):
        candidates.append(token[: -len(".npy")])
    for candidate in candidates:
        if candidate in names:
            return candidate
        indexed = f"{candidate}/0"
        if indexed in names:
            return indexed
    if token.isdigit():
        index = int(token)
        if 0 <= index < len(names):
            return names[index] if names[index] is not None else token
    raise ValueError(f"unknown channel {token!r}")


def write_session(
    output_path,
    source_path,
    *,
    sample_rate_hz: float | None = None,
    sample_interval_s: float | None = None,
    time_column: str | None = None,
    start_time: dict | None = None,
    unit: str = "V",
    channel=None,
    gain: float = 1.0,
    offset: float = 0.0,
    start: int = 0,
    stop: int | None = None,
    settings: dict,
    uncertainty: dict,
    layout: dict,
    storage: str = "embedded",
    wheel_path=None,
    wheel_sha256: str | None = None,
    repairs: list | None = None,
    selection_name: str = "all",
    session_id: str | None = None,
) -> dict:
    """Compute one analysis and write a ``.speckitsession`` archive.

    SpecKit supplies the arrays and the plan digest. The host writes the ZIP.
    The sample rate stored in the session is the rate the host inspection
    returns.
    """
    repairs = list(repairs or [])
    if repairs:
        raise NotImplementedError("this prototype cannot replay a repair")
    source_path = Path(source_path)
    source_bytes = source_path.read_bytes()
    original_name = source_path.name
    source_format = _format_from_name(original_name)
    if wheel_sha256 is None:
        if wheel_path is None:
            raise ValueError("wheel_sha256 or wheel_path is required")
        wheel_sha256 = sha256_file(Path(wheel_path))
    options = _inspect_kwargs(
        source_format, sample_rate_hz, sample_interval_s, time_column
    )
    inspection = json.loads(
        spike_python.inspect(
            source_bytes,
            source_format,
            MAX_DECODED_VALUES,
            **options,
        )
    )
    stored_channel = _column_name(inspection, None if channel is None else str(channel))
    stored_time = None if time_column is None else _column_name(inspection, time_column)
    samples = np.frombuffer(
        spike_python.decode_channel(
            source_bytes,
            source_format,
            MAX_DECODED_VALUES,
            stored_channel,
            **options,
        ),
        dtype="<f8",
    ).copy()
    n_samples = int(samples.size)
    if stop is None:
        stop = n_samples
    rate_hz = float(inspection["sample_rate_hz"])
    engine = _engine_record(wheel_sha256)
    request = _request(
        {
            "sample_rate_hz": rate_hz,
            "gain": gain,
            "offset": offset,
            "repairs": repairs,
        },
        {"start": start, "stop": stop},
        {"settings": settings, "uncertainty": uncertainty},
    )
    digest, arrays = _engine().compute(samples, request)
    source_id = _new_id("src")
    signal_id = _new_id("sig")
    selection_id = _new_id("sel")
    analysis_id = _new_id("an")
    figure_id = _new_id("fig")
    if storage == "embedded":
        storage_value = {
            "kind": "embedded",
            "member": f"sources/{source_id}/{original_name}",
        }
        embedded = {source_id: source_bytes}
    elif storage == "linked":
        storage_value = {"kind": "linked", "path_hint": str(source_path)}
        embedded = {}
    else:
        raise ValueError(f"storage must be 'embedded' or 'linked', got {storage!r}")
    manifest = {
        "schema": SCHEMA,
        "session_id": session_id or _new_id("sess"),
        "revision": 1,
        "sources": [
            {
                "id": source_id,
                "original_name": original_name,
                "format": source_format,
                "sha256": inspection["sha256"],
                "byte_len": len(source_bytes),
                "storage": storage_value,
            }
        ],
        "signals": [
            {
                "id": signal_id,
                "source_id": source_id,
                "channel": stored_channel,
                "n_samples": n_samples,
                "sample_rate_hz": rate_hz,
                "rate_origin": inspection["rate_origin"],
                "time_column": stored_time,
                "sample_interval_s": sample_interval_s,
                "start_time": start_time,
                "unit": unit,
                "gain": float(gain),
                "offset": float(offset),
                "repairs": repairs,
            }
        ],
        "selections": [
            {
                "id": selection_id,
                "name": selection_name,
                "start": int(start),
                "stop": int(stop),
            }
        ],
        "analyses": [
            {
                "id": analysis_id,
                "signal_ids": [signal_id],
                "selection_id": selection_id,
                "settings": settings,
                "uncertainty": uncertainty,
                "plan_digest": digest,
                "engine": engine,
                "arrays": _cached_placeholders(analysis_id, arrays),
            }
        ],
        "figures": [
            {
                "id": figure_id,
                "analysis_id": analysis_id,
                "layout": layout,
            }
        ],
    }
    archive = _pack(manifest, embedded, {analysis_id: arrays})
    Path(output_path).write_bytes(archive)
    analysis = manifest["analyses"][0]
    return {
        "path": str(output_path),
        "session_id": manifest["session_id"],
        "source_id": source_id,
        "analysis_id": analysis_id,
        "plan_digest": digest,
        "backend": engine["backend"],
        "arrays": arrays,
        "metadata": figure_metadata(analysis),
        "engine": engine,
        "findings": inspection["findings"],
    }


def _read_archive(path: Path) -> tuple[dict, dict, dict]:
    manifest_json, embedded, arrays = spike_python.read_session(
        Path(path).read_bytes(),
        MAX_MEMBER_BYTES,
        MAX_TOTAL_INFLATED_BYTES,
    )
    decoded = {
        analysis_id: _arrays_from_bytes(named) for analysis_id, named in arrays.items()
    }
    return json.loads(manifest_json), embedded, decoded


def _locate_source(
    source: dict,
    embedded: dict,
    linked_paths: dict | None,
) -> tuple[bytes | None, dict | None]:
    storage = source["storage"]
    if storage["kind"] == "embedded":
        data = embedded.get(source["id"])
        if data is None:
            return None, _mismatch("missing_embedded", source_id=source["id"])
        digest = sha256_bytes(data)
        if digest != source["sha256"]:
            return None, _mismatch(
                "checksum",
                source_id=source["id"],
                expected=source["sha256"],
                actual=digest,
            )
        return data, None
    path = None if not linked_paths else linked_paths.get(source["id"])
    try:
        data = None if path is None else Path(path).read_bytes()
    except FileNotFoundError:
        data = None
    status = json.loads(spike_python.verify_linked(json.dumps(source), data))
    if status["status"] == "match":
        return data, None
    if status["status"] == "missing":
        return None, _mismatch("missing_link", source_id=source["id"])
    if status["status"] == "wrong_length":
        return None, _mismatch(
            "length",
            source_id=source["id"],
            expected=status["expected"],
            actual=status["actual"],
        )
    return None, _mismatch(
        "checksum",
        source_id=source["id"],
        expected=status["expected"],
        actual=status["actual"],
    )


def _analysis_by_id(manifest: dict, analysis_id: str | None) -> dict:
    if analysis_id is None:
        return manifest["analyses"][0]
    for analysis in manifest["analyses"]:
        if analysis["id"] == analysis_id:
            return analysis
    raise KeyError(f"analysis '{analysis_id}' is not in the session")


def replay_session(
    session_path,
    *,
    linked_paths: dict | None = None,
    wheel_path=None,
    wheel_sha256: str | None = None,
    analysis_id: str | None = None,
    recompute: bool = True,
    recompute_after_mismatch: bool = False,
    output_path=None,
) -> dict:
    """Read a session, check pins and the plan digest, then recompute.

    A mismatch marks the cached arrays as historical and stops. Recomputing
    after a mismatch needs ``recompute_after_mismatch=True`` and a new
    ``output_path``. It adds an analysis with a new identifier. It is refused
    when the original source bytes are unavailable or changed.

    ``historical`` describes ``arrays``. ``saved_arrays`` never changes.
    """
    session_path = Path(session_path)
    result = {
        "ok": False,
        "historical": True,
        "recomputed": False,
        "mismatches": [],
        "backend_change": None,
        "saved_backend": None,
        "current_backend": None,
        "plan_digest": None,
        "analysis_id": None,
        "arrays": {},
        "saved_arrays": {},
        "engine": None,
    }
    try:
        manifest, embedded, saved_arrays = _read_archive(session_path)
    except spike_python.SpikeError as error:
        message = str(error)
        kind = "schema" if "unsupported schema" in message else "archive"
        result["mismatches"] = [_mismatch(kind, message=message)]
        return result
    analysis = _analysis_by_id(manifest, analysis_id)
    result["analysis_id"] = analysis["id"]
    result["saved_backend"] = analysis["engine"]["backend"]
    result["plan_digest"] = analysis["plan_digest"]
    result["saved_arrays"] = saved_arrays.get(analysis["id"], {})
    result["arrays"] = result["saved_arrays"]
    if wheel_sha256 is None:
        if wheel_path is None:
            raise ValueError("wheel_sha256 or wheel_path is required")
        wheel_sha256 = sha256_file(Path(wheel_path))
    current_engine = _engine_record(wheel_sha256)
    result["current_backend"] = current_engine["backend"]
    result["engine"] = current_engine

    source_bytes = {}
    for source in manifest["sources"]:
        data, problem = _locate_source(source, embedded, linked_paths)
        if problem is not None:
            result["mismatches"].append(problem)
        else:
            source_bytes[source["id"]] = data
    pins = json.loads(
        spike_python.compare_pins(
            json.dumps(analysis["engine"]),
            json.dumps(current_engine),
        )
    )
    result["backend_change"] = pins["backend_change"]
    for item in pins["mismatches"]:
        result["mismatches"].append(
            _mismatch(
                "pin",
                field=item["field"],
                saved=item["saved"],
                current=item["current"],
            )
        )

    signal = next(
        item for item in manifest["signals"] if item["id"] == analysis["signal_ids"][0]
    )
    selection = next(
        item
        for item in manifest["selections"]
        if item["id"] == analysis["selection_id"]
    )
    if signal["repairs"]:
        result["mismatches"].append(
            _mismatch("repairs", message="this prototype cannot replay a repair")
        )

    # Without the original bytes, or with a repair, nothing can be recomputed.
    if signal["source_id"] not in source_bytes or signal["repairs"]:
        return result
    if result["mismatches"] and not recompute_after_mismatch:
        return result

    source = next(
        item for item in manifest["sources"] if item["id"] == signal["source_id"]
    )
    options = _inspect_kwargs(
        source["format"],
        signal["sample_rate_hz"] if signal["rate_origin"] == "user" else None,
        signal.get("sample_interval_s"),
        signal.get("time_column"),
    )
    inspection = json.loads(
        spike_python.inspect(
            source_bytes[signal["source_id"]],
            source["format"],
            MAX_DECODED_VALUES,
            **options,
        )
    )
    inspected_rate = float(inspection["sample_rate_hz"])
    if inspected_rate != float(signal["sample_rate_hz"]):
        result["mismatches"].append(
            _mismatch(
                "sample_rate",
                saved=signal["sample_rate_hz"],
                inspected=inspected_rate,
            )
        )
        if not recompute_after_mismatch:
            return result
    samples = np.frombuffer(
        spike_python.decode_channel(
            source_bytes[signal["source_id"]],
            source["format"],
            MAX_DECODED_VALUES,
            signal["channel"],
            **options,
        ),
        dtype="<f8",
    ).copy()
    request = _request(signal, selection, analysis)
    rebuilt = _engine().plan_digest(samples, request)
    if rebuilt != analysis["plan_digest"]:
        result["mismatches"].append(
            _mismatch("plan_digest", saved=analysis["plan_digest"], rebuilt=rebuilt)
        )
        if not recompute_after_mismatch:
            return result
    if not result["mismatches"]:
        result["ok"] = True
        result["historical"] = False
        if recompute:
            _, result["arrays"] = _engine().compute(samples, request)
            result["recomputed"] = True
        return result

    if output_path is None or Path(output_path).resolve() == session_path.resolve():
        raise ValueError(
            "recompute after a mismatch needs a new output path; "
            "the saved analysis is not overwritten"
        )
    digest, arrays = _engine().compute(samples, request)
    new_id = _new_id("an")
    manifest["analyses"].append(
        {
            **analysis,
            "id": new_id,
            "plan_digest": digest,
            "engine": current_engine,
            "arrays": _cached_placeholders(new_id, arrays),
        }
    )
    manifest["revision"] += 1
    manifest["figures"] += [
        {**figure, "id": _new_id("fig"), "analysis_id": new_id}
        for figure in manifest["figures"]
        if figure["analysis_id"] == analysis["id"]
    ]
    archive = _pack(manifest, embedded, {**saved_arrays, new_id: arrays})
    Path(output_path).write_bytes(archive)
    # "ok" stays false: the saved analysis was not reproduced.
    result.update(
        historical=False,
        recomputed=True,
        analysis_id=new_id,
        plan_digest=digest,
        arrays=arrays,
    )
    return result


def render_arrays(
    layout: dict,
    arrays: dict,
    fonts: dict,
    metadata: list[tuple[str, str]],
    scale: float = PNG_SCALE,
) -> dict:
    """Draw one page to PNG, SVG and PDF with the renderer binding."""
    layout_json = json.dumps(layout)
    array_bytes = _arrays_to_bytes(arrays)
    png = spike_python.render_png(layout_json, array_bytes, fonts, metadata, scale)
    svg = spike_python.render_svg(layout_json, array_bytes, fonts, metadata)
    pdf = spike_python.render_pdf(layout_json, array_bytes, fonts, metadata)
    return {"png": bytes(png), "svg": svg, "pdf": bytes(pdf)}


def export_script(session_path, output_path, analysis_id: str | None = None) -> Path:
    """Write a standalone ``.py`` that rebuilds the arrays and the figure."""
    manifest, _, _ = _read_archive(Path(session_path))
    analysis = _analysis_by_id(manifest, analysis_id)
    signal = next(
        item for item in manifest["signals"] if item["id"] == analysis["signal_ids"][0]
    )
    selection = next(
        item
        for item in manifest["selections"]
        if item["id"] == analysis["selection_id"]
    )
    source = next(
        item for item in manifest["sources"] if item["id"] == signal["source_id"]
    )
    if source["format"] == "hdf5":
        raise NotImplementedError("HDF5 is out of scope")
    if source["format"] not in ("npy", "npz", "csv", "tsv", "wav"):
        raise NotImplementedError(
            f"this prototype cannot export a script for {source['format']}"
        )
    figure = next(
        (item for item in manifest["figures"] if item["analysis_id"] == analysis["id"]),
        None,
    )
    layout = None if figure is None else figure["layout"]
    metadata = figure_metadata(analysis)
    text = _export_source(
        source=source,
        signal=signal,
        selection=selection,
        analysis=analysis,
        layout=layout,
        metadata=metadata,
        loader_source=exported_loader_source(source["format"]),
        loader_name={
            "npy": "load_npy",
            "npz": "load_npz",
            "csv": "load_csv",
            "tsv": "load_tsv",
            "wav": "load_wav",
        }[source["format"]],
        loader_imports=export_imports(source["format"]),
    )
    output_path = Path(output_path)
    # Python reads source as UTF-8 on every platform.
    output_path.write_bytes(text.encode("utf-8"))
    return output_path


def _export_source(
    *,
    source: dict,
    signal: dict,
    selection: dict,
    analysis: dict,
    layout: dict | None,
    metadata: list[tuple[str, str]],
    loader_source: str,
    loader_name: str,
    loader_imports: str,
) -> str:
    settings_json = json.dumps(analysis["settings"])
    uncertainty_json = json.dumps(analysis["uncertainty"])
    pins_json = json.dumps(analysis["engine"])
    layout_json = "null" if layout is None else json.dumps(layout)
    metadata_json = json.dumps(metadata)
    repairs_json = json.dumps(signal["repairs"])
    time_column_json = json.dumps(signal.get("time_column"))
    interval_json = json.dumps(signal.get("sample_interval_s"))
    start_time_json = json.dumps(signal.get("start_time"))
    return f'''#!/usr/bin/env python3
"""Standalone replay of one SpecKit analysis.

This file is a prototype export. It needs no running app. SpecKit computes
the plan digest, the spectrum and both widths. Band edges use
asd ± sigma * width, the same expression as SpectrumResult.plot.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.metadata
import json
import platform
import sys
from pathlib import Path

{loader_imports}

SOURCE_NAME = {source["original_name"]!r}
SOURCE_SHA256 = {source["sha256"]!r}
CHANNEL = {signal["channel"]!r}
UNIT = {signal["unit"]!r}
SELECTION_NAME = {selection["name"]!r}
SAMPLE_RATE_HZ = {float(signal["sample_rate_hz"])!r}
N_SAMPLES = {int(signal["n_samples"])!r}
TIME_COLUMN = json.loads({time_column_json!r})
SAMPLE_INTERVAL_S = json.loads({interval_json!r})
START_TIME = json.loads({start_time_json!r})
GAIN = {float(signal["gain"])!r}
OFFSET = {float(signal["offset"])!r}
START = {int(selection["start"])!r}
STOP = {int(selection["stop"])!r}
PLAN_DIGEST = {analysis["plan_digest"]!r}
PNG_SCALE = {PNG_SCALE!r}
SETTINGS = json.loads({settings_json!r})
UNCERTAINTY = json.loads({uncertainty_json!r})
PINS = json.loads({pins_json!r})
LAYOUT = json.loads({layout_json!r})
METADATA = json.loads({metadata_json!r})
REPAIRS = json.loads({repairs_json!r})
WHEEL_SHA256 = {analysis["engine"]["speckit_wheel_sha256"]!r}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def current_engine(wheel_sha256: str) -> dict:
    import speckit

    status = speckit.numba_status()
    enabled = bool(status.enabled)
    versions = {{
        name: importlib.metadata.version(name)
        for name in ("numpy", "scipy", "speckit")
    }}
    versions["python"] = platform.python_version()
    if enabled:
        versions["numba"] = importlib.metadata.version("numba")
        backend = "serial_numba" if sys.platform == "emscripten" else "numba"
        reason = None
    else:
        backend = "numpy_fallback"
        reason = status.reason
    return {{
        "backend": backend,
        "fallback_reason": reason,
        "platform": f"{{sys.platform}}-{{platform.machine()}}",
        "versions": versions,
        "speckit_wheel_sha256": wheel_sha256,
    }}


def compare_pins(saved: dict, current: dict) -> tuple[list, object]:
    mismatches = []
    both_numba = saved["backend"] in ("numba", "serial_numba") and current[
        "backend"
    ] in ("numba", "serial_numba")
    keys = set(saved["versions"]) | set(current["versions"])
    for key in sorted(keys):
        if key in ("numba", "llvmlite") and not both_numba:
            continue
        saved_v = saved["versions"].get(key, "")
        current_v = current["versions"].get(key, "")
        if saved_v != current_v:
            mismatches.append(
                {{"field": f"versions.{{key}}", "saved": saved_v, "current": current_v}}
            )
    if saved["speckit_wheel_sha256"] != current["speckit_wheel_sha256"]:
        mismatches.append(
            {{
                "field": "speckit_wheel_sha256",
                "saved": saved["speckit_wheel_sha256"],
                "current": current["speckit_wheel_sha256"],
            }}
        )
    backend_change = None
    if saved["backend"] != current["backend"]:
        backend_change = (saved["backend"], current["backend"])
    return mismatches, backend_change


{loader_source}


def load_samples(payload: bytes) -> np.ndarray:
    try:
        values = {loader_name}(payload, CHANNEL)
    except Exception as error:
        raise SystemExit(str(error)) from error
    array = np.asarray(values, dtype=np.float64)
    if array.ndim != 1:
        raise SystemExit("expected a 1-D float64 record")
    return array


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "data",
        nargs="?",
        default=None,
        help="original data file; default is next to this script",
    )
    parser.add_argument("--out-dir", default=".")
    parser.add_argument("--wheel", default=None)
    parser.add_argument("--font", default=None)
    args = parser.parse_args(argv)
    # A unit such as Ω must not stop the script on a legacy console.
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.stderr.reconfigure(errors="backslashreplace")
    script_dir = Path(__file__).resolve().parent
    data_path = Path(args.data) if args.data else script_dir / SOURCE_NAME
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    if REPAIRS:
        print("this prototype cannot replay a repair", file=sys.stderr)
        return 1
    payload = data_path.read_bytes()
    digest = hashlib.sha256(payload).hexdigest()
    if digest != SOURCE_SHA256:
        print(
            f"source checksum {{digest}} does not match {{SOURCE_SHA256}}",
            file=sys.stderr,
        )
        return 1
    wheel_sha256 = WHEEL_SHA256
    if args.wheel:
        wheel_sha256 = sha256_file(Path(args.wheel))
    else:
        print(
            "the SpecKit wheel was not checked; pass --wheel to compare it with "
            f"SHA-256 {{WHEEL_SHA256}}",
            file=sys.stderr,
        )
    engine = current_engine(wheel_sha256)
    mismatches, backend_change = compare_pins(PINS, engine)
    if backend_change is not None:
        print(
            "backend changed from "
            f"{{backend_change[0]}} to {{backend_change[1]}}; "
            "the saved result keeps its original label "
            f"{{PINS['backend']}}"
        )
    if mismatches:
        print("version pin mismatch:", json.dumps(mismatches), file=sys.stderr)
        return 1
    samples = load_samples(payload)
    if samples.size != N_SAMPLES:
        print(
            f"loaded {{samples.size}} samples, session stores {{N_SAMPLES}}",
            file=sys.stderr,
        )
        return 1
    selected = GAIN * samples[START:STOP] + OFFSET
    from speckit import SpectrumAnalyzer

    analyzer = SpectrumAnalyzer(selected, fs=SAMPLE_RATE_HZ, **SETTINGS)
    rebuilt = analyzer.spectral_plan().digest()
    if rebuilt != PLAN_DIGEST:
        print(
            f"plan digest {{rebuilt}} does not match {{PLAN_DIGEST}}",
            file=sys.stderr,
        )
        return 1
    result = analyzer.compute()
    sigma = UNCERTAINTY["sigma"]
    width_name = "asd_dev" if UNCERTAINTY["kind"] == "analytic" else "asd_emp_dev"
    width = getattr(result, width_name)
    segments = np.asarray(result.K)
    arrays = {{
        "f": np.asarray(result.f, dtype="<f8"),
        "asd": np.asarray(result.asd, dtype="<f8"),
        "asd_dev": np.asarray(result.asd_dev, dtype="<f8"),
        "asd_emp_dev": np.asarray(result.asd_emp_dev, dtype="<f8"),
        "nu": np.asarray(result.nu, dtype="<f8"),
        "K": np.asarray(segments, dtype="<f8"),
        "band_lower": np.asarray(result.asd - sigma * width, dtype="<f8"),
        "band_upper": np.asarray(result.asd + sigma * width, dtype="<f8"),
        "one_average": np.asarray(segments == 1, dtype="<f8"),
    }}
    np.savez(out_dir / "arrays.npz", **arrays)
    try:
        import spike_python
    except ImportError:
        print("no figure was written: the renderer binding is missing")
        return 1
    if LAYOUT is None:
        print("no figure was written: the session has no layout")
        return 1
    if args.font:
        font_path = Path(args.font)
    else:
        import matplotlib

        font_path = (
            Path(matplotlib.get_data_path()) / "fonts" / "ttf" / "DejaVuSans.ttf"
        )
    fonts = {{font["id"]: font_path.read_bytes() for font in LAYOUT["fonts"]}}
    array_bytes = {{name: value.tobytes() for name, value in arrays.items()}}
    # The page names the engine that computed these arrays, not the saved one.
    metadata = [
        (key, engine["backend"] if key == "backend" else value)
        for key, value in METADATA
    ]
    layout_json = json.dumps(LAYOUT)
    (out_dir / "figure.png").write_bytes(
        spike_python.render_png(
            layout_json, array_bytes, fonts, metadata, PNG_SCALE
        )
    )
    (out_dir / "figure.svg").write_bytes(
        spike_python.render_svg(layout_json, array_bytes, fonts, metadata).encode()
    )
    (out_dir / "figure.pdf").write_bytes(
        spike_python.render_pdf(layout_json, array_bytes, fonts, metadata)
    )
    time_bits = [f"sample rate {{SAMPLE_RATE_HZ}} Hz"]
    if SAMPLE_INTERVAL_S is not None:
        time_bits.append(f"sample interval {{SAMPLE_INTERVAL_S}} s")
    if TIME_COLUMN is not None:
        time_bits.append(f"time column {{TIME_COLUMN}}")
    if START_TIME is not None:
        time_bits.append(
            f"start time {{START_TIME['kind']}} {{START_TIME['value']}}"
        )
    print(
        f"wrote arrays for {{SELECTION_NAME}} in {{UNIT}}; "
        f"backend {{engine['backend']}}; "
        + "; ".join(time_bits)
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
'''

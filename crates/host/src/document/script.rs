//! Standalone Python that rebuilds one analysis and the default page.
//!
//! Loader functions are cut from `python/speckit_loaders.py` by their
//! top-level `def` names. The host does not keep a second copy of those
//! functions.

use speckit_format::session::{Analysis, Selection, Signal, Source, SourceFormat};

const PRODUCT_LOADERS: &str = include_str!("../../../../python/speckit_loaders.py");

pub fn export_script(
    source: &Source,
    signal: &Signal,
    selection: &Selection,
    analysis: &Analysis,
    layout_json: &str,
    metadata: &[(String, String)],
) -> Result<String, String> {
    let (loader_imports, loader_source, loader_name) = loader_for(source.format)?;
    let digest = analysis
        .plan_digest
        .as_deref()
        .ok_or_else(|| "the analysis has no plan digest".to_string())?;
    let engine = analysis
        .engine
        .as_ref()
        .ok_or_else(|| "the analysis has no engine record".to_string())?;
    let settings_json = serde_json::to_string(&analysis.settings).map_err(|e| e.to_string())?;
    let uncertainty_json =
        serde_json::to_string(&analysis.uncertainty).map_err(|e| e.to_string())?;
    let pins_json = serde_json::to_string(engine).map_err(|e| e.to_string())?;
    let repairs_json = serde_json::to_string(&signal.repairs).map_err(|e| e.to_string())?;
    let metadata_json = serde_json::to_string(metadata).map_err(|e| e.to_string())?;
    let time_column_json = serde_json::to_string(&signal.time_column).map_err(|e| e.to_string())?;
    let interval_json =
        serde_json::to_string(&signal.sample_interval_s).map_err(|e| e.to_string())?;
    let start_time_json = serde_json::to_string(&signal.start_time).map_err(|e| e.to_string())?;
    let csv_header_json = serde_json::to_string(&signal.csv_header).map_err(|e| e.to_string())?;
    Ok(format!(
        r##"#!/usr/bin/env python3
"""Standalone replay of one SpecKit analysis.

This file needs no running app. SpecKit computes the plan digest, the
spectrum and both widths. Band edges use asd ± sigma * width.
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

SOURCE_NAME = {source_name}
SOURCE_SHA256 = {source_sha}
CHANNEL = {channel}
UNIT = {unit}
SAMPLE_RATE_HZ = {rate}
N_SAMPLES = {n_samples}
TIME_COLUMN = json.loads({time_column})
SAMPLE_INTERVAL_S = json.loads({interval})
START_TIME = json.loads({start_time})
CSV_HEADER = json.loads({csv_header})
GAIN = {gain}
OFFSET = {offset}
START = {start}
STOP = {stop}
PLAN_DIGEST = {digest}
PNG_SCALE = 4.0
SETTINGS = json.loads({settings})
UNCERTAINTY = json.loads({uncertainty})
PINS = json.loads({pins})
LAYOUT = json.loads({layout})
METADATA = json.loads({metadata})
REPAIRS = json.loads({repairs})
WHEEL_SHA256 = {wheel}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def current_engine(wheel_sha256: str) -> dict:
    import speckit

    status = speckit.numba_status()
    versions = {{
        name: importlib.metadata.version(name)
        for name in ("numpy", "scipy", "speckit")
    }}
    versions["python"] = platform.python_version()
    if status.enabled:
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


def load_samples(payload: bytes):
    try:
        if CSV_HEADER is None:
            values = {loader_name}(payload, CHANNEL)
        else:
            values = {loader_name}(payload, CHANNEL, CSV_HEADER)
    except Exception as error:
        raise SystemExit(str(error)) from error
    array = np.asarray(values, dtype=np.float64)
    if array.ndim != 1:
        raise SystemExit("expected a 1-D float64 record")
    return array


def apply_repairs(samples):
    import numpy as np
    from speckit.dsp import resample_series

    calibrated = np.asarray(samples, dtype=np.float64)
    for repair in REPAIRS:
        if repair.get("kind") != "interpolate_nonfinite":
            raise SystemExit("unsupported repair")
        finite = np.isfinite(calibrated)
        if not finite.any():
            continue
        indices = np.flatnonzero(finite)
        first = int(indices[0])
        last = int(indices[-1])
        interior = ~finite[first + 1 : last]
        if not interior.any():
            continue
        fill = np.flatnonzero(interior) + first + 1
        filled = resample_series(
            indices.astype(np.float64),
            calibrated[finite],
            fill.astype(np.float64),
        )
        calibrated = calibrated.copy()
        calibrated[fill] = filled
    return calibrated


def arrays_from_result(result, uncertainty):
    import numpy as np

    sigma = uncertainty["sigma"]
    names = {{"analytic": "asd_dev", "empirical": "asd_emp_dev"}}
    width = getattr(result, names[uncertainty["kind"]])
    segments = np.asarray(result.K)
    arrays = {{
        "f": result.f,
        "asd": result.asd,
        "asd_dev": result.asd_dev,
        "asd_emp_dev": result.asd_emp_dev,
        "nu": result.nu,
        "K": segments,
        "band_lower": result.asd - sigma * width,
        "band_upper": result.asd + sigma * width,
        "one_average": segments == 1,
    }}
    return {{name: np.array(value, dtype="<f8") for name, value in arrays.items()}}


def figure_metadata(engine: dict) -> list:
    labels = {{
        "numba": "Numba",
        "serial_numba": "Serial Numba",
        "numpy_fallback": "NumPy fallback",
    }}
    rows = []
    seen_reason = False
    for key, value in METADATA:
        if key == "engine_label":
            rows.append([key, labels[engine["backend"]]])
        elif key == "backend":
            rows.append([key, engine["backend"]])
        elif key == "fallback_reason":
            seen_reason = True
            if engine["fallback_reason"]:
                rows.append([key, engine["fallback_reason"]])
        elif key in engine["versions"]:
            rows.append([key, engine["versions"][key]])
        else:
            rows.append([key, value])
    if engine["fallback_reason"] and not seen_reason:
        rows.insert(2, ["fallback_reason", engine["fallback_reason"]])
    for key in ("python", "numpy", "scipy", "speckit", "numba"):
        if key in engine["versions"] and not any(row[0] == key for row in rows):
            rows.append([key, engine["versions"][key]])
    return rows


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "data",
        nargs="?",
        default=None,
        help="original data file; default is next to this script",
    )
    parser.add_argument("--out-dir", default=".")
    parser.add_argument("--wheel", default=None)
    args = parser.parse_args(argv)
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.stderr.reconfigure(errors="backslashreplace")
    script_dir = Path(__file__).resolve().parent
    data_path = Path(args.data) if args.data else script_dir / SOURCE_NAME
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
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
    calibrated = GAIN * samples + OFFSET
    repaired = apply_repairs(calibrated)
    selected = repaired[START:STOP]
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
    arrays = arrays_from_result(result, UNCERTAINTY)
    import numpy as np

    np.savez(out_dir / "arrays.npz", **arrays)
    try:
        import speckit_host
    except ImportError:
        print("no figure was written: speckit_host is missing")
        return 1
    layout_json = json.dumps(LAYOUT)
    array_bytes = {{name: value.tobytes() for name, value in arrays.items()}}
    metadata = [tuple(row) for row in figure_metadata(engine)]
    (out_dir / "figure.png").write_bytes(
        speckit_host.render(layout_json, array_bytes, metadata, "png", PNG_SCALE)
    )
    (out_dir / "figure.svg").write_bytes(
        speckit_host.render(layout_json, array_bytes, metadata, "svg", PNG_SCALE)
    )
    (out_dir / "figure.pdf").write_bytes(
        speckit_host.render(layout_json, array_bytes, metadata, "pdf", PNG_SCALE)
    )
    print(
        f"wrote arrays in {{UNIT}}; backend {{engine['backend']}}; "
        f"sample rate {{SAMPLE_RATE_HZ}} Hz"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
"##,
        loader_imports = loader_imports,
        source_name = python_repr(&source.original_name),
        source_sha = python_repr(&source.sha256),
        channel = python_opt_repr(signal.channel.as_deref()),
        unit = python_repr(&signal.unit),
        rate = python_f64(signal.sample_rate_hz),
        n_samples = signal.n_samples,
        time_column = python_repr(&time_column_json),
        interval = python_repr(&interval_json),
        start_time = python_repr(&start_time_json),
        csv_header = python_repr(&csv_header_json),
        gain = python_f64(signal.gain),
        offset = python_f64(signal.offset),
        start = selection.start,
        stop = selection.stop,
        digest = python_repr(digest),
        settings = python_repr(&settings_json),
        uncertainty = python_repr(&uncertainty_json),
        pins = python_repr(&pins_json),
        layout = python_repr(layout_json),
        metadata = python_repr(&metadata_json),
        repairs = python_repr(&repairs_json),
        wheel = python_repr(&engine.speckit_wheel_sha256),
        loader_source = loader_source,
        loader_name = loader_name,
    ))
}

fn loader_for(format: SourceFormat) -> Result<(String, String, &'static str), String> {
    let (imports, names, loader_name): (&str, &[&str], &'static str) = match format {
        SourceFormat::Npy => (
            "import io\n\nimport numpy as np",
            &["_column", "load_npy"],
            "load_npy",
        ),
        SourceFormat::Npz => (
            "import io\n\nimport numpy as np",
            &["_npz_key", "_column", "load_npz"],
            "load_npz",
        ),
        SourceFormat::Csv => (
            "import csv\nimport io\n\nimport numpy as np",
            &["_is_number", "_table", "load_csv"],
            "load_csv",
        ),
        SourceFormat::Tsv => (
            "import csv\nimport io\n\nimport numpy as np",
            &["_is_number", "_table", "load_tsv"],
            "load_tsv",
        ),
        SourceFormat::Wav => (
            "import numpy as np",
            &["_wav_chunks", "_wav_frames", "load_wav"],
            "load_wav",
        ),
        SourceFormat::Hdf5 => return Err("HDF5 is out of scope".into()),
    };
    let source = extract_loader_source(PRODUCT_LOADERS, names)?;
    Ok((imports.to_string(), source, loader_name))
}

fn extract_loader_source(module: &str, names: &[&str]) -> Result<String, String> {
    let mut pieces = Vec::new();
    pieces.push(extract_top_level(module, "class", "LoadError")?);
    for name in names {
        pieces.push(extract_top_level(module, "def", name)?);
    }
    Ok(pieces.join("\n\n"))
}

fn extract_top_level(module: &str, kind: &str, name: &str) -> Result<String, String> {
    let header = format!("{kind} {name}");
    let lines: Vec<&str> = module.lines().collect();
    let start = lines.iter().position(|line| {
        line.starts_with(&header)
            && line[header.len()..]
                .chars()
                .next()
                .is_none_or(|ch| ch == '(' || ch == ':' || ch.is_whitespace())
    });
    let Some(start) = start else {
        return Err(format!(
            "python/speckit_loaders.py has no top-level {kind} {name}"
        ));
    };
    let mut end = lines.len();
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        if line.starts_with("def ") || line.starts_with("class ") {
            end = index;
            break;
        }
    }
    let mut block = lines[start..end].join("\n");
    while block.ends_with('\n') {
        block.pop();
    }
    Ok(block)
}

/// Quote `text` as a Python 3 string literal.
pub fn python_repr(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn python_opt_repr(text: Option<&str>) -> String {
    match text {
        Some(value) => python_repr(value),
        None => "None".into(),
    }
}

fn python_f64(value: f64) -> String {
    if value.is_finite() {
        format!("{value:?}")
    } else {
        "float('nan')".into()
    }
}

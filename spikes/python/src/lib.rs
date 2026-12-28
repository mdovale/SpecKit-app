//! Thin Python binding for the prototype host and renderer.
//!
//! Manifests and layouts travel as JSON in the crate types' serde form.
//! Arrays travel as little-endian float64 bytes. This crate stores and draws
//! values. SpecKit estimates every spectrum, width, band edge and digest.

use std::collections::BTreeMap;

use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};
use spike_format::Arrays;
use spike_format::layout::FigureLayout;
use spike_format::session::{Engine, Manifest, Source, SourceFormat};
use spike_host::import::{
    CsvHeader, DecodeOptions, Finding, Inspection, Limits, decode_channel as host_decode,
    inspect as host_inspect,
};
use spike_host::session::{
    LinkedStatus, PinComparison, Session, SessionLimits, compare_pins as host_compare_pins,
    read_session as host_read, verify_linked as host_verify, write_session as host_write,
};
use spike_render::{FontBytes, render, to_pdf, to_png, to_svg};

pyo3::create_exception!(spike_python, SpikeError, PyException);

fn spike_err(message: impl ToString) -> PyErr {
    SpikeError::new_err(message.to_string())
}

fn parse_format(name: &str) -> PyResult<SourceFormat> {
    match name {
        "npy" => Ok(SourceFormat::Npy),
        "npz" => Ok(SourceFormat::Npz),
        "csv" => Ok(SourceFormat::Csv),
        "tsv" => Ok(SourceFormat::Tsv),
        "wav" => Ok(SourceFormat::Wav),
        "hdf5" => Ok(SourceFormat::Hdf5),
        other => Err(spike_err(format!("unknown source format '{other}'"))),
    }
}

fn parse_csv_header(name: Option<&str>) -> PyResult<CsvHeader> {
    match name.unwrap_or("detect") {
        "detect" => Ok(CsvHeader::Detect),
        "present" => Ok(CsvHeader::Present),
        "absent" => Ok(CsvHeader::Absent),
        other => Err(spike_err(format!("unknown csv_header '{other}'"))),
    }
}

fn decode_options(
    sample_rate_hz: Option<f64>,
    time_column: Option<String>,
    csv_header: Option<&str>,
    sample_interval_s: Option<f64>,
) -> PyResult<DecodeOptions> {
    Ok(DecodeOptions {
        sample_rate_hz,
        sample_interval_s,
        time_column,
        csv_header: parse_csv_header(csv_header)?,
    })
}

fn f64_from_le(bytes: &[u8]) -> PyResult<Vec<f64>> {
    if !bytes.len().is_multiple_of(8) {
        return Err(spike_err("float64 byte length must be a multiple of 8"));
    }
    let mut values = Vec::with_capacity(bytes.len() / 8);
    for chunk in bytes.as_chunks::<8>().0 {
        values.push(f64::from_le_bytes(*chunk));
    }
    Ok(values)
}

fn f64_to_le(values: &[f64]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 8);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn format_name(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Npy => "npy",
        SourceFormat::Npz => "npz",
        SourceFormat::Csv => "csv",
        SourceFormat::Tsv => "tsv",
        SourceFormat::Wav => "wav",
        SourceFormat::Hdf5 => "hdf5",
    }
}

fn rate_origin_name(origin: spike_format::session::RateOrigin) -> &'static str {
    match origin {
        spike_format::session::RateOrigin::User => "user",
        spike_format::session::RateOrigin::File => "file",
        spike_format::session::RateOrigin::Timestamps => "timestamps",
        spike_format::session::RateOrigin::Interval => "interval",
    }
}

fn finding_json(finding: &Finding) -> serde_json::Value {
    match finding {
        Finding::NaN {
            channel,
            count,
            first_index,
        } => serde_json::json!({
            "kind": "nan",
            "channel": channel,
            "count": count,
            "first_index": first_index,
        }),
        Finding::Infinity {
            channel,
            count,
            first_index,
        } => serde_json::json!({
            "kind": "infinity",
            "channel": channel,
            "count": count,
            "first_index": first_index,
        }),
        Finding::Gaps {
            channel,
            count,
            first_index,
        } => serde_json::json!({
            "kind": "gaps",
            "channel": channel,
            "count": count,
            "first_index": first_index,
        }),
        Finding::NonUniformTimestamps {
            channel,
            count,
            first_index,
            abs_tolerance,
            rel_tolerance,
        } => serde_json::json!({
            "kind": "non_uniform_timestamps",
            "channel": channel,
            "count": count,
            "first_index": first_index,
            "abs_tolerance": abs_tolerance,
            "rel_tolerance": rel_tolerance,
        }),
        Finding::Clipping {
            channel,
            extreme,
            first_index,
            run_count,
            longest_run,
        } => serde_json::json!({
            "kind": "clipping",
            "channel": channel,
            "extreme": extreme,
            "first_index": first_index,
            "run_count": run_count,
            "longest_run": longest_run,
        }),
    }
}

fn inspection_json(inspection: &Inspection) -> serde_json::Value {
    let channels: Vec<serde_json::Value> = inspection
        .channels
        .iter()
        .map(|channel| {
            serde_json::json!({
                "name": channel.name,
                "dtype": channel.dtype,
                "len": channel.len,
            })
        })
        .collect();
    let findings: Vec<serde_json::Value> = inspection.findings.iter().map(finding_json).collect();
    serde_json::json!({
        "format": format_name(inspection.format),
        "sha256": inspection.sha256,
        "channels": channels,
        "decoded_value_count": inspection.decoded_value_count,
        "sample_rate_hz": inspection.sample_rate_hz,
        "rate_origin": rate_origin_name(inspection.rate_origin),
        "findings": findings,
    })
}

fn linked_json(status: &LinkedStatus) -> serde_json::Value {
    match status {
        LinkedStatus::Match => serde_json::json!({"status": "match"}),
        LinkedStatus::Missing => serde_json::json!({"status": "missing"}),
        LinkedStatus::WrongLength { expected, actual } => serde_json::json!({
            "status": "wrong_length",
            "expected": expected,
            "actual": actual,
        }),
        LinkedStatus::WrongChecksum { expected, actual } => serde_json::json!({
            "status": "wrong_checksum",
            "expected": expected,
            "actual": actual,
        }),
    }
}

fn backend_name(backend: spike_format::session::Backend) -> &'static str {
    match backend {
        spike_format::session::Backend::Numba => "numba",
        spike_format::session::Backend::SerialNumba => "serial_numba",
        spike_format::session::Backend::NumpyFallback => "numpy_fallback",
    }
}

fn pin_json(comparison: &PinComparison) -> serde_json::Value {
    let mismatches: Vec<serde_json::Value> = comparison
        .mismatches
        .iter()
        .map(|item| {
            serde_json::json!({
                "field": item.field,
                "saved": item.saved,
                "current": item.current,
            })
        })
        .collect();
    let backend_change = comparison.backend_change.map(|(saved, current)| {
        serde_json::json!({
            "saved": backend_name(saved),
            "current": backend_name(current),
        })
    });
    serde_json::json!({
        "mismatches": mismatches,
        "backend_change": backend_change,
    })
}

fn bytes_map_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    for (key, value) in dict.iter() {
        let name: String = key.extract()?;
        let bytes: Vec<u8> = value.extract()?;
        out.insert(name, bytes);
    }
    Ok(out)
}

fn arrays_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<Arrays> {
    let mut arrays = Arrays::new();
    for (key, value) in dict.iter() {
        let name: String = key.extract()?;
        let bytes: Vec<u8> = value.extract()?;
        arrays.insert(name, f64_from_le(&bytes)?);
    }
    Ok(arrays)
}

fn fonts_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<FontBytes> {
    let mut fonts = FontBytes::new();
    for (key, value) in dict.iter() {
        let name: String = key.extract()?;
        let bytes: Vec<u8> = value.extract()?;
        fonts.insert(name, bytes);
    }
    Ok(fonts)
}

fn metadata_from_list(list: &Bound<'_, PyList>) -> PyResult<Vec<(String, String)>> {
    let mut metadata = Vec::with_capacity(list.len());
    for item in list.iter() {
        let pair: (String, String) = item.extract()?;
        metadata.push(pair);
    }
    Ok(metadata)
}

fn session_from_parts(
    manifest_json: &str,
    embedded: &Bound<'_, PyDict>,
    arrays: &Bound<'_, PyDict>,
) -> PyResult<Session> {
    let manifest: Manifest = serde_json::from_str(manifest_json).map_err(spike_err)?;
    let embedded_bytes = bytes_map_from_dict(embedded)?;
    let mut array_map = BTreeMap::new();
    for (analysis_id, named) in arrays.iter() {
        let id: String = analysis_id.extract()?;
        let named_dict = named.cast::<PyDict>()?;
        let mut values = BTreeMap::new();
        for (name, payload) in named_dict.iter() {
            let array_name: String = name.extract()?;
            let bytes: Vec<u8> = payload.extract()?;
            values.insert(array_name, f64_from_le(&bytes)?);
        }
        array_map.insert(id, values);
    }
    Ok(Session {
        manifest,
        embedded_sources: embedded_bytes,
        arrays: array_map,
    })
}

fn session_to_python(
    py: Python<'_>,
    session: Session,
) -> PyResult<(String, Py<PyDict>, Py<PyDict>)> {
    let manifest_json = serde_json::to_string(&session.manifest).map_err(spike_err)?;
    let embedded = PyDict::new(py);
    for (id, bytes) in session.embedded_sources {
        embedded.set_item(id, PyBytes::new(py, &bytes))?;
    }
    let arrays = PyDict::new(py);
    for (analysis_id, named) in session.arrays {
        let inner = PyDict::new(py);
        for (name, values) in named {
            inner.set_item(name, PyBytes::new(py, &f64_to_le(&values)))?;
        }
        arrays.set_item(analysis_id, inner)?;
    }
    Ok((manifest_json, embedded.unbind(), arrays.unbind()))
}

fn parse_layout(layout_json: &str) -> PyResult<FigureLayout> {
    serde_json::from_str(layout_json).map_err(spike_err)
}

fn build_page(
    layout_json: &str,
    arrays: &Bound<'_, PyDict>,
    fonts: &Bound<'_, PyDict>,
    metadata: &Bound<'_, PyList>,
) -> PyResult<spike_render::Page> {
    let layout = parse_layout(layout_json)?;
    let arrays = arrays_from_dict(arrays)?;
    let fonts = fonts_from_dict(fonts)?;
    let metadata = metadata_from_list(metadata)?;
    render(&layout, &arrays, &fonts, &metadata).map_err(spike_err)
}

/// Inspect source bytes. Returns JSON with format, checksum, channels and findings.
#[pyfunction]
#[pyo3(signature = (bytes, format, max_decoded_values, sample_rate_hz=None, time_column=None, csv_header=None, sample_interval_s=None))]
fn inspect(
    bytes: &[u8],
    format: &str,
    max_decoded_values: u64,
    sample_rate_hz: Option<f64>,
    time_column: Option<String>,
    csv_header: Option<&str>,
    sample_interval_s: Option<f64>,
) -> PyResult<String> {
    let inspection = host_inspect(
        bytes,
        parse_format(format)?,
        &Limits::new(max_decoded_values),
        &decode_options(sample_rate_hz, time_column, csv_header, sample_interval_s)?,
    )
    .map_err(spike_err)?;
    serde_json::to_string(&inspection_json(&inspection)).map_err(spike_err)
}

/// Decode one channel as little-endian float64 bytes.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (bytes, format, max_decoded_values, channel=None, sample_rate_hz=None, time_column=None, csv_header=None, sample_interval_s=None))]
fn decode_channel<'py>(
    py: Python<'py>,
    bytes: &[u8],
    format: &str,
    max_decoded_values: u64,
    channel: Option<&str>,
    sample_rate_hz: Option<f64>,
    time_column: Option<String>,
    csv_header: Option<&str>,
    sample_interval_s: Option<f64>,
) -> PyResult<Bound<'py, PyBytes>> {
    let values = host_decode(
        bytes,
        parse_format(format)?,
        channel,
        &Limits::new(max_decoded_values),
        &decode_options(sample_rate_hz, time_column, csv_header, sample_interval_s)?,
    )
    .map_err(spike_err)?;
    Ok(PyBytes::new(py, &f64_to_le(&values)))
}

/// Write a `.speckitsession` archive. Returns the archive bytes.
#[pyfunction]
#[pyo3(signature = (manifest_json, embedded_sources, arrays))]
fn write_session<'py>(
    py: Python<'py>,
    manifest_json: &str,
    embedded_sources: &Bound<'_, PyDict>,
    arrays: &Bound<'_, PyDict>,
) -> PyResult<Bound<'py, PyBytes>> {
    let session = session_from_parts(manifest_json, embedded_sources, arrays)?;
    let bytes = host_write(&session).map_err(spike_err)?;
    Ok(PyBytes::new(py, &bytes))
}

/// Read a `.speckitsession` archive.
///
/// Returns `(manifest_json, embedded_sources, arrays)`. Array values are
/// little-endian float64 bytes.
#[pyfunction]
#[pyo3(signature = (bytes, max_member_bytes, max_total_inflated_bytes))]
fn read_session(
    py: Python<'_>,
    bytes: &[u8],
    max_member_bytes: u64,
    max_total_inflated_bytes: u64,
) -> PyResult<(String, Py<PyDict>, Py<PyDict>)> {
    let session = host_read(
        bytes,
        &SessionLimits::new(max_member_bytes, max_total_inflated_bytes),
    )
    .map_err(spike_err)?;
    session_to_python(py, session)
}

/// Compare a linked source with caller-supplied bytes. `None` means missing.
#[pyfunction]
#[pyo3(signature = (source_json, bytes=None))]
fn verify_linked(source_json: &str, bytes: Option<&[u8]>) -> PyResult<String> {
    let source: Source = serde_json::from_str(source_json).map_err(spike_err)?;
    let status = host_verify(&source, bytes);
    serde_json::to_string(&linked_json(&status)).map_err(spike_err)
}

/// Compare saved and current engine pins. A backend change is not a mismatch.
#[pyfunction]
fn compare_pins(saved_json: &str, current_json: &str) -> PyResult<String> {
    let saved: Engine = serde_json::from_str(saved_json).map_err(spike_err)?;
    let current: Engine = serde_json::from_str(current_json).map_err(spike_err)?;
    let comparison = host_compare_pins(&saved, &current);
    serde_json::to_string(&pin_json(&comparison)).map_err(spike_err)
}

/// Render a PNG of `layout_json` from the supplied arrays and fonts.
#[pyfunction]
#[pyo3(signature = (layout_json, arrays, fonts, metadata, scale))]
fn render_png<'py>(
    py: Python<'py>,
    layout_json: &str,
    arrays: &Bound<'_, PyDict>,
    fonts: &Bound<'_, PyDict>,
    metadata: &Bound<'_, PyList>,
    scale: f64,
) -> PyResult<Bound<'py, PyBytes>> {
    let page = build_page(layout_json, arrays, fonts, metadata)?;
    let bytes = to_png(&page, scale).map_err(spike_err)?;
    Ok(PyBytes::new(py, &bytes))
}

/// Render an SVG of `layout_json` from the supplied arrays and fonts.
#[pyfunction]
fn render_svg(
    layout_json: &str,
    arrays: &Bound<'_, PyDict>,
    fonts: &Bound<'_, PyDict>,
    metadata: &Bound<'_, PyList>,
) -> PyResult<String> {
    let page = build_page(layout_json, arrays, fonts, metadata)?;
    to_svg(&page).map_err(spike_err)
}

/// Render a PDF of `layout_json` from the supplied arrays and fonts.
#[pyfunction]
fn render_pdf<'py>(
    py: Python<'py>,
    layout_json: &str,
    arrays: &Bound<'_, PyDict>,
    fonts: &Bound<'_, PyDict>,
    metadata: &Bound<'_, PyList>,
) -> PyResult<Bound<'py, PyBytes>> {
    let page = build_page(layout_json, arrays, fonts, metadata)?;
    let bytes = to_pdf(&page).map_err(spike_err)?;
    Ok(PyBytes::new(py, &bytes))
}

#[pymodule]
fn spike_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("SpikeError", m.py().get_type::<SpikeError>())?;
    m.add_function(wrap_pyfunction!(inspect, m)?)?;
    m.add_function(wrap_pyfunction!(decode_channel, m)?)?;
    m.add_function(wrap_pyfunction!(write_session, m)?)?;
    m.add_function(wrap_pyfunction!(read_session, m)?)?;
    m.add_function(wrap_pyfunction!(verify_linked, m)?)?;
    m.add_function(wrap_pyfunction!(compare_pins, m)?)?;
    m.add_function(wrap_pyfunction!(render_png, m)?)?;
    m.add_function(wrap_pyfunction!(render_svg, m)?)?;
    m.add_function(wrap_pyfunction!(render_pdf, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{f64_from_le, f64_to_le};

    #[test]
    fn float64_bytes_keep_signed_zero_and_nan_bits() {
        let values = [
            1.0,
            -0.0,
            f64::from_bits(0x3ff0_0000_0000_0001),
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_0001),
        ];
        let bytes = f64_to_le(&values);
        let back = f64_from_le(&bytes).expect("length is a multiple of 8");
        for (left, right) in values.iter().zip(back.iter()) {
            assert_eq!(left.to_bits(), right.to_bits());
        }
    }
}

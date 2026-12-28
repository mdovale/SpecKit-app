//! Thin WebAssembly binding for the prototype host and renderer.
//!
//! Manifests and layouts cross as JSON text. Sample and result arrays cross
//! as `Float64Array` values. SpecKit still computes every spectrum, the
//! uncertainty and the plan digest.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use js_sys::{Array, Float64Array};
use serde::Deserialize;
use serde_json::{Value, json};
use spike_format::layout::FigureLayout;
use spike_format::session::{Backend, Engine, Manifest, Source, SourceFormat};
use spike_host::import::{
    ChannelInfo, CsvHeader, DecodeOptions, Finding, Inspection, Limits, decode_channel, inspect,
};
use spike_host::request::{Ledger, Reply, RequestKind};
use spike_host::session::{
    LinkedStatus, PinComparison, Session, SessionLimits, compare_pins, read_session, save_result,
    verify_linked, write_session,
};
use spike_render::{FontBytes, render, to_pdf, to_png, to_svg};
use wasm_bindgen::prelude::*;

fn js_err(message: impl ToString) -> JsError {
    JsError::new(&message.to_string())
}

fn parse_format(name: &str) -> Result<SourceFormat, JsError> {
    match name {
        "npy" => Ok(SourceFormat::Npy),
        "npz" => Ok(SourceFormat::Npz),
        "csv" => Ok(SourceFormat::Csv),
        "tsv" => Ok(SourceFormat::Tsv),
        "wav" => Ok(SourceFormat::Wav),
        "hdf5" => Ok(SourceFormat::Hdf5),
        other => Err(js_err(format!("unknown source format '{other}'"))),
    }
}

fn parse_csv_header(name: &str) -> Result<CsvHeader, JsError> {
    match name {
        "detect" | "" => Ok(CsvHeader::Detect),
        "present" => Ok(CsvHeader::Present),
        "absent" => Ok(CsvHeader::Absent),
        other => Err(js_err(format!("unknown CSV header mode '{other}'"))),
    }
}

#[derive(Deserialize)]
struct DecodeOptionsJson {
    sample_rate_hz: Option<f64>,
    sample_interval_s: Option<f64>,
    time_column: Option<String>,
    #[serde(default)]
    csv_header: String,
}

fn parse_options(text: &str) -> Result<DecodeOptions, JsError> {
    if text.is_empty() {
        return Ok(DecodeOptions::default());
    }
    let parsed: DecodeOptionsJson = serde_json::from_str(text).map_err(js_err)?;
    Ok(DecodeOptions {
        sample_rate_hz: parsed.sample_rate_hz,
        sample_interval_s: parsed.sample_interval_s,
        time_column: parsed.time_column,
        csv_header: parse_csv_header(&parsed.csv_header)?,
    })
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

fn channel_json(channel: &ChannelInfo) -> Value {
    json!({
        "name": channel.name,
        "dtype": channel.dtype,
        "len": channel.len,
    })
}

fn finding_json(finding: &Finding) -> Value {
    match finding {
        Finding::NaN {
            channel,
            count,
            first_index,
        } => json!({
            "kind": "nan",
            "channel": channel,
            "count": count,
            "first_index": first_index,
        }),
        Finding::Infinity {
            channel,
            count,
            first_index,
        } => json!({
            "kind": "infinity",
            "channel": channel,
            "count": count,
            "first_index": first_index,
        }),
        Finding::Gaps {
            channel,
            count,
            first_index,
        } => json!({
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
        } => json!({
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
        } => json!({
            "kind": "clipping",
            "channel": channel,
            "extreme": extreme,
            "first_index": first_index,
            "run_count": run_count,
            "longest_run": longest_run,
        }),
    }
}

fn inspection_json(inspection: &Inspection) -> Value {
    json!({
        "format": format_name(inspection.format),
        "sha256": inspection.sha256,
        "channels": inspection.channels.iter().map(channel_json).collect::<Vec<_>>(),
        "decoded_value_count": inspection.decoded_value_count,
        "sample_rate_hz": inspection.sample_rate_hz,
        "rate_origin": match inspection.rate_origin {
            spike_format::session::RateOrigin::User => "user",
            spike_format::session::RateOrigin::File => "file",
            spike_format::session::RateOrigin::Timestamps => "timestamps",
            spike_format::session::RateOrigin::Interval => "interval",
        },
        "findings": inspection.findings.iter().map(finding_json).collect::<Vec<_>>(),
    })
}

fn parse_backend(name: &str) -> Result<Backend, JsError> {
    match name {
        "numba" => Ok(Backend::Numba),
        "serial_numba" => Ok(Backend::SerialNumba),
        "numpy_fallback" => Ok(Backend::NumpyFallback),
        other => Err(js_err(format!("unknown backend '{other}'"))),
    }
}

fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Numba => "numba",
        Backend::SerialNumba => "serial_numba",
        Backend::NumpyFallback => "numpy_fallback",
    }
}

fn parse_kind(name: &str) -> Result<RequestKind, JsError> {
    match name {
        "preview" => Ok(RequestKind::Preview),
        "full" => Ok(RequestKind::Full),
        other => Err(js_err(format!("unknown request kind '{other}'"))),
    }
}

fn kind_name(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Preview => "preview",
        RequestKind::Full => "full",
    }
}

fn rejection_name(reason: spike_host::request::Rejection) -> &'static str {
    match reason {
        spike_host::request::Rejection::Unknown => "unknown",
        spike_host::request::Rejection::StaleRevision => "stale_revision",
        spike_host::request::Rejection::Superseded => "superseded",
        spike_host::request::Rejection::Cancelled => "cancelled",
        spike_host::request::Rejection::WrongDestination => "wrong_destination",
        spike_host::request::Rejection::SchemaVersionMismatch => "schema_version_mismatch",
        spike_host::request::Rejection::EngineRestarted => "engine_restarted",
        spike_host::request::Rejection::RevisionNotIncreased => "revision_not_increased",
    }
}

fn linked_json(status: &LinkedStatus) -> Value {
    match status {
        LinkedStatus::Match => json!({"status": "match"}),
        LinkedStatus::Missing => json!({"status": "missing"}),
        LinkedStatus::WrongLength { expected, actual } => json!({
            "status": "wrong_length",
            "expected": expected,
            "actual": actual,
        }),
        LinkedStatus::WrongChecksum { expected, actual } => json!({
            "status": "wrong_checksum",
            "expected": expected,
            "actual": actual,
        }),
    }
}

fn pins_json(comparison: &PinComparison) -> Value {
    json!({
        "mismatches": comparison.mismatches.iter().map(|item| json!({
            "field": item.field,
            "saved": item.saved,
            "current": item.current,
        })).collect::<Vec<_>>(),
        "backend_change": comparison.backend_change.map(|(saved, current)| json!({
            "saved": backend_name(saved),
            "current": backend_name(current),
        })),
    })
}

fn float64_from_js(value: &JsValue) -> Result<Vec<f64>, JsError> {
    let array = Float64Array::new(value);
    let mut values = vec![0.0; array.length() as usize];
    array.copy_to(&mut values);
    Ok(values)
}

fn arrays_from_js(
    names: Vec<String>,
    arrays: &Array,
) -> Result<BTreeMap<String, Vec<f64>>, JsError> {
    if names.len() != arrays.length() as usize {
        return Err(js_err("array name count does not match the array list"));
    }
    let mut map = BTreeMap::new();
    for (index, name) in names.into_iter().enumerate() {
        map.insert(name, float64_from_js(&arrays.get(index as u32))?);
    }
    Ok(map)
}

fn session_limits(max_member_bytes: u64, max_total_inflated_bytes: u64) -> SessionLimits {
    SessionLimits::new(max_member_bytes, max_total_inflated_bytes)
}

/// Inspect `bytes` declared as `format`. Dimensions are checked first.
#[wasm_bindgen]
pub fn inspect_bytes(
    bytes: &[u8],
    format: &str,
    max_decoded_values: u64,
    options_json: &str,
) -> Result<String, JsError> {
    let inspection = inspect(
        bytes,
        parse_format(format)?,
        &Limits::new(max_decoded_values),
        &parse_options(options_json)?,
    )
    .map_err(js_err)?;
    serde_json::to_string(&inspection_json(&inspection)).map_err(js_err)
}

/// Decode one channel as float64. `channel` is empty for a 1-D file.
#[wasm_bindgen]
pub fn decode_channel_values(
    bytes: &[u8],
    format: &str,
    channel: &str,
    max_decoded_values: u64,
    options_json: &str,
) -> Result<Float64Array, JsError> {
    let channel = if channel.is_empty() {
        None
    } else {
        Some(channel)
    };
    let values = decode_channel(
        bytes,
        parse_format(format)?,
        channel,
        &Limits::new(max_decoded_values),
        &parse_options(options_json)?,
    )
    .map_err(js_err)?;
    Ok(Float64Array::from(values.as_slice()))
}

/// Write a deterministic `.speckitsession` archive from JSON and arrays.
#[wasm_bindgen]
pub fn write_session_bytes(
    manifest_json: &str,
    source_id: &str,
    source_bytes: &[u8],
    analysis_id: &str,
    array_names: Vec<String>,
    arrays: Array,
) -> Result<Vec<u8>, JsError> {
    let mut manifest: Manifest = serde_json::from_str(manifest_json).map_err(js_err)?;
    let mut embedded_sources = BTreeMap::new();
    if !source_id.is_empty() {
        embedded_sources.insert(source_id.to_string(), source_bytes.to_vec());
    }
    let mut session = Session {
        manifest: manifest.clone(),
        embedded_sources,
        arrays: BTreeMap::new(),
    };
    if !array_names.is_empty() {
        if let Some(analysis) = manifest
            .analyses
            .iter_mut()
            .find(|item| item.id == analysis_id)
        {
            analysis.arrays.clear();
        }
        session.manifest = manifest;
        save_result(
            &mut session,
            analysis_id,
            arrays_from_js(array_names, &arrays)?,
        )
        .map_err(js_err)?;
    }
    write_session(&session).map_err(js_err)
}

/// An opened session archive. Arrays stay in float64.
#[wasm_bindgen]
pub struct OpenedSession {
    inner: Session,
}

#[wasm_bindgen]
impl OpenedSession {
    /// Read and check a `.speckitsession` archive.
    pub fn open(
        bytes: &[u8],
        max_member_bytes: u64,
        max_total_inflated_bytes: u64,
    ) -> Result<OpenedSession, JsError> {
        let inner = read_session(
            bytes,
            &session_limits(max_member_bytes, max_total_inflated_bytes),
        )
        .map_err(js_err)?;
        Ok(OpenedSession { inner })
    }

    /// Manifest as JSON text.
    pub fn manifest_json(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.inner.manifest).map_err(js_err)
    }

    /// Embedded source bytes, or an empty array when the source is linked.
    pub fn source_bytes(&self, source_id: &str) -> Result<Vec<u8>, JsError> {
        Ok(self
            .inner
            .embedded_sources
            .get(source_id)
            .cloned()
            .unwrap_or_default())
    }

    /// Cached array names for one analysis.
    pub fn array_names(&self, analysis_id: &str) -> Vec<String> {
        self.inner
            .arrays
            .get(analysis_id)
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// One cached float64 array.
    pub fn array_values(&self, analysis_id: &str, name: &str) -> Result<Float64Array, JsError> {
        let values = self
            .inner
            .arrays
            .get(analysis_id)
            .and_then(|map| map.get(name))
            .ok_or_else(|| {
                js_err(format!(
                    "missing array '{name}' for analysis '{analysis_id}'"
                ))
            })?;
        Ok(Float64Array::from(values.as_slice()))
    }
}

/// Compare a linked source with caller-supplied bytes. Empty `bytes` means missing
/// only when `present` is false.
#[wasm_bindgen]
pub fn verify_linked_source(
    source_json: &str,
    bytes: &[u8],
    present: bool,
) -> Result<String, JsError> {
    let source: Source = serde_json::from_str(source_json).map_err(js_err)?;
    let status = verify_linked(&source, if present { Some(bytes) } else { None });
    serde_json::to_string(&linked_json(&status)).map_err(js_err)
}

/// Compare saved engine pins with the engine that is running now.
#[wasm_bindgen]
pub fn compare_engine_pins(saved_json: &str, current_json: &str) -> Result<String, JsError> {
    let saved: Engine = serde_json::from_str(saved_json).map_err(js_err)?;
    let current: Engine = serde_json::from_str(current_json).map_err(js_err)?;
    serde_json::to_string(&pins_json(&compare_pins(&saved, &current))).map_err(js_err)
}

/// Request identifiers bound to a session revision and a destination view.
#[wasm_bindgen]
pub struct RequestLedger {
    inner: Ledger,
}

#[wasm_bindgen]
impl RequestLedger {
    #[wasm_bindgen(constructor)]
    pub fn new(revision: u64) -> RequestLedger {
        RequestLedger {
            inner: Ledger::new(revision),
        }
    }

    pub fn revision(&self) -> u64 {
        self.inner.revision()
    }

    pub fn live_id_count(&self) -> usize {
        self.inner.live_id_count()
    }

    /// Bind a new id to the current revision, destination view and kind.
    pub fn issue(&mut self, destination: &str, kind: &str) -> Result<u64, JsError> {
        Ok(self.inner.issue(destination, parse_kind(kind)?).0)
    }

    /// An edit raises the revision and invalidates every live id.
    pub fn edit(&mut self, new_revision: u64) -> Result<(), JsError> {
        self.inner
            .edit(new_revision)
            .map_err(|reason| js_err(rejection_name(reason)))
    }

    /// Cancel invalidates every live id. Stored full results stay visible.
    pub fn cancel(&mut self) {
        self.inner.cancel();
    }

    /// Restarting the engine voids every live id. Stored results keep their backend.
    pub fn restart_engine(&mut self) {
        self.inner.restart_engine();
    }

    /// Accept or reject a reply. The returned JSON names the outcome.
    pub fn accept(&mut self, reply_json: &str) -> Result<String, JsError> {
        let value: Value = serde_json::from_str(reply_json).map_err(js_err)?;
        let reply = Reply {
            id: value
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| js_err("reply id is missing"))?,
            schema: value
                .get("schema")
                .and_then(Value::as_str)
                .ok_or_else(|| js_err("reply schema is missing"))?
                .to_string(),
            revision: value
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| js_err("reply revision is missing"))?,
            destination: value
                .get("destination")
                .and_then(Value::as_str)
                .ok_or_else(|| js_err("reply destination is missing"))?
                .to_string(),
            kind: parse_kind(
                value
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| js_err("reply kind is missing"))?,
            )?,
            backend: parse_backend(
                value
                    .get("backend")
                    .and_then(Value::as_str)
                    .ok_or_else(|| js_err("reply backend is missing"))?,
            )?,
        };
        match self.inner.accept(&reply) {
            Ok(ok) => serde_json::to_string(&json!({
                "accepted": true,
                "id": ok.id.0,
                "kind": kind_name(ok.kind),
                "destination": ok.destination,
            }))
            .map_err(js_err),
            Err(reason) => serde_json::to_string(&json!({
                "accepted": false,
                "reason": rejection_name(reason),
            }))
            .map_err(js_err),
        }
    }

    pub fn can_export(&self, destination: &str) -> bool {
        self.inner.can_export(destination)
    }

    /// Stored full result for `destination`, or JSON `null`.
    pub fn stored_full_json(&self, destination: &str) -> Result<String, JsError> {
        match self.inner.stored_full(destination) {
            Some(stored) => serde_json::to_string(&json!({
                "revision": stored.revision,
                "backend": backend_name(stored.backend),
                "request_id": stored.request_id,
            }))
            .map_err(js_err),
            None => Ok("null".into()),
        }
    }
}

type RenderInputs = (FigureLayout, BTreeMap<String, Vec<f64>>, FontBytes);

fn load_layout_arrays_fonts(
    layout_json: &str,
    array_names: Vec<String>,
    arrays: &Array,
    font_id: &str,
    font_bytes: &[u8],
) -> Result<RenderInputs, JsError> {
    let layout: FigureLayout = serde_json::from_str(layout_json).map_err(js_err)?;
    let arrays = arrays_from_js(array_names, arrays)?;
    let mut fonts = FontBytes::new();
    fonts.insert(font_id.to_string(), font_bytes.to_vec());
    Ok((layout, arrays, fonts))
}

fn parse_metadata(metadata_json: &str) -> Result<Vec<(String, String)>, JsError> {
    serde_json::from_str(metadata_json).map_err(js_err)
}

/// Render PNG bytes at `scale` pixels per point.
#[wasm_bindgen]
pub fn render_png(
    layout_json: &str,
    array_names: Vec<String>,
    arrays: Array,
    font_id: &str,
    font_bytes: &[u8],
    metadata_json: &str,
    scale: f64,
) -> Result<Vec<u8>, JsError> {
    let (layout, arrays, fonts) =
        load_layout_arrays_fonts(layout_json, array_names, &arrays, font_id, font_bytes)?;
    let metadata = parse_metadata(metadata_json)?;
    let page = render(&layout, &arrays, &fonts, &metadata).map_err(js_err)?;
    to_png(&page, scale).map_err(js_err)
}

/// Render SVG text in page points.
#[wasm_bindgen]
pub fn render_svg(
    layout_json: &str,
    array_names: Vec<String>,
    arrays: Array,
    font_id: &str,
    font_bytes: &[u8],
    metadata_json: &str,
) -> Result<String, JsError> {
    let (layout, arrays, fonts) =
        load_layout_arrays_fonts(layout_json, array_names, &arrays, font_id, font_bytes)?;
    let metadata = parse_metadata(metadata_json)?;
    let page = render(&layout, &arrays, &fonts, &metadata).map_err(js_err)?;
    to_svg(&page).map_err(js_err)
}

/// Render a one-page PDF.
#[wasm_bindgen]
pub fn render_pdf(
    layout_json: &str,
    array_names: Vec<String>,
    arrays: Array,
    font_id: &str,
    font_bytes: &[u8],
    metadata_json: &str,
) -> Result<Vec<u8>, JsError> {
    let (layout, arrays, fonts) =
        load_layout_arrays_fonts(layout_json, array_names, &arrays, font_id, font_bytes)?;
    let metadata = parse_metadata(metadata_json)?;
    let page = render(&layout, &arrays, &fonts, &metadata).map_err(js_err)?;
    to_pdf(&page).map_err(js_err)
}

/// Host WebAssembly heap size in bytes. Linear memory does not shrink.
#[wasm_bindgen]
pub fn host_heap_bytes() -> u64 {
    (core::arch::wasm32::memory_size(0) as u64).saturating_mul(65536)
}

/// Request schema string echoed by engine replies.
#[wasm_bindgen]
pub fn request_schema() -> String {
    spike_host::REQUEST_SCHEMA.to_string()
}

/// True when `text` is a strict RFC 3339 timestamp with `Z` or a numeric offset.
#[wasm_bindgen]
pub fn is_rfc3339(text: &str) -> bool {
    spike_format::session::is_rfc3339(text)
}

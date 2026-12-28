//! Read and write a `.speckitsession` ZIP archive.
//!
//! Members follow `speckit_format::session`: `session.json`,
//! `sources/<source id>/<original name>`, and
//! `results/<analysis id>/<array name>.npy`. Cached arrays are little-endian
//! `<f8` `.npy` files. The same input writes identical bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Cursor, Write};

use speckit_format::session::{
    Backend, CachedArray, Engine, Manifest, RateOrigin, SCHEMA, Source, SourceFormat, StartTime,
    Storage, is_rfc3339,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipWriter};

use crate::hash::{looks_like_sha256, sha256_hex};
use crate::npy;
use crate::zip_bytes::{self, check_member_path};

/// In-memory session: the manifest plus embedded source bytes and cached arrays.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub manifest: Manifest,
    /// Source id to original file bytes, for embedded sources.
    pub embedded_sources: BTreeMap<String, Vec<u8>>,
    /// Analysis id, then array name, to float64 values.
    pub arrays: BTreeMap<String, BTreeMap<String, Vec<f64>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionError {
    Malformed {
        reason: String,
    },
    Truncated {
        reason: String,
    },
    UnsupportedSchema {
        found: String,
    },
    UnknownField {
        reason: String,
    },
    UnsafePath {
        path: String,
        reason: String,
    },
    ChecksumMismatch {
        member: String,
    },
    LengthMismatch {
        member: String,
        expected: u64,
        actual: u64,
    },
    MissingId {
        kind: String,
        id: String,
    },
    BadSelection {
        id: String,
        reason: String,
    },
    BadSigma {
        analysis_id: String,
        sigma: u8,
    },
    InflatedPastDeclared {
        member: String,
    },
    InflatedPastLimit {
        member: String,
    },
    InflatedPastTotal {
        total: u64,
        limit: u64,
    },
    ResultAlreadySaved {
        analysis_id: String,
    },
    Import(crate::import_error::ImportError),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { reason } => write!(f, "malformed session: {reason}"),
            Self::Truncated { reason } => write!(f, "truncated session: {reason}"),
            Self::UnsupportedSchema { found } => {
                write!(f, "unsupported schema '{found}'")
            }
            Self::UnknownField { reason } => write!(f, "unknown field: {reason}"),
            Self::UnsafePath { path, reason } => write!(f, "unsafe path '{path}': {reason}"),
            Self::ChecksumMismatch { member } => write!(f, "checksum mismatch for '{member}'"),
            Self::LengthMismatch {
                member,
                expected,
                actual,
            } => write!(
                f,
                "length mismatch for '{member}': expected {expected}, got {actual}"
            ),
            Self::MissingId { kind, id } => write!(f, "missing {kind} id '{id}'"),
            Self::BadSelection { id, reason } => write!(f, "selection '{id}': {reason}"),
            Self::BadSigma { analysis_id, sigma } => {
                write!(f, "analysis '{analysis_id}' sigma {sigma} is not 1, 2 or 3")
            }
            Self::InflatedPastDeclared { member } => {
                write!(f, "ZIP member '{member}' inflated past its declared size")
            }
            Self::InflatedPastLimit { member } => {
                write!(f, "ZIP member '{member}' inflated past the allowed size")
            }
            Self::InflatedPastTotal { total, limit } => write!(
                f,
                "inflated session bytes {total} exceed the allowed total {limit}"
            ),
            Self::ResultAlreadySaved { analysis_id } => write!(
                f,
                "analysis '{analysis_id}' already has a saved result; it is not overwritten"
            ),
            Self::Import(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<crate::import_error::ImportError> for SessionError {
    fn from(value: crate::import_error::ImportError) -> Self {
        match value {
            crate::import_error::ImportError::UnsafePath { path, reason } => {
                Self::UnsafePath { path, reason }
            }
            crate::import_error::ImportError::InflatedPastDeclared { member, .. } => {
                Self::InflatedPastDeclared { member }
            }
            crate::import_error::ImportError::InflatedPastLimit { member, .. } => {
                Self::InflatedPastLimit { member }
            }
            crate::import_error::ImportError::ChecksumMismatch { member } => {
                Self::ChecksumMismatch { member }
            }
            crate::import_error::ImportError::Truncated { reason } => Self::Truncated { reason },
            other => Self::Import(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkedStatus {
    Match,
    Missing,
    WrongLength { expected: u64, actual: u64 },
    WrongChecksum { expected: String, actual: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinMismatch {
    pub field: String,
    pub saved: String,
    pub current: String,
}

/// Version and wheel-hash mismatches, plus a backend change when the engines differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinComparison {
    pub mismatches: Vec<PinMismatch>,
    pub backend_change: Option<(Backend, Backend)>,
}

/// Limits for reading a `.speckitsession` archive.
///
/// These are independent of the decoded-value cap. A CSV source with
/// 8,388,608 values is larger than `8 * 8,388,608` bytes, so the session
/// reader uses its own member and total inflated-byte limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLimits {
    pub max_member_bytes: u64,
    pub max_total_inflated_bytes: u64,
}

impl SessionLimits {
    pub fn new(max_member_bytes: u64, max_total_inflated_bytes: u64) -> Self {
        Self {
            max_member_bytes,
            max_total_inflated_bytes,
        }
    }
}

/// Write a deterministic archive. Members are sorted. ZIP timestamps are
/// 1980-01-01 00:00:00.
pub fn write_session(session: &Session) -> Result<Vec<u8>, SessionError> {
    validate_manifest(&session.manifest)?;
    let mut manifest = session.manifest.clone();
    fill_cached_metadata(&mut manifest, session)?;
    check_embedded(&manifest, session)?;

    let json = serde_json::to_vec(&manifest).map_err(|err| SessionError::Malformed {
        reason: format!("session.json cannot be written: {err}"),
    })?;

    let mut members: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    members.insert("session.json".into(), json);

    for source in &manifest.sources {
        if let Storage::Embedded { member } = &source.storage {
            check_member_path(member)?;
            let expected = format!("sources/{}/{}", source.id, source.original_name);
            if member != &expected {
                return Err(SessionError::Malformed {
                    reason: format!("embedded member '{member}' must be '{expected}'"),
                });
            }
            let bytes = session.embedded_sources.get(&source.id).ok_or_else(|| {
                SessionError::Malformed {
                    reason: format!("embedded source '{}' has no bytes", source.id),
                }
            })?;
            members.insert(member.clone(), bytes.clone());
        }
    }

    for analysis in &manifest.analyses {
        let arrays = session.arrays.get(&analysis.id);
        for (name, cached) in &analysis.arrays {
            check_member_path(&cached.member)?;
            let expected = format!("results/{}/{}.npy", analysis.id, name);
            if cached.member != expected {
                return Err(SessionError::Malformed {
                    reason: format!("array member '{}' must be '{expected}'", cached.member),
                });
            }
            let values =
                arrays
                    .and_then(|map| map.get(name))
                    .ok_or_else(|| SessionError::Malformed {
                        reason: format!("analysis '{}' is missing array '{name}'", analysis.id),
                    })?;
            members.insert(cached.member.clone(), npy::write_f64_le(values));
        }
    }

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(6))
            .last_modified_time(DateTime::DEFAULT)
            .unix_permissions(0o644)
            .system(System::Unix);
        for (name, data) in &members {
            zip.start_file(name, options)
                .map_err(|err| SessionError::Malformed {
                    reason: format!("ZIP write failed: {err}"),
                })?;
            zip.write_all(data).map_err(|err| SessionError::Malformed {
                reason: format!("ZIP write failed: {err}"),
            })?;
        }
        zip.finish().map_err(|err| SessionError::Malformed {
            reason: format!("ZIP finish failed: {err}"),
        })?;
    }
    Ok(cursor.into_inner())
}

/// Store arrays on an analysis that has none. A saved result is left unchanged.
pub fn save_result(
    session: &mut Session,
    analysis_id: &str,
    arrays: BTreeMap<String, Vec<f64>>,
) -> Result<(), SessionError> {
    let analysis = session
        .manifest
        .analyses
        .iter_mut()
        .find(|a| a.id == analysis_id)
        .ok_or_else(|| SessionError::MissingId {
            kind: "analysis".into(),
            id: analysis_id.to_string(),
        })?;
    if !analysis.arrays.is_empty()
        || session
            .arrays
            .get(analysis_id)
            .is_some_and(|existing| !existing.is_empty())
    {
        return Err(SessionError::ResultAlreadySaved {
            analysis_id: analysis_id.to_string(),
        });
    }
    let mut cached = BTreeMap::new();
    for (name, values) in &arrays {
        let member = format!("results/{analysis_id}/{name}.npy");
        let bytes = npy::write_f64_le(values);
        cached.insert(
            name.clone(),
            CachedArray {
                member,
                len: values.len() as u64,
                sha256: sha256_hex(&bytes),
            },
        );
    }
    analysis.arrays = cached;
    session.arrays.insert(analysis_id.to_string(), arrays);
    Ok(())
}

pub fn read_session(bytes: &[u8], limits: &SessionLimits) -> Result<Session, SessionError> {
    if bytes.len() < 4 {
        return Err(SessionError::Truncated {
            reason: "archive is shorter than a ZIP local header".into(),
        });
    }
    let members = zip_bytes::list_members(bytes)?;
    let mut inflated: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total = 0_u64;
    for member in &members {
        check_member_path(&member.name)?;
        let remaining = limits.max_total_inflated_bytes.saturating_sub(total);
        let cap = limits.max_member_bytes.min(remaining);
        let data = match zip_bytes::inflate_member(member, cap) {
            Ok(data) => data,
            Err(crate::import_error::ImportError::InflatedPastLimit { .. })
                if remaining < limits.max_member_bytes =>
            {
                return Err(SessionError::InflatedPastTotal {
                    total: total.saturating_add(cap).saturating_add(1),
                    limit: limits.max_total_inflated_bytes,
                });
            }
            Err(err) => return Err(err.into()),
        };
        total = total.saturating_add(data.len() as u64);
        if total > limits.max_total_inflated_bytes {
            return Err(SessionError::InflatedPastTotal {
                total,
                limit: limits.max_total_inflated_bytes,
            });
        }
        inflated.insert(member.name.clone(), data);
    }
    let json = inflated
        .get("session.json")
        .ok_or(SessionError::Malformed {
            reason: "archive has no session.json".into(),
        })?;
    let manifest = parse_manifest(json)?;
    validate_manifest(&manifest)?;

    let mut expected_names = BTreeSet::new();
    expected_names.insert("session.json".to_string());

    let mut embedded_sources = BTreeMap::new();
    for source in &manifest.sources {
        if !looks_like_sha256(&source.sha256) {
            return Err(SessionError::Malformed {
                reason: format!("source '{}' sha256 is not lowercase hexadecimal", source.id),
            });
        }
        match &source.storage {
            Storage::Embedded { member } => {
                check_member_path(member)?;
                expected_names.insert(member.clone());
                let data = inflated.get(member).ok_or(SessionError::Malformed {
                    reason: format!("embedded source member '{member}' is missing"),
                })?;
                if data.len() as u64 != source.byte_len {
                    return Err(SessionError::LengthMismatch {
                        member: member.clone(),
                        expected: source.byte_len,
                        actual: data.len() as u64,
                    });
                }
                let digest = sha256_hex(data);
                if digest != source.sha256 {
                    return Err(SessionError::ChecksumMismatch {
                        member: member.clone(),
                    });
                }
                embedded_sources.insert(source.id.clone(), data.clone());
            }
            Storage::Linked { .. } => {}
        }
    }

    let mut arrays = BTreeMap::new();
    for analysis in &manifest.analyses {
        let mut map = BTreeMap::new();
        for (name, cached) in &analysis.arrays {
            check_member_path(&cached.member)?;
            expected_names.insert(cached.member.clone());
            if !looks_like_sha256(&cached.sha256) {
                return Err(SessionError::Malformed {
                    reason: format!("array '{name}' sha256 is not lowercase hexadecimal"),
                });
            }
            let data = inflated
                .get(&cached.member)
                .ok_or(SessionError::Malformed {
                    reason: format!("array member '{}' is missing", cached.member),
                })?;
            let digest = sha256_hex(data);
            if digest != cached.sha256 {
                return Err(SessionError::ChecksumMismatch {
                    member: cached.member.clone(),
                });
            }
            let header = npy::parse_header(data)?;
            if header.dtype.descr != "<f8" || header.fortran_order || header.shape.len() != 1 {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "array '{}' must be a 1-D little-endian <f8 npy member",
                        cached.member
                    ),
                });
            }
            let values = npy::decode_all(data, &header)?;
            if values.len() as u64 != cached.len {
                return Err(SessionError::LengthMismatch {
                    member: cached.member.clone(),
                    expected: cached.len,
                    actual: values.len() as u64,
                });
            }
            map.insert(name.clone(), values);
        }
        if !map.is_empty() {
            arrays.insert(analysis.id.clone(), map);
        }
    }

    for name in inflated.keys() {
        if !expected_names.contains(name) {
            return Err(SessionError::Malformed {
                reason: format!("unexpected archive member '{name}'"),
            });
        }
    }

    Ok(Session {
        manifest,
        embedded_sources,
        arrays,
    })
}

fn parse_manifest(json: &[u8]) -> Result<Manifest, SessionError> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|err| SessionError::Malformed {
            reason: format!("session.json is not JSON: {err}"),
        })?;
    if let Some(schema) = value.get("schema").and_then(|v| v.as_str())
        && schema != SCHEMA
    {
        return Err(SessionError::UnsupportedSchema {
            found: schema.to_string(),
        });
    }
    serde_json::from_value(value).map_err(|err| {
        let text = err.to_string();
        if text.contains("unknown field") {
            SessionError::UnknownField { reason: text }
        } else {
            SessionError::Malformed {
                reason: format!("session.json does not match the schema: {text}"),
            }
        }
    })
}

fn validate_manifest(manifest: &Manifest) -> Result<(), SessionError> {
    if manifest.schema != SCHEMA {
        return Err(SessionError::UnsupportedSchema {
            found: manifest.schema.clone(),
        });
    }
    let source_ids: BTreeSet<_> = manifest.sources.iter().map(|s| s.id.as_str()).collect();
    if source_ids.len() != manifest.sources.len() {
        return Err(SessionError::Malformed {
            reason: "duplicate source id".into(),
        });
    }
    let signal_ids: BTreeSet<_> = manifest.signals.iter().map(|s| s.id.as_str()).collect();
    if signal_ids.len() != manifest.signals.len() {
        return Err(SessionError::Malformed {
            reason: "duplicate signal id".into(),
        });
    }
    let selection_ids: BTreeSet<_> = manifest.selections.iter().map(|s| s.id.as_str()).collect();
    if selection_ids.len() != manifest.selections.len() {
        return Err(SessionError::Malformed {
            reason: "duplicate selection id".into(),
        });
    }
    let analysis_ids: BTreeSet<_> = manifest.analyses.iter().map(|s| s.id.as_str()).collect();
    if analysis_ids.len() != manifest.analyses.len() {
        return Err(SessionError::Malformed {
            reason: "duplicate analysis id".into(),
        });
    }
    let figure_ids: BTreeSet<_> = manifest.figures.iter().map(|s| s.id.as_str()).collect();
    if figure_ids.len() != manifest.figures.len() {
        return Err(SessionError::Malformed {
            reason: "duplicate figure id".into(),
        });
    }

    for source in &manifest.sources {
        if source.original_name.is_empty()
            || source.original_name.contains('/')
            || source.original_name.contains('\\')
            || source.original_name == "."
            || source.original_name == ".."
        {
            return Err(SessionError::UnsafePath {
                path: source.original_name.clone(),
                reason: "original name must be a single file name".into(),
            });
        }
    }

    for signal in &manifest.signals {
        if !source_ids.contains(signal.source_id.as_str()) {
            return Err(SessionError::MissingId {
                kind: "source".into(),
                id: signal.source_id.clone(),
            });
        }
        let source = manifest
            .sources
            .iter()
            .find(|item| item.id == signal.source_id)
            .expect("source id checked");
        validate_signal_time(signal, source)?;
        if !signal.sample_rate_hz.is_finite() || signal.sample_rate_hz <= 0.0 {
            return Err(SessionError::Malformed {
                reason: format!("signal '{}' has no usable sample rate", signal.id),
            });
        }
        if !signal.gain.is_finite() || !signal.offset.is_finite() {
            return Err(SessionError::Malformed {
                reason: format!("signal '{}' gain and offset must be finite", signal.id),
            });
        }
        match (source.format, signal.csv_header.as_deref()) {
            (SourceFormat::Csv | SourceFormat::Tsv, None) => {}
            (SourceFormat::Csv | SourceFormat::Tsv, Some("detect" | "present" | "absent")) => {}
            (SourceFormat::Csv | SourceFormat::Tsv, Some(other)) => {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "signal '{}' csv_header must be detect, present or absent, not '{other}'",
                        signal.id
                    ),
                });
            }
            (_, None) => {}
            (_, Some(_)) => {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "signal '{}' csv_header is only stored for CSV or TSV",
                        signal.id
                    ),
                });
            }
        }
    }

    for selection in &manifest.selections {
        if selection.start >= selection.stop {
            return Err(SessionError::BadSelection {
                id: selection.id.clone(),
                reason: "start must be less than stop".into(),
            });
        }
    }

    for analysis in &manifest.analyses {
        if analysis.uncertainty.sigma < 1 || analysis.uncertainty.sigma > 3 {
            return Err(SessionError::BadSigma {
                analysis_id: analysis.id.clone(),
                sigma: analysis.uncertainty.sigma,
            });
        }
        if !selection_ids.contains(analysis.selection_id.as_str()) {
            return Err(SessionError::MissingId {
                kind: "selection".into(),
                id: analysis.selection_id.clone(),
            });
        }
        let selection = manifest
            .selections
            .iter()
            .find(|s| s.id == analysis.selection_id)
            .expect("selection id checked");
        for signal_id in &analysis.signal_ids {
            if !signal_ids.contains(signal_id.as_str()) {
                return Err(SessionError::MissingId {
                    kind: "signal".into(),
                    id: signal_id.clone(),
                });
            }
            let signal = manifest
                .signals
                .iter()
                .find(|s| s.id == *signal_id)
                .expect("signal id checked");
            if !(selection.start < selection.stop && selection.stop <= signal.n_samples) {
                return Err(SessionError::BadSelection {
                    id: selection.id.clone(),
                    reason: format!(
                        "need start < stop <= n_samples ({}) for signal '{}'",
                        signal.n_samples, signal.id
                    ),
                });
            }
        }
        match (
            &analysis.plan_digest,
            &analysis.engine,
            analysis.arrays.is_empty(),
        ) {
            (None, None, true) => {}
            (Some(digest), Some(engine), _) => {
                if !looks_like_sha256(digest) {
                    return Err(SessionError::Malformed {
                        reason: format!(
                            "analysis '{}' plan_digest must be 64 lowercase hex characters",
                            analysis.id
                        ),
                    });
                }
                if !looks_like_sha256(&engine.speckit_wheel_sha256) {
                    return Err(SessionError::Malformed {
                        reason: format!(
                            "analysis '{}' wheel hash must be 64 lowercase hex characters",
                            analysis.id
                        ),
                    });
                }
                let fallback_needed = engine.backend == Backend::NumpyFallback;
                if fallback_needed != engine.fallback_reason.is_some() {
                    return Err(SessionError::Malformed {
                        reason: format!(
                            "analysis '{}' fallback_reason must be present exactly when the backend is numpy_fallback",
                            analysis.id
                        ),
                    });
                }
            }
            _ => {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "analysis '{}' needs a plan digest and an engine exactly when a result is saved",
                        analysis.id
                    ),
                });
            }
        }
    }

    for figure in &manifest.figures {
        if !analysis_ids.contains(figure.analysis_id.as_str()) {
            return Err(SessionError::MissingId {
                kind: "analysis".into(),
                id: figure.analysis_id.clone(),
            });
        }
    }
    Ok(())
}

fn validate_signal_time(
    signal: &speckit_format::session::Signal,
    source: &Source,
) -> Result<(), SessionError> {
    match source.format {
        SourceFormat::Wav => {
            if signal.rate_origin != RateOrigin::File {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "signal '{}' wav sources allow only rate_origin file",
                        signal.id
                    ),
                });
            }
        }
        SourceFormat::Hdf5 => {}
        _ => {
            if signal.rate_origin == RateOrigin::File {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "signal '{}' rate_origin file is valid only for wav sources",
                        signal.id
                    ),
                });
            }
        }
    }
    let interval_present = signal.sample_interval_s.is_some();
    if (signal.rate_origin == RateOrigin::Interval) != interval_present {
        return Err(SessionError::Malformed {
            reason: format!(
                "signal '{}' rate_origin interval is required exactly when sample_interval_s is present",
                signal.id
            ),
        });
    }
    if let Some(interval) = signal.sample_interval_s {
        if !interval.is_finite() || interval <= 0.0 {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' sample_interval_s must be a finite number greater than 0",
                    signal.id
                ),
            });
        }
        if !(1.0 / interval).is_finite() {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' sample_interval_s is too small to give a finite sample rate",
                    signal.id
                ),
            });
        }
        if signal.sample_rate_hz != 1.0 / interval {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' sample_rate_hz must equal 1.0 / sample_interval_s",
                    signal.id
                ),
            });
        }
    }
    if signal.rate_origin == RateOrigin::Timestamps && signal.time_column.is_none() {
        return Err(SessionError::Malformed {
            reason: format!(
                "signal '{}' rate_origin timestamps requires time_column",
                signal.id
            ),
        });
    }
    if let Some(time_column) = &signal.time_column {
        if !matches!(source.format, SourceFormat::Csv | SourceFormat::Tsv) {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' time_column is allowed only for csv or tsv sources",
                    signal.id
                ),
            });
        }
        if signal.channel.as_deref() == Some(time_column.as_str()) {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' time_column must differ from channel",
                    signal.id
                ),
            });
        }
        if signal.start_time.is_some() {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' cannot store both time_column and start_time",
                    signal.id
                ),
            });
        }
    }
    match &signal.start_time {
        Some(StartTime::Seconds { value }) if !value.is_finite() => {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' start_time seconds must be a finite float64",
                    signal.id
                ),
            });
        }
        Some(StartTime::Timestamp { value }) if !is_rfc3339(value) => {
            return Err(SessionError::Malformed {
                reason: format!(
                    "signal '{}' start_time timestamp must be RFC 3339 with Z or a numeric offset",
                    signal.id
                ),
            });
        }
        _ => {}
    }
    Ok(())
}

fn fill_cached_metadata(manifest: &mut Manifest, session: &Session) -> Result<(), SessionError> {
    for analysis in &mut manifest.analyses {
        if analysis.arrays.is_empty() {
            if let Some(map) = session.arrays.get(&analysis.id)
                && !map.is_empty()
            {
                return Err(SessionError::Malformed {
                    reason: format!(
                        "analysis '{}' has array values but no cached metadata",
                        analysis.id
                    ),
                });
            }
            continue;
        }
        for (name, cached) in &mut analysis.arrays {
            let values = session
                .arrays
                .get(&analysis.id)
                .and_then(|map| map.get(name))
                .ok_or_else(|| SessionError::Malformed {
                    reason: format!("analysis '{}' is missing array '{name}'", analysis.id),
                })?;
            let bytes = npy::write_f64_le(values);
            cached.member = format!("results/{}/{}.npy", analysis.id, name);
            cached.len = values.len() as u64;
            cached.sha256 = sha256_hex(&bytes);
        }
    }
    Ok(())
}

fn check_embedded(manifest: &Manifest, session: &Session) -> Result<(), SessionError> {
    for source in &manifest.sources {
        if let Storage::Embedded { .. } = source.storage {
            let bytes = session.embedded_sources.get(&source.id).ok_or_else(|| {
                SessionError::Malformed {
                    reason: format!("embedded source '{}' has no bytes", source.id),
                }
            })?;
            if bytes.len() as u64 != source.byte_len {
                return Err(SessionError::LengthMismatch {
                    member: source.id.clone(),
                    expected: source.byte_len,
                    actual: bytes.len() as u64,
                });
            }
            if sha256_hex(bytes) != source.sha256 {
                return Err(SessionError::ChecksumMismatch {
                    member: source.id.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Compare a linked source with caller-supplied bytes. `None` means the file
/// was not found.
pub fn verify_linked(source: &Source, bytes: Option<&[u8]>) -> LinkedStatus {
    let Some(bytes) = bytes else {
        return LinkedStatus::Missing;
    };
    if bytes.len() as u64 != source.byte_len {
        return LinkedStatus::WrongLength {
            expected: source.byte_len,
            actual: bytes.len() as u64,
        };
    }
    let actual = sha256_hex(bytes);
    if actual != source.sha256 {
        return LinkedStatus::WrongChecksum {
            expected: source.sha256.clone(),
            actual,
        };
    }
    LinkedStatus::Match
}

/// List version and wheel-hash mismatches. The caller decides whether to recompute.
///
/// Python, NumPy, SciPy, SpecKit and the wheel hash are always compared.
/// Numba and llvmlite versions are compared only when both engines ran Numba.
/// A changed backend is reported separately and is not a version mismatch.
pub fn compare_pins(saved: &Engine, current: &Engine) -> PinComparison {
    let mut mismatches = Vec::new();
    let both_numba = ran_numba(saved) && ran_numba(current);
    let mut keys: BTreeSet<&String> = saved.versions.keys().collect();
    keys.extend(current.versions.keys());
    for key in keys {
        if (key == "numba" || key == "llvmlite") && !both_numba {
            continue;
        }
        let saved_v = saved.versions.get(key).cloned().unwrap_or_default();
        let current_v = current.versions.get(key).cloned().unwrap_or_default();
        if saved_v != current_v {
            mismatches.push(PinMismatch {
                field: format!("versions.{key}"),
                saved: saved_v,
                current: current_v,
            });
        }
    }
    if saved.speckit_wheel_sha256 != current.speckit_wheel_sha256 {
        mismatches.push(PinMismatch {
            field: "speckit_wheel_sha256".into(),
            saved: saved.speckit_wheel_sha256.clone(),
            current: current.speckit_wheel_sha256.clone(),
        });
    }
    let backend_change = if saved.backend != current.backend {
        Some((saved.backend, current.backend))
    } else {
        None
    };
    PinComparison {
        mismatches,
        backend_change,
    }
}

fn ran_numba(engine: &Engine) -> bool {
    matches!(engine.backend, Backend::Numba | Backend::SerialNumba)
}

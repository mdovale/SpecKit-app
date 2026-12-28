//! The `session.json` manifest inside a `.speckitsession` ZIP archive.
//!
//! Members: `session.json`, `sources/<source id>/<original name>` for an
//! embedded source, and `results/<analysis id>/<array name>.npy` for each
//! cached float64 array.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::layout::FigureLayout;

/// Readers reject every other value.
pub const SCHEMA: &str = "speckit-session/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub session_id: String,
    /// Increases on every edit. Replies for an older revision are stale.
    pub revision: u64,
    pub sources: Vec<Source>,
    pub signals: Vec<Signal>,
    pub selections: Vec<Selection>,
    pub analyses: Vec<Analysis>,
    pub figures: Vec<Figure>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: String,
    pub original_name: String,
    pub format: SourceFormat,
    /// SHA-256 of the original file bytes, in lowercase hexadecimal.
    pub sha256: String,
    pub byte_len: u64,
    pub storage: Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceFormat {
    Npy,
    Npz,
    Csv,
    Tsv,
    Wav,
    Hdf5,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Storage {
    Embedded {
        member: String,
    },
    /// The hint helps the user find the file. The checksum identifies it.
    Linked {
        path_hint: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub id: String,
    pub source_id: String,
    /// Column name, archive member or dataset path. `None` for a 1-D file.
    pub channel: Option<String>,
    pub n_samples: u64,
    pub sample_rate_hz: f64,
    pub rate_origin: RateOrigin,
    /// CSV/TSV column that holds each sample's time. `None` when absent.
    pub time_column: Option<String>,
    /// Interval the instrument reported, kept exactly as given. `None` when absent.
    pub sample_interval_s: Option<f64>,
    /// Time of sample 0. `None` when the start is unknown or given by a time column.
    pub start_time: Option<StartTime>,
    /// Unit after calibration, for example `V`.
    pub unit: String,
    /// The engine applies `gain * x + offset` in float64 before any repair.
    pub gain: f64,
    pub offset: f64,
    /// Ordered. SpecKit performs each one. Empty when nothing was changed.
    pub repairs: Vec<Value>,
    /// CSV/TSV header mode: `detect`, `present` or `absent`. `None` for other formats.
    #[serde(default)]
    pub csv_header: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RateOrigin {
    User,
    File,
    Timestamps,
    Interval,
}

/// Time of sample 0.
///
/// Seconds keep a relative or instrument clock as float64. A calendar time is
/// stored as RFC 3339 text so a Unix time is not rounded to about `2.4e-7` s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum StartTime {
    Seconds { value: f64 },
    Timestamp { value: String },
}

/// True when `text` is a strict RFC 3339 timestamp with `Z` or a numeric offset.
///
/// The date and time use `T` or `t`. The offset is `Z`, `z`, or `±HH:MM`.
/// Leap seconds (`:60`) are accepted. A missing offset is refused.
pub fn is_rfc3339(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    if !digits_eq(bytes, 0, 4)
        || bytes[4] != b'-'
        || !digits_eq(bytes, 5, 2)
        || bytes[7] != b'-'
        || !digits_eq(bytes, 8, 2)
        || (bytes[10] != b'T' && bytes[10] != b't')
        || !digits_eq(bytes, 11, 2)
        || bytes[13] != b':'
        || !digits_eq(bytes, 14, 2)
        || bytes[16] != b':'
        || !digits_eq(bytes, 17, 2)
    {
        return false;
    }
    let year = parse_digits(bytes, 0, 4);
    let month = parse_digits(bytes, 5, 2);
    let day = parse_digits(bytes, 8, 2);
    let hour = parse_digits(bytes, 11, 2);
    let minute = parse_digits(bytes, 14, 2);
    let second = parse_digits(bytes, 17, 2);
    if !valid_date(year, month, day) || hour > 23 || minute > 59 || second > 60 {
        return false;
    }
    let mut i = 19;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    parse_offset(bytes, i)
}

fn digits_eq(bytes: &[u8], start: usize, len: usize) -> bool {
    start + len <= bytes.len() && bytes[start..start + len].iter().all(u8::is_ascii_digit)
}

fn parse_digits(bytes: &[u8], start: usize, len: usize) -> u32 {
    let mut value = 0_u32;
    for byte in &bytes[start..start + len] {
        value = value * 10 + u32::from(byte - b'0');
    }
    value
}

fn valid_date(year: u32, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) || day < 1 {
        return false;
    }
    day <= days_in_month(year, month)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap_year(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn parse_offset(bytes: &[u8], start: usize) -> bool {
    if start >= bytes.len() {
        return false;
    }
    if bytes[start] == b'Z' || bytes[start] == b'z' {
        return start + 1 == bytes.len();
    }
    if bytes[start] != b'+' && bytes[start] != b'-' {
        return false;
    }
    if start + 6 != bytes.len() {
        return false;
    }
    if !digits_eq(bytes, start + 1, 2)
        || bytes[start + 3] != b':'
        || !digits_eq(bytes, start + 4, 2)
    {
        return false;
    }
    let hour = parse_digits(bytes, start + 1, 2);
    let minute = parse_digits(bytes, start + 4, 2);
    hour <= 23 && minute <= 59
}

/// The half-open sample range `[start, stop)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub id: String,
    pub name: String,
    pub start: u64,
    pub stop: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    pub id: String,
    pub signal_ids: Vec<String>,
    pub selection_id: String,
    /// Resolved `SpectrumAnalyzer` keyword arguments, without `fs`.
    pub settings: Map<String, Value>,
    pub uncertainty: Uncertainty,
    /// From `analyzer.spectral_plan().digest()`. It identifies the plan only.
    /// `None` when the analysis was saved before a result existed.
    pub plan_digest: Option<String>,
    /// The engine that computed the saved arrays. `None` when no result was saved.
    pub engine: Option<Engine>,
    /// Cached arrays, by name. Empty when no result was saved.
    pub arrays: BTreeMap<String, CachedArray>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uncertainty {
    pub kind: UncertaintyKind,
    /// 1, 2 or 3. This is a width in sigma, not a confidence percentage.
    pub sigma: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UncertaintyKind {
    Analytic,
    Empirical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engine {
    pub backend: Backend,
    /// Why Numba did not run. `None` when it ran.
    pub fallback_reason: Option<String>,
    pub platform: String,
    /// Exact versions: `python`, `numpy`, `scipy`, `speckit`, `numba`.
    pub versions: BTreeMap<String, String>,
    /// SHA-256 of the SpecKit wheel. Version 1.1.0 alone is ambiguous.
    pub speckit_wheel_sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Numba,
    SerialNumba,
    NumpyFallback,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedArray {
    pub member: String,
    pub len: u64,
    /// SHA-256 of the `.npy` member's bytes.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Figure {
    pub id: String,
    pub analysis_id: String,
    pub layout: FigureLayout,
}

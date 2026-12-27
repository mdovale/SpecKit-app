//! The `session.json` manifest inside a `.speckitsession` ZIP archive.
//!
//! Members: `session.json`, `sources/<source id>/<original name>` for an
//! embedded source, and `results/<analysis id>/<array name>.npy` for each
//! cached float64 array.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::layout::FigureLayout;

/// Readers reject every other value. A prototype file is not a version 1 file.
pub const SCHEMA: &str = "speckit-session-spike/0";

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
    /// Unit after calibration, for example `V`.
    pub unit: String,
    /// The engine applies `gain * x + offset` in float64 before any repair.
    pub gain: f64,
    pub offset: f64,
    /// Ordered. SpecKit performs each one. Empty when nothing was changed.
    pub repairs: Vec<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RateOrigin {
    User,
    File,
    Timestamps,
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
    pub plan_digest: String,
    pub engine: Engine,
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

//! Decode and check imported records.
//!
//! `inspect` reads structure, sizes and findings. `decode_channel` returns
//! one channel as float64. The host never guesses a sample rate, never
//! changes a sample, and never estimates a spectrum.

use std::collections::BTreeSet;

use speckit_format::session::{RateOrigin, SourceFormat};

use crate::csv::{self, Table};
use crate::findings;
use crate::hash::sha256_hex;
pub use crate::import_error::ImportError;
use crate::npy::{self, NpyHeader};
use crate::wav;
use crate::zip_bytes::{self, ZipMember};

/// Absolute timestamp tolerance, in the timestamp unit.
pub const TIME_ABS_TOLERANCE: f64 = 1e-12;
/// Relative timestamp tolerance, times the median interval.
pub const TIME_REL_TOLERANCE: f64 = 1e-9;
/// Extra timestamp slack: twice the float64 spacing at `max |t|`.
/// Unix times near `1.7e9` have a spacing of about `2.4e-7` seconds, so
/// consecutive differences carry that rounding even when the clock is uniform.
pub const TIME_ULP_FACTOR: f64 = 2.0;

/// Caller-supplied limits. The proposed Web cap is 8,388,608 decoded
/// float64 values; it is passed in here and is not hard-coded in a decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_decoded_values: u64,
    /// Largest inflated ZIP member, in bytes.
    pub max_member_bytes: u64,
}

impl Limits {
    pub fn new(max_decoded_values: u64) -> Self {
        Self {
            max_decoded_values,
            max_member_bytes: max_decoded_values
                .saturating_mul(8)
                .saturating_add(1_048_576),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CsvHeader {
    #[default]
    Detect,
    Present,
    Absent,
}

/// Options that a file cannot supply on its own.
#[derive(Clone, Debug, Default)]
pub struct DecodeOptions {
    /// Sample rate supplied by the caller. WAV files ignore this and use the file.
    pub sample_rate_hz: Option<f64>,
    /// Sample interval supplied by the caller. WAV files ignore this and use the file.
    pub sample_interval_s: Option<f64>,
    /// CSV/TSV time column name or index.
    pub time_column: Option<String>,
    pub csv_header: CsvHeader,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelInfo {
    pub name: Option<String>,
    pub dtype: String,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finding {
    NaN {
        channel: Option<String>,
        count: u64,
        first_index: u64,
    },
    Infinity {
        channel: Option<String>,
        count: u64,
        first_index: u64,
    },
    Gaps {
        channel: Option<String>,
        count: u64,
        first_index: u64,
    },
    NonUniformTimestamps {
        channel: Option<String>,
        count: u64,
        first_index: u64,
        abs_tolerance: f64,
        rel_tolerance: f64,
    },
    Clipping {
        channel: Option<String>,
        extreme: String,
        first_index: u64,
        run_count: u64,
        longest_run: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    pub format: SourceFormat,
    pub sha256: String,
    pub channels: Vec<ChannelInfo>,
    /// Channels plus a timestamp column, when one is present.
    pub decoded_value_count: u64,
    pub sample_rate_hz: f64,
    pub rate_origin: RateOrigin,
    pub findings: Vec<Finding>,
}

/// Structure, sizes and findings before a sample rate is known.
///
/// `inspect` still requires a rate. This path lists channels so a draft
/// can ask for the missing rate or channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub format: SourceFormat,
    pub sha256: String,
    pub channels: Vec<ChannelInfo>,
    /// Channels plus a timestamp column, when one is present.
    pub decoded_value_count: u64,
    pub sample_rate_hz: Option<f64>,
    pub rate_origin: Option<RateOrigin>,
    pub findings: Vec<Finding>,
    /// Why a rate is still missing. `inspect` returns this text unchanged.
    pub missing_rate: Option<String>,
}

/// Inspect `bytes` declared as `format`. Dimensions are checked before any
/// sample buffer is allocated. A missing sample rate is an error.
pub fn inspect(
    bytes: &[u8],
    format: SourceFormat,
    limits: &Limits,
    options: &DecodeOptions,
) -> Result<Inspection, ImportError> {
    let probed = probe(bytes, format, limits, options)?;
    let (sample_rate_hz, rate_origin) = match (probed.sample_rate_hz, probed.rate_origin) {
        (Some(rate), Some(origin)) => (rate, origin),
        _ => {
            return Err(ImportError::MissingSampleRate {
                needed: probed
                    .missing_rate
                    .unwrap_or_else(|| missing_rate_needed(format, options)),
            });
        }
    };
    Ok(Inspection {
        format: probed.format,
        sha256: probed.sha256,
        channels: probed.channels,
        decoded_value_count: probed.decoded_value_count,
        sample_rate_hz,
        rate_origin,
        findings: probed.findings,
    })
}

/// Read structure, sizes and findings without requiring a sample rate.
/// Dimensions are checked before any sample buffer is allocated.
pub fn probe(
    bytes: &[u8],
    format: SourceFormat,
    limits: &Limits,
    options: &DecodeOptions,
) -> Result<Probe, ImportError> {
    check_rate_options(options)?;
    let sha256 = sha256_hex(bytes);
    match format {
        SourceFormat::Hdf5 => Err(ImportError::Unsupported {
            reason: "HDF5 is out of scope".into(),
        }),
        SourceFormat::Npy => probe_npy(bytes, limits, options, sha256),
        SourceFormat::Npz => probe_npz(bytes, limits, options, sha256),
        SourceFormat::Csv => probe_table(bytes, SourceFormat::Csv, b',', limits, options, sha256),
        SourceFormat::Tsv => probe_table(bytes, SourceFormat::Tsv, b'\t', limits, options, sha256),
        SourceFormat::Wav => probe_wav(bytes, limits, sha256),
    }
}

/// Decode one channel as float64. `channel` is `None` for a 1-D file.
pub fn decode_channel(
    bytes: &[u8],
    format: SourceFormat,
    channel: Option<&str>,
    limits: &Limits,
    options: &DecodeOptions,
) -> Result<Vec<f64>, ImportError> {
    check_rate_options(options)?;
    match format {
        SourceFormat::Hdf5 => Err(ImportError::Unsupported {
            reason: "HDF5 is out of scope".into(),
        }),
        SourceFormat::Npy => decode_npy_channel(bytes, channel, limits),
        SourceFormat::Npz => decode_npz_channel(bytes, channel, limits),
        SourceFormat::Csv => decode_table_channel(bytes, b',', channel, limits, options),
        SourceFormat::Tsv => decode_table_channel(bytes, b'\t', channel, limits, options),
        SourceFormat::Wav => decode_wav_channel(bytes, channel, limits),
    }
}

fn probe_npy(
    bytes: &[u8],
    limits: &Limits,
    options: &DecodeOptions,
    sha256: String,
) -> Result<Probe, ImportError> {
    let header = npy::parse_header(bytes)?;
    let count = header.element_count()?;
    check_cap(count, limits.max_decoded_values)?;
    check_cap(npy::channel_count(&header), limits.max_decoded_values)?;
    let channels = npy_channel_infos(&header);
    let (sample_rate_hz, rate_origin, missing_rate) =
        optional_user_rate(options, "this .npy file does not store a sample rate")?;
    let flat = npy::decode_all(bytes, &header)?;
    let mut findings = Vec::new();
    let extremes = findings::integer_extremes(header.dtype.kind);
    for (col, info) in channels.iter().enumerate() {
        let values = npy::channel_from_flat(&header, &flat, col as u64)?;
        findings.extend(findings::scan_values(
            info.name.as_deref(),
            &values,
            extremes,
        ));
    }
    Ok(Probe {
        format: SourceFormat::Npy,
        sha256,
        channels,
        decoded_value_count: count,
        sample_rate_hz,
        rate_origin,
        findings,
        missing_rate,
    })
}

fn probe_npz(
    bytes: &[u8],
    limits: &Limits,
    options: &DecodeOptions,
    sha256: String,
) -> Result<Probe, ImportError> {
    let members = zip_bytes::list_members(bytes)?;
    if members.is_empty() {
        return Err(ImportError::Malformed {
            reason: "npz archive has no members".into(),
        });
    }
    let mut channels = Vec::new();
    let mut seen_names = BTreeSet::new();
    let mut total = 0_u64;
    let mut findings = Vec::new();
    for member in &members {
        if !member.name.ends_with(".npy") {
            return Err(ImportError::Malformed {
                reason: format!("npz member '{}' is not a .npy array", member.name),
            });
        }
        let header_bytes = zip_bytes::inflate_prefix(member, 1_048_576)?;
        let header = npy::parse_header(&header_bytes)?;
        let count = header.element_count()?;
        total = total.checked_add(count).ok_or(ImportError::Malformed {
            reason: "npz value count overflows".into(),
        })?;
        check_cap(total, limits.max_decoded_values)?;
        check_cap(npy::channel_count(&header), limits.max_decoded_values)?;
        let expected = npy_file_len(&header)?;
        let inflated = zip_bytes::inflate_member(member, limits.max_member_bytes.max(expected))?;
        if inflated.len() as u64 != expected {
            return Err(ImportError::Malformed {
                reason: format!(
                    "npz member '{}' length {} does not match the npy header",
                    member.name,
                    inflated.len()
                ),
            });
        }
        let flat = npy::decode_all(&inflated, &header)?;
        let extremes = findings::integer_extremes(header.dtype.kind);
        let infos = npz_channel_infos(member, &header);
        for (col, info) in infos.iter().enumerate() {
            refuse_duplicate_npz_name(&mut seen_names, info.name.as_deref())?;
            let values = npy::channel_from_flat(&header, &flat, col as u64)?;
            findings.extend(findings::scan_values(
                info.name.as_deref(),
                &values,
                extremes,
            ));
        }
        channels.extend(infos);
    }
    let (sample_rate_hz, rate_origin, missing_rate) =
        optional_user_rate(options, "this .npz file does not store a sample rate")?;
    Ok(Probe {
        format: SourceFormat::Npz,
        sha256,
        channels,
        decoded_value_count: total,
        sample_rate_hz,
        rate_origin,
        findings,
        missing_rate,
    })
}

fn probe_table(
    bytes: &[u8],
    format: SourceFormat,
    delimiter: u8,
    limits: &Limits,
    options: &DecodeOptions,
    sha256: String,
) -> Result<Probe, ImportError> {
    let table = csv::parse_table(bytes, delimiter, options, limits.max_decoded_values)?;
    let time_index = match &options.time_column {
        Some(name) => Some(csv::column_index(&table, Some(name))?),
        None => None,
    };
    let mut channels = Vec::new();
    let mut findings = Vec::new();
    for (i, column) in table.columns.iter().enumerate() {
        let name = table.names[i].clone();
        channels.push(ChannelInfo {
            name: Some(name.clone()),
            dtype: "f8".into(),
            len: column.len() as u64,
        });
        if Some(i) == time_index {
            findings.extend(findings::scan_timestamps(Some(&name), column));
        } else {
            findings.extend(findings::scan_values(Some(&name), column, None));
        }
    }
    check_cap(table.columns.len() as u64, limits.max_decoded_values)?;
    let decoded_value_count = table.columns.iter().map(|c| c.len() as u64).sum();
    check_cap(decoded_value_count, limits.max_decoded_values)?;
    let (sample_rate_hz, rate_origin, missing_rate) =
        optional_table_rate(&table, time_index, options)?;
    Ok(Probe {
        format,
        sha256,
        channels,
        decoded_value_count,
        sample_rate_hz,
        rate_origin,
        findings,
        missing_rate,
    })
}

fn probe_wav(bytes: &[u8], limits: &Limits, sha256: String) -> Result<Probe, ImportError> {
    let wav = wav::parse_wav(bytes, limits.max_decoded_values)?;
    let mut channels = Vec::new();
    let mut findings = Vec::new();
    let mut count = 0_u64;
    for (i, column) in wav.channels.iter().enumerate() {
        let name = if wav.channels.len() == 1 {
            None
        } else {
            Some(i.to_string())
        };
        count += column.len() as u64;
        channels.push(ChannelInfo {
            name: name.clone(),
            dtype: wav.dtype.clone(),
            len: column.len() as u64,
        });
        findings.extend(findings::scan_values(
            name.as_deref(),
            column,
            wav.integer_extremes,
        ));
    }
    Ok(Probe {
        format: SourceFormat::Wav,
        sha256,
        channels,
        decoded_value_count: count,
        sample_rate_hz: Some(wav.sample_rate_hz),
        rate_origin: Some(RateOrigin::File),
        findings,
        missing_rate: None,
    })
}

fn decode_npy_channel(
    bytes: &[u8],
    channel: Option<&str>,
    limits: &Limits,
) -> Result<Vec<f64>, ImportError> {
    let header = npy::parse_header(bytes)?;
    check_cap(header.element_count()?, limits.max_decoded_values)?;
    check_cap(npy::channel_count(&header), limits.max_decoded_values)?;
    let flat = npy::decode_all(bytes, &header)?;
    let col = npy_column(&header, channel)?;
    npy::channel_from_flat(&header, &flat, col)
}

fn decode_npz_channel(
    bytes: &[u8],
    channel: Option<&str>,
    limits: &Limits,
) -> Result<Vec<f64>, ImportError> {
    let members = zip_bytes::list_members(bytes)?;
    let mut seen_names = BTreeSet::new();
    let mut total = 0_u64;
    for member in &members {
        let header_bytes = zip_bytes::inflate_prefix(member, 1_048_576)?;
        let header = npy::parse_header(&header_bytes)?;
        total = total
            .checked_add(header.element_count()?)
            .ok_or(ImportError::Malformed {
                reason: "npz value count overflows".into(),
            })?;
        check_cap(total, limits.max_decoded_values)?;
        check_cap(npy::channel_count(&header), limits.max_decoded_values)?;
        for info in npz_channel_infos(member, &header) {
            refuse_duplicate_npz_name(&mut seen_names, info.name.as_deref())?;
        }
    }
    let (member, col) = npz_select(&members, channel)?;
    let header_bytes = zip_bytes::inflate_prefix(member, 1_048_576)?;
    let header = npy::parse_header(&header_bytes)?;
    let expected = npy_file_len(&header)?;
    let inflated = zip_bytes::inflate_member(member, limits.max_member_bytes.max(expected))?;
    let flat = npy::decode_all(&inflated, &header)?;
    npy::channel_from_flat(&header, &flat, col)
}

fn decode_table_channel(
    bytes: &[u8],
    delimiter: u8,
    channel: Option<&str>,
    limits: &Limits,
    options: &DecodeOptions,
) -> Result<Vec<f64>, ImportError> {
    let table = csv::parse_table(bytes, delimiter, options, limits.max_decoded_values)?;
    let index = csv::column_index(&table, channel)?;
    Ok(table.columns[index].clone())
}

fn decode_wav_channel(
    bytes: &[u8],
    channel: Option<&str>,
    limits: &Limits,
) -> Result<Vec<f64>, ImportError> {
    let wav = wav::parse_wav(bytes, limits.max_decoded_values)?;
    let index = match channel {
        None => {
            if wav.channels.len() == 1 {
                0
            } else {
                return Err(ImportError::UnknownChannel {
                    channel: "(none)".into(),
                });
            }
        }
        Some(name) => name
            .parse::<usize>()
            .map_err(|_| ImportError::UnknownChannel {
                channel: name.to_string(),
            })?,
    };
    wav.channels
        .get(index)
        .cloned()
        .ok_or(ImportError::UnknownChannel {
            channel: channel.unwrap_or("(none)").to_string(),
        })
}

fn npy_channel_infos(header: &NpyHeader) -> Vec<ChannelInfo> {
    let cols = npy::channel_count(header);
    let rows = npy::sample_count(header);
    if cols == 1 && header.shape.len() == 1 {
        return vec![ChannelInfo {
            name: None,
            dtype: header.dtype.descr.clone(),
            len: rows,
        }];
    }
    (0..cols)
        .map(|i| ChannelInfo {
            name: Some(i.to_string()),
            dtype: header.dtype.descr.clone(),
            len: rows,
        })
        .collect()
}

fn npz_channel_infos(member: &ZipMember, header: &NpyHeader) -> Vec<ChannelInfo> {
    let stem = member
        .name
        .strip_suffix(".npy")
        .unwrap_or(&member.name)
        .to_string();
    let cols = npy::channel_count(header);
    let rows = npy::sample_count(header);
    if cols == 1 && header.shape.len() == 1 {
        return vec![ChannelInfo {
            name: Some(stem),
            dtype: header.dtype.descr.clone(),
            len: rows,
        }];
    }
    (0..cols)
        .map(|i| ChannelInfo {
            name: Some(format!("{stem}/{i}")),
            dtype: header.dtype.descr.clone(),
            len: rows,
        })
        .collect()
}

fn npy_column(header: &NpyHeader, channel: Option<&str>) -> Result<u64, ImportError> {
    let cols = npy::channel_count(header);
    match channel {
        None => {
            if cols == 1 && header.shape.len() == 1 {
                Ok(0)
            } else {
                Err(ImportError::UnknownChannel {
                    channel: "(none)".into(),
                })
            }
        }
        Some(name) => {
            let col: u64 = name.parse().map_err(|_| ImportError::UnknownChannel {
                channel: name.to_string(),
            })?;
            if col < cols {
                Ok(col)
            } else {
                Err(ImportError::UnknownChannel {
                    channel: name.to_string(),
                })
            }
        }
    }
}

fn npz_select<'a>(
    members: &'a [ZipMember],
    channel: Option<&str>,
) -> Result<(&'a ZipMember, u64), ImportError> {
    match channel {
        None => {
            if members.len() == 1 {
                let header_bytes = zip_bytes::inflate_prefix(&members[0], 1_048_576)?;
                let header = npy::parse_header(&header_bytes)?;
                if npy::channel_count(&header) == 1 && header.shape.len() == 1 {
                    Ok((&members[0], 0))
                } else {
                    Err(ImportError::UnknownChannel {
                        channel: "(none)".into(),
                    })
                }
            } else {
                Err(ImportError::UnknownChannel {
                    channel: "(none)".into(),
                })
            }
        }
        Some(name) => {
            // A nested member such as dir/x.npy is listed as dir/x. Look up
            // that full name first. Only if no member matches, split at the
            // last '/' and treat the last part as a column of a 2-D member.
            if let Some(member) = find_npz_member_opt(members, name) {
                Ok((member, 0))
            } else if let Some((stem, col)) = name.rsplit_once('/') {
                let member =
                    find_npz_member(members, stem).map_err(|_| ImportError::UnknownChannel {
                        channel: name.to_string(),
                    })?;
                let col: u64 = col.parse().map_err(|_| ImportError::UnknownChannel {
                    channel: name.to_string(),
                })?;
                Ok((member, col))
            } else {
                Err(ImportError::UnknownChannel {
                    channel: name.to_string(),
                })
            }
        }
    }
}

fn find_npz_member_opt<'a>(members: &'a [ZipMember], stem: &str) -> Option<&'a ZipMember> {
    let with_ext = format!("{stem}.npy");
    members
        .iter()
        .find(|m| m.name == stem || m.name == with_ext)
}

fn find_npz_member<'a>(members: &'a [ZipMember], stem: &str) -> Result<&'a ZipMember, ImportError> {
    find_npz_member_opt(members, stem).ok_or(ImportError::UnknownChannel {
        channel: stem.to_string(),
    })
}

fn refuse_duplicate_npz_name(
    seen: &mut BTreeSet<String>,
    name: Option<&str>,
) -> Result<(), ImportError> {
    let Some(name) = name else {
        return Ok(());
    };
    if !seen.insert(name.to_string()) {
        return Err(ImportError::Malformed {
            reason: format!("npz channel name '{name}' is listed twice"),
        });
    }
    Ok(())
}

fn npy_file_len(header: &NpyHeader) -> Result<u64, ImportError> {
    (header.data_offset as u64)
        .checked_add(header.payload_bytes()?)
        .ok_or(ImportError::Malformed {
            reason: "npy size overflows".into(),
        })
}

fn check_cap(requested: u64, allowed: u64) -> Result<(), ImportError> {
    if requested > allowed {
        Err(ImportError::OverLimit { requested, allowed })
    } else {
        Ok(())
    }
}

fn check_rate_options(options: &DecodeOptions) -> Result<(), ImportError> {
    if options.sample_rate_hz.is_some() && options.sample_interval_s.is_some() {
        return Err(ImportError::Malformed {
            reason: "sample rate and sample interval cannot both be supplied".into(),
        });
    }
    Ok(())
}

type OptionalRate = (Option<f64>, Option<RateOrigin>, Option<String>);

fn optional_user_rate(options: &DecodeOptions, needed: &str) -> Result<OptionalRate, ImportError> {
    if options.sample_rate_hz.is_none() && options.sample_interval_s.is_none() {
        return Ok((None, None, Some(needed.to_string())));
    }
    let (rate, origin) = require_user_rate(options, needed)?;
    Ok((Some(rate), Some(origin), None))
}

fn require_user_rate(
    options: &DecodeOptions,
    needed: &str,
) -> Result<(f64, RateOrigin), ImportError> {
    if let Some(rate) = options.sample_rate_hz {
        if rate.is_finite() && rate > 0.0 {
            return Ok((rate, RateOrigin::User));
        }
        return Err(ImportError::MissingSampleRate {
            needed: "sample rate must be a finite number greater than 0".into(),
        });
    }
    if let Some(interval) = options.sample_interval_s {
        return interval_rate(interval);
    }
    Err(ImportError::MissingSampleRate {
        needed: needed.to_string(),
    })
}

fn missing_rate_needed(format: SourceFormat, options: &DecodeOptions) -> String {
    if options.sample_rate_hz.is_some() {
        return "sample rate must be a finite number greater than 0".into();
    }
    if options.sample_interval_s.is_some() {
        return "sample interval must be a finite number greater than 0".into();
    }
    match format {
        SourceFormat::Npy => "this .npy file does not store a sample rate".into(),
        SourceFormat::Npz => "this .npz file does not store a sample rate".into(),
        SourceFormat::Csv | SourceFormat::Tsv => {
            "CSV/TSV needs a sample rate, a sample interval, or a time column of timestamps in seconds"
                .into()
        }
        SourceFormat::Wav => "the WAV fmt chunk stores a sample rate of 0".into(),
        SourceFormat::Hdf5 => "HDF5 is out of scope".into(),
    }
}

fn interval_rate(interval: f64) -> Result<(f64, RateOrigin), ImportError> {
    if interval.is_finite() && interval > 0.0 {
        let rate = 1.0 / interval;
        if rate.is_finite() {
            return Ok((rate, RateOrigin::Interval));
        }
        return Err(ImportError::MissingSampleRate {
            needed: "sample interval is too small to give a finite sample rate".into(),
        });
    }
    Err(ImportError::MissingSampleRate {
        needed: "sample interval must be a finite number greater than 0".into(),
    })
}

fn optional_table_rate(
    table: &Table,
    time_index: Option<usize>,
    options: &DecodeOptions,
) -> Result<OptionalRate, ImportError> {
    match table_rate(table, time_index, options) {
        Ok((rate, origin)) => Ok((Some(rate), Some(origin), None)),
        Err(ImportError::MissingSampleRate { needed })
            if options.sample_rate_hz.is_none() && options.sample_interval_s.is_none() =>
        {
            Ok((None, None, Some(needed)))
        }
        Err(err) => Err(err),
    }
}

fn table_rate(
    table: &Table,
    time_index: Option<usize>,
    options: &DecodeOptions,
) -> Result<(f64, RateOrigin), ImportError> {
    if let Some(rate) = options.sample_rate_hz {
        if rate.is_finite() && rate > 0.0 {
            return Ok((rate, RateOrigin::User));
        }
        return Err(ImportError::MissingSampleRate {
            needed: "sample rate must be a finite number greater than 0".into(),
        });
    }
    if let Some(interval) = options.sample_interval_s {
        return interval_rate(interval);
    }
    let Some(index) = time_index else {
        return Err(ImportError::MissingSampleRate {
            needed: "CSV/TSV needs a sample rate, a sample interval, or a time column of timestamps in seconds"
                .into(),
        });
    };
    let times = &table.columns[index];
    if times.len() < 2 {
        return Err(ImportError::MissingSampleRate {
            needed: "a time column needs at least two timestamps to give a sample rate".into(),
        });
    }
    let mut dts = Vec::with_capacity(times.len() - 1);
    for i in 1..times.len() {
        dts.push(times[i] - times[i - 1]);
    }
    let median = {
        let mut copy = dts.clone();
        copy.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = copy.len();
        if n % 2 == 1 {
            copy[n / 2]
        } else {
            0.5 * (copy[n / 2 - 1] + copy[n / 2])
        }
    };
    if !median.is_finite() || median <= 0.0 {
        return Err(ImportError::MissingSampleRate {
            needed: "timestamps must increase so a sample rate can be read from the time column"
                .into(),
        });
    }
    let max_abs = times.iter().fold(0.0_f64, |acc, t| acc.max(t.abs()));
    let tol = timestamp_tolerance(median, max_abs);
    if dts.iter().any(|dt| (dt - median).abs() > tol) {
        return Err(ImportError::MissingSampleRate {
            needed: "timestamps are not uniform; supply a sample rate".into(),
        });
    }
    let span = times[times.len() - 1] - times[0];
    if !span.is_finite() || span <= 0.0 {
        return Err(ImportError::MissingSampleRate {
            needed: "timestamps must increase so a sample rate can be read from the time column"
                .into(),
        });
    }
    Ok(((times.len() as f64 - 1.0) / span, RateOrigin::Timestamps))
}

/// Rate from a uniform time column, including the stored float64 rounding.
pub fn rate_from_timestamps(times: &[f64]) -> Result<f64, ImportError> {
    let table = Table {
        columns: vec![times.to_vec()],
        names: vec!["t".into()],
    };
    table_rate(
        &table,
        Some(0),
        &DecodeOptions {
            sample_rate_hz: None,
            sample_interval_s: None,
            time_column: Some("t".into()),
            csv_header: CsvHeader::Detect,
        },
    )
    .map(|(rate, _)| rate)
}

/// Uniformity slack: absolute, relative to the median interval, and twice
/// the float64 spacing at the largest timestamp magnitude.
pub fn timestamp_tolerance(median_dt: f64, max_abs_t: f64) -> f64 {
    TIME_ABS_TOLERANCE + TIME_REL_TOLERANCE * median_dt.abs() + TIME_ULP_FACTOR * ulp(max_abs_t)
}

fn ulp(value: f64) -> f64 {
    let value = value.abs();
    if !value.is_finite() {
        return f64::INFINITY;
    }
    if value == 0.0 {
        return f64::from_bits(1);
    }
    let bits = value.to_bits();
    f64::from_bits(bits + 1) - value
}

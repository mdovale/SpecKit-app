//! Findings reported after decoding. The host never repairs them.
//!
//! Timestamp uniformity: two consecutive intervals count as equal when
//! `|dt_i - median(dt)|` is at most
//! `TIME_ABS_TOLERANCE + TIME_REL_TOLERANCE * |median(dt)| + 2 * ulp(max |t|)`.
//! `TIME_ABS_TOLERANCE` is `1e-12` in the timestamp unit. `TIME_REL_TOLERANCE`
//! is `1e-9`. The last term is twice the float64 spacing at the largest
//! timestamp magnitude, so Unix times near `1.7e9` are not rejected for
//! rounding of about `2.4e-7` seconds.
//!
//! A gap is a consecutive timestamp interval strictly larger than
//! `1.5 * median(dt)` and also outside the uniformity tolerance.
//!
//! Clipping: a run of two or more consecutive samples equal to an extreme
//! value. For integer channels the extremes are the dtype minimum and
//! maximum. For float channels the extremes are the minimum and maximum
//! finite values of that channel, and a clip is reported only when the
//! channel has more than one distinct finite value. One finding is returned
//! per channel and extreme, with the run count, the first index and the
//! longest run.

use crate::import::{Finding, timestamp_tolerance};

pub fn scan_values(
    channel: Option<&str>,
    values: &[f64],
    integer_extremes: Option<(f64, f64)>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    findings.extend(nan_inf(channel, values));
    findings.extend(clipping(channel, values, integer_extremes));
    findings
}

pub fn scan_timestamps(channel: Option<&str>, times: &[f64]) -> Vec<Finding> {
    let mut findings = scan_values(channel, times, None);
    if times.len() < 2 {
        return findings;
    }
    let mut dts = Vec::with_capacity(times.len() - 1);
    for i in 1..times.len() {
        dts.push(times[i] - times[i - 1]);
    }
    let median = median_copy(&dts);
    let max_abs = times.iter().fold(0.0_f64, |acc, t| acc.max(t.abs()));
    let tol = timestamp_tolerance(median, max_abs);
    let mut gap_count = 0_u64;
    let mut first_gap = None;
    let mut nonuniform_count = 0_u64;
    let mut first_nonuniform = None;
    for (i, dt) in dts.iter().enumerate() {
        let index = (i + 1) as u64;
        let delta = (dt - median).abs();
        if *dt > 1.5 * median && delta > tol {
            gap_count += 1;
            if first_gap.is_none() {
                first_gap = Some(index);
            }
        } else if delta > tol {
            nonuniform_count += 1;
            if first_nonuniform.is_none() {
                first_nonuniform = Some(index);
            }
        }
    }
    if let Some(first_index) = first_gap {
        findings.push(Finding::Gaps {
            channel: channel.map(str::to_string),
            count: gap_count,
            first_index,
        });
    }
    if let Some(first_index) = first_nonuniform {
        findings.push(Finding::NonUniformTimestamps {
            channel: channel.map(str::to_string),
            count: nonuniform_count,
            first_index,
            abs_tolerance: crate::import::TIME_ABS_TOLERANCE,
            rel_tolerance: crate::import::TIME_REL_TOLERANCE,
        });
    }
    findings
}

fn nan_inf(channel: Option<&str>, values: &[f64]) -> Vec<Finding> {
    let mut nan_count = 0_u64;
    let mut first_nan = None;
    let mut inf_count = 0_u64;
    let mut first_inf = None;
    for (i, value) in values.iter().enumerate() {
        if value.is_nan() {
            nan_count += 1;
            if first_nan.is_none() {
                first_nan = Some(i as u64);
            }
        } else if value.is_infinite() {
            inf_count += 1;
            if first_inf.is_none() {
                first_inf = Some(i as u64);
            }
        }
    }
    let mut findings = Vec::new();
    if let Some(first_index) = first_nan {
        findings.push(Finding::NaN {
            channel: channel.map(str::to_string),
            count: nan_count,
            first_index,
        });
    }
    if let Some(first_index) = first_inf {
        findings.push(Finding::Infinity {
            channel: channel.map(str::to_string),
            count: inf_count,
            first_index,
        });
    }
    findings
}

fn clipping(
    channel: Option<&str>,
    values: &[f64],
    integer_extremes: Option<(f64, f64)>,
) -> Vec<Finding> {
    let (min_ext, max_ext) = if let Some((lo, hi)) = integer_extremes {
        (lo, hi)
    } else {
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        let mut distinct = false;
        let mut seen = None;
        for value in values {
            if !value.is_finite() {
                continue;
            }
            if *value < min_v {
                min_v = *value;
            }
            if *value > max_v {
                max_v = *value;
            }
            match seen {
                None => seen = Some(*value),
                Some(first) if first != *value => distinct = true,
                _ => {}
            }
        }
        if !distinct || !min_v.is_finite() {
            return Vec::new();
        }
        (min_v, max_v)
    };
    let mut findings = Vec::new();
    if let Some(finding) = summarize_runs(channel, values, min_ext, "minimum") {
        findings.push(finding);
    }
    if max_ext != min_ext
        && let Some(finding) = summarize_runs(channel, values, max_ext, "maximum")
    {
        findings.push(finding);
    }
    findings
}

fn summarize_runs(
    channel: Option<&str>,
    values: &[f64],
    extreme: f64,
    label: &str,
) -> Option<Finding> {
    let mut run_start = None;
    let mut run_len = 0_u64;
    let mut run_count = 0_u64;
    let mut first_index = None;
    let mut longest_run = 0_u64;
    let flush = |run_start: &mut Option<u64>,
                 run_len: &mut u64,
                 run_count: &mut u64,
                 first_index: &mut Option<u64>,
                 longest_run: &mut u64| {
        if *run_len >= 2 {
            *run_count += 1;
            if first_index.is_none() {
                *first_index = *run_start;
            }
            if *run_len > *longest_run {
                *longest_run = *run_len;
            }
        }
        *run_start = None;
        *run_len = 0;
    };
    for (i, value) in values.iter().enumerate() {
        if value.is_finite() && *value == extreme {
            if run_start.is_none() {
                run_start = Some(i as u64);
            }
            run_len += 1;
        } else {
            flush(
                &mut run_start,
                &mut run_len,
                &mut run_count,
                &mut first_index,
                &mut longest_run,
            );
        }
    }
    flush(
        &mut run_start,
        &mut run_len,
        &mut run_count,
        &mut first_index,
        &mut longest_run,
    );
    first_index.map(|first_index| Finding::Clipping {
        channel: channel.map(str::to_string),
        extreme: label.to_string(),
        first_index,
        run_count,
        longest_run,
    })
}

fn median_copy(values: &[f64]) -> f64 {
    let mut copy = values.to_vec();
    copy.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = copy.len();
    if n % 2 == 1 {
        copy[n / 2]
    } else {
        0.5 * (copy[n / 2 - 1] + copy[n / 2])
    }
}

pub fn integer_extremes(kind: crate::npy::ScalarKind) -> Option<(f64, f64)> {
    use crate::npy::ScalarKind::*;
    match kind {
        I8 => Some((f64::from(i8::MIN), f64::from(i8::MAX))),
        I16 => Some((f64::from(i16::MIN), f64::from(i16::MAX))),
        I32 => Some((f64::from(i32::MIN), f64::from(i32::MAX))),
        I64 => None, // large i64 values may be inexact; clipping uses observed floats after decode
        U8 => Some((0.0, f64::from(u8::MAX))),
        U16 => Some((0.0, f64::from(u16::MAX))),
        U32 => Some((0.0, f64::from(u32::MAX))),
        U64 => None,
        F4 | F8 => None,
    }
}

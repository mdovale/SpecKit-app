//! Default ASD page: 246 x 180 pt, log axes, no legend.
//!
//! Axis ranges come from the accepted arrays. SpecKit still supplies every
//! spectral value. The caption names the band and the one-average circles.

use speckit_format::Arrays;
use speckit_format::layout::{
    Axis, Band, FigureLayout, FontRef, Mark, Rect, Scale, Series, Stroke, TextBlock, TextStyle,
};
use speckit_format::session::{Uncertainty, UncertaintyKind};
use speckit_render::{DEFAULT_FONT_SHA256, RENDERER_VERSION};

const INK: [u8; 4] = [20, 20, 20, 255];
const LINE: [u8; 4] = [0, 90, 160, 255];
const BAND: [u8; 4] = [0, 90, 160, 50];
const MARK: [u8; 4] = [180, 60, 20, 255];
const GRID: [u8; 4] = [210, 210, 210, 255];

/// Why a default page could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageError {
    pub message: String,
}

/// Build the default layout from the drawn arrays and the recorded unit.
pub fn default_layout(
    arrays: &Arrays,
    unit: &str,
    uncertainty: &Uncertainty,
    n_samples: u64,
    clipped_lower: bool,
    engine_label: &str,
) -> Result<FigureLayout, PageError> {
    let f = arrays.get("f").ok_or_else(|| missing("f"))?;
    let asd = arrays.get("asd").ok_or_else(|| missing("asd"))?;
    let lower = arrays
        .get("band_lower")
        .ok_or_else(|| missing("band_lower"))?;
    let upper = arrays
        .get("band_upper")
        .ok_or_else(|| missing("band_upper"))?;
    let (x_min, x_max) = log_limits(f.iter().copied()).ok_or_else(|| PageError {
        message: "the frequency array has no positive finite value, so a log axis cannot be drawn"
            .into(),
    })?;
    let y_values = asd
        .iter()
        .copied()
        .chain(lower.iter().copied().filter(|v| *v > 0.0))
        .chain(upper.iter().copied());
    let (y_min, y_max) = log_limits(y_values).ok_or_else(|| PageError {
        message: "the ASD array has no positive finite value, so a log axis cannot be drawn".into(),
    })?;
    let title_style = TextStyle {
        font_id: "body".into(),
        size_pt: 8.0,
        color: INK,
    };
    let tick_style = TextStyle {
        font_id: "body".into(),
        size_pt: 7.0,
        color: INK,
    };
    let caption_style = TextStyle {
        font_id: "body".into(),
        size_pt: 6.0,
        color: INK,
    };
    Ok(FigureLayout {
        renderer_version: RENDERER_VERSION.into(),
        width_pt: 246.0,
        height_pt: 180.0,
        background: [255, 255, 255, 255],
        fonts: vec![FontRef {
            id: "body".into(),
            family: "DejaVu Sans".into(),
            sha256: DEFAULT_FONT_SHA256.into(),
        }],
        plot: Rect {
            x: 50.0,
            y: 12.0,
            width: 186.0,
            height: 112.0,
        },
        x: Axis {
            scale: Scale::Log,
            min: x_min,
            max: x_max,
            title: "Frequency (Hz)".into(),
            title_style: title_style.clone(),
            tick_style: tick_style.clone(),
        },
        y: Axis {
            scale: Scale::Log,
            min: y_min,
            max: y_max,
            title: asd_title(unit),
            title_style,
            tick_style,
        },
        frame_width_pt: 0.7,
        grid: Some(Stroke {
            color: GRID,
            width_pt: 0.4,
            dash_pt: vec![],
        }),
        series: vec![Series {
            label: "ASD".into(),
            x: "f".into(),
            y: "asd".into(),
            line: Stroke {
                color: LINE,
                width_pt: 0.9,
                dash_pt: vec![],
            },
            band: Some(Band {
                label: band_label(uncertainty),
                lower: "band_lower".into(),
                upper: "band_upper".into(),
                fill: BAND,
            }),
            mark: Some(Mark {
                label: "one average".into(),
                mask: "one_average".into(),
                radius_pt: 2.2,
                stroke: Stroke {
                    color: MARK,
                    width_pt: 0.7,
                    dash_pt: vec![],
                },
            }),
        }],
        legend: None,
        texts: vec![TextBlock {
            x: 50.0,
            y: 158.0,
            line_height_pt: 8.0,
            text: caption(n_samples, uncertainty, clipped_lower, engine_label),
            style: caption_style,
        }],
    })
}

pub fn asd_title(unit: &str) -> String {
    if unit.is_empty() {
        "ASD (unit not given)".into()
    } else {
        format!("ASD ({unit}/√Hz)")
    }
}

pub fn band_label(uncertainty: &Uncertainty) -> String {
    format!("±{}σ", uncertainty.sigma)
}

pub fn asd_unit(unit: &str) -> String {
    if unit.is_empty() {
        "unit not given".into()
    } else {
        format!("{unit}/√Hz")
    }
}

fn caption(
    n_samples: u64,
    uncertainty: &Uncertainty,
    clipped_lower: bool,
    engine_label: &str,
) -> String {
    let kind = match uncertainty.kind {
        UncertaintyKind::Analytic => "analytic",
        UncertaintyKind::Empirical => "empirical",
    };
    let mut text = format!(
        "ASD from {n_samples} samples. Engine: {engine_label}.\nBand: ±{} sigma, {kind}. Circles: one average.",
        uncertainty.sigma
    );
    if clipped_lower {
        text.push_str("\nA nonpositive lower band edge was drawn at the axis edge.");
    }
    text
}

fn log_limits(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    let mut min = f64::INFINITY;
    let mut max = 0.0_f64;
    let mut any = false;
    for value in values {
        if value.is_finite() && value > 0.0 {
            any = true;
            if value < min {
                min = value;
            }
            if value > max {
                max = value;
            }
        }
    }
    if !any {
        return None;
    }
    if min == max {
        min /= 2.0;
        max *= 2.0;
        if !(min.is_finite() && min > 0.0 && max.is_finite() && max > min) {
            return None;
        }
        return Some((min, max));
    }
    let log_min = min.log10();
    let log_max = max.log10();
    let pad = ((log_max - log_min) * 0.05).max(0.02);
    let lo = 10f64.powf(log_min - pad);
    let hi = 10f64.powf(log_max + pad);
    if lo.is_finite() && lo > 0.0 && hi.is_finite() && hi > lo {
        Some((lo, hi))
    } else {
        Some((min, max))
    }
}

fn missing(name: &str) -> PageError {
    PageError {
        message: format!("the result is missing array '{name}'"),
    }
}

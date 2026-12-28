//! Tick locations and labels for linear and logarithmic axes.

use speckit_format::layout::Scale;

/// One tick on an axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub value: f64,
    pub major: bool,
    /// Decade labels are drawn as 10 with a superscript exponent.
    pub decade_exponent: Option<i32>,
    /// Short log labels are drawn as a mantissa, `×10`, and a superscript exponent.
    pub times_ten_exponent: Option<i32>,
    /// Mantissa drawn before `×10` when `times_ten_exponent` is set.
    pub mantissa: String,
    pub label: String,
}

/// Tick locations and the labels that will be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisTicks {
    pub ticks: Vec<Tick>,
    /// Tick step when the ticks are evenly spaced in value, else 0.
    pub step: f64,
    /// Common power of ten for linear labels, if used.
    pub scale_exponent: Option<i32>,
    /// Offset label such as `×10^-10`, if used.
    pub offset_label: Option<String>,
}

/// Tick values and labels for one axis range.
pub fn axis_ticks(scale: Scale, min: f64, max: f64) -> AxisTicks {
    match scale {
        Scale::Linear => linear_ticks(min, max),
        Scale::Log => log_ticks(min, max),
    }
}

fn linear_ticks(min: f64, max: f64) -> AxisTicks {
    let span = max - min;
    let raw = span / 5.0;
    let step = nice_step(raw);
    let mut ticks = Vec::new();
    let first = first_index(min, step);
    // Guard against a rounding loop that never advances.
    for index in first..first.saturating_add(64) {
        let value = index as f64 * step;
        if value > max + step * 1e-9 {
            break;
        }
        if value >= min - step * 1e-9 {
            ticks.push(Tick {
                value,
                major: true,
                decade_exponent: None,
                times_ten_exponent: None,
                mantissa: String::new(),
                label: String::new(),
            });
        }
    }

    let mag = min.abs().max(max.abs());
    let use_scale = mag > 0.0 && (mag < 1.0e-3 || mag >= 1.0e4);
    let scale_exponent = if use_scale {
        Some(step.abs().log10().floor() as i32)
    } else {
        None
    };
    let label_step = match scale_exponent {
        Some(exponent) => step / 10f64.powi(exponent),
        None => step,
    };
    for tick in &mut ticks {
        let shown = match scale_exponent {
            Some(exponent) => tick.value / 10f64.powi(exponent),
            None => tick.value,
        };
        tick.label = format_linear(shown, label_step);
    }
    let offset_label = scale_exponent.map(|exponent| format!("\u{00d7}10^{exponent}"));
    AxisTicks {
        ticks,
        step,
        scale_exponent,
        offset_label,
    }
}

fn first_index(min: f64, step: f64) -> i64 {
    let mut index = (min / step).ceil() as i64;
    while (index as f64) * step < min - step * 1e-9 {
        index += 1;
    }
    while index > i64::MIN + 1 && ((index - 1) as f64) * step >= min - step * 1e-9 {
        index -= 1;
    }
    index
}

fn nice_step(raw: f64) -> f64 {
    let exponent = raw.abs().log10().floor();
    let fraction = raw / 10f64.powf(exponent);
    let nice = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * 10f64.powf(exponent)
}

fn format_linear(value: f64, step: f64) -> String {
    if value == 0.0 || value.abs() <= step.abs() * 1e-12 {
        return "0".to_string();
    }
    let decimals = if step >= 1.0 {
        0
    } else if step > 0.0 {
        (-step.log10().floor() as i32).max(0) as usize
    } else {
        0
    };
    let text = format!("{value:.decimals$}");
    if is_negative_zero(&text) {
        "0".to_string()
    } else {
        text
    }
}

fn is_negative_zero(text: &str) -> bool {
    let trimmed = text.trim_start_matches('-');
    text.starts_with('-') && trimmed.chars().all(|c| c == '0' || c == '.')
}

fn log_ticks(min: f64, max: f64) -> AxisTicks {
    let mut ticks = Vec::new();
    let first = min.log10().floor() as i32 - 1;
    let last = max.log10().ceil() as i32 + 1;
    for exponent in first..=last {
        let decade = 10f64.powi(exponent);
        if decade >= min && decade <= max {
            ticks.push(Tick {
                value: decade,
                major: true,
                decade_exponent: Some(exponent),
                times_ten_exponent: None,
                mantissa: String::new(),
                label: format!("10^{exponent}"),
            });
        }
        for mantissa in 2..10 {
            let value = f64::from(mantissa) * decade;
            if value >= min && value <= max {
                ticks.push(Tick {
                    value,
                    major: false,
                    decade_exponent: None,
                    times_ten_exponent: None,
                    mantissa: String::new(),
                    label: String::new(),
                });
            }
        }
    }
    ticks.sort_by(|a, b| {
        a.value
            .partial_cmp(&b.value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if labeled_count(&ticks) < 2 {
        // A short log range may contain no decade. Label 2 and 5 times each decade.
        label_mantissas(&mut ticks, &[2, 5]);
    }
    if labeled_count(&ticks) < 2 {
        label_mantissas(&mut ticks, &[2, 3, 4, 5, 6, 7, 8, 9]);
    }
    if labeled_count(&ticks) < 2 {
        // The range holds fewer than two whole multiples of a decade, such as
        // 3.1 to 3.9. Evenly spaced values are placed on the log axis instead.
        return linear_ticks(min, max);
    }
    AxisTicks {
        ticks,
        step: 0.0,
        scale_exponent: None,
        offset_label: None,
    }
}

fn labeled_count(ticks: &[Tick]) -> usize {
    ticks.iter().filter(|tick| !tick.label.is_empty()).count()
}

/// Label the unlabeled ticks that are one of `mantissas` times a power of ten.
fn label_mantissas(ticks: &mut [Tick], mantissas: &[i32]) {
    for tick in ticks.iter_mut().filter(|tick| tick.label.is_empty()) {
        let exponent = tick.value.log10().floor() as i32;
        let mantissa = tick.value / 10f64.powi(exponent);
        let whole = mantissa.round();
        if (mantissa - whole).abs() < 1e-9 && mantissas.contains(&(whole as i32)) {
            tick.major = true;
            tick.times_ten_exponent = Some(exponent);
            tick.mantissa = format!("{whole}");
            tick.label = format!("{whole}\u{00d7}10^{exponent}");
        }
    }
}

/// Map a data value onto a page interval. `None` means the value cannot be drawn.
pub fn map_value(scale: Scale, min: f64, max: f64, value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    match scale {
        Scale::Linear => Some((value - min) / (max - min)),
        Scale::Log => {
            if value <= 0.0 {
                None
            } else {
                Some((value.log10() - min.log10()) / (max.log10() - min.log10()))
            }
        }
    }
}

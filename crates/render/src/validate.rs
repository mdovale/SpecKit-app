//! Layout and array checks. Each failure names the field or the array.

use speckit_format::Arrays;
use speckit_format::layout::{Axis, FigureLayout, Scale, TextStyle};

use crate::error::RenderError;
use crate::font::FontBytes;

pub fn validate(
    layout: &FigureLayout,
    arrays: &Arrays,
    fonts: &FontBytes,
) -> Result<(), RenderError> {
    finite_positive("width_pt", layout.width_pt)?;
    finite_positive("height_pt", layout.height_pt)?;
    finite("frame_width_pt", layout.frame_width_pt)?;
    if layout.frame_width_pt < 0.0 {
        return Err(invalid("frame_width_pt", "must be >= 0"));
    }
    finite_rect("plot", layout.plot)?;
    if layout.plot.width <= 0.0 || layout.plot.height <= 0.0 {
        return Err(invalid("plot", "width and height must be positive"));
    }
    validate_axis("x", &layout.x)?;
    validate_axis("y", &layout.y)?;
    if layout.fonts.is_empty() {
        return Err(invalid("fonts", "at least one font is required"));
    }
    for (index, font) in layout.fonts.iter().enumerate() {
        if font.id.is_empty() {
            return Err(invalid(&format!("fonts[{index}].id"), "must not be empty"));
        }
        if font.sha256.len() != 64 || !font.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid(
                &format!("fonts[{index}].sha256"),
                "must be 64 hexadecimal characters",
            ));
        }
        if !fonts.contains_key(&font.id) {
            return Err(RenderError::MissingFont {
                id: font.id.clone(),
            });
        }
    }
    validate_style("x.title_style", &layout.x.title_style, layout)?;
    validate_style("x.tick_style", &layout.x.tick_style, layout)?;
    validate_style("y.title_style", &layout.y.title_style, layout)?;
    validate_style("y.tick_style", &layout.y.tick_style, layout)?;
    if let Some(grid) = &layout.grid {
        validate_stroke("grid", grid)?;
    }
    for (index, series) in layout.series.iter().enumerate() {
        validate_stroke(&format!("series[{index}].line"), &series.line)?;
        let x = array(arrays, &series.x)?;
        let y = array(arrays, &series.y)?;
        same_len(&series.x, x.len(), &series.y, y.len())?;
        if let Some(band) = &series.band {
            let lower = array(arrays, &band.lower)?;
            let upper = array(arrays, &band.upper)?;
            same_len(&series.x, x.len(), &band.lower, lower.len())?;
            same_len(&series.x, x.len(), &band.upper, upper.len())?;
        }
        if let Some(mark) = &series.mark {
            let mask = array(arrays, &mark.mask)?;
            same_len(&series.x, x.len(), &mark.mask, mask.len())?;
            finite_positive(&format!("series[{index}].mark.radius_pt"), mark.radius_pt)?;
            validate_stroke(&format!("series[{index}].mark.stroke"), &mark.stroke)?;
        }
    }
    if let Some(legend) = &layout.legend {
        finite("legend.x", legend.x)?;
        finite("legend.y", legend.y)?;
        validate_style("legend.style", &legend.style, layout)?;
    }
    for (index, text) in layout.texts.iter().enumerate() {
        finite(&format!("texts[{index}].x"), text.x)?;
        finite(&format!("texts[{index}].y"), text.y)?;
        finite_positive(
            &format!("texts[{index}].line_height_pt"),
            text.line_height_pt,
        )?;
        validate_style(&format!("texts[{index}].style"), &text.style, layout)?;
    }
    Ok(())
}

fn validate_axis(name: &str, axis: &Axis) -> Result<(), RenderError> {
    finite(&format!("{name}.min"), axis.min)?;
    finite(&format!("{name}.max"), axis.max)?;
    if axis.min >= axis.max {
        return Err(invalid(&format!("{name}.min"), "must be less than max"));
    }
    if axis.scale == Scale::Log && axis.min <= 0.0 {
        return Err(invalid(
            &format!("{name}.min"),
            "log axis minimum must be greater than 0",
        ));
    }
    Ok(())
}

fn validate_style(
    field: &str,
    style: &TextStyle,
    layout: &FigureLayout,
) -> Result<(), RenderError> {
    finite_positive(&format!("{field}.size_pt"), style.size_pt)?;
    if !layout.fonts.iter().any(|font| font.id == style.font_id) {
        return Err(invalid(
            &format!("{field}.font_id"),
            &format!("unknown font id '{}'", style.font_id),
        ));
    }
    Ok(())
}

fn validate_stroke(
    field: &str,
    stroke: &speckit_format::layout::Stroke,
) -> Result<(), RenderError> {
    finite_positive(&format!("{field}.width_pt"), stroke.width_pt)?;
    for (index, dash) in stroke.dash_pt.iter().enumerate() {
        finite(&format!("{field}.dash_pt[{index}]"), *dash)?;
        if *dash < 0.0 {
            return Err(invalid(
                &format!("{field}.dash_pt[{index}]"),
                "must be >= 0",
            ));
        }
    }
    if !stroke.dash_pt.is_empty() && stroke.dash_pt.iter().all(|dash| *dash == 0.0) {
        return Err(invalid(
            &format!("{field}.dash_pt"),
            "dash lengths must not all be zero",
        ));
    }
    Ok(())
}

fn array<'a>(arrays: &'a Arrays, name: &str) -> Result<&'a [f64], RenderError> {
    arrays
        .get(name)
        .map(Vec::as_slice)
        .ok_or_else(|| RenderError::UnknownArray {
            name: name.to_string(),
        })
}

fn same_len(left: &str, left_len: usize, right: &str, right_len: usize) -> Result<(), RenderError> {
    if left_len != right_len {
        Err(RenderError::ArrayLengthMismatch {
            left: left.to_string(),
            left_len,
            right: right.to_string(),
            right_len,
        })
    } else {
        Ok(())
    }
}

fn finite(field: &str, value: f64) -> Result<(), RenderError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(invalid(field, "must be finite"))
    }
}

fn finite_positive(field: &str, value: f64) -> Result<(), RenderError> {
    finite(field, value)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(invalid(field, "must be positive"))
    }
}

fn finite_rect(field: &str, rect: speckit_format::layout::Rect) -> Result<(), RenderError> {
    finite(&format!("{field}.x"), rect.x)?;
    finite(&format!("{field}.y"), rect.y)?;
    finite(&format!("{field}.width"), rect.width)?;
    finite(&format!("{field}.height"), rect.height)?;
    Ok(())
}

fn invalid(field: &str, reason: &str) -> RenderError {
    RenderError::InvalidLayout {
        field: field.to_string(),
        reason: reason.to_string(),
    }
}

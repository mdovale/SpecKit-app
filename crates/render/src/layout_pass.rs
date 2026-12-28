//! One layout pass: map arrays and text onto a display list in page points.
//!
//! The layout type has no frame, tick or legend-border color. Ticks and the
//! frame use the axis tick color. The legend border uses the legend text color.

use std::collections::BTreeMap;

use speckit_format::Arrays;
use speckit_format::layout::{FigureLayout, Scale, Series, Stroke, TextStyle};

use crate::display::{DisplayList, DrawOp};
use crate::error::RenderError;
use crate::font::{LoadedFont, outline_text, text_width};
use crate::geom::{FillRule, PathVerb, Rect, StrokeStyle, circle_verbs, rect_verbs};
use crate::ticks::{AxisTicks, Tick, axis_ticks, map_value};

/// Bin indices the interface may need to mention.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderReport {
    /// Lower band edge was nonpositive on a log axis and was drawn at the axis minimum.
    pub clipped_lower_band: Vec<BinNote>,
    /// A NaN or an infinity broke a line or a band at this bin.
    pub nonfinite_breaks: Vec<BinNote>,
    /// A nonpositive value on a log axis broke a line at this bin.
    pub nonpositive_log: Vec<BinNote>,
    /// Text whose ink box leaves the page. The renderer does not move or shrink it.
    pub text_overhang: Vec<TextOverhang>,
}

/// How far one text item's ink box extends past the page, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct TextOverhang {
    pub name: String,
    pub left_pt: f64,
    pub right_pt: f64,
    pub top_pt: f64,
    pub bottom_pt: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinNote {
    pub array: String,
    pub index: usize,
}

const TICK_MAJOR_PT: f64 = 3.5;
const TICK_MINOR_PT: f64 = 2.0;
const LABEL_GAP_PT: f64 = 2.0;
const TITLE_GAP_PT: f64 = 3.0;
const LEGEND_PAD_PT: f64 = 4.0;
const LEGEND_SAMPLE_PT: f64 = 16.0;
const LEGEND_GAP_PT: f64 = 4.0;
const SUPER_SCALE: f64 = 0.65;
const SUPER_RISE: f64 = 0.45;
const LABEL_OVERLAP_GAP_PT: f64 = 1.0;

struct BandSample {
    x: f64,
    lower: f64,
    upper: f64,
    index: usize,
}

pub fn build_display_list(
    layout: &FigureLayout,
    arrays: &Arrays,
    fonts: &BTreeMap<String, LoadedFont>,
) -> Result<(DisplayList, RenderReport), RenderError> {
    let mut ops = Vec::new();
    let mut report = RenderReport::default();
    let plot = Rect::from_layout(layout.plot);

    ops.push(DrawOp::FillRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: layout.width_pt,
            height: layout.height_pt,
        },
        color: layout.background,
    });

    let mut x_axis = axis_ticks(layout.x.scale, layout.x.min, layout.x.max);
    let mut y_axis = axis_ticks(layout.y.scale, layout.y.min, layout.y.max);
    thin_overlapping_labels(&mut x_axis, layout, fonts, plot, true)?;
    thin_overlapping_labels(&mut y_axis, layout, fonts, plot, false)?;

    if let Some(grid) = &layout.grid {
        draw_grid(&mut ops, plot, layout, &x_axis.ticks, &y_axis.ticks, grid);
    }

    for series in &layout.series {
        draw_series(&mut ops, &mut report, plot, layout, arrays, series)?;
    }

    // The layout has no frame color. The frame uses the x-axis tick color.
    ops.push(DrawOp::StrokePath {
        verbs: rect_verbs(plot),
        stroke: StrokeStyle {
            color: layout.x.tick_style.color,
            width_pt: layout.frame_width_pt.max(0.25),
            dash_pt: Vec::new(),
        },
        clip: None,
    });

    draw_ticks(&mut ops, &mut report, plot, layout, fonts, &x_axis, true)?;
    draw_ticks(&mut ops, &mut report, plot, layout, fonts, &y_axis, false)?;
    draw_axis_titles(&mut ops, &mut report, plot, layout, fonts, &y_axis)?;
    draw_offset_labels(&mut ops, &mut report, plot, layout, fonts, &x_axis, &y_axis)?;

    if let Some(legend) = &layout.legend {
        draw_legend(&mut ops, &mut report, layout, fonts, legend)?;
    }

    for (index, block) in layout.texts.iter().enumerate() {
        draw_text_block(&mut ops, &mut report, fonts, block, index, layout)?;
    }

    Ok((
        DisplayList {
            width_pt: layout.width_pt,
            height_pt: layout.height_pt,
            ops,
        },
        report,
    ))
}

fn draw_grid(
    ops: &mut Vec<DrawOp>,
    plot: Rect,
    layout: &FigureLayout,
    x_ticks: &[Tick],
    y_ticks: &[Tick],
    grid: &Stroke,
) {
    let stroke = stroke_style(grid);
    for tick in x_ticks.iter().filter(|tick| tick.major) {
        if let Some(t) = map_value(layout.x.scale, layout.x.min, layout.x.max, tick.value) {
            let x = plot.x + t * plot.width;
            ops.push(DrawOp::StrokePath {
                verbs: vec![
                    PathVerb::MoveTo { x, y: plot.y },
                    PathVerb::LineTo {
                        x,
                        y: plot.bottom(),
                    },
                ],
                stroke: stroke.clone(),
                clip: Some(plot),
            });
        }
    }
    for tick in y_ticks.iter().filter(|tick| tick.major) {
        if let Some(t) = map_value(layout.y.scale, layout.y.min, layout.y.max, tick.value) {
            let y = plot.bottom() - t * plot.height;
            ops.push(DrawOp::StrokePath {
                verbs: vec![
                    PathVerb::MoveTo { x: plot.x, y },
                    PathVerb::LineTo { x: plot.right(), y },
                ],
                stroke: stroke.clone(),
                clip: Some(plot),
            });
        }
    }
}

fn draw_series(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    plot: Rect,
    layout: &FigureLayout,
    arrays: &Arrays,
    series: &Series,
) -> Result<(), RenderError> {
    let xs = &arrays[&series.x];
    let ys = &arrays[&series.y];

    if let Some(band) = &series.band {
        let lower = &arrays[&band.lower];
        let upper = &arrays[&band.upper];
        let mut segment_lower = Vec::new();
        let mut segment_upper = Vec::new();
        for index in 0..xs.len() {
            match band_point(
                layout,
                BandSample {
                    x: xs[index],
                    lower: lower[index],
                    upper: upper[index],
                    index,
                },
                series,
                band,
                report,
            ) {
                Some((px, py_lo, py_hi)) => {
                    segment_lower.push((px, py_lo));
                    segment_upper.push((px, py_hi));
                }
                None => {
                    flush_band(ops, plot, band.fill, &segment_lower, &segment_upper);
                    segment_lower.clear();
                    segment_upper.clear();
                }
            }
        }
        flush_band(ops, plot, band.fill, &segment_lower, &segment_upper);
    }

    let mut verbs = Vec::new();
    let mut drawing = false;
    for index in 0..xs.len() {
        match curve_point(layout, xs[index], ys[index], index, series, report, true) {
            Some((x, y)) => {
                if drawing {
                    verbs.push(PathVerb::LineTo { x, y });
                } else {
                    verbs.push(PathVerb::MoveTo { x, y });
                    drawing = true;
                }
            }
            None => drawing = false,
        }
    }
    if !verbs.is_empty() {
        ops.push(DrawOp::StrokePath {
            verbs,
            stroke: stroke_style(&series.line),
            clip: Some(plot),
        });
    }

    if let Some(mark) = &series.mark {
        let mask = &arrays[&mark.mask];
        for index in 0..xs.len() {
            if mask[index] == 1.0 {
                if let Some((x, y)) =
                    curve_point(layout, xs[index], ys[index], index, series, report, false)
                {
                    ops.push(DrawOp::StrokePath {
                        verbs: circle_verbs(x, y, mark.radius_pt),
                        stroke: stroke_style(&mark.stroke),
                        clip: Some(plot),
                    });
                }
            } else if mask[index].is_nan() {
                push_note(
                    &mut report.nonfinite_breaks,
                    BinNote {
                        array: mark.mask.clone(),
                        index,
                    },
                );
            }
        }
    }
    Ok(())
}

fn band_point(
    layout: &FigureLayout,
    sample: BandSample,
    series: &Series,
    band: &speckit_format::layout::Band,
    report: &mut RenderReport,
) -> Option<(f64, f64, f64)> {
    let BandSample {
        x,
        lower,
        upper,
        index,
    } = sample;
    if !x.is_finite() || !lower.is_finite() || !upper.is_finite() {
        if !x.is_finite() {
            push_note(
                &mut report.nonfinite_breaks,
                BinNote {
                    array: series.x.clone(),
                    index,
                },
            );
        }
        if !lower.is_finite() {
            push_note(
                &mut report.nonfinite_breaks,
                BinNote {
                    array: band.lower.clone(),
                    index,
                },
            );
        }
        if !upper.is_finite() {
            push_note(
                &mut report.nonfinite_breaks,
                BinNote {
                    array: band.upper.clone(),
                    index,
                },
            );
        }
        return None;
    }
    let mut lower_draw = lower;
    if layout.y.scale == Scale::Log && lower <= 0.0 {
        lower_draw = layout.y.min;
        push_note(
            &mut report.clipped_lower_band,
            BinNote {
                array: band.lower.clone(),
                index,
            },
        );
    }
    if layout.y.scale == Scale::Log && upper <= 0.0 {
        push_note(
            &mut report.nonpositive_log,
            BinNote {
                array: band.upper.clone(),
                index,
            },
        );
        return None;
    }
    if layout.x.scale == Scale::Log && x <= 0.0 {
        push_note(
            &mut report.nonpositive_log,
            BinNote {
                array: series.x.clone(),
                index,
            },
        );
        return None;
    }
    let tx = map_value(layout.x.scale, layout.x.min, layout.x.max, x)?;
    let t_lo = map_value(layout.y.scale, layout.y.min, layout.y.max, lower_draw)?;
    let t_hi = map_value(layout.y.scale, layout.y.min, layout.y.max, upper)?;
    let plot = Rect::from_layout(layout.plot);
    Some((
        plot.x + tx * plot.width,
        plot.bottom() - t_lo * plot.height,
        plot.bottom() - t_hi * plot.height,
    ))
}

fn curve_point(
    layout: &FigureLayout,
    x: f64,
    y: f64,
    index: usize,
    series: &Series,
    report: &mut RenderReport,
    record: bool,
) -> Option<(f64, f64)> {
    if !x.is_finite() || !y.is_finite() {
        if record {
            if !x.is_finite() {
                push_note(
                    &mut report.nonfinite_breaks,
                    BinNote {
                        array: series.x.clone(),
                        index,
                    },
                );
            }
            if !y.is_finite() {
                push_note(
                    &mut report.nonfinite_breaks,
                    BinNote {
                        array: series.y.clone(),
                        index,
                    },
                );
            }
        }
        return None;
    }
    if layout.x.scale == Scale::Log && x <= 0.0 {
        if record {
            push_note(
                &mut report.nonpositive_log,
                BinNote {
                    array: series.x.clone(),
                    index,
                },
            );
        }
        return None;
    }
    if layout.y.scale == Scale::Log && y <= 0.0 {
        if record {
            push_note(
                &mut report.nonpositive_log,
                BinNote {
                    array: series.y.clone(),
                    index,
                },
            );
        }
        return None;
    }
    let tx = map_value(layout.x.scale, layout.x.min, layout.x.max, x)?;
    let ty = map_value(layout.y.scale, layout.y.min, layout.y.max, y)?;
    let plot = Rect::from_layout(layout.plot);
    Some((plot.x + tx * plot.width, plot.bottom() - ty * plot.height))
}

fn push_note(notes: &mut Vec<BinNote>, note: BinNote) {
    if !notes.iter().any(|existing| existing == &note) {
        notes.push(note);
    }
}

fn flush_band(
    ops: &mut Vec<DrawOp>,
    plot: Rect,
    fill: [u8; 4],
    lower: &[(f64, f64)],
    upper: &[(f64, f64)],
) {
    if lower.len() < 2 {
        return;
    }
    let mut verbs = Vec::new();
    verbs.push(PathVerb::MoveTo {
        x: lower[0].0,
        y: lower[0].1,
    });
    for point in lower.iter().skip(1) {
        verbs.push(PathVerb::LineTo {
            x: point.0,
            y: point.1,
        });
    }
    for point in upper.iter().rev() {
        verbs.push(PathVerb::LineTo {
            x: point.0,
            y: point.1,
        });
    }
    verbs.push(PathVerb::Close);
    ops.push(DrawOp::FillPath {
        verbs,
        color: fill,
        rule: FillRule::NonZero,
        clip: Some(plot),
    });
}

fn thin_overlapping_labels(
    axis: &mut AxisTicks,
    layout: &FigureLayout,
    fonts: &BTreeMap<String, LoadedFont>,
    plot: Rect,
    x_axis: bool,
) -> Result<(), RenderError> {
    let style = if x_axis {
        &layout.x.tick_style
    } else {
        &layout.y.tick_style
    };
    let axis_layout = if x_axis { &layout.x } else { &layout.y };
    let font = &fonts[&style.font_id];
    let labeled: Vec<usize> = axis
        .ticks
        .iter()
        .enumerate()
        .filter(|(_, tick)| tick.major && !tick.label.is_empty())
        .map(|(index, _)| index)
        .collect();
    if labeled.len() < 2 {
        return Ok(());
    }
    let mut boxes = Vec::with_capacity(labeled.len());
    for &index in &labeled {
        let tick = &axis.ticks[index];
        let Some(t) = map_value(
            axis_layout.scale,
            axis_layout.min,
            axis_layout.max,
            tick.value,
        ) else {
            boxes.push((0.0, 0.0, 0.0, 0.0));
            continue;
        };
        let (width, height) = tick_label_size(font, tick, style.size_pt)?;
        let bounds = if x_axis {
            let x = plot.x + t * plot.width;
            let left = x - width / 2.0;
            let top = plot.bottom() + TICK_MAJOR_PT + LABEL_GAP_PT;
            (left, top, left + width, top + height)
        } else {
            let y = plot.bottom() - t * plot.height;
            let right = plot.x - TICK_MAJOR_PT - LABEL_GAP_PT;
            let top = y - height / 2.0;
            (right - width, top, right, top + height)
        };
        boxes.push(bounds);
    }
    let mut stride = 1usize;
    while stride < labeled.len() {
        if labeled_boxes_clear(&boxes, stride) {
            break;
        }
        stride += 1;
    }
    if stride > 1 {
        for (order, &index) in labeled.iter().enumerate() {
            if order % stride != 0 {
                let tick = &mut axis.ticks[index];
                tick.label.clear();
                tick.decade_exponent = None;
                tick.times_ten_exponent = None;
                tick.mantissa.clear();
            }
        }
    }
    Ok(())
}

fn labeled_boxes_clear(boxes: &[(f64, f64, f64, f64)], stride: usize) -> bool {
    let kept: Vec<_> = boxes
        .iter()
        .enumerate()
        .filter(|(order, _)| order % stride == 0)
        .map(|(_, bounds)| *bounds)
        .collect();
    for i in 0..kept.len() {
        for j in (i + 1)..kept.len() {
            if boxes_overlap(kept[i], kept[j]) {
                return false;
            }
        }
    }
    true
}

fn boxes_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 + LABEL_OVERLAP_GAP_PT
        && b.0 < a.2 + LABEL_OVERLAP_GAP_PT
        && a.1 < b.3 + LABEL_OVERLAP_GAP_PT
        && b.1 < a.3 + LABEL_OVERLAP_GAP_PT
}

fn tick_label_size(
    font: &LoadedFont,
    tick: &Tick,
    size_pt: f64,
) -> Result<(f64, f64), RenderError> {
    let height = font.ascent_pt(size_pt);
    if let Some(exponent) = tick.decade_exponent {
        let width = text_width(font, "10", size_pt)?
            + text_width(font, &exponent.to_string(), size_pt * SUPER_SCALE)?;
        Ok((width, height))
    } else if let Some(exponent) = tick.times_ten_exponent {
        let width = text_width(font, &tick.mantissa, size_pt)?
            + text_width(font, "\u{00d7}10", size_pt)?
            + text_width(font, &exponent.to_string(), size_pt * SUPER_SCALE)?;
        Ok((width, height))
    } else {
        Ok((text_width(font, &tick.label, size_pt)?, height))
    }
}

fn draw_ticks(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    plot: Rect,
    layout: &FigureLayout,
    fonts: &BTreeMap<String, LoadedFont>,
    axis_ticks: &AxisTicks,
    x_axis: bool,
) -> Result<(), RenderError> {
    let axis = if x_axis { &layout.x } else { &layout.y };
    let font = &fonts[&axis.tick_style.font_id];
    let tick_color = axis.tick_style.color;
    for (index, tick) in axis_ticks.ticks.iter().enumerate() {
        let Some(t) = map_value(axis.scale, axis.min, axis.max, tick.value) else {
            continue;
        };
        let length = if tick.major {
            TICK_MAJOR_PT
        } else {
            TICK_MINOR_PT
        };
        if x_axis {
            let x = plot.x + t * plot.width;
            ops.push(DrawOp::StrokePath {
                verbs: vec![
                    PathVerb::MoveTo {
                        x,
                        y: plot.bottom(),
                    },
                    PathVerb::LineTo {
                        x,
                        y: plot.bottom() + length,
                    },
                ],
                stroke: StrokeStyle {
                    color: tick_color,
                    width_pt: 0.6,
                    dash_pt: Vec::new(),
                },
                clip: None,
            });
            if tick.major && !tick.label.is_empty() {
                let name = format!("x.tick[{index}]");
                draw_tick_label(
                    ops,
                    report,
                    font,
                    tick,
                    &axis.tick_style,
                    x,
                    plot.bottom() + length + LABEL_GAP_PT + font.ascent_pt(axis.tick_style.size_pt),
                    true,
                    &name,
                    layout,
                )?;
            }
        } else {
            let y = plot.bottom() - t * plot.height;
            ops.push(DrawOp::StrokePath {
                verbs: vec![
                    PathVerb::MoveTo { x: plot.x, y },
                    PathVerb::LineTo {
                        x: plot.x - length,
                        y,
                    },
                ],
                stroke: StrokeStyle {
                    color: tick_color,
                    width_pt: 0.6,
                    dash_pt: Vec::new(),
                },
                clip: None,
            });
            if tick.major && !tick.label.is_empty() {
                let name = format!("y.tick[{index}]");
                draw_tick_label(
                    ops,
                    report,
                    font,
                    tick,
                    &axis.tick_style,
                    plot.x - length - LABEL_GAP_PT,
                    y + axis.tick_style.size_pt * 0.35,
                    false,
                    &name,
                    layout,
                )?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_tick_label(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    font: &LoadedFont,
    tick: &Tick,
    style: &TextStyle,
    anchor_x: f64,
    baseline_y: f64,
    center: bool,
    name: &str,
    layout: &FigureLayout,
) -> Result<(), RenderError> {
    if let Some(exponent) = tick.decade_exponent {
        let (width, _) = tick_label_size(font, tick, style.size_pt)?;
        let left = if center {
            anchor_x - width / 2.0
        } else {
            anchor_x - width
        };
        fill_text(
            ops, report, font, "10", style, left, baseline_y, false, name, layout,
        )?;
        fill_text(
            ops,
            report,
            font,
            &exponent.to_string(),
            &TextStyle {
                font_id: style.font_id.clone(),
                size_pt: style.size_pt * SUPER_SCALE,
                color: style.color,
            },
            left + text_width(font, "10", style.size_pt)?,
            baseline_y - style.size_pt * SUPER_RISE,
            false,
            name,
            layout,
        )?;
    } else if let Some(exponent) = tick.times_ten_exponent {
        let (width, _) = tick_label_size(font, tick, style.size_pt)?;
        let left = if center {
            anchor_x - width / 2.0
        } else {
            anchor_x - width
        };
        let mantissa_w = text_width(font, &tick.mantissa, style.size_pt)?;
        let times_w = text_width(font, "\u{00d7}10", style.size_pt)?;
        fill_text(
            ops,
            report,
            font,
            &tick.mantissa,
            style,
            left,
            baseline_y,
            false,
            name,
            layout,
        )?;
        fill_text(
            ops,
            report,
            font,
            "\u{00d7}10",
            style,
            left + mantissa_w,
            baseline_y,
            false,
            name,
            layout,
        )?;
        fill_text(
            ops,
            report,
            font,
            &exponent.to_string(),
            &TextStyle {
                font_id: style.font_id.clone(),
                size_pt: style.size_pt * SUPER_SCALE,
                color: style.color,
            },
            left + mantissa_w + times_w,
            baseline_y - style.size_pt * SUPER_RISE,
            false,
            name,
            layout,
        )?;
    } else if !tick.label.is_empty() {
        let width = text_width(font, &tick.label, style.size_pt)?;
        let left = if center {
            anchor_x - width / 2.0
        } else {
            anchor_x - width
        };
        fill_text(
            ops,
            report,
            font,
            &tick.label,
            style,
            left,
            baseline_y,
            false,
            name,
            layout,
        )?;
    }
    Ok(())
}

fn draw_axis_titles(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    plot: Rect,
    layout: &FigureLayout,
    fonts: &BTreeMap<String, LoadedFont>,
    y_axis: &AxisTicks,
) -> Result<(), RenderError> {
    let x_font = &fonts[&layout.x.title_style.font_id];
    let x_width = text_width(x_font, &layout.x.title, layout.x.title_style.size_pt)?;
    let x_tick_font = &fonts[&layout.x.tick_style.font_id];
    let x_baseline = plot.bottom()
        + TICK_MAJOR_PT
        + LABEL_GAP_PT
        + x_tick_font.ascent_pt(layout.x.tick_style.size_pt)
        + TITLE_GAP_PT
        + x_font.ascent_pt(layout.x.title_style.size_pt);
    fill_text(
        ops,
        report,
        x_font,
        &layout.x.title,
        &layout.x.title_style,
        plot.x + (plot.width - x_width) / 2.0,
        x_baseline,
        false,
        "x.title",
        layout,
    )?;

    let y_font = &fonts[&layout.y.title_style.font_id];
    let y_tick_font = &fonts[&layout.y.tick_style.font_id];
    let mut max_label = 0.0;
    for tick in y_axis
        .ticks
        .iter()
        .filter(|tick| tick.major && !tick.label.is_empty())
    {
        let (width, _) = tick_label_size(y_tick_font, tick, layout.y.tick_style.size_pt)?;
        if width > max_label {
            max_label = width;
        }
    }
    let title_width = text_width(y_font, &layout.y.title, layout.y.title_style.size_pt)?;
    let origin_x = plot.x
        - TICK_MAJOR_PT
        - LABEL_GAP_PT
        - max_label
        - TITLE_GAP_PT
        - y_font.ascent_pt(layout.y.title_style.size_pt);
    let origin_y = plot.y + (plot.height + title_width) / 2.0;
    fill_text(
        ops,
        report,
        y_font,
        &layout.y.title,
        &layout.y.title_style,
        origin_x,
        origin_y,
        true,
        "y.title",
        layout,
    )?;
    Ok(())
}

fn draw_offset_labels(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    plot: Rect,
    layout: &FigureLayout,
    fonts: &BTreeMap<String, LoadedFont>,
    x_axis: &AxisTicks,
    y_axis: &AxisTicks,
) -> Result<(), RenderError> {
    if let (Some(exponent), Some(_)) = (x_axis.scale_exponent, x_axis.offset_label.as_ref()) {
        let font = &fonts[&layout.x.tick_style.font_id];
        let size = layout.x.tick_style.size_pt;
        // Sit to the right of the last x tick label, clear of the title.
        let baseline = plot.bottom() + TICK_MAJOR_PT + LABEL_GAP_PT + font.ascent_pt(size);
        let left = plot.right() + LABEL_GAP_PT;
        draw_offset_label(
            ops,
            report,
            font,
            &layout.x.tick_style,
            exponent,
            left,
            baseline,
            "x.offset",
            layout,
        )?;
    }
    if let (Some(exponent), Some(_)) = (y_axis.scale_exponent, y_axis.offset_label.as_ref()) {
        let font = &fonts[&layout.y.tick_style.font_id];
        let size = layout.y.tick_style.size_pt;
        let width = offset_label_width(font, exponent, size)?;
        // Sit above the plot, right-aligned to the frame, clear of tick labels and the title.
        // Keep the superscript on the page when the top margin is short.
        let baseline = (plot.y - LABEL_GAP_PT).max(font.ascent_pt(size) + size * SUPER_RISE);
        let left = plot.x - width;
        draw_offset_label(
            ops,
            report,
            font,
            &layout.y.tick_style,
            exponent,
            left,
            baseline,
            "y.offset",
            layout,
        )?;
    }
    Ok(())
}

fn offset_label_width(font: &LoadedFont, exponent: i32, size_pt: f64) -> Result<f64, RenderError> {
    Ok(text_width(font, "\u{00d7}10", size_pt)?
        + text_width(font, &exponent.to_string(), size_pt * SUPER_SCALE)?)
}

#[allow(clippy::too_many_arguments)]
fn draw_offset_label(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    font: &LoadedFont,
    style: &TextStyle,
    exponent: i32,
    left: f64,
    baseline: f64,
    name: &str,
    layout: &FigureLayout,
) -> Result<(), RenderError> {
    let times_w = text_width(font, "\u{00d7}10", style.size_pt)?;
    fill_text(
        ops,
        report,
        font,
        "\u{00d7}10",
        style,
        left,
        baseline,
        false,
        name,
        layout,
    )?;
    fill_text(
        ops,
        report,
        font,
        &exponent.to_string(),
        &TextStyle {
            font_id: style.font_id.clone(),
            size_pt: style.size_pt * SUPER_SCALE,
            color: style.color,
        },
        left + times_w,
        baseline - style.size_pt * SUPER_RISE,
        false,
        name,
        layout,
    )?;
    Ok(())
}

fn draw_legend(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    layout: &FigureLayout,
    fonts: &BTreeMap<String, LoadedFont>,
    legend: &speckit_format::layout::Legend,
) -> Result<(), RenderError> {
    let font = &fonts[&legend.style.font_id];
    let row_h = legend.style.size_pt * 1.45;
    let mut entries: Vec<LegendEntry> = Vec::new();
    for series in &layout.series {
        entries.push(LegendEntry::Line {
            label: series.label.clone(),
            stroke: series.line.clone(),
        });
        if let Some(band) = &series.band {
            entries.push(LegendEntry::Band {
                label: band.label.clone(),
                fill: band.fill,
            });
        }
        if let Some(mark) = &series.mark {
            entries.push(LegendEntry::Mark {
                label: mark.label.clone(),
                radius: mark.radius_pt,
                stroke: mark.stroke.clone(),
            });
        }
    }
    let mut max_label = 0.0;
    for entry in &entries {
        let width = text_width(font, entry.label(), legend.style.size_pt)?;
        if width > max_label {
            max_label = width;
        }
    }
    let box_w = LEGEND_PAD_PT * 2.0 + LEGEND_SAMPLE_PT + LEGEND_GAP_PT + max_label;
    let box_h = LEGEND_PAD_PT * 2.0 + row_h * entries.len() as f64;
    let legend_box = Rect {
        x: legend.x,
        y: legend.y,
        width: box_w,
        height: box_h,
    };
    ops.push(DrawOp::FillRect {
        rect: legend_box,
        color: legend.background,
    });
    // The layout has no legend-border color. The border uses the legend text color.
    ops.push(DrawOp::StrokePath {
        verbs: rect_verbs(legend_box),
        stroke: StrokeStyle {
            color: legend.style.color,
            width_pt: 0.5,
            dash_pt: Vec::new(),
        },
        clip: None,
    });
    for (index, entry) in entries.iter().enumerate() {
        let row_top = legend.y + LEGEND_PAD_PT + row_h * index as f64;
        let mid_y = row_top + row_h / 2.0;
        let sample_x = legend.x + LEGEND_PAD_PT;
        match entry {
            LegendEntry::Line { stroke, .. } => {
                ops.push(DrawOp::StrokePath {
                    verbs: vec![
                        PathVerb::MoveTo {
                            x: sample_x,
                            y: mid_y,
                        },
                        PathVerb::LineTo {
                            x: sample_x + LEGEND_SAMPLE_PT,
                            y: mid_y,
                        },
                    ],
                    stroke: stroke_style(stroke),
                    clip: None,
                });
            }
            LegendEntry::Band { fill, .. } => {
                ops.push(DrawOp::FillRect {
                    rect: Rect {
                        x: sample_x,
                        y: mid_y - 3.0,
                        width: LEGEND_SAMPLE_PT,
                        height: 6.0,
                    },
                    color: *fill,
                });
            }
            LegendEntry::Mark { radius, stroke, .. } => {
                ops.push(DrawOp::StrokePath {
                    verbs: circle_verbs(sample_x + LEGEND_SAMPLE_PT / 2.0, mid_y, *radius),
                    stroke: stroke_style(stroke),
                    clip: None,
                });
            }
        }
        let baseline = mid_y + legend.style.size_pt * 0.35;
        fill_text(
            ops,
            report,
            font,
            entry.label(),
            &legend.style,
            sample_x + LEGEND_SAMPLE_PT + LEGEND_GAP_PT,
            baseline,
            false,
            &format!("legend[{index}]"),
            layout,
        )?;
    }
    Ok(())
}

enum LegendEntry {
    Line {
        label: String,
        stroke: Stroke,
    },
    Band {
        label: String,
        fill: [u8; 4],
    },
    Mark {
        label: String,
        radius: f64,
        stroke: Stroke,
    },
}

impl LegendEntry {
    fn label(&self) -> &str {
        match self {
            Self::Line { label, .. } | Self::Band { label, .. } | Self::Mark { label, .. } => label,
        }
    }
}

fn draw_text_block(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    fonts: &BTreeMap<String, LoadedFont>,
    block: &speckit_format::layout::TextBlock,
    index: usize,
    layout: &FigureLayout,
) -> Result<(), RenderError> {
    let font = &fonts[&block.style.font_id];
    for (line_index, line) in block.text.split('\n').enumerate() {
        fill_text(
            ops,
            report,
            font,
            line,
            &block.style,
            block.x,
            block.y + block.line_height_pt * line_index as f64,
            false,
            &format!("texts[{index}]"),
            layout,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn fill_text(
    ops: &mut Vec<DrawOp>,
    report: &mut RenderReport,
    font: &LoadedFont,
    text: &str,
    style: &TextStyle,
    x: f64,
    y: f64,
    rotate_up: bool,
    name: &str,
    layout: &FigureLayout,
) -> Result<(), RenderError> {
    if text.is_empty() {
        return Ok(());
    }
    let verbs = outline_text(font, text, style.size_pt, x, y, rotate_up)?;
    if !verbs.is_empty() {
        if let Some((min_x, min_y, max_x, max_y)) = ink_box(&verbs) {
            let left = (-min_x).max(0.0);
            let top = (-min_y).max(0.0);
            let right = (max_x - layout.width_pt).max(0.0);
            let bottom = (max_y - layout.height_pt).max(0.0);
            if left > 0.0 || right > 0.0 || top > 0.0 || bottom > 0.0 {
                if let Some(existing) = report
                    .text_overhang
                    .iter_mut()
                    .find(|item| item.name == name)
                {
                    existing.left_pt = existing.left_pt.max(left);
                    existing.right_pt = existing.right_pt.max(right);
                    existing.top_pt = existing.top_pt.max(top);
                    existing.bottom_pt = existing.bottom_pt.max(bottom);
                } else {
                    report.text_overhang.push(TextOverhang {
                        name: name.to_string(),
                        left_pt: left,
                        right_pt: right,
                        top_pt: top,
                        bottom_pt: bottom,
                    });
                }
            }
        }
        ops.push(DrawOp::FillPath {
            verbs,
            color: style.color,
            rule: FillRule::NonZero,
            clip: None,
        });
    }
    Ok(())
}

fn ink_box(verbs: &[PathVerb]) -> Option<(f64, f64, f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    let mut consider = |x: f64, y: f64| {
        any = true;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    for verb in verbs {
        match *verb {
            PathVerb::MoveTo { x, y } | PathVerb::LineTo { x, y } => consider(x, y),
            PathVerb::QuadTo { x1, y1, x, y } => {
                consider(x1, y1);
                consider(x, y);
            }
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                consider(x1, y1);
                consider(x2, y2);
                consider(x, y);
            }
            PathVerb::Close => {}
        }
    }
    any.then_some((min_x, min_y, max_x, max_y))
}

fn stroke_style(stroke: &Stroke) -> StrokeStyle {
    StrokeStyle {
        color: stroke.color,
        width_pt: stroke.width_pt,
        dash_pt: even_dash(&stroke.dash_pt),
    }
}

fn even_dash(dash: &[f64]) -> Vec<f64> {
    if dash.is_empty() {
        return Vec::new();
    }
    if dash.len() % 2 == 1 {
        let mut doubled = dash.to_vec();
        doubled.extend_from_slice(dash);
        doubled
    } else {
        dash.to_vec()
    }
}

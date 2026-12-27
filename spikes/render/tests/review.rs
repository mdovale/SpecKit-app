//! Checks for the axis labels, reports, dash patterns, metadata and colors
//! named in the renderer review.
//!
//! Font-dependent tests read `SPIKE_RENDER_TEST_FONT`. If that variable is
//! unset they print how to run them and return.

use std::collections::BTreeMap;
use std::env;
use std::fs;

use spike_format::Arrays;
use spike_format::layout::{
    Axis, Band, FigureLayout, FontRef, Legend, Mark, Rect, Scale, Series, Stroke, TextStyle,
};
use spike_render::{
    DrawOp, FontBytes, PathVerb, RenderError, axis_ticks, render, to_pdf, to_png, to_svg,
};

fn ink() -> [u8; 4] {
    [20, 20, 20, 255]
}

fn style() -> TextStyle {
    TextStyle {
        font_id: "body".into(),
        size_pt: 8.0,
        color: ink(),
    }
}

fn dummy_layout() -> FigureLayout {
    FigureLayout {
        renderer_version: "spike-render/0".into(),
        width_pt: 246.0,
        height_pt: 180.0,
        background: [255, 255, 255, 255],
        fonts: vec![FontRef {
            id: "body".into(),
            family: "Test".into(),
            sha256: "0".repeat(64),
        }],
        plot: Rect {
            x: 50.0,
            y: 12.0,
            width: 186.0,
            height: 112.0,
        },
        x: Axis {
            scale: Scale::Log,
            min: 0.002,
            max: 10.0,
            title: "Frequency (Hz)".into(),
            title_style: style(),
            tick_style: style(),
        },
        y: Axis {
            scale: Scale::Linear,
            min: 0.15,
            max: 0.70,
            title: "ASD (V/\u{221a}Hz)".into(),
            title_style: style(),
            tick_style: style(),
        },
        frame_width_pt: 0.7,
        grid: Some(Stroke {
            color: [210, 210, 210, 255],
            width_pt: 0.4,
            dash_pt: vec![],
        }),
        series: vec![Series {
            label: "ASD".into(),
            x: "f".into(),
            y: "asd".into(),
            line: Stroke {
                color: [0, 90, 160, 255],
                width_pt: 0.9,
                dash_pt: vec![],
            },
            band: Some(Band {
                label: "\u{00b1}1\u{03c3}".into(),
                lower: "band_lower".into(),
                upper: "band_upper".into(),
                fill: [0, 90, 160, 50],
            }),
            mark: Some(Mark {
                label: "one average".into(),
                mask: "one_average".into(),
                radius_pt: 2.2,
                stroke: Stroke {
                    color: [180, 60, 20, 255],
                    width_pt: 0.7,
                    dash_pt: vec![],
                },
            }),
        }],
        legend: Some(Legend {
            x: 150.0,
            y: 16.0,
            style: style(),
            background: [255, 255, 255, 230],
        }),
        texts: vec![],
    }
}

fn dummy_fonts() -> FontBytes {
    let mut fonts = BTreeMap::new();
    fonts.insert("body".into(), b"not-a-font".to_vec());
    fonts
}

fn sample_arrays() -> Arrays {
    let mut arrays = Arrays::new();
    arrays.insert("f".into(), vec![0.01, 0.1, 1.0, 5.0]);
    arrays.insert("asd".into(), vec![0.30, 0.32, 0.28, 0.35]);
    arrays.insert("band_lower".into(), vec![0.25, 0.27, 0.22, 0.30]);
    arrays.insert("band_upper".into(), vec![0.35, 0.37, 0.34, 0.40]);
    arrays.insert("one_average".into(), vec![0.0, 1.0, 0.0, 0.0]);
    arrays
}

fn load_test_font() -> Option<(FontBytes, String)> {
    let path = match env::var("SPIKE_RENDER_TEST_FONT") {
        Ok(path) => path,
        Err(_) => {
            eprintln!(
                "skipping font-dependent test: set SPIKE_RENDER_TEST_FONT to a TrueType font, \
                 for example Matplotlib's DejaVuSans.ttf, then rerun \
                 `SPIKE_RENDER_TEST_FONT=... cargo test -p spike-render`"
            );
            return None;
        }
    };
    let bytes = fs::read(&path).unwrap_or_else(|err| panic!("cannot read {path}: {err}"));
    let sha = spike_render_sha(&bytes);
    let mut fonts = BTreeMap::new();
    fonts.insert("body".into(), bytes);
    Some((fonts, sha))
}

fn spike_render_sha(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_drawn_label(label: &str, scale_exponent: Option<i32>) -> f64 {
    let text = label.replace('\u{2212}', "-");
    if let Some(rest) = text.strip_prefix("10^") {
        let exponent: i32 = rest.parse().expect("decade exponent");
        return 10f64.powi(exponent);
    }
    if let Some((mantissa, rest)) = text.split_once('\u{00d7}') {
        let rest = rest.strip_prefix("10^").expect("scientific label uses 10^");
        let exponent: i32 = rest.parse().expect("scientific exponent");
        let mantissa: f64 = mantissa.parse().expect("scientific mantissa");
        return mantissa * 10f64.powi(exponent);
    }
    let value: f64 = text
        .parse()
        .unwrap_or_else(|_| panic!("cannot parse '{label}'"));
    match scale_exponent {
        Some(exponent) => value * 10f64.powi(exponent),
        None => value,
    }
}

fn labeled_ticks(scale: Scale, min: f64, max: f64) -> (Vec<(f64, String)>, Option<i32>, f64) {
    let axis = axis_ticks(scale, min, max);
    let labeled: Vec<(f64, String)> = axis
        .ticks
        .iter()
        .filter(|tick| tick.major && !tick.label.is_empty())
        .map(|tick| (tick.value, tick.label.clone()))
        .collect();
    (labeled, axis.scale_exponent, axis.step)
}

fn assert_labels_recover_ticks(scale: Scale, min: f64, max: f64) {
    let (labeled, scale_exponent, step) = labeled_ticks(scale, min, max);
    assert!(
        labeled.len() >= 2,
        "range {min} to {max} drew {} labeled ticks",
        labeled.len()
    );
    let rounding = if scale == Scale::Linear {
        step.abs() * 0.5 + f64::EPSILON * max.abs().max(min.abs()).max(1.0)
    } else {
        // A log tick label is the tick value itself, not a linear step.
        0.0
    };
    let mut seen = BTreeMap::new();
    for (value, label) in &labeled {
        assert_ne!(label, "-0.0", "tick {value} was labeled '-0.0'");
        assert_ne!(label, "-0", "tick {value} was labeled '-0'");
        let parsed = parse_drawn_label(label, scale_exponent);
        let tol = if scale == Scale::Log {
            value.abs() * 1e-12 + 1e-30
        } else {
            rounding
        };
        assert!(
            (parsed - value).abs() <= tol,
            "label '{label}' parsed as {parsed}, tick is {value}, tolerance {tol}"
        );
        if let Some(other) = seen.insert(label.clone(), *value) {
            panic!("ticks {other} and {value} share the label '{label}'");
        }
    }
}

#[test]
fn linear_labels_from_1e_minus_15_to_1e12_parse_back_to_the_tick() {
    let ranges = [
        (1.5e-15, 7.0e-15),
        (1.5e-10, 7.0e-10),
        (0.2, 0.6),
        (-7.0e-10, -1.5e-10),
        (-5.0, 5.0),
        (1.0e12, 7.0e12),
        (1.0000001, 1.0000005),
        (1.5e-10, 7.0e-10),
    ];
    for (min, max) in ranges {
        assert_labels_recover_ticks(Scale::Linear, min, max);
    }
}

#[test]
fn linear_range_that_crosses_zero_labels_zero_not_minus_zero() {
    let (labeled, scale_exponent, _) = labeled_ticks(Scale::Linear, -0.3, 0.3);
    let zero = labeled
        .iter()
        .find(|(value, _)| value.abs() < 1e-15)
        .expect("a tick at 0");
    assert_eq!(zero.1, "0");
    assert_labels_recover_ticks(Scale::Linear, -0.3, 0.3);
    let _ = scale_exponent;
}

#[test]
fn ordinary_linear_range_keeps_plain_decimals() {
    let axis = axis_ticks(Scale::Linear, 0.2, 0.6);
    assert!(axis.scale_exponent.is_none());
    assert!(axis.offset_label.is_none());
    for tick in axis.ticks.iter().filter(|tick| tick.major) {
        assert!(
            tick.label.contains('.') || tick.label.chars().all(|c| c.is_ascii_digit()),
            "plain range used '{}'",
            tick.label
        );
        assert!(!tick.label.contains('\u{00d7}'));
    }
}

#[test]
fn small_linear_range_uses_a_common_power_of_ten() {
    let axis = axis_ticks(Scale::Linear, 1.5e-10, 7.0e-10);
    let exponent = axis.scale_exponent.expect("small magnitudes use a scale");
    let offset = axis.offset_label.expect("offset label");
    assert!(
        offset.contains('\u{00d7}') && offset.contains("10"),
        "offset label was '{offset}'"
    );
    assert_eq!(exponent, -10);
    for tick in axis.ticks.iter().filter(|tick| tick.major) {
        assert!(
            !tick.label.contains('\u{00d7}'),
            "scaled tick label should be the mantissa, got '{}'",
            tick.label
        );
    }
}

#[test]
fn short_log_range_labels_mantissa_times_power_of_ten() {
    let axis = axis_ticks(Scale::Log, 1.5e-10, 8.0e-10);
    let labeled: Vec<_> = axis
        .ticks
        .iter()
        .filter(|tick| tick.major && !tick.label.is_empty())
        .collect();
    assert!(labeled.len() >= 2);
    for tick in &labeled {
        assert!(
            tick.label.contains('\u{00d7}') && tick.label.contains("10^"),
            "short log tick {} labeled '{}'",
            tick.value,
            tick.label
        );
    }
    assert_labels_recover_ticks(Scale::Log, 1.5e-10, 8.0e-10);
}

#[test]
fn linear_ticks_are_index_times_step() {
    let axis = axis_ticks(Scale::Linear, 0.2, 0.6);
    assert!(axis.step > 0.0);
    assert!(!axis.ticks.is_empty());
    let first_index = (axis.ticks[0].value / axis.step).round() as i64;
    for (offset, tick) in axis.ticks.iter().enumerate() {
        let index = first_index + offset as i64;
        let expected = index as f64 * axis.step;
        assert_eq!(
            tick.value, expected,
            "tick {offset} is {}, expected index {index} * step {}",
            tick.value, axis.step
        );
    }
}

fn path_box(verbs: &[PathVerb]) -> Option<(f64, f64, f64, f64)> {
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

fn boxes_overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

#[test]
fn long_log_range_decade_labels_do_not_overlap() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.x.scale = Scale::Log;
    layout.x.min = 1.0e-8;
    layout.x.max = 1.0e8;
    layout.y.scale = Scale::Linear;
    layout.y.min = 0.0;
    layout.y.max = 1.0;
    layout.legend = None;
    let mut arrays = Arrays::new();
    arrays.insert("f".into(), vec![1.0e-7, 1.0, 1.0e7]);
    arrays.insert("asd".into(), vec![0.3, 0.4, 0.5]);
    arrays.insert("band_lower".into(), vec![0.2, 0.3, 0.4]);
    arrays.insert("band_upper".into(), vec![0.4, 0.5, 0.6]);
    arrays.insert("one_average".into(), vec![0.0, 0.0, 0.0]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    let plot_bottom = layout.plot.y + layout.plot.height;
    let mut boxes = Vec::new();
    for op in &page.display_list.ops {
        if let DrawOp::FillPath { verbs, .. } = op
            && let Some(bounds) = path_box(verbs)
            && bounds.1 >= plot_bottom
            && bounds.3 <= plot_bottom + 16.0
        {
            // Decade labels sit just below the x axis, above the title.
            boxes.push(bounds);
        }
    }
    assert!(
        boxes.len() >= 2,
        "expected several decade labels, found {}",
        boxes.len()
    );
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            assert!(
                !boxes_overlap(boxes[i], boxes[j]),
                "decade label boxes {i} and {j} overlap: {:?} {:?}",
                boxes[i],
                boxes[j]
            );
        }
    }
}

#[test]
fn text_that_leaves_the_page_is_reported_and_not_moved() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.y.min = 1.5e-10;
    layout.y.max = 7.0e-10;
    // A narrow left margin leaves the rotated y title off the page.
    layout.plot.x = 18.0;
    let page = render(&layout, &sample_arrays(), &fonts, &[]).unwrap();
    let overhang = page
        .report
        .text_overhang
        .iter()
        .find(|item| item.name == "y.title")
        .unwrap_or_else(|| {
            panic!(
                "y title leaves the page on this layout; report {:?}",
                page.report.text_overhang
            )
        });
    assert!(
        overhang.left_pt > 0.0,
        "y title overhang left was {}",
        overhang.left_pt
    );
    // The title stays where the layout placed it: some ink is still left of x=0.
    let mut min_x = f64::INFINITY;
    for op in &page.display_list.ops {
        if let DrawOp::FillPath { verbs, color, .. } = op
            && *color == layout.y.title_style.color
            && let Some((x0, _, _, _)) = path_box(verbs)
        {
            min_x = min_x.min(x0);
        }
    }
    assert!(
        min_x < 0.0,
        "y title was moved onto the page, min x {min_x}"
    );
}

#[test]
fn rejects_dash_pattern_whose_lengths_are_all_zero() {
    let mut layout = dummy_layout();
    layout.series[0].line.dash_pt = vec![0.0, 0.0];
    let err = render(&layout, &sample_arrays(), &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::InvalidLayout { field, .. } => {
            assert!(field.contains("dash_pt"), "field was {field}");
        }
        other => panic!("{other}"),
    }
}

#[test]
fn pdf_xmp_uses_an_rdf_seq_of_structures_and_keeps_order() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let metadata = vec![
        ("first".into(), "one".into()),
        ("second".into(), "two".into()),
    ];
    let page = render(&layout, &sample_arrays(), &fonts, &metadata).unwrap();
    let pdf = to_pdf(&page).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("<rdf:Seq>"), "XMP is missing rdf:Seq: {text}");
    assert!(
        !text.contains("<speckit:entry speckit:key="),
        "XMP still uses a repeated speckit:entry property"
    );
    let first = text.find("first").expect("first key");
    let second = text.find("second").expect("second key");
    assert!(first < second, "metadata order was not kept");
}

#[test]
fn metadata_with_nul_is_rejected_in_all_three_formats() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let metadata = vec![("note".into(), "bad\u{0000}value".into())];
    let err = render(&layout, &sample_arrays(), &fonts, &metadata).unwrap_err();
    match err {
        RenderError::Encode { reason, .. } | RenderError::InvalidLayout { reason, .. } => {
            assert!(
                reason.contains("U+0000") || reason.to_lowercase().contains("xml"),
                "reason was {reason}"
            );
        }
        other => panic!("{other}"),
    }
    // A page built without the forbidden character still exports. Mutating
    // metadata afterwards must fail in each format.
    let mut page = render(&layout, &sample_arrays(), &fonts, &[]).unwrap();
    page.metadata = metadata;
    assert!(to_png(&page, 1.0).is_err());
    assert!(to_svg(&page).is_err());
    assert!(to_pdf(&page).is_err());
}

#[test]
fn band_nan_names_the_series_x_array() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let mut arrays = sample_arrays();
    arrays.insert("f".into(), vec![0.01, f64::NAN, 1.0, 5.0]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    assert!(
        page.report
            .nonfinite_breaks
            .iter()
            .any(|note| note.array == "f" && note.index == 1),
        "nonfinite_breaks were {:?}",
        page.report.nonfinite_breaks
    );
    assert!(
        page.report
            .nonfinite_breaks
            .iter()
            .all(|note| note.array != "x"),
        "a report still names the array 'x': {:?}",
        page.report.nonfinite_breaks
    );
}

#[test]
fn marked_nan_bin_is_reported_once() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let mut arrays = sample_arrays();
    arrays.insert("asd".into(), vec![0.30, f64::NAN, 0.28, 0.35]);
    arrays.insert("one_average".into(), vec![0.0, 1.0, 0.0, 0.0]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    let count = page
        .report
        .nonfinite_breaks
        .iter()
        .filter(|note| note.array == "asd" && note.index == 1)
        .count();
    assert_eq!(
        count, 1,
        "nonfinite_breaks were {:?}",
        page.report.nonfinite_breaks
    );
}

#[test]
fn cargo_toml_does_not_depend_on_miniz_oxide() {
    let manifest = include_str!("../Cargo.toml");
    assert!(
        !manifest.contains("miniz_oxide"),
        "miniz_oxide is still listed in Cargo.toml"
    );
}

#[test]
fn frame_ticks_and_legend_border_use_axis_and_legend_colors() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.background = [10, 10, 10, 255];
    let tick = [240, 240, 240, 255];
    layout.x.tick_style.color = tick;
    layout.y.tick_style.color = tick;
    layout.legend.as_mut().unwrap().style.color = [200, 180, 40, 255];
    let page = render(&layout, &sample_arrays(), &fonts, &[]).unwrap();
    let mut frame_or_tick = false;
    let mut legend_border = false;
    for op in &page.display_list.ops {
        if let DrawOp::StrokePath {
            stroke,
            clip,
            verbs,
        } = op
        {
            if clip.is_none() && stroke.dash_pt.is_empty() && stroke.color == tick {
                frame_or_tick = true;
            }
            if clip.is_none()
                && stroke.color == [200, 180, 40, 255]
                && verbs.len() >= 4
                && stroke.width_pt == 0.5
            {
                legend_border = true;
            }
            assert_ne!(
                stroke.color,
                [0, 0, 0, 255],
                "a stroke is still hard-coded black"
            );
        }
    }
    assert!(frame_or_tick, "frame or ticks did not use the tick color");
    assert!(
        legend_border,
        "legend border did not use the legend text color"
    );
}

#[test]
fn every_short_log_range_has_at_least_two_readable_labels() {
    for decade in [1.0e-10, 1.0, 1.0e6] {
        for (min, max) in [
            (2.2, 4.8),
            (6.0, 9.5),
            (3.1, 3.9),
            (0.8, 1.6),
            (0.29, 0.35),
            (1.5, 7.0),
        ] {
            let (min, max) = (min * decade, max * decade);
            let (labeled, scale_exponent, _) = labeled_ticks(Scale::Log, min, max);
            assert!(labeled.len() >= 2, "{min} to {max} drew {labeled:?}");
            for (value, label) in &labeled {
                assert!(*value >= min * (1.0 - 1e-9) && *value <= max * (1.0 + 1e-9));
                let parsed = parse_drawn_label(label, scale_exponent);
                assert!(
                    (parsed / value - 1.0).abs() < 1e-9,
                    "label '{label}' parsed as {parsed}, tick is {value}"
                );
            }
        }
    }
}

#[test]
fn infinite_values_break_the_curve_and_the_band_and_are_reported() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let mut arrays = sample_arrays();
    arrays.insert("asd".into(), vec![0.30, f64::INFINITY, 0.28, 0.35]);
    arrays.insert("band_upper".into(), vec![0.35, 0.37, f64::INFINITY, 0.40]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    for (array, index) in [("asd", 1), ("band_upper", 2)] {
        assert!(
            page.report
                .nonfinite_breaks
                .iter()
                .any(|note| note.array == array && note.index == index),
            "{array}[{index}] is missing from {:?}",
            page.report.nonfinite_breaks
        );
    }
}

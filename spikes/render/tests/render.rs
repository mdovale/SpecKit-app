//! Layout, font, report and export checks for spike-render.
//!
//! Font-dependent tests read `SPIKE_RENDER_TEST_FONT`. If that variable is
//! unset they print how to run them and return. Example:
//!
//! ```text
//! SPIKE_RENDER_TEST_FONT=/path/to/DejaVuSans.ttf cargo test -p spike-render
//! ```

use std::collections::BTreeMap;
use std::env;
use std::fs;

use spike_format::Arrays;
use spike_format::layout::{
    Axis, Band, FigureLayout, FontRef, Legend, Mark, Rect, Scale, Series, Stroke, TextBlock,
    TextStyle,
};
use spike_render::{FontBytes, RenderError, render, to_pdf, to_png, to_svg};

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
        texts: vec![TextBlock {
            x: 50.0,
            y: 172.0,
            line_height_pt: 8.0,
            text: "Line one.\nLine two.".into(),
            style: style(),
        }],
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

#[test]
fn font_dependent_tests_need_spike_render_test_font() {
    if env::var("SPIKE_RENDER_TEST_FONT").is_err() {
        eprintln!(
            "SPIKE_RENDER_TEST_FONT is unset. Font-dependent tests skip. \
             Set it to a .ttf path and rerun cargo test -p spike-render."
        );
    }
}

#[test]
fn rejects_nonpositive_page_size() {
    let mut layout = dummy_layout();
    layout.width_pt = 0.0;
    let err = render(&layout, &sample_arrays(), &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::InvalidLayout { field, .. } => assert_eq!(field, "width_pt"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_min_not_less_than_max() {
    let mut layout = dummy_layout();
    layout.x.min = 10.0;
    layout.x.max = 10.0;
    let err = render(&layout, &sample_arrays(), &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::InvalidLayout { field, .. } => assert_eq!(field, "x.min"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_log_min_not_positive() {
    let mut layout = dummy_layout();
    layout.x.min = 0.0;
    let err = render(&layout, &sample_arrays(), &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::InvalidLayout { field, .. } => assert_eq!(field, "x.min"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_unknown_array() {
    let mut arrays = sample_arrays();
    arrays.remove("asd");
    let err = render(&dummy_layout(), &arrays, &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::UnknownArray { name } => assert_eq!(name, "asd"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_unequal_array_lengths() {
    let mut arrays = sample_arrays();
    arrays.insert("asd".into(), vec![0.3, 0.3]);
    let err = render(&dummy_layout(), &arrays, &dummy_fonts(), &[]).unwrap_err();
    match err {
        RenderError::ArrayLengthMismatch { left, right, .. } => {
            assert_eq!(left, "f");
            assert_eq!(right, "asd");
        }
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_missing_font() {
    let err = render(&dummy_layout(), &sample_arrays(), &BTreeMap::new(), &[]).unwrap_err();
    match err {
        RenderError::MissingFont { id } => assert_eq!(id, "body"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_font_hash_mismatch() {
    let Some((mut fonts, _sha)) = load_test_font() else {
        return;
    };
    let layout = dummy_layout();
    fonts.insert("body".into(), fonts["body"].clone());
    let err = render(&layout, &sample_arrays(), &fonts, &[]).unwrap_err();
    match err {
        RenderError::FontHashMismatch { id, .. } => assert_eq!(id, "body"),
        other => panic!("{other}"),
    }
}

#[test]
fn rejects_missing_glyph_and_names_the_character() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.x.title = "Frequency \u{10FFFD}".into();
    let err = render(&layout, &sample_arrays(), &fonts, &[]).unwrap_err();
    match err {
        RenderError::MissingGlyph { character, .. } => assert_eq!(character, '\u{10FFFD}'),
        other => panic!("{other}"),
    }
}

#[test]
fn identical_input_gives_identical_bytes() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let metadata = vec![
        ("engine".into(), "Serial Numba".into()),
        ("plan".into(), "abc&<>".into()),
    ];
    let page_a = render(&layout, &sample_arrays(), &fonts, &metadata).unwrap();
    let page_b = render(&layout, &sample_arrays(), &fonts, &metadata).unwrap();
    assert_eq!(to_png(&page_a, 2.0).unwrap(), to_png(&page_b, 2.0).unwrap());
    assert_eq!(to_svg(&page_a).unwrap(), to_svg(&page_b).unwrap());
    assert_eq!(to_pdf(&page_a).unwrap(), to_pdf(&page_b).unwrap());
}

#[test]
fn svg_escapes_metadata() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let page = render(
        &layout,
        &sample_arrays(),
        &fonts,
        &[("note".into(), "a < b & c".into())],
    )
    .unwrap();
    let svg = to_svg(&page).unwrap();
    assert!(svg.contains("a &lt; b &amp; c"));
    assert!(!svg.contains("a < b & c"));
}

#[test]
fn png_scale_changes_pixel_count_only() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let page = render(&layout, &sample_arrays(), &fonts, &[]).unwrap();
    assert_eq!(page.display_list.width_pt, 246.0);
    assert_eq!(page.display_list.height_pt, 180.0);
    let png = to_png(&page, 2.0).unwrap();
    // IHDR width and height sit at bytes 16..24.
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!(width, 492);
    assert_eq!(height, 360);
}

#[test]
fn log_axis_clips_nonpositive_lower_band_and_reports_bins() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.y.scale = Scale::Log;
    layout.y.min = 0.1;
    layout.y.max = 1.0;
    let mut arrays = sample_arrays();
    arrays.insert("band_lower".into(), vec![-0.01, 0.27, 0.0, 0.30]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    let indices: Vec<usize> = page
        .report
        .clipped_lower_band
        .iter()
        .map(|note| note.index)
        .collect();
    assert_eq!(indices, vec![0, 2]);
    assert_eq!(arrays["band_lower"], vec![-0.01, 0.27, 0.0, 0.30]);
}

#[test]
fn nonfinite_breaks_a_line_and_is_reported() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let mut arrays = sample_arrays();
    arrays.insert("asd".into(), vec![0.30, f64::NAN, 0.28, 0.35]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    assert!(
        page.report
            .nonfinite_breaks
            .iter()
            .any(|note| note.array == "asd" && note.index == 1)
    );
}

#[test]
fn nonpositive_curve_on_log_axis_breaks_and_is_reported() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    layout.y.scale = Scale::Log;
    layout.y.min = 0.1;
    layout.y.max = 1.0;
    let mut arrays = sample_arrays();
    arrays.insert("asd".into(), vec![0.30, -0.2, 0.28, 0.35]);
    let page = render(&layout, &arrays, &fonts, &[]).unwrap();
    assert!(
        page.report
            .nonpositive_log
            .iter()
            .any(|note| note.array == "asd" && note.index == 1)
    );
}

#[test]
fn svg_and_pdf_share_page_size() {
    let Some((fonts, sha)) = load_test_font() else {
        return;
    };
    let mut layout = dummy_layout();
    layout.fonts[0].sha256 = sha;
    let page = render(&layout, &sample_arrays(), &fonts, &[]).unwrap();
    let svg = to_svg(&page).unwrap();
    assert!(svg.contains("width=\"246pt\""));
    assert!(svg.contains("height=\"180pt\""));
    let pdf = to_pdf(&page).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 246 180]") || text.contains("/MediaBox [ 0 0 246 180 ]"));
}

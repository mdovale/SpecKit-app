//! One figure page. Lengths are PostScript points (1/72 inch).
//!
//! The origin is the top-left corner of the page and `y` grows downward.
//! Window size and PNG resolution scale this page and never reflow it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FigureLayout {
    pub renderer_version: String,
    pub width_pt: f64,
    pub height_pt: f64,
    pub background: Rgba,
    /// Every font the page uses. A missing or different file is an error.
    pub fonts: Vec<FontRef>,
    /// The axes box, inside which the curves are clipped.
    pub plot: Rect,
    pub x: Axis,
    pub y: Axis,
    pub frame_width_pt: f64,
    pub grid: Option<Stroke>,
    pub series: Vec<Series>,
    pub legend: Option<Legend>,
    pub texts: Vec<TextBlock>,
}

/// Red, green, blue and alpha, 0 to 255.
pub type Rgba = [u8; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontRef {
    pub id: String,
    pub family: String,
    /// SHA-256 of the font file. The caller supplies matching bytes.
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    pub font_id: String,
    pub size_pt: f64,
    pub color: Rgba,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub color: Rgba,
    pub width_pt: f64,
    /// On and off lengths in points. Empty means a solid line.
    pub dash_pt: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Axis {
    pub scale: Scale,
    pub min: f64,
    pub max: f64,
    /// Includes the unit, for example `ASD (V/√Hz)`.
    pub title: String,
    pub title_style: TextStyle,
    pub tick_style: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Linear,
    Log,
}

/// Array names refer to the engine's result, never to decimated display data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub label: String,
    pub x: String,
    pub y: String,
    pub line: Stroke,
    pub band: Option<Band>,
    /// Bins to mark, for example the ones with a single average.
    pub mark: Option<Mark>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub label: String,
    pub lower: String,
    pub upper: String,
    pub fill: Rgba,
}

/// Draws an open circle where the named array equals 1.0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub label: String,
    pub mask: String,
    pub radius_pt: f64,
    pub stroke: Stroke,
}

/// The top-left corner of the legend box, in page points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Legend {
    pub x: f64,
    pub y: f64,
    pub style: TextStyle,
    pub background: Rgba,
}

/// `x` is the left edge and `y` the first baseline. `\n` starts a new line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextBlock {
    pub x: f64,
    pub y: f64,
    pub line_height_pt: f64,
    pub text: String,
    pub style: TextStyle,
}

//! Page-point geometry shared by the layout pass and the three backends.

/// Axis-aligned rectangle in page points. Origin is the top-left of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn from_layout(rect: speckit_format::layout::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
}

/// One path command in page points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathVerb {
    MoveTo {
        x: f64,
        y: f64,
    },
    LineTo {
        x: f64,
        y: f64,
    },
    QuadTo {
        x1: f64,
        y1: f64,
        x: f64,
        y: f64,
    },
    CubicTo {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        x: f64,
        y: f64,
    },
    Close,
}

/// Fill rule for a closed path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

/// Stroke parameters already resolved to page points.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: [u8; 4],
    pub width_pt: f64,
    pub dash_pt: Vec<f64>,
}

/// Format a page coordinate so SVG and PDF stay within 0.001 pt.
pub fn format_pt(value: f64) -> String {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    let mut text = format!("{rounded:.4}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" { "0".to_string() } else { text }
}

/// Circle as four cubic segments. The constant is 4/3 * (sqrt(2) - 1).
pub fn circle_verbs(cx: f64, cy: f64, radius: f64) -> Vec<PathVerb> {
    const K: f64 = 0.552_284_749_830_793_6;
    let k = radius * K;
    vec![
        PathVerb::MoveTo {
            x: cx + radius,
            y: cy,
        },
        PathVerb::CubicTo {
            x1: cx + radius,
            y1: cy + k,
            x2: cx + k,
            y2: cy + radius,
            x: cx,
            y: cy + radius,
        },
        PathVerb::CubicTo {
            x1: cx - k,
            y1: cy + radius,
            x2: cx - radius,
            y2: cy + k,
            x: cx - radius,
            y: cy,
        },
        PathVerb::CubicTo {
            x1: cx - radius,
            y1: cy - k,
            x2: cx - k,
            y2: cy - radius,
            x: cx,
            y: cy - radius,
        },
        PathVerb::CubicTo {
            x1: cx + k,
            y1: cy - radius,
            x2: cx + radius,
            y2: cy - k,
            x: cx + radius,
            y: cy,
        },
        PathVerb::Close,
    ]
}

pub fn rect_verbs(rect: Rect) -> Vec<PathVerb> {
    vec![
        PathVerb::MoveTo {
            x: rect.x,
            y: rect.y,
        },
        PathVerb::LineTo {
            x: rect.right(),
            y: rect.y,
        },
        PathVerb::LineTo {
            x: rect.right(),
            y: rect.bottom(),
        },
        PathVerb::LineTo {
            x: rect.x,
            y: rect.bottom(),
        },
        PathVerb::Close,
    ]
}

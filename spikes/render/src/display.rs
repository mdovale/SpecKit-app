//! Display list produced by one layout pass. Backends only serialize this list.

use crate::geom::{FillRule, PathVerb, Rect, StrokeStyle};

/// One drawing command in page points. Origin is the top-left of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawOp {
    FillRect {
        rect: Rect,
        color: [u8; 4],
    },
    FillPath {
        verbs: Vec<PathVerb>,
        color: [u8; 4],
        rule: FillRule,
        clip: Option<Rect>,
    },
    StrokePath {
        verbs: Vec<PathVerb>,
        stroke: StrokeStyle,
        clip: Option<Rect>,
    },
}

/// Page size plus the ordered drawing commands.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    pub width_pt: f64,
    pub height_pt: f64,
    pub ops: Vec<DrawOp>,
}

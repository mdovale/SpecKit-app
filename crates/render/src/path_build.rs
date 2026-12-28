//! Convert display-list verbs into a tiny-skia path.

use tiny_skia::{Path, PathBuilder};

use crate::geom::PathVerb;

pub fn to_skia_path(verbs: &[PathVerb]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for verb in verbs {
        match *verb {
            PathVerb::MoveTo { x, y } => builder.move_to(x as f32, y as f32),
            PathVerb::LineTo { x, y } => builder.line_to(x as f32, y as f32),
            PathVerb::QuadTo { x1, y1, x, y } => {
                builder.quad_to(x1 as f32, y1 as f32, x as f32, y as f32);
            }
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => builder.cubic_to(
                x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32,
            ),
            PathVerb::Close => builder.close(),
        }
    }
    builder.finish()
}

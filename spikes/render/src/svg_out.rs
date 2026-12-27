//! Serialize the display list as SVG. Coordinates stay in page points.

use crate::display::{DisplayList, DrawOp};
use crate::error::RenderError;
use crate::geom::{FillRule, PathVerb, format_pt};
use crate::xml::xml_escape;

pub fn to_svg(list: &DisplayList, metadata: &[(String, String)]) -> Result<String, RenderError> {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}pt\" height=\"{}pt\" viewBox=\"0 0 {} {}\">\n",
        format_pt(list.width_pt),
        format_pt(list.height_pt),
        format_pt(list.width_pt),
        format_pt(list.height_pt)
    ));
    if !metadata.is_empty() {
        out.push_str("<metadata>\n");
        for (key, value) in metadata {
            out.push_str(&format!(
                "<entry key=\"{}\">{}</entry>\n",
                xml_escape(key),
                xml_escape(value)
            ));
        }
        out.push_str("</metadata>\n");
    }

    let mut clip_id = 0usize;
    for op in &list.ops {
        match op {
            DrawOp::FillRect { rect, color } => {
                out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>\n",
                    format_pt(rect.x),
                    format_pt(rect.y),
                    format_pt(rect.width),
                    format_pt(rect.height),
                    css_color(*color)
                ));
            }
            DrawOp::FillPath {
                verbs,
                color,
                rule,
                clip,
            } => {
                let clip_attr = write_clip(&mut out, &mut clip_id, *clip);
                let fill_rule = match rule {
                    FillRule::NonZero => "nonzero",
                    FillRule::EvenOdd => "evenodd",
                };
                out.push_str(&format!(
                    "<path d=\"{}\" fill=\"{}\" fill-rule=\"{}\"{}/>\n",
                    path_data(verbs),
                    css_color(*color),
                    fill_rule,
                    clip_attr
                ));
            }
            DrawOp::StrokePath {
                verbs,
                stroke,
                clip,
            } => {
                let clip_attr = write_clip(&mut out, &mut clip_id, *clip);
                let dash = if stroke.dash_pt.is_empty() {
                    String::new()
                } else {
                    let parts: Vec<String> =
                        stroke.dash_pt.iter().copied().map(format_pt).collect();
                    format!(" stroke-dasharray=\"{}\"", parts.join(" "))
                };
                out.push_str(&format!(
                    "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"{}{}/>\n",
                    path_data(verbs),
                    css_color(stroke.color),
                    format_pt(stroke.width_pt),
                    dash,
                    clip_attr
                ));
            }
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

fn write_clip(out: &mut String, clip_id: &mut usize, clip: Option<crate::geom::Rect>) -> String {
    let Some(rect) = clip else {
        return String::new();
    };
    let id = *clip_id;
    *clip_id += 1;
    out.push_str(&format!(
        "<clipPath id=\"c{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>\n",
        format_pt(rect.x),
        format_pt(rect.y),
        format_pt(rect.width),
        format_pt(rect.height)
    ));
    format!(" clip-path=\"url(#c{id})\"")
}

fn path_data(verbs: &[PathVerb]) -> String {
    let mut data = String::new();
    for verb in verbs {
        if !data.is_empty() {
            data.push(' ');
        }
        match *verb {
            PathVerb::MoveTo { x, y } => {
                data.push_str(&format!("M {} {}", format_pt(x), format_pt(y)));
            }
            PathVerb::LineTo { x, y } => {
                data.push_str(&format!("L {} {}", format_pt(x), format_pt(y)));
            }
            PathVerb::QuadTo { x1, y1, x, y } => {
                data.push_str(&format!(
                    "Q {} {} {} {}",
                    format_pt(x1),
                    format_pt(y1),
                    format_pt(x),
                    format_pt(y)
                ));
            }
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                data.push_str(&format!(
                    "C {} {} {} {} {} {}",
                    format_pt(x1),
                    format_pt(y1),
                    format_pt(x2),
                    format_pt(y2),
                    format_pt(x),
                    format_pt(y)
                ));
            }
            PathVerb::Close => data.push('Z'),
        }
    }
    data
}

fn css_color(color: [u8; 4]) -> String {
    if color[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
    } else {
        format!(
            "rgba({},{},{},{})",
            color[0],
            color[1],
            color[2],
            format_pt(f64::from(color[3]) / 255.0)
        )
    }
}

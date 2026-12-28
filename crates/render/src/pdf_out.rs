//! Serialize the display list as PDF. The content stream uses the same page points.

use std::collections::BTreeMap;

use pdf_writer::types::LineCapStyle;
use pdf_writer::{Content, Finish, Name, Pdf, Rect as PdfRect, Ref};

use crate::display::{DisplayList, DrawOp};
use crate::error::RenderError;
use crate::geom::{FillRule, PathVerb, rect_verbs};
use crate::xml::xml_escape;

pub fn to_pdf(list: &DisplayList, metadata: &[(String, String)]) -> Result<Vec<u8>, RenderError> {
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let page_id = Ref::new(3);
    let content_id = Ref::new(4);
    let info_id = Ref::new(5);
    let metadata_id = Ref::new(6);

    let alphas = collect_alphas(list);
    let mut alpha_ids = BTreeMap::new();
    let mut alpha_names = BTreeMap::new();
    for (next_id, alpha) in (7..).zip(alphas.iter()) {
        alpha_ids.insert(*alpha, Ref::new(next_id));
        alpha_names.insert(*alpha, gs_name(*alpha));
    }

    let mut content = Content::new();
    content.save_state();
    content.transform([1.0, 0.0, 0.0, -1.0, 0.0, list.height_pt as f32]);
    content.set_line_join(pdf_writer::types::LineJoinStyle::RoundJoin);
    content.set_line_cap(LineCapStyle::RoundCap);

    let mut clip_serial = 0usize;
    for op in &list.ops {
        match op {
            DrawOp::FillRect { rect, color } => {
                content.save_state();
                set_fill(&mut content, *color, &alpha_ids, &alpha_names);
                write_path(&mut content, &rect_verbs(*rect));
                content.fill_nonzero();
                content.restore_state();
            }
            DrawOp::FillPath {
                verbs,
                color,
                rule,
                clip,
            } => {
                content.save_state();
                apply_clip(&mut content, *clip, &mut clip_serial);
                set_fill(&mut content, *color, &alpha_ids, &alpha_names);
                write_path(&mut content, verbs);
                match rule {
                    FillRule::NonZero => content.fill_nonzero(),
                    FillRule::EvenOdd => content.fill_even_odd(),
                };
                content.restore_state();
            }
            DrawOp::StrokePath {
                verbs,
                stroke,
                clip,
            } => {
                content.save_state();
                apply_clip(&mut content, *clip, &mut clip_serial);
                set_stroke(&mut content, stroke.color, &alpha_ids, &alpha_names);
                content.set_line_width(stroke.width_pt as f32);
                if stroke.dash_pt.is_empty() {
                    content.set_dash_pattern([], 0.0);
                } else {
                    content.set_dash_pattern(stroke.dash_pt.iter().map(|v| *v as f32), 0.0);
                }
                write_path(&mut content, verbs);
                content.stroke();
                content.restore_state();
            }
        }
    }
    content.restore_state();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id)
        .pages(pages_id)
        .metadata(metadata_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    {
        let mut page = pdf.page(page_id);
        page.parent(pages_id);
        page.media_box(PdfRect::new(
            0.0,
            0.0,
            list.width_pt as f32,
            list.height_pt as f32,
        ));
        page.contents(content_id);
        let mut resources = page.resources();
        if !alpha_ids.is_empty() {
            let mut states = resources.ext_g_states();
            for (alpha, id) in &alpha_ids {
                states.pair(Name(alpha_names[alpha].as_bytes()), *id);
            }
        }
        resources.finish();
        page.finish();
    }

    pdf.stream(content_id, &content.finish());

    for (alpha, id) in &alpha_ids {
        let value = f32::from(*alpha) / 255.0;
        pdf.ext_graphics(*id)
            .stroking_alpha(value)
            .non_stroking_alpha(value);
    }

    let xmp = xmp_packet(metadata);
    pdf.metadata(metadata_id, xmp.as_bytes());

    {
        let mut info = pdf.document_info(info_id);
        info.producer(pdf_writer::TextStr("speckit-render"));
        for (key, value) in metadata {
            match key.as_str() {
                "Title" | "title" => {
                    info.title(pdf_writer::TextStr(value));
                }
                "Author" | "author" => {
                    info.author(pdf_writer::TextStr(value));
                }
                "Subject" | "subject" => {
                    info.subject(pdf_writer::TextStr(value));
                }
                "Keywords" | "keywords" => {
                    info.keywords(pdf_writer::TextStr(value));
                }
                "Creator" | "creator" => {
                    info.creator(pdf_writer::TextStr(value));
                }
                _ => {}
            }
        }
        info.finish();
    }

    Ok(pdf.finish())
}

fn collect_alphas(list: &DisplayList) -> Vec<u8> {
    let mut alphas = Vec::new();
    for op in &list.ops {
        let alpha = match op {
            DrawOp::FillRect { color, .. } | DrawOp::FillPath { color, .. } => color[3],
            DrawOp::StrokePath { stroke, .. } => stroke.color[3],
        };
        if alpha != 255 && !alphas.contains(&alpha) {
            alphas.push(alpha);
        }
    }
    alphas.sort_unstable();
    alphas
}

fn gs_name(alpha: u8) -> String {
    format!("GS{alpha}")
}

fn set_fill(
    content: &mut Content,
    color: [u8; 4],
    alpha_ids: &BTreeMap<u8, Ref>,
    alpha_names: &BTreeMap<u8, String>,
) {
    content.set_fill_rgb(
        f32::from(color[0]) / 255.0,
        f32::from(color[1]) / 255.0,
        f32::from(color[2]) / 255.0,
    );
    if color[3] != 255 && alpha_ids.contains_key(&color[3]) {
        content.set_parameters(Name(alpha_names[&color[3]].as_bytes()));
    }
}

fn set_stroke(
    content: &mut Content,
    color: [u8; 4],
    alpha_ids: &BTreeMap<u8, Ref>,
    alpha_names: &BTreeMap<u8, String>,
) {
    content.set_stroke_rgb(
        f32::from(color[0]) / 255.0,
        f32::from(color[1]) / 255.0,
        f32::from(color[2]) / 255.0,
    );
    if color[3] != 255 && alpha_ids.contains_key(&color[3]) {
        content.set_parameters(Name(alpha_names[&color[3]].as_bytes()));
    }
}

fn apply_clip(content: &mut Content, clip: Option<crate::geom::Rect>, _serial: &mut usize) {
    if let Some(rect) = clip {
        write_path(content, &rect_verbs(rect));
        content.clip_nonzero();
        content.end_path();
    }
}

fn write_path(content: &mut Content, verbs: &[PathVerb]) {
    let mut current = (0.0, 0.0);
    for verb in verbs {
        match *verb {
            PathVerb::MoveTo { x, y } => {
                content.move_to(x as f32, y as f32);
                current = (x, y);
            }
            PathVerb::LineTo { x, y } => {
                content.line_to(x as f32, y as f32);
                current = (x, y);
            }
            PathVerb::QuadTo { x1, y1, x, y } => {
                // PDF has no quadratic operator. Elevate to a cubic.
                let (cx, cy) = current;
                let c1x = cx + 2.0 / 3.0 * (x1 - cx);
                let c1y = cy + 2.0 / 3.0 * (y1 - cy);
                let c2x = x + 2.0 / 3.0 * (x1 - x);
                let c2y = y + 2.0 / 3.0 * (y1 - y);
                content.cubic_to(
                    c1x as f32, c1y as f32, c2x as f32, c2y as f32, x as f32, y as f32,
                );
                current = (x, y);
            }
            PathVerb::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                content.cubic_to(
                    x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32,
                );
                current = (x, y);
            }
            PathVerb::Close => {
                content.close_path();
            }
        }
    }
}

fn xmp_packet(metadata: &[(String, String)]) -> String {
    let mut body = String::new();
    for (key, value) in metadata {
        body.push_str(&format!(
            "<rdf:li rdf:parseType=\"Resource\">\
             <speckit:key>{}</speckit:key>\
             <speckit:value>{}</speckit:value>\
             </rdf:li>",
            xml_escape(key),
            xml_escape(value)
        ));
    }
    format!(
        "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:speckit=\"https://example.invalid/speckit/1.0/\">\
         <speckit:entries><rdf:Seq>{body}</rdf:Seq></speckit:entries>\
         </rdf:Description></rdf:RDF></x:xmpmeta>\
         <?xpacket end=\"w\"?>"
    )
}

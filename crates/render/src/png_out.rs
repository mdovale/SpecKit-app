//! Rasterize the display list and write a PNG. Scale changes pixels, not layout.

use png::{BitDepth, ColorType, Compression, Encoder};
use tiny_skia::{
    FillRule as SkFillRule, LineCap, LineJoin, Mask, Paint, Pixmap, Stroke, StrokeDash, Transform,
};

use crate::display::{DisplayList, DrawOp};
use crate::error::RenderError;
use crate::geom::{FillRule, Rect, rect_verbs};
use crate::path_build::to_skia_path;

pub fn to_png(
    list: &DisplayList,
    metadata: &[(String, String)],
    scale: f64,
) -> Result<Vec<u8>, RenderError> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(RenderError::InvalidScale { scale });
    }
    let width = pixel_count(list.width_pt, scale)?;
    let height = pixel_count(list.height_pt, scale)?;
    let mut pixmap = Pixmap::new(width, height).ok_or(RenderError::InvalidPixelSize)?;
    let transform = Transform::from_scale(scale as f32, scale as f32);

    for op in &list.ops {
        match op {
            DrawOp::FillRect { rect, color } => {
                let path =
                    to_skia_path(&rect_verbs(*rect)).ok_or_else(|| encode_err("empty rect"))?;
                fill_path(
                    &mut pixmap,
                    &path,
                    *color,
                    FillRule::NonZero,
                    transform,
                    None,
                )?;
            }
            DrawOp::FillPath {
                verbs,
                color,
                rule,
                clip,
            } => {
                let Some(path) = to_skia_path(verbs) else {
                    continue;
                };
                let mask = clip_mask(width, height, *clip, transform)?;
                fill_path(&mut pixmap, &path, *color, *rule, transform, mask.as_ref())?;
            }
            DrawOp::StrokePath {
                verbs,
                stroke,
                clip,
            } => {
                let Some(path) = to_skia_path(verbs) else {
                    continue;
                };
                let mask = clip_mask(width, height, *clip, transform)?;
                let mut paint = Paint::default();
                paint.set_color_rgba8(
                    stroke.color[0],
                    stroke.color[1],
                    stroke.color[2],
                    stroke.color[3],
                );
                paint.anti_alias = true;
                let mut sk_stroke = Stroke {
                    width: stroke.width_pt as f32,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                if stroke.dash_pt.len() >= 2 {
                    let dashes: Vec<f32> = stroke.dash_pt.iter().map(|v| *v as f32).collect();
                    sk_stroke.dash = StrokeDash::new(dashes, 0.0);
                }
                pixmap.stroke_path(&path, &paint, &sk_stroke, transform, mask.as_ref());
            }
        }
    }

    encode_png(width, height, pixmap.data(), metadata)
}

fn pixel_count(points: f64, scale: f64) -> Result<u32, RenderError> {
    let pixels = (points * scale).round();
    if !pixels.is_finite() || pixels < 1.0 || pixels > f64::from(u32::MAX) {
        return Err(RenderError::InvalidPixelSize);
    }
    Ok(pixels as u32)
}

fn fill_path(
    pixmap: &mut Pixmap,
    path: &tiny_skia::Path,
    color: [u8; 4],
    rule: FillRule,
    transform: Transform,
    mask: Option<&Mask>,
) -> Result<(), RenderError> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    let fill_rule = match rule {
        FillRule::NonZero => SkFillRule::Winding,
        FillRule::EvenOdd => SkFillRule::EvenOdd,
    };
    pixmap.fill_path(path, &paint, fill_rule, transform, mask);
    Ok(())
}

fn clip_mask(
    width: u32,
    height: u32,
    clip: Option<Rect>,
    transform: Transform,
) -> Result<Option<Mask>, RenderError> {
    let Some(rect) = clip else {
        return Ok(None);
    };
    let mut mask = Mask::new(width, height).ok_or(RenderError::InvalidPixelSize)?;
    let path = to_skia_path(&rect_verbs(rect)).ok_or_else(|| encode_err("empty clip"))?;
    mask.fill_path(&path, SkFillRule::Winding, true, transform);
    Ok(Some(mask))
}

fn encode_png(
    width: u32,
    height: u32,
    premul: &[u8],
    metadata: &[(String, String)],
) -> Result<Vec<u8>, RenderError> {
    let mut rgba = Vec::with_capacity(premul.len());
    for pixel in premul.as_chunks::<4>().0 {
        let a = pixel[3];
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(pixel);
        } else {
            rgba.push(unpremul(pixel[0], a));
            rgba.push(unpremul(pixel[1], a));
            rgba.push(unpremul(pixel[2], a));
            rgba.push(a);
        }
    }

    let mut bytes = Vec::new();
    {
        let mut encoder = Encoder::new(&mut bytes, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(Compression::Balanced);
        for (key, value) in metadata {
            encoder
                .add_itxt_chunk(png_keyword(key)?, value.clone())
                .map_err(|err| encode_err(&err.to_string()))?;
        }
        let mut writer = encoder
            .write_header()
            .map_err(|err| encode_err(&err.to_string()))?;
        writer
            .write_image_data(&rgba)
            .map_err(|err| encode_err(&err.to_string()))?;
        writer
            .finish()
            .map_err(|err| encode_err(&err.to_string()))?;
    }
    Ok(bytes)
}

fn unpremul(channel: u8, alpha: u8) -> u8 {
    let value = (u16::from(channel) * 255 + u16::from(alpha) / 2) / u16::from(alpha);
    value.min(255) as u8
}

fn png_keyword(key: &str) -> Result<String, RenderError> {
    if key.is_empty() || key.len() > 79 {
        return Err(RenderError::Encode {
            format: "png",
            reason: format!("metadata key '{key}' must be 1 to 79 characters"),
        });
    }
    if key.starts_with(' ') || key.ends_with(' ') || key.contains("  ") {
        return Err(RenderError::Encode {
            format: "png",
            reason: format!("metadata key '{key}' has invalid spaces"),
        });
    }
    Ok(key.to_string())
}

fn encode_err(reason: &str) -> RenderError {
    RenderError::Encode {
        format: "png",
        reason: reason.to_string(),
    }
}

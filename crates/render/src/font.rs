//! Font loading, SHA-256 checks, shaping and glyph outlines.

use std::collections::BTreeMap;

use rustybuzz::{Face, UnicodeBuffer};
use sha2::{Digest, Sha256};
use speckit_format::layout::FontRef;
use ttf_parser::{GlyphId, OutlineBuilder};

use crate::error::RenderError;
use crate::geom::PathVerb;

/// Font bytes supplied by the caller, keyed by `FontRef.id`.
pub type FontBytes = BTreeMap<String, Vec<u8>>;

pub struct LoadedFont {
    pub id: String,
    pub bytes: Vec<u8>,
    pub units_per_em: f64,
    pub ascender: f64,
}

impl LoadedFont {
    pub fn parse(id: String, bytes: Vec<u8>) -> Result<Self, RenderError> {
        let face = ttf_parser::Face::parse(&bytes, 0).map_err(|err| RenderError::InvalidFont {
            id: id.clone(),
            reason: format!("{err:?}"),
        })?;
        Ok(Self {
            id,
            units_per_em: f64::from(face.units_per_em()),
            ascender: f64::from(face.ascender()),
            bytes,
        })
    }

    pub fn ascent_pt(&self, size_pt: f64) -> f64 {
        self.ascender * size_pt / self.units_per_em
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn load_fonts(
    declared: &[FontRef],
    supplied: &FontBytes,
) -> Result<BTreeMap<String, LoadedFont>, RenderError> {
    let mut loaded = BTreeMap::new();
    for font_ref in declared {
        let bytes = supplied
            .get(&font_ref.id)
            .ok_or_else(|| RenderError::MissingFont {
                id: font_ref.id.clone(),
            })?;
        let actual = sha256_hex(bytes);
        if !actual.eq_ignore_ascii_case(&font_ref.sha256) {
            return Err(RenderError::FontHashMismatch {
                id: font_ref.id.clone(),
                expected: font_ref.sha256.clone(),
                actual,
            });
        }
        let font = LoadedFont::parse(font_ref.id.clone(), bytes.clone())?;
        loaded.insert(font_ref.id.clone(), font);
    }
    Ok(loaded)
}

pub fn require_glyphs(font: &LoadedFont, text: &str) -> Result<(), RenderError> {
    let face = ttf_parser::Face::parse(&font.bytes, 0).map_err(|err| RenderError::InvalidFont {
        id: font.id.clone(),
        reason: format!("{err:?}"),
    })?;
    for character in text.chars() {
        if character == '\n' {
            continue;
        }
        if face.glyph_index(character).is_none() {
            return Err(RenderError::MissingGlyph {
                font_id: font.id.clone(),
                character,
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    pub x_advance: f64,
    pub x_offset: f64,
    pub y_offset: f64,
}

pub fn shape_text(font: &LoadedFont, text: &str) -> Result<Vec<ShapedGlyph>, RenderError> {
    require_glyphs(font, text)?;
    let face = Face::from_slice(&font.bytes, 0).ok_or_else(|| RenderError::InvalidFont {
        id: font.id.clone(),
        reason: "rustybuzz could not read the face".to_string(),
    })?;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let mut glyphs = Vec::with_capacity(shaped.len());
    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        if info.glyph_id == 0 {
            let cluster = info.cluster as usize;
            let character = text[cluster..].chars().next().unwrap_or('\u{FFFD}');
            return Err(RenderError::MissingGlyph {
                font_id: font.id.clone(),
                character,
            });
        }
        glyphs.push(ShapedGlyph {
            glyph_id: info.glyph_id,
            x_advance: f64::from(position.x_advance),
            x_offset: f64::from(position.x_offset),
            y_offset: f64::from(position.y_offset),
        });
    }
    Ok(glyphs)
}

pub fn text_width(font: &LoadedFont, text: &str, size_pt: f64) -> Result<f64, RenderError> {
    let glyphs = shape_text(font, text)?;
    let advance: f64 = glyphs.iter().map(|glyph| glyph.x_advance).sum();
    Ok(advance * size_pt / font.units_per_em)
}

struct OutlineSink {
    verbs: Vec<PathVerb>,
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    rotate_up: bool,
}

impl OutlineSink {
    fn map_point(&self, x: f32, y: f32) -> (f64, f64) {
        let gx = f64::from(x) * self.scale;
        let gy = f64::from(y) * self.scale;
        if self.rotate_up {
            // Advance runs up the page; the glyph's up direction runs left.
            (self.origin_x - gy, self.origin_y - gx)
        } else {
            (self.origin_x + gx, self.origin_y - gy)
        }
    }
}

impl OutlineBuilder for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map_point(x, y);
        self.verbs.push(PathVerb::MoveTo { x, y });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map_point(x, y);
        self.verbs.push(PathVerb::LineTo { x, y });
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.map_point(x1, y1);
        let (x, y) = self.map_point(x, y);
        self.verbs.push(PathVerb::QuadTo { x1, y1, x, y });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.map_point(x1, y1);
        let (x2, y2) = self.map_point(x2, y2);
        let (x, y) = self.map_point(x, y);
        self.verbs.push(PathVerb::CubicTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        });
    }

    fn close(&mut self) {
        self.verbs.push(PathVerb::Close);
    }
}

/// Place shaped glyphs as filled outlines. `rotate_up` draws a y-axis title.
pub fn outline_text(
    font: &LoadedFont,
    text: &str,
    size_pt: f64,
    origin_x: f64,
    origin_y: f64,
    rotate_up: bool,
) -> Result<Vec<PathVerb>, RenderError> {
    let glyphs = shape_text(font, text)?;
    let face = ttf_parser::Face::parse(&font.bytes, 0).map_err(|err| RenderError::InvalidFont {
        id: font.id.clone(),
        reason: format!("{err:?}"),
    })?;
    let scale = size_pt / font.units_per_em;
    let mut verbs = Vec::new();
    let mut pen = 0.0;
    for glyph in glyphs {
        let mut sink = OutlineSink {
            verbs: Vec::new(),
            origin_x: if rotate_up {
                origin_x
            } else {
                origin_x + (pen + glyph.x_offset) * scale
            },
            origin_y: if rotate_up {
                origin_y - (pen + glyph.x_offset) * scale
            } else {
                origin_y - glyph.y_offset * scale
            },
            scale,
            rotate_up,
        };
        if rotate_up {
            sink.origin_x -= glyph.y_offset * scale;
        }
        face.outline_glyph(GlyphId(glyph.glyph_id as u16), &mut sink);
        verbs.append(&mut sink.verbs);
        pen += glyph.x_advance;
    }
    Ok(verbs)
}

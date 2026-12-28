//! Page renderer: one layout, drawn to PNG, SVG and PDF.
//!
//! `render` builds one display list in page points. `to_png`, `to_svg` and
//! `to_pdf` only serialize that list. PNG scale changes the pixel count and
//! never the layout.
//!
//! Text is shaped with rustybuzz and drawn as glyph outlines in every format,
//! so placement cannot drift between backends. The outlines make the text
//! unselectable. Font embedding is an open question.
//!
//! The renderer draws arrays the engine supplied. It never computes a
//! spectrum, an error bar, a square root of a PSD, or a decimated series.

#![forbid(unsafe_code)]

mod display;
mod error;
mod font;
mod geom;
mod layout_pass;
mod path_build;
mod pdf_out;
mod png_out;
mod svg_out;
mod ticks;
mod validate;
mod xml;

use speckit_format::Arrays;
use speckit_format::layout::FigureLayout;

pub use display::{DisplayList, DrawOp};
pub use error::RenderError;
pub use font::FontBytes;
pub use geom::{FillRule, PathVerb, Rect, StrokeStyle, format_pt};
pub use layout_pass::{BinNote, RenderReport, TextOverhang};
pub use ticks::{AxisTicks, Tick, axis_ticks};

/// DejaVu Sans, the font of the default page. Its license is next to the file.
pub const DEFAULT_FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
/// SHA-256 of [`DEFAULT_FONT`], as stored in a session's `FontRef`.
pub const DEFAULT_FONT_SHA256: &str =
    "3fdf69cabf06049ea70a00b5919340e2ce1e6d02b0cc3c4b44fb6801bd1e0d22";
/// Written to every session layout this renderer draws.
pub const RENDERER_VERSION: &str = "speckit-render/1";

/// One laid-out page: the display list, the render report and the metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub display_list: DisplayList,
    pub report: RenderReport,
    pub metadata: Vec<(String, String)>,
}

/// Build one display list from the layout, the engine arrays and the fonts.
///
/// `fonts` maps each `FontRef.id` to the font file bytes. The SHA-256 of those
/// bytes must match `FontRef.sha256`. `metadata` is an ordered list of
/// key/value strings written to every export.
///
/// The layout type has no frame, tick or legend-border color. Ticks and the
/// frame use the axis tick color. The legend border uses the legend text color.
pub fn render(
    layout: &FigureLayout,
    arrays: &Arrays,
    fonts: &FontBytes,
    metadata: &[(String, String)],
) -> Result<Page, RenderError> {
    validate::validate(layout, arrays, fonts)?;
    xml::check_metadata(metadata, "render")?;
    let loaded = font::load_fonts(&layout.fonts, fonts)?;
    let (display_list, report) = layout_pass::build_display_list(layout, arrays, &loaded)?;
    Ok(Page {
        display_list,
        report,
        metadata: metadata.to_vec(),
    })
}

/// Rasterize `page` at `scale` pixels per point and write a PNG.
pub fn to_png(page: &Page, scale: f64) -> Result<Vec<u8>, RenderError> {
    xml::check_metadata(&page.metadata, "png")?;
    png_out::to_png(&page.display_list, &page.metadata, scale)
}

/// Serialize `page` as SVG in page points.
pub fn to_svg(page: &Page) -> Result<String, RenderError> {
    xml::check_metadata(&page.metadata, "svg")?;
    svg_out::to_svg(&page.display_list, &page.metadata)
}

/// Serialize `page` as a one-page PDF. Text is outlines, not embedded fonts.
pub fn to_pdf(page: &Page) -> Result<Vec<u8>, RenderError> {
    xml::check_metadata(&page.metadata, "pdf")?;
    pdf_out::to_pdf(&page.display_list, &page.metadata)
}

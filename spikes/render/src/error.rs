//! Errors from layout validation, font checks and export.

use std::fmt;

/// Why a page could not be built or serialized.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderError {
    /// A layout field is missing, non-finite or out of range.
    InvalidLayout { field: String, reason: String },
    /// The layout names a font id that the caller did not supply.
    MissingFont { id: String },
    /// The supplied bytes do not match `FontRef.sha256`.
    FontHashMismatch {
        id: String,
        expected: String,
        actual: String,
    },
    /// The bytes are not a font this renderer can parse.
    InvalidFont { id: String, reason: String },
    /// The font has no glyph for this character.
    MissingGlyph { font_id: String, character: char },
    /// A series, band or mark names an array that is not in the result.
    UnknownArray { name: String },
    /// Two arrays named by one series have different lengths.
    ArrayLengthMismatch {
        left: String,
        left_len: usize,
        right: String,
        right_len: usize,
    },
    /// PNG scale is not a positive finite number.
    InvalidScale { scale: f64 },
    /// The raster size overflowed or was zero.
    InvalidPixelSize,
    /// A backend failed while writing bytes.
    Encode {
        format: &'static str,
        reason: String,
    },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLayout { field, reason } => {
                write!(f, "invalid layout field {field}: {reason}")
            }
            Self::MissingFont { id } => write!(f, "missing font '{id}'"),
            Self::FontHashMismatch {
                id,
                expected,
                actual,
            } => write!(f, "font '{id}' SHA-256 is {actual}, expected {expected}"),
            Self::InvalidFont { id, reason } => {
                write!(f, "font '{id}' cannot be parsed: {reason}")
            }
            Self::MissingGlyph { font_id, character } => write!(
                f,
                "font '{font_id}' has no glyph for '{character}' (U+{:04X})",
                *character as u32
            ),
            Self::UnknownArray { name } => write!(f, "unknown array '{name}'"),
            Self::ArrayLengthMismatch {
                left,
                left_len,
                right,
                right_len,
            } => write!(
                f,
                "array '{left}' has length {left_len}, '{right}' has length {right_len}"
            ),
            Self::InvalidScale { scale } => {
                write!(f, "PNG scale must be positive and finite, got {scale}")
            }
            Self::InvalidPixelSize => write!(f, "PNG pixel size is empty or too large"),
            Self::Encode { format, reason } => {
                write!(f, "{format} encode failed: {reason}")
            }
        }
    }
}

impl std::error::Error for RenderError {}

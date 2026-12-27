//! XML 1.0 character checks and escaping for metadata.

use crate::error::RenderError;

/// True when XML 1.0 allows this character in text.
pub fn xml10_char(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000D}'
            | '\u{0020}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}'
    )
}

/// Reject metadata that XML 1.0 cannot carry.
pub fn check_metadata(
    metadata: &[(String, String)],
    format: &'static str,
) -> Result<(), RenderError> {
    for (key, value) in metadata {
        check_text(key, format)?;
        check_text(value, format)?;
    }
    Ok(())
}

fn check_text(text: &str, format: &'static str) -> Result<(), RenderError> {
    for character in text.chars() {
        if !xml10_char(character) {
            return Err(RenderError::Encode {
                format,
                reason: format!(
                    "metadata contains U+{:04X}, which XML 1.0 forbids",
                    character as u32
                ),
            });
        }
    }
    Ok(())
}

pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(character),
        }
    }
    out
}

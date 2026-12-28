//! CSV and TSV decoding with exact float64 parsing.
//!
//! Each data row is parsed straight into the float64 columns. The running
//! value count is checked against the cap as each row arrives. After the
//! cap is passed, remaining rows are scanned only to report the requested
//! count. A leading UTF-8 byte order mark is stripped.

use crate::import::{CsvHeader, DecodeOptions};
use crate::import_error::ImportError;

#[derive(Clone, Debug)]
pub struct Table {
    pub columns: Vec<Vec<f64>>,
    pub names: Vec<String>,
}

pub fn parse_table(
    bytes: &[u8],
    delimiter: u8,
    options: &DecodeOptions,
    max_values: u64,
) -> Result<Table, ImportError> {
    let bytes = strip_bom(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::Malformed {
        reason: "CSV/TSV is not UTF-8".into(),
    })?;
    let mut rows = RowIter::new(text, delimiter);
    let first = rows.next_fields()?.ok_or(ImportError::Malformed {
        reason: "CSV/TSV has no rows".into(),
    })?;
    let header_present = match options.csv_header {
        CsvHeader::Present => true,
        CsvHeader::Absent => false,
        CsvHeader::Detect => !fields_are_numeric(&first),
    };
    let (names, first_data) = if header_present {
        let data = rows.next_fields()?.ok_or(ImportError::Malformed {
            reason: "CSV/TSV header is present but there is no data row".into(),
        })?;
        if first.len() != data.len() {
            return Err(ImportError::Malformed {
                reason: "CSV/TSV header width does not match the data".into(),
            });
        }
        (first, Some(data))
    } else {
        let names = (0..first.len()).map(|i| i.to_string()).collect();
        (names, Some(first))
    };
    let width = names.len();
    if width == 0 {
        return Err(ImportError::Malformed {
            reason: "CSV/TSV row has no columns".into(),
        });
    }
    if width as u64 > max_values {
        return Err(ImportError::OverLimit {
            requested: width as u64,
            allowed: max_values,
        });
    }
    let mut columns = vec![Vec::new(); width];
    let mut requested = 0_u64;
    let mut pending = first_data;
    loop {
        let row = match pending.take() {
            Some(row) => row,
            None => match rows.next_fields()? {
                Some(row) => row,
                None => break,
            },
        };
        if row.len() != width {
            return Err(ImportError::Malformed {
                reason: format!("CSV/TSV row has {} columns, expected {width}", row.len()),
            });
        }
        requested = requested
            .checked_add(width as u64)
            .ok_or(ImportError::Malformed {
                reason: "CSV/TSV value count overflows".into(),
            })?;
        if requested > max_values {
            while let Some(next_width) = rows.next_width()? {
                if next_width != width {
                    return Err(ImportError::Malformed {
                        reason: format!("CSV/TSV row has {next_width} columns, expected {width}"),
                    });
                }
                requested = requested
                    .checked_add(width as u64)
                    .ok_or(ImportError::Malformed {
                        reason: "CSV/TSV value count overflows".into(),
                    })?;
            }
            return Err(ImportError::OverLimit {
                requested,
                allowed: max_values,
            });
        }
        for (c, cell) in row.iter().enumerate() {
            columns[c].push(parse_f64_exact(cell)?);
        }
    }
    if columns[0].is_empty() {
        return Err(ImportError::Malformed {
            reason: "CSV/TSV has no data rows".into(),
        });
    }
    Ok(Table { columns, names })
}

pub fn column_index(table: &Table, channel: Option<&str>) -> Result<usize, ImportError> {
    match channel {
        None => {
            if table.columns.len() == 1 {
                Ok(0)
            } else {
                Err(ImportError::UnknownChannel {
                    channel: "(none)".into(),
                })
            }
        }
        Some(name) => {
            if let Some(index) = table.names.iter().position(|n| n == name) {
                return Ok(index);
            }
            if let Ok(index) = name.parse::<usize>()
                && index < table.columns.len()
            {
                return Ok(index);
            }
            Err(ImportError::UnknownChannel {
                channel: name.to_string(),
            })
        }
    }
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        &bytes[3..]
    } else {
        bytes
    }
}

struct RowIter<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    delimiter: char,
    finished: bool,
}

impl<'a> RowIter<'a> {
    fn new(text: &'a str, delimiter: u8) -> Self {
        Self {
            chars: text.chars().peekable(),
            delimiter: delimiter as char,
            finished: false,
        }
    }

    fn next_fields(&mut self) -> Result<Option<Vec<String>>, ImportError> {
        loop {
            match self.read_row()? {
                None => return Ok(None),
                Some(row) if row.len() == 1 && row[0].is_empty() => continue,
                Some(row) => return Ok(Some(row)),
            }
        }
    }

    fn next_width(&mut self) -> Result<Option<usize>, ImportError> {
        loop {
            match self.read_width()? {
                None => return Ok(None),
                Some((1, true)) => continue,
                Some((width, _)) => return Ok(Some(width)),
            }
        }
    }

    fn read_row(&mut self) -> Result<Option<Vec<String>>, ImportError> {
        if self.finished {
            return Ok(None);
        }
        let mut row = Vec::new();
        let mut field = String::new();
        let mut in_quotes = false;
        let mut saw_any = false;
        while let Some(ch) = self.chars.next() {
            saw_any = true;
            if in_quotes {
                if ch == '"' {
                    if self.chars.peek() == Some(&'"') {
                        self.chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(ch);
                }
                continue;
            }
            if ch == '"' {
                in_quotes = true;
                continue;
            }
            if ch == self.delimiter {
                row.push(field.trim().to_string());
                field.clear();
                continue;
            }
            if ch == '\n' || ch == '\r' {
                if ch == '\r' && self.chars.peek() == Some(&'\n') {
                    self.chars.next();
                }
                row.push(field.trim().to_string());
                return Ok(Some(row));
            }
            field.push(ch);
        }
        if in_quotes {
            return Err(ImportError::Malformed {
                reason: "CSV/TSV quoted field is unterminated".into(),
            });
        }
        self.finished = true;
        if saw_any && (!field.is_empty() || !row.is_empty()) {
            row.push(field.trim().to_string());
            return Ok(Some(row));
        }
        Ok(None)
    }

    fn read_width(&mut self) -> Result<Option<(usize, bool)>, ImportError> {
        if self.finished {
            return Ok(None);
        }
        let mut width = 0_usize;
        let mut field_blank = true;
        let mut in_quotes = false;
        let mut saw_any = false;
        while let Some(ch) = self.chars.next() {
            saw_any = true;
            if in_quotes {
                if ch == '"' {
                    if self.chars.peek() == Some(&'"') {
                        self.chars.next();
                        field_blank = false;
                    } else {
                        in_quotes = false;
                    }
                } else if !ch.is_whitespace() {
                    field_blank = false;
                }
                continue;
            }
            if ch == '"' {
                in_quotes = true;
                continue;
            }
            if ch == self.delimiter {
                width += 1;
                field_blank = true;
                continue;
            }
            if ch == '\n' || ch == '\r' {
                if ch == '\r' && self.chars.peek() == Some(&'\n') {
                    self.chars.next();
                }
                width += 1;
                let blank_line = width == 1 && field_blank;
                return Ok(Some((width, blank_line)));
            }
            if !ch.is_whitespace() {
                field_blank = false;
            }
        }
        if in_quotes {
            return Err(ImportError::Malformed {
                reason: "CSV/TSV quoted field is unterminated".into(),
            });
        }
        self.finished = true;
        if saw_any {
            width += 1;
            let blank_line = width == 1 && field_blank;
            if blank_line {
                return Ok(None);
            }
            return Ok(Some((width, false)));
        }
        Ok(None)
    }
}

fn fields_are_numeric(row: &[String]) -> bool {
    !row.is_empty() && row.iter().all(|cell| cell_is_number(cell))
}

/// True when `cell` is a number. Header detection asks only this question.
///
/// An integer that float64 cannot store, such as `9007199254740993`, is still
/// a number here. Data parsing then refuses it with `InexactInteger`. Tokens
/// with `_`, such as `1_0`, and non-ASCII digits are not numbers.
fn cell_is_number(cell: &str) -> bool {
    if cell.is_empty() || cell.contains('_') || !cell.is_ascii() {
        return false;
    }
    cell.parse::<f64>().is_ok()
}

/// Parse a float64. Integer tokens must convert back to the same integer.
pub fn parse_f64_exact(token: &str) -> Result<f64, ImportError> {
    if token.is_empty() {
        return Err(ImportError::Malformed {
            reason: "empty numeric field".into(),
        });
    }
    let value: f64 = token.parse().map_err(|_| ImportError::Malformed {
        reason: format!("field '{token}' is not a float64"),
    })?;
    if looks_like_integer(token) {
        if let Ok(as_i) = token.parse::<i128>() {
            if (value as i128) != as_i || !integer_fits_f64(as_i) {
                return Err(ImportError::InexactInteger {
                    value: token.to_string(),
                });
            }
        } else if let Ok(as_u) = token.parse::<u128>()
            && ((value as u128) != as_u || as_u > (1_u128 << 53))
        {
            // Values above 2^53 may still be exact powers of two.
            if format_u128_from_f64(value) != as_u {
                return Err(ImportError::InexactInteger {
                    value: token.to_string(),
                });
            }
        }
    }
    Ok(value)
}

fn looks_like_integer(token: &str) -> bool {
    let bytes = token.as_bytes();
    let start = if bytes.first() == Some(&b'+') || bytes.first() == Some(&b'-') {
        1
    } else {
        0
    };
    start < bytes.len() && bytes[start..].iter().all(|b| b.is_ascii_digit())
}

fn integer_fits_f64(value: i128) -> bool {
    let as_f = value as f64;
    as_f as i128 == value
}

fn format_u128_from_f64(value: f64) -> u128 {
    value as u128
}

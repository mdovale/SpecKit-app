//! NumPy `.npy` headers and little-endian `<f8` writers.
//!
//! Format versions 1, 2 and 3. The host reads 1-D and 2-D arrays of float
//! and integer types. Object, pickle and complex arrays are rejected.

use crate::import_error::ImportError;

const MAGIC: &[u8] = b"\x93NUMPY";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarKind {
    F4,
    F8,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dtype {
    pub descr: String,
    pub endian: Endian,
    pub kind: ScalarKind,
    pub itemsize: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpyHeader {
    pub dtype: Dtype,
    pub fortran_order: bool,
    pub shape: Vec<u64>,
    pub data_offset: usize,
}

impl NpyHeader {
    pub fn element_count(&self) -> Result<u64, ImportError> {
        let mut count = 1_u64;
        for dim in &self.shape {
            count = count.checked_mul(*dim).ok_or(ImportError::Malformed {
                reason: "npy shape product overflows".into(),
            })?;
        }
        Ok(count)
    }

    pub fn payload_bytes(&self) -> Result<u64, ImportError> {
        self.element_count()?
            .checked_mul(self.dtype.itemsize as u64)
            .ok_or(ImportError::Malformed {
                reason: "npy payload size overflows".into(),
            })
    }
}

/// Parse the header and return it. Does not read sample values.
pub fn parse_header(bytes: &[u8]) -> Result<NpyHeader, ImportError> {
    if bytes.len() < 8 {
        return Err(ImportError::Truncated {
            reason: "npy magic is incomplete".into(),
        });
    }
    if &bytes[..6] != MAGIC {
        return Err(ImportError::Malformed {
            reason: "file is not a .npy array".into(),
        });
    }
    let major = bytes[6];
    let minor = bytes[7];
    if minor != 0 || !(1..=3).contains(&major) {
        return Err(ImportError::Unsupported {
            reason: format!("npy version {major}.{minor} is not supported"),
        });
    }
    let (header_len, header_start): (usize, usize) = if major == 1 {
        if bytes.len() < 10 {
            return Err(ImportError::Truncated {
                reason: "npy v1 header length is incomplete".into(),
            });
        }
        let len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        (len, 10)
    } else {
        if bytes.len() < 12 {
            return Err(ImportError::Truncated {
                reason: "npy v2/v3 header length is incomplete".into(),
            });
        }
        let len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        (len, 12)
    };
    let header_end = header_start
        .checked_add(header_len)
        .ok_or(ImportError::Malformed {
            reason: "npy header length overflows".into(),
        })?;
    if bytes.len() < header_end {
        return Err(ImportError::Truncated {
            reason: "npy header is incomplete".into(),
        });
    }
    let header_bytes = &bytes[header_start..header_end];
    let header_text = if major == 3 {
        std::str::from_utf8(header_bytes).map_err(|_| ImportError::Malformed {
            reason: "npy v3 header is not UTF-8".into(),
        })?
    } else {
        // v1 and v2 headers are Latin-1. Every supported field is ASCII.
        if header_bytes.iter().any(|b| *b >= 0x80) {
            return Err(ImportError::Malformed {
                reason: "npy header contains a non-ASCII byte".into(),
            });
        }
        std::str::from_utf8(header_bytes).map_err(|_| ImportError::Malformed {
            reason: "npy header is not ASCII".into(),
        })?
    };
    parse_header_dict(header_text, header_end)
}

fn parse_header_dict(text: &str, data_offset: usize) -> Result<NpyHeader, ImportError> {
    let descr = extract_quoted(text, "descr")?;
    let fortran_order = extract_fortran(text)?;
    let shape = extract_shape(text)?;
    if shape.is_empty() || shape.len() > 2 {
        return Err(ImportError::Unsupported {
            reason: "npy arrays must be 1-D or 2-D".into(),
        });
    }
    if shape.contains(&0) {
        return Err(ImportError::Malformed {
            reason: "npy arrays with a zero dimension are rejected".into(),
        });
    }
    let dtype = parse_dtype(&descr)?;
    Ok(NpyHeader {
        dtype,
        fortran_order,
        shape,
        data_offset,
    })
}

fn extract_quoted(text: &str, key: &str) -> Result<String, ImportError> {
    let needle = format!("'{key}'");
    let start = text.find(&needle).ok_or(ImportError::Malformed {
        reason: format!("npy header is missing '{key}'"),
    })?;
    let rest = &text[start + needle.len()..];
    let colon = rest.find(':').ok_or(ImportError::Malformed {
        reason: format!("npy header field '{key}' has no value"),
    })?;
    let after = rest[colon + 1..].trim_start();
    let quote = after.chars().next().ok_or(ImportError::Malformed {
        reason: format!("npy header field '{key}' is empty"),
    })?;
    if quote != '\'' && quote != '"' {
        return Err(ImportError::Malformed {
            reason: format!("npy header field '{key}' is not a string"),
        });
    }
    let body = &after[quote.len_utf8()..];
    let end = body.find(quote).ok_or(ImportError::Malformed {
        reason: format!("npy header field '{key}' is unterminated"),
    })?;
    Ok(body[..end].to_string())
}

fn extract_fortran(text: &str) -> Result<bool, ImportError> {
    let needle = "'fortran_order'";
    let start = text.find(needle).ok_or(ImportError::Malformed {
        reason: "npy header is missing 'fortran_order'".into(),
    })?;
    let rest = &text[start + needle.len()..];
    let colon = rest.find(':').ok_or(ImportError::Malformed {
        reason: "npy header field 'fortran_order' has no value".into(),
    })?;
    let after = rest[colon + 1..].trim_start();
    if after.starts_with("True") {
        Ok(true)
    } else if after.starts_with("False") {
        Ok(false)
    } else {
        Err(ImportError::Malformed {
            reason: "npy fortran_order must be True or False".into(),
        })
    }
}

fn extract_shape(text: &str) -> Result<Vec<u64>, ImportError> {
    let needle = "'shape'";
    let start = text.find(needle).ok_or(ImportError::Malformed {
        reason: "npy header is missing 'shape'".into(),
    })?;
    let rest = &text[start + needle.len()..];
    let colon = rest.find(':').ok_or(ImportError::Malformed {
        reason: "npy header field 'shape' has no value".into(),
    })?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('(') {
        return Err(ImportError::Malformed {
            reason: "npy shape must be a tuple".into(),
        });
    }
    let close = after.find(')').ok_or(ImportError::Malformed {
        reason: "npy shape tuple is unterminated".into(),
    })?;
    let inner = after[1..close].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut dims = Vec::new();
    for part in inner.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let dim: u64 = token.parse().map_err(|_| ImportError::Malformed {
            reason: format!("npy shape entry '{token}' is not an integer"),
        })?;
        dims.push(dim);
    }
    Ok(dims)
}

fn parse_dtype(descr: &str) -> Result<Dtype, ImportError> {
    if descr.contains('O') {
        return Err(ImportError::Unsupported {
            reason: "object and pickle arrays are rejected".into(),
        });
    }
    if descr.contains("c8") || descr.contains("c16") {
        return Err(ImportError::Unsupported {
            reason: "complex arrays are rejected".into(),
        });
    }
    if descr.starts_with('[') || descr.contains(',') {
        return Err(ImportError::Unsupported {
            reason: "structured arrays are rejected".into(),
        });
    }
    let (endian, rest) = match descr.as_bytes().first() {
        Some(b'<') => (Endian::Little, &descr[1..]),
        Some(b'>') => (Endian::Big, &descr[1..]),
        Some(b'|') | Some(b'=') => (Endian::None, &descr[1..]),
        _ => {
            return Err(ImportError::Unsupported {
                reason: format!("npy dtype '{descr}' is not supported"),
            });
        }
    };
    let (kind, itemsize, native_endian) = match rest {
        "f4" => (ScalarKind::F4, 4, Endian::Little),
        "f8" => (ScalarKind::F8, 8, Endian::Little),
        "i1" => (ScalarKind::I8, 1, Endian::None),
        "i2" => (ScalarKind::I16, 2, Endian::Little),
        "i4" => (ScalarKind::I32, 4, Endian::Little),
        "i8" => (ScalarKind::I64, 8, Endian::Little),
        "u1" => (ScalarKind::U8, 1, Endian::None),
        "u2" => (ScalarKind::U16, 2, Endian::Little),
        "u4" => (ScalarKind::U32, 4, Endian::Little),
        "u8" => (ScalarKind::U64, 8, Endian::Little),
        "b1" => {
            return Err(ImportError::Unsupported {
                reason: format!("npy dtype '{descr}' is not supported"),
            });
        }
        other if other.starts_with('c') => {
            return Err(ImportError::Unsupported {
                reason: "complex arrays are rejected".into(),
            });
        }
        other if other.starts_with('O') || other.starts_with('S') || other.starts_with('U') => {
            return Err(ImportError::Unsupported {
                reason: "object and pickle arrays are rejected".into(),
            });
        }
        _ => {
            return Err(ImportError::Unsupported {
                reason: format!("npy dtype '{descr}' is not supported"),
            });
        }
    };
    let endian = if endian == Endian::None && itemsize > 1 {
        native_endian
    } else {
        endian
    };
    Ok(Dtype {
        descr: descr.to_string(),
        endian,
        kind,
        itemsize,
    })
}

/// Convert one stored value to float64. Integers that float64 cannot hold
/// exactly are rejected.
pub fn value_to_f64(dtype: &Dtype, raw: &[u8]) -> Result<f64, ImportError> {
    match dtype.kind {
        ScalarKind::F4 => {
            let bits = read_u32(raw, dtype.endian);
            Ok(f32::from_bits(bits) as f64)
        }
        ScalarKind::F8 => {
            let bits = read_u64(raw, dtype.endian);
            Ok(f64::from_bits(bits))
        }
        ScalarKind::I8 => i64_to_exact_f64(i64::from(raw[0] as i8)),
        ScalarKind::I16 => i64_to_exact_f64(i64::from(read_i16(raw, dtype.endian))),
        ScalarKind::I32 => i64_to_exact_f64(i64::from(read_i32(raw, dtype.endian))),
        ScalarKind::I64 => i64_to_exact_f64(read_i64(raw, dtype.endian)),
        ScalarKind::U8 => Ok(f64::from(raw[0])),
        ScalarKind::U16 => Ok(f64::from(read_u16(raw, dtype.endian))),
        ScalarKind::U32 => Ok(f64::from(read_u32(raw, dtype.endian))),
        ScalarKind::U64 => u64_to_exact_f64(read_u64(raw, dtype.endian)),
    }
}

fn i64_to_exact_f64(value: i64) -> Result<f64, ImportError> {
    let as_f = value as f64;
    if as_f as i128 != i128::from(value) {
        return Err(ImportError::InexactInteger {
            value: value.to_string(),
        });
    }
    Ok(as_f)
}

fn u64_to_exact_f64(value: u64) -> Result<f64, ImportError> {
    let as_f = value as f64;
    if as_f as u128 != u128::from(value) {
        return Err(ImportError::InexactInteger {
            value: value.to_string(),
        });
    }
    Ok(as_f)
}

fn read_u16(raw: &[u8], endian: Endian) -> u16 {
    let bytes = [raw[0], raw[1]];
    match endian {
        Endian::Big => u16::from_be_bytes(bytes),
        _ => u16::from_le_bytes(bytes),
    }
}

fn read_i16(raw: &[u8], endian: Endian) -> i16 {
    read_u16(raw, endian) as i16
}

fn read_u32(raw: &[u8], endian: Endian) -> u32 {
    let bytes = [raw[0], raw[1], raw[2], raw[3]];
    match endian {
        Endian::Big => u32::from_be_bytes(bytes),
        _ => u32::from_le_bytes(bytes),
    }
}

fn read_i32(raw: &[u8], endian: Endian) -> i32 {
    read_u32(raw, endian) as i32
}

fn read_u64(raw: &[u8], endian: Endian) -> u64 {
    let bytes = [
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
    ];
    match endian {
        Endian::Big => u64::from_be_bytes(bytes),
        _ => u64::from_le_bytes(bytes),
    }
}

fn read_i64(raw: &[u8], endian: Endian) -> i64 {
    read_u64(raw, endian) as i64
}

/// Index of sample `row` in channel `col` for a 2-D array, or of sample `row`
/// for a 1-D array (`col` is 0).
pub fn sample_index(header: &NpyHeader, row: u64, col: u64) -> Result<u64, ImportError> {
    match header.shape.as_slice() {
        [n] => {
            if col != 0 || row >= *n {
                return Err(ImportError::UnknownChannel {
                    channel: col.to_string(),
                });
            }
            Ok(row)
        }
        [rows, cols] => {
            if row >= *rows || col >= *cols {
                return Err(ImportError::UnknownChannel {
                    channel: col.to_string(),
                });
            }
            if header.fortran_order {
                row.checked_add(col.checked_mul(*rows).ok_or(ImportError::Malformed {
                    reason: "npy index overflows".into(),
                })?)
                .ok_or(ImportError::Malformed {
                    reason: "npy index overflows".into(),
                })
            } else {
                row.checked_mul(*cols)
                    .and_then(|base| base.checked_add(col))
                    .ok_or(ImportError::Malformed {
                        reason: "npy index overflows".into(),
                    })
            }
        }
        _ => Err(ImportError::Unsupported {
            reason: "npy arrays must be 1-D or 2-D".into(),
        }),
    }
}

pub fn channel_count(header: &NpyHeader) -> u64 {
    match header.shape.as_slice() {
        [_] => 1,
        [_, cols] => *cols,
        _ => 0,
    }
}

pub fn sample_count(header: &NpyHeader) -> u64 {
    match header.shape.as_slice() {
        [n] => *n,
        [rows, _] => *rows,
        _ => 0,
    }
}

/// Write a 1-D little-endian `<f8` `.npy` member that NumPy can load.
pub fn write_f64_le(values: &[f64]) -> Vec<u8> {
    let dict = format!(
        "{{'descr': '<f8', 'fortran_order': False, 'shape': ({},), }}",
        values.len()
    );
    let prefix = 10_usize;
    let mut header = dict.into_bytes();
    let unpadded = header.len() + 1;
    let pad = (64 - ((prefix + unpadded) % 64)) % 64;
    header.extend(std::iter::repeat_n(b' ', pad));
    header.push(b'\n');
    let mut out = Vec::with_capacity(prefix + header.len() + values.len() * 8);
    out.extend_from_slice(MAGIC);
    out.push(1);
    out.push(0);
    let header_len = header.len() as u16;
    out.extend_from_slice(&header_len.to_le_bytes());
    out.extend_from_slice(&header);
    for value in values {
        out.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    out
}

/// Decode every value in storage order. The caller checks the cap first.
pub fn decode_all(bytes: &[u8], header: &NpyHeader) -> Result<Vec<f64>, ImportError> {
    let count = header.element_count()?;
    let payload = header.payload_bytes()?;
    let data_offset = header.data_offset as u64;
    let needed = data_offset
        .checked_add(payload)
        .ok_or(ImportError::Malformed {
            reason: "npy size overflows".into(),
        })?;
    if (bytes.len() as u64) < needed {
        return Err(ImportError::Truncated {
            reason: "npy payload is shorter than the header shape".into(),
        });
    }
    if (bytes.len() as u64) > needed {
        return Err(ImportError::Malformed {
            reason: "npy payload is longer than the header shape".into(),
        });
    }
    let count_usize = usize::try_from(count).map_err(|_| ImportError::OverLimit {
        requested: count,
        allowed: u64::MAX,
    })?;
    let mut values = Vec::with_capacity(count_usize);
    let item = header.dtype.itemsize;
    let start = header.data_offset;
    for i in 0..count_usize {
        let offset = start + i * item;
        values.push(value_to_f64(&header.dtype, &bytes[offset..offset + item])?);
    }
    Ok(values)
}

pub fn channel_from_flat(
    header: &NpyHeader,
    flat: &[f64],
    col: u64,
) -> Result<Vec<f64>, ImportError> {
    let rows = sample_count(header);
    let rows_usize = usize::try_from(rows).map_err(|_| ImportError::Malformed {
        reason: "npy row count does not fit in memory on this target".into(),
    })?;
    let mut out = Vec::with_capacity(rows_usize);
    for row in 0..rows {
        let index = sample_index(header, row, col)?;
        let index = usize::try_from(index).map_err(|_| ImportError::Malformed {
            reason: "npy index does not fit in memory on this target".into(),
        })?;
        out.push(flat[index]);
    }
    Ok(out)
}

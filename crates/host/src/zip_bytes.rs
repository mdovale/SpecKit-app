//! ZIP member listing and bounded inflation.
//!
//! Declared uncompressed sizes are never trusted as the only cap. Inflation
//! stops when the output would pass the allowed byte count. The CRC-32 of
//! every inflated member is checked against the ZIP header.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use flate2::Crc;
use zip::CompressionMethod;
use zip::ZipArchive;

use crate::import_error::ImportError;

#[derive(Clone, Debug)]
pub struct ZipMember {
    pub name: String,
    pub compression: CompressionMethod,
    pub declared_size: u64,
    pub crc32: u32,
    pub compressed: Vec<u8>,
}

pub fn list_members(bytes: &[u8]) -> Result<Vec<ZipMember>, ImportError> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).map_err(|err| ImportError::Malformed {
        reason: format!("ZIP archive cannot be read: {err}"),
    })?;
    let central_count = central_directory_entries(bytes)?;
    if central_count != archive.len() || archive.has_duplicate_names() {
        return Err(ImportError::UnsafePath {
            path: "(duplicate)".into(),
            reason: "duplicate member name".into(),
        });
    }
    let mut seen = BTreeSet::new();
    let mut members = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive
            .by_index_raw(index)
            .map_err(|err| ImportError::Malformed {
                reason: format!("ZIP member {index} cannot be read: {err}"),
            })?;
        let name = file
            .name()
            .map_err(|err| ImportError::Malformed {
                reason: format!("ZIP member {index} has an unreadable name: {err}"),
            })?
            .into_owned();
        check_member_path(&name)?;
        if !seen.insert(name.clone()) {
            return Err(ImportError::UnsafePath {
                path: name,
                reason: "duplicate member name".into(),
            });
        }
        if file.is_dir() {
            return Err(ImportError::UnsafePath {
                path: name,
                reason: "directory members are rejected".into(),
            });
        }
        let compression = file.compression();
        if compression != CompressionMethod::Stored && compression != CompressionMethod::Deflated {
            return Err(ImportError::Unsupported {
                reason: format!("ZIP compression {compression:?} is not stored or deflated"),
            });
        }
        let declared_size = file.size();
        let crc32 = file.crc32();
        let mut compressed = Vec::new();
        file.read_to_end(&mut compressed)
            .map_err(|err| ImportError::Truncated {
                reason: format!("ZIP member '{name}' compressed bytes are incomplete: {err}"),
            })?;
        members.push(ZipMember {
            name,
            compression,
            declared_size,
            crc32,
            compressed,
        });
    }
    Ok(members)
}

fn central_directory_entries(bytes: &[u8]) -> Result<usize, ImportError> {
    let eocd = bytes
        .windows(4)
        .rposition(|window| window == [0x50, 0x4b, 0x05, 0x06])
        .ok_or(ImportError::Truncated {
            reason: "ZIP end of central directory is missing".into(),
        })?;
    if eocd + 22 > bytes.len() {
        return Err(ImportError::Truncated {
            reason: "ZIP end of central directory is incomplete".into(),
        });
    }
    let total = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    Ok(total)
}

pub fn check_member_path(name: &str) -> Result<(), ImportError> {
    if name.is_empty() {
        return Err(ImportError::UnsafePath {
            path: name.to_string(),
            reason: "empty member name".into(),
        });
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(ImportError::UnsafePath {
            path: name.to_string(),
            reason: "absolute path".into(),
        });
    }
    if name.contains('\\') {
        return Err(ImportError::UnsafePath {
            path: name.to_string(),
            reason: "backslash in member path".into(),
        });
    }
    if name.contains('\0') {
        return Err(ImportError::UnsafePath {
            path: name.to_string(),
            reason: "NUL in member path".into(),
        });
    }
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(ImportError::UnsafePath {
                path: name.to_string(),
                reason: "member path contains '.' or '..' or an empty segment".into(),
            });
        }
    }
    Ok(())
}

/// Inflate one member. `max_out` is the largest allowed output.
///
/// The function reads until the deflate stream ends or the stored bytes are
/// exhausted. It does not stop at `declared_size`.
pub fn inflate_member(member: &ZipMember, max_out: u64) -> Result<Vec<u8>, ImportError> {
    let out = match member.compression {
        CompressionMethod::Stored => inflate_stored(member, max_out)?,
        CompressionMethod::Deflated => inflate_deflated(member, max_out)?,
        _ => {
            return Err(ImportError::Unsupported {
                reason: "ZIP compression is not stored or deflated".into(),
            });
        }
    };
    check_crc(member, &out)?;
    Ok(out)
}

fn check_crc(member: &ZipMember, data: &[u8]) -> Result<(), ImportError> {
    let mut crc = Crc::new();
    crc.update(data);
    if crc.sum() != member.crc32 {
        return Err(ImportError::ChecksumMismatch {
            member: member.name.clone(),
        });
    }
    Ok(())
}

fn inflate_stored(member: &ZipMember, max_out: u64) -> Result<Vec<u8>, ImportError> {
    let actual = member.compressed.len() as u64;
    if actual > max_out {
        return Err(ImportError::InflatedPastLimit {
            member: member.name.clone(),
            limit: max_out,
        });
    }
    if actual != member.declared_size {
        return Err(ImportError::InflatedPastDeclared {
            member: member.name.clone(),
            declared: member.declared_size,
            actual,
        });
    }
    Ok(member.compressed.clone())
}

fn inflate_deflated(member: &ZipMember, max_out: u64) -> Result<Vec<u8>, ImportError> {
    let mut decoder = flate2::read::DeflateDecoder::new(member.compressed.as_slice());
    let mut out = Vec::new();
    let mut buf = [0_u8; 8192];
    loop {
        let n = decoder
            .read(&mut buf)
            .map_err(|err| ImportError::Malformed {
                reason: format!("ZIP member '{}' failed to inflate: {err}", member.name),
            })?;
        if n == 0 {
            break;
        }
        let next = (out.len() as u64).saturating_add(n as u64);
        if next > max_out {
            return Err(ImportError::InflatedPastLimit {
                member: member.name.clone(),
                limit: max_out,
            });
        }
        if next > member.declared_size {
            return Err(ImportError::InflatedPastDeclared {
                member: member.name.clone(),
                declared: member.declared_size,
                actual: next,
            });
        }
        out.extend_from_slice(&buf[..n]);
    }
    let actual = out.len() as u64;
    if actual != member.declared_size {
        return Err(ImportError::Malformed {
            reason: format!(
                "ZIP member '{}' inflated to {actual} bytes, declared {}",
                member.name, member.declared_size
            ),
        });
    }
    Ok(out)
}

/// Inflate at most `max_out` bytes and ignore a declared-size mismatch.
/// Used to read an `.npy` header before the payload size is known.
pub fn inflate_prefix(member: &ZipMember, max_out: u64) -> Result<Vec<u8>, ImportError> {
    match member.compression {
        CompressionMethod::Stored => {
            let take = std::cmp::min(member.compressed.len() as u64, max_out) as usize;
            Ok(member.compressed[..take].to_vec())
        }
        CompressionMethod::Deflated => {
            let mut decoder = flate2::read::DeflateDecoder::new(member.compressed.as_slice());
            let mut out = Vec::new();
            let mut buf = [0_u8; 1024];
            while (out.len() as u64) < max_out {
                let n = decoder
                    .read(&mut buf)
                    .map_err(|err| ImportError::Malformed {
                        reason: format!("ZIP member '{}' failed to inflate: {err}", member.name),
                    })?;
                if n == 0 {
                    break;
                }
                let room = (max_out - out.len() as u64) as usize;
                let take = std::cmp::min(n, room);
                out.extend_from_slice(&buf[..take]);
                if take < n {
                    break;
                }
            }
            Ok(out)
        }
        _ => Err(ImportError::Unsupported {
            reason: "ZIP compression is not stored or deflated".into(),
        }),
    }
}

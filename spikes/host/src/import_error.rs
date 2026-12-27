//! Errors from import inspection and decoding.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum ImportError {
    Unsupported {
        reason: String,
    },
    Malformed {
        reason: String,
    },
    Truncated {
        reason: String,
    },
    OverLimit {
        requested: u64,
        allowed: u64,
    },
    MissingSampleRate {
        needed: String,
    },
    InexactInteger {
        value: String,
    },
    UnknownChannel {
        channel: String,
    },
    UnsafePath {
        path: String,
        reason: String,
    },
    InflatedPastDeclared {
        member: String,
        declared: u64,
        actual: u64,
    },
    InflatedPastLimit {
        member: String,
        limit: u64,
    },
    ChecksumMismatch {
        member: String,
    },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported { reason } => write!(f, "unsupported: {reason}"),
            Self::Malformed { reason } => write!(f, "malformed: {reason}"),
            Self::Truncated { reason } => write!(f, "truncated: {reason}"),
            Self::OverLimit { requested, allowed } => write!(
                f,
                "decoded value count {requested} exceeds the allowed limit {allowed}"
            ),
            Self::MissingSampleRate { needed } => {
                write!(f, "sample rate is missing: {needed}")
            }
            Self::InexactInteger { value } => write!(
                f,
                "integer {value} cannot be represented exactly as float64"
            ),
            Self::UnknownChannel { channel } => write!(f, "unknown channel '{channel}'"),
            Self::UnsafePath { path, reason } => {
                write!(f, "unsafe path '{path}': {reason}")
            }
            Self::InflatedPastDeclared {
                member,
                declared,
                actual,
            } => write!(
                f,
                "ZIP member '{member}' inflated to at least {actual} bytes, past declared size {declared}"
            ),
            Self::InflatedPastLimit { member, limit } => write!(
                f,
                "ZIP member '{member}' inflated past the allowed size {limit}"
            ),
            Self::ChecksumMismatch { member } => {
                write!(f, "ZIP member '{member}' CRC-32 does not match the header")
            }
        }
    }
}

impl std::error::Error for ImportError {}

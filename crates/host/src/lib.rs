//! Shared host: import checks, session archives and request identifiers.
//!
//! The host decodes files, checks sizes and checksums, stores session bytes
//! and compares engine pins. SpecKit estimates every spectrum, schedules
//! every bin, computes every error bar and rebuilds every plan digest.

#![forbid(unsafe_code)]

mod csv;
pub mod document;
mod findings;
mod hash;
pub mod import;
mod import_error;
mod npy;
pub mod request;
pub mod session;
mod wav;
mod zip_bytes;

#[cfg(test)]
mod tests;

pub use import::{
    ChannelInfo, CsvHeader, DecodeOptions, Finding, ImportError, Inspection, Limits, Probe,
    TIME_ABS_TOLERANCE, TIME_REL_TOLERANCE, TIME_ULP_FACTOR, decode_channel, inspect, probe,
};
pub use request::{
    AcceptOk, Ledger, REQUEST_SCHEMA, Rejection, Reply, RequestId, RequestKind, StoredResult,
};
pub use session::{
    LinkedStatus, PinComparison, PinMismatch, Session, SessionError, SessionLimits, compare_pins,
    read_session, save_result, verify_linked, write_session,
};

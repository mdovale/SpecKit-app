//! Prototype host: import checks, session archives and request identifiers.
//!
//! The host decodes files, checks sizes and checksums, stores session bytes
//! and compares engine pins. SpecKit estimates every spectrum, schedules
//! every bin, computes every error bar and rebuilds every plan digest.

#![forbid(unsafe_code)]

pub mod request;

#[cfg(test)]
mod tests;

pub use request::{
    AcceptOk, Ledger, REQUEST_SCHEMA, Rejection, Reply, RequestId, RequestKind, StoredResult,
};

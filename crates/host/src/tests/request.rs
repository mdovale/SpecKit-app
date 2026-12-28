//! Request identifiers and stale replies.

use speckit_format::session::Backend;

use crate::request::*;

#[test]
fn request_ledger_rejects_stale_cancelled_and_preview_after_full() {
    let mut ledger = Ledger::new(1);
    let preview = ledger.issue("spectrum", RequestKind::Preview);
    let full = ledger.issue("spectrum", RequestKind::Full);

    let bad_schema = Reply {
        id: preview.0,
        schema: "other".into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(
        ledger.accept(&bad_schema).unwrap_err(),
        Rejection::SchemaVersionMismatch
    );

    let unknown = Reply {
        id: 99,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(ledger.accept(&unknown).unwrap_err(), Rejection::Unknown);

    let wrong_view = Reply {
        id: full.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "coherence".into(),
        kind: RequestKind::Full,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(
        ledger.accept(&wrong_view).unwrap_err(),
        Rejection::WrongDestination
    );

    let full_reply = Reply {
        id: full.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::SerialNumba,
    };
    ledger.accept(&full_reply).unwrap();
    assert!(ledger.can_export("spectrum"));
    assert!(ledger.can_snapshot("spectrum"));
    assert_eq!(
        ledger.stored_full("spectrum").unwrap().backend,
        Backend::SerialNumba
    );

    let late_preview = Reply {
        id: preview.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(
        ledger.accept(&late_preview).unwrap_err(),
        Rejection::Superseded
    );

    ledger.restart_engine();
    assert_eq!(
        ledger.stored_full("spectrum").unwrap().backend,
        Backend::SerialNumba
    );

    let next = ledger.issue("spectrum", RequestKind::Full);
    ledger.cancel();
    let cancelled = Reply {
        id: next.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(ledger.accept(&cancelled).unwrap_err(), Rejection::Cancelled);

    let again = ledger.issue("spectrum", RequestKind::Preview);
    ledger.edit(2).unwrap();
    let stale = Reply {
        id: again.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(ledger.accept(&stale).unwrap_err(), Rejection::StaleRevision);
    assert!(!ledger.can_export("spectrum"));
}

#[test]
fn preview_alone_cannot_export() {
    let mut ledger = Ledger::new(1);
    let preview = ledger.issue("spectrum", RequestKind::Preview);
    let reply = Reply {
        id: preview.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    ledger.accept(&reply).unwrap();
    assert!(!ledger.can_export("spectrum"));
    assert!(!ledger.can_snapshot("spectrum"));
}

#[test]
fn superseded_preview_is_rejected() {
    let mut ledger = Ledger::new(1);
    let first = ledger.issue("spectrum", RequestKind::Preview);
    let _second = ledger.issue("spectrum", RequestKind::Preview);
    let reply = Reply {
        id: first.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(ledger.accept(&reply).unwrap_err(), Rejection::Superseded);
}

#[test]
fn edit_keeps_stored_full_backend_and_blocks_export() {
    let mut ledger = Ledger::new(1);
    let full = ledger.issue("spectrum", RequestKind::Full);
    let reply = Reply {
        id: full.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::SerialNumba,
    };
    ledger.accept(&reply).unwrap();
    ledger.edit(2).unwrap();
    assert_eq!(ledger.edit(2).unwrap_err(), Rejection::RevisionNotIncreased);
    assert_eq!(
        ledger.stored_full("spectrum").map(|s| s.backend),
        Some(Backend::SerialNumba)
    );
    assert!(!ledger.can_export("spectrum"));
}

#[test]
fn restart_engine_invalidates_live_ids_and_keeps_stored_backend() {
    let mut ledger = Ledger::new(1);
    let full = ledger.issue("spectrum", RequestKind::Full);
    let reply = Reply {
        id: full.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::SerialNumba,
    };
    ledger.accept(&reply).unwrap();
    let live = ledger.issue("spectrum", RequestKind::Full);
    ledger.restart_engine();
    let late = Reply {
        id: live.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Full,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(
        ledger.accept(&late).unwrap_err(),
        Rejection::EngineRestarted
    );
    assert_eq!(
        ledger.stored_full("spectrum").map(|s| s.backend),
        Some(Backend::SerialNumba)
    );
}

#[test]
fn superseded_preview_ids_are_dropped_from_the_live_map() {
    let mut ledger = Ledger::new(1);
    let first = ledger.issue("spectrum", RequestKind::Preview);
    let _second = ledger.issue("spectrum", RequestKind::Preview);
    let reply = Reply {
        id: first.0,
        schema: REQUEST_SCHEMA.into(),
        revision: 1,
        destination: "spectrum".into(),
        kind: RequestKind::Preview,
        backend: Backend::NumpyFallback,
    };
    assert_eq!(ledger.accept(&reply).unwrap_err(), Rejection::Superseded);
    assert_eq!(ledger.live_id_count(), 1);
}

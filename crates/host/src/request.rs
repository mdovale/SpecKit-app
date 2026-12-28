//! Request identifiers bound to a session revision and a destination view.
//!
//! An edit or cancel invalidates live ids immediately. A preview never
//! replaces a full result for the same revision. Only an accepted full
//! result permits export or snapshot. Restarting an engine voids live ids
//! and leaves stored results and their backend labels unchanged.

use std::collections::BTreeMap;

use speckit_format::session::Backend;

/// Schema string echoed by engine replies.
pub const REQUEST_SCHEMA: &str = "speckit-request/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Preview,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub id: u64,
    pub schema: String,
    pub revision: u64,
    pub destination: String,
    pub kind: RequestKind,
    pub backend: Backend,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    Unknown,
    StaleRevision,
    Superseded,
    Cancelled,
    WrongDestination,
    SchemaVersionMismatch,
    EngineRestarted,
    RevisionNotIncreased,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptOk {
    pub id: RequestId,
    pub kind: RequestKind,
    pub destination: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredResult {
    pub revision: u64,
    pub backend: Backend,
    pub request_id: u64,
}

#[derive(Clone, Debug)]
struct Issued {
    revision: u64,
    destination: String,
    kind: RequestKind,
}

#[derive(Clone, Debug)]
struct Retired {
    revision: u64,
    destination: String,
    reason: Rejection,
}

#[derive(Clone, Debug, Default)]
struct ViewState {
    latest_preview: Option<u64>,
    latest_full: Option<u64>,
    accepted_full: Option<StoredResult>,
    accepted_preview: Option<StoredResult>,
}

/// Issues increasing request ids and accepts or rejects replies.
#[derive(Clone, Debug)]
pub struct Ledger {
    revision: u64,
    next_id: u64,
    live: BTreeMap<u64, Issued>,
    retired: BTreeMap<u64, Retired>,
    views: BTreeMap<String, ViewState>,
}

impl Ledger {
    pub fn new(revision: u64) -> Self {
        Self {
            revision,
            next_id: 1,
            live: BTreeMap::new(),
            retired: BTreeMap::new(),
            views: BTreeMap::new(),
        }
    }

    /// Start over for another session. Ids keep increasing, so a late reply
    /// for the previous session cannot match a new request.
    pub fn restart_session(&mut self, revision: u64) {
        let next_id = self.next_id;
        *self = Self::new(revision);
        self.next_id = next_id;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Number of ids that can still be accepted.
    pub fn live_id_count(&self) -> usize {
        self.live.len()
    }

    /// Bind a new id to the current revision, destination view and kind.
    pub fn issue(&mut self, destination: &str, kind: RequestKind) -> RequestId {
        let id = self.next_id;
        self.next_id += 1;
        let previous = {
            let view = self.views.entry(destination.to_string()).or_default();
            match kind {
                RequestKind::Preview => view.latest_preview.replace(id),
                RequestKind::Full => view.latest_full.replace(id),
            }
        };
        if let Some(old) = previous {
            self.retire(old, Rejection::Superseded);
        }
        self.live.insert(
            id,
            Issued {
                revision: self.revision,
                destination: destination.to_string(),
                kind,
            },
        );
        RequestId(id)
    }

    /// An edit raises the revision and invalidates every live id.
    /// The stored full result stays so the on-screen backend label is kept.
    pub fn edit(&mut self, new_revision: u64) -> Result<(), Rejection> {
        if new_revision <= self.revision {
            return Err(Rejection::RevisionNotIncreased);
        }
        self.revision = new_revision;
        let ids: Vec<u64> = self.live.keys().copied().collect();
        for id in ids {
            self.retire(id, Rejection::StaleRevision);
        }
        for view in self.views.values_mut() {
            view.latest_preview = None;
            view.latest_full = None;
            view.accepted_preview = None;
        }
        Ok(())
    }

    /// Cancel invalidates every live id. Stored full results stay visible.
    pub fn cancel(&mut self) {
        let ids: Vec<u64> = self.live.keys().copied().collect();
        for id in ids {
            self.retire(id, Rejection::Cancelled);
        }
        for view in self.views.values_mut() {
            view.latest_preview = None;
            view.latest_full = None;
        }
    }

    pub fn accept(&mut self, reply: &Reply) -> Result<AcceptOk, Rejection> {
        if reply.schema != REQUEST_SCHEMA {
            return Err(Rejection::SchemaVersionMismatch);
        }
        if let Some(retired) = self.retired.get(&reply.id) {
            if reply.destination != retired.destination {
                return Err(Rejection::WrongDestination);
            }
            if retired.revision != self.revision && retired.reason == Rejection::StaleRevision {
                return Err(Rejection::StaleRevision);
            }
            return Err(retired.reason.clone());
        }
        let Some(issued) = self.live.get(&reply.id) else {
            return Err(Rejection::Unknown);
        };
        if issued.revision != self.revision || reply.revision != self.revision {
            return Err(Rejection::StaleRevision);
        }
        if reply.destination != issued.destination {
            return Err(Rejection::WrongDestination);
        }
        let view = self
            .views
            .get(&issued.destination)
            .cloned()
            .unwrap_or_default();
        match issued.kind {
            RequestKind::Preview => {
                if view.latest_preview != Some(reply.id) {
                    return Err(Rejection::Superseded);
                }
                if view
                    .accepted_full
                    .as_ref()
                    .is_some_and(|full| full.revision == self.revision)
                {
                    return Err(Rejection::Superseded);
                }
            }
            RequestKind::Full => {
                if view.latest_full != Some(reply.id) {
                    return Err(Rejection::Superseded);
                }
            }
        }
        if reply.kind != issued.kind {
            return Err(Rejection::Superseded);
        }

        let stored = StoredResult {
            revision: self.revision,
            backend: reply.backend,
            request_id: reply.id,
        };
        let kind = issued.kind;
        let destination = issued.destination.clone();
        let view = self.views.entry(destination.clone()).or_default();
        match kind {
            RequestKind::Preview => view.accepted_preview = Some(stored),
            RequestKind::Full => {
                view.accepted_full = Some(stored);
                view.accepted_preview = None;
            }
        }
        self.retire(reply.id, Rejection::Superseded);
        Ok(AcceptOk {
            id: RequestId(reply.id),
            kind,
            destination,
        })
    }

    pub fn can_export(&self, destination: &str) -> bool {
        self.views
            .get(destination)
            .and_then(|v| v.accepted_full.as_ref())
            .is_some_and(|full| full.revision == self.revision)
    }

    pub fn can_snapshot(&self, destination: &str) -> bool {
        self.can_export(destination)
    }

    pub fn stored_full(&self, destination: &str) -> Option<&StoredResult> {
        self.views
            .get(destination)
            .and_then(|v| v.accepted_full.as_ref())
    }

    /// Restarting the engine voids every live id. Stored results keep their backend.
    pub fn restart_engine(&mut self) {
        let ids: Vec<u64> = self.live.keys().copied().collect();
        for id in ids {
            self.retire(id, Rejection::EngineRestarted);
        }
        for view in self.views.values_mut() {
            view.latest_preview = None;
            view.latest_full = None;
        }
    }

    fn retire(&mut self, id: u64, reason: Rejection) {
        if let Some(issued) = self.live.remove(&id) {
            self.retired.insert(
                id,
                Retired {
                    revision: issued.revision,
                    destination: issued.destination,
                    reason,
                },
            );
        }
    }
}

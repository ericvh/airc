//! Admission of connections: the bounds of [`Limits`] on how many are held
//! at once, per endpoint and with endpoints the application did not name,
//! and the hold an admitted connection keeps until it ends.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ::iroh::EndpointId;
use ::iroh::endpoint::Connection;
use airc_crypto::PublicKey;

use super::{Shared, Verdict};
use crate::Limits;

/// A connection admitted by [`Shared::adopt`], with its peer and verdict.
pub(super) struct Admitted {
    pub(super) remote: EndpointId,
    pub(super) connection: Connection,
    pub(super) verdict: Arc<Mutex<Verdict>>,
}

impl Admitted {
    /// Peer authentication on the connection, as far as it went.
    pub(super) fn verdict(&self) -> Verdict {
        self.verdict.lock().expect("lock").clone()
    }

    /// The key proven on this connection while it is still open.
    pub(super) fn proven_key(&self) -> Option<PublicKey> {
        if self.connection.close_reason().is_some() {
            return None;
        }
        self.verdict.lock().expect("lock").proven_key().cloned()
    }

    /// Records the end of peer authentication on the connection.
    pub(super) fn set_verdict(&self, verdict: Verdict) {
        *self.verdict.lock().expect("lock") = verdict;
    }
}

/// An admitted connection's hold on its endpoint: its entry among the
/// admitted connections, its place among the live ones, and, once served,
/// its place as the connection used for sending. Dropping it ends all
/// three, once.
pub(super) struct Admission {
    shared: Arc<Shared>,
    pub(super) entry: Arc<Admitted>,
    unnamed: bool,
}

impl Admission {
    /// Whether the connection is with an endpoint the application named:
    /// one it dialed or gave an address for.
    pub(super) fn named(&self) -> bool {
        !self.unnamed
    }
}

impl Shared {
    /// Admits `connection`, with `verdict` so far, within the bounds of
    /// [`Live::admit`]. `None` if a limit is reached.
    pub(super) fn admit(
        self: &Arc<Self>,
        connection: &Connection,
        outbound: bool,
        verdict: Verdict,
    ) -> Option<Admission> {
        let remote = connection.remote_id();
        let named = outbound || self.addresses.lock().expect("lock").contains(&remote);
        let unnamed = self
            .live
            .lock()
            .expect("lock")
            .admit(remote, named, &self.limits)?;
        let entry = Arc::new(Admitted {
            remote,
            connection: connection.clone(),
            verdict: Arc::new(Mutex::new(verdict)),
        });
        self.admitted
            .lock()
            .expect("lock")
            .insert(connection.stable_id(), Arc::clone(&entry));
        Some(Admission {
            shared: Arc::clone(self),
            entry,
            unnamed,
        })
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        let Admitted {
            remote, connection, ..
        } = &*self.entry;
        self.shared
            .admitted
            .lock()
            .expect("lock")
            .remove(&connection.stable_id());
        self.shared
            .live
            .lock()
            .expect("lock")
            .release(*remote, self.unnamed);
        self.shared.forget(*remote, connection);
    }
}

/// Open connections.
#[derive(Default)]
pub(super) struct Live {
    per_peer: HashMap<EndpointId, usize>,
    /// Those accepted from endpoints the application did not name.
    unnamed: usize,
}

impl Live {
    /// Counts a new connection with `remote`. `None` if a limit is
    /// reached; else whether it counts against the bound on connections
    /// with endpoints the application did not name.
    ///
    /// A connection this endpoint opened, and one with an endpoint in the
    /// application's address book, is `named` and bounded per endpoint
    /// only. Unknown endpoints can therefore not take the places of chosen
    /// peers.
    pub(super) fn admit(
        &mut self,
        remote: EndpointId,
        named: bool,
        limits: &Limits,
    ) -> Option<bool> {
        let held = self.per_peer.get(&remote).copied().unwrap_or(0);
        if held >= limits.max_connections_per_peer
            || (!named && self.unnamed >= limits.max_connections)
        {
            return None;
        }
        self.per_peer.insert(remote, held + 1);
        if !named {
            self.unnamed += 1;
        }
        Some(!named)
    }

    /// Uncounts a connection that [`Self::admit`] counted.
    pub(super) fn release(&mut self, remote: EndpointId, unnamed: bool) {
        match self.per_peer.get_mut(&remote) {
            Some(held) if *held > 1 => *held -= 1,
            _ => {
                self.per_peer.remove(&remote);
            }
        }
        if unnamed {
            self.unnamed = self.unnamed.saturating_sub(1);
        }
    }
}

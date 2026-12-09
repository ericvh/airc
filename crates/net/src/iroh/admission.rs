//! Admission of connections: the bounds of [`Limits`] on how many are held
//! at once, per endpoint and with endpoints the application did not name.

use std::collections::HashMap;

use ::iroh::EndpointId;

use crate::Limits;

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

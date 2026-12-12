//! Admission before QUIC authenticates the remote endpoint.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ::iroh::EndpointId;
use ::iroh::endpoint::{Incoming, IncomingAddr};

use super::rate::RateBudget;
use super::{CONNECT_TIMEOUT, Shared, compact};
use crate::Limits;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Relay(EndpointId),
    Direct(SocketAddr),
    Other,
}

#[derive(Clone, Copy)]
enum Priority {
    General,
    ValidateAddress,
    Configured,
}

enum Decision {
    Admit(Permit),
    Retry,
    Refuse,
}

pub(super) struct Handshakes {
    slots: [usize; 2],
    per_source: usize,
    state: Mutex<InFlight>,
}

#[derive(Default)]
struct InFlight {
    occupied: [usize; 2],
    sources: HashMap<Source, usize>,
    work: RateBudget<Source>,
    retries: RateBudget<Source>,
}

struct Permit {
    budget: Arc<Handshakes>,
    source: Source,
    lane: usize,
}

impl Handshakes {
    pub(super) fn new(limits: &Limits) -> Self {
        let total = limits.max_connections.max(32);
        let reserve = (total / 4).min(16);
        Self {
            slots: [total - reserve, reserve],
            per_source: limits.max_connections_per_peer.max(1),
            state: Mutex::default(),
        }
    }

    fn decide(self: &Arc<Self>, source: Source, priority: Priority, at: Instant) -> Decision {
        let mut state = self.state.lock().expect("lock");
        let count = state.sources.get(&source).copied().unwrap_or_default();
        if count >= self.per_source {
            return Decision::Refuse;
        }
        let rates = self.slots.map(|slots| slots.saturating_mul(4));
        let per_source_rate = self.per_source.saturating_mul(4).max(8);
        let lane = if state.occupied[0] < self.slots[0]
            && state.work.take(source, false, at, rates, per_source_rate)
        {
            0
        } else {
            if state.occupied[1] >= self.slots[1] {
                return Decision::Refuse;
            }
            match priority {
                Priority::ValidateAddress
                    if state
                        .retries
                        .take(source, false, at, [rates[1], 0], self.per_source) =>
                {
                    return Decision::Retry;
                }
                Priority::Configured
                    if state.work.take(source, true, at, rates, per_source_rate) =>
                {
                    1
                }
                _ => return Decision::Refuse,
            }
        };
        state.occupied[lane] += 1;
        state.sources.insert(source, count + 1);
        Decision::Admit(Permit {
            budget: Arc::clone(self),
            source,
            lane,
        })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self.budget.state.lock().expect("lock");
        state.occupied[self.lane] -= 1;
        let count = state
            .sources
            .get_mut(&self.source)
            .expect("admitted source");
        *count -= 1;
        if *count == 0 {
            state.sources.remove(&self.source);
        }
    }
}

impl Shared {
    /// Accepts handshakes within their own budget, before peer proof and datagram admission.
    pub(super) async fn accept(self: Arc<Self>) {
        while let Some(incoming) = self.endpoint.accept().await {
            let (source, priority) = self.handshake_source(&incoming);
            match self.handshakes.decide(source, priority, Instant::now()) {
                Decision::Retry => {
                    let _ = incoming.retry();
                }
                Decision::Refuse => incoming.refuse(),
                Decision::Admit(permit) => {
                    let shared = Arc::clone(&self);
                    tokio::spawn(async move {
                        let connected = tokio::time::timeout(CONNECT_TIMEOUT, incoming).await;
                        drop(permit);
                        if let Ok(Ok(connection)) = connected {
                            if [compact::ALPN, compact::ALPN_LIFECYCLE].contains(&connection.alpn())
                            {
                                shared.serve_compact(connection).await;
                            } else {
                                let _ = shared.adopt(connection, false).await;
                            }
                        }
                    });
                }
            }
        }
    }

    fn handshake_source(&self, incoming: &Incoming) -> (Source, Priority) {
        match incoming.remote_addr() {
            IncomingAddr::Relay { endpoint_id, .. } => {
                // The relay supplies the endpoint ID for scheduling. The handshake and
                // peer proof still decide which key the remote possesses.
                let has_route = self.addresses.lock().expect("lock").contains(&endpoint_id);
                let has_full_pin = self.pins.lock().expect("lock").contains_key(&endpoint_id);
                let known = has_route
                    || has_full_pin
                    || self.compact.lock().expect("lock").has_pin(&endpoint_id);
                let priority = if known {
                    Priority::Configured
                } else {
                    Priority::General
                };
                (Source::Relay(endpoint_id), priority)
            }
            IncomingAddr::Ip(socket) => {
                let priority = if !self
                    .addresses
                    .lock()
                    .expect("lock")
                    .contains_direct(&socket)
                {
                    Priority::General
                } else if incoming.remote_addr_validated() {
                    Priority::Configured
                } else {
                    Priority::ValidateAddress
                };
                (Source::Direct(socket), priority)
            }
            _ => (Source::Other, Priority::General),
        }
    }
}

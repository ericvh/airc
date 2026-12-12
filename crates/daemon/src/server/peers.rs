//! Local access to transport peer discovery.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KeyFingerprint, PublicKey};
use airc_net::PeerAddr;
use airc_net::PeerId;
use airc_net::iroh::{Error, PeerAuth};
use serde_json::{Value, json};

use super::names::NameLookup;
use super::{Core, Request, Shared, api, now, result, text};

/// The pins of `owner-contacts.yaml` and the pins saved in `state.json`,
/// as the transport takes them.
pub(super) fn pins(
    owner_pins: &[(PeerId, PublicKey)],
    saved: &BTreeMap<String, String>,
) -> Vec<(PeerId, PublicKey)> {
    let saved = saved.iter().filter_map(|(peer, key)| {
        Some((PeerId(text::unhex(peer)?), text::parse_peer_auth_key(key)?))
    });
    owner_pins.iter().cloned().chain(saved).collect()
}

impl Core {
    /// The pins of `owner-contacts.yaml` and the saved pins, as the
    /// transport takes them.
    pub(super) fn pins(&self) -> Vec<(PeerId, PublicKey)> {
        pins(&self.owner_pins, &self.saved.peer_pins)
    }
}

/// The endpoint ID of a request: 32 bytes in hexadecimal.
fn endpoint(text: &str) -> Result<PeerId, api::Error> {
    text::unhex(text)
        .filter(|bytes| bytes.len() == 32)
        .map(PeerId)
        .ok_or_else(|| api::Error::argument("endpoint ID"))
}

/// The API error of a peer connection that peer authentication refused.
fn peer_auth_error(error: &Error) -> Option<api::Error> {
    Some(match error {
        Error::PeerAuthAbsent => api::Error::new(
            "peer_auth_absent",
            "the peer gives no peer authentication and this daemon requires it",
        ),
        Error::PeerAuthUnpinned => api::Error::new(
            "peer_auth_unpinned",
            "no pin names the peer authentication key of the endpoint",
        ),
        Error::PeerAuthFailed(reason) => api::Error::new(
            "peer_auth_failed",
            format!("peer authentication failed: {reason}"),
        ),
        _ => return None,
    })
}

fn hint(addr: PeerAddr) -> api::PeerHint {
    api::PeerHint {
        peer: text::peer(&addr.peer),
        addr: text::peer_addr(&addr),
    }
}

impl Shared {
    pub(super) async fn handle_peer(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::PeerAdd { addr } => {
                let parsed =
                    text::parse_peer_addr(&addr).ok_or_else(|| api::Error::argument("address"))?;
                parsed
                    .validate()
                    .map_err(|_| api::Error::argument("address"))?;
                let mut core = self.core();
                core.update_saved(&self.paths, |saved| {
                    saved.remember_peer(&parsed.peer, addr.clone(), now());
                })?;
                self.transport
                    .add_peer(&parsed)
                    .map_err(|_| api::Error::argument("address"))?;
                self.request_sync(&mut core, &parsed.peer, now())
                    .map_err(super::node_error)?;
                let lookup = NameLookup::new(&mut core);
                result(self.peer(&mut core, &lookup, &parsed.peer, Some(addr), Vec::new()))
            }
            Request::PeerList => {
                let mut core = self.core();
                let mut peer_ids = self.peers(&core);
                peer_ids.extend(core.owner_routes.iter().cloned());
                let mut notices: BTreeMap<_, Vec<_>> = BTreeMap::new();
                for (peer, notice) in version_notices(&core) {
                    peer_ids.insert(peer.clone());
                    notices.entry(peer).or_default().push(notice);
                }
                let lookup = NameLookup::new(&mut core);
                // Each saved address is parsed once; the first one of an
                // endpoint is listed.
                let mut saved: BTreeMap<PeerId, String> = BTreeMap::new();
                for token in &core.saved.peers {
                    if let Some(addr) = text::parse_peer_addr(token) {
                        saved.entry(addr.peer).or_insert_with(|| token.clone());
                    }
                }
                let peers: Vec<_> = peer_ids
                    .into_iter()
                    .map(|peer| {
                        let addr = if core.owner_routes.contains(&peer) {
                            self.transport
                                .configured_address(&peer)
                                .as_ref()
                                .map(text::peer_addr)
                        } else {
                            saved.remove(&peer)
                        };
                        let notices = notices.remove(&peer).unwrap_or_default();
                        self.peer(&mut core, &lookup, &peer, addr, notices)
                    })
                    .collect();
                Ok(json!({ "peers": peers }))
            }
            Request::PeerDiscover { addr } => self.discover_peers(&addr).await,
            Request::PeerLookup { peer } => self.lookup_peer(&peer).await,
            Request::PeerPin { peer, key } => {
                let id = endpoint(&peer)?;
                let peer = text::peer(&id);
                let fingerprint = text::compact::parse_fingerprint(&key);
                let full = text::parse_peer_auth_key(&key);
                if fingerprint.is_none() && full.is_none() {
                    return Err(api::Error::argument(
                        "peer authentication key or fingerprint",
                    ));
                }
                let key = full
                    .as_ref()
                    .map(text::peer_auth_key)
                    .or_else(|| fingerprint.map(text::compact::fingerprint))
                    .unwrap();
                let mut core = self.core();
                let mut state = core.compact.clone();
                if let Some(fingerprint) = fingerprint {
                    // The journaled fingerprint takes precedence if a restart
                    // interrupts removal of the old full key.
                    if state.pins.insert(peer.clone(), fingerprint) != Some(fingerprint) {
                        state.cancel_pending(&id.0);
                        self.commit_compact(&mut core, state)?;
                        self.install_pins(&core);
                    }
                    core.try_update_saved(&self.paths, |saved| {
                        saved.peer_pins.remove(&peer);
                    })?;
                } else {
                    // Persist the full key before removing the fingerprint.
                    let previous = core.try_update_saved(&self.paths, |saved| {
                        saved.peer_pins.insert(peer.clone(), key.clone())
                    })?;
                    if state.pins.remove(&peer).is_some() || previous.as_ref() != Some(&key) {
                        state.cancel_pending(&id.0);
                        self.commit_compact(&mut core, state)?;
                    }
                }
                self.install_pins(&core);
                self.transport.retry_peer(&id);
                result(api::PeerPin { peer, key })
            }
            Request::PeerUnpin { peer } => {
                let id = endpoint(&peer)?;
                let mut core = self.core();
                let mut removed = core.try_update_saved(&self.paths, |saved| {
                    saved.peer_pins.remove(&text::peer(&id)).is_some()
                })?;
                let mut state = core.compact.clone();
                let removed_compact = state.pins.remove(&text::peer(&id)).is_some();
                if removed || removed_compact {
                    state.cancel_pending(&id.0);
                    self.commit_compact(&mut core, state)?;
                    removed |= removed_compact;
                }
                self.install_pins(&core);
                if removed {
                    self.transport.retry_peer(&id);
                }
                Ok(json!({ "peer": text::peer(&id), "removed": removed }))
            }
            Request::PeerAuthShow => result(self.peer_auth_key()),
            Request::PeerAuthRotate => {
                let paths = self.paths.clone();
                let passphrase = self.passphrase.clone();
                let keys = tokio::task::spawn_blocking(move || {
                    airc_keys::Keys::rotate_peer_auth(&paths, passphrase.as_ref())
                })
                .await
                .map_err(api::Error::internal)?
                .map_err(|error| match error {
                    airc_state::Error::Locked(_) => {
                        api::Error::new("keys_locked", "the keys are protected by a passphrase")
                    }
                    airc_state::Error::CredentialStore(error) => {
                        api::Error::new("keyring", error.to_string())
                    }
                    error => api::Error::internal(error),
                })?;
                let _core = self.core();
                self.transport
                    .set_peer_auth_key(keys.peer_auth)
                    .map_err(api::Error::internal)?;
                result(self.peer_auth_key())
            }
            _ => unreachable!("request belongs to the peer dispatcher"),
        }
    }

    /// This daemon's endpoint and peer authentication key.
    fn peer_auth_key(&self) -> api::PeerAuthKey {
        api::PeerAuthKey {
            endpoint: text::peer(&self.transport.peer_id()),
            key: text::peer_auth_key(&self.transport.peer_auth_key()),
        }
    }

    /// Gives the transport the pins of `owner-contacts.yaml` and the saved
    /// pins.
    pub(super) fn install_pins(&self, core: &Core) {
        self.transport.set_pins(core.pins());
        let saved = core.saved.peer_pins.iter().filter_map(|(peer, key)| {
            Some((
                endpoint(peer).ok()?,
                KeyFingerprint::peer_auth(&text::parse_peer_auth_key(key)?),
            ))
        });
        let fingerprints = core
            .compact
            .pins
            .iter()
            .filter_map(|(peer, key)| Some((endpoint(peer).ok()?, *key)));
        let owners = core
            .owner_pins
            .iter()
            .map(|(peer, key)| (peer.clone(), KeyFingerprint::peer_auth(key)));
        self.transport.set_compact_pins(saved, owners, fingerprints);
    }

    /// The API form of `peer`, named through `lookup`.
    fn peer(
        &self,
        core: &mut Core,
        lookup: &NameLookup,
        peer: &PeerId,
        addr: Option<String>,
        version_notices: Vec<api::PeerVersion>,
    ) -> api::Peer {
        let (connection, contact) = self.transport.peer_state(peer);
        let history = core
            .saved
            .peer_history
            .get(&text::peer(peer))
            .copied()
            .unwrap_or_default();
        let connected = connection.is_some();
        let (key_exchange, peer_auth, peer_auth_key) = match connection {
            Some(connection) => {
                let (result, key) = match connection.peer_auth {
                    Some(PeerAuth::Authenticated(key)) => {
                        (Some(api::PeerAuth::Authenticated), Some(key))
                    }
                    Some(PeerAuth::Unpinned(key)) => (Some(api::PeerAuth::Unpinned), Some(key)),
                    Some(PeerAuth::Absent) => (Some(api::PeerAuth::Absent), None),
                    Some(PeerAuth::Failed(_)) => (Some(api::PeerAuth::Failed), None),
                    None => (None, None),
                };
                (
                    connection.key_exchange,
                    result,
                    key.as_ref().map(text::peer_auth_key),
                )
            }
            None => (None, None, None),
        };
        let now = now();
        let connected_ms = if connected {
            Some(now)
        } else {
            contact.connected_ms.max(history.connected_ms)
        };
        api::Peer {
            peer: text::peer(peer),
            addr,
            connected,
            key_exchange,
            peer_auth,
            peer_auth_key,
            release: core.node.peer_release(peer).map(Into::into),
            observed_sync: core.node.peer_sync_version(peer),
            version_notices,
            state: Some(api::PeerState::of(
                connected,
                connected_ms,
                contact.failing_since_ms,
                now,
            )),
            added_ms: history.added_ms,
            connected_ms,
            failing_since_ms: contact.failing_since_ms,
            failure: contact.failure,
            name: self.peer_name(core, lookup, peer),
        }
    }

    /// Records when each peer added by address was last connected, forgets
    /// peers no longer added, and saves the history when it changed.
    pub(super) fn record_contacts(&self, core: &mut Core) {
        let now = now();
        let saved: BTreeSet<PeerId> = core
            .saved
            .peers
            .iter()
            .filter_map(|token| text::parse_peer_addr(token))
            .map(|addr| addr.peer)
            .collect();
        let mut changed = false;
        let before = core.saved.peer_history.len();
        let keep: BTreeSet<String> = saved.iter().map(text::peer).collect();
        core.saved
            .peer_history
            .retain(|peer, _| keep.contains(peer));
        changed |= core.saved.peer_history.len() != before;
        for peer in &saved {
            let seen = match self.transport.peer_state(peer) {
                (Some(_), _) => Some(now),
                (None, contact) => contact.connected_ms,
            };
            let Some(seen) = seen else {
                continue;
            };
            let history = core.saved.peer_history.entry(text::peer(peer)).or_default();
            if history.connected_ms.is_none_or(|known| known < seen) {
                history.connected_ms = Some(seen);
                changed = true;
            }
        }
        if changed {
            core.store_saved_or_warn(&self.paths, "peer history");
        }
    }

    pub(super) fn owner_only(&self, core: &Core, peer: &PeerId) -> bool {
        core.owner_routes.contains(peer) && !self.transport.has_public_address(peer)
    }

    /// Endpoints used for ordinary channel sync and fetches. Pairing alone
    /// does not turn an endpoint into a channel peer.
    pub(super) fn peers(&self, core: &Core) -> BTreeSet<PeerId> {
        self.peers_with_connections(core, self.transport.connected())
    }

    /// Uses the same connection snapshot for the whole maintenance round.
    pub(super) fn peers_with_connections(
        &self,
        core: &Core,
        connected: impl IntoIterator<Item = PeerId>,
    ) -> BTreeSet<PeerId> {
        let mut peers: BTreeSet<PeerId> = connected
            .into_iter()
            .filter(|peer| !self.owner_only(core, peer))
            .collect();
        peers.extend(
            core.saved
                .peers
                .iter()
                .filter_map(|token| text::parse_peer_addr(token))
                .map(|addr| addr.peer)
                .filter(|peer| !self.owner_only(core, peer)),
        );
        peers
    }

    pub(super) async fn lookup_peer(&self, endpoint: &str) -> Result<Value, api::Error> {
        let id = text::unhex(endpoint).ok_or_else(|| api::Error::argument("endpoint ID"))?;
        let addr = self
            .transport
            .lookup(&PeerId(id))
            .await
            .map_err(|error| match error {
                Error::PeerId => api::Error::argument("endpoint ID"),
                _ => api::Error::retryable(
                    "peer_not_found",
                    "address lookup found no route to the endpoint",
                ),
            })?;
        Ok(json!(hint(addr)))
    }

    pub(super) async fn discover_peers(&self, token: &str) -> Result<Value, api::Error> {
        let addr = text::parse_peer_addr(token).ok_or_else(|| api::Error::argument("address"))?;
        let found = self
            .transport
            .discover(&addr)
            .await
            .map_err(|error| match error {
                Error::Address(_) | Error::PeerId => api::Error::argument("address"),
                Error::HybridRequired => api::Error::new(
                    "peer_hybrid_required",
                    "the bootstrap connection did not negotiate X25519MLKEM768",
                ),
                Error::PeerAuthAbsent | Error::PeerAuthUnpinned | Error::PeerAuthFailed(_) => {
                    peer_auth_error(&error).expect("a peer authentication error")
                }
                Error::SharingDisabled => api::Error::new(
                    "peer_sharing_disabled",
                    "the bootstrap peer has sharing disabled",
                ),
                _ => api::Error::retryable(
                    "peer_discovery_failed",
                    "the bootstrap peer did not complete discovery",
                ),
            })?;
        let peers: Vec<_> = found.into_iter().map(hint).collect();
        Ok(json!({ "peers": peers }))
    }
}

/// Certified migrations whose successor suite this build cannot use.
pub(super) fn suite_notices(core: &Core) -> impl Iterator<Item = api::SuiteNotice> {
    core.node
        .unsupported_successors()
        .map(|observed| api::SuiteNotice {
            peer: text::peer(&observed.peer),
            channel: text::channel(&observed.source),
            successor: text::channel(&observed.successor),
            suite: format!("{:04x}", observed.suite().0),
            count: observed.count,
        })
}

pub(super) fn version_notices(core: &Core) -> impl Iterator<Item = (PeerId, api::PeerVersion)> {
    core.node
        .version_observations()
        .map(|(peer, kind, notice)| {
            let (layer, supported) = match kind {
                airc_node::VersionKind::Sync => (api::VersionLayer::Sync, airc_proto::WIRE_VERSION),
                airc_node::VersionKind::Envelope => (
                    api::VersionLayer::Envelope,
                    airc_proto::MAX_ENVELOPE_VERSION,
                ),
            };
            (
                peer.clone(),
                api::PeerVersion {
                    peer: text::peer(peer),
                    layer,
                    version: notice.version,
                    supported,
                    count: notice.count,
                },
            )
        })
}

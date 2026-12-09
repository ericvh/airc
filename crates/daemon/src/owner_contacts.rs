//! Restores locally configured owner pins and authenticated contact routes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_net::iroh::Transport;
use airc_net::{PeerAddr, PeerId};
use airc_node::{Node, OwnerResolution, Stored};
use airc_proto::owner::{OwnerId, OwnerRecord, VerifiedOwnerHistory};
use airc_proto::{TransportKind, limits};
use serde::Deserialize;

use crate::settings::{self, refused};
use crate::{state, text};

/// Version 2 lets a route carry the peer authentication key of its
/// endpoint.
const VERSION: u32 = 2;
/// The step from version 1, whose routes are address tokens: version 2
/// reads them unchanged. A route map, which version 1 does not have, is
/// replaced by [`VERSION_1_ROUTE_MAP`], which loading refuses.
const UPGRADES: &[settings::Upgrade] = &[mark_version_1_route_maps];
/// What the upgrade from version 1 puts in place of a route map.
const VERSION_1_ROUTE_MAP: &str = "a route map in a version 1 file";

fn mark_version_1_route_maps(keys: &mut settings::Mapping) {
    use settings::Value;
    let Some(Value::Sequence(owners)) = keys.get_mut("owners") else {
        return;
    };
    for owner in owners {
        for list in ["watch", "share"] {
            if let Some(Value::Sequence(routes)) = owner.get_mut(list) {
                for route in routes.iter_mut().filter(|route| route.is_mapping()) {
                    *route = Value::String(VERSION_1_ROUTE_MAP.to_owned());
                }
            }
        }
    }
}
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OWNERS: usize = 256;
const MAX_ROUTES: usize = 1024;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(rename = "version")]
    _version: u32,
    #[serde(default)]
    owners: Vec<OwnerTokens>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerTokens {
    id: String,
    #[serde(default)]
    records: Vec<String>,
    #[serde(default)]
    watch: Vec<RouteToken>,
    #[serde(default)]
    share: Vec<RouteToken>,
}

/// A route: an address token alone, or with the endpoint's peer
/// authentication key, which pins that key for the endpoint.
#[derive(Deserialize)]
#[serde(untagged)]
enum RouteToken {
    Addr(String),
    Paired(PairedRoute),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairedRoute {
    addr: String,
    #[serde(default)]
    peer_auth: Option<String>,
}

/// An endpoint of a pairing, with the peer authentication key pinned for
/// it.
struct Route {
    addr: PeerAddr,
    peer_auth: Option<PublicKey>,
}

struct Owner {
    id: OwnerId,
    records: Vec<OwnerRecord>,
    watch: Vec<Route>,
    share: Vec<Route>,
}

/// Checks the owner-contact file's structure and any supplied signed paths.
pub fn check_owner_contacts(paths: &state::Paths) -> Result<(), state::Error> {
    Pairings::load(paths)?.verify_paths(&Registry::default())
}

/// A node without transport for offline checks of owner evidence:
/// `restore` replays journal records into it, then the pins of
/// `owner-contacts.yaml` are applied.
pub(crate) fn offline_authority<E: From<state::Error>>(
    paths: &state::Paths,
    registry: Registry,
    restore: impl FnOnce(&mut Node) -> Result<(), E>,
) -> Result<Node, E> {
    let mut node = Node::new(
        registry,
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    restore(&mut node)?;
    Pairings::load(paths)?.restore_pins(&mut node)?;
    Ok(node)
}

/// The offline node of a state directory's pinned owner histories, read
/// from the journal and `owner-contacts.yaml`. Takes no lock.
pub(crate) fn owner_evidence(paths: &state::Paths) -> Result<Node, state::Error> {
    offline_authority(paths, Registry::default(), |node| {
        state::Journal::restore_owner_evidence(paths, node)
    })
}

/// The part of a journal checkpoint an offline writer restores.
#[derive(Clone, Copy)]
pub(crate) enum Checkpoint {
    /// Owner histories.
    Owner,
    /// Migration policies and votes, with the owner histories.
    Migration,
}

/// A stopped daemon's offline node, its open journal, and the state
/// directory lock that covers both.
///
/// Claims the lock, opens the journal, restores `checkpoint` and the
/// records `keep` selects, applies the pins of `owner-contacts.yaml`, and
/// journals what the restore produced. `refused` maps the node's refusal
/// of the checkpoint or a record.
pub(crate) fn offline_writer<E: From<state::Error>>(
    paths: &state::Paths,
    registry: Registry,
    checkpoint: Checkpoint,
    keep: impl Fn(&Stored) -> bool,
    refused: impl Fn(airc_node::Error) -> E,
) -> Result<(Node, state::Journal, File), E> {
    let lock = crate::local::claim_stopped_daemon(paths)
        .map_err(state::io_at(&paths.dir.join("daemon.lock")))?;
    let (mut journal, contents) = state::Journal::open(paths)?;
    let mut node = offline_authority(paths, registry, |node| {
        if let Some(saved) = contents.checkpoint {
            match checkpoint {
                Checkpoint::Owner => node.restore_owner_checkpoint(&saved.state),
                Checkpoint::Migration => node.restore_migration_checkpoint(&saved.state),
            }
            .map_err(&refused)?;
        }
        for record in contents.records {
            if keep(&record) {
                node.restore(record).map_err(&refused)?;
            }
        }
        Ok::<_, E>(())
    })?;
    journal.append(&node.take_stored())?;
    Ok((node, journal, lock))
}

pub(crate) struct Pairings {
    path: PathBuf,
    owners: Vec<Owner>,
}

impl Pairings {
    pub(crate) fn load(paths: &state::Paths) -> Result<Self, state::Error> {
        let path = paths.dir.join("owner-contacts.yaml");
        let config: Config = settings::inspect_bounded(&path, VERSION, UPGRADES, MAX_FILE_BYTES)?;
        if config.owners.len() > MAX_OWNERS {
            return Err(refused(
                &path,
                format!("more than {MAX_OWNERS} owner entries"),
            ));
        }
        let mut remaining = MAX_ROUTES;
        let owners = config
            .owners
            .into_iter()
            .enumerate()
            .map(|(index, owner)| {
                let invalid = |message: &str| owner_error(&path, index, message);
                let id = text::parse_owner(&owner.id).ok_or_else(|| invalid("invalid owner ID"))?;
                let count = owner.watch.len() + owner.share.len();
                remaining = remaining
                    .checked_sub(count)
                    .ok_or_else(|| refused(&path, format!("more than {MAX_ROUTES} routes")))?;
                let records = path_records(&owner.records).map_err(|reason| invalid(&reason))?;
                let addresses = |tokens: Vec<RouteToken>| -> Result<Vec<Route>, state::Error> {
                    tokens
                        .into_iter()
                        .map(|token| {
                            let (token, peer_auth) = match token {
                                RouteToken::Addr(addr) if addr == VERSION_1_ROUTE_MAP => {
                                    return Err(invalid(
                                        "a route with 'addr' and 'peer_auth' needs 'version: 2'",
                                    ));
                                }
                                RouteToken::Addr(addr) => (addr, None),
                                RouteToken::Paired(PairedRoute { addr, peer_auth }) => {
                                    (addr, peer_auth)
                                }
                            };
                            let addr = text::parse_peer_addr(&token)
                                .ok_or_else(|| invalid("invalid peer address token"))?;
                            addr.validate()
                                .map_err(|error| invalid(&error.to_string()))?;
                            let peer_auth = peer_auth
                                .map(|key| {
                                    text::parse_peer_auth_key(&key)
                                        .ok_or_else(|| invalid("invalid peer authentication key"))
                                })
                                .transpose()?;
                            Ok(Route { addr, peer_auth })
                        })
                        .collect::<Result<Vec<_>, _>>()
                };
                Ok(Owner {
                    id,
                    records,
                    watch: addresses(owner.watch)?,
                    share: addresses(owner.share)?,
                })
            })
            .collect::<Result<_, state::Error>>()?;
        Ok(Self { path, owners })
    }

    pub(super) fn verify_paths(&self, registry: &Registry) -> Result<(), state::Error> {
        for (index, owner) in self.owners.iter().enumerate() {
            if !owner.records.is_empty() {
                VerifiedOwnerHistory::verify(&owner.id, &owner.records, registry)
                    .map_err(|error| owner_error(&self.path, index, &error.to_string()))?;
            }
        }
        Ok(())
    }

    /// The peer authentication keys that pairings pin, by endpoint.
    pub(crate) fn peer_auth_pins(&self) -> Vec<(PeerId, PublicKey)> {
        self.owners
            .iter()
            .flat_map(|owner| owner.watch.iter().chain(&owner.share))
            .filter_map(|route| Some((route.addr.peer.clone(), route.peer_auth.clone()?)))
            .collect()
    }

    pub(crate) fn restore_pins(&self, node: &mut Node) -> Result<(), state::Error> {
        for (index, owner) in self.owners.iter().enumerate() {
            let invalid = |message: &str| owner_error(&self.path, index, message);
            if !owner.records.is_empty() {
                node.pin_owner(owner.id.clone(), &owner.records)
                    .map_err(|error| invalid(&error.to_string()))?;
            }
        }
        Ok(())
    }

    pub(super) fn install(
        &self,
        node: &mut Node,
        transport: &Transport,
    ) -> Result<BTreeSet<PeerId>, state::Error> {
        let mut routes = BTreeMap::<PeerId, PeerAddr>::new();
        self.restore_pins(node)?;
        for (index, owner) in self.owners.iter().enumerate() {
            let invalid = |message: &str| owner_error(&self.path, index, message);
            if matches!(node.owner_contact(&owner.id), OwnerResolution::Unknown) {
                return Err(invalid("no pinned enrollment; supply signed records"));
            }
            for (share, endpoints) in [(false, &owner.watch), (true, &owner.share)] {
                for Route { addr, .. } in endpoints {
                    if &addr.peer == node.peer_id() {
                        return Err(invalid("contact endpoint is this daemon"));
                    }
                    let registration = if share {
                        node.share_owner_with(addr.peer.clone(), owner.id.clone())
                    } else {
                        node.watch_owner_at(addr.peer.clone(), owner.id.clone())
                    };
                    registration.map_err(|error| invalid(&error.to_string()))?;
                    merge_route(&mut routes, addr);
                }
            }
        }
        routes
            .into_iter()
            .map(|(peer, addr)| {
                transport.add_private_peer(&addr).map_err(|error| {
                    refused(
                        &self.path,
                        format!("endpoint {}: {error}", text::peer(&peer)),
                    )
                })?;
                Ok(peer)
            })
            .collect()
    }
}

fn merge_route(routes: &mut BTreeMap<PeerId, PeerAddr>, addr: &PeerAddr) {
    use std::collections::btree_map::Entry;

    match routes.entry(addr.peer.clone()) {
        Entry::Vacant(entry) => {
            entry.insert(addr.clone());
        }
        Entry::Occupied(mut entry) => {
            let existing = entry.get_mut();
            existing.direct.extend(addr.direct.iter().copied());
            existing.direct.sort_unstable();
            existing.direct.dedup();
            existing.relays.extend(addr.relays.iter().cloned());
            existing.relays.sort_unstable();
            existing.relays.dedup();
        }
    }
}

fn path_records(records: &[String]) -> Result<Vec<OwnerRecord>, String> {
    if records.len() > limits::MAX_OWNER_TRANSFER_RECORDS {
        return Err(format!(
            "more than {} records",
            limits::MAX_OWNER_TRANSFER_RECORDS
        ));
    }
    let mut remaining = limits::MAX_OWNER_TRANSFER_BYTES * 2;
    records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let index = index + 1;
            if record.len() > limits::MAX_OWNER_RECORD_BYTES * 2 || record.len() > remaining {
                return Err(format!(
                    "record {index}: owner history exceeds the size limit"
                ));
            }
            remaining -= record.len();
            let bytes = text::unhex(record)
                .ok_or_else(|| format!("record {index}: expected hexadecimal"))?;
            OwnerRecord::from_bytes(&bytes).map_err(|error| format!("record {index}: {error}"))
        })
        .collect()
}

fn owner_error(path: &Path, index: usize, message: &str) -> state::Error {
    refused(path, format!("owner entry {}: {message}", index + 1))
}

#[cfg(test)]
mod tests {
    use airc_crypto::suites::Hybrid;
    use airc_crypto::{Digest, Suite, SuiteId};
    use airc_proto::owner::OwnerRecordId;

    use super::*;

    /// The Ed25519 base point: a valid endpoint key.
    const ENDPOINT: &str = "5866666666666666666666666666666666666666666666666666666666666666";

    fn fixture(version: u32, watch: serde_json::Value) -> (tempfile::TempDir, state::Paths) {
        let temp = tempfile::tempdir().unwrap();
        let paths = state::Paths::at(temp.path());
        let owner = OwnerId(OwnerRecordId(Digest::new(SuiteId(1), vec![1; 32])));
        let config = serde_json::json!({
            "version": version,
            "owners": [{"id": text::owner(&owner), "watch": watch}],
        });
        std::fs::write(paths.dir.join("owner-contacts.yaml"), config.to_string()).unwrap();
        (temp, paths)
    }

    fn addr() -> String {
        text::peer_addr(&PeerAddr {
            peer: PeerId(text::unhex(ENDPOINT).unwrap()),
            relays: Vec::new(),
            direct: vec!["127.0.0.1:4433".parse().unwrap()],
        })
    }

    #[test]
    fn version_1_routes_read_as_version_2_routes_without_pins() {
        let (_temp, paths) = fixture(1, serde_json::json!([addr()]));
        let before = std::fs::read(paths.dir.join("owner-contacts.yaml")).unwrap();
        let pairings = Pairings::load(&paths).unwrap();
        assert_eq!(pairings.owners[0].watch.len(), 1);
        assert!(pairings.peer_auth_pins().is_empty());
        // The file is the user's: it is read, not rewritten.
        assert_eq!(
            std::fs::read(paths.dir.join("owner-contacts.yaml")).unwrap(),
            before
        );
    }

    #[test]
    fn a_version_1_file_refuses_a_route_map() {
        let (_, key) = Hybrid.sig_keygen(&mut OsEntropy).unwrap();
        for route in [
            serde_json::json!({"addr": addr(), "peer_auth": text::peer_auth_key(&key)}),
            serde_json::json!({"addr": addr()}),
        ] {
            let (_temp, paths) = fixture(1, serde_json::json!([addr(), route]));
            match Pairings::load(&paths) {
                Err(state::Error::Settings { reason, .. }) => {
                    assert!(reason.contains("needs 'version: 2'"), "{reason}");
                }
                Err(error) => panic!("{error}"),
                Ok(pairings) => panic!("accepted: {:?}", pairings.peer_auth_pins()),
            }
        }
    }

    #[test]
    fn a_version_2_route_pins_its_peer_authentication_key() {
        let (_, key) = Hybrid.sig_keygen(&mut OsEntropy).unwrap();
        let watch = serde_json::json!([
            addr(),
            {"addr": addr(), "peer_auth": text::peer_auth_key(&key)},
        ]);
        let (_temp, paths) = fixture(2, watch);
        let pairings = Pairings::load(&paths).unwrap();
        assert_eq!(
            pairings.peer_auth_pins(),
            [(PeerId(text::unhex(ENDPOINT).unwrap()), key)]
        );

        for wrong in [
            serde_json::json!([{"addr": addr(), "peer_auth": "0003:00"}]),
            serde_json::json!([{"addr": addr(), "peer_auth": "x", "other": 1}]),
        ] {
            let (_temp, paths) = fixture(2, wrong);
            assert!(matches!(
                Pairings::load(&paths),
                Err(state::Error::Settings { .. })
            ));
        }
        let (_temp, paths) = fixture(3, serde_json::json!([]));
        assert!(matches!(
            Pairings::load(&paths),
            Err(state::Error::NewerVersion { found: 3, .. })
        ));
    }
}

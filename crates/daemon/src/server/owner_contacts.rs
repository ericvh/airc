//! Restores locally configured owner pins and authenticated contact routes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use airc_crypto::Registry;
use airc_net::{
    PeerId,
    iroh::{PeerAddr, Transport},
};
use airc_node::{Node, OwnerResolution};
use airc_proto::limits;
use airc_proto::owner::{OwnerId, OwnerRecord, VerifiedOwnerHistory};
use serde::Deserialize;

use crate::{settings, state, text};

const VERSION: u32 = 1;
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
    watch: Vec<String>,
    #[serde(default)]
    share: Vec<String>,
}

struct Owner {
    id: OwnerId,
    records: Vec<OwnerRecord>,
    watch: Vec<PeerAddr>,
    share: Vec<PeerAddr>,
}

pub(crate) struct Pairings {
    path: PathBuf,
    owners: Vec<Owner>,
}

impl Pairings {
    pub(crate) fn load(paths: &state::Paths) -> Result<Self, state::Error> {
        let path = paths.dir.join("owner-contacts.yaml");
        let config: Config = settings::inspect_bounded(&path, VERSION, MAX_FILE_BYTES)?;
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
                let addresses = |tokens: Vec<String>| -> Result<Vec<PeerAddr>, state::Error> {
                    tokens
                        .into_iter()
                        .map(|token| {
                            let addr = text::parse_peer_addr(&token)
                                .ok_or_else(|| invalid("invalid peer address token"))?;
                            addr.validate()
                                .map_err(|error| invalid(&error.to_string()))?;
                            Ok(addr)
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
            for (share, addresses) in [(false, &owner.watch), (true, &owner.share)] {
                for addr in addresses {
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

fn refused(path: &Path, reason: String) -> state::Error {
    state::Error::Settings {
        path: path.to_owned(),
        reason,
    }
}

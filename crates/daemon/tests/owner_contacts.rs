//! Daemon reconfiguration and journal replay for detached contact histories.

#[path = "owner_contacts/adoption.rs"]
mod adoption;
#[path = "owner_contacts/behaviour.rs"]
mod behaviour;
mod common;
#[path = "common/owner_history.rs"]
mod owner_history;

use std::time::Duration;

use airc_api::{
    api::{Peer, Request},
    client,
};
use airc_crypto::{Registry, SeededEntropy};
use airc_daemon::state::{Journal, Keys};
use airc_net::PeerId;
use airc_node::{Node, Stored};
use airc_proto::owner::OwnerId;
use airc_proto::{TransportKind, owner::OwnerRecord};
use airc_state::Paths;
use common::{Daemon, options};
use owner_history::{configure, enroll};

const DEADLINE: Duration = Duration::from_secs(15);

impl Daemon {
    async fn peers(&self) -> Vec<Peer> {
        let mut result = client::call(&self.paths, &Request::PeerList).await.unwrap();
        serde_json::from_value(result["peers"].take()).unwrap()
    }
}

fn directory() -> tempfile::TempDir {
    common::directory("airc-owner-")
}

fn history_records(paths: &Paths, owner: &OwnerId) -> Vec<Vec<Vec<u8>>> {
    let (_, journal) = Journal::open(paths).unwrap();
    journal
        .records
        .into_iter()
        .filter_map(|entry| match entry {
            Stored::OwnerHistory {
                owner: pinned,
                records,
            } if &pinned == owner => Some(records),
            _ => None,
        })
        .collect()
}

fn identity(root: &tempfile::TempDir, name: &str) -> Paths {
    let paths = Paths::at(root.path().join(name));
    Keys::create(&paths, None).unwrap();
    paths
}

fn owner_replica(seed: &[u8]) -> Node {
    Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(seed)),
    )
}

fn encoded(records: &[OwnerRecord]) -> Vec<Vec<u8>> {
    records
        .iter()
        .map(|record| record.to_bytes().unwrap())
        .collect()
}

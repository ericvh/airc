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
    api::{Peer, Request, Status},
    client,
};
use airc_daemon::state::Journal;
use airc_node::Stored;
use airc_proto::owner::OwnerId;
use airc_state::Paths;
use common::{Daemon, options};
use owner_history::{configure, enroll};
use tokio::time;

const DEADLINE: Duration = Duration::from_secs(15);

impl Daemon {
    async fn status(&self) -> Status {
        let result = client::call(&self.paths, &Request::Status).await.unwrap();
        serde_json::from_value(result).unwrap()
    }

    async fn peers(&self) -> Vec<Peer> {
        let mut result = client::call(&self.paths, &Request::PeerList).await.unwrap();
        serde_json::from_value(result["peers"].take()).unwrap()
    }

    async fn stop(mut self) {
        time::timeout(DEADLINE, async {
            client::call(&self.paths, &Request::Stop).await.unwrap();
            (&mut self.task).await.unwrap().unwrap();
        })
        .await
        .unwrap();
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

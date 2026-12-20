//! Delegation adoption through the socket and from stopped state.

use std::collections::BTreeMap;
use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use airc_api::{
    api::{Request, op},
    client, text,
};
use airc_daemon::{
    identity::{self, Terms},
    state::{Journal, Keys},
};
use airc_proto::{Delegation, ParticipantKind, Signed};
use airc_state::{Error, Paths};
use cucumber::{World, given, then, when};

use super::{Daemon, configure, directory, enroll, history_records};

type Chain = Vec<Signed<Delegation>>;

#[derive(Debug)]
enum Refusal {
    Live(client::Error),
    Offline(Error),
}

struct ActiveDelegation {
    file: Vec<u8>,
    contact: String,
}

#[derive(World)]
#[world(init = Self::new)]
struct Adoption {
    owners: BTreeMap<&'static str, Paths>,
    agent: Paths,
    chains: BTreeMap<String, Chain>,
    daemon: Option<Daemon>,
    accepted: Option<ActiveDelegation>,
    adoption: Option<Result<(), Refusal>>,
    issuance: Option<Result<Chain, Error>>,
    journal_before: Option<[Option<Vec<u8>>; 2]>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Adoption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Adoption")
            .field("agent", &self.agent.dir)
            .field("running", &self.daemon.is_some())
            .finish_non_exhaustive()
    }
}

impl Adoption {
    fn new() -> Self {
        let root = directory();
        Self {
            owners: ["former", "active"]
                .map(|name| (name, super::identity(&root, name)))
                .into(),
            agent: super::identity(&root, "agent"),
            chains: BTreeMap::new(),
            daemon: None,
            accepted: None,
            adoption: None,
            issuance: None,
            journal_before: None,
            _directory: root,
        }
    }

    fn issue(&self, signer: &str) -> Result<Chain, Error> {
        let issuer = &self.owners[signer];
        identity::delegate(
            issuer,
            None,
            &Keys::public(&self.agent).unwrap().identity,
            Terms {
                kind: ParticipantKind::Agent,
                may_delegate: false,
                channels: Vec::new(),
                not_after_ms: None,
            },
            1,
        )
    }

    fn journal_files(&self) -> [PathBuf; 2] {
        [self.agent.journal(), self.agent.dir.join("journal.db-wal")]
    }

    fn journal_data(&self) -> [Option<Vec<u8>>; 2] {
        let [journal, wal] = self.journal_files();
        // SQLite can create an empty WAL when it inspects a database.
        [
            read_if_present(&journal),
            read_if_present(&wal).filter(|bytes| !bytes.is_empty()),
        ]
    }

    async fn start(&mut self) {
        assert!(self.daemon.is_none());
        self.daemon = Some(Daemon::start(&self.agent).await);
    }

    async fn stop(&mut self) {
        self.daemon.take().unwrap().stop().await;
    }
}

#[given(regex = r"^the (former|active) owner issues a delegation to the agent$")]
fn delegation(s: &mut Adoption, signer: String) {
    let chain = s.issue(&signer).unwrap();
    s.chains.insert(signer, chain);
}

#[given(
    regex = r"^the (agent|former owner) has the signed recovery in (its configuration|its journal tail|its checkpoint)$"
)]
async fn agent_evidence(s: &mut Adoption, actor: String, source: String) {
    let (owner, records) = enroll(&s.owners["former"]);
    let paths = if actor == "agent" {
        &s.agent
    } else {
        &s.owners["former"]
    };
    configure(paths, &owner, &records, &[], &[]);
    if source == "its configuration" {
        assert!(!paths.journal().exists());
        return;
    }

    assert_eq!(actor, "agent");
    s.start().await;
    s.stop().await;
    std::fs::remove_file(s.agent.dir.join("owner-contacts.yaml")).unwrap();
    let expected = super::encoded(&records);
    assert_eq!(history_records(&s.agent, &owner), [expected]);
    let (mut journal, contents) = Journal::open(&s.agent).unwrap();
    assert!(contents.checkpoint.is_none());
    if source == "its checkpoint" {
        let mut node = super::owner_replica(b"offline owner check");
        for stored in contents.records {
            node.restore(stored).unwrap();
        }
        journal.checkpoint(&mut node).unwrap();
        drop(journal);
        let (_, contents) = Journal::open(&s.agent).unwrap();
        assert!(contents.checkpoint.is_some());
        assert!(contents.records.is_empty());
    }
}

#[given("the agent starts")]
#[when("the agent starts")]
async fn start(s: &mut Adoption) {
    s.start().await;
}

#[when("the agent stops")]
async fn stop(s: &mut Adoption) {
    s.stop().await;
}

#[when(
    regex = r"^the agent asks to adopt the (former|active) owner's delegation (over the local socket|while stopped)$"
)]
async fn adopt(s: &mut Adoption, signer: String, method: String) {
    s.adoption = Some(if method == "while stopped" {
        assert!(s.daemon.is_none());
        s.journal_before = Some(s.journal_data());
        identity::adopt(&s.agent, &s.chains[&signer], 1)
            .map(drop)
            .map_err(Refusal::Offline)
    } else {
        assert!(s.daemon.is_some());
        let delegation = text::delegation(&s.chains[&signer]);
        client::call(
            &s.agent,
            &Request::IdentityAdopt(op::IdentityAdopt { delegation }),
        )
        .await
        .map(drop)
        .map_err(Refusal::Live)
    });
}

#[then("the agent serves the active owner's delegation")]
async fn active_delegation(s: &mut Adoption) {
    s.adoption.take().unwrap().unwrap();
    let status = s.daemon.as_ref().unwrap().status().await;
    assert_eq!(
        status.owner,
        text::identity(&Keys::public(&s.owners["active"]).unwrap().identity),
    );
    let file = std::fs::read(s.agent.delegation()).unwrap();
    assert_eq!(file, text::delegation(&s.chains["active"]).as_bytes());
    s.accepted = Some(ActiveDelegation {
        file,
        contact: status.contact,
    });
}

#[then(regex = r"^(adoption|issuance) is refused because the signer is retired$")]
fn retired(s: &mut Adoption, operation: String) {
    let refusal = if operation == "issuance" {
        Refusal::Offline(s.issuance.take().unwrap().unwrap_err())
    } else {
        s.adoption.take().unwrap().unwrap_err()
    };
    assert!(
        match &refusal {
            Refusal::Live(client::Error::Api(error)) =>
                error.code == "delegation" && error.message.contains("retired"),
            Refusal::Offline(Error::Delegation(reason)) => reason.contains("retired"),
            _ => false,
        },
        "expected retired signer refusal, got {refusal:?}"
    );
}

#[then("the agent's active delegation file and contact stay unchanged")]
async fn active_unchanged(s: &mut Adoption) {
    let accepted = s.accepted.as_ref().unwrap();
    assert_eq!(std::fs::read(s.agent.delegation()).unwrap(), accepted.file);
    assert_eq!(
        s.daemon.as_ref().unwrap().status().await.contact,
        accepted.contact
    );
}

#[then("the agent leaves no delegation file")]
fn no_delegation(s: &mut Adoption) {
    assert!(!s.agent.delegation().exists());
}

#[then("the agent's journal data stays unchanged")]
fn journal_unchanged(s: &mut Adoption) {
    let before = s.journal_before.take().unwrap();
    for ((path, original), data) in s.journal_files().iter().zip(before).zip(s.journal_data()) {
        assert!(data == original, "{} changed", path.display());
    }
}

fn read_if_present(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => panic!("read {}: {error}", path.display()),
    }
}

#[when("the former owner tries to issue a new delegation to the agent")]
fn issue_after_recovery(s: &mut Adoption) {
    s.issuance = Some(s.issue("former"));
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Adoption>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/identity/adoption.feature"
);
cucumber::step_usage_test!(Adoption, FEATURES);

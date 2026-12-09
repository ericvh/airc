//! Daemon reconfiguration and journal replay for detached contact histories.

use std::time::Duration;

use airc_api::{
    api::{Peer, Request, Status},
    client, text,
};
use airc_crypto::{Registry, SeededEntropy};
use airc_daemon::{
    Options, run,
    state::{Journal, Keys, MigrationAuthority},
};
use airc_net::iroh::Transport;
use airc_net::{Config, Relays};
use airc_node::Stored;
use airc_proto::owner::{
    OwnerChange, OwnerExchange, OwnerId, OwnerKeys, OwnerLink, OwnerRecord, RecoveryLink,
    RecoveryPolicy,
};
use airc_state::Paths;
use serde_json::json;
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle, time};

const DEADLINE: Duration = Duration::from_secs(15);

struct Daemon {
    task: JoinHandle<Result<airc_daemon::Ended, airc_daemon::Error>>,
    paths: Paths,
}

impl Daemon {
    async fn start(paths: &Paths) -> Self {
        Self::start_with(options(paths)).await
    }

    async fn start_with(options: Options) -> Self {
        let paths = options.paths.clone();
        let (ready, started) = oneshot::channel();
        let task = tokio::spawn(run(options, move || {
            let _ = ready.send(());
        }));
        if !matches!(time::timeout(DEADLINE, started).await, Ok(Ok(()))) {
            assert!(
                !task.is_finished(),
                "daemon failed to start: {:?}",
                task.await
            );
            task.abort();
            panic!("daemon startup timed out");
        }
        Self { task, paths }
    }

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

impl Drop for Daemon {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn options(paths: &Paths) -> Options {
    Options {
        paths: paths.clone(),
        relays: Relays::Disabled,
        direct: true,
        require_hybrid: false,
        require_peer_auth: false,
        share_known_peers: false,
        discover_lan: false,
        dns_discovery: None,
        passphrase: None,
        loopback: true,
        advertise_name: false,
        program_check: None,
    }
}

fn directory() -> TempDir {
    let mut dir = tempfile::Builder::new();
    dir.prefix("airc-owner-");
    #[cfg(unix)]
    {
        dir.tempdir_in("/tmp").unwrap()
    }
    #[cfg(not(unix))]
    {
        dir.tempdir().unwrap()
    }
}

fn enroll(paths: &Paths) -> (OwnerId, [OwnerRecord; 2]) {
    let registry = Registry::default();
    let held = Keys::load(paths, None).unwrap();
    let public = Keys::public(paths).unwrap();
    let suite = registry.get(public.identity.suite).unwrap();
    let mut entropy = SeededEntropy::new(b"daemon contact recovery fixture");
    let (offline, recovery_signer) = suite.sig_keygen(&mut entropy).unwrap();
    let (next, signing) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
    let current = OwnerKeys {
        signing: public.identity,
        encapsulation: public.kem,
    };
    let enroll = OwnerChange::Enroll {
        keys: current.clone(),
        recovery: RecoveryPolicy::new(1, vec![recovery_signer], &registry).unwrap(),
    };
    let owner = enroll.enrollment_id(&registry).unwrap();
    let sign = |change: &OwnerChange, signers: [&airc_crypto::SecretKey; 2]| {
        let proofs = signers
            .into_iter()
            .map(|key| change.endorse(key, &registry).unwrap())
            .collect();
        OwnerRecord::new(change, proofs).unwrap()
    };
    let root = sign(&enroll, [&held.identity, &offline]);
    let recover = OwnerChange::Recover {
        link: OwnerLink {
            owner: owner.clone(),
            previous: owner.0.clone(),
            sequence: 1,
            current,
        },
        authority: RecoveryLink {
            previous: owner.0.clone(),
            sequence: 1,
        },
        replacement: OwnerKeys {
            signing,
            encapsulation,
        },
    };
    (owner, [root, sign(&recover, [&offline, &next])])
}

fn configure(
    paths: &Paths,
    owner: &OwnerId,
    records: &[OwnerRecord],
    watch: &[String],
    share: &[String],
) {
    let records: Vec<_> = records
        .iter()
        .map(|record| text::hex(&record.to_bytes().unwrap()))
        .collect();
    let config = json!({
        "version": 1,
        "owners": [{"id": text::owner(owner), "records": records, "watch": watch, "share": share}]
    });
    std::fs::write(paths.dir.join("owner-contacts.yaml"), config.to_string()).unwrap();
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

#[tokio::test]
async fn configured_contacts_exchange_and_keep_verified_history_after_restart() {
    let root = directory();
    let provider = Paths::at(root.path().join("owner"));
    let watcher = Paths::at(root.path().join("watcher"));
    Keys::create(&provider, None).unwrap();
    Keys::create(&watcher, None).unwrap();

    let discover = Daemon::start(&watcher).await;
    let watcher_status = discover.status().await;
    discover.stop().await;
    let mut address = text::parse_peer_addr(&watcher_status.addr).unwrap();
    address.direct.clear();
    address.relays.clear();

    let (owner, records) = enroll(&provider);
    configure(
        &provider,
        &owner,
        &records,
        &[],
        &[text::peer_addr(&address)],
    );
    let provider_daemon = Daemon::start(&provider).await;
    let provider_status = provider_daemon.status().await;
    configure(
        &watcher,
        &owner,
        &records[..1],
        std::slice::from_ref(&provider_status.addr),
        &[],
    );

    let watcher_daemon = Daemon::start(&watcher).await;
    assert_eq!(watcher_daemon.status().await.channels, 0);
    assert_eq!(provider_daemon.status().await.channels, 0);
    let expected: Vec<_> = records
        .iter()
        .map(|record| record.to_bytes().unwrap())
        .collect();
    time::timeout(DEADLINE, async {
        loop {
            if history_records(&watcher, &owner).last() == Some(&expected) {
                break;
            }
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("signed recovery did not reach the watcher");
    watcher_daemon.stop().await;

    // A stored address with no usable route must not replace the private hints.
    let mut stale = text::parse_peer_addr(&provider_status.addr).unwrap();
    stale.direct.clear();
    stale.relays.clear();
    let mut saved = airc_daemon::state::Saved::load(&watcher).unwrap();
    saved.peers.push(text::peer_addr(&stale));
    saved.store(&watcher).unwrap();
    // An existing journal pin can supply the starting history on the next run.
    configure(
        &watcher,
        &owner,
        &[],
        std::slice::from_ref(&provider_status.addr),
        &[],
    );
    let watcher_daemon = Daemon::start(&watcher).await;
    let peers = watcher_daemon.peers().await;
    assert_eq!(peers.len(), 1);
    assert_eq!(
        peers[0].addr.as_deref(),
        Some(provider_status.addr.as_str())
    );
    time::timeout(DEADLINE, async {
        loop {
            if watcher_daemon.peers().await.iter().any(|peer| {
                peer.connected && peer.key_exchange.as_deref() == Some("X25519MLKEM768")
            }) {
                break;
            }
            time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("configured watcher did not reconnect with hybrid key exchange");
    watcher_daemon.stop().await;
    provider_daemon.stop().await;
    let imported = history_records(&watcher, &owner);
    assert_eq!(imported.len(), 2);
    assert_eq!(imported[1], expected);
}

#[tokio::test]
async fn only_owner_frames_are_sent_and_private_routes_stay_out_of_discovery() {
    let root = directory();
    let paths = Paths::at(root.path().join("watcher"));
    Keys::create(&paths, None).unwrap();
    let transport = || {
        Transport::bind(Config {
            relays: Relays::Disabled,
            direct: true,
            loopback: true,
            ..Config::default()
        })
    };
    let source = transport().await.unwrap();
    let outsider = transport().await.unwrap();
    let (owner, records) = enroll(&paths);
    configure(
        &paths,
        &owner,
        &records[..1],
        &[text::peer_addr(&source.addr())],
        &[],
    );
    let daemon = Daemon::start_with(Options {
        share_known_peers: true,
        ..options(&paths)
    })
    .await;
    let address = text::parse_peer_addr(&daemon.status().await.addr).unwrap();
    assert!(outsider.discover(&address).await.unwrap().is_empty());

    // A channel-sync request from that endpoint must not elicit a reply.
    source.add_peer(&address).unwrap();
    let unrelated = airc_proto::Wire::Sync {
        bindings: Vec::new(),
        summaries: Vec::new(),
        reply: false,
    };
    source
        .send(&address.peer, &unrelated.to_bytes().unwrap())
        .await
        .unwrap();

    // After connecting, subsequent rounds still carry only owner requests.
    for _ in 0..2 {
        let received = time::timeout(DEADLINE, source.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            OwnerExchange::from_bytes(&received.bytes),
            Ok(OwnerExchange::List { owner: known, .. }) if known == owner
        ));
    }
    assert!(outsider.discover(&address).await.unwrap().is_empty());
    daemon.stop().await;
    outsider.close().await;
    source.close().await;
}

#[tokio::test]
async fn refused_configuration_does_not_commit_a_partial_pin() {
    let root = directory();
    let paths = Paths::at(root.path().join("contact"));
    let other = Paths::at(root.path().join("other"));
    Keys::create(&paths, None).unwrap();
    Keys::create(&other, None).unwrap();
    let endpoint = Daemon::start(&other).await;
    let (owner, records) = enroll(&other);
    configure(
        &paths,
        &owner,
        &records,
        &[],
        &[endpoint.status().await.addr],
    );

    // Signatures and tokens are valid, but the watcher holds no owner signing key.
    airc_daemon::check_owner_contacts(&paths).unwrap();
    let error = run(options(&paths), || panic!("invalid pairing was served"))
        .await
        .unwrap_err();
    assert!(matches!(error, airc_daemon::Error::OwnerContacts(_)));
    assert!(error.to_string().contains("owner has no local signing key"));
    assert!(history_records(&paths, &owner).is_empty());
    endpoint.stop().await;

    configure(&paths, &owner, &records, &["not a peer token".into()], &[]);
    let error = airc_daemon::check_owner_contacts(&paths).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("owner entry 1: invalid peer address token")
    );
}

#[tokio::test]
async fn refused_live_adoption_preserves_the_active_chain_and_its_file() {
    let root = directory();
    let retired = Paths::at(root.path().join("former"));
    let active = Paths::at(root.path().join("trust"));
    let target = Paths::at(root.path().join("agent"));
    for paths in [&retired, &active, &target] {
        Keys::create(paths, None).unwrap();
    }
    let delegate = |issuer: &Paths| {
        let keys = Keys::public(&target).unwrap();
        airc_daemon::identity::delegate(
            issuer,
            None,
            &keys.identity,
            airc_daemon::identity::Terms {
                kind: airc_proto::ParticipantKind::Agent,
                may_delegate: false,
                channels: Vec::new(),
                not_after_ms: None,
            },
            1,
        )
        .unwrap()
    };
    let signed = |issuer: &Paths| Request::IdentityAdopt {
        delegation: text::delegation(&delegate(issuer)),
    };
    let (owner, records) = enroll(&retired);
    configure(&target, &owner, &records, &[], &[]);
    let daemon = Daemon::start(&target).await;
    client::call(&target, &signed(&active)).await.unwrap();
    let original = std::fs::read(target.delegation()).unwrap();
    let accepted = daemon.status().await;
    assert_eq!(
        accepted.owner,
        text::identity(&Keys::public(&active).unwrap().identity)
    );

    let error = client::call(&target, &signed(&retired)).await.unwrap_err();
    assert!(matches!(error, client::Error::Api(ref problem) if problem.code == "delegation"));
    assert_eq!(std::fs::read(target.delegation()).unwrap(), original);
    assert_eq!(daemon.status().await.contact, accepted.contact);
    daemon.stop().await;
    let restarted = Daemon::start(&target).await;
    assert_eq!(restarted.status().await.contact, accepted.contact);
    restarted.stop().await;
}

#[tokio::test]
async fn offline_adoption_checks_owner_evidence_in_the_tail_and_checkpoint() {
    let root = directory();
    let former = Paths::at(root.path().join("former"));
    let target = Paths::at(root.path().join("target"));
    Keys::create(&former, None).unwrap();
    Keys::create(&target, None).unwrap();
    let terms = airc_daemon::identity::Terms {
        kind: airc_proto::ParticipantKind::Agent,
        may_delegate: false,
        channels: Vec::new(),
        not_after_ms: None,
    };
    let chain = airc_daemon::identity::delegate(
        &former,
        None,
        &Keys::public(&target).unwrap().identity,
        terms.clone(),
        1,
    )
    .unwrap();
    let (owner, records) = enroll(&former);
    configure(&target, &owner, &records, &[], &[]);
    configure(&former, &owner, &records, &[], &[]);
    assert!(matches!(
        airc_daemon::identity::delegate(
            &former,
            None,
            &Keys::public(&target).unwrap().identity,
            terms,
            1,
        ),
        Err(airc_state::Error::Delegation(_))
    ));

    let refused = || {
        assert!(matches!(
            airc_daemon::identity::adopt(&target, &chain, 1),
            Err(airc_state::Error::Delegation(_))
        ));
        assert!(!target.delegation().exists());
    };
    refused();
    assert!(
        !target.journal().exists(),
        "preflight does not create a journal"
    );

    Daemon::start(&target).await.stop().await;
    std::fs::remove_file(target.dir.join("owner-contacts.yaml")).unwrap();
    let original = std::fs::read(target.journal()).unwrap();
    refused();
    assert_eq!(std::fs::read(target.journal()).unwrap(), original);

    let (mut journal, contents) = Journal::open(&target).unwrap();
    let mut node = airc_node::Node::new(
        Registry::default(),
        airc_net::PeerId(Vec::new()),
        airc_proto::TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"offline owner check")),
    );
    assert!(contents.checkpoint.is_none());
    for stored in contents.records {
        node.restore(stored).unwrap();
    }
    journal.checkpoint(&mut node).unwrap();
    drop(journal);
    assert!(history_records(&target, &owner).is_empty());
    let original = std::fs::read(target.journal()).unwrap();
    refused();
    assert_eq!(std::fs::read(target.journal()).unwrap(), original);
}

#[test]
fn migration_signing_honors_and_persists_configured_retirement() {
    use airc_proto::migration::{
        MigrationOwner, MigrationPolicy, MigrationProposal, MigrationVoter,
    };
    use airc_proto::{ChannelId, MsgId};

    let root = directory();
    let paths = Paths::at(root.path().join("voter"));
    Keys::create(&paths, None).unwrap();
    let registry = Registry::default();
    let keys = Keys::load(&paths, None).unwrap();
    let (owner, records) = enroll(&paths);
    let suite = registry.get(keys.identity.suite).unwrap();
    let source = ChannelId::Group(suite.hash(&[b"voter source"]));
    let policy = MigrationPolicy::new(
        source.clone(),
        1,
        0,
        vec![MigrationVoter {
            owner: MigrationOwner::Enrolled(owner.clone()),
            authority: suite.sig_public(&keys.identity).unwrap(),
        }],
        &registry,
    )
    .unwrap();
    let proposal = MigrationProposal {
        source,
        policy: policy.id(&registry).unwrap(),
        previous: None,
        acl: vec![MsgId(suite.hash(&[b"latest ACL"]))],
        history: suite.hash(&[b"history"]),
        successor: ChannelId::Group(suite.hash(&[b"successor"])),
        successor_version: airc_proto::PROTOCOL_VERSION,
        roster: suite.hash(&[b"roster"]),
    };

    configure(&paths, &owner, &records[..1], &[], &[]);
    let mut signer = MigrationAuthority::open(&paths, registry.clone()).unwrap();
    signer.pin_policy(&proposal.policy, &policy).unwrap();
    signer.endorse(&proposal, &keys.identity).unwrap();
    drop(signer);

    configure(&paths, &owner, &records, &[], &[]);
    let mut signer = MigrationAuthority::open(&paths, registry.clone()).unwrap();
    assert!(matches!(
        signer.endorse(&proposal, &keys.identity),
        Err(airc_daemon::Error::Node(
            airc_node::Error::UnavailableSigner
        ))
    ));
    drop(signer);

    std::fs::remove_file(paths.dir.join("owner-contacts.yaml")).unwrap();
    let mut signer = MigrationAuthority::open(&paths, registry).unwrap();
    assert!(matches!(
        signer.endorse(&proposal, &keys.identity),
        Err(airc_daemon::Error::Node(
            airc_node::Error::UnavailableSigner
        ))
    ));
}

//! Real independent state, keys and loopback DM daemons. The fixture
//! transports the signed introduction statements between the journals.
mod common;

use airc_api::{
    api::{Request, Written, op},
    text,
};
use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_daemon::{
    introduction::{
        PrivateParticipant, ProvisionError, install_private_handoff, provision_private_identity,
    },
    state::{Journal, Keys, Paths, Profile},
};
use airc_net::iroh::endpoint_of;
use airc_node::{
    Node,
    introduction::{
        Action, ContactChoice, Introduction, IntroductionRecord, Progress, RecipientRequest,
        Response, ResponseStatus as Status,
    },
};
use airc_proto::{
    Signed, TransportKind,
    introduction::{Contact, Decision, Relay},
};
use airc_runtime::{driver::now_ms, fixtures::retry_key};
use common::{Daemon, options};
use cucumber::{World, given, then, when};
use secrecy::SecretString;
use serde_json::json;
use std::{fmt, fs, path::PathBuf, time::Duration};
use tokio::time;

struct Party {
    node: Node,
    journal: Journal,
    key: PublicKey,
    paths: Paths,
}

impl Party {
    fn create(paths: Paths) -> Self {
        Keys::create(&paths, None).unwrap();
        Self::open(paths)
    }

    fn open(paths: Paths) -> Self {
        let keys = Keys::load(&paths, None).unwrap();
        let mut node = Node::new(
            Registry::default(),
            endpoint_of(&keys.endpoint),
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        let key = node
            .add_identity(keys.identity, keys.kem, &[], now_ms())
            .unwrap();
        let (journal, held) = Journal::open(&paths).unwrap();
        node.restore_journal(held.checkpoint.as_ref(), held.records)
            .unwrap();
        Self {
            node,
            journal,
            key,
            paths,
        }
    }

    fn respond(&mut self, handle: &RecipientRequest, action: Response<'_>) -> Status {
        self.journal
            .respond_to_introduction(&mut self.node, handle, action, now_ms())
            .unwrap()
            .unwrap()
    }

    fn coordinate(&mut self, handle: &Introduction, action: Action<'_>) -> Progress {
        self.journal
            .coordinate_introduction(&mut self.node, handle, action, now_ms())
            .unwrap()
            .unwrap()
    }

    fn approve(
        &mut self,
        request: &RecipientRequest,
        contact: ContactChoice<'_>,
    ) -> Signed<Decision> {
        let Status::Decision(decision) = self.respond(
            request,
            Response::Accept {
                trusted_introducer: &request.request().introducer,
                contact,
                permission: None,
                route_hints: &[],
            },
        ) else {
            panic!("no decision")
        };
        decision
    }

    fn release(
        &mut self,
        request: &RecipientRequest,
        alice: &mut Party,
        handle: &Introduction,
        opposite: &mut Party,
        other: &RecipientRequest,
    ) -> Relay {
        let Status::Accepted { decision, .. } = self.respond(request, Response::Receive) else {
            panic!("approval unavailable")
        };
        let challenge = self.node.introduction_challenge().unwrap();
        let mut check = |revalidation| {
            alice.coordinate(
                handle,
                Action::Confirm {
                    decision: &decision,
                    challenge: challenge.nonce(),
                    revalidation,
                },
            )
        };
        let Progress::Revalidate {
            binding,
            challenge: opaque,
        } = check(None)
        else {
            panic!("missing opposite binding")
        };
        let Status::Revalidated(reply) = opposite.respond(
            other,
            Response::Revalidate {
                binding: &binding,
                challenge: &opaque,
            },
        ) else {
            panic!("opposite consent unavailable")
        };
        let Progress::Confirmed { binding, proof } = check(Some(&reply)) else {
            panic!("no current binding")
        };
        let Status::Outbound(relay) = self.respond(
            request,
            Response::Release {
                challenge,
                binding: &binding,
                proof: &proof,
            },
        ) else {
            panic!("no relay")
        };
        Relay::from_bytes(&relay.to_bytes().unwrap()).unwrap()
    }
}

struct Trial {
    alice: Party,
    charlie: Party,
    bob: Party,
    first: RecipientRequest,
    handle: Introduction,
}

#[derive(World)]
#[world(init=Self::new)]
struct Scenario {
    trial: Option<Box<Trial>>,
    private: Option<Box<PrivateParticipant>>,
    to_cedar: Option<Contact>,
    handoff: Option<Paths>,
    channel: Option<String>,
    root: PathBuf,
    directory: tempfile::TempDir,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Introduction").finish_non_exhaustive()
    }
}

fn passphrase() -> SecretString {
    SecretString::from("synthetic private participant")
}

impl Scenario {
    fn new() -> Self {
        let directory = common::directory("intro-");
        let root = directory.path().join("local");
        airc_state::create_state_dir(&root).unwrap();
        Self {
            trial: None,
            private: None,
            to_cedar: None,
            handoff: None,
            channel: None,
            root,
            directory,
        }
    }

    fn provision(&mut self, password: &SecretString) -> Result<PrivateParticipant, ProvisionError> {
        let t = self.trial.as_mut().unwrap();
        provision_private_identity(
            &mut t.charlie.journal,
            &mut t.charlie.node,
            &t.first,
            &self.root,
            password,
            now_ms(),
        )
    }

    fn paths(&self, name: &str) -> Paths {
        Paths::at(self.directory.path().join(name))
    }
}

#[given("Alice has asked Charlie about an introduction to Bob")]
fn requested(s: &mut Scenario) {
    let mut alice = Party::create(s.paths("alice"));
    let mut charlie = Party::create(s.paths("charlie"));
    let mut profile = Profile::load(&charlie.paths).unwrap();
    profile.card = Some(serde_json::from_value(json!({"display_name":"Charlie only"})).unwrap());
    profile.card_revision = 1;
    profile.store(&charlie.paths).unwrap();
    let bob = Party::create(s.paths("bob"));
    let handle = Introduction {
        introducer: alice.key.clone(),
        exchange: retry_key(1),
    };
    let Progress::First(signed) = alice.coordinate(
        &handle,
        Action::Start {
            first: &charlie.key,
            second: &bob.key,
            expires_ms: now_ms() + 600_000,
            route_hints: false,
        },
    ) else {
        panic!("no first request")
    };
    let first = RecipientRequest::new(signed, &charlie.key, charlie.node.registry()).unwrap();
    assert!(matches!(
        charlie.respond(&first, Response::Receive),
        Status::Waiting
    ));
    s.trial = Some(Box::new(Trial {
        alice,
        charlie,
        bob,
        first,
        handle,
    }));
}

#[when("Charlie prepares the private identity Cedar")]
fn prepare(s: &mut Scenario) {
    assert!(matches!(
        s.provision(&SecretString::from("")),
        Err(ProvisionError::EmptyPassphrase)
    ));
    assert_eq!(fs::read_dir(&s.root).unwrap().count(), 0);
    s.private = Some(Box::new(s.provision(&passphrase()).unwrap()));
}

#[then("Cedar has independent protected keys and a blank profile")]
fn independent(s: &mut Scenario) {
    let t = s.trial.as_ref().unwrap();
    let cedar = s.private.as_ref().unwrap();
    let paths = cedar.paths();
    let keys = Keys::public(paths).unwrap();
    let primary = Keys::public(&t.charlie.paths).unwrap();
    assert!(keys.protected);
    assert_ne!(keys.identity, primary.identity);
    assert_ne!(keys.kem, primary.kem);
    assert_ne!(keys.peer_auth.unwrap(), primary.peer_auth.unwrap());
    assert!(!t.charlie.node.holds_identity(&keys.identity));
    assert!(matches!(
        Keys::load(paths, None),
        Err(airc_state::Error::Locked(_))
    ));
    let loaded = Keys::load(paths, Some(&passphrase())).unwrap();
    assert_ne!(&endpoint_of(&loaded.endpoint), t.charlie.node.peer_id());
    assert!(!paths.delegation().exists() && !paths.saved().exists() && !paths.subs().exists());
    let profile = Profile::load(paths).unwrap();
    assert_ne!(
        profile.nonce(),
        Profile::load(&t.charlie.paths).unwrap().nonce()
    );
    assert!(profile.card.is_none() && profile.status.is_none() && profile.published.is_empty());
    for path in [&paths.dir, &paths.keys(), &paths.profile()] {
        assert!(airc_state::files::owner_only(&path.metadata().unwrap()));
    }
}

#[then("the request still needs Charlie's explicit trust")]
fn pending(s: &mut Scenario) {
    let t = s.trial.as_mut().unwrap();
    assert!(matches!(
        t.charlie.respond(&t.first, Response::ResumeDecision),
        Status::Waiting
    ));
    assert!(matches!(
        t.alice.coordinate(&t.handle, Action::Resume),
        Progress::First(_)
    ));
    let untrusted = Response::Accept {
        trusted_introducer: &t.bob.key,
        contact: s.private.as_ref().unwrap().choice(),
        permission: None,
        route_hints: &[],
    };
    assert!(
        t.charlie
            .journal
            .respond_to_introduction(&mut t.charlie.node, &t.first, untrusted, now_ms())
            .unwrap()
            .is_err()
    );
    assert!(matches!(
        t.charlie.respond(&t.first, Response::Receive),
        Status::Waiting
    ));
}

#[then("reopening after restart selects only Cedar")]
fn reopen(s: &mut Scenario) {
    let before = s.private.take().unwrap();
    let expected = (before.identity().clone(), before.paths().dir.clone());
    drop(before);
    let Trial {
        alice,
        charlie,
        bob,
        handle,
        first,
    } = *s.trial.take().unwrap();
    let selector = first.journal_key();
    drop((charlie, first));
    let charlie = Party::open(s.paths("charlie"));
    let row = charlie.journal.private(&selector).unwrap().unwrap();
    let first = charlie
        .node
        .recover_introduction_request(&charlie.key, &selector, &row)
        .unwrap();
    s.trial = Some(Box::new(Trial {
        alice,
        charlie,
        bob,
        handle,
        first,
    }));
    assert!(matches!(
        s.provision(&SecretString::from("wrong")),
        Err(ProvisionError::State(airc_state::Error::Passphrase))
    ));
    let after = s.provision(&passphrase()).unwrap();
    assert_eq!(after.identity(), &expected.0);
    assert_eq!(after.paths().dir, expected.1);
    assert_eq!(fs::read_dir(&s.root).unwrap().count(), 1);
}

#[then("Cedar's daemon lock is held until the private choice is dropped")]
fn locked(s: &mut Scenario) {
    let private = s.private.take().unwrap();
    let paths = private.paths().clone();
    assert_eq!(
        airc_api::local::claim_daemon(&paths).unwrap_err().kind(),
        std::io::ErrorKind::AddrInUse
    );
    drop(private);
    drop(airc_api::local::claim_daemon(&paths).unwrap());
}

#[when(
    regex = r"^Cedar's pending directory acquires (a held journal|the primary profile|a copied delegation|an existing contact list)$"
)]
fn changed(s: &mut Scenario, kind: String) {
    let paths = s.private.take().unwrap().paths().clone();
    match kind.as_str() {
        "a held journal" => {
            let keys = Keys::load(&paths, Some(&passphrase())).unwrap();
            let mut node = Node::new(
                Registry::default(),
                endpoint_of(&keys.endpoint),
                TransportKind::Iroh,
                Box::new(OsEntropy),
            );
            node.add_identity(keys.identity, keys.kem, &[], now_ms())
                .unwrap();
            node.hold_signing(airc_node::HoldReason::Moved, [], now_ms());
            let (mut journal, _) = Journal::open(&paths).unwrap();
            journal.checkpoint(&mut node).unwrap();
        }
        "the primary profile" => Profile::load(&s.paths("charlie"))
            .unwrap()
            .store(&paths)
            .unwrap(),
        "a copied delegation" => {
            airc_state::replace(&paths.delegation(), b"unexpected issuer").unwrap()
        }
        "an existing contact list" => {
            airc_state::replace(&paths.dir.join("owner-contacts.yaml"), b"version: 1").unwrap()
        }
        _ => unreachable!(),
    }
}

#[then("Charlie cannot reopen Cedar for approval")]
fn refused(s: &mut Scenario) {
    assert!(matches!(
        s.provision(&passphrase()),
        Err(ProvisionError::Identity)
    ));
    let t = s.trial.as_mut().unwrap();
    assert!(matches!(
        t.charlie.respond(&t.first, Response::ResumeDecision),
        Status::Waiting
    ));
}

#[when("Cedar's directory becomes unavailable")]
fn missing(s: &mut Scenario) {
    let paths = s.private.take().unwrap().paths().clone();
    fs::rename(&paths.dir, s.directory.path().join("moved")).unwrap();
}

#[then("reloading the request creates no replacement identity")]
fn no_replacement(s: &mut Scenario) {
    assert!(s.provision(&passphrase()).is_err());
    assert_eq!(fs::read_dir(&s.root).unwrap().count(), 0);
    let t = s.trial.as_mut().unwrap();
    let fallback = Response::Accept {
        trusted_introducer: &t.alice.key,
        contact: ContactChoice::Primary,
        permission: None,
        route_hints: &[],
    };
    assert!(
        t.charlie
            .journal
            .respond_to_introduction(&mut t.charlie.node, &t.first, fallback, now_ms())
            .unwrap()
            .is_err()
    );
}

#[when("Charlie tries to prepare Cedar under a root too long for a Unix socket")]
fn long_root(s: &mut Scenario) {
    s.root.push("x".repeat(110));
    airc_state::create_state_dir(&s.root).unwrap();
    assert!(
        s.provision(&passphrase()).is_err(),
        "accepted a directory without a usable socket path"
    );
    let t = s.trial.as_mut().unwrap();
    assert!(matches!(
        t.charlie.respond(&t.first, Response::PrivateIdentity),
        Status::Waiting
    ));
}

#[when("Charlie blocks the introducer before preparing a private identity")]
fn block(s: &mut Scenario) {
    let t = s.trial.as_mut().unwrap();
    t.charlie
        .journal
        .block_introducer(&t.charlie.node, &t.first)
        .unwrap()
        .unwrap();
    assert!(matches!(
        s.provision(&passphrase()),
        Err(ProvisionError::Unavailable)
    ));
}

#[then("the private identity root stays empty")]
fn empty(s: &mut Scenario) {
    assert_eq!(fs::read_dir(&s.root).unwrap().count(), 0);
}
#[when("both participants trust Alice for this request and exchange their chosen contacts")]
fn exchange(s: &mut Scenario) {
    let t = s.trial.as_mut().unwrap();
    let cedar = s.private.as_ref().unwrap();
    let yes = t.charlie.approve(&t.first, cedar.choice());
    let Progress::Second(signed) = t.alice.coordinate(&t.handle, Action::Answer(&yes)) else {
        panic!("missing second request")
    };
    let second = RecipientRequest::new(signed, &t.bob.key, t.bob.node.registry()).unwrap();
    assert!(matches!(
        t.bob.respond(&second, Response::Receive),
        Status::Waiting
    ));
    let yes = t.bob.approve(&second, ContactChoice::Primary);
    assert!(matches!(
        t.alice.coordinate(&t.handle, Action::Answer(&yes)),
        Progress::Committed(_)
    ));
    let left = t
        .charlie
        .release(&t.first, &mut t.alice, &t.handle, &mut t.bob, &second);
    let right = t
        .bob
        .release(&second, &mut t.alice, &t.handle, &mut t.charlie, &t.first);
    let Status::Received {
        identity,
        peer: to_cedar,
        ..
    } = t.bob.respond(&second, Response::Deliver(&left))
    else {
        panic!("missing private contact")
    };
    assert_eq!(identity, t.bob.key);
    let Status::Received {
        identity,
        peer: to_bob,
        ..
    } = t.charlie.respond(&t.first, Response::Deliver(&right))
    else {
        panic!("missing primary contact")
    };
    assert_eq!(identity, *cedar.identity());
    assert_eq!(to_cedar.route.identity, *cedar.identity());
    assert_eq!(to_bob.route.identity, t.bob.key);
    s.to_cedar = Some(*to_cedar);
}

#[when("Charlie restarts without the request selector and recovers the private handoff")]
fn handoff(s: &mut Scenario) {
    drop(s.private.take());
    drop(s.trial.take());
    let mut primary = Party::open(s.paths("charlie"));
    let reader = primary.node.introduction_reader(&primary.key).unwrap();
    let page = primary
        .journal
        .introduction_page(&reader, None)
        .unwrap()
        .unwrap();
    let [IntroductionRecord::Recipient(request)] = page.records.as_slice() else {
        panic!("expected one discovered request");
    };
    let selector = request.journal_key();
    let deadline = request.request().expires_ms;
    let install = |primary: &mut Party, at| {
        install_private_handoff(
            &mut primary.journal,
            &mut primary.node,
            &primary.key,
            &selector,
            &s.root,
            &passphrase(),
            at,
        )
    };
    let cedar = install(&mut primary, deadline - 1).unwrap();
    assert_eq!(
        Keys::public(&cedar).unwrap().identity,
        s.to_cedar.as_ref().unwrap().route.identity
    );
    assert!(
        cedar.journal().exists(),
        "the peer contact must survive first launch"
    );
    let image = fs::read(cedar.journal()).unwrap();
    for name in ["alice", "bob", "charlie"] {
        let key = Keys::public(&s.paths(name)).unwrap().identity;
        assert!(
            !image
                .windows(key.bytes.len())
                .any(|bytes| bytes == &key.bytes[..])
        );
    }
    // Simulate a lost acknowledgement. Read back the existing journal,
    // never issuing another provisional signer or replacing the bytes.
    assert_eq!(install(&mut primary, deadline - 1).unwrap().dir, cedar.dir);
    assert_eq!(fs::read(cedar.journal()).unwrap(), image);
    let row = primary.journal.private(&selector).unwrap().unwrap();
    let request = primary
        .node
        .recover_introduction_request(&primary.key, &selector, &row)
        .unwrap();
    assert!(matches!(
        provision_private_identity(
            &mut primary.journal,
            &mut primary.node,
            &request,
            &s.root,
            &passphrase(),
            now_ms()
        ),
        Err(ProvisionError::Identity)
    ));
    drop(primary);
    let mut primary = Party::open(s.paths("charlie"));
    assert_eq!(install(&mut primary, deadline).unwrap().dir, cedar.dir);
    assert_eq!(fs::read(cedar.journal()).unwrap(), image);
    assert!(matches!(
        primary.respond(&request, Response::RecoverContact),
        Status::Expired
    ));
    assert_eq!(install(&mut primary, deadline - 1).unwrap().dir, cedar.dir);
    assert_eq!(fs::read(cedar.journal()).unwrap(), image);
    s.handoff = Some(cedar);
}

#[then("expiry prevents the first installation even after clock reversal")]
fn expired_install(s: &mut Scenario) {
    let t = s.trial.as_mut().unwrap();
    let paths = s.private.take().unwrap().paths().clone();
    let deadline = t.first.request().expires_ms;
    for at in [deadline, deadline - 1] {
        assert!(matches!(
            install_private_handoff(
                &mut t.charlie.journal,
                &mut t.charlie.node,
                &t.charlie.key,
                &t.first.journal_key(),
                &s.root,
                &passphrase(),
                at
            ),
            Err(ProvisionError::Unavailable)
        ));
        assert!(!paths.journal().exists());
    }
}

#[then("installing the contact leaves the unrelated journal untouched")]
fn refused_install(s: &mut Scenario) {
    let t = s.trial.as_mut().unwrap();
    let paths = s.private.take().unwrap().paths().clone();
    drop(Journal::open(&paths).unwrap());
    let image = fs::read(paths.journal()).unwrap();
    for at in [now_ms(), t.first.request().expires_ms] {
        assert!(matches!(
            install_private_handoff(
                &mut t.charlie.journal,
                &mut t.charlie.node,
                &t.charlie.key,
                &t.first.journal_key(),
                &s.root,
                &passphrase(),
                at
            ),
            Err(ProvisionError::Identity)
        ));
        assert_eq!(fs::read(paths.journal()).unwrap(), image);
    }
}

#[when("Cedar starts and stops before anyone retrieves the peer contact")]
async fn interrupt(s: &mut Scenario) {
    let cedar = s.handoff.as_ref().unwrap();
    let c = Daemon::start_with(airc_daemon::Options {
        passphrase: Some(passphrase()),
        ..options(cedar)
    })
    .await;
    c.stop().await;
    let backup = s.paths("recovered");
    airc_daemon::backup(cedar, &backup.dir).unwrap();
    let restored = Daemon::start_with(airc_daemon::Options {
        passphrase: Some(passphrase()),
        ..options(&backup)
    })
    .await;
    let result = restored.call(json!({"op":"contact_introduced"})).await;
    let bob = Keys::public(&s.paths("bob")).unwrap();
    assert_eq!(
        result,
        json!({"identity":text::identity(&bob.identity),
        "contact":text::contact(&bob.identity,&bob.kem,&[])})
    );
    restored.stop().await;
}

async fn connect(from: &Daemon, to: &Daemon, contact: &Contact) -> String {
    let status = to.status().await;
    assert_eq!(status.endpoint, text::hex(&contact.route.node_id));
    assert_eq!(status.identity, text::identity(&contact.route.identity));
    assert_eq!(status.identity, status.owner);
    assert!(status.name.is_none());
    let addr = text::parse_peer_addr(&status.addr).unwrap();
    assert_eq!(addr.peer.0, contact.route.node_id);
    from.call(json!({"op":"peer_add","addr":status.addr})).await;
    let token = text::contact(&contact.route.identity, &contact.kem_key, &[]);
    assert_eq!(token, status.contact);
    token
}

async fn send(from: &Daemon, to: &Daemon, contact: String, message: &str) -> String {
    let written: Written = from
        .request(Request::MessageDm(op::MessageDm {
            contact,
            text: message.to_owned(),
            idem: None,
        }))
        .await;
    time::timeout(Duration::from_secs(25), async {
        loop {
            if let Ok(page) = to
                .try_call(json!({"op":"message_read","channel":written.channel,"wait_ms":200}))
                .await
                && page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["text"] == message && item["id"] == written.id)
            {
                break;
            }
            time::sleep(Duration::from_millis(75)).await;
        }
    })
    .await
    .expect("direct message did not arrive");
    written.channel
}

#[then("Bob and Cedar exchange direct messages over loopback and recover them after restart")]
async fn loopback(s: &mut Scenario) {
    let cedar = s.handoff.take().unwrap();
    let bob = s.paths("bob");
    let to_cedar = s.to_cedar.take().unwrap();
    let private_options = || airc_daemon::Options {
        passphrase: Some(passphrase()),
        ..options(&cedar)
    };
    let b = Daemon::start(&bob).await;
    let c = Daemon::start_with(private_options()).await;
    let first = connect(&b, &c, &to_cedar).await;
    let introduced = c.call(json!({"op":"contact_introduced"})).await;
    let status = b.status().await;
    assert_eq!(
        introduced,
        json!({"contact":status.contact, "identity":status.identity})
    );
    let second = introduced["contact"].as_str().unwrap().to_owned();
    c.call(json!({"op":"peer_add","addr":status.addr})).await;
    let channel = send(&b, &c, first, "hello Cedar").await;
    assert_eq!(channel, send(&c, &b, second, "hello Bob").await);
    c.stop().await;
    b.stop().await;
    for start in [options(&bob), private_options()] {
        let daemon = Daemon::start_with(start).await;
        let page = daemon
            .call(json!({"op":"message_read","channel":channel}))
            .await;
        let messages: Vec<_> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item.get("kind").is_none_or(|kind| kind == "chat"))
            .filter_map(|item| item["text"].as_str())
            .collect();
        assert_eq!(messages, ["hello Cedar", "hello Bob"]);
        daemon.stop().await;
    }
    s.channel = Some(channel);
}

#[then("neither Alice nor Charlie has the new direct channel")]
async fn no_access(s: &mut Scenario) {
    for name in ["alice", "charlie"] {
        let daemon = Daemon::start(&s.paths(name)).await;
        let missing = daemon
            .try_call(json!({"op":"contact_introduced"}))
            .await
            .unwrap_err();
        assert!(matches!(missing,airc_api::client::Error::Api(e) if e.code=="not_found"));
        let error = daemon
            .try_call(json!({"op":"message_read","channel":s.channel.as_ref().unwrap()}))
            .await
            .unwrap_err();
        assert!(matches!(error,airc_api::client::Error::Api(e) if e.code=="unknown_channel"));
        daemon.stop().await;
    }
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES)
        .run()
        .await;
}

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/features/introduction.feature"
);
cucumber::step_usage_test!(Scenario, FEATURES);

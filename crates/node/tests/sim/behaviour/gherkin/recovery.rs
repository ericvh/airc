use super::*;
use common::served_source::{ServedSource, new_key_device, served_source};

pub(super) struct HistoryExample {
    source: ServedSource,
    device: Node,
    key: PublicKey,
    archive: Option<Vec<u8>>,
    time: u64,
}

#[given(
    regex = r"^a device has the recovered key for a channel with a certified cutover( and pinned owner history)?$"
)]
fn recovered_device(s: &mut Scenario, pinned: String) {
    let source = served_source();
    let (device, key) = if pinned.is_empty() {
        common::device_with(
            b"new key device",
            Identity {
                secret: source.next.secret.clone(),
                kem: source.next.kem.clone(),
                keys: source.next.keys.clone(),
            },
        )
    } else {
        new_key_device(&source)
    };
    assert!(
        s.recovery
            .replace(Box::new(HistoryExample {
                source,
                device,
                key,
                archive: None,
                time: 4,
            }))
            .is_none()
    );
}

#[when("the recovered device follows the source channel")]
fn follow_source(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    h.device.join(&h.source.source);
}

#[when("the recovery replicas synchronize")]
fn sync_recovery(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    h.time += 1;
    common::settle(&mut [&mut h.source.holder, &mut h.device], h.time);
}

#[then(
    regex = r#"^the recovered device holds the encrypted body of "([^"]+)" and reads no source messages$"#
)]
fn held_without_key(s: &mut Scenario, message: String) {
    let h = s.recovery.as_mut().unwrap();
    let source = &h.source.source;
    let entries = h
        .source
        .holder
        .read(&h.source.observer_key, source, 0, usize::MAX)
        .unwrap();
    let entry = entries
        .iter()
        .find(|entry| matches!(&entry.body, Body::Chat { content, .. } if content.text == message))
        .unwrap();
    let held = h
        .device
        .export(source, &entry.id)
        .unwrap_or_else(|| panic!("device does not hold {message:?}"));
    let envelope = Envelope::open(&held, &h.source.f.registry)
        .unwrap()
        .envelope;
    assert!(
        envelope
            .body
            .sealed()
            .is_some_and(|sealed| !sealed.ciphertext.is_empty()),
        "device does not hold the encrypted body of {message:?}"
    );
    let items = h.device.read(&h.key, source, 0, usize::MAX).unwrap();
    assert_eq!(
        chat_texts(items),
        Vec::<String>::new(),
        "readable source history"
    );
}

#[when("the recovered device starts the successor channel")]
fn activate_successor(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let successor = h
        .device
        .activate_successor(&h.key, &h.source.source, h.time)
        .unwrap()
        .expect("device needs the certified cutover");
    h.source.holder.join(&successor);
}

#[when("the observer delivers the source history keys")]
fn deliver_history(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let missing = h.device.missing_history(&h.key, &h.source.source).unwrap();
    assert!(!missing.is_empty(), "the device already has all the keys");
    let delivered = h
        .source
        .holder
        .deliver_history(&h.source.observer_key, &h.source.source, &h.key, h.time)
        .unwrap();
    assert!(!delivered.is_empty(), "the observer delivered no keys");
}

#[when("the observer creates a history archive for the recovered key")]
fn export_history(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let result = h
        .source
        .holder
        .history_export(
            &h.source.observer_key,
            &h.source.source,
            &h.source.next.keys.encapsulation,
        )
        .unwrap();
    h.archive = Some(result.archive);
}

#[when("the recovered device imports the history archive")]
fn import_history(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let imported = h
        .device
        .history_import(h.archive.as_deref().expect("export the archive first"))
        .unwrap();
    assert_eq!(imported.source, h.source.source);
    assert_eq!(imported.identity, h.key);
}

#[then(regex = r#"^the recovered device reads "([^"]+)" in the source history$"#)]
fn read_source(s: &mut Scenario, message: String) {
    let h = s.recovery.as_mut().unwrap();
    assert_eq!(
        common::readable(&mut h.device, &h.key, &h.source.source),
        [message]
    );
}

pub(super) struct DelegationExample {
    fixture: common::Enrollment,
    node: Node,
    channel: ChannelId,
    admin: Identity,
    delegate: Identity,
    replacement: Identity,
}

#[given("a delegate belongs to a channel under the original owner key")]
fn delegation(s: &mut Scenario) {
    let fixture = common::Enrollment::new();
    let admin = fixture.classic(70);
    let delegate = fixture.classic(71);
    let replacement = fixture.classic(73);
    let chain = [fixture.delegated(&fixture.owner, &delegate)];
    let mut node = common::contact_replica();
    let who = node
        .add_identity(admin.secret.clone(), admin.kem.clone(), &[], 1)
        .unwrap();
    node.add_identity(delegate.secret.clone(), delegate.kem.clone(), &chain, 1)
        .unwrap();
    let channel = node
        .create_channel(&who, "Delegation authority", &[], IdemKey([80; 16]), 1)
        .unwrap();
    node.grant(
        &who,
        &channel,
        MemberAdmission {
            subject: &delegate.keys.signing,
            kem_key: &delegate.keys.encapsulation,
            chain: &chain,
            role: Role::Writer,
            history: HistoryAccess::Full,
        },
        IdemKey([81; 16]),
        2,
    )
    .unwrap();
    s.delegation = Some(Box::new(DelegationExample {
        fixture,
        node,
        channel,
        admin,
        delegate,
        replacement,
    }));
}

#[given(regex = r#"^the delegate sends "([^"]+)" before recovery$"#)]
fn send_before_recovery(s: &mut Scenario, message: String) {
    let d = s.delegation.as_mut().unwrap();
    d.node
        .send(
            &d.delegate.keys.signing,
            &d.channel,
            Content::text(message),
            None,
            IdemKey([82; 16]),
            3,
        )
        .unwrap();
}

#[when("the owner recovers to a new key")]
fn recover_owner(s: &mut Scenario) {
    let d = s.delegation.as_mut().unwrap();
    d.node
        .pin_owner(d.fixture.pin.clone(), &d.fixture.recovered(&d.replacement))
        .unwrap();
}

#[when("the admin tries to admit another delegate of the retired key")]
fn retired_grant(s: &mut Scenario) {
    let d = s.delegation.as_mut().unwrap();
    let candidate = d.fixture.classic(72);
    let chain = [d.fixture.delegated(&d.fixture.owner, &candidate)];
    let result = d.node.grant(
        &d.admin.keys.signing,
        &d.channel,
        MemberAdmission {
            subject: &candidate.keys.signing,
            kem_key: &candidate.keys.encapsulation,
            chain: &chain,
            role: Role::Writer,
            history: HistoryAccess::Full,
        },
        IdemKey([83; 16]),
        4,
    );
    s.role_request = Some(("retired delegation", result));
}

#[then("the node rejects the grant because the signing key is retired")]
fn refused_retired_grant(s: &mut Scenario) {
    assert_eq!(
        s.role_request.take(),
        Some(("retired delegation", Err(Error::UnavailableSigner)))
    );
}

#[then(regex = r#"^the admin still reads "([^"]+)"$"#)]
fn read_prior_grant(s: &mut Scenario, message: String) {
    let d = s.delegation.as_mut().unwrap();
    assert_eq!(
        common::readable(&mut d.node, &d.admin.keys.signing, &d.channel),
        [message]
    );
}

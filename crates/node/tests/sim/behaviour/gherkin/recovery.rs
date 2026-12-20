use super::*;
use airc_node::{HistoryExport, HistoryImport};
use airc_proto::migration::HistoryArchivePart;
use common::served_source::{ServedSource, new_key_device, served_source};

/// Returns all chat entries in read order with their exact IDs and text.
pub(super) fn chat_entries(
    node: &mut Node,
    key: &PublicKey,
    channel: &ChannelId,
) -> Vec<(MsgId, String)> {
    node.read(key, channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .filter_map(|item| match item.body {
            Body::Chat { content, .. } => Some((item.id, content.text)),
            _ => None,
        })
        .collect()
}

pub(super) struct HistoryExample {
    source: ServedSource,
    device: Node,
    key: PublicKey,
    deliveries: Vec<MsgId>,
    journal: Vec<Stored>,
    saved: crate::checkpoints::Saved,
    successor_ids: BTreeSet<MsgId>,
    archive: Option<HistoryExport>,
    imported: Option<HistoryImport>,
    time: u64,
}

impl HistoryExample {
    fn record_import(&mut self, imported: HistoryImport) {
        assert_eq!(imported.source, self.source.source);
        assert_eq!(imported.identity, self.key);
        self.imported = Some(imported);
    }

    fn source_message_id(&mut self, message: &str) -> MsgId {
        let ids: Vec<_> = chat_entries(
            &mut self.source.holder,
            &self.source.observer_key,
            &self.source.source,
        )
        .into_iter()
        .filter_map(|(id, text)| (text == message).then_some(id))
        .collect();
        let [id] = ids.try_into().unwrap_or_else(|ids: Vec<_>| {
            panic!("expected exactly one source message for {message:?}, found {ids:?}")
        });
        id
    }
}

fn recovered_key_device(source: &ServedSource) -> (Node, PublicKey) {
    common::device_with(
        b"new key device",
        Identity {
            secret: source.next.secret.clone(),
            kem: source.next.kem.clone(),
            keys: source.next.keys.clone(),
        },
    )
}

#[given(
    regex = r"^a device holds the recovered key for a certified cutover (with|without) pinned owner history$"
)]
fn recovered_device(s: &mut Scenario, pinned: String) {
    let source = served_source();
    let (device, key) = if pinned == "with" {
        new_key_device(&source)
    } else {
        recovered_key_device(&source)
    };
    assert!(
        s.recovery
            .replace(Box::new(HistoryExample {
                source,
                device,
                key,
                deliveries: Vec::new(),
                journal: Vec::new(),
                saved: Default::default(),
                successor_ids: BTreeSet::new(),
                archive: None,
                imported: None,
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

#[then(regex = r#"^the recovered device holds the encrypted body of "([^"]+)"$"#)]
fn encrypted_body(s: &mut Scenario, message: String) {
    let h = s.recovery.as_mut().unwrap();
    let id = h.source_message_id(&message);
    let source = &h.source.source;
    let held = h
        .device
        .export(source, &id)
        .unwrap_or_else(|| panic!("device does not hold {message:?}"));
    let opened = Envelope::open(&held, &h.source.f.registry).unwrap();
    assert_eq!(opened.id, id, "source message {message:?}");
    assert!(
        opened
            .envelope
            .body
            .sealed()
            .is_some_and(|sealed| !sealed.ciphertext.is_empty()),
        "device does not hold the encrypted body of {message:?}"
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
    h.deliveries = delivered;
}

#[when(
    regex = r"^the recovered device records the source deletion (before|after) the delivery arrives$"
)]
fn delete_source(s: &mut Scenario, order: String) {
    let h = s.recovery.as_mut().unwrap();
    assert!(!h.deliveries.is_empty());
    for id in &h.deliveries {
        assert_eq!(h.device.channel_holding(id).is_some(), order == "after");
    }
    record_source_deletion(s);
}

#[when("the recovered device records the source deletion")]
fn record_source_deletion(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let source = &h.source.source;
    let proof = h.source.deletion_proof();
    let receipt = h.device.prepare_lifecycle_receipt(source, &proof).unwrap();
    receipt.authority.unwrap();
    let record = receipt.record.unwrap();
    h.journal.extend(h.device.take_stored());
    h.journal.push(record.clone());
    h.device.restore(record).unwrap();
    assert_eq!(h.device.lifecycle_proof(source), Some(proof.as_slice()));
}

#[then(
    regex = r#"^the recovered device refuses history requests for "([^"]+)" in the deleted source$"#
)]
fn deleted_source_history(s: &mut Scenario, message: String) {
    let h = s.recovery.as_mut().unwrap();
    let id = h.source_message_id(&message);
    let source = &h.source.source;
    assert_eq!(
        h.device.missing_history(&h.key, source),
        Err(Error::DeletedChannel)
    );
    lifecycle::assert_deleted_history(
        &mut h.device,
        &h.key,
        source,
        &id,
        h.source.holder.peer_id(),
        h.time,
    );
    assert_eq!(
        h.device.deliver_history(&h.key, source, &h.key, h.time),
        Err(Error::DeletedChannel)
    );
}

#[then("the recovered device holds the signed delivery in the successor")]
fn retained_delivery(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let succession = h.device.succession(&h.source.source).unwrap();
    let successor = &succession.successor;
    assert!(!h.deliveries.is_empty());
    for id in &h.deliveries {
        let sent = h.source.holder.export(successor, id).unwrap();
        assert_eq!(h.device.export(successor, id), Some(sent));
        let item = h
            .device
            .history_entry(&h.key, successor, id, h.time)
            .unwrap()
            .expect("the successor seat can read the delivery");
        let Body::HistoryKeys {
            source,
            cutover,
            wrap,
        } = item.body
        else {
            panic!("expected a history key delivery");
        };
        assert_eq!(source, h.source.source);
        assert_eq!(cutover, succession.migration);
        assert!(wrap.recipient.is(&h.key));
    }
}

#[when("the recovered device purges the source")]
fn purge_source(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let source = &h.source.source;
    let proof = h.device.lifecycle_proof(source).unwrap().to_vec();
    assert!(h.device.has_retired_history());
    let successor = h.device.succession(source).unwrap().successor;
    h.successor_ids = h.device.valid_ids(&successor).unwrap();
    assert_eq!(h.successor_ids.len(), h.device.held(&successor));
    let rows = h.saved.write(&mut h.device);
    assert!(rows > h.successor_ids.len(), "expected retired source rows");
    assert!(h.saved.checkpoint() == h.device.checkpoint().unwrap());
    h.device.purge_retired_history();
    h.saved.write(&mut h.device);
    assert_eq!(h.device.lifecycle_proof(source), Some(proof.as_slice()));
}

#[then("the incremental checkpoint keeps only successor entries")]
fn successor_checkpoint(s: &mut Scenario) {
    let h = s.recovery.as_ref().unwrap();
    let checkpoint = h.saved.checkpoint();
    assert_eq!(
        checkpoint
            .rows
            .keys()
            .filter(|key| airc_node::Checkpoint::is_entry_row(key))
            .count(),
        h.successor_ids.len()
    );
    assert!(
        checkpoint == h.device.checkpoint().unwrap(),
        "incremental purge differs from a full checkpoint"
    );
}

#[when("the recovered device restarts from the incremental checkpoint")]
fn restart_after_purge(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let source = &h.source.source;
    let proof = h.device.lifecycle_proof(source).unwrap();
    let checkpoint = h.saved.checkpoint();
    let (mut restarted, key) = recovered_key_device(&h.source);
    assert_eq!(key, h.key);
    restarted.restore_checkpoint(&checkpoint).unwrap();
    restarted.restored();
    assert!(!restarted.has_retired_history());
    assert_eq!(restarted.lifecycle_proof(source), Some(proof));
    let successor = restarted.succession(source).unwrap().successor;
    assert_eq!(restarted.valid_ids(&successor).unwrap(), h.successor_ids);
    h.device = restarted;
}

#[when(regex = r"^the observer creates a (multipart )?history archive for the recovered key$")]
fn export_history(s: &mut Scenario, multipart: String) {
    let h = s.recovery.as_mut().unwrap();
    let part_bytes =
        (!multipart.is_empty()).then_some(airc_proto::limits::MIN_HISTORY_ARCHIVE_PART_BYTES);
    let result = h
        .source
        .holder
        .history_export_in(
            &h.source.observer_key,
            &h.source.source,
            &h.source.next.keys.encapsulation,
            part_bytes,
        )
        .unwrap();
    h.archive = Some(result);
}

#[when(regex = r"^the recovered device imports the (history archive|archive manifest)$")]
fn import_history(s: &mut Scenario, kind: String) {
    let h = s.recovery.as_mut().unwrap();
    let archive = h.archive.as_ref().expect("export the archive first");
    let imported = h.device.history_import(&archive.archive).unwrap();
    assert_eq!(imported.manifest.is_some(), kind == "archive manifest");
    h.record_import(imported);
}

#[when(regex = r"^the recovered device imports the (first archive part|remaining archive parts)$")]
fn import_parts(s: &mut Scenario, selection: String) {
    let h = s.recovery.as_mut().unwrap();
    let archive = h.archive.as_ref().expect("export the archive first");
    let parts = &archive.parts;
    assert!(parts.len() > 1, "the archive must have multiple parts");
    let requested = if selection == "first archive part" {
        &parts[..1]
    } else {
        &parts[1..]
    };
    let imported = requested
        .iter()
        .map(|part| h.device.history_import_part(part).unwrap())
        .last()
        .unwrap();
    h.record_import(imported);
}

#[then(
    regex = r"^the archive import (is incomplete and adds entries|is incomplete and adds no entries|is complete)$"
)]
fn archive_import_result(s: &mut Scenario, expected: String) {
    let h = s.recovery.as_mut().unwrap();
    let imported = h
        .imported
        .as_ref()
        .expect("import the archive or its parts first");
    let complete = expected == "is complete";
    assert_eq!(imported.missing_parts.is_empty(), complete, "{imported:?}");
    if !complete {
        let first = HistoryArchivePart::from_bytes(
            &h.archive.as_ref().unwrap().parts[0],
            &h.source.f.registry,
        )
        .unwrap();
        let records = h.device.take_stored();
        let added = expected == "is incomplete and adds entries";
        assert!(!first.envelopes().is_empty());
        assert_eq!(
            imported.stored,
            if added { first.envelopes().len() } else { 0 }
        );
        for envelope in first.envelopes() {
            assert_eq!(
                records.iter().any(|r| r.envelope() == Some(envelope)),
                added,
                "first part in new journal records"
            );
        }
        h.journal.extend(records);
    }
}

#[then("the recovered device refuses the manifest and all archive parts for the deleted source")]
fn refused_archive(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let archive = h.archive.as_ref().unwrap();
    assert_eq!(
        h.device.history_import(&archive.archive),
        Err(Error::DeletedChannel)
    );
    for (index, part) in archive.parts.iter().enumerate() {
        assert_eq!(
            h.device.history_import_part(part),
            Err(Error::DeletedChannel),
            "archive part {index}"
        );
    }
}

#[when("the recovered device restarts from its journal")]
fn restart_recovered_device(s: &mut Scenario) {
    let h = s.recovery.as_mut().unwrap();
    let (mut restarted, key) = recovered_key_device(&h.source);
    assert_eq!(key, h.key);
    h.journal.extend(h.device.take_stored());
    restarted.restore_journal(None, h.journal.clone()).unwrap();
    restarted.restored();
    let source = &h.source.source;
    assert_eq!(
        restarted.lifecycle_proof(source),
        h.device.lifecycle_proof(source)
    );
    h.device = restarted;
    h.imported = None;
}

#[then(regex = r#"^the recovered device reads (?:no messages|"([^"]+)") in the source history$"#)]
fn read_source(s: &mut Scenario, message: String) {
    let h = s.recovery.as_mut().unwrap();
    let expected = if message.is_empty() {
        Vec::new()
    } else {
        vec![(h.source_message_id(&message), message)]
    };
    assert_eq!(
        chat_entries(&mut h.device, &h.key, &h.source.source),
        expected,
        "source history for the recovered key"
    );
}

pub(super) struct DelegationExample {
    fixture: common::Enrollment,
    node: Node,
    channel: ChannelId,
    admin: Identity,
    delegate: Identity,
    replacement: Identity,
    prior_message: Option<MsgId>,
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
        prior_message: None,
    }));
}

#[given(regex = r#"^the delegate sends "([^"]+)" before recovery$"#)]
fn send_before_recovery(s: &mut Scenario, message: String) {
    let d = s.delegation.as_mut().unwrap();
    let id = d
        .node
        .send(
            &d.delegate.keys.signing,
            &d.channel,
            Content::text(message),
            None,
            IdemKey([82; 16]),
            3,
        )
        .unwrap();
    assert!(d.prior_message.replace(id).is_none());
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
    s.last_request = Some((Request::RetiredDelegation, result));
}

#[then("the node rejects the grant because the signing key is retired")]
fn refused_retired_grant(s: &mut Scenario) {
    assert_eq!(
        s.last_request.take(),
        Some((Request::RetiredDelegation, Err(Error::UnavailableSigner)))
    );
}

#[then(regex = r#"^the admin still reads "([^"]+)"$"#)]
fn read_prior_grant(s: &mut Scenario, message: String) {
    let d = s.delegation.as_mut().unwrap();
    assert_eq!(
        chat_entries(&mut d.node, &d.admin.keys.signing, &d.channel),
        [(
            d.prior_message
                .clone()
                .expect("send the source message first"),
            message
        )]
    );
}

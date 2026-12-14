//! Drafted proposals and entries resent outside the boundary.

use super::*;

#[test]
fn a_drafted_proposal_certifies_and_an_entry_outside_its_boundary_is_resent_once() {
    use airc_node::{ChannelTerms, SuccessorDraft};

    let mut world = World::new(33);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    world.say(&b, &bob, &source, "Inside the boundary");
    world.settle();

    // The first policy names the creator, the one original anchor, with a
    // threshold of one; a proposal needs it pinned.
    let policy = world
        .node(&a)
        .draft_migration_policy(&source, &BTreeMap::new(), None, 0)
        .unwrap();
    assert_eq!(policy.threshold(), 1);
    assert_eq!(policy.voters().len(), 1);
    let draft = SuccessorDraft {
        suite: source.suite(),
        name: "successor".into(),
        terms: ChannelTerms::default(),
    };
    assert!(
        world
            .node(&a)
            .propose_migration(&alice, &source, &draft)
            .is_err()
    );
    for peer in [&a, &b] {
        pin(&mut world, peer, &policy);
    }
    let drafted = world
        .node(&a)
        .propose_migration(&alice, &source, &draft)
        .unwrap();
    assert_eq!(drafted.history.heads().len(), 2);
    assert_eq!(drafted.roster.seats().len(), 2);
    // Another replica checks the same draft before voting.
    world
        .node(&b)
        .validate_migration_source(&drafted.proposal, &drafted.history)
        .unwrap();
    world
        .node(&b)
        .validate_migration_roster(&bob, &drafted.proposal, &drafted.roster)
        .unwrap();

    // Bob writes once more before the cutover is applied.
    let late = world.say(&b, &bob, &source, "Outside the boundary");
    let vote = drafted
        .proposal
        .endorse(
            &drafted.proposal.policy,
            &policy,
            &key("alice").0,
            &world.registry,
        )
        .unwrap();
    let certificate = MigrationCertificate::new(drafted.proposal.clone(), vec![vote]).unwrap();
    for peer in [a.clone(), b.clone()] {
        let node = world.node(&peer);
        node.take_addressed_changes();
        node.take_stream_invalidations();
        apply(
            &mut world,
            &peer,
            &certificate,
            &drafted.history,
            &drafted.roster,
            None,
        );
        let node = world.node(&peer);
        node.take_addressed_changes();
        assert_eq!(node.take_stream_invalidations(), [source.clone()].into());
    }
    assert!(
        world
            .node(&a)
            .pending_resends(&alice, &source)
            .unwrap()
            .is_empty()
    );
    let pending = world.node(&b).pending_resends(&bob, &source).unwrap();
    assert_eq!(
        pending.iter().map(|item| &item.id).collect::<Vec<_>>(),
        [&late]
    );
    assert_eq!(world.chats(&b, &bob, &source), ["Inside the boundary"]);

    let successor = world
        .node(&a)
        .activate_successor(&alice, &source, NOW)
        .unwrap()
        .unwrap();
    world.node(&b).join(&successor);
    world.settle();
    let (to, first) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(to, successor);
    let (_, again) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(first, again);
    assert!(world.node(&b).resend(&bob, &source, &first, NOW).is_err());
    world.settle();
    assert_eq!(
        world.chats(&a, &alice, &successor),
        ["Outside the boundary"]
    );
}

#[test]
fn a_resent_attachment_is_published_again_and_opens_in_the_successor_without_its_source() {
    use airc_node::AttachmentUpload;

    let mut world = World::new(34);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let (c, carol) = world.add("carol");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    for (peer, identity) in [(&b, &bob), (&c, &carol)] {
        world.grant(
            &a,
            &alice,
            &source,
            identity,
            Role::Writer,
            HistoryAccess::Full,
        );
        world.node(peer).join(&source);
    }
    world.settle();
    world.say(&b, &bob, &source, "Inside the boundary");
    world.settle();

    // Bob attaches a file of three pieces after the proposal is drafted:
    // the message and its pieces fall outside the boundary.
    let bytes: Vec<u8> = (0..2 * airc_proto::limits::BLOB_CHUNK_BYTES + 100)
        .map(|i| (i % 251) as u8)
        .collect();
    let mut late = None;
    let successor = cut_over_drafted(&mut world, &a, &alice, &source, &[&a, &b, &c], |world| {
        let message = world
            .node(&b)
            .attach(
                &bob,
                &source,
                AttachmentUpload {
                    sub: None,
                    reply_to: None,
                    content: Content::text("Report attached"),
                    bytes: &bytes,
                    media_type: "application/octet-stream".into(),
                    name: Some("report.bin".into()),
                    idem: idem(2),
                },
                NOW,
            )
            .unwrap();
        late = Some(message);
    })
    .unwrap()
    .unwrap();
    let late = late.unwrap();
    let pending = world.node(&b).pending_resends(&bob, &source).unwrap();
    assert_eq!(
        pending.iter().map(|item| &item.id).collect::<Vec<_>>(),
        [&late]
    );
    let original = pending[0].body.content().unwrap().attachments[0].clone();
    assert_eq!(original.pieces.len(), 3);

    for peer in [&b, &c] {
        world.node(peer).join(&successor);
    }
    world.settle();
    // Carol is offline while Bob resends.
    let carol_node = world.nodes.remove(&c).unwrap();
    // A resend refused after its files are read writes no piece.
    world.node(&b).take_stored();
    world
        .node(&b)
        .hold_signing(airc_node::HoldReason::OlderJournal, [], NOW);
    world.node(&b).take_stored();
    assert_eq!(
        world.node(&b).resend(&bob, &source, &late, NOW),
        Err(airc_node::Error::SigningHeld)
    );
    assert!(world.node(&b).take_stored().is_empty());
    world.node(&b).release_signing(None);
    let (to, resent) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(to, successor);
    let (_, again) = world.node(&b).resend(&bob, &source, &late, NOW).unwrap();
    assert_eq!(resent, again);
    world.settle();
    // Bob goes offline; Carol comes back and syncs with Alice alone.
    let bob_node = world.nodes.remove(&b).unwrap();
    world.nodes.insert(c.clone(), carol_node);
    world.settle();
    let item = world
        .node(&c)
        .read(&carol, &successor, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .find(|item| item.id == resent)
        .unwrap();
    let reference = item.body.content().unwrap().attachments[0].clone();
    assert_eq!(reference.size, original.size);
    assert_eq!(reference.name.as_deref(), Some("report.bin"));
    assert!(
        reference
            .pieces
            .iter()
            .all(|piece| !original.pieces.contains(piece))
    );
    let file = world
        .node(&c)
        .attachment(&carol, &successor, &resent, &reference.hash)
        .unwrap();
    assert_eq!(file.bytes, bytes);
    world.nodes.insert(b.clone(), bob_node);
}

#[test]
fn a_resend_whose_pieces_are_missing_fails_and_writes_nothing() {
    use airc_node::AttachmentUpload;

    let mut world = World::new(35);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let source = world
        .node(&a)
        .create_channel(&alice, "source", &[], idem(1), NOW)
        .unwrap();
    world.grant(&a, &alice, &source, &bob, Role::Writer, HistoryAccess::Full);
    world.node(&b).join(&source);
    world.settle();
    let bytes = vec![7u8; airc_proto::limits::BLOB_CHUNK_BYTES + 1];
    let mut late = None;
    let successor = cut_over_drafted(&mut world, &a, &alice, &source, &[&a, &b], |world| {
        let message = world
            .node(&b)
            .attach(
                &bob,
                &source,
                AttachmentUpload {
                    sub: None,
                    reply_to: None,
                    content: Content::text("With a file"),
                    bytes: &bytes,
                    media_type: "application/octet-stream".into(),
                    name: None,
                    idem: idem(3),
                },
                NOW,
            )
            .unwrap();
        late = Some(message.clone());
        // Bob's node restarts from a journal that kept the message and the
        // header of its first piece, without the piece's body.
        let first_piece = world
            .node(&b)
            .read(&bob, &source, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .find(|item| item.id == message)
            .unwrap()
            .body
            .content()
            .unwrap()
            .attachments[0]
            .pieces[0]
            .clone();
        let records = world.node(&b).take_stored();
        let mut restored = Node::new(
            world.registry.clone(),
            b.clone(),
            TransportKind::InMemory,
            Box::new(SeededEntropy::new(b"bob restored")),
        );
        restored
            .add_identity(key("bob").0, kem("bob").0, &[], NOW)
            .unwrap();
        for record in records {
            let record = match record.envelope() {
                Some(signed)
                    if airc_proto::Envelope::open(signed, &world.registry)
                        .unwrap()
                        .id
                        == first_piece =>
                {
                    Stored::Envelope(airc_proto::Envelope::detach(signed).unwrap())
                }
                _ => record,
            };
            restored.restore(record).unwrap();
        }
        restored.restored();
        world.nodes.insert(b.clone(), restored);
    })
    .unwrap()
    .unwrap();
    let late = late.unwrap();
    // No peer is reached: the body of the piece stays missing.
    let restored = world.node(&b);
    restored.join(&successor);
    assert_eq!(restored.pending_resends(&bob, &source).unwrap().len(), 1);
    restored.take_stored();
    let error = restored.resend(&bob, &source, &late, NOW).unwrap_err();
    assert!(
        matches!(error, airc_node::Error::MissingAttachment(_)),
        "{error}"
    );
    assert!(restored.take_stored().is_empty());
    assert!(
        restored
            .read(&bob, &successor, 0, usize::MAX)
            .map_or(true, |items| items
                .iter()
                .all(|item| !matches!(&item.body, Body::Chat { .. })))
    );
}

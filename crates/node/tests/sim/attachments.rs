use super::*;
use airc_node::AttachmentUpload;

#[test]
fn a_checkpoint_preserves_attachments_without_exposing_the_plaintext_digest() {
    let mut world = World::new(902);
    let (channel, parties) = shared_channel(&mut world, &["owner", "reader"]);
    let [(a, alice), (b, bob)] = parties.as_slice() else {
        unreachable!()
    };
    let bytes = vec![71; 40_000];
    let message = world
        .node(a)
        .attach(
            alice,
            &channel,
            AttachmentUpload {
                sub: None,
                reply_to: None,
                content: Content::text("private attachment"),
                bytes: &bytes,
                media_type: "application/octet-stream".into(),
                name: None,
                idem: idem(2),
            },
            NOW,
        )
        .unwrap();
    world.settle();
    let view = world.node(b).read(bob, &channel, 0, 20).unwrap();
    let item = view.iter().find(|item| item.id == message).unwrap();
    let hash = &item.body.content().unwrap().attachments[0].hash;
    let checkpoint = world.node(b).checkpoint().unwrap();
    let saved = std::iter::once(&checkpoint.state).chain(checkpoint.rows.values());
    assert!(
        saved
            .flat_map(|bytes| bytes.windows(hash.bytes.len()))
            .all(|w| w != hash.bytes)
    );
    let mut restored = Node::new(
        Registry::default(),
        b.clone(),
        TransportKind::InMemory,
        Box::new(SeededEntropy::new(b"restored attachment reader")),
    );
    restored
        .add_identity(key("reader").0, kem("reader").0, &[], NOW)
        .unwrap();
    restored.restore_checkpoint(&checkpoint).unwrap();
    assert_eq!(
        restored
            .attachment(bob, &channel, &message, hash)
            .unwrap()
            .bytes,
        bytes
    );
}

#[test]
fn an_incomplete_attachment_waits_for_a_late_piece_but_refuses_a_detached_header() {
    let mut world = World::new(903);
    let (peer, owner) = world.add("owner");
    let node = world.node(&peer);
    let channel = node
        .create_channel(&owner, "pieces", &[], idem(1), NOW)
        .unwrap();
    let bytes = vec![42; airc_proto::limits::BLOB_CHUNK_BYTES + 1];
    let message = node
        .attach(
            &owner,
            &channel,
            AttachmentUpload {
                sub: None,
                reply_to: None,
                content: Content::text("two pieces"),
                bytes: &bytes,
                media_type: "application/octet-stream".into(),
                name: None,
                idem: idem(2),
            },
            NOW,
        )
        .unwrap();
    let items = node.read(&owner, &channel, 0, 10).unwrap();
    let reference = &items
        .iter()
        .find(|item| item.id == message)
        .unwrap()
        .body
        .content()
        .unwrap()
        .attachments[0];
    let records = node.take_stored();
    for detached in [false, true] {
        let (mut reader, _) = world.detached_node("owner", "owner", "late");
        let mut late = None;
        for record in &records {
            if let Some(signed) = record.envelope() {
                let id = Envelope::open(signed, &world.registry).unwrap().id;
                if id == reference.pieces[1] {
                    late = Some(record);
                    continue;
                }
                if detached && id == reference.pieces[0] {
                    reader
                        .restore(Stored::Envelope(Envelope::detach(signed).unwrap()))
                        .unwrap();
                    continue;
                }
            }
            reader.restore(record.clone()).unwrap();
        }
        reader.restored();
        let read = |node: &mut Node| node.attachment(&owner, &channel, &message, &reference.hash);
        if detached {
            assert!(matches!(read(&mut reader), Err(Error::UnknownAttachment)));
        } else {
            assert!(matches!(read(&mut reader), Err(Error::NotSynced)));
            reader.restore(late.unwrap().clone()).unwrap();
            reader.restored();
            assert_eq!(read(&mut reader).unwrap().bytes, bytes);
        }
    }
}

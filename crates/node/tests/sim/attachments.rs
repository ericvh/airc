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

//! Epoch-key delivery and envelope limits with the private hybrid suite.

use std::sync::Arc;

use airc_crypto::suites::HybridPreview;
use airc_crypto::{Registry, SeededEntropy, Suite};
use airc_proto::{
    AclOp, Body, ChannelId, Envelope, EpochKeys, KeyBundle, KeyUpdate, MsgId, Slot, Wire, Wrap,
    limits,
};

fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register(Arc::new(HybridPreview)).unwrap();
    registry
}

#[test]
fn hybrid_wraps_bind_channel_author_position_and_recipient() {
    let registry = registry();
    let mut entropy = SeededEntropy::new(b"hybrid wrap");
    let (_, author) = HybridPreview.sig_keygen(&mut entropy).unwrap();
    let (_, recipient) = HybridPreview.sig_keygen(&mut entropy).unwrap();
    let (secret, public) = HybridPreview.kem_keygen(&mut entropy).unwrap();
    let (other_secret, _) = HybridPreview.kem_keygen(&mut entropy).unwrap();
    let channel = ChannelId::Group(HybridPreview.hash(&[b"original"]));
    let other = ChannelId::Group(HybridPreview.hash(&[b"other"]));
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(HybridPreview::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel: &channel,
        author: &author,
        seq: 14,
    };
    let wrap = Wrap::seal(slot, &recipient, &public, &bundle, &registry, &mut entropy).unwrap();

    assert_eq!(wrap.open(slot, &secret, &registry).unwrap(), bundle);
    assert!(wrap.open(slot, &other_secret, &registry).is_err());
    for wrong in [
        Slot {
            channel: &other,
            ..slot
        },
        Slot {
            author: &recipient,
            ..slot
        },
        Slot { seq: 15, ..slot },
    ] {
        assert!(wrap.open(wrong, &secret, &registry).is_err());
    }

    let mut misaddressed = wrap.clone();
    misaddressed.recipient = author.clone();
    assert!(misaddressed.open(slot, &secret, &registry).is_err());

    for index in [0, wrap.encapsulation.bytes.len() - 1] {
        let mut altered = wrap.clone();
        altered.encapsulation.bytes[index] ^= 1;
        assert!(altered.open(slot, &secret, &registry).is_err());
    }
}

#[test]
fn a_hybrid_epoch_update_fits_the_maximum_number_of_wraps() {
    let registry = registry();
    let mut entropy = SeededEntropy::new(b"hybrid maximum recipients");
    let (secret, author) = HybridPreview.sig_keygen(&mut entropy).unwrap();
    let channel = ChannelId::Group(HybridPreview.hash(&[b"large group"]));
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(HybridPreview::ID, &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel: &channel,
        author: &author,
        seq: 0,
    };
    let mut wraps: Vec<_> = (0..limits::MAX_WRAPS)
        .map(|_| {
            let (_, recipient) = HybridPreview.sig_keygen(&mut entropy).unwrap();
            let (_, kem) = HybridPreview.kem_keygen(&mut entropy).unwrap();
            Wrap::seal(slot, &recipient, &kem, &bundle, &registry, &mut entropy).unwrap()
        })
        .collect();
    wraps.sort_unstable_by(|a, b| a.recipient.cmp(&b.recipient));

    let body = Body::Acl(AclOp::Rekey(KeyUpdate { fresh: true, wraps }));
    let envelope = Envelope {
        auth: vec![MsgId(HybridPreview.hash(&[b"previous ACL head"]))],
        ..Envelope::new(channel.clone(), author.clone(), 0, None, body)
    };
    let signed = envelope.seal(&secret, &registry).unwrap();
    let bytes = Wire::Envelopes(vec![signed.clone()]).to_bytes().unwrap();
    assert_eq!(
        Wire::from_bytes(&bytes).unwrap(),
        Wire::Envelopes(vec![signed.clone()])
    );
    assert_eq!(
        Envelope::open(&signed, &registry).unwrap().envelope,
        envelope
    );
}

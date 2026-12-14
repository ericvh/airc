//! Deterministic group and encrypted chat fixtures shared by protocol tests.
use airc_crypto::suites::insecure::Insecure;
use airc_crypto::{PublicKey, Registry, SecretKey, SeededEntropy, SuiteId};
use airc_proto::{
    AclOp, Body, Chain, ChannelId, ChannelScope, Content, Delegation, Envelope, EpochKeys, Error,
    Genesis, MsgId, ParticipantKind, Sealed, Slot,
};
use std::sync::Arc;

pub(crate) fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register(Arc::new(Insecure)).unwrap();
    registry
}

pub(crate) fn key(suite: SuiteId, seed: &str) -> (SecretKey, PublicKey) {
    registry()
        .get(suite)
        .unwrap()
        .sig_keygen(&mut SeededEntropy::new(seed.as_bytes()))
        .unwrap()
}

pub(crate) fn genesis(creator: &PublicKey, nonce: u8) -> Genesis {
    Genesis {
        suite: creator.suite,
        creator: creator.clone(),
        name: "ops".into(),
        creator_kem: registry()
            .get(creator.suite)
            .unwrap()
            .kem_keygen(&mut SeededEntropy::new(b"creator"))
            .unwrap()
            .1,
        creator_chain: Vec::new(),
        nonce: [nonce; 16],
        observers: Vec::new(),
        max_hops: airc_proto::limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: airc_proto::limits::DEFAULT_MAX_SUBS,
    }
}

pub(crate) fn group(creator: &PublicKey) -> ChannelId {
    genesis(creator, 0).channel_id(&registry()).unwrap()
}

/// Keys of the one epoch the tests seal under.
pub(crate) fn epoch(channel: &ChannelId) -> (MsgId, EpochKeys) {
    let keys = EpochKeys::generate(
        channel.suite(),
        &registry(),
        &mut SeededEntropy::new(b"test epoch"),
    )
    .unwrap();
    (MsgId(channel.digest().clone()), keys)
}

pub(crate) fn slot<'a>(channel: &'a ChannelId, author: &'a PublicKey) -> Slot<'a> {
    Slot {
        channel,
        author,
        seq: 0,
    }
}

/// Entry 0 of `author` with a sealed chat message.
pub(crate) fn try_chat(
    channel: &ChannelId,
    author: &PublicKey,
    content: Content,
) -> Result<Envelope, Error> {
    let (id, keys) = epoch(channel);
    let body = Body::Chat {
        content,
        reply_to: None,
    };
    let sealed = Sealed::seal(
        slot(channel, author),
        Chain::Content,
        &id,
        &keys,
        &body,
        &registry(),
    )?;
    Ok(entry(channel, author, Body::Sealed(sealed)))
}

pub(crate) fn chat(channel: &ChannelId, author: &PublicKey, content: Content) -> Envelope {
    try_chat(channel, author, content).unwrap()
}

/// Entry 0 of `author`, citing a placeholder ACL reference where one is required.
pub(crate) fn entry(channel: &ChannelId, author: &PublicKey, body: Body) -> Envelope {
    let mut envelope = Envelope::new(channel.clone(), author.clone(), 0, None, body);
    if !channel.is_direct() && !matches!(envelope.body, Body::Acl(AclOp::Create(..))) {
        envelope.auth = vec![MsgId(channel.digest().clone())];
    }
    envelope
}

/// The decrypted body of an entry made by [`chat`].
pub(crate) fn opened(envelope: &Envelope) -> Body {
    let Body::Sealed(sealed) = &envelope.body else {
        return envelope.body.clone();
    };
    let (_, keys) = epoch(&envelope.channel);
    sealed
        .open(
            slot(&envelope.channel, &envelope.author),
            &keys,
            &registry(),
        )
        .unwrap()
}

pub(crate) fn delegation(issuer: &PublicKey, subject: &PublicKey) -> Delegation {
    Delegation {
        issuer: issuer.clone(),
        subject: subject.clone(),
        kind: ParticipantKind::Agent,
        may_delegate: false,
        channels: ChannelScope::Any,
        not_before_ms: 1_000,
        not_after_ms: Some(2_000),
        sub: false,
    }
}

/// Entry `seq` of `author` with a detachable chat of `text`, of `version`;
/// a later entry follows a placeholder previous one.
#[allow(dead_code, reason = "not every test target writes detachable chats")]
pub(crate) fn detachable_chat(
    channel: &ChannelId,
    author: &PublicKey,
    seq: u64,
    version: u8,
    text: &str,
) -> Envelope {
    let (epoch_id, keys) = epoch(channel);
    let mut envelope = entry(channel, author, Body::KeyRequest { delivery: None });
    envelope.seq = seq;
    envelope.prev = (seq > 0).then(|| MsgId(channel.digest().clone()));
    let body = Body::Chat {
        content: Content::text(text),
        reply_to: None,
    };
    let sealed = Sealed::seal(
        envelope.slot(),
        Chain::Content,
        &epoch_id,
        &keys,
        &body,
        &registry(),
    )
    .unwrap();
    envelope.version = version;
    envelope.body = Body::Detachable(
        airc_proto::Detachable::new(sealed, None, channel.suite(), &registry()).unwrap(),
    );
    envelope
}

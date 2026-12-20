//! Sync datagrams: versions, keyless batches, and summary fingerprints.
use super::{Protocol, support::*};
use airc_crypto::suites::{Classic, Hybrid};
use airc_crypto::{KemPublicKey, PublicKey, SeededEntropy, SuiteId};
use airc_proto::{
    AclOp, AuthorLog, BARE_WIRE_VERSION, BareLog, Body, ChannelId, Content, Envelope, EpochKeys,
    Error, KEYLESS_WIRE_VERSION, KeyBundle, KeyUpdate, MIN_WIRE_VERSION, MsgId,
    RUN_ENVELOPE_VERSION, Recipient, RunProof, Signed, Slot, Summary, WIRE_VERSION, Wire, Wrap,
    author_name, cut_author, encode, join_author, limits,
};
use cucumber::{given, then, when};

/// One scenario of a sync datagram, a cut payload, or a batch.
#[derive(Debug, Default)]
pub(super) struct Case {
    message: Option<Wire>,
    authors: Vec<PublicKey>,
    encoded: Option<Vec<u8>>,
    earlier: Option<Vec<u8>>,
    version: Option<u8>,
    decoded: Option<Result<Wire, Error>>,
    encode_failed: bool,
    payload: Option<Vec<u8>>,
    author: Option<PublicKey>,
    cut: Option<Vec<u8>>,
    run: Option<Vec<Signed<Envelope>>>,
}

fn case(w: &mut Protocol) -> &mut Case {
    w.wire.get_or_insert_with(|| Box::new(Case::default()))
}

fn suite(name: &str) -> SuiteId {
    match name {
        "classic" => Classic::ID,
        "hybrid" => Hybrid::ID,
        _ => panic!("unknown suite"),
    }
}

fn kem(suite: SuiteId, seed: &[u8]) -> KemPublicKey {
    registry()
        .get(suite)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(seed))
        .unwrap()
        .1
}

/// Key update at entry `seq` of `author`, wrapped to `recipients`.
fn update(
    channel: &ChannelId,
    author: &PublicKey,
    seq: u64,
    recipients: &[(&PublicKey, &KemPublicKey)],
) -> KeyUpdate {
    let registry = registry();
    let mut entropy = SeededEntropy::new(b"keys");
    let bundle = KeyBundle {
        fresh: Some(EpochKeys::generate(channel.suite(), &registry, &mut entropy).unwrap()),
        earlier: Vec::new(),
    };
    let slot = Slot {
        channel,
        author,
        seq,
    };
    let mut wraps: Vec<Wrap> = recipients
        .iter()
        .map(|(recipient, kem)| {
            Wrap::seal(
                slot,
                Recipient::of(recipient, false),
                kem,
                &bundle,
                &registry,
                &mut entropy,
            )
            .unwrap()
        })
        .collect();
    wraps.sort_by(|a, b| a.recipient.cmp(&b.recipient));
    KeyUpdate { fresh: true, wraps }
}

fn restore(decoded: Wire, authors: &[PublicKey]) -> Wire {
    match decoded {
        Wire::NamedSync {
            bindings,
            summaries,
            reply,
        } => Wire::Sync {
            bindings,
            summaries: summaries
                .into_iter()
                .map(|named| {
                    named.resolve(|name| {
                        authors
                            .iter()
                            .find(|author| author_name(author) == *name)
                            .cloned()
                    })
                })
                .collect(),
            reply,
        },
        other => other,
    }
}

fn signed_chat(suite: SuiteId, text: &str) -> (PublicKey, Signed<Envelope>) {
    let (secret, author) = key(suite, "alice");
    let signed = chat(&group(&author), &author, Content::text(text))
        .seal(&secret, &registry())
        .unwrap();
    (author, signed)
}

fn sample_summary(author: &PublicKey, channel: ChannelId) -> Summary {
    Summary {
        channel: channel.clone(),
        have: vec![AuthorLog {
            author: author.clone(),
            ranges: vec![(0, 3), (7, 7)],
            head: MsgId(channel.digest().clone()),
        }],
        forks: [(author.clone(), 9)].into(),
        subscribed: Default::default(),
        retain_since_ms: Some(1_000),
        retain_from_ms: Some(950),
        window: Default::default(),
        main: true,
        bare: vec![BareLog {
            author: author.clone(),
            ranges: vec![(4, 6)],
            heads: vec![MsgId(channel.digest().clone())],
        }],
    }
}

fn run_of(suite: SuiteId, first: u64, count: u64) -> Vec<Signed<Envelope>> {
    let (secret, author) = key(suite, "alice");
    let channel = group(&author);
    let most = limits::MAX_BATCH_ENTRIES as u64;
    let mut sealed = Vec::new();
    let mut seq = first;
    let end = first + count;
    while seq < end {
        let n = (end - seq).min(most);
        let entries = (seq..seq + n)
            .map(|at| detachable_chat(&channel, &author, at, RUN_ENVELOPE_VERSION, "hi"))
            .collect();
        sealed.extend(
            Envelope::seal_run(entries, &secret, &registry())
                .unwrap()
                .into_iter()
                .map(|(signed, _)| signed),
        );
        seq += n;
    }
    sealed
}

fn whole_batch(count: usize) -> (PublicKey, Vec<Signed<Envelope>>) {
    let (secret, author) = key(Classic::ID, "alice");
    let channel = group(&author);
    let envelopes = (0..count)
        .map(|n| {
            chat(&channel, &author, Content::text(format!("whole {n}")))
                .seal(&secret, &registry())
                .unwrap()
        })
        .collect();
    (author, envelopes)
}

fn count_of(text: &str, most: usize) -> usize {
    match text {
        "the most" => most,
        "1 more than the most" => most + 1,
        _ => panic!("unknown count"),
    }
}

#[given(regex = r"^(an envelope batch|a fork|a summary|a fetch) of a group channel$")]
fn prepare(w: &mut Protocol, kind: String) {
    let (author, signed) = signed_chat(Classic::ID, "x");
    let channel = group(&author);
    let message = match kind.as_str() {
        "an envelope batch" => Wire::Envelopes(vec![signed]),
        "a fork" => Wire::Fork {
            first: signed.clone(),
            second: signed,
        },
        "a summary" => Wire::Sync {
            bindings: Vec::new(),
            summaries: vec![sample_summary(&author, channel)],
            reply: true,
        },
        "a fetch" => Wire::Fetch {
            channel: channel.clone(),
            message: MsgId(channel.digest().clone()),
        },
        _ => unreachable!(),
    };
    let slot = case(w);
    slot.message = Some(message);
    slot.authors = vec![author];
}

#[given(regex = r"^a signed chat of the (classic|hybrid) suite$")]
fn signed_payload(w: &mut Protocol, name: String) {
    let (author, signed) = signed_chat(suite(&name), "kept once");
    let slot = case(w);
    slot.payload = Some(signed.payload().to_vec());
    slot.author = Some(author);
}

#[given(
    regex = r"^three chats of one (classic|hybrid) author and one payload that is no envelope$"
)]
fn keyless_batch(w: &mut Protocol, name: String) {
    let suite = suite(&name);
    let (secret, author) = key(suite, "alice");
    let channel = group(&author);
    let batch: Vec<_> = ["one", "two", "three"]
        .into_iter()
        .map(|text| {
            chat(&channel, &author, Content::text(text))
                .seal(&secret, &registry())
                .unwrap()
        })
        .collect();
    let whole = Signed::<Envelope>::from_parts(vec![7; 9], batch[0].signature().clone());
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(batch.into_iter().chain([whole]).collect()));
    slot.authors = vec![author];
}

#[given("two hybrid key updates that share nine recipients")]
fn repeated_keys(w: &mut Protocol) {
    let suite = Hybrid::ID;
    let registry = registry();
    let suite_impl = registry.get(suite).unwrap();
    let (secret, admin) = suite_impl
        .sig_keygen(&mut SeededEntropy::new(b"admin"))
        .unwrap();
    let channel = group(&admin);
    let members: Vec<(PublicKey, KemPublicKey)> = (0..8u8)
        .map(|seed| {
            let key = suite_impl
                .sig_keygen(&mut SeededEntropy::new(&[seed, 1]))
                .unwrap()
                .1;
            (key, kem(suite, &[seed, 2]))
        })
        .collect();
    let admin_kem = kem(suite, b"admin kem");
    let recipients: Vec<_> = members
        .iter()
        .map(|(key, kem)| (key, kem))
        .chain([(&admin, &admin_kem)])
        .collect();
    let batch: Vec<_> = (0..2u64)
        .map(|seq| {
            let mut envelope = entry(
                &channel,
                &admin,
                Body::Acl(AclOp::Rekey(update(&channel, &admin, seq, &recipients))),
            );
            envelope.seq = seq;
            envelope.prev = seq.checked_sub(1).map(|_| MsgId(channel.digest().clone()));
            envelope.seal(&secret, &registry).unwrap()
        })
        .collect();
    let mut authors = vec![admin];
    authors.extend(members.into_iter().map(|(key, _)| key));
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(batch));
    slot.authors = authors;
}

#[given("a run of eight hybrid chats")]
fn eight_run(w: &mut Protocol) {
    let sealed = run_of(Hybrid::ID, 0, 8);
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(sealed.clone()));
    slot.run = Some(sealed);
}

#[given(regex = r"^a run of (the most|1 more than the most) batch entries$")]
fn run_entries(w: &mut Protocol, count: String) {
    let n = count_of(&count, limits::MAX_BATCH_ENTRIES) as u64;
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(run_of(Classic::ID, 0, n)));
}

#[given(regex = r"^(the most|1 more than the most) whole envelopes of a batch$")]
fn whole_envelopes(w: &mut Protocol, count: String) {
    let n = count_of(&count, limits::MAX_BATCH);
    let (author, envelopes) = whole_batch(n);
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(envelopes));
    slot.authors = vec![author];
}

#[given("a run of 1 more than the most batch signatures")]
fn run_signatures(w: &mut Protocol) {
    let n = (limits::MAX_BATCH + 1) as u64;
    let slot = case(w);
    slot.message = Some(Wire::Envelopes(run_of(Classic::ID, 0, n)));
}

#[given("a summary of sixteen hybrid authors")]
fn sixteen_authors(w: &mut Protocol) {
    let registry = registry();
    let suite = registry.get(Hybrid::ID).unwrap();
    let keys: Vec<_> = (0..16u8)
        .map(|seed| {
            suite
                .sig_keygen(&mut SeededEntropy::new(&[seed]))
                .unwrap()
                .1
        })
        .collect();
    let channel = group(&keys[0]);
    let slot = case(w);
    slot.message = Some(Wire::Sync {
        bindings: Vec::new(),
        summaries: vec![Summary {
            have: keys
                .iter()
                .enumerate()
                .map(|(seq, author)| AuthorLog {
                    author: author.clone(),
                    ranges: vec![(0, 1_000 + seq as u64)],
                    head: MsgId(channel.digest().clone()),
                })
                .collect(),
            ..Summary::empty(channel)
        }],
        reply: false,
    });
    slot.authors = keys;
}

#[when(regex = r"^a peer encodes the message at sync (9|10|11)$")]
fn encode_at(w: &mut Protocol, version: u8) {
    let slot = case(w);
    let bytes = slot
        .message
        .as_ref()
        .expect("prepare a message first")
        .to_bytes_as(version)
        .unwrap();
    slot.version = Some(version);
    slot.encoded = Some(bytes);
}

#[when("a peer encodes the message at the default sync version")]
fn encode_default(w: &mut Protocol) {
    let slot = case(w);
    slot.encoded = Some(
        slot.message
            .as_ref()
            .expect("prepare a message first")
            .to_bytes()
            .unwrap(),
    );
}

#[when("a peer encodes the same message at sync 9")]
fn encode_again(w: &mut Protocol) {
    let slot = case(w);
    slot.earlier = slot.encoded.clone();
    encode_at(w, 9);
}

#[when(regex = r"^a peer encodes the batch at sync (10|11)$")]
fn encode_batch_at(w: &mut Protocol, version: u8) {
    encode_at(w, version);
    let slot = case(w);
    let bytes = slot.encoded.clone().unwrap();
    slot.decoded = Some(Wire::from_bytes(&bytes).map(|decoded| restore(decoded, &slot.authors)));
}

#[when(
    regex = r"^the datagram version byte is (one below the oldest supported sync version|one above the current sync version)$"
)]
fn rewrite_version(w: &mut Protocol, bound: String) {
    let slot = case(w);
    let bytes = slot.encoded.as_mut().expect("encode the message first");
    bytes[0] = if bound.starts_with("one below") {
        MIN_WIRE_VERSION - 1
    } else {
        WIRE_VERSION + 1
    };
}

#[when("a peer decodes an empty datagram")]
fn empty(w: &mut Protocol) {
    case(w).decoded = Some(Wire::from_bytes(&[]));
}

#[when("a peer tries to encode the message below the oldest supported sync version")]
fn encode_too_old(w: &mut Protocol) {
    let slot = case(w);
    slot.encode_failed = slot
        .message
        .as_ref()
        .expect("prepare a message first")
        .to_bytes_as(MIN_WIRE_VERSION - 1)
        .is_err();
}

#[when("a peer cuts the author from the payload")]
fn cut(w: &mut Protocol) {
    let slot = case(w);
    let payload = slot.payload.as_ref().expect("sign a chat first");
    let (cut, author) = cut_author(payload).unwrap();
    slot.cut = Some(cut);
    slot.authors = vec![author];
}

#[when("a peer encodes the summary at sync 10 and at sync 11")]
fn encode_summaries(w: &mut Protocol) {
    let slot = case(w);
    let message = slot.message.as_ref().expect("prepare a summary first");
    slot.earlier = Some(message.to_bytes_as(BARE_WIRE_VERSION).unwrap());
    slot.encoded = Some(message.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap());
}

fn decode_now(w: &mut Protocol) {
    let slot = case(w);
    if slot.decoded.is_none() {
        let bytes = slot.encoded.as_ref().expect("encode the message first");
        slot.decoded = Some(Wire::from_bytes(bytes).map(|decoded| restore(decoded, &slot.authors)));
    }
}

#[then("the decoded datagram is the original message")]
fn same_message(w: &mut Protocol) {
    decode_now(w);
    let slot = case(w);
    let decoded = slot.decoded.as_ref().unwrap().as_ref().unwrap();
    let original = slot.message.as_ref().unwrap();
    if slot.version == Some(MIN_WIRE_VERSION) {
        let mut expected = original.clone();
        if let Wire::Sync { summaries, .. } = &mut expected {
            summaries
                .iter_mut()
                .for_each(|summary| summary.bare.clear());
        }
        assert_eq!(decoded, &expected);
    } else {
        assert_eq!(decoded, original);
    }
}

#[then("the datagram starts with sync version 11")]
fn default_version_byte(w: &mut Protocol) {
    assert_eq!(
        case(w).encoded.as_ref().expect("encode the message first")[0],
        11
    );
}

#[then("the datagram starts with that sync version")]
fn version_byte(w: &mut Protocol) {
    let slot = case(w);
    let bytes = slot.encoded.as_ref().expect("encode the message first");
    assert_eq!(bytes[0], slot.version.expect("name the sync version"));
}

#[then("the decoded summary has no bare positions")]
fn no_bare(w: &mut Protocol) {
    decode_now(w);
    let slot = case(w);
    match slot.decoded.as_ref().unwrap().as_ref().unwrap() {
        Wire::Sync { summaries, .. } => {
            assert!(summaries.iter().all(|summary| summary.bare.is_empty()));
        }
        other => panic!("expected a sync summary, got {other:?}"),
    }
}

#[then("every other field of the summary is unchanged")]
fn other_fields(w: &mut Protocol) {
    decode_now(w);
    let slot = case(w);
    let mut expected = slot.message.clone().unwrap();
    if let Wire::Sync { summaries, .. } = &mut expected {
        summaries
            .iter_mut()
            .for_each(|summary| summary.bare.clear());
    }
    assert_eq!(slot.decoded.as_ref().unwrap().as_ref().unwrap(), &expected);
}

#[then("the two datagrams agree after the version byte")]
fn same_body(w: &mut Protocol) {
    let slot = case(w);
    let ten = slot.earlier.as_ref().expect("encode at sync 10 first");
    let nine = slot.encoded.as_ref().expect("encode at sync 9");
    assert_eq!(nine[0], 9);
    assert_eq!(ten[0], 10);
    assert_eq!(&nine[1..], &ten[1..]);
}

#[then(regex = r#"^decoding fails with "([^"]+)"$"#)]
fn decode_fails(w: &mut Protocol, reason: String) {
    decode_now(w);
    match case(w).decoded.as_ref().unwrap() {
        Err(Error::Invalid(found)) => assert_eq!(*found, reason),
        other => panic!("expected the refusal {reason:?}, got {other:?}"),
    }
}

#[then("encoding the datagram fails")]
fn encode_fails(w: &mut Protocol) {
    assert!(case(w).encode_failed);
}

#[then("the cut names the original author")]
fn cut_author_matches(w: &mut Protocol) {
    let slot = case(w);
    assert_eq!(slot.authors.first(), slot.author.as_ref());
}

#[then("the cut and the author key together have the payload length")]
fn cut_length(w: &mut Protocol) {
    let slot = case(w);
    let author = slot.author.as_ref().unwrap();
    let key = encode(author).unwrap().len();
    assert_eq!(
        slot.cut.as_ref().unwrap().len() + key,
        slot.payload.as_ref().unwrap().len()
    );
}

#[then("joining the cut with the author restores the payload")]
fn join_ok(w: &mut Protocol) {
    let slot = case(w);
    let joined = join_author(slot.cut.as_ref().unwrap(), slot.author.as_ref().unwrap()).unwrap();
    assert_eq!(&joined, slot.payload.as_ref().unwrap());
}

#[then("joining a truncated cut fails")]
fn join_short(w: &mut Protocol) {
    let slot = case(w);
    let cut = slot.cut.as_ref().unwrap();
    assert!(join_author(&cut[..1], slot.author.as_ref().unwrap()).is_err());
}

#[then("the sync 11 batch is shorter than the sync 10 batch by at least two author keys")]
fn keyless_saves(w: &mut Protocol) {
    let slot = case(w);
    let message = slot.message.as_ref().unwrap();
    let keyless = message.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap();
    let full = message.to_bytes_as(BARE_WIRE_VERSION).unwrap();
    let author = slot.authors.first().unwrap();
    let key = encode(author).unwrap().len();
    assert!(
        full.len() - keyless.len() >= 2 * (key - 9),
        "{} bytes keyless, {} with every key",
        keyless.len(),
        full.len()
    );
}

#[then("the sync 10 batch is longer by the repeated keys")]
fn repeated_saves(w: &mut Protocol) {
    let slot = case(w);
    let message = slot.message.as_ref().unwrap();
    let keyless = message.to_bytes_as(KEYLESS_WIRE_VERSION).unwrap();
    let full = message.to_bytes_as(BARE_WIRE_VERSION).unwrap();
    let key = encode(slot.authors.first().unwrap()).unwrap().len();
    assert!(
        full.len() >= keyless.len() + 11 * (key - 16),
        "{} bytes keyless, {} with every key",
        keyless.len(),
        full.len()
    );
}

#[then("the decoded envelopes are the original run")]
fn run_round_trip(w: &mut Protocol) {
    decode_now(w);
    let slot = case(w);
    match slot.decoded.as_ref().unwrap().as_ref().unwrap() {
        Wire::Envelopes(received) => assert_eq!(received, slot.run.as_ref().unwrap()),
        other => panic!("expected a batch of envelopes, got {other:?}"),
    }
}

#[then("each decoded envelope opens")]
fn run_opens(w: &mut Protocol) {
    decode_now(w);
    match case(w).decoded.as_ref().unwrap().as_ref().unwrap() {
        Wire::Envelopes(received) => {
            for signed in received {
                Envelope::open(signed, &registry()).unwrap();
            }
        }
        other => panic!("expected a batch of envelopes, got {other:?}"),
    }
}

#[then("the datagram is shorter than the payloads plus each run signature once")]
fn run_saves(w: &mut Protocol) {
    let slot = case(w);
    let sealed = slot.run.as_ref().unwrap();
    let bytes = slot.encoded.as_ref().unwrap();
    let signature = RunProof::decode(sealed[0].signature()).unwrap().signature;
    let full: usize = sealed
        .iter()
        .map(|signed| signed.signature().bytes.len())
        .sum();
    let once = full - 7 * signature.bytes.len();
    let payloads: usize = sealed.iter().map(|signed| signed.payload().len()).sum();
    assert!(
        bytes.len() < payloads + once,
        "{} bytes for {payloads} of payload and {once} of proofs",
        bytes.len()
    );
}

#[then("decoding the datagram succeeds")]
fn decode_ok(w: &mut Protocol) {
    decode_now(w);
    case(w).decoded.as_ref().unwrap().as_ref().unwrap();
}

#[then("decoding the datagram fails")]
fn decode_refused(w: &mut Protocol) {
    decode_now(w);
    assert!(case(w).decoded.as_ref().unwrap().is_err());
}

fn summary_bytes(authors: usize, version: u8, keys: &[PublicKey], channel: &ChannelId) -> usize {
    Wire::Sync {
        bindings: Vec::new(),
        summaries: vec![Summary {
            have: keys[..authors]
                .iter()
                .enumerate()
                .map(|(seq, author)| AuthorLog {
                    author: author.clone(),
                    ranges: vec![(0, 1_000 + seq as u64)],
                    head: MsgId(channel.digest().clone()),
                })
                .collect(),
            ..Summary::empty(channel.clone())
        }],
        reply: false,
    }
    .to_bytes_as(version)
    .unwrap()
    .len()
}

#[then("each author of the sync 11 summary takes at most 120 bytes")]
fn named_cost(w: &mut Protocol) {
    let slot = case(w);
    let channel = group(&slot.authors[0]);
    let per_author = (summary_bytes(16, KEYLESS_WIRE_VERSION, &slot.authors, &channel)
        - summary_bytes(0, KEYLESS_WIRE_VERSION, &slot.authors, &channel))
        / 16;
    assert!(per_author <= 120, "{per_author} bytes per author");
}

#[then("each author of the sync 10 summary takes more than 2000 bytes")]
fn keyed_cost(w: &mut Protocol) {
    let slot = case(w);
    let channel = group(&slot.authors[0]);
    let per_author = (summary_bytes(16, BARE_WIRE_VERSION, &slot.authors, &channel)
        - summary_bytes(0, BARE_WIRE_VERSION, &slot.authors, &channel))
        / 16;
    assert!(per_author > 2_000, "{per_author} bytes per author");
}

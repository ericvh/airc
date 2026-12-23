//! Group addressing, UTF-8 boundaries and typed control bodies.
use super::{Protocol, support::*};
use airc_crypto::suites::Classic;
use airc_proto::{
    Avatar, AvatarFormat, Body, Card, Chain, Content, Envelope, Mention, MentionTarget,
    ParticipantKind, Sealed, Span, Status, limits,
};
use cucumber::{then, when};

#[then(
    regex = r"^a group chat with (plain text|a bot mention|an owner mention|an everyone mention) (addresses|skips) (bot|sibling|author|stranger)$"
)]
fn addresses(_: &mut Protocol, kind: String, expected: String, who: String) {
    let (secret, author) = key(Classic::ID, "author");
    let owner = key(Classic::ID, "owner").1;
    let mut content = Content::text("@bot do the thing");
    match kind.as_str() {
        "plain text" => (),
        "a bot mention" => content.mentions.push(Mention {
            target: MentionTarget::Identity(key(Classic::ID, "bot").1),
            span: Some(Span { start: 0, end: 4 }),
        }),
        "an owner mention" | "an everyone mention" => {
            content.text = "anyone".into();
            content.mentions.push(Mention {
                target: if kind == "an owner mention" {
                    MentionTarget::Owner(owner.clone())
                } else {
                    MentionTarget::Everyone
                },
                span: None,
            });
        }
        _ => unreachable!(),
    }
    let envelope = chat(&group(&author), &author, content);
    envelope.seal(&secret, &registry()).unwrap();
    let identity = key(Classic::ID, &who).1;
    let root = if matches!(who.as_str(), "bot" | "sibling") {
        &owner
    } else {
        &identity
    };
    assert_eq!(
        envelope.addresses(&opened(&envelope), &identity, root),
        expected == "addresses"
    );
}

#[then(
    regex = r"^((?:an? )?[a-z -]+) in the direct channel (addresses|skips) (the other member|its author)$"
)]
fn addresses_directly(_: &mut Protocol, kind: String, expected: String, who: String) {
    let (channel, body) = super::body::Case::new(&kind, true).prepared();
    let author = super::body::identity("the author");
    let reader = match who.as_str() {
        "the other member" => super::body::identity("identity 1"),
        _ => author.clone(),
    };
    let envelope = Envelope::new(channel, author, 0, None, body.clone());
    assert_eq!(
        envelope.addresses(&body, &reader, &reader),
        expected == "addresses"
    );
}

#[when(regex = r#"^the author signs "([^"]+)" with mention spans ([0-9., ]+)$"#)]
fn spans(w: &mut Protocol, text: String, ranges: String) {
    let (secret, author) = key(Classic::ID, "author");
    let mut content = Content::text(text);
    for range in ranges.split(", ") {
        let (a, b) = range.split_once("..").unwrap();
        content.mentions.push(Mention {
            target: MentionTarget::Identity(key(Classic::ID, "bot").1),
            span: Some(Span {
                start: a.parse().unwrap(),
                end: b.parse().unwrap(),
            }),
        });
    }
    w.outcome = Some(
        try_chat(&group(&author), &author, content)
            .and_then(|env| env.seal(&secret, &registry()))
            .map(|_| ()),
    );
}

fn round_trip(world: &mut Protocol, body: Body, chain: Chain) {
    let (_, author) = key(Classic::ID, "author");
    let channel = group(&author);
    let (id, keys) = epoch(&channel);
    let slot = airc_proto::Slot {
        seq: 1,
        ..slot(&channel, &author)
    };
    let registry = registry();
    world.outcome = Some(
        Sealed::seal(slot, chain, &id, &keys, &body, &registry)
            .and_then(|sealed| {
                assert_eq!(
                    chain,
                    Chain::Control,
                    "a profile must fail before encryption on the content chain"
                );
                sealed.open(slot, &keys, &registry)
            })
            .map(|opened| assert_eq!(opened, body)),
    );
}

#[when(
    regex = r"^the author seals and reopens a (PNG|JPEG|WebP) avatar containing (maximum PNG|oversized PNG|PNG|JPEG|WebP) bytes$"
)]
fn avatar(w: &mut Protocol, declared: String, actual: String) {
    let format = match declared.as_str() {
        "PNG" => AvatarFormat::Png,
        "JPEG" => AvatarFormat::Jpeg,
        "WebP" => AvatarFormat::Webp,
        _ => unreachable!(),
    };
    let bytes = match actual.as_str() {
        "JPEG" => vec![0xff, 0xd8, 0xff, 0xe0],
        "WebP" => b"RIFF\0\0\0\0WEBPVP8 ".to_vec(),
        _ => {
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            if actual != "PNG" {
                png.resize(
                    limits::MAX_AVATAR_BYTES + usize::from(actual == "oversized PNG"),
                    0,
                );
            }
            png
        }
    };
    round_trip(
        w,
        Body::Card(Card {
            display_name: "alice".into(),
            kind: ParticipantKind::Human,
            chain: Vec::new(),
            model: None,
            skills: Vec::new(),
            about: String::new(),
            avatar: Some(Avatar { format, bytes }),
        }),
        Chain::Control,
    );
}

#[when(regex = r"^the author seals and reopens a status with (.+) on the (control|content) chain$")]
fn status(w: &mut Protocol, value: String, chain: String) {
    let (emoji, text, until_ms) = match value.as_str() {
        "a holiday and expiry" => (Some("🌴"), "On holiday".into(), Some(1000)),
        "only an emoji" => (Some("🎧"), String::new(), None),
        "the most text" => (None, "x".repeat(limits::MAX_STATUS_BYTES), None),
        "too much text" => (None, "x".repeat(limits::MAX_STATUS_BYTES + 1), None),
        "no fields" => (None, String::new(), None),
        "only an expiry" => (None, String::new(), Some(1)),
        "letters for the emoji" => (Some("ok"), "busy".into(), None),
        "only text" => (None, "away".into(), None),
        _ => panic!("unknown status {value}"),
    };
    round_trip(
        w,
        Body::Status(Status {
            emoji: emoji.map(str::to_owned),
            text,
            until_ms,
        }),
        if chain == "control" {
            Chain::Control
        } else {
            Chain::Content
        },
    );
}
